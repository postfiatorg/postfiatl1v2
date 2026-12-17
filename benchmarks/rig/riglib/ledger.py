"""Money and time: the spending ledger, the cap, the machine layout and the watchdog clock."""

from __future__ import annotations

import json
import math
import os
import time
from pathlib import Path

from .network import RigError, check_validator_count

HARD_CAP_USD = 150.0
WATCHDOG_SECONDS = 4 * 3600
EXPECTED_RUN_HOURS = 2
FALLBACK_VALIDATORS = 13
DEFAULT_PLAN = "vc2-4c-8gb"
# Dollars an hour, from the plan document. `cloud up` reads the provider's own
# list and refuses when a price there is higher.
PRICES_USD_PER_HOUR = {"vc2-4c-8gb": 0.055, "vc2-2c-4gb": 0.027}
REGIONS = {"ewr": "New Jersey", "sea": "Seattle", "lhr": "London", "fra": "Frankfurt",
           "sgp": "Singapore", "nrt": "Tokyo"}
PROXY_REGION = "fra"
DISTANT_REGION = "sgp"
DEFAULT_LEDGER = Path.home() / ".local" / "state" / "perf-rig" / "ledger.json"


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


def hourly_price(plan, prices=None):
    prices = {**PRICES_USD_PER_HOUR, **(prices or {})}
    if plan not in prices:
        raise RigError(f"no hourly price known for plan {plan}; the rig will not guess a cost")
    return prices[plan]


def layout_cost(machines, hours, prices=None):
    return sum(hourly_price(machine["plan"], prices) for machine in machines) * hours


def effective_cap(requested=None):
    """The cap may be lowered on the command line. It can never be raised."""
    if requested is None:
        return HARD_CAP_USD
    if requested <= 0:
        raise RigError("--cap must be positive")
    return min(HARD_CAP_USD, requested)


def billed_hours(created, deleted_or_now):
    """Whole hours, rounded up, at least one: how hourly billing counts."""
    return max(1, math.ceil(max(0, deleted_or_now - created) / 3600))


class Ledger:
    """A JSON file with every machine the rig has rented and what it cost."""

    def __init__(self, path):
        self.path = Path(path).expanduser()
        self.load()

    def load(self):
        """Read the file again. The watchdog and a sweep write it from other processes."""
        self.data = {"schema": "perf-rig-ledger-v1", "machines": []}
        if self.path.exists():
            self.data = json.loads(self.path.read_text())

    def save(self, now=None):
        data = self.data  # `total` reads the file again; keep what is being written
        self.data["total_usd"] = round(self._sum(data, time.time() if now is None else now), 4)
        self.path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        scratch = self.path.with_suffix(".tmp")
        scratch.write_text(json.dumps(self.data, indent=2) + "\n")
        os.replace(scratch, self.path)

    def total(self, now=None):
        self.load()
        now = time.time() if now is None else now
        return self._sum(self.data, now)

    @staticmethod
    def _sum(data, now):
        return sum(machine["usd_per_hour"] * billed_hours(machine["created_unix"],
                                                          machine.get("deleted_unix") or now)
                   for machine in data["machines"])

    def check_start(self, machines, cap, prices=None, now=None):
        """Refuse a run whose worst case, every machine alive until the watchdog fires,
        would take the total past the cap. Returns (spent, expected, worst case)."""
        spent = self.total(now)
        expected = layout_cost(machines, EXPECTED_RUN_HOURS, prices)
        worst = layout_cost(machines, WATCHDOG_SECONDS / 3600, prices)
        if spent + worst > cap:
            raise RigError(
                f"refusing to start: {spent:.2f} dollars spent so far plus up to {worst:.2f} for "
                f"this run would pass the cap of {cap:.2f} dollars")
        return spent, expected, worst

    def add(self, run_id, instance_id, label, plan, price, now=None):
        self.load()
        self.data["machines"].append({
            "run_id": run_id, "id": instance_id, "label": label, "plan": plan,
            "usd_per_hour": price, "created_unix": int(time.time() if now is None else now)})
        self.save(now)

    def close(self, instance_ids=None, now=None):
        """Mark machines deleted: the given ones, or every machine still open."""
        self.load()
        now = int(time.time() if now is None else now)
        for machine in self.data["machines"]:
            if "deleted_unix" not in machine and (instance_ids is None or machine["id"] in instance_ids):
                machine["deleted_unix"] = now
        self.save(now)


def watchdog_deadline(started_unix):
    return started_unix + WATCHDOG_SECONDS


def watchdog_sleep(now, deadline, longest=60):
    """Seconds the watchdog sleeps next. Zero means the sweep is due. It re-reads the
    clock in short steps, so a suspended machine does not stretch the four hours."""
    return 0 if now >= deadline else min(longest, deadline - now)
