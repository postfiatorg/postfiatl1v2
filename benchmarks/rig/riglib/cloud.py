"""Rented runs on Vultr: plan, ledger-init, up, run, down, sweep and the watchdog.

One operator, one machine, one command at a time: every command holds one
exclusive lock in the state folder and refuses to start while it is held.

- A machine is the rig's only by the exact tag rule in `vultr.owner_run`.
- The watchdog is a systemd user timer started and checked before the first
  machine is asked for. It sweeps four hours later and keeps trying until the
  account is verified clean.
- "Clean" is only ever concluded from a complete, well-formed, unfiltered
  listing of the account that holds no rig machine.
- The ledger books a run's worst case before the first machine is asked for.
"""

from __future__ import annotations

import contextlib
import fcntl
import ipaddress
import json
import os
import secrets
import shutil
import subprocess
import sys
import time
from pathlib import Path

from . import ledger as money
from . import vultr
from .network import HERE, RigError, safe_env

SYSTEM_IMAGE = "Ubuntu 24.04 LTS x64"
VERIFY_SECONDS = 600
LOCK_WAIT_SECONDS = 60
BACKOFF_SECONDS = (30, 60, 120, 300, 600, 900)
UNIT_PREFIX = "perf-rig-watchdog-"
KEY_FILES = ("id_ed25519", "id_ed25519.pub", "tunnel_ed25519", "tunnel_ed25519.pub", "known_hosts")
# For the dry run's estimate only. Nothing is rented or capped on these figures.
PLAN_DOCUMENT_PRICES = {"vc2-4c-8gb": 55_000, "vc2-2c-4gb": 27_000}


def say(message):
    print(time.strftime("%H:%M:%S"), message, flush=True)


def loud(message):
    bar = "!" * 78
    print(f"\n{bar}\n{message}\n{bar}\n", flush=True)


class Home:
    """The rig's state folder: lock, ledger, and one folder per run."""

    def __init__(self, path=money.STATE_HOME):
        self.path = Path(path)

    def run_dir(self, run_id):
        vultr.run_tag(run_id)  # refuses anything that is not a run id
        return self.path / "runs" / run_id

    def read_run(self, run_id):
        try:
            run = json.loads((self.run_dir(run_id) / "run.json").read_text())
        except (OSError, ValueError):
            raise RigError(f"the record of run {run_id} cannot be read") from None
        if not isinstance(run, dict) or run.get("run_id") != run_id:
            raise RigError(f"the record of run {run_id} is damaged")
        return run

    def write_run(self, run):
        folder = self.run_dir(run["run_id"])
        folder.mkdir(parents=True, exist_ok=True, mode=0o700)
        scratch = folder / "run.json.tmp"
        scratch.write_text(json.dumps(run, indent=2) + "\n")
        scratch.replace(folder / "run.json")

    def run_ids(self):
        folder = self.path / "runs"
        if not folder.is_dir():
            return []
        return sorted(entry.name for entry in folder.iterdir() if vultr.RUN_ID.fullmatch(entry.name))

    def current(self):
        open_runs = [run for run in map(self.read_run, self.run_ids()) if not run.get("clean")]
        if len(open_runs) != 1:
            raise RigError("no single rented run is recorded; start one with cloud up")
        return open_runs[0]

    @contextlib.contextmanager
    def lock(self, wait_seconds=0, sleep=time.sleep):
        """The one lock. Yields True when held. With a wait, yields False instead of
        refusing when it could not be taken in time (the watchdog's case)."""
        self.path.mkdir(parents=True, exist_ok=True, mode=0o700)
        with open(self.path / "lock", "a") as handle:
            waited = 0
            while True:
                try:
                    fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    held = True
                    break
                except OSError:
                    if waited >= wait_seconds:
                        if wait_seconds:
                            held = False
                            break
                        raise RigError("another rig cloud command is running; wait for it to end") from None
                    sleep(5)
                    waited += 5
            yield held


class Systemd:
    """The systemd user manager, for the watchdog timer."""

    def _run(self, *command):
        return subprocess.run(command, capture_output=True, text=True, timeout=60, env=safe_env())

    def start_timer(self, unit, seconds, env_file, log, command):
        result = self._run(
            "systemd-run", "--user", "--quiet", f"--unit={unit}", f"--on-active={int(seconds)}",
            "--timer-property=AccuracySec=1s", f"--property=EnvironmentFile={env_file}",
            f"--property=StandardOutput=append:{log}", f"--property=StandardError=append:{log}",
            "--property=Restart=on-failure", "--property=RestartSec=60",
            "--setenv=PYTHONDONTWRITEBYTECODE=1", "--", *command)
        if result.returncode != 0:
            raise RigError("the watchdog timer could not be created: "
                           + vultr.sanitise(result.stderr.strip().splitlines()[-1:] or "no error text"))

    def timer_active(self, unit):
        return self._run("systemctl", "--user", "is-active", f"{unit}.timer").stdout.strip() == "active"

    def pending(self):
        """Watchdog units that are waiting to fire or are sweeping now."""
        result = self._run("systemctl", "--user", "list-units", "--all", "--plain", "--no-legend",
                           f"{UNIT_PREFIX}*")
        if result.returncode != 0:
            raise RigError("the systemd user manager did not answer; the watchdog cannot be checked")
        units = []
        for line in result.stdout.splitlines():
            fields = line.split()
            if len(fields) >= 3 and fields[0].startswith(UNIT_PREFIX) and fields[2] in ("active", "activating"):
                units.append(fields[0])
        return units

    def stop(self, unit):
        self._run("systemctl", "--user", "stop", f"{unit}.timer", f"{unit}.service")


def unit_name(run_id):
    vultr.run_tag(run_id)
    return UNIT_PREFIX + run_id


def describe(machines, price, spent, cap, source):
    by_region = {}
    for machine in machines:
        by_region.setdefault(machine["region"], []).append(machine["name"])
    count = len(machines)
    lines = [f"{count} machines, plan {machines[0]['plan']}, tags perf-rig and perf-rig-run-<id>:"]
    for region, names in by_region.items():
        lines.append(f"  {money.REGIONS[region]:<11} ({region}): {', '.join(names)}")
    lines.append(f"about {money.dollars(money.cost(count, price, money.EXPECTED_RUN_HOURS * 3600))} dollars for "
                 f"{money.EXPECTED_RUN_HOURS} hours; {money.dollars(money.reservation(count, price))} reserved "
                 "for the worst case (four hours to the watchdog plus 30 minutes of clean-up)")
    lines.append(f"price {price / 10_000:.2f} cents an hour ({source}); committed so far "
                 f"{money.dollars(spent)} dollars; cap {money.dollars(cap)} dollars")
    return "\n".join(lines)


def plan(args, home=None):
    """A dry run. It needs no key and makes no request."""
    home = home or Home()
    cap = money.effective_cap(args.cap)
    machines = money.machine_layout(args.validators, args.plan)
    with home.lock():
        book = money.Ledger(home.path)
        spent = book.committed() if book.path.exists() else 0
    price = PLAN_DOCUMENT_PRICES.get(args.plan)
    if price is None:
        raise RigError(f"no estimate for plan {args.plan}; cloud up reads the provider's price")
    print(describe(machines, price, spent, cap, "estimate from the plan document, not the provider"))
    if spent + money.reservation(len(machines), price) > cap:
        raise RigError("at that estimate the run would pass the cap; cloud up would refuse it")
    if not book.path.exists():
        print("there is no ledger yet: run rig cloud ledger-init once before cloud up")
    print("dry run: nothing was created and the provider was not contacted. cloud up reads the "
          "price from the provider and refuses without it")
    return 0


def ledger_init(args, home=None):
    home = home or Home()
    with home.lock():
        book = money.Ledger.create(home.path)
    say(f"empty ledger written to {book.path}")
    return 0


def default_client():
    return vultr.Vultr(vultr.key_from_environment())


# --- sweep ----------------------------------------------------------------------------------

def clear_and_verify(client, wait_seconds=None, sleep=time.sleep, log=say):
    """Delete every rig machine, then prove none is left.

    True only when a complete, well-formed, unfiltered listing of the account
    holds no rig machine. A refused delete, a malformed reply or a listing that
    cannot be finished all give False.
    """
    wait_seconds = VERIFY_SECONDS if wait_seconds is None else wait_seconds
    try:
        doomed = client.rig_instances()
        log(f"sweep: {len(doomed)} perf-rig machines to delete")
        for instance in doomed:
            try:
                client.delete_instance(instance["id"])
            except RigError as error:
                log(f"sweep: machine {vultr.sanitise(instance['id'])} not deleted: {error}")
        waited = 0
        while True:
            remaining = [i for i in client.inventory() if vultr.owner_run(i)]
            if not remaining:
                log("sweep: the full account listing holds zero perf-rig machines")
                return True
            if waited >= wait_seconds:
                break
            sleep(10)
            waited += 10
            for instance in remaining:  # a delete that did not take is asked again
                try:
                    client.delete_instance(instance["id"])
                except RigError:
                    pass
        labels = ", ".join(sorted(vultr.sanitise(i.get("label") or i["id"])[:40] for i in remaining))
        loud(f"SWEEP FAILED: {len(remaining)} perf-rig machines remain and are still billed: {labels}")
    except RigError as error:
        loud(f"SWEEP NOT VERIFIED: {error}")
    return False


def remove_private(folder):
    """Delete a run's private material: the named key files and its staging folder."""
    for name in KEY_FILES + ("watchdog.env",):
        (folder / name).unlink(missing_ok=True)
    shutil.rmtree(folder / "private", ignore_errors=True)


def finish_runs(home, client, systemd, stop_timers, log=say):
    """After the account was verified clean: for every recorded run, remove its access
    key at the provider and its private files here, and retire its watchdog timer."""
    failed = False
    for run_id in home.run_ids():
        try:
            run = home.read_run(run_id)
        except RigError as error:
            failed = True
            log(f"sweep: {error}")
            continue
        if run.get("clean"):
            continue
        key = run.get("ssh_key")
        if isinstance(key, dict) and isinstance(key.get("id"), str) and isinstance(key.get("fingerprint"), str):
            try:
                client.delete_ssh_key(key)
            except RigError as error:
                failed = True
                log(f"sweep: access key of run {run_id} not removed: {error}")
                continue
        remove_private(home.run_dir(run_id))
        if stop_timers:
            systemd.stop(unit_name(run_id))
        run["clean"] = True
        home.write_run(run)
        log(f"sweep: run {run_id} verified clean; its keys and private files are removed")
    return not failed


def sweep_once(home, client, systemd, stop_timers, wait_seconds=None, sleep=time.sleep):
    """One sweep. Exit code 0 only when the account is verified clean and everything
    that belonged to the runs is removed."""
    if not clear_and_verify(client, wait_seconds, sleep):
        return 2  # the watchdog stays
    code = 0
    try:
        total = money.Ledger(home.path).settle_all()
        say(f"sweep: ledger total {money.dollars(total)} dollars")
    except RigError as error:
        code = 1
        say(f"sweep: the machines are gone, but the ledger was not updated: {error}")
    if not finish_runs(home, client, systemd, stop_timers):
        code = 1
    return code


def sweep(args, home=None, client=None, systemd=None, sleep=time.sleep):
    home, systemd = home or Home(), systemd or Systemd()
    if getattr(args, "watchdog", False):
        return watchdog_sweep(home, args.run, client_factory=lambda: client or default_client(),
                              systemd=systemd, sleep=sleep)
    with home.lock():
        return sweep_once(home, client or default_client(), systemd, stop_timers=True, sleep=sleep)


def down(args, home=None, client=None, systemd=None, sleep=time.sleep):
    """End of a run: delete its machines and prove the account is clean."""
    return sweep(args, home, client, systemd, sleep)


def watchdog_sweep(home, run_id, client_factory, systemd, sleep=time.sleep, attempts=None):
    """What the timer runs. It never gives up: every failure is logged and tried again,
    with a missing ledger, a damaged record or a provider that will not answer."""
    say(f"watchdog of run {run_id}: sweeping every perf-rig machine")
    attempt = 0
    while attempts is None or attempt < attempts:
        attempt += 1
        try:
            with home.lock(wait_seconds=LOCK_WAIT_SECONDS, sleep=sleep) as held:
                if not held:
                    say("watchdog: another command holds the lock; sweeping regardless")
                code = sweep_once(home, client_factory(), systemd, stop_timers=False, sleep=sleep)
            if code != 2:
                say(f"watchdog: account verified clean on attempt {attempt}")
                return 0
        except BaseException as error:  # noqa: BLE001 - the watchdog must outlive any fault
            if isinstance(error, (KeyboardInterrupt, SystemExit)):
                raise
            say(f"watchdog: attempt {attempt} failed: {vultr.sanitise(error)}")
        pause = BACKOFF_SECONDS[min(attempt - 1, len(BACKOFF_SECONDS) - 1)]
        say(f"watchdog: not verified clean; next attempt in {pause} s")
        sleep(pause)
    return 2


# --- up -------------------------------------------------------------------------------------

def make_keys(folder):
    """Two key pairs for the run: one for the operator, one that can only open the
    clients' forwarded port on the proxy host."""
    for name, comment in (("id_ed25519", "perf-rig-operator"), ("tunnel_ed25519", "perf-rig-tunnel")):
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", comment, "-f", str(folder / name)],
                       check=True, env=safe_env(), stdin=subprocess.DEVNULL, timeout=60)
    return (folder / "id_ed25519.pub").read_text().strip()


def start_watchdog(home, run, systemd, key, seconds=money.WATCHDOG_SECONDS, command=None):
    """Create the timer and prove it is waiting. The key reaches the unit through a
    private file, never a command line."""
    folder = home.run_dir(run["run_id"])
    env_file = folder / "watchdog.env"
    handle = os.open(env_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(handle, "w") as out:
        out.write(f"{vultr.KEY_VARIABLE}={key}\n")
    unit = unit_name(run["run_id"])
    command = command or [sys.executable, str(HERE / "rig"), "cloud", "sweep", "--watchdog",
                          "--run", run["run_id"]]
    try:
        systemd.start_timer(unit, seconds, env_file, folder / "watchdog.log", command)
        if not systemd.timer_active(unit):
            raise RigError("the watchdog timer is not active; refusing to rent anything")
    except BaseException:
        env_file.unlink(missing_ok=True)  # no timer will read it
        raise
    return unit


def create_machines(client, book, run, machines, price, os_id):
    validators = sum(1 for machine in machines if machine["role"] == "validator")
    for machine in machines:
        # The layout size is in the name, so a fallback attempt never repeats a label.
        label = f"perf-rig-{run['run_id']}-{validators}v-{machine['name']}"
        book.intent(run["run_id"], label, machine["plan"], price)  # before the request
        try:
            made = client.create_instance(region=machine["region"], plan=machine["plan"], os_id=os_id,
                                          label=label, run_id=run["run_id"], ssh_key_id=run["ssh_key"]["id"])
        except vultr.Refused:
            book.withdraw(label)
            raise
        book.created(label, made["id"])
        machine["id"] = made["id"]
    return machines


def rent(args, client, book, run, price, os_id, sleep=time.sleep):
    """Rent the full layout. If the provider refuses it, clear up and rent 13 validators."""
    wanted = args.validators
    for count in dict.fromkeys((wanted, min(wanted, money.FALLBACK_VALIDATORS))):
        machines = money.machine_layout(count, args.plan)
        try:
            return create_machines(client, book, run, machines, price, os_id)
        except vultr.Refused as error:
            say(f"the provider refused a machine at {count} validators: {error}")
            if not clear_and_verify(client, sleep=sleep):
                raise RigError("the provider refused the layout and the clean-up is not verified") from None
            book.gone(run["run_id"])  # verified: the refused attempt's machines no longer exist
            if count > money.FALLBACK_VALIDATORS:
                loud(f"FALLING BACK TO {money.FALLBACK_VALIDATORS} VALIDATORS: the provider refused "
                     f"{count + 3} machines. Results are not comparable with a {count}-validator run. "
                     "Ask the provider for a higher limit.")
    raise RigError("the provider refused the 13-validator layout too")


def operator_address(text):
    try:
        address = ipaddress.ip_address(text)
    except ValueError:
        raise RigError("--operator-ip must be an IPv4 address") from None
    if address.version != 4 or address.is_loopback or address.is_unspecified or address.is_multicast:
        raise RigError("--operator-ip must be the public IPv4 address this machine reaches the internet from")
    return str(address)


def up(args, home=None, client=None, systemd=None, sleep=time.sleep, prepare=None, key=None):
    home, systemd = home or Home(), systemd or Systemd()
    with home.lock():
        return _up(args, home, client, systemd, sleep, prepare, key)


def _up(args, home, client, systemd, sleep, prepare, key):
    cap = money.effective_cap(args.cap)
    operator = operator_address(args.operator_ip)
    machines = money.machine_layout(args.validators, args.plan)
    book = money.Ledger(home.path)
    book.load()  # missing or damaged: no rental
    key = key or vultr.key_from_environment()
    client = client or vultr.Vultr(key)
    if [i for i in client.inventory() if vultr.owner_run(i)]:
        raise RigError("perf-rig machines already exist; run cloud sweep before a new run")
    if systemd.pending() or [r for r in home.run_ids() if not home.read_run(r).get("clean")]:
        raise RigError("an earlier run is not verified clean or its watchdog is pending; "
                       "run cloud sweep first")
    price = client.plan_price(args.plan)  # from the provider only
    os_id = client.os_id(SYSTEM_IMAGE)
    reserve = money.reservation(len(machines), price)
    print(describe(machines, price, book.committed(), cap, "from the provider"))

    started = int(time.time())
    run = {"run_id": time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(2),
           "started_unix": started, "watchdog_deadline_unix": started + money.WATCHDOG_SECONDS,
           "plan": args.plan, "requested_validators": args.validators, "operator_ip": operator,
           "price_microusd_per_hour": price, "clean": False}
    folder = home.run_dir(run["run_id"])
    folder.mkdir(parents=True, mode=0o700)
    home.write_run(run)
    try:
        public_key = make_keys(folder)
        # Order matters: watchdog, then the reservation, then the first request that costs money.
        run["watchdog_unit"] = start_watchdog(home, run, systemd, key)
        home.write_run(run)
        say(f"run {run['run_id']}; watchdog timer {run['watchdog_unit']} fires at "
            f"{time.strftime('%H:%M:%S', time.localtime(run['watchdog_deadline_unix']))}")
        book.reserve(run["run_id"], reserve, cap)
        run["ssh_key"] = client.create_ssh_key(f"perf-rig-run-{run['run_id']}", public_key)
        home.write_run(run)
        run["machines"] = rent(args, client, book, run, price, os_id, sleep)
        run["validators"] = sum(1 for machine in run["machines"] if machine["role"] == "validator")
        home.write_run(run)
        say(f"{len(run['machines'])} machines requested; waiting for addresses")
        wait_for_addresses(client, run, sleep)
        home.write_run(run)
        if prepare is None:
            from . import remote  # needs ssh; kept apart from the provider logic
            prepare = remote.prepare_machines
        prepare(home, run)
        home.write_run(run)
    except BaseException as error:
        loud(f"START FAILED ({vultr.sanitise(error)}). Sweeping now; the watchdog stays until the "
             "account is verified clean.")
        code = sweep_once(home, client, systemd, stop_timers=True, sleep=sleep)
        if code == 2:
            loud("THE SWEEP IS NOT VERIFIED. Machines may still be billed. Run: rig cloud sweep")
        raise
    say("machines ready. Next: rig cloud run --builds DIR[,DIR…]; then rig cloud down")
    return 0


def wait_for_addresses(client, run, sleep=time.sleep, seconds=900):
    """Wait until every machine of this run is active, still ours and has an address."""
    waited = 0
    while True:
        ready = 0
        for machine in run["machines"]:
            current = client.instance(machine["id"])
            if current is None or vultr.owner_run(current) != run["run_id"]:
                raise RigError(f"{machine['name']} is no longer this run's machine")
            address = current.get("main_ip")
            if current.get("status") == "active" and valid_address(address):
                machine["address"] = address
                ready += 1
        if ready == len(run["machines"]):
            return
        if waited >= seconds:
            raise RigError(f"only {ready} of {len(run['machines'])} machines became active")
        sleep(15)
        waited += 15


def valid_address(text):
    try:
        address = ipaddress.ip_address(text)
    except (ValueError, TypeError):
        return False
    return address.version == 4 and not (address.is_unspecified or address.is_loopback)


def verify_run(client, run):
    """Before any SSH: every recorded machine must still exist at the provider under
    its recorded id, with this run's tags and the recorded address."""
    for machine in run.get("machines") or []:
        current = client.instance(machine.get("id", ""))
        if (current is None or vultr.owner_run(current) != run["run_id"]
                or not valid_address(machine.get("address")) or current.get("main_ip") != machine["address"]):
            raise RigError(f"{machine.get('name')} does not match the provider's record any more; "
                           "nothing was contacted. Run cloud sweep")
    if not run.get("machines"):
        raise RigError("the run records no machines")


def run_series(args, home=None, client=None, runner=None):
    """`cloud run`: check the machines with the provider, then install and measure."""
    home = home or Home()
    with home.lock():
        run = home.current()
        verify_run(client or default_client(), run)
        if runner is None:
            from . import remote
            runner = remote.run_builds
        return runner(args, home, run)
