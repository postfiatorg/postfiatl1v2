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
import re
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
RETIRED = "retired"
VERSION = "perf-rig 1"
ID_SHAPE = re.compile(r"[A-Za-z0-9-]{8,64}")
LOCK_WAIT_SECONDS = 60
BACKOFF_SECONDS = (30, 60, 120, 300, 600, 900)
UNIT_PREFIX = "perf-rig-watchdog-"
KEY_FILES = ("id_ed25519", "id_ed25519.pub", "tunnel_ed25519", "tunnel_ed25519.pub", "known_hosts")
# For the dry run's estimate only. Nothing is rented or capped on these figures.
PLAN_DOCUMENT_PRICES = {"vc2-4c-8gb": 55_000, "vc2-2c-4gb": 27_000, "vhp-12c-24gb-amd": 197_000}
# What the provider says when the account already holds as many machines as it may.
# A smaller layout would be refused for the same reason, so no fallback is tried.
INSTANCE_LIMIT_TEXT = "maximum number of active instances"


def say(message):
    try:
        print(time.strftime("%H:%M:%S"), message, flush=True)
    except OSError:
        pass  # a full disk under the log must not stop a sweep


def loud(message):
    bar = "!" * 78
    say(f"\n{bar}\n{message}\n{bar}\n")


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


def describe(machines, placement, spent, cap, source, reserve):
    by_region = {}
    for machine in machines:
        by_region.setdefault(machine["region"], []).append(machine["name"])
    plans = {}
    for machine in machines:
        plans[machine["plan"]] = plans.get(machine["plan"], 0) + 1
    hourly = sum(machine["price"] for machine in machines)
    lines = [f"{len(machines)} machines ({', '.join(f'{n} x {plan}' for plan, n in plans.items())}), "
             "tags perf-rig and perf-rig-run-<id>:"]
    for region, names in by_region.items():
        lines.append(f"  {money.REGIONS[region]:<11} ({region}): {', '.join(names)}")
    for host in sorted({entry["host"] for entry in placement or []}):
        here = [entry for entry in placement if entry["host"] == host]
        lines.append(f"  {host}: " + ", ".join(
            f"{entry['name']} on cores {entry['cores'][0]}-{entry['cores'][-1]}" for entry in here))
    lines.append(f"about {money.dollars(hourly * money.EXPECTED_RUN_HOURS)} dollars for "
                 f"{money.EXPECTED_RUN_HOURS} hours; {money.dollars(reserve)} reserved for the worst case "
                 f"({money.RESERVED_HOURS} billed hours for every machine, and for a fallback attempt "
                 "if one is possible)")
    lines.append(f"{money.dollars(hourly)} dollars an hour in all ({source}); committed so far "
                 f"{money.dollars(spent)} dollars; a run starts only while committed plus reserved stays "
                 f"within {money.dollars(cap)} dollars (hard cap {money.dollars(money.HARD_CAP)})")
    return "\n".join(lines)


def layouts_for(args, host_plan=None, host_cores=None):
    """(machines, placement or None, fallback machines or None) for the layout asked for."""
    proxy = getattr(args, "proxy_region", None)
    if getattr(args, "packed", False):
        machines, placement = money.packed_layout(
            args.validators, args.plan, host_plan or getattr(args, "host_plan", None) or money.HOST_PLAN,
            host_cores or money.HOST_CORES, proxy)
        return machines, placement, None  # a smaller fallback would not be the layout asked for
    return (money.machine_layout(args.validators, args.plan, proxy), None,
            money.fallback_layout(args.validators, args.plan, proxy))


def plan(args, home=None):
    """A dry run. It needs no key and makes no request."""
    home = home or Home()
    cap = money.effective_cap(args.cap)
    machines, placement, fallback = layouts_for(args)
    with home.lock():
        book = money.Ledger(home.path)
        spent = book.committed() if book.path.exists() else 0
    for machine in [*machines, *(fallback or [])]:
        if machine["plan"] not in PLAN_DOCUMENT_PRICES:
            raise RigError(f"no estimate for plan {machine['plan']}; cloud up reads the provider's price")
        machine["price"] = PLAN_DOCUMENT_PRICES[machine["plan"]]
    reserve = money.reservation(machines) + money.reservation(fallback or [])
    print(describe(machines, placement, spent, cap, "estimate from the plan document, not the provider",
                   reserve))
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


def same_account(client, runs, log=say):
    """Whether the key in use belongs to the provider account each open run was rented on.
    A run rented before any machine was asked for has no account on record and passes."""
    for run in runs:
        account = run.get("account")
        if not isinstance(account, dict):
            continue
        try:
            matches = (client.account_identity() == account.get("identity")
                       and client.key_hash(account.get("salt", "")) == account.get("key_hash"))
        except RigError as error:
            log(f"sweep: the provider account could not be checked: {error}")
            return False
        if not matches:
            return False
    return True


def ambiguous(run):
    """Create requests of a run whose outcome the rig never learned."""
    return [entry for entry in run.get("creates") or [] if entry.get("state") in ("intent", "unknown")]


def run_machine_ids(home, runs, log=say):
    """Every machine id on record for each open run: from its own file and from the
    ledger. Returns ({run id: ids}, whether the ledger could be read)."""
    ids = {run["run_id"]: {entry["id"] for entry in run.get("creates") or []
                           if isinstance(entry.get("id"), str)} for run in runs}
    try:
        for machine in money.Ledger(home.path).load()["machines"]:
            if machine["id"] is not None and machine["gone_unix"] is None and machine["run_id"] in ids:
                ids[machine["run_id"]].add(machine["id"])
        return ids, True
    except RigError as error:
        log(f"sweep: the ledger cannot name the machines: {error}")
        return ids, False


def still_present(client, ids, log=say):
    """The ids the provider still has. An id counts as gone only when it is missing from
    the full listing and a lookup by that id answers not-found. Nothing is deleted here."""
    try:
        listed = {record["id"] for record in client.inventory()}
    except RigError as error:
        log(f"sweep: the account listing failed: {error}")
        return set(ids)
    present = set()
    for instance_id in sorted(ids):
        try:
            if instance_id in listed or client.instance(instance_id) is not None:
                present.add(instance_id)
        except RigError as error:
            log(f"sweep: machine {vultr.sanitise(instance_id)} could not be looked up: {error}")
            present.add(instance_id)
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
    """After the account was verified clean and every machine of the run confirmed gone,
    under the lock: remove the run's access key at the provider and its private files
    here, and retire its watchdog timer.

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
        try:
            systemd.stop(unit_name(run_id))  # before its key file goes
        except (RigError, OSError, subprocess.SubprocessError) as error:
            pending.append("watchdog timer")
            log(f"sweep: the watchdog timer of run {run_id} could not be stopped: {vultr.sanitise(error)}")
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

    0: the account is verified clean, every machine on record is confirmed gone by id,
       and everything that belonged to the runs is removed.
    1: the machines are gone, but some clean-up is left; it is recorded and tried again.
    2: not verified. The watchdog stays, and nothing of that run is settled.

    `only_run` is the watchdog's own run: it finishes that run alone and stops no timer.
    """
    runs, damaged = open_runs(home)
    if not same_account(client, runs):
        loud("WRONG PROVIDER ACCOUNT: the key in use is not the one this run was rented with. "
             "Nothing was deleted or settled. Use the run's own key and run: rig cloud sweep")
        return 2
    if not clear_and_verify(client, wait_seconds, sleep):
        return 2
    ids, ledger_read = run_machine_ids(home, runs)
    present = still_present(client, set().union(*ids.values()) if ids else set())
    blocked = set()
    for run in runs:
        here = sorted(ids[run["run_id"]] & present)
        if here:
            blocked.add(run["run_id"])
            loud(f"MACHINES OF RUN {run['run_id']} STILL EXIST WITHOUT THE RIG'S EXACT TAGS AND ARE BILLED: "
                 f"{', '.join(here)}. The rig will not delete them. Remove them by hand, then run: rig cloud sweep")
        unknown = ambiguous(run)
        if unknown:
            blocked.add(run["run_id"])
            labels = ", ".join(vultr.sanitise(entry.get("label")) for entry in unknown)
            loud(f"RUN {run['run_id']} HAS {len(unknown)} CREATE REQUEST(S) WITH AN UNKNOWN OUTCOME ({labels}). "
                 "Look for such a machine at the provider, then run: rig cloud resolve --run "
                 f"{run['run_id']} --instance ID   or   --none")
    code = 2 if blocked else (1 if damaged or not ledger_read else 0)
    try:
        total = money.Ledger(home.path).settle_all(keep_ids=present, keep_runs=blocked)
        say(f"sweep: ledger total {money.dollars(total)} dollars")
    except RigError as error:
        code = max(code, 1)
        say(f"sweep: the ledger was not updated: {error}")
    for run in runs:
        if run["run_id"] in blocked or (only_run is not None and run["run_id"] != only_run):
            continue  # its watchdog and its key file stay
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


def resolve(args, home=None):
    """The operator's answer to a create request whose outcome the rig never learned,
    given after looking at the provider. Nothing closes such a request by itself."""
    home = home or Home()
    if (args.instance is None) == (not args.none):
        raise RigError("give exactly one of --instance ID and --none")
    with home.lock():
        run = home.read_run(args.run)
        unknown = ambiguous(run)
        if not unknown:
            raise RigError(f"run {args.run} has no create request with an unknown outcome")
        entry = unknown[0]
        if args.none:
            entry["state"] = "resolved-none"
        else:
            if not isinstance(args.instance, str) or not ID_SHAPE.fullmatch(args.instance):
                raise RigError("--instance is not a machine id")
            entry.update(state="resolved-id", id=args.instance)
            # The machine stays on the books. It is deleted only if it carries the rig's exact
            # tags; either way the run stays open until a lookup by this id shows it gone.
            money.Ledger(home.path).created(entry["label"], args.instance)
        home.write_run(run)
    say(f"run {args.run}: request {vultr.sanitise(entry.get('label'))} recorded as {entry['state']}; "
        f"{len(unknown) - 1} still unknown. Next: rig cloud sweep")
    return 0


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


def watchdog_attempt(home, run_id, client_factory, systemd, sleep):
    """One try. Deleting machines never depends on the state folder being writable."""
    try:
        retire(home, run_id)  # so a `cloud up` still running asks for nothing more
    except BaseException as error:  # noqa: BLE001 - a full disk must not stop the deletion
        if isinstance(error, (KeyboardInterrupt, SystemExit)):
            raise
        say(f"watchdog: the run could not be marked retired: {vultr.sanitise(error)}")
    entered = False
    try:
        with home.lock(wait_seconds=LOCK_WAIT_SECONDS, sleep=sleep) as held:
            entered = True
            if held:
                return sweep_once(home, client_factory(), systemd, only_run=run_id, sleep=sleep)
            say("watchdog: another command holds the lock; deleting machines only")
    except OSError as error:
        if entered:
            raise
        say(f"watchdog: the lock could not be taken ({vultr.sanitise(error)}); deleting machines only")
    # Without the lock: delete, and settle nothing, remove no credential, mark nothing clean.
    clear_and_verify(client_factory(), sleep=sleep)
    return 2


def watchdog_sweep(home, run_id, client_factory, systemd, sleep=time.sleep, attempts=None):
    """What the timer runs. It never gives up: every failure is logged and tried again,
    with a missing ledger, a damaged record, a full disk or a provider that will not answer.
    It ends only after a full sweep under the lock that returned 0."""
    say(f"watchdog of run {run_id}: sweeping every perf-rig machine")
    attempt = 0
    while attempts is None or attempt < attempts:
        attempt += 1
        try:
            code = watchdog_attempt(home, run_id, client_factory, systemd, sleep)
            if code == 0:
                say(f"watchdog: account verified clean on attempt {attempt}")
                return 0
            say(f"watchdog: sweep ended with code {code}; not finished")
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


def copy_watchdog_code(folder):
    """Put the rig's own code beside the run's record and prove the copy starts, so that
    a later change of this checkout cannot break the watchdog. Returns the copied entry script."""
    target = folder / "watchdog-code"
    target.mkdir(mode=0o700)
    (target / "riglib").mkdir(mode=0o700)
    shutil.copy2(HERE / "rig", target / "rig")
    for source in sorted((HERE / "riglib").glob("*.py")):
        shutil.copy2(source, target / "riglib" / source.name)
    check = subprocess.run([sys.executable, str(target / "rig"), "--version"], capture_output=True,
                           text=True, timeout=60, env=safe_env())
    if check.returncode != 0 or VERSION not in check.stdout:
        raise RigError("the copy of the rig made for the watchdog does not start; refusing to rent anything")
    return target / "rig"


def start_watchdog(home, run, systemd, key, command=None):
    """Create the timer for the run's recorded deadline and prove it is waiting. The key
    reaches the unit through a private file, never a command line. The timer runs a
    copy of the rig kept in the run's own folder."""
    if not systemd.lingering():
        raise RigError("user lingering is off, so the watchdog would die with the session; "
                       "enable it with `loginctl enable-linger` first")
    folder = home.run_dir(run["run_id"])
    entry = copy_watchdog_code(folder)
    env_file = folder / "watchdog.env"
    handle = os.open(env_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(handle, "w") as out:
        out.write(f"{vultr.KEY_VARIABLE}={key}\n")
    unit = unit_name(run["run_id"])
    command = command or [sys.executable, str(entry), "cloud", "sweep", "--watchdog", "--run", run["run_id"]]
    try:
        systemd.start_timer(unit, run["watchdog_deadline_unix"], env_file, folder / "watchdog.log", command)
        if not systemd.timer_active(unit):
            raise RigError("the watchdog timer is not active; refusing to rent anything")
    except BaseException:
        env_file.unlink(missing_ok=True)  # no timer will read it
        raise
    return unit


def create_machines(home, client, book, run, machines, os_id):
    """Ask for each machine. The run's file is rewritten (one write, one rename) before
    each request with the intent and after it with the outcome and the machine's id."""
    validators = sum(1 for machine in machines if machine["role"] == "validator")
    for machine in machines:
        # The layout size is in the name, so a fallback attempt never repeats a label.
        label = f"perf-rig-{run['run_id']}-{validators}v-{machine['name']}"
        may_create(home, run)                                      # retired or past the deadline: stop
        entry = {"label": label, "region": machine["region"], "price": machine["price"],
                 "state": "intent", "id": None}
        run.setdefault("creates", []).append(entry)
        home.write_run(run)                                        # before the request
        book.intent(run["run_id"], label, machine["plan"], machine["price"])
        try:
            made = client.create_instance(region=machine["region"], plan=machine["plan"], os_id=os_id,
                                          label=label, run_id=run["run_id"], ssh_key_id=run["ssh_key"]["id"])
        except vultr.Refused:
            entry["state"] = "refused"                             # a definite no: it does not exist
            home.write_run(run)
            book.withdraw(label)
            raise
        except vultr.Untagged as error:
            # It exists and is not provably ours. Its id and its cost stay until it is gone.
            entry.update(state="untagged", id=error.instance_id)
            home.write_run(run)
            book.created(label, error.instance_id)
            raise
        except BaseException:
            entry["state"] = "unknown"                             # only the operator can close this
            home.write_run(run)
            say(f"the outcome of the request for {label} is unknown")
            raise
        entry.update(state="created", id=made["id"])
        home.write_run(run)                                        # after it, with the id
        book.created(label, made["id"])
        machine["id"] = made["id"]
    return machines


def rent(args, home, client, book, run, layouts, os_id, limit, sleep=time.sleep):
    """Rent the full layout. Only if the provider definitely refuses it: clear up, confirm
    every machine of the refused attempt gone by id, check the money again, rent 13 validators."""
    full, fallback = layouts
    try:
        return create_machines(home, client, book, run, full, os_id)
    except vultr.Refused as error:
        say(f"the provider refused a machine at {args.validators} validators: {error}")
        if INSTANCE_LIMIT_TEXT in str(error).lower():
            raise RigError("the account has reached its machine limit, which a smaller layout cannot "
                           "get round; no fallback is tried") from None
    made = {entry["id"] for entry in run.get("creates") or [] if isinstance(entry.get("id"), str)}
    if not clear_and_verify(client, sleep=sleep) or still_present(client, made):
        raise RigError("the provider refused the layout and the clean-up is not confirmed for every machine")
    book.gone(run["run_id"])  # each one confirmed gone by id
    if fallback is None:
        raise RigError("the provider refused the layout; nothing is left running")
    # The money again, with what the refused attempt really cost.
    if book.committed() > limit or money.reservation(fallback) + \
            book.run_cost(run["run_id"]) > book.reserved(run["run_id"]):
        raise RigError("the fallback would pass the reservation or the limit; not started")
    loud(f"FALLING BACK TO {money.FALLBACK_VALIDATORS} VALIDATORS: the provider refused "
         f"{len(full)} machines. Results are not comparable with a {args.validators}-validator run. "
         "Ask the provider for a higher limit.")
    try:
        return create_machines(home, client, book, run, fallback, os_id)
    except vultr.Refused as error:
        raise RigError(f"the provider refused the 13-validator layout too: {error}") from None


def reconcile(home, book):
    """Before any money is reserved: the ledger must account for every machine the run
    files name, and must not hold a settled run that never had a machine."""
    data = book.load()
    known = {machine["id"] for machine in data["machines"] if machine["id"] is not None}
    with_machines = {machine["run_id"] for machine in data["machines"]}
    for entry in data["runs"]:
        if entry["settled"] and entry["run_id"] not in with_machines:
            raise RigError(f"the ledger holds settled run {entry['run_id']} without any machine; "
                           "repair the ledger by hand before any rental")
    for run_id in home.run_ids():
        run = home.read_run(run_id)
        named = {entry.get("id") for entry in (run.get("creates") or []) + (run.get("machines") or [])}
        missing = sorted(identity for identity in named if isinstance(identity, str) and identity not in known)
        if missing:
            raise RigError(f"run {run_id} names machines the ledger does not account for "
                           f"({', '.join(missing)}); repair the ledger by hand before any rental")


MAX_HOST_PRICE = 500_000  # millionths of a dollar an hour; a dearer host is never chosen


def choose_host_plan(args, client):
    """The plan for the packed layout's hosts: the one asked for, or else the cheapest one
    that has the cores and memory for the fullest host and can be ordered today in every
    region that gets a host. Returns (plan, cores, {region: orderable plans})."""
    cores, memory = money.packed_needs(args.validators)
    regions = sorted(set(money.region_spread(args.validators)))
    stock = {region: client.available_plans(region) for region in regions}
    specs = client.plan_specs()
    asked = getattr(args, "host_plan", None)
    candidates = [asked] if asked else sorted(
        plan for plan, spec in specs.items()
        if spec["cores"] >= cores and spec["memory_mb"] >= memory
        and all(plan in stock[region] for region in regions))
    priced_candidates = []
    for plan in candidates:
        if plan not in specs:
            raise RigError(f"the provider does not list plan {plan}")
        if specs[plan]["cores"] < cores or specs[plan]["memory_mb"] < memory:
            raise RigError(f"plan {plan} is too small: a host needs {cores} cores and {memory} MB")
        missing = [region for region in regions if plan not in stock[region]]
        if missing:
            raise RigError(f"plan {plan} cannot be ordered in {', '.join(missing)} today. Nothing was created")
        try:
            rates, _ = client.plan_rates(plan, regions)
        except RigError:
            continue
        total = sum(rates.values())
        if max(rates.values()) <= MAX_HOST_PRICE or asked:
            priced_candidates.append((total, plan))
    if not priced_candidates:
        raise RigError(f"no plan with {cores} cores and {memory} MB can be ordered in all of "
                       f"{', '.join(regions)} today within {money.dollars(MAX_HOST_PRICE)} dollars an hour. "
                       "Nothing was created")
    _, plan = min(priced_candidates)
    say(f"host plan {plan}: {specs[plan]['cores']} cores, {specs[plan]['memory_mb']} MB, "
        f"orderable in all {len(regions)} regions")
    return plan, specs[plan]["cores"], stock


def priced(machines, rates):
    """Give each machine its own plan's rate in its own region."""
    for machine in machines or []:
        machine["price"] = rates[machine["plan"]][machine["region"]]
    return machines


def abandon(home, run, client, book, systemd):
    """A start that failed before any machine was asked for: nothing can be billed, so
    the reservation is withdrawn and the credentials go, whatever else fails."""
    folder = home.run_dir(run["run_id"])
    try:
        for step, action in (("watchdog timer", lambda: systemd.stop(unit_name(run["run_id"]))),
                             ("provider access key", lambda: run.get("ssh_key") and client.delete_ssh_key(run["ssh_key"])),
                             ("reservation", lambda: book.cancel(run["run_id"]))):
            try:
                action()
            except BaseException as error:  # noqa: BLE001 - each step is independent
                if isinstance(error, (KeyboardInterrupt, SystemExit)):
                    raise
                say(f"start failed: {step} not cleaned up: {vultr.sanitise(error)}")
                run.setdefault("cleanup_pending", []).append(step)
    finally:
        left = remove_private(folder)  # always, even when a step above raised
        if left:
            run.setdefault("cleanup_pending", []).append("local private files")
            loud(f"COULD NOT DELETE {', '.join(left)}. Delete them by hand")
        run["clean"] = not run.get("cleanup_pending")
        home.write_run(run)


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
    limit = money.effective_cap(args.cap)
    operator = operator_address(args.operator_ip)
    book = money.Ledger(home.path)
    book.load()  # missing or damaged: no rental
    reconcile(home, book)
    key = key or vultr.key_from_environment()
    client = client or vultr.Vultr(key)
    if client.rig_instances():
        raise RigError("perf-rig machines already exist; run cloud sweep before a new run")
    if systemd.pending() or [r for r in home.run_ids() if not home.read_run(r).get("clean")]:
        raise RigError("an earlier run is not verified clean or its watchdog is pending; "
                       "run cloud sweep first")
    host_plan, host_cores, stock = None, None, {}
    if getattr(args, "packed", False):
        host_plan, host_cores, stock = choose_host_plan(args, client)
    full, placement, fallback = layouts_for(args, host_plan, host_cores)
    # Stock is asked for every machine before anything is created: a plan can be on sale
    # in a region and still not be orderable there today.
    for machine in full:
        if machine["region"] not in stock:
            stock[machine["region"]] = client.available_plans(machine["region"])
        if machine["plan"] not in stock[machine["region"]]:
            raise RigError(f"plan {machine['plan']} cannot be ordered in {machine['region']} today. "
                           "Nothing was created")
    # The account's own ceiling: counted from the full listing before anything is created.
    held = len(client.inventory())
    if held + len(full) > args.max_account_machines:
        raise RigError(f"the account holds {held} machines and this run needs {len(full)}; that passes "
                       f"the account's ceiling of {args.max_account_machines}. Nothing was created")
    rates, basis = {}, ""
    for plan_id in sorted({machine["plan"] for machine in [*full, *(fallback or [])]}):
        rates[plan_id], basis = client.plan_rates(plan_id, sorted(money.REGIONS))  # from the provider only
    layouts = (priced(full, rates), priced(fallback, rates))
    os_id = client.os_id(SYSTEM_IMAGE)
    reserve = money.reservation(full) + money.reservation(fallback or [])
    print(describe(full, placement, book.committed(), limit, f"from the provider; {basis}", reserve))
    salt = secrets.token_hex(16)
    account = {"identity": client.account_identity(), "salt": salt, "key_hash": client.key_hash(salt)}

    started = int(time.time())
    run = {"run_id": time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(2),
           "started_unix": started, "watchdog_deadline_unix": started + money.WATCHDOG_SECONDS,
           "plan": args.plan, "requested_validators": args.validators,
           "proxy_region": money.proxy_region(getattr(args, "proxy_region", None)), "operator_ip": operator,
           "rates_microusd_per_hour": rates, "price_basis": basis, "account": account,
           "creates": [], "clean": False}
    if placement:
        run.update(layout="packed", placement=placement, layout_note=money.PACKED_NOTE,
                   host_plan=host_plan, host_cores=host_cores)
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
        book.reserve(run["run_id"], reserve, limit)
        run["ssh_key"] = client.create_ssh_key(f"perf-rig-run-{run['run_id']}", public_key)
        home.write_run(run)
        run["machines"] = rent(args, home, client, book, run, layouts, os_id, limit, sleep)
        run["validators"] = len(money.validator_nodes(run))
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
        if not run.get("creates"):
            # No machine was ever asked for. Credentials go whatever a listing or a timer says.
            loud(f"START FAILED BEFORE ANY MACHINE WAS ASKED FOR ({vultr.sanitise(error)}).")
            abandon(home, run, client, book, systemd)
            raise
        loud(f"START FAILED ({vultr.sanitise(error)}). Sweeping now; the watchdog stays until the "
             "account is verified clean.")
        code = sweep_once(home, client, systemd, sleep=sleep)
        if code == 2:
            loud("THE SWEEP IS NOT VERIFIED. Machines may still be billed. Run: rig cloud sweep")
        raise
    say("machines ready. Next: rig cloud run --builds DIR[,DIR…]; then rig cloud down")
    return 0


def resume_up(args, home=None, client=None, systemd=None, sleep=time.sleep, prepare=None):
    """Finish a `cloud up` that was interrupted after its machines were asked for: wait
    for them again and prepare them. The run's watchdog must still be waiting. A failure
    here sweeps, as in `cloud up`."""
    home, systemd = home or Home(), systemd or Systemd()
    with home.lock():
        run = home.current()
        client = client or default_client()
        machines = [entry for entry in run.get("creates") or [] if entry.get("state") == "created"]
        if (run.get("overlay") or {}).get("ready") or not machines or ambiguous(run):
            raise RigError("that run cannot be resumed: it is already prepared, or its machines are not all known")
        if f"{unit_name(run['run_id'])}.timer" not in systemd.pending():
            raise RigError("that run's watchdog is not waiting; run cloud sweep")
        if not same_account(client, [run]):
            raise RigError("the key in use is not the one this run was rented with")
        if "machines" not in run:
            full, _, _ = layouts_for(argparse_like(run), run.get("host_plan"), run.get("host_cores"))
            by_label = {entry["label"].split("v-", 1)[1]: entry["id"] for entry in machines}
            if set(by_label) != {machine["name"] for machine in full}:
                raise RigError("the run's record does not hold one machine for every place in its layout")
            for machine in full:
                machine["id"] = by_label[machine["name"]]
            run["machines"] = full
        try:
            run["validators"] = len(money.validator_nodes(run))
            wait_for_addresses(client, run, sleep, seconds=args.wait_seconds)
            home.write_run(run)
            if prepare is None:
                from . import remote
                prepare = remote.prepare_machines
            prepare(home, run, client)
            home.write_run(run)
        except BaseException as error:
            loud(f"RESUME FAILED ({vultr.sanitise(error)}). Sweeping now; the watchdog stays until the "
                 "account is verified clean.")
            if sweep_once(home, client, systemd, sleep=sleep) == 2:
                loud("THE SWEEP IS NOT VERIFIED. Machines may still be billed. Run: rig cloud sweep")
            raise
    say("machines ready. Next: rig cloud run --builds DIR[,DIR…]; then rig cloud down")
    return 0


class argparse_like:
    """The layout options of a recorded run, in the shape `layouts_for` reads."""

    def __init__(self, run):
        self.validators = run["requested_validators"]
        self.plan = run["plan"]
        self.packed = run.get("layout") == "packed"
        self.host_plan = run.get("host_plan")
        self.proxy_region = run.get("proxy_region")


def wait_for_addresses(client, run, sleep=time.sleep, seconds=900, clock=time.monotonic):
    """Wait until every machine of this run is active, still ours and has an address.
    The time allowed is real time, however long the provider takes to answer."""
    deadline = clock() + seconds
    while True:
        waiting = []
        for machine in run["machines"]:
            current = client.instance(machine["id"])
            if current is None or vultr.owner_run(current) != run["run_id"]:
                raise RigError(f"{machine['name']} is no longer this run's machine")
            address = current.get("main_ip")
            if current.get("status") == "active" and valid_address(address):
                machine["address"] = address
            else:
                waiting.append(f"{machine['name']} ({vultr.sanitise(current.get('status'))[:20]})")
        if not waiting:
            return
        if clock() >= deadline:
            raise RigError(f"not active after {seconds} s: {', '.join(waiting)}")
        sleep(15)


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
