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
# A run starts only while committed plus reserved stays within this, so that a deletion
# that runs late still ends under the hard cap.
START_LIMIT = 140 * MICRO
RESERVED_HOURS = 6  # four to the watchdog, the clean-up, and a margin: each started hour is billed
WATCHDOG_SECONDS = 4 * 3600
CLEANUP_SECONDS = 30 * 60
EXPECTED_RUN_HOURS = 2
FALLBACK_VALIDATORS = 13
DEFAULT_PLAN = "vc2-4c-8gb"
# Packed layout: several validators on one large machine in each region, each
# held to two cores and four gigabytes, to stand for the live validators' machines.
HOST_PLAN = "vhp-12c-24gb-amd"
HOST_CORES = 12
CORES_PER_VALIDATOR = 2
MEMORY_PER_VALIDATOR = "4G"
DEFAULT_ACCOUNT_MACHINES = 30
PACKED_NOTE = ("Packed layout: the validators of one region run on one machine. Each has its own two "
               "cores and a memory limit, and its own ports, store, keys, logs and signer; the "
               "validators of a machine share its one overlay address. "
               "Validators on one machine share one disk, and there is no network distance between "
               "validators of the same region.")
REGIONS = {"ewr": "New Jersey", "sea": "Seattle", "lhr": "London", "fra": "Frankfurt",
           "sgp": "Singapore", "nrt": "Tokyo"}
PROXY_REGION = "fra"
# Tokyo is about 246 ms from the proxy in Frankfurt, close to the plan's 230 ms; small
# machines in Singapore stayed "pending" at the provider on 18 December.
DISTANT_REGION = "nrt"
SCHEMA = "perf-rig-ledger-v2"
STATE_HOME = Path.home() / ".local" / "state" / "perf-rig"


def dollars(micro):
    return f"{micro / MICRO:.2f}"


def region_spread(count):
    """Region of each validator, dealt in turn so neighbours in the proposer order sit apart."""
    check_validator_count(count)
    regions = list(REGIONS)
    return [regions[index % len(regions)] for index in range(count)]


def proxy_region(region=None):
    """The region of the proxy host and the near client: Frankfurt unless asked otherwise."""
    region = region or PROXY_REGION
    if region not in REGIONS:
        raise RigError(f"--proxy-region must be one of {', '.join(REGIONS)}")
    return region


def machine_layout(count, plan, proxy=None):
    """Every machine of one run: the validators, the proxy host and the two clients."""
    proxy = proxy_region(proxy)
    machines = [{"role": "validator", "name": f"validator-{index}", "region": region, "plan": plan}
                for index, region in enumerate(region_spread(count))]
    machines.append({"role": "proxy", "name": "proxy", "region": proxy, "plan": plan})
    machines.append({"role": "client", "name": "client-near", "region": proxy, "plan": plan})
    machines.append({"role": "client", "name": "client-far", "region": DISTANT_REGION, "plan": plan})
    return machines


def effective_cap(requested=None):
    """The most that committed plus reserved may reach for a run to start, in millionths
    of a dollar: 140 dollars, ten below the hard cap. `--cap` may lower it, never raise it."""
    if requested is None:
        return START_LIMIT
    if type(requested) not in (int, float) or not math.isfinite(requested) or requested <= 0:
        raise RigError("--cap must be a positive, finite number of dollars")
    return min(START_LIMIT, math.floor(requested * MICRO))


def billed_hours(start, end):
    """Whole hours, rounded up, at least one: how hourly billing counts."""
    return max(1, math.ceil(max(0, end - start) / 3600))


def cost(machine_count, price, seconds):
    return machine_count * price * seconds // 3600


def fallback_layout(count, plan, proxy=None):
    """The layout the rig rents if the provider refuses the full one, or None."""
    return machine_layout(FALLBACK_VALIDATORS, plan, proxy) if count > FALLBACK_VALIDATORS else None


def packed_needs(count):
    """What a host must have for the fullest region of a packed layout: (cores, memory in MB)."""
    spread = region_spread(count)
    most = max(spread.count(region) for region in set(spread))
    return most * CORES_PER_VALIDATOR, most * 4096 + 2048


def packed_layout(count, small_plan=DEFAULT_PLAN, host_plan=HOST_PLAN, host_cores=HOST_CORES, proxy=None):
    """Machines and placement for the packed layout: one host per region that has a
    validator, then the proxy host and the two clients on the small plan.

    Returns (machines, placement). A placement entry names a validator, its host,
    its place on that host and its two cores: the validator in place i has cores
    2i and 2i+1, so no two validators on a host share a core.
    """
    proxy = proxy_region(proxy)
    spread = region_spread(count)
    per_host = host_cores // CORES_PER_VALIDATOR
    machines, placement, slots = [], [], {}
    for region in REGIONS:
        if region in spread:
            machines.append({"role": "host", "name": f"host-{region}", "region": region, "plan": host_plan})
    for index, region in enumerate(spread):
        slot = slots.get(region, 0)
        slots[region] = slot + 1
        if slot >= per_host:
            raise RigError(f"more than {per_host} validators would share the host in {region}")
        first = slot * CORES_PER_VALIDATOR
        placement.append({"name": f"validator-{index}", "host": f"host-{region}", "region": region,
                          "slot": slot, "cores": list(range(first, first + CORES_PER_VALIDATOR)),
                          "memory_max": MEMORY_PER_VALIDATOR})
    machines.append({"role": "proxy", "name": "proxy", "region": proxy, "plan": small_plan})
    machines.append({"role": "client", "name": "client-near", "region": proxy, "plan": small_plan})
    machines.append({"role": "client", "name": "client-far", "region": DISTANT_REGION, "plan": small_plan})
    return machines, placement


def validator_nodes(run):
    """Every validator of a run with what is needed to reach and place it: its name, the
    public address of the machine it runs on, its own overlay address, and its place
    there. In the usual layout a validator is a machine; packed, several share a host."""
    machines = {machine["name"]: machine for machine in run["machines"]}
    if run.get("placement"):
        # Packed validators share their host's one overlay address and differ by port. The
        # node counts connections by source address and allows an address as many as it has
        # validators, so validators that dialled out from an address of their own would be
        # refused as strangers.
        return [{**entry, "address": machines[entry["host"]].get("address"),
                 "overlay": machines[entry["host"]].get("overlay")} for entry in run["placement"]]
    return [{"name": m["name"], "host": m["name"], "region": m["region"], "slot": 0, "cores": None,
             "memory_max": None, "address": m.get("address"), "overlay": m.get("overlay")}
            for m in run["machines"] if m["role"] == "validator"]


def reservation(machines):
    """What one attempt may cost at worst: each machine at its own hourly rate for six
    started hours, counted as settlement bills them."""
    return sum(machine["price"] for machine in machines) * RESERVED_HOURS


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
    known_runs = {run["run_id"] for run in runs}
    for machine in machines:
        if (not isinstance(machine, dict) or not isinstance(machine.get("run_id"), str)
                or not isinstance(machine.get("label"), str) or not natural(machine.get("price"))
                or machine["price"] == 0 or not natural(machine.get("intent_unix"))
                or not (machine.get("id") is None or isinstance(machine["id"], str))
                or not (machine.get("gone_unix") is None or natural(machine["gone_unix"]))):
            raise bad("machine entry")
        if machine["gone_unix"] is not None and machine["gone_unix"] < machine["intent_unix"]:
            raise bad("a machine ends before it starts")
        if machine["run_id"] not in known_runs:
            raise bad("a machine of an unknown run")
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
        """Write the empty ledger. Refused when any earlier run or ledger file is there:
        a new ledger must never hide what was already spent."""
        book = cls(home)
        Path(home).mkdir(parents=True, exist_ok=True, mode=0o700)
        earlier = [Path(home) / name for name in ("runs", "results")]
        if any(folder.exists() and any(folder.iterdir()) for folder in earlier) \
                or book.path.with_suffix(".tmp").exists():
            raise RigError("earlier run records exist; the ledger must be repaired by hand, not replaced")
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
        now = int(time.time() if now is None else now)
        for machine in data["machines"]:
            if machine["run_id"] == run_id and machine["gone_unix"] is None:
                machine["gone_unix"] = max(now, machine["intent_unix"])
        self.save(data)

    def settle_all(self, keep_ids=(), keep_runs=(), now=None):
        """Only after the account was verified clean. A machine is closed unless its id is
        in `keep_ids` (the provider still has it) or it belongs to a run in `keep_runs`
        and was never confirmed. A run with anything left open stays unsettled."""
        data = self.load()
        now = int(time.time() if now is None else now)
        open_runs = set(keep_runs)
        for machine in data["machines"]:
            if machine["gone_unix"] is not None:
                continue
            if machine["id"] in keep_ids or (machine["id"] is None and machine["run_id"] in keep_runs):
                open_runs.add(machine["run_id"])
            else:
                machine["gone_unix"] = max(now, machine["intent_unix"])
        for run in data["runs"]:
            run["settled"] = run["run_id"] not in open_runs
        self.save(data)
        return self.committed(data, now)

    def cancel(self, run_id):
        """Withdraw the reservation of a run that never asked for a machine."""
        data = self.load()
        if any(machine["run_id"] == run_id for machine in data["machines"]):
            raise RigError("that run asked for machines; its reservation stays")
        data["runs"] = [run for run in data["runs"] if run["run_id"] != run_id]
        self.save(data)

    def run_cost(self, run_id, now=None):
        now = int(time.time() if now is None else now)
        return sum(self.machine_cost(m, now) for m in self.load()["machines"] if m["run_id"] == run_id)

    def reserved(self, run_id):
        return sum(run["reserved"] for run in self.load()["runs"] if run["run_id"] == run_id)

    def unconfirmed(self):
        """Machines asked for whose creation was never confirmed and that are not closed."""
        return [m for m in self.load()["machines"] if m["id"] is None and m["gone_unix"] is None]
