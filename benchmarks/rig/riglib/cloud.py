"""Rented runs on Vultr: plan, up, run, down, sweep and the watchdog.

Safety rules, from the performance plan:

- every machine carries the tag `perf-rig` and `perf-rig-run-<id>`;
- deletion goes through `Vultr.delete_instance`, which refuses an untagged machine;
- a detached watchdog sweeps four hours after `cloud up`, whatever happened since;
- a sweep ends by listing the account and fails while a tagged machine remains;
- the ledger refuses a run that could take total spending past the cap.
"""

from __future__ import annotations

import json
import os
import secrets
import signal
import subprocess
import sys
import time
from pathlib import Path

from . import ledger as money
from . import procs, vultr
from .network import HERE, RigError

SYSTEM_IMAGE = "Ubuntu 24.04 LTS x64"
SWEEP_WAIT_SECONDS = 600
WATCHDOG_RETRY_SECONDS = 300
WATCHDOG_RETRIES = 24


def say(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


def loud(message):
    bar = "!" * 78
    print(f"\n{bar}\n{message}\n{bar}\n", flush=True)


def state_dir(args):
    return Path(args.ledger).expanduser().parent


def run_dir(args, run_id):
    return state_dir(args) / "runs" / run_id


def read_current(args):
    pointer = state_dir(args) / "current-run"
    if not pointer.exists():
        raise RigError("no rented run is recorded; start one with cloud up")
    return json.loads((run_dir(args, pointer.read_text().strip()) / "run.json").read_text())


def write_run(args, run):
    folder = run_dir(args, run["run_id"])
    folder.mkdir(parents=True, exist_ok=True, mode=0o700)
    scratch = folder / "run.json.tmp"
    scratch.write_text(json.dumps(run, indent=2) + "\n")
    scratch.replace(folder / "run.json")
    (state_dir(args) / "current-run").write_text(run["run_id"] + "\n")


def describe(machines, expected, worst, spent, cap):
    by_region = {}
    for machine in machines:
        by_region.setdefault(machine["region"], []).append(machine["name"])
    lines = [f"{len(machines)} machines, plan {machines[0]['plan']}, tags perf-rig and perf-rig-run-<id>:"]
    for region, names in by_region.items():
        lines.append(f"  {money.REGIONS[region]:<11} ({region}): {', '.join(names)}")
    lines.append(f"about {expected:.2f} dollars for {money.EXPECTED_RUN_HOURS} hours; at most "
                 f"{worst:.2f} if every machine lives until the watchdog fires at "
                 f"{money.WATCHDOG_SECONDS // 3600} hours")
    lines.append(f"spent so far {spent:.2f} dollars; cap {cap:.2f} dollars")
    return "\n".join(lines)


def plan(args):
    """A dry run. It needs no key and makes no request."""
    cap = money.effective_cap(args.cap)
    machines = money.machine_layout(args.validators, args.plan)
    spent, expected, worst = money.Ledger(args.ledger).check_start(machines, cap)
    print(describe(machines, expected, worst, spent, cap))
    print("dry run: nothing was created and the provider was not contacted")
    return 0


# --- watchdog -------------------------------------------------------------------------------

def start_watchdog(args, run):
    """A detached process that sweeps at the deadline. It outlives this command."""
    folder = run_dir(args, run["run_id"])
    with open(folder / "watchdog.log", "ab") as out:
        process = subprocess.Popen(
            [sys.executable, str(HERE / "rig"), "cloud", "watchdog", "--ledger", str(args.ledger),
             "--deadline-unix", str(run["watchdog_deadline_unix"])],
            stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
    return {"pid": process.pid, "start": procs.start_time(process.pid)}


def pending_watchdogs(args, now=None):
    """Watchdogs of earlier runs that are still waiting to fire."""
    now = time.time() if now is None else now
    pending = []
    for record in sorted((state_dir(args) / "runs").glob("*/run.json")):
        run = json.loads(record.read_text())
        watchdog = run.get("watchdog")
        if watchdog and now < run["watchdog_deadline_unix"] and procs.alive(watchdog):
            pending.append(run)
    return pending


def retire_watchdogs(args):
    """After a sweep found the account clean, earlier watchdogs have nothing left to do.
    Stops them by recorded PID, never this process."""
    for run in pending_watchdogs(args):
        watchdog = run["watchdog"]
        if watchdog["pid"] != os.getpid() and procs.alive(watchdog):
            os.kill(watchdog["pid"], signal.SIGTERM)
            say(f"watchdog of run {run['run_id']} retired: the account is clean")


def watchdog(args, client_factory=None, clock=time.time, sleep=time.sleep):
    """Sleep in short steps to the deadline, then sweep until the account is clean."""
    while True:
        pause = money.watchdog_sleep(clock(), args.deadline_unix)
        if pause == 0:
            break
        sleep(pause)
    say("watchdog: four hours are up; sweeping every perf-rig machine")
    for attempt in range(1, WATCHDOG_RETRIES + 1):
        try:
            client = (client_factory or default_client)()
            if sweep(args, client, sleep=sleep) == 0:
                return 0
        except RigError as error:
            say(f"watchdog: sweep attempt {attempt} failed: {error}")
        sleep(WATCHDOG_RETRY_SECONDS)
    loud("WATCHDOG GAVE UP: perf-rig machines may still be running. Run: rig cloud sweep")
    return 2


# --- sweep ----------------------------------------------------------------------------------

def default_client():
    return vultr.Vultr(vultr.key_from_environment())


def clear_machines(args, client, wait_seconds=None, sleep=time.sleep):
    """Delete every tagged machine, then list the account. Returns the machines that remain."""
    wait_seconds = SWEEP_WAIT_SECONDS if wait_seconds is None else wait_seconds
    book = money.Ledger(args.ledger)
    doomed = client.rig_instances()
    say(f"sweep: {len(doomed)} perf-rig machines to delete")
    for instance in doomed:
        try:
            client.delete_instance(instance)
            book.close({instance["id"]})
        except vultr.Refused as error:
            say(f"sweep: delete of {instance.get('label', instance['id'])} refused: {error}")
    waited = 0
    remaining = client.rig_instances()
    while remaining and waited < wait_seconds:
        sleep(10)
        waited += 10
        remaining = client.rig_instances()
    if remaining:
        labels = ", ".join(sorted(str(i.get("label", i["id"])) for i in remaining))
        loud(f"SWEEP FAILED: {len(remaining)} perf-rig machines remain and are still billed: {labels}")
    else:
        book.close()
        say("sweep: the account lists zero perf-rig machines")
    return remaining


def sweep(args, client=None, wait_seconds=None, sleep=time.sleep):
    """Delete every tagged machine and the run's access keys. Non-zero while a machine remains."""
    client = client or default_client()
    if clear_machines(args, client, wait_seconds, sleep):
        return 2
    failed = False
    for key in client.rig_ssh_keys():
        try:
            client.delete_ssh_key(key)
        except vultr.Refused as error:
            failed = True
            say(f"sweep: could not remove access key {key.get('name')}: {error}")
    for private in (state_dir(args) / "runs").glob("*/id_ed25519*"):
        private.unlink()
    retire_watchdogs(args)
    say(f"sweep: ledger total {money.Ledger(args.ledger).total():.2f} dollars")
    return 1 if failed else 0


def down(args):
    """End of a run: delete its machines and prove the account is clean."""
    return sweep(args)


# --- up -------------------------------------------------------------------------------------

def make_access_key(folder, run_id):
    private = folder / "id_ed25519"
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", f"perf-rig-run-{run_id}",
                    "-f", str(private)], check=True)
    return private, (folder / "id_ed25519.pub").read_text().strip()


def create_machines(client, book, run, machines, os_id, ssh_key_id, prices):
    """Ask for every machine. A refusal stops at once and reports how far it got."""
    for machine in machines:
        label = f"perf-rig-{run['run_id']}-{machine['name']}"
        instance = client.create_instance(region=machine["region"], plan=machine["plan"], os_id=os_id,
                                          label=label, run_id=run["run_id"], ssh_key_id=ssh_key_id)
        book.add(run["run_id"], instance["id"], label, machine["plan"],
                 money.hourly_price(machine["plan"], prices))
        machine["id"] = instance["id"]
    return machines


def rent(args, client, book, run, cap, prices, os_id, ssh_key_id, sleep=time.sleep):
    """Rent the full layout. If the provider refuses it, clear up and rent 13 validators."""
    wanted = args.validators
    for count in dict.fromkeys((wanted, min(wanted, money.FALLBACK_VALIDATORS))):
        machines = money.machine_layout(count, args.plan)
        book.check_start(machines, cap, prices)
        try:
            return create_machines(client, book, run, machines, os_id, ssh_key_id, prices)
        except vultr.Refused as error:
            say(f"the provider refused a machine at {count} validators: {error}")
            # Machines only: the access key and this run's watchdog stay for the next attempt.
            if clear_machines(args, client, sleep=sleep):
                raise RigError("the provider refused the layout and the clean-up did not finish; "
                               "run cloud sweep")
            if count > money.FALLBACK_VALIDATORS:
                loud(f"FALLING BACK TO {money.FALLBACK_VALIDATORS} VALIDATORS: the provider refused "
                     f"{count + 3} machines. Results are not comparable with a {count}-validator run. "
                     "Ask the provider for a higher limit.")
    raise RigError("the provider refused the 13-validator layout too; nothing is left running")


def up(args, client=None, sleep=time.sleep):
    cap = money.effective_cap(args.cap)
    client = client or default_client()
    book = money.Ledger(args.ledger)
    if client.rig_instances():
        raise RigError("perf-rig machines already exist; run cloud sweep before a new run")
    earlier = pending_watchdogs(args)
    if earlier:
        raise RigError(f"the watchdog of run {earlier[0]['run_id']} has not fired yet and would delete "
                       "this run's machines; run cloud sweep first")
    provider_prices = client.plan_prices()
    listed = provider_prices.get(args.plan)
    known = money.PRICES_USD_PER_HOUR.get(args.plan)
    if listed is None and known is None:
        raise RigError(f"no hourly price found for plan {args.plan}")
    prices = {args.plan: max(price for price in (listed, known) if price is not None)}
    machines = money.machine_layout(args.validators, args.plan)
    spent, expected, worst = book.check_start(machines, cap, prices)
    print(describe(machines, expected, worst, spent, cap))

    started = int(time.time())
    run = {"run_id": time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(2),
           "started_unix": started, "watchdog_deadline_unix": money.watchdog_deadline(started),
           "plan": args.plan, "requested_validators": args.validators}
    folder = run_dir(args, run["run_id"])
    folder.mkdir(parents=True, mode=0o700)
    write_run(args, run)
    # The watchdog starts before the first machine exists, so a crash below is covered.
    run["watchdog"] = start_watchdog(args, run)
    write_run(args, run)
    say(f"run {run['run_id']}; watchdog pid {run['watchdog']['pid']} sweeps at "
        f"{time.strftime('%H:%M:%S', time.localtime(run['watchdog_deadline_unix']))}")
    _, public_key = make_access_key(folder, run["run_id"])
    ssh_key_id = client.create_ssh_key(vultr.SSH_KEY_PREFIX + run["run_id"], public_key)
    os_id = client.os_id(SYSTEM_IMAGE)
    run["machines"] = rent(args, client, book, run, cap, prices, os_id, ssh_key_id, sleep)
    run["validators"] = sum(1 for machine in run["machines"] if machine["role"] == "validator")
    write_run(args, run)
    say(f"{len(run['machines'])} machines requested; waiting for addresses")
    try:
        wait_for_addresses(client, run, sleep)
        write_run(args, run)
        from . import remote  # needs ssh; kept apart from the provider logic
        remote.prepare_machines(args, run)
        write_run(args, run)
    except BaseException:
        loud(f"SETUP FAILED WITH {len(run['machines'])} MACHINES RENTED. Delete them now with: "
             "rig cloud sweep. The watchdog deletes them at the latest "
             f"{time.strftime('%H:%M:%S', time.localtime(run['watchdog_deadline_unix']))}.")
        raise
    say("machines ready. Next: rig cloud run --builds DIR[,DIR…]; then rig cloud down")
    return 0


def wait_for_addresses(client, run, sleep=time.sleep, seconds=900):
    """Wait until every machine of this run is active and has an address."""
    wanted = {machine["id"]: machine for machine in run["machines"]}
    waited = 0
    while True:
        ready = 0
        for instance in client.rig_instances():
            machine = wanted.get(instance["id"])
            address = instance.get("main_ip")
            if machine and instance.get("status") == "active" and address not in (None, "", "0.0.0.0"):
                machine["address"] = address
                ready += 1
        if ready == len(wanted):
            return
        if waited >= seconds:
            raise RigError(f"only {ready} of {len(wanted)} machines became active; run cloud sweep")
        sleep(15)
        waited += 15
