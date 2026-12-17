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
SETTLE_LISTINGS = 3
SETTLE_SPACING_SECONDS = 60
RETIRED = "retired"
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

    def lingering(self):
        """Whether this user's services keep running with no session open."""
        user = os.environ.get("USER") or str(os.getuid())
        return self._run("loginctl", "show-user", user, "-p", "Linger").stdout.strip() == "Linger=yes"

    def start_timer(self, unit, deadline_unix, env_file, log, command):
        """A timer for an absolute moment, given in UTC, so that nothing that happens to
        this machine's uptime moves it."""
        moment = time.strftime("%Y-%m-%d %H:%M:%S UTC", time.gmtime(deadline_unix))
        result = self._run(
            "systemd-run", "--user", "--quiet", f"--unit={unit}", f"--on-calendar={moment}",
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


def describe(machines, price, spent, cap, source, reserve):
    by_region = {}
    for machine in machines:
        by_region.setdefault(machine["region"], []).append(machine["name"])
    count = len(machines)
    lines = [f"{count} machines, plan {machines[0]['plan']}, tags perf-rig and perf-rig-run-<id>:"]
    for region, names in by_region.items():
        lines.append(f"  {money.REGIONS[region]:<11} ({region}): {', '.join(names)}")
    lines.append(f"about {money.dollars(money.cost(count, price, money.EXPECTED_RUN_HOURS * 3600))} dollars for "
                 f"{money.EXPECTED_RUN_HOURS} hours; {money.dollars(reserve)} reserved for the worst case "
                 "(five billed hours: four to the watchdog, the clean-up, and a fallback attempt if one is possible)")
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
    reserve = money.run_reservation(args.validators, args.plan, price)
    print(describe(machines, price, spent, cap, "estimate from the plan document, not the provider", reserve))
    if spent + reserve > cap:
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
            remaining = client.rig_instances()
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


def open_runs(home, log=say):
    """Records of the runs not yet verified clean. An unreadable record counts as open."""
    runs, damaged = [], False
    for run_id in home.run_ids():
        try:
            run = home.read_run(run_id)
        except RigError as error:
            damaged = True
            log(f"sweep: {error}")
            continue
        if not run.get("clean"):
            runs.append(run)
    return runs, damaged


def needs_settling(home, runs):
    """True when a create request may have taken effect without the rig knowing: a run
    recorded an unknown outcome, or the ledger holds a machine asked for and never confirmed."""
    if any(run.get("unknown_create") for run in runs):
        return True
    try:
        return bool(money.Ledger(home.path).unconfirmed())
    except RigError:
        return True  # the ledger cannot say, so assume it


def settle(client, sleep=time.sleep, log=say):
    """After an unknown create outcome one clean listing proves little: the machine may
    appear late. Require several clean listings, spaced apart, and delete what appears."""
    for check in range(1, SETTLE_LISTINGS + 1):
        sleep(SETTLE_SPACING_SECONDS)
        if not clear_and_verify(client, 0, sleep, log) or client.rig_instances():
            log(f"sweep: settling listing {check} of {SETTLE_LISTINGS} was not clean")
            return False
    log(f"sweep: {SETTLE_LISTINGS} further listings {SETTLE_SPACING_SECONDS} s apart were clean")
    return True


def still_present(client, runs, log=say):
    """Ids of machines created without the rig's tags that the provider still has.
    They are never deleted here; they are only ever looked up by id."""
    present = []
    for run in runs:
        for instance_id in run.get("unresolved") or []:
            try:
                if client.instance(instance_id) is not None:
                    present.append(instance_id)
            except RigError as error:
                log(f"sweep: machine {vultr.sanitise(instance_id)} could not be looked up: {error}")
                present.append(instance_id)
    return present


def remove_private(folder, keep_env=False):
    """Delete a run's private material: the named key files and its staging folder.
    Returns the paths that are still there afterwards."""
    targets = [folder / name for name in KEY_FILES + (() if keep_env else ("watchdog.env",))]
    for path in targets:
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass
    stage = folder / "private"
    if stage.exists():
        try:
            shutil.rmtree(stage)
        except OSError:
            pass
    return [str(path) for path in (*targets, stage) if path.exists()]


def finish_run(home, run, client, systemd, stop_timer, log=say):
    """After the account was verified clean, under the lock: remove one run's access key
    at the provider and its private files here, and retire its watchdog timer.

    Every step is tried whatever the others did. The run is marked clean only when
    all of them succeeded; otherwise what is left is recorded and tried again by
    the next sweep.
    """
    run_id, pending = run["run_id"], []
    key = run.get("ssh_key")
    if isinstance(key, dict) and isinstance(key.get("id"), str) and isinstance(key.get("fingerprint"), str):
        try:
            client.delete_ssh_key(key)
        except RigError as error:
            pending.append("provider access key")
            log(f"sweep: access key of run {run_id} not removed at the provider: {error}")
    if stop_timer:
        systemd.stop(unit_name(run_id))  # before its key file goes
    left = remove_private(home.run_dir(run_id))
    if left:
        pending.append("local private files")
        log(f"sweep: could not delete {', '.join(left)}")
    run["cleanup_pending"] = pending
    run["clean"] = not pending
    home.write_run(run)
    if run["clean"]:
        log(f"sweep: run {run_id} verified clean; its keys and private files are removed")
    return run["clean"]


def sweep_once(home, client, systemd, only_run=None, wait_seconds=None, sleep=time.sleep):
    """One full sweep, to be called with the lock held.

    0: the account is verified clean and everything that belonged to the runs is removed.
    1: the machines are gone, but some clean-up is left; it is recorded and tried again.
    2: not verified clean, or a machine created without tags still exists. The watchdog stays.

    `only_run` is the watchdog's own run: it finishes that run alone and stops no timer,
    so another run's pending timer keeps the files it needs.
    """
    if not clear_and_verify(client, wait_seconds, sleep):
        return 2
    runs, damaged = open_runs(home)
    if needs_settling(home, runs) and not settle(client, sleep):
        return 2
    unresolved = still_present(client, runs)
    if unresolved:
        loud(f"MACHINES WITHOUT THE RIG'S TAGS STILL EXIST AND ARE BILLED: {', '.join(unresolved)}. "
             "The rig will not delete them. Remove them by hand, then run: rig cloud sweep")
    code = 2 if unresolved else (1 if damaged else 0)
    try:
        total = money.Ledger(home.path).settle_all(unresolved)
        say(f"sweep: ledger total {money.dollars(total)} dollars")
    except RigError as error:
        code = max(code, 1)
        say(f"sweep: the machines are gone, but the ledger was not updated: {error}")
    for run in runs:
        if only_run is not None and run["run_id"] != only_run:
            continue
        if set(run.get("unresolved") or []) & set(unresolved):
            continue  # its watchdog and its key file stay until those machines are gone
        run["unresolved"], run["unknown_create"] = [], False
        if not finish_run(home, run, client, systemd, stop_timer=only_run is None):
            code = max(code, 1)
    return code


def sweep(args, home=None, client=None, systemd=None, sleep=time.sleep):
    home, systemd = home or Home(), systemd or Systemd()
    if getattr(args, "watchdog", False):
        return watchdog_sweep(home, args.run, client_factory=lambda: client or default_client(),
                              systemd=systemd, sleep=sleep)
    with home.lock():
        return sweep_once(home, client or default_client(), systemd, sleep=sleep)


def down(args, home=None, client=None, systemd=None, sleep=time.sleep):
    """End of a run: delete its machines and prove the account is clean."""
    return sweep(args, home, client, systemd, sleep)


def retire(home, run_id):
    """A durable mark that this run must ask for no more machines."""
    folder = home.run_dir(run_id)
    folder.mkdir(parents=True, exist_ok=True, mode=0o700)
    (folder / RETIRED).write_text(time.strftime("%Y-%m-%dT%H:%M:%SZ\n", time.gmtime()))


def may_create(home, run, now=None):
    """Checked immediately before every create request: the run is not retired and its
    deadline has not passed."""
    if (home.run_dir(run["run_id"]) / RETIRED).exists():
        raise RigError("this run was retired by its watchdog; no more machines are asked for")
    if (time.time() if now is None else now) >= run["watchdog_deadline_unix"]:
        raise RigError("this run's deadline has passed; no more machines are asked for")


def watchdog_sweep(home, run_id, client_factory, systemd, sleep=time.sleep, attempts=None):
    """What the timer runs. It never gives up: every failure is logged and tried again,
    with a missing ledger, a damaged record or a provider that will not answer.

    It first retires its run, so a `cloud up` still running asks for nothing more.
    With the lock it does a full sweep. Without the lock, because another command
    holds it, it only deletes machines: it settles nothing, removes no credential
    and marks nothing clean, and it comes back until it can finish under the lock.
    """
    say(f"watchdog of run {run_id}: sweeping every perf-rig machine")
    attempt = 0
    while attempts is None or attempt < attempts:
        attempt += 1
        try:
            retire(home, run_id)
            with home.lock(wait_seconds=LOCK_WAIT_SECONDS, sleep=sleep) as held:
                if held:
                    code = sweep_once(home, client_factory(), systemd, only_run=run_id, sleep=sleep)
                    if code == 0:
                        say(f"watchdog: account verified clean on attempt {attempt}")
                        return 0
                    say(f"watchdog: sweep ended with code {code}; not finished")
                else:
                    say("watchdog: another command holds the lock; deleting machines only")
                    clear_and_verify(client_factory(), sleep=sleep)
        except BaseException as error:  # noqa: BLE001 - the watchdog must outlive any fault
            if isinstance(error, (KeyboardInterrupt, SystemExit)):
                raise
            say(f"watchdog: attempt {attempt} failed: {vultr.sanitise(error)}")
        pause = BACKOFF_SECONDS[min(attempt - 1, len(BACKOFF_SECONDS) - 1)]
        say(f"watchdog: not finished; next attempt in {pause} s")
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


def start_watchdog(home, run, systemd, key, command=None):
    """Create the timer for the run's recorded deadline and prove it is waiting. The key
    reaches the unit through a private file, never a command line."""
    if not systemd.lingering():
        raise RigError("user lingering is off, so the watchdog would die with the session; "
                       "enable it with `loginctl enable-linger` first")
    folder = home.run_dir(run["run_id"])
    env_file = folder / "watchdog.env"
    handle = os.open(env_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(handle, "w") as out:
        out.write(f"{vultr.KEY_VARIABLE}={key}\n")
    unit = unit_name(run["run_id"])
    command = command or [sys.executable, str(HERE / "rig"), "cloud", "sweep", "--watchdog",
                          "--run", run["run_id"]]
    try:
        systemd.start_timer(unit, run["watchdog_deadline_unix"], env_file, folder / "watchdog.log", command)
        if not systemd.timer_active(unit):
            raise RigError("the watchdog timer is not active; refusing to rent anything")
    except BaseException:
        env_file.unlink(missing_ok=True)  # no timer will read it
        raise
    return unit


def create_machines(home, client, book, run, machines, price, os_id):
    validators = sum(1 for machine in machines if machine["role"] == "validator")
    for machine in machines:
        # The layout size is in the name, so a fallback attempt never repeats a label.
        label = f"perf-rig-{run['run_id']}-{validators}v-{machine['name']}"
        may_create(home, run)                                      # retired or past the deadline: stop
        book.intent(run["run_id"], label, machine["plan"], price)  # before the request
        try:
            made = client.create_instance(region=machine["region"], plan=machine["plan"], os_id=os_id,
                                          label=label, run_id=run["run_id"], ssh_key_id=run["ssh_key"]["id"])
        except vultr.Refused:
            book.withdraw(label)  # a definite no: that machine does not exist
            raise
        except vultr.Untagged as error:
            # It exists and is not provably ours. Keep its id and its cost until it is gone.
            book.created(label, error.instance_id)
            run.setdefault("unresolved", []).append(error.instance_id)
            home.write_run(run)
            raise
        except BaseException:
            # Unknown outcome: the intent stays in the ledger, and the sweep must settle.
            run["unknown_create"] = True
            home.write_run(run)
            raise
        book.created(label, made["id"])
        machine["id"] = made["id"]
    return machines


def rent(args, home, client, book, run, price, os_id, cap, sleep=time.sleep):
    """Rent the full layout. Only if the provider definitely refuses it, clear up,
    check the money again and rent 13 validators."""
    full = money.machine_layout(args.validators, args.plan)
    try:
        return create_machines(home, client, book, run, full, price, os_id)
    except vultr.Refused as error:
        say(f"the provider refused a machine at {args.validators} validators: {error}")
    fallback = money.fallback_layout(args.validators, args.plan)
    if not clear_and_verify(client, sleep=sleep):
        raise RigError("the provider refused the layout and the clean-up is not verified")
    book.gone(run["run_id"])  # verified: the refused attempt's machines no longer exist
    if fallback is None:
        raise RigError("the provider refused the layout; nothing is left running")
    # The cap again, with what the refused attempt really cost.
    if book.committed() > cap or money.reservation(len(fallback), price) + \
            book.run_cost(run["run_id"]) > book.reserved(run["run_id"]):
        raise RigError("the fallback would pass the reservation or the cap; not started")
    loud(f"FALLING BACK TO {money.FALLBACK_VALIDATORS} VALIDATORS: the provider refused "
         f"{len(full)} machines. Results are not comparable with a {args.validators}-validator run. "
         "Ask the provider for a higher limit.")
    try:
        return create_machines(home, client, book, run, fallback, price, os_id)
    except vultr.Refused as error:
        raise RigError(f"the provider refused the 13-validator layout too: {error}") from None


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
    if client.rig_instances():
        raise RigError("perf-rig machines already exist; run cloud sweep before a new run")
    if systemd.pending() or [r for r in home.run_ids() if not home.read_run(r).get("clean")]:
        raise RigError("an earlier run is not verified clean or its watchdog is pending; "
                       "run cloud sweep first")
    price = client.plan_price(args.plan)  # from the provider only
    os_id = client.os_id(SYSTEM_IMAGE)
    reserve = money.run_reservation(args.validators, args.plan, price)
    print(describe(machines, price, book.committed(), cap, "from the provider", reserve))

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
        run["machines"] = rent(args, home, client, book, run, price, os_id, cap, sleep)
        run["validators"] = sum(1 for machine in run["machines"] if machine["role"] == "validator")
        home.write_run(run)
        say(f"{len(run['machines'])} machines requested; waiting for addresses")
        wait_for_addresses(client, run, sleep)
        home.write_run(run)
        if prepare is None:
            from . import remote  # needs ssh; kept apart from the provider logic
            prepare = remote.prepare_machines
        prepare(home, run, client)
        home.write_run(run)
    except BaseException as error:
        loud(f"START FAILED ({vultr.sanitise(error)}). Sweeping now; the watchdog stays until the "
             "account is verified clean.")
        code = sweep_once(home, client, systemd, sleep=sleep)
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
    """Every recorded machine must still exist at the provider under its recorded id,
    with this run's tags and the recorded address."""
    if not run.get("machines"):
        raise RigError("the run records no machines")
    guard = vultr.Guard(client, run)
    for machine in run["machines"]:
        if not valid_address(machine.get("address")):
            raise RigError(f"{machine.get('name')} has no usable address recorded")
        guard(machine["address"])


def run_series(args, home=None, client=None, runner=None):
    """`cloud run`: check the machines with the provider, then install and measure."""
    home = home or Home()
    with home.lock():
        run = home.current()
        client = client or default_client()
        verify_run(client, run)
        if runner is None:
            from . import remote
            runner = remote.run_builds
        return runner(args, home, run, client)
