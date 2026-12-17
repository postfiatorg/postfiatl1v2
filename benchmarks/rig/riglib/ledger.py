"""Money, layout and time: the spending ledger, the cap, the machine layout, the watchdog span.

Money is kept in whole millionths of a dollar. The ledger is one JSON file. It
is changed only by a command that holds the state lock.
"""

from __future__ import annotations

import json
import math
import os
import time
from pathlib import Path

from .network import RigError, check_validator_count

MICRO = 1_000_000
HARD_CAP = 150 * MICRO
WATCHDOG_SECONDS = 4 * 3600
CLEANUP_SECONDS = 30 * 60
EXPECTED_RUN_HOURS = 2
FALLBACK_VALIDATORS = 13
DEFAULT_PLAN = "vc2-4c-8gb"
REGIONS = {"ewr": "New Jersey", "sea": "Seattle", "lhr": "London", "fra": "Frankfurt",
           "sgp": "Singapore", "nrt": "Tokyo"}
PROXY_REGION = "fra"
DISTANT_REGION = "sgp"
SCHEMA = "perf-rig-ledger-v2"
STATE_HOME = Path.home() / ".local" / "state" / "perf-rig"


def dollars(micro):
    return f"{micro / MICRO:.2f}"


def region_spread(count):
    """Region of each validator, dealt in turn so neighbours in the proposer order sit apart."""
    check_validator_count(count)
    regions = list(REGIONS)
    return [regions[index % len(regions)] for index in range(count)]


def machine_layout(count, plan):
    """Every machine of one run: the validators, the proxy host and the two clients."""
    machines = [{"role": "validator", "name": f"validator-{index}", "region": region, "plan": plan}
                for index, region in enumerate(region_spread(count))]
    machines.append({"role": "proxy", "name": "proxy", "region": PROXY_REGION, "plan": plan})
    machines.append({"role": "client", "name": "client-near", "region": PROXY_REGION, "plan": plan})
    machines.append({"role": "client", "name": "client-far", "region": DISTANT_REGION, "plan": plan})
    return machines


def effective_cap(requested=None):
    """The cap in millionths of a dollar. `--cap` may lower it. It can never raise it."""
    if requested is None:
        return HARD_CAP
    if type(requested) not in (int, float) or not math.isfinite(requested) or requested <= 0:
        raise RigError("--cap must be a positive, finite number of dollars")
    return min(HARD_CAP, math.floor(requested * MICRO))


def billed_hours(start, end):
    """Whole hours, rounded up, at least one: how hourly billing counts."""
    return max(1, math.ceil(max(0, end - start) / 3600))


def cost(machine_count, price, seconds):
    return machine_count * price * seconds // 3600


def reservation(machine_count, price):
    """What a run may cost at worst: every machine until the watchdog, plus the clean-up allowance."""
    return math.ceil(machine_count * price * (WATCHDOG_SECONDS + CLEANUP_SECONDS) / 3600)


def natural(value):
    return type(value) is int and value >= 0


def validate(data):
    """Raise unless `data` is a well-formed ledger."""
    def bad(why):
        return RigError(f"the ledger is damaged ({why}); repair it by hand before any rental")
    if not isinstance(data, dict) or data.get("schema") != SCHEMA:
        raise bad("schema")
    machines, runs = data.get("machines"), data.get("runs")
    if not isinstance(machines, list) or not isinstance(runs, list):
        raise bad("lists")
    for run in runs:
        if (not isinstance(run, dict) or not isinstance(run.get("run_id"), str)
                or not natural(run.get("reserved")) or not natural(run.get("started_unix"))
                or not isinstance(run.get("settled"), bool)):
            raise bad("run entry")
    for machine in machines:
        if (not isinstance(machine, dict) or not isinstance(machine.get("run_id"), str)
                or not isinstance(machine.get("label"), str) or not natural(machine.get("price"))
                or not natural(machine.get("intent_unix"))
                or not (machine.get("id") is None or isinstance(machine["id"], str))
                or not (machine.get("gone_unix") is None or natural(machine["gone_unix"]))):
            raise bad("machine entry")
    ids = [machine["id"] for machine in machines if machine["id"] is not None]
    labels = [machine["label"] for machine in machines]
    run_ids = [run["run_id"] for run in runs]
    if len(set(ids)) != len(ids) or len(set(labels)) != len(labels) or len(set(run_ids)) != len(run_ids):
        raise bad("duplicate ids")
    return data


class Ledger:
    """Every machine the rig asked for and what it cost. Missing or damaged means no rental."""

    def __init__(self, home):
        self.path = Path(home) / "ledger.json"

    @classmethod
    def create(cls, home):
        book = cls(home)
        Path(home).mkdir(parents=True, exist_ok=True, mode=0o700)
        try:
            with open(book.path, "x") as handle:
                handle.write(json.dumps({"schema": SCHEMA, "runs": [], "machines": []}, indent=2) + "\n")
        except FileExistsError:
            raise RigError(f"a ledger already exists at {book.path}; it is never overwritten") from None
        return book

    def load(self):
        try:
            data = json.loads(self.path.read_text())
        except FileNotFoundError:
            raise RigError("there is no ledger; create it once with: rig cloud ledger-init") from None
        except (OSError, ValueError):
            raise RigError("the ledger cannot be read; repair it by hand before any rental") from None
        return validate(data)

    def save(self, data):
        validate(data)
        scratch = self.path.with_suffix(".tmp")
        with open(scratch, "w") as handle:
            handle.write(json.dumps(data, indent=2) + "\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(scratch, self.path)

    @staticmethod
    def machine_cost(machine, now):
        """A machine is billed from the moment the rig decided to ask for it."""
        end = machine["gone_unix"] if machine["gone_unix"] is not None else now
        return machine["price"] * billed_hours(machine["intent_unix"], end)

    def committed(self, data=None, now=None):
        """Spent so far, counting an unsettled run at its reservation if that is more."""
        data = self.load() if data is None else data
        now = int(time.time() if now is None else now)
        total = 0
        open_runs = {run["run_id"]: run["reserved"] for run in data["runs"] if not run["settled"]}
        actual = {}
        for machine in data["machines"]:
            actual[machine["run_id"]] = actual.get(machine["run_id"], 0) + self.machine_cost(machine, now)
        for run_id in set(actual) | set(open_runs):
            total += max(actual.get(run_id, 0), open_runs.get(run_id, 0))
        return total

    def reserve(self, run_id, amount, cap, now=None):
        """Book a run's worst case before anything is rented. Refuses past the cap."""
        data = self.load()
        now = int(time.time() if now is None else now)
        spent = self.committed(data, now)
        if spent + amount > cap:
            raise RigError(f"refusing to start: {dollars(spent)} dollars committed so far plus up to "
                           f"{dollars(amount)} for this run would pass the cap of {dollars(cap)} dollars")
        data["runs"].append({"run_id": run_id, "reserved": amount, "started_unix": now, "settled": False})
        self.save(data)
        return spent

    def intent(self, run_id, label, plan, price, now=None):
        """Written before the create request, so a crash after it leaves a trace."""
        data = self.load()
        data["machines"].append({"run_id": run_id, "label": label, "plan": plan, "price": price,
                                 "intent_unix": int(time.time() if now is None else now),
                                 "id": None, "gone_unix": None})
        self.save(data)

    def withdraw(self, label):
        """The provider refused that machine outright, so it never existed."""
        data = self.load()
        data["machines"] = [m for m in data["machines"] if not (m["label"] == label and m["id"] is None)]
        self.save(data)

    def created(self, label, instance_id):
        data = self.load()
        for machine in data["machines"]:
            if machine["label"] == label:
                machine["id"] = instance_id
        self.save(data)

    def gone(self, run_id, now=None):
        """Only after the account was verified clean: this run's machines so far are gone."""
        data = self.load()
        for machine in data["machines"]:
            if machine["run_id"] == run_id and machine["gone_unix"] is None:
                machine["gone_unix"] = int(time.time() if now is None else now)
        self.save(data)

    def settle_all(self, now=None):
        """Only after the account was verified clean: every open machine is gone and
        every run costs what it cost."""
        data = self.load()
        now = int(time.time() if now is None else now)
        for machine in data["machines"]:
            if machine["gone_unix"] is None:
                machine["gone_unix"] = now
        for run in data["runs"]:
            run["settled"] = True
        self.save(data)
        return self.committed(data, now)
