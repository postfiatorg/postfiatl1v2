"""Offline checks for the rig. No provider, no rented machine and no key are needed.

  python3 -m unittest discover -s benchmarks/rig

The provider is a fake inside the test process. One test starts a real
systemd user timer that sweeps a fake provider served on loopback.
"""

import argparse
import contextlib
import http.server
import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

from riglib import (cli, cloud, fastpay, ledger, local, machine, network, procs, remote, series,  # noqa: E402
                    timeline, vultr, wallets)
from riglib.network import RigError  # noqa: E402

KEY = "TESTKEY0123456789abcdef"
RUN = "20261217-101010-abcd"
OTHER_RUN = "20261217-111111-0f0f"
PUBLIC_KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGZha2VrZXlmYWtla2V5ZmFrZWtleWZha2VrZXlmYWtl test"
STRANGER_KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHN0cmFuZ2Vyc3RyYW5nZXJzdHJhbmdlcnN0cmFuZ2Vy other"


def shaped(record):
    """The other fields a real machine record carries, the legacy single `tag` included.
    The rig reads `tags` only."""
    return {"hostname": record["label"], "power_status": "running", "server_status": "ok",
            "region": "fra", "plan": "vc2-4c-8gb", "os_id": 2284, "date_created": "2026-12-18T00:00:00+00:00",
            "tag": "perf-rig", **record}


def ours(name, run=RUN, **more):
    return shaped({"id": f"id-{name}", "label": name, "tags": ["perf-rig", f"perf-rig-run-{run}"],
                   "status": "active", "main_ip": "198.51.100.7", **more})


def theirs(name, tags):
    return shaped({"id": f"id-{name}", "label": name, "tags": tags, "status": "active",
                   "main_ip": "203.0.113.9"})


class FakeProvider:
    """The provider as a transport function. It records every request."""

    def __init__(self, instances=(), **options):
        self.instances = {i.get("id", f"no-id-{n}"): i for n, i in enumerate(instances)}
        self.limit = options.get("limit")            # machines the account may hold at once
        self.limit_text = options.get("limit_text", "the region is out of stock")
        self.out_of_stock = options.get("out_of_stock", {})   # {plan: regions where it cannot be ordered}
        self.specs = {"vhp-12c-24gb-amd": {"vcpu_count": 12, "ram": 24576},
                      "voc-c-16c-32gb": {"vcpu_count": 16, "ram": 32768},
                      "vc2-16c-64gb": {"vcpu_count": 16, "ram": 65536},
                      "vc2-2c-4gb": {"vcpu_count": 2, "ram": 4096}}
        self.stuck = set(options.get("stuck", ()))   # ids that survive deletion
        self.page_size = options.get("page_size", 500)
        self.cyclic = options.get("cyclic", False)
        self.wrong_total = options.get("wrong_total", False)
        self.untagged_create = options.get("untagged_create", False)
        self.broken_listing_after = options.get("broken_listing_after")  # unfiltered listings allowed
        self.before = options.get("before")          # hook(method, path) ahead of every request
        self.prices = {"vc2-4c-8gb": 0.055, "vc2-2c-4gb": 0.027, "vhp-12c-24gb-amd": 0.197}
        self.region_prices = options.get("region_prices")  # {region: hourly} where a price differs
        self.locations = options.get("locations", ["ewr", "sea", "lhr", "fra", "sgp", "nrt", "sao"])
        self.account = {"name": "Test Account", "email": "ops@example.org"}
        self.keys = {"mine": {"id": "mine", "name": f"perf-rig-run-{RUN}", "ssh_key": STRANGER_KEY}}
        self.requests, self.created, self.unfiltered = [], 0, 0

    def __call__(self, method, url, body, key):
        assert key == KEY
        parsed = urllib.parse.urlparse(url)
        path, query = parsed.path.split("/v2", 1)[1], dict(urllib.parse.parse_qsl(parsed.query))
        if self.before:
            self.before(method, path)
        self.requests.append((method, path))
        if method == "GET" and path == "/instances":
            if "tag" not in query:
                self.unfiltered += 1
                if self.broken_listing_after is not None and self.unfiltered > self.broken_listing_after:
                    return 200, {"instances": "unavailable"}
            # A careless provider: the tag filter is ignored.
            return self.page(list(self.instances.values()), "instances", query)
        if method == "GET" and path.startswith("/instances/"):
            found = self.instances.get(path.rsplit("/", 1)[1])
            return (200, {"instance": found}) if found else (404, {"error": "not found"})
        if method == "POST" and path == "/instances":
            if self.limit is not None and len(self.instances) >= self.limit:
                return 400, {"error": self.limit_text + "\nfor key " + KEY}
            self.created += 1
            made = {"id": f"new-{self.created}", "label": body["label"], "tags": list(body["tags"]),
                    "status": "active", "main_ip": f"198.51.100.{self.created % 250 + 1}",
                    "region": body["region"], "plan": body["plan"]}
            self.instances[made["id"]] = made
            if self.untagged_create:
                made["tags"] = []
            return 202, {"instance": made}
        if method == "DELETE" and path.startswith("/instances/"):
            identity = path.rsplit("/", 1)[1]
            if identity not in self.stuck:
                self.instances.pop(identity, None)
            return 204, None
        if method == "GET" and path == "/account":
            return 200, {"account": self.account}
        if method == "GET" and path == "/os":
            return 200, {"os": [{"id": 1743, "name": "Ubuntu 22.04 x64"}, {"id": 2284, "name": cloud.SYSTEM_IMAGE}]}
        if method == "GET" and path == "/plans":
            # As the provider answers: one price, the regions it is sold in, and an entry
            # under location_cost only for a region whose price differs.
            differing = {region: {"hourly_cost": price, "monthly_cost": price * 672}
                         for region, price in (self.region_prices or {}).items()}
            return self.page([{"id": k, "hourly_cost": v, "monthly_cost": v and v * 672,
                               "locations": self.locations, "location_cost": differing,
                               **self.specs.get(k, {"vcpu_count": 4, "ram": 8192})}
                              for k, v in self.prices.items()], "plans", query)
        if method == "GET" and path.startswith("/regions/") and path.endswith("/availability"):
            region = path.split("/")[2]
            return 200, {"available_plans": [plan for plan in self.prices
                                             if region not in self.out_of_stock.get(plan, ())]}
        if method == "POST" and path == "/ssh-keys":
            made = {"id": f"key-{len(self.keys)}", "name": body["name"], "ssh_key": body["ssh_key"]}
            self.keys[made["id"]] = made
            return 201, {"ssh_key": made}
        if method == "GET" and path.startswith("/ssh-keys/"):
            found = self.keys.get(path.rsplit("/", 1)[1])
            return (200, {"ssh_key": found}) if found else (404, {"error": "not found"})
        if method == "DELETE" and path.startswith("/ssh-keys/"):
            self.keys.pop(path.rsplit("/", 1)[1], None)
            return 204, None
        raise AssertionError(f"unexpected request {method} {path}")

    def page(self, items, field, query):
        start = int(query.get("cursor", 0))
        chunk = items[start:start + self.page_size]
        following = start + self.page_size
        cursor = str(following) if following < len(items) else ""
        if self.cyclic and cursor:
            cursor = "0"
        total = len(items) + (1 if self.wrong_total else 0)
        return 200, {field: chunk, "meta": {"total": total, "links": {"next": cursor, "prev": ""}}}

    def deleted(self):
        return [path.rsplit("/", 1)[1] for method, path in self.requests
                if method == "DELETE" and path.startswith("/instances/")]

    def count(self, method, path):
        return self.requests.count((method, path))


class FakeSystemd:
    def __init__(self, works=True, linger=True):
        self.works, self.linger, self.timers, self.stopped = works, linger, {}, []

    def lingering(self):
        return self.linger

    def start_timer(self, unit, deadline_unix, env_file, log, command):
        if not self.works:
            raise RigError("the watchdog timer could not be created")
        self.timers[unit] = {"deadline": deadline_unix, "env": Path(env_file).read_text(),
                             "command": command}

    def timer_active(self, unit):
        return unit in self.timers

    def pending(self):
        return [f"{unit}.timer" for unit in self.timers]

    def stop(self, unit):
        self.stopped.append(unit)
        self.timers.pop(unit, None)


class CloudCase(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.home = cloud.Home(Path(folder.name) / "state")
        self.text = io.StringIO()
        quiet = contextlib.redirect_stdout(self.text)
        quiet.__enter__()
        self.addCleanup(quiet.__exit__, None, None, None)
        self.systemd = FakeSystemd()

    def args(self, **values):
        return argparse.Namespace(**{"cap": None, "validators": 25, "plan": ledger.DEFAULT_PLAN,
                                     "operator_ip": "203.0.113.5", "watchdog": False, "run": None,
                                     "packed": False, "max_account_machines": 1000, "host_plan": None,
                                     **values})

    def client(self, provider):
        return vultr.Vultr(KEY, provider)

    def ledger(self):
        return ledger.Ledger.create(self.home.path)

    def sweep(self, provider, **more):
        return cloud.sweep(self.args(), self.home, self.client(provider), self.systemd,
                           sleep=lambda _: None, **more)

    def up(self, provider, prepare=lambda home, run, client: None, **values):
        with mock.patch.object(cloud, "make_keys", lambda folder: PUBLIC_KEY):
            return cloud.up(self.args(**values), self.home, self.client(provider), self.systemd,
                            sleep=lambda _: None, prepare=prepare, key=KEY)

    def record_run(self, run_id=RUN, **more):
        run = {"run_id": run_id, "clean": False, "watchdog_deadline_unix": int(time.time()) + 3600, **more}
        self.home.write_run(run)
        return run

    def booked(self, run_id=RUN, now=None):
        """A ledger with one open run in it."""
        book = ledger.Ledger(self.home.path)
        if not book.path.exists():
            book = self.ledger()
        book.reserve(run_id, 1_000_000, ledger.HARD_CAP, now=now)
        return book


class Ownership(CloudCase):
    def test_exact_tags_decide(self):
        self.assertEqual(vultr.owner_run(ours("a")), RUN)
        run_tag = f"perf-rig-run-{RUN}"
        for tags in ([], None, "perf-rig", ["perf-rig"], [run_tag], ["perf-rig", run_tag, "extra"],
                     ["PERF-RIG", run_tag], ["perf-rig", "perf-rig-run-1"], ["perf-rig", 7],
                     [["perf-rig"], run_tag], ["perf-rig", run_tag + "x"], {"perf-rig": run_tag},
                     ["perf-rig-old", run_tag], ["perf-rig", "perf-rig"]):
            self.assertIsNone(vultr.owner_run({"id": "x", "tags": tags}), tags)
        self.assertIsNone(vultr.owner_run("perf-rig"))

    def test_sweep_touches_only_exactly_tagged_machines(self):
        provider = FakeProvider([
            ours("rig-a"), ours("rig-b", OTHER_RUN),
            theirs("live-validator", []), theirs("old-chain", ["production"]),
            theirs(f"perf-rig-{RUN}-validator-0", []),                       # the label alone
            theirs("one-tag", ["perf-rig"]), theirs("look-alike", ["perf-rig-old", "x"]),
            theirs("three-tags", ["perf-rig", f"perf-rig-run-{RUN}", "keep"]),
        ])
        self.assertEqual(self.sweep(provider), 1)  # clean, but no ledger was ever made
        self.assertEqual(sorted(provider.deleted()), ["id-rig-a", "id-rig-b"])
        self.assertEqual(len(provider.instances), 6)
        touched = {path for method, path in provider.requests
                   if path.startswith("/instances/") and method == "DELETE"}
        self.assertEqual(touched, {"/instances/id-rig-a", "/instances/id-rig-b"})

    def test_a_record_with_malformed_tags_makes_the_listing_uncertain(self):
        for tags in ("perf-rig", None, ["perf-rig", 7]):
            provider = FakeProvider([ours("a"), {"id": "odd", "tags": tags}])
            self.assertEqual(self.sweep(provider), 2, tags)
            self.assertEqual(provider.deleted(), [])
        provider = FakeProvider([ours("a"), {"label": "no id", "tags": []}])
        self.assertEqual(self.sweep(provider), 2)

    def test_ownership_is_checked_again_just_before_the_delete(self):
        provider = FakeProvider([ours("a"), ours("b")])

        def retag(method, path):  # someone takes machine b over after it was listed
            if method == "GET" and path == "/instances/id-b":
                provider.instances["id-b"]["tags"] = ["production"]
        provider.before = retag
        self.sweep(provider)
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertIn("id-b", provider.instances)
        with self.assertRaises(RigError):
            self.client(provider).delete_instance("id-b")
        self.assertEqual(provider.deleted(), ["id-a"])

    def test_delete_of_another_runs_machine_is_refused_when_a_run_is_named(self):
        provider = FakeProvider([ours("a", OTHER_RUN)])
        with self.assertRaises(RigError):
            self.client(provider).delete_instance("id-a", RUN)
        self.assertEqual(provider.deleted(), [])
        self.assertFalse(self.client(provider).delete_instance("id-gone"))

    def test_a_create_reply_without_the_tags_is_not_accepted(self):
        provider = FakeProvider(untagged_create=True)
        with self.assertRaises(vultr.Uncertain) as refusal:
            self.client(provider).create_instance(region="fra", plan="p", os_id=1, label="l",
                                                  run_id=RUN, ssh_key_id="k")
        self.assertIn("remove it by hand", str(refusal.exception))

    def test_access_keys_are_removed_by_recorded_id_and_fingerprint_only(self):
        provider = FakeProvider()
        client = self.client(provider)
        record = client.create_ssh_key(f"perf-rig-run-{RUN}", PUBLIC_KEY)
        self.assertEqual(record["fingerprint"], vultr.fingerprint(PUBLIC_KEY))
        self.ledger()
        self.record_run(ssh_key=record)
        self.assertEqual(self.sweep(provider), 0)
        self.assertNotIn(record["id"], provider.keys)
        self.assertIn("mine", provider.keys)  # same name, never recorded by the rig
        self.assertNotIn(("DELETE", "/ssh-keys/mine"), provider.requests)
        # A key that changed under the recorded id is left alone.
        provider.keys["key-9"] = {"id": "key-9", "name": "x", "ssh_key": STRANGER_KEY}
        with self.assertRaises(RigError):
            client.delete_ssh_key({"id": "key-9", "fingerprint": record["fingerprint"]})
        self.assertIn("key-9", provider.keys)

    def test_run_is_checked_with_the_provider_before_any_connection(self):
        provider = FakeProvider([ours("a", main_ip="198.51.100.7")])
        machines = [{"name": "validator-0", "id": "id-a", "address": "198.51.100.7"}]
        called = []
        for change in ({}, {"address": "198.51.100.8"}, {"id": "id-missing"}):
            self.record_run(machines=[{**machines[0], **change}])
            try:
                cloud.run_series(self.args(), self.home, self.client(provider),
                                 runner=lambda args, home, run, client: called.append(change) or 0)
            except RigError:
                pass
        self.assertEqual(called, [{}])
        provider.instances["id-a"]["tags"] = ["perf-rig", f"perf-rig-run-{OTHER_RUN}"]
        self.record_run(machines=machines)
        with self.assertRaises(RigError):
            cloud.run_series(self.args(), self.home, self.client(provider), runner=lambda *a: called.append(1))
        self.assertEqual(len(called), 1)


class Listing(CloudCase):
    def test_every_page_is_read(self):
        provider = FakeProvider([ours(f"m{n}") for n in range(7)] + [theirs("live", [])], page_size=3)
        self.ledger()
        self.assertEqual(self.sweep(provider), 0)
        self.assertEqual(len(provider.deleted()), 7)
        self.assertEqual(list(provider.instances), ["id-live"])

    def test_a_repeating_cursor_is_uncertain(self):
        provider = FakeProvider([ours(f"m{n}") for n in range(7)], page_size=3, cyclic=True)
        with self.assertRaises(vultr.Uncertain):
            self.client(provider).inventory()
        self.assertEqual(self.sweep(provider), 2)

    def test_a_listing_shorter_than_its_stated_total_is_uncertain(self):
        provider = FakeProvider([ours("a")], wrong_total=True)
        with self.assertRaises(vultr.Uncertain):
            self.client(provider).inventory()
        self.assertEqual(self.sweep(provider), 2)

    def test_missing_fields_are_uncertain(self):
        for reply in ({"instances": []}, {"instances": [], "meta": {"links": {"next": ""}}},
                      {"instances": {}, "meta": {"total": 0, "links": {"next": ""}}}, ["x"],
                      {"instances": [], "meta": {"total": 0, "links": {}}}):
            client = vultr.Vultr(KEY, lambda *call, reply=reply: (200, reply))
            with self.assertRaises(RigError):
                client.inventory()

    def test_provider_text_is_made_safe_before_printing(self):
        provider = FakeProvider(limit=0)
        with self.assertRaises(vultr.Refused) as refusal:
            self.client(provider).create_instance(region="fra", plan="p", os_id=1, label="l",
                                                  run_id=RUN, ssh_key_id="k")
        self.assertNotIn(KEY, str(refusal.exception))
        self.assertNotIn("\n", str(refusal.exception))

    def test_a_redirect_is_not_followed(self):
        hits = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                hits.append((self.path, self.headers.get("Authorization")))
                self.send_response(302)
                self.send_header("Location", f"http://127.0.0.1:{self.server.server_port}/elsewhere")
                self.end_headers()

            def log_message(self, *args):
                pass

        with http.server.HTTPServer(("127.0.0.1", 0), Handler) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            client = vultr.Vultr(KEY, api=f"http://127.0.0.1:{server.server_port}/v2")
            with self.assertRaises(RigError):
                client.instance("abc")
            server.shutdown()
        self.assertEqual([path for path, _ in hits], ["/v2/instances/abc"])


class Sweep(CloudCase):
    def test_zero_only_when_verified_clean(self):
        self.ledger()
        self.assertEqual(self.sweep(FakeProvider([ours("a")])), 0)

    def test_non_zero_while_a_machine_remains(self):
        self.ledger()
        provider = FakeProvider([ours("a"), ours("b")], stuck={"id-b"})
        with mock.patch.object(cloud, "VERIFY_SECONDS", 30):
            self.assertEqual(self.sweep(provider), 2)
        self.assertIn("SWEEP FAILED", self.text.getvalue())

    def test_a_failed_final_listing_is_not_clean_and_the_watchdog_stays(self):
        self.ledger()
        self.record_run()
        self.systemd.timers[cloud.unit_name(RUN)] = {}
        provider = FakeProvider([ours("a")], broken_listing_after=1)
        self.assertEqual(self.sweep(provider), 2)
        self.assertEqual(provider.deleted(), ["id-a"])  # the delete went out; the proof did not come back
        self.assertEqual(self.systemd.stopped, [])
        self.assertFalse(self.home.read_run(RUN)["clean"])
        self.assertIn("SWEEP NOT VERIFIED", self.text.getvalue())

    def test_discovery_and_the_final_check_both_read_the_unfiltered_account(self):
        provider = FakeProvider([ours("a")])
        seen = []

        def spy(method, url, body, key):
            seen.append(url)
            return provider(method, url, body, key)
        self.ledger()
        cloud.sweep(self.args(), self.home, vultr.Vultr(KEY, spy), self.systemd, sleep=lambda _: None)
        listings = [url for url in seen if url.split("?")[0].endswith("/instances")]
        self.assertGreaterEqual(len(listings), 2)
        self.assertFalse([url for url in listings if "tag=" in url])  # the provider's filter is never relied on

    def test_a_machine_listed_twice_is_uncertain(self):
        twice = [ours("a"), theirs("live", []), ours("a")]
        reply = {"instances": twice, "meta": {"total": 3, "links": {"next": "", "prev": ""}}}
        client = vultr.Vultr(KEY, lambda *call: (200, reply))
        with self.assertRaises(vultr.Uncertain):
            client.inventory()
        self.ledger()
        self.assertEqual(cloud.sweep(self.args(), self.home, client, self.systemd, sleep=lambda _: None), 2)

    def test_clean_sweep_removes_the_runs_private_files_and_stops_its_timer(self):
        self.ledger()
        self.record_run()
        folder = self.home.run_dir(RUN)
        for name in ("id_ed25519", "id_ed25519.pub", "tunnel_ed25519", "watchdog.env"):
            (folder / name).write_text("secret")
        (folder / "private" / "stage-1").mkdir(parents=True)
        (folder / "keep.log").write_text("log")
        self.systemd.timers[cloud.unit_name(RUN)] = {}
        self.assertEqual(self.sweep(FakeProvider()), 0)
        self.assertEqual(sorted(p.name for p in folder.iterdir()), ["keep.log", "run.json"])
        self.assertEqual(self.systemd.stopped, [cloud.unit_name(RUN)])
        self.assertTrue(self.home.read_run(RUN)["clean"])

    def test_a_failed_provider_key_removal_still_removes_local_keys_and_is_retried(self):
        self.ledger()
        record = {"id": "key-9", "fingerprint": vultr.fingerprint(PUBLIC_KEY)}
        self.record_run(ssh_key=record)
        folder = self.home.run_dir(RUN)
        (folder / "id_ed25519").write_text("secret")
        provider = FakeProvider()
        provider.keys["key-9"] = {"id": "key-9", "name": "x", "ssh_key": STRANGER_KEY}  # changed under the id
        self.assertEqual(self.sweep(provider), 1)
        self.assertFalse((folder / "id_ed25519").exists())      # local key gone all the same
        run = self.home.read_run(RUN)
        self.assertFalse(run["clean"])
        self.assertEqual(run["cleanup_pending"], ["provider access key"])
        provider.keys["key-9"]["ssh_key"] = PUBLIC_KEY           # the next sweep tries again
        self.assertEqual(self.sweep(provider), 0)
        self.assertTrue(self.home.read_run(RUN)["clean"])
        self.assertNotIn("key-9", provider.keys)

    def test_private_files_that_cannot_be_deleted_are_reported(self):
        self.ledger()
        self.record_run()
        stage = self.home.run_dir(RUN) / "private"
        stage.mkdir()
        with mock.patch.object(cloud.shutil, "rmtree", side_effect=OSError("busy")):
            self.assertEqual(self.sweep(FakeProvider()), 1)
        run = self.home.read_run(RUN)
        self.assertEqual((run["clean"], run["cleanup_pending"]), (False, ["local private files"]))
        self.assertIn("could not delete", self.text.getvalue())
        self.assertEqual(self.sweep(FakeProvider()), 0)
        self.assertFalse(stage.exists())

    def test_command_line_exit_code(self):
        provider = FakeProvider([ours("a")], stuck={"id-a"})
        with mock.patch.object(cloud, "default_client", lambda: self.client(provider)), \
                mock.patch.object(cloud, "Home", lambda: self.home), \
                mock.patch.object(cloud, "Systemd", lambda: self.systemd), \
                mock.patch.object(cloud, "VERIFY_SECONDS", 0):
            self.assertEqual(cli.main(["cloud", "sweep"]), 2)

    def test_one_command_at_a_time(self):
        with self.home.lock():
            with self.assertRaises(RigError) as refusal:
                self.sweep(FakeProvider())
            self.assertIn("another rig cloud command", str(refusal.exception))
            with self.assertRaises(RigError):
                self.up(FakeProvider())
            with self.assertRaises(RigError):
                cloud.plan(self.args(), self.home)
        self.ledger()
        self.assertEqual(self.sweep(FakeProvider()), 0)


class Ledger(CloudCase):
    def test_up_refuses_without_a_ledger(self):
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("ledger-init", str(refusal.exception))
        self.assertEqual(provider.requests, [])
        self.assertEqual(self.systemd.timers, {})

    def test_up_refuses_a_damaged_ledger(self):
        book = self.ledger()
        good = {"schema": ledger.SCHEMA, "machines": [],
                "runs": [{"run_id": RUN, "reserved": 1, "started_unix": 1, "settled": True}]}
        machine = {"run_id": RUN, "label": "l", "plan": "p", "price": 5, "intent_unix": 1,
                   "id": "a", "gone_unix": None}
        for damage in ("{not json", json.dumps({**good, "schema": "v1"}), json.dumps({"schema": ledger.SCHEMA}),
                       json.dumps({**good, "machines": [{**machine, "price": -1}]}),
                       json.dumps({**good, "machines": [{**machine, "price": 5.5}]}),
                       json.dumps({**good, "machines": [{**machine, "price": True}]}),
                       json.dumps({**good, "machines": [machine, {**machine, "label": "m"}]}),
                       json.dumps({**good, "machines": [machine, {**machine, "id": "b"}]}),
                       json.dumps({**good, "runs": [{"run_id": RUN, "reserved": 1e999, "started_unix": 1,
                                                     "settled": True}]}).replace("Infinity", "1e999")):
            book.path.write_text(damage)
            provider = FakeProvider()
            with self.assertRaises(RigError):
                self.up(provider)
            self.assertEqual(provider.requests, [], damage[:40])

    def test_ledger_init_writes_once(self):
        self.assertEqual(cloud.ledger_init(self.args(), self.home), 0)
        self.assertEqual(ledger.Ledger(self.home.path).load()["machines"], [])
        with self.assertRaises(RigError):
            cloud.ledger_init(self.args(), self.home)

    def test_money_is_whole_millionths(self):
        machines = [{"price": 55_000}] * 28
        self.assertEqual(ledger.reservation(machines), 28 * 55_000 * 6)    # six started hours each
        self.assertGreater(ledger.RESERVED_HOURS,
                           ledger.billed_hours(0, ledger.WATCHDOG_SECONDS + ledger.CLEANUP_SECONDS))
        self.assertEqual(ledger.cost(28, 55_000, 7200), 3_080_000)
        self.assertEqual(ledger.HARD_CAP, 150_000_000)
        self.assertEqual(ledger.effective_cap(None), 140_000_000)          # ten dollars under the hard cap
        self.assertEqual(ledger.effective_cap(20), 20_000_000)
        self.assertEqual(ledger.effective_cap(1000), 140_000_000)
        for bad in (0, -1, float("nan"), float("inf"), float("-inf")):
            with self.assertRaises(RigError):
                ledger.effective_cap(bad)
        rates, basis = self.client(FakeProvider()).plan_rates("vc2-4c-8gb", ["fra", "sgp"])
        self.assertEqual(rates, {"fra": 55_000, "sgp": 55_000})
        self.assertIn("plan list", basis)

    def test_the_price_comes_from_the_provider_or_the_run_is_refused(self):
        self.ledger()
        provider = FakeProvider()
        provider.prices = {"vc2-4c-8gb": None}
        with self.assertRaises(RigError):
            self.up(provider)
        provider.prices = {}
        with self.assertRaises(RigError):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(provider.count("POST", "/ssh-keys"), 0)

    def test_reservation_and_intent_are_written_before_the_first_create(self):
        book = self.ledger()
        seen = {}

        def before(method, path):
            if method == "POST" and path == "/instances" and not seen:
                data = book.load()
                seen.update(runs=list(data["runs"]), machines=list(data["machines"]),
                            timers=dict(self.systemd.timers))
        provider = FakeProvider(before=before)
        self.assertEqual(self.up(provider), 0)
        self.assertEqual(seen["runs"][0]["reserved"], 14_520_000)
        self.assertFalse(seen["runs"][0]["settled"])
        self.assertEqual(len(seen["machines"]), 1)           # the intent of the machine being asked for
        self.assertIsNone(seen["machines"][0]["id"])
        self.assertEqual(len(seen["timers"]), 1)             # the watchdog was already waiting
        self.assertIn(f"VULTR_API_KEY={KEY}", next(iter(seen["timers"].values()))["env"])
        self.assertEqual(len(book.load()["machines"]), 28)
        self.assertEqual(book.committed(), 14_520_000)       # an open run counts at its reservation

    def test_refuses_a_run_that_would_pass_the_cap(self):
        book = self.ledger()
        book.reserve(OTHER_RUN, 145_000_000, ledger.HARD_CAP)
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("refusing to start", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)

    def test_cap_can_be_lowered(self):
        self.ledger()
        provider = FakeProvider()
        with self.assertRaises(RigError):
            self.up(provider, cap=5.0)
        self.assertEqual(provider.count("POST", "/instances"), 0)

    def test_a_crash_between_create_and_record_leaves_a_trace_and_is_swept(self):
        book = self.ledger()
        provider = FakeProvider()
        with mock.patch.object(ledger.Ledger, "created", side_effect=OSError("disk")):
            with self.assertRaises(OSError):
                self.up(provider)
        self.assertEqual(provider.deleted(), ["new-1"])       # found by its tags, not by the ledger
        self.assertEqual(provider.instances, {})
        entry, = book.load()["machines"]
        self.assertIsNone(entry["id"])
        self.assertIsNotNone(entry["gone_unix"])              # closed only after the verified sweep
        self.assertEqual(book.committed(), 55_000)            # billed as one started hour

    def test_an_entry_closes_only_after_the_account_is_verified_clean(self):
        book = self.booked(now=0)
        book.intent(RUN, "l", "p", 55_000, now=0)
        book.created("l", "id-a")
        provider = FakeProvider([ours("a")], stuck={"id-a"})
        with mock.patch.object(cloud, "VERIFY_SECONDS", 0):
            self.assertEqual(self.sweep(provider), 2)
        self.assertIsNone(book.load()["machines"][0]["gone_unix"])
        provider.stuck.clear()
        self.assertEqual(self.sweep(provider), 0)
        self.assertIsNotNone(book.load()["machines"][0]["gone_unix"])
        self.assertTrue(book.load()["runs"][0]["settled"])

    def test_started_hours_are_billed(self):
        book = self.ledger()
        book.reserve(RUN, 0, ledger.HARD_CAP, now=0)
        book.intent(RUN, "a", "p", 55_000, now=0)
        self.assertEqual(book.committed(now=60), 55_000)
        self.assertEqual(book.committed(now=2 * 3600 + 1), 165_000)

    def test_validation_rejects_zero_prices_reversed_times_and_unknown_runs(self):
        run = {"run_id": RUN, "reserved": 1, "started_unix": 1, "settled": False}
        machine = {"run_id": RUN, "label": "l", "plan": "p", "price": 5, "intent_unix": 10,
                   "id": "a", "gone_unix": 20}
        good = {"schema": ledger.SCHEMA, "runs": [run], "machines": [machine]}
        ledger.validate(good)
        for change in ({"price": 0}, {"gone_unix": 9}, {"run_id": OTHER_RUN}):
            with self.assertRaises(RigError, msg=change):
                ledger.validate({**good, "machines": [{**machine, **change}]})

    def test_ledger_init_refuses_when_earlier_state_exists(self):
        self.record_run()                                    # a run record without a ledger
        with self.assertRaises(RigError) as refusal:
            cloud.ledger_init(self.args(), self.home)
        self.assertIn("repaired by hand", str(refusal.exception))
        self.assertFalse(ledger.Ledger(self.home.path).path.exists())


class Up(CloudCase):
    def test_full_layout_with_both_tags_on_every_machine(self):
        self.ledger()
        provider = FakeProvider()
        self.assertEqual(self.up(provider), 0)
        self.assertEqual(len(provider.instances), 28)
        run = self.home.current()
        for made in provider.instances.values():
            self.assertEqual(made["tags"], ["perf-rig", f"perf-rig-run-{run['run_id']}"])
        self.assertEqual(run["validators"], 25)
        self.assertEqual(run["watchdog_deadline_unix"], run["started_unix"] + 4 * 3600)
        self.assertEqual(self.systemd.timers[run["watchdog_unit"]]["deadline"], run["watchdog_deadline_unix"])
        self.assertEqual(run["ssh_key"]["fingerprint"], vultr.fingerprint(PUBLIC_KEY))
        self.assertNotIn(KEY, json.dumps(run))
        self.assertNotIn(KEY, " ".join(self.systemd.timers[run["watchdog_unit"]]["command"]))
        env_file = self.home.run_dir(run["run_id"]) / "watchdog.env"
        self.assertEqual(env_file.stat().st_mode & 0o777, 0o600)

    def test_refuses_when_the_watchdog_cannot_be_created(self):
        self.ledger()
        self.systemd.works = False
        provider = FakeProvider()
        with self.assertRaises(RigError):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(provider.count("POST", "/ssh-keys"), 0)
        self.assertEqual(list(self.home.path.rglob("watchdog.env")), [])  # the key file is not left behind
        self.assertEqual(ledger.Ledger(self.home.path).load()["runs"], [])  # and nothing was reserved

    def test_refuses_when_the_timer_is_not_active(self):
        self.ledger()
        self.systemd.timer_active = lambda unit: False
        provider = FakeProvider()
        with self.assertRaises(RigError):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 0)

    def test_refuses_while_machines_exist_or_a_watchdog_is_pending(self):
        self.ledger()
        with self.assertRaises(RigError):
            self.up(FakeProvider([ours("left-over")]))
        self.systemd.timers[cloud.unit_name(OTHER_RUN)] = {}
        provider = FakeProvider()
        with self.assertRaises(RigError):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 0)

    def test_needs_the_operator_address(self):
        self.ledger()
        for bad in ("", "example.org", "127.0.0.1", "0.0.0.0", "2001:db8::1", "1.2.3.4; rm -rf /"):
            with self.assertRaises(RigError):
                self.up(FakeProvider(), operator_ip=bad)

    def test_falls_back_to_13_and_says_so_loudly(self):
        self.ledger()
        provider = FakeProvider(limit=20)
        self.assertEqual(self.up(provider), 0)
        run = self.home.current()
        self.assertEqual((run["validators"], len(run["machines"])), (13, 16))
        self.assertIn("FALLING BACK TO 13 VALIDATORS", self.text.getvalue())
        self.assertEqual(len(provider.deleted()), 20)
        self.assertEqual(len(provider.instances), 16)
        self.assertEqual(provider.count("DELETE", f"/ssh-keys/{run['ssh_key']['id']}"), 0)
        self.assertEqual(self.systemd.stopped, [])            # the watchdog stayed through the fallback

    def test_gives_up_cleanly_when_13_is_refused_too(self):
        book = self.ledger()
        provider = FakeProvider(limit=5)
        with self.assertRaises(RigError):
            self.up(provider)
        self.assertEqual(provider.instances, {})
        self.assertTrue(all(m["gone_unix"] is not None for m in book.load()["machines"]))

    def test_a_provisioning_failure_sweeps_at_once(self):
        self.ledger()
        provider = FakeProvider()

        def broken(home, run, client):
            raise RigError("ssh failed")
        with self.assertRaises(RigError):
            self.up(provider, prepare=broken)
        self.assertEqual(len(provider.deleted()), 28)
        self.assertEqual(provider.instances, {})
        self.assertIn("START FAILED", self.text.getvalue())
        self.assertEqual(len(self.systemd.stopped), 1)        # verified clean, so its timer may go
        self.assertEqual([k for k in provider.keys if k != "mine"], [])

    def test_a_failed_sweep_after_a_failed_start_keeps_the_watchdog(self):
        self.ledger()
        provider = FakeProvider(stuck={"new-3"})

        def broken(home, run, client):
            raise RigError("ssh failed")
        with mock.patch.object(cloud, "VERIFY_SECONDS", 0), self.assertRaises(RigError):
            self.up(provider, prepare=broken)
        self.assertEqual(self.systemd.stopped, [])
        self.assertEqual(len(self.systemd.timers), 1)
        self.assertIn("NOT VERIFIED", self.text.getvalue())

    def test_a_machine_created_without_tags_is_kept_on_record_until_it_is_gone(self):
        book = self.ledger()
        provider = FakeProvider(untagged_create=True)
        with self.assertRaises(vultr.Untagged):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 1)
        self.assertEqual(provider.deleted(), [])              # not provably ours: never deleted
        run = self.home.current()
        self.assertEqual([(e["state"], e["id"]) for e in run["creates"]], [("untagged", "new-1")])  # its id is kept
        self.assertFalse(run["clean"])
        self.assertEqual(self.systemd.stopped, [])            # the watchdog stays
        self.assertTrue((self.home.run_dir(run["run_id"]) / "watchdog.env").exists())
        entry, = book.load()["machines"]
        self.assertEqual((entry["id"], entry["gone_unix"]), ("new-1", None))   # its cost stays open
        self.assertFalse(book.load()["runs"][0]["settled"])
        self.assertIn("ARE BILLED: new-1", self.text.getvalue())
        self.assertEqual(self.sweep(provider), 2)             # loud and non-zero for as long as it exists
        self.assertEqual(provider.deleted(), [])
        del provider.instances["new-1"]                       # the operator removes it by hand
        self.assertEqual(self.sweep(provider), 0)             # its absence is verified by id
        self.assertTrue(self.home.read_run(run["run_id"])["clean"])
        self.assertIsNotNone(book.load()["machines"][0]["gone_unix"])
        self.assertEqual(len(self.systemd.stopped), 1)

    def test_refuses_without_lingering(self):
        self.ledger()
        self.systemd.linger = False
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("lingering", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(self.systemd.timers, {})

    def test_the_timer_is_set_for_an_absolute_utc_moment(self):
        calls = []
        systemd = cloud.Systemd()
        systemd._run = lambda *command: calls.append(command) or subprocess.CompletedProcess(command, 0, "", "")
        systemd.start_timer("perf-rig-watchdog-x", 1797550000, "/e", "/l", ["true"])
        command, = calls
        moment = time.strftime("%Y-%m-%d %H:%M:%S UTC", time.gmtime(1797550000))
        self.assertIn(f"--on-calendar={moment}", command)
        self.assertFalse([part for part in command if part.startswith("--on-active")])

    def test_only_a_definite_refusal_triggers_the_fallback(self):
        for status in (500, 503, 429, 408):
            folder = tempfile.TemporaryDirectory()
            self.addCleanup(folder.cleanup)
            self.home, self.systemd = cloud.Home(Path(folder.name) / "state"), FakeSystemd()
            book = self.ledger()
            provider = FakeProvider()

            def flaky(method, url, body, key, status=status, provider=provider):
                if method == "POST" and url.endswith("/instances") and provider.created == 3:
                    provider.created += 1
                    return status, {"error": "try later"}
                return provider(method, url, body, key)
            client = vultr.Vultr(KEY, flaky)
            with mock.patch.object(cloud, "make_keys", lambda f: PUBLIC_KEY):
                with self.assertRaises(vultr.Uncertain):
                    cloud.up(self.args(), self.home, client, self.systemd,
                             sleep=lambda _: None, prepare=lambda *a: None, key=KEY)
            self.assertNotIn("FALLING BACK", self.text.getvalue(), status)
            self.assertEqual(provider.instances, {})              # what was tagged is deleted
            run = self.home.current()
            states = [entry["state"] for entry in run["creates"]]
            self.assertEqual(states, ["created"] * 3 + ["unknown"])
            self.assertEqual(len(book.unconfirmed()), 1)          # the intent was kept, not withdrawn
            self.assertFalse(book.load()["runs"][0]["settled"])   # the reservation is not released
            self.assertEqual(self.systemd.stopped, [])            # the watchdog is not retired
            self.assertIn("UNKNOWN OUTCOME", self.text.getvalue())
            # Time alone never closes it: any number of clean sweeps later it is still open.
            for _ in range(5):
                self.assertEqual(cloud.sweep(self.args(), self.home, client, self.systemd, sleep=lambda _: None), 2)
            self.assertFalse(self.home.current()["clean"])

    def test_the_operator_closes_an_unknown_create_with_resolve(self):
        book = self.booked()
        self.record_run(creates=[{"label": "l-1", "state": "unknown", "id": None, "price": 55_000},
                                 {"label": "l-2", "state": "intent", "id": None, "price": 55_000}])
        book.intent(RUN, "l-1", "p", 55_000)
        book.intent(RUN, "l-2", "p", 55_000)
        self.systemd.timers[cloud.unit_name(RUN)] = {}
        provider = FakeProvider([theirs("perf-rig-label-only", [], )])
        provider.instances["id-perf-rig-label-only"]["label"] = "l-1"   # same label, no tags
        self.assertEqual(self.sweep(provider), 2)
        for bad in ({"instance": None, "none": False}, {"instance": "abcdefgh", "none": True},
                    {"instance": "x y", "none": False}):
            with self.assertRaises(RigError):
                cloud.resolve(self.args(run=RUN, **bad), self.home)
        # First request: the operator found the machine it produced. It is not deleted on that say-so.
        cloud.resolve(self.args(run=RUN, instance="id-perf-rig-label-only", none=False), self.home)
        self.assertEqual(self.sweep(provider), 2)                 # the other request is still unknown
        cloud.resolve(self.args(run=RUN, instance=None, none=True), self.home)
        self.assertEqual(self.sweep(provider), 2)                 # and the named machine still exists
        self.assertEqual(provider.deleted(), [])                  # a label never authorises a deletion
        self.assertEqual(self.systemd.stopped, [])
        del provider.instances["id-perf-rig-label-only"]          # removed by hand at the provider
        self.assertEqual(self.sweep(provider), 0)
        self.assertTrue(self.home.read_run(RUN)["clean"])
        self.assertTrue(book.load()["runs"][0]["settled"])
        with self.assertRaises(RigError):
            cloud.resolve(self.args(run=RUN, instance=None, none=True), self.home)

    def test_the_run_file_holds_the_intent_before_and_the_id_after_each_create(self):
        self.ledger()
        seen = []

        def before(method, path):
            if method == "POST" and path == "/instances":
                run_id, = self.home.run_ids()
                seen.append([(e["state"], e["id"]) for e in self.home.read_run(run_id)["creates"]])
        provider = FakeProvider(before=before)
        self.up(provider, validators=6)
        self.assertEqual(seen[0], [("intent", None)])                               # before the first request
        self.assertEqual(seen[1], [("created", "new-1"), ("intent", None)])         # its id, then the next intent
        final = self.home.current()["creates"]
        self.assertEqual([e["state"] for e in final], ["created"] * 9)
        self.assertEqual(len(list(self.home.run_dir(self.home.current()["run_id"]).glob("run.json.tmp"))), 0)

    def test_the_fallback_is_checked_against_the_money_again(self):
        book = self.ledger()
        provider = FakeProvider(limit=20)
        with mock.patch.object(ledger.Ledger, "run_cost", return_value=10**9), self.assertRaises(RigError) as no:
            self.up(provider)
        self.assertIn("fallback would pass", str(no.exception))
        self.assertEqual(provider.created, 20)                 # no machine of a fallback attempt
        self.assertNotIn("FALLING BACK", self.text.getvalue())
        self.assertEqual(provider.instances, {})
        self.assertTrue(book.load()["runs"][0]["settled"])

    def test_no_machine_is_asked_for_once_the_run_is_retired_or_past_its_deadline(self):
        self.ledger()
        provider = FakeProvider()

        def retire_midway(method, path):
            if method == "POST" and path == "/instances" and provider.created == 4:
                run_id, = self.home.run_ids()
                cloud.retire(self.home, run_id)                # the watchdog fired meanwhile
        provider.before = retire_midway
        with self.assertRaises(RigError) as stop:
            self.up(provider)
        self.assertIn("retired", str(stop.exception))
        self.assertEqual(provider.created, 5)                  # the request in flight, and none after it
        self.assertEqual(provider.instances, {})
        run = {"run_id": RUN, "watchdog_deadline_unix": 1000}
        with self.assertRaises(RigError):
            cloud.may_create(self.home, run, now=1000)
        cloud.may_create(self.home, run, now=999)


class Binding(CloudCase):
    """A rental is tied to its provider account, its machines by id, its money and its own code."""

    def rented(self, provider, **values):
        self.ledger()
        self.assertEqual(self.up(provider, **values), 0)
        return self.home.current()

    def test_a_sweep_with_another_accounts_key_settles_nothing(self):
        provider = FakeProvider()
        run = self.rented(provider, validators=6)
        self.assertEqual(set(run["account"]), {"identity", "salt", "key_hash"})
        self.assertNotIn(KEY, json.dumps(run))
        book = ledger.Ledger(self.home.path)
        provider.account = {"name": "Someone Else", "email": "other@example.org"}
        self.assertEqual(self.sweep(provider), 2)
        self.assertIn("WRONG PROVIDER ACCOUNT", self.text.getvalue())
        self.assertEqual(provider.deleted(), [])
        self.assertFalse(book.load()["runs"][0]["settled"])
        self.assertEqual(self.systemd.stopped, [])
        self.assertFalse(self.home.current()["clean"])
        # The same account under a different key is refused as well.
        provider.account = {"name": "Test Account", "email": "ops@example.org"}
        other_key = vultr.Vultr("OTHERKEY0123456789abcd", lambda m, u, b, k: provider(m, u, b, KEY))
        self.assertEqual(cloud.sweep(self.args(), self.home, other_key, self.systemd, sleep=lambda _: None), 2)
        self.assertEqual(provider.deleted(), [])
        self.assertEqual(self.sweep(provider), 0)                 # the run's own key and account

    def test_a_machine_that_lost_or_gained_a_tag_keeps_the_run_open(self):
        provider = FakeProvider()
        run = self.rented(provider, validators=6)
        book = ledger.Ledger(self.home.path)
        provider.instances["new-2"]["tags"] = ["perf-rig"]                              # lost its run tag
        provider.instances["new-5"]["tags"] += ["keep-me"]                              # gained a third tag
        self.assertEqual(self.sweep(provider), 2)
        self.assertEqual(sorted(provider.instances), ["new-2", "new-5"])                # never deleted
        self.assertNotIn("new-2", provider.deleted())
        self.assertIn("new-2, new-5", self.text.getvalue())
        self.assertEqual(self.systemd.stopped, [])                                      # the watchdog stays
        self.assertFalse(self.home.current()["clean"])
        open_ids = sorted(m["id"] for m in book.load()["machines"] if m["gone_unix"] is None)
        self.assertEqual(open_ids, ["new-2", "new-5"])                                  # still on the books
        self.assertFalse(book.load()["runs"][0]["settled"])
        provider.instances.clear()                                                      # removed by hand
        self.assertEqual(self.sweep(provider), 0)
        self.assertTrue(self.home.read_run(run["run_id"])["clean"])

    def test_absence_needs_both_the_listing_and_the_lookup_by_id(self):
        provider = FakeProvider([theirs("a", [])])
        client = self.client(provider)
        self.assertEqual(cloud.still_present(client, {"id-a", "id-gone"}), {"id-a"})
        hidden = FakeProvider()
        hidden.instances["id-b"] = theirs("b", [])
        real_page = hidden.page
        hidden.page = lambda items, field, query: real_page([] if field == "instances" else items, field, query)
        self.assertEqual(cloud.still_present(self.client(hidden), {"id-b"}), {"id-b"})  # the lookup still finds it
        broken = FakeProvider(broken_listing_after=0)
        self.assertEqual(cloud.still_present(self.client(broken), {"x", "y"}), {"x", "y"})

    def test_the_fallback_needs_every_refused_machine_confirmed_gone(self):
        self.ledger()
        provider = FakeProvider(limit=20)

        def detag(method, path):
            if method == "POST" and path == "/instances" and provider.created == 19 and "new-4" in provider.instances:
                provider.instances["new-4"]["tags"] = ["perf-rig"]
        provider.before = detag
        with self.assertRaises(RigError) as stop:
            self.up(provider)
        self.assertIn("not confirmed for every machine", str(stop.exception))
        self.assertNotIn("FALLING BACK", self.text.getvalue())
        self.assertEqual(provider.created, 20)
        self.assertIn("new-4", provider.instances)

    def test_the_watchdog_runs_a_copy_of_the_rig_kept_with_the_run(self):
        run = self.rented(FakeProvider(), validators=6)
        folder = self.home.run_dir(run["run_id"])
        command = self.systemd.timers[run["watchdog_unit"]]["command"]
        self.assertEqual(command[1], str(folder / "watchdog-code" / "rig"))
        self.assertTrue((folder / "watchdog-code" / "riglib" / "cloud.py").exists())
        self.assertEqual((folder / "watchdog-code").stat().st_mode & 0o777, 0o700)
        check = subprocess.run([sys.executable, command[1], "--version"], capture_output=True, text=True,
                               env=network.safe_env())
        self.assertEqual((check.returncode, check.stdout.strip()), (0, cloud.VERSION))

    def test_nothing_is_rented_when_the_copy_does_not_start(self):
        self.ledger()
        provider = FakeProvider()
        with mock.patch.object(cloud, "VERSION", "another version"), self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("does not start", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(self.systemd.timers, {})

    def test_each_machine_is_reserved_and_recorded_at_its_own_regions_rate(self):
        provider = FakeProvider(region_prices={"sgp": 0.07, "nrt": 0.08, "sao": 0.09})  # only where it differs
        run = self.rented(provider, validators=6)
        book = ledger.Ledger(self.home.path).load()
        self.assertEqual(run["rates_microusd_per_hour"],
                         {"vc2-4c-8gb": {"ewr": 55_000, "fra": 55_000, "lhr": 55_000, "nrt": 80_000,
                                         "sea": 55_000, "sgp": 70_000}})
        by_label = {m["label"].split("6v-")[1]: m["price"] for m in book["machines"]}
        self.assertEqual((by_label["validator-5"], by_label["validator-0"], by_label["client-far"]),
                         (80_000, 55_000, 80_000))
        # validators: one per region; proxy and near client in fra; far client in nrt
        hourly = 4 * 55_000 + 70_000 + 80_000 + 2 * 55_000 + 80_000
        self.assertEqual(book["runs"][0]["reserved"], hourly * 6)
        self.assertNotIn("ASSUMED", run["price_basis"])

    def test_a_plan_not_sold_in_a_region_or_a_malformed_price_is_refused(self):
        self.ledger()
        provider = FakeProvider(locations=["ewr", "sea", "lhr", "fra", "sgp"])       # not in Tokyo
        with self.assertRaises(RigError) as refusal:
            self.up(provider, validators=6)
        self.assertIn("not sold in nrt", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)
        for bad in ({"fra": 0.06}, {"fra": {"hourly_cost": None}}, {"fra": {"hourly_cost": "0.06"}}):
            entry = {"id": "p", "hourly_cost": 0.055, "locations": ["fra"], "location_cost": bad}
            client = vultr.Vultr(KEY, lambda *call, entry=entry: (200, {"plans": [entry]}))
            with self.assertRaises(RigError, msg=bad):
                client.plan_rates("p", ["fra"])

    def test_the_image_list_is_read_without_paging_data(self):
        self.assertEqual(self.client(FakeProvider()).os_id(cloud.SYSTEM_IMAGE), 2284)
        # The machine listing stays strict: without paging data nothing is concluded from it.
        with self.assertRaises(vultr.Uncertain):
            vultr.Vultr(KEY, lambda *call: (200, {"instances": []})).inventory()

    def test_the_legacy_tag_field_never_makes_a_machine_ours(self):
        record = theirs("x", [])
        self.assertEqual(record["tag"], "perf-rig")
        self.assertIsNone(vultr.owner_run(record))
        provider = FakeProvider([record])
        self.ledger()
        self.sweep(provider)
        self.assertEqual(provider.deleted(), [])

    def test_a_run_starts_only_within_140_dollars_and_reserves_six_hours(self):
        book = self.ledger()
        book.reserve(OTHER_RUN, 126_000_000, ledger.HARD_CAP)     # 126 + 14.52 is over 140, under 150
        self.home.write_run({"run_id": OTHER_RUN, "clean": True})
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("refusing to start", str(refusal.exception))
        self.assertIn("140.00", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(provider.count("POST", "/ssh-keys"), 0)
        self.assertEqual((28 + 16) * 55_000 * 6, 14_520_000)

    def test_the_ledger_must_account_for_what_the_run_files_name(self):
        book = self.booked(OTHER_RUN)
        self.home.write_run({"run_id": OTHER_RUN, "clean": True,
                             "creates": [{"label": "l", "state": "created", "id": "lost-1"}]})
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("does not account for (lost-1)", str(refusal.exception))
        self.assertEqual(provider.requests, [])
        book.intent(OTHER_RUN, "l", "p", 55_000)
        book.created("l", "lost-1")
        book.settle_all()
        self.assertEqual(self.up(provider, validators=6), 0)      # accounted for: a run may start

    def test_a_settled_run_without_machines_stops_a_new_run(self):
        book = self.booked(OTHER_RUN)
        book.settle_all()
        provider = FakeProvider()
        with self.assertRaises(RigError) as refusal:
            self.up(provider)
        self.assertIn("without any machine", str(refusal.exception))
        self.assertEqual(provider.requests, [])

    def test_a_failure_before_any_create_always_removes_the_credentials(self):
        book = self.ledger()
        provider = FakeProvider()
        real = provider.__call__
        folder_seen = []

        def failing(method, url, body, key):
            if method == "POST" and url.endswith("/ssh-keys"):
                return 500, {"error": "down"}
            if method == "GET" and url.split("?")[0].endswith("/instances") and folder_seen:
                return 200, {"instances": "unavailable"}          # every later listing fails too
            return real(method, url, body, key)

        def keys(folder):
            folder_seen.append(folder)
            (folder / "id_ed25519").write_text("secret")
            (folder / "tunnel_ed25519").write_text("secret")
            return PUBLIC_KEY
        self.systemd.stop = mock.Mock(side_effect=RigError("systemd did not answer"))
        with mock.patch.object(cloud, "make_keys", keys), self.assertRaises(RigError):
            cloud.up(self.args(), self.home, vultr.Vultr(KEY, failing), self.systemd,
                     sleep=lambda _: None, prepare=lambda *a: None, key=KEY)
        folder, = folder_seen
        self.assertFalse((folder / "id_ed25519").exists())
        self.assertFalse((folder / "tunnel_ed25519").exists())
        self.assertFalse((folder / "watchdog.env").exists())      # the key file too
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(book.load()["runs"], [])                 # nothing was rented: nothing stays reserved
        self.assertIn("BEFORE ANY MACHINE WAS ASKED FOR", self.text.getvalue())
        run_id, = self.home.run_ids()
        self.assertEqual(self.home.read_run(run_id)["cleanup_pending"], ["watchdog timer"])  # kept, to retry


class Packed(CloudCase):
    """Several validators on one large machine in each region."""

    def test_25_validators_fit_on_nine_machines_with_their_own_cores(self):
        machines, placement = ledger.packed_layout(25)
        self.assertEqual(len(machines), 9)
        hosts = [m for m in machines if m["role"] == "host"]
        self.assertEqual([(m["name"], m["plan"]) for m in hosts],
                         [(f"host-{r}", "vhp-12c-24gb-amd") for r in ("ewr", "sea", "lhr", "fra", "sgp", "nrt")])
        self.assertEqual([(m["name"], m["region"], m["plan"]) for m in machines[6:]],
                         [("proxy", "fra", "vc2-4c-8gb"), ("client-near", "fra", "vc2-4c-8gb"),
                          ("client-far", "nrt", "vc2-4c-8gb")])
        per_host = {}
        for entry in placement:
            per_host.setdefault(entry["host"], []).append(entry)
        self.assertEqual([len(per_host[m["name"]]) for m in hosts], [5, 4, 4, 4, 4, 4])
        self.assertEqual([entry["name"] for entry in per_host["host-ewr"]],
                         ["validator-0", "validator-6", "validator-12", "validator-18", "validator-24"])
        self.assertEqual(placement[18], {"name": "validator-18", "host": "host-ewr", "region": "ewr", "slot": 3,
                                         "cores": [6, 7], "memory_max": "4G"})

    def test_no_two_validators_on_a_host_share_a_core(self):
        for count in (25, 13, 6):
            machines, placement = ledger.packed_layout(count)
            self.assertEqual(len(placement), count)
            self.assertEqual([entry["name"] for entry in placement], network.validator_ids(count))
            for host in {entry["host"] for entry in placement}:
                cores = [core for entry in placement if entry["host"] == host for core in entry["cores"]]
                self.assertEqual(len(cores), len(set(cores)), (count, host))
                self.assertLess(max(cores), ledger.HOST_CORES)
                self.assertTrue(all(len(e["cores"]) == 2 for e in placement if e["host"] == host))
            self.assertEqual(len(machines), min(count, 6) + 3)
            spread = ledger.region_spread(count)
            self.assertEqual([entry["region"] for entry in placement], spread)   # the same regions as unpacked

    def test_cost_uses_each_machines_own_plan(self):
        self.ledger()
        provider = FakeProvider()
        self.assertEqual(self.up(provider, packed=True), 0)
        self.assertEqual(len(provider.instances), 9)
        book = ledger.Ledger(self.home.path).load()
        prices = sorted(m["price"] for m in book["machines"])
        self.assertEqual(prices, [55_000] * 3 + [197_000] * 6)
        hourly = 6 * 197_000 + 3 * 55_000
        self.assertEqual(book["runs"][0]["reserved"], hourly * 6)            # six started hours, no fallback
        plans = sorted((made["plan"], made["region"]) for made in provider.instances.values())
        self.assertEqual(plans.count(("vhp-12c-24gb-amd", "sgp")), 1)
        self.assertEqual(plans.count(("vc2-4c-8gb", "fra")), 2)
        run = self.home.current()
        self.assertEqual((run["layout"], run["validators"], len(run["placement"])), ("packed", 25, 25))
        self.assertIn("share one disk", run["layout_note"])
        self.assertIn("no network distance", run["layout_note"])
        self.assertEqual(set(run["rates_microusd_per_hour"]), {"vc2-4c-8gb", "vhp-12c-24gb-amd"})

    def test_the_unpacked_layout_is_unchanged(self):
        self.ledger()
        provider = FakeProvider()
        self.assertEqual(self.up(provider, validators=6), 0)
        run = self.home.current()
        self.assertNotIn("placement", run)
        self.assertEqual(len(run["machines"]), 9)
        nodes = ledger.validator_nodes(run)
        self.assertEqual([(n["name"], n["host"], n["cores"]) for n in nodes],
                         [(f"validator-{i}", f"validator-{i}", None) for i in range(6)])

    def packed_run(self, count=25):
        machines, placement = ledger.packed_layout(count)
        for index, machine in enumerate(machines):
            machine["address"] = f"198.51.100.{index + 10}"
            machine["overlay"] = remote.overlay_plan(machines)[machine["name"]]
        return {"run_id": RUN, "operator_ip": "203.0.113.5", "machines": machines, "placement": placement}

    def test_packed_validators_share_their_hosts_overlay_address_and_differ_by_port(self):
        run = self.packed_run()
        nodes = ledger.validator_nodes(run)
        # One address for each host: the node allows an address as many connections as it
        # has validators, and treats any other source address as a stranger.
        self.assertEqual(sorted({n["overlay"] for n in nodes}), [f"10.213.77.{n}" for n in range(1, 7)])
        self.assertEqual({n["overlay"] for n in nodes if n["host"] == "host-ewr"}, {"10.213.77.1"})
        self.assertEqual(nodes[6]["address"], "198.51.100.10")                # SSH goes to its host
        ports = [(remote.P2P_BASE + 2 * i, remote.RPC_BASE + i) for i in range(25)]
        self.assertEqual(len({port for pair in ports for port in pair}), 50)  # no two validators share a port
        keys = {m["name"]: f"key-{m['name']}" for m in run["machines"]}
        config = remote.overlay_config(run["machines"][0], run, keys)
        self.assertEqual(config.count("Address = "), 1)
        self.assertIn("AllowedIPs = 10.213.77.2/32\n", config)
        run["placement"][0]["overlay"] = "10.213.77.101"                       # a stale record is ignored
        self.assertEqual(ledger.validator_nodes(run)[0]["overlay"], "10.213.77.1")

    def test_a_host_opens_each_of_its_validators_ports_to_the_overlay_only(self):
        run = self.packed_run()
        rules = [line for line in remote.firewall_script(run["machines"][0], run).splitlines()
                 if "allow proto tcp" in line and not line.endswith("port 22 >/dev/null")]
        ports = sorted({int(line.split("port ")[1].split()[0]) for line in rules})
        mine = [0, 6, 12, 18, 24]
        self.assertEqual(ports, sorted([remote.P2P_BASE + 2 * i for i in mine] + [remote.RPC_BASE + i for i in mine]))
        self.assertTrue(all(line.split()[5].startswith("10.213.77.") for line in rules))
        peer_rules = [line for line in rules if f"port {remote.P2P_BASE + 12} " in line]
        self.assertEqual(sorted(line.split()[5] for line in peer_rules), [f"10.213.77.{n}" for n in range(1, 7)])
        rpc_rules = [line for line in rules if f"port {remote.RPC_BASE + 12} " in line]
        self.assertEqual(sorted(line.split()[5] for line in rpc_rules), ["10.213.77.1", "10.213.77.7"])
        proxy_rules = remote.firewall_script(run["machines"][6], run)
        self.assertNotIn(str(remote.P2P_BASE), proxy_rules)

    def test_a_packed_validators_services_run_in_its_own_slice(self):
        run = self.packed_run()
        node = ledger.validator_nodes(run)[18]
        self.assertEqual(remote.slice_name("validator-18"), "perfrigvalidator18.slice")
        self.assertNotIn("-", remote.slice_name("validator-18").removesuffix(".slice"))
        self.assertEqual(remote.slice_file(node).split("[Slice]")[1].strip(), "AllowedCPUs=6-7\nMemoryMax=4G")
        self.assertEqual(remote.slice_file(node, pin=False).split("[Slice]")[1].strip(), "MemoryMax=4G")
        deployment = remote.Deployment.__new__(remote.Deployment)
        deployment.layout = network.Layout("/opt/perf-rig/net", "/n")
        deployment.validators = ledger.validator_nodes(run)
        deployment.names = [n["name"] for n in deployment.validators]
        deployment.timers, deployment.extra_validator_env = {}, {}
        scripts = []
        deployment.ssh = mock.Mock(run=lambda address, script, **k: scripts.append((address, script)))
        deployment.start_validator(node)
        deployment.start_rpc(node)
        for address, script in scripts:
            self.assertEqual(address, "198.51.100.10")
            self.assertIn("--slice=perfrigvalidator18.slice", script)
            self.assertIn("--bind-host 10.213.77.1 ", script)
        self.assertIn(f"--port {remote.RPC_BASE + 18}", scripts[1][1])
        plain = remote.unit("validator-0", ["/n", "x"])
        self.assertNotIn("--slice", plain)                                   # unpacked: no limits

    def test_the_host_plan_is_the_cheapest_big_enough_one_in_stock_everywhere(self):
        self.ledger()
        provider = FakeProvider(out_of_stock={"vhp-12c-24gb-amd": ["sea"]})
        provider.prices.update({"voc-c-16c-32gb": 0.32, "vc2-16c-64gb": 0.44})
        self.assertEqual(self.up(provider, packed=True), 0)
        run = self.home.current()
        self.assertEqual((run["host_plan"], run["host_cores"]), ("voc-c-16c-32gb", 16))
        hosts = [made for made in provider.instances.values() if "host-" in made["label"]]
        self.assertEqual({made["plan"] for made in hosts}, {"voc-c-16c-32gb"})
        self.assertIn("host plan voc-c-16c-32gb", self.text.getvalue())

    def test_a_plan_out_of_stock_is_refused_before_anything_is_created(self):
        self.ledger()
        for options, values in (({"out_of_stock": {"vhp-12c-24gb-amd": ["sea"]}}, {"packed": True}),
                                ({"out_of_stock": {"vhp-12c-24gb-amd": ["sea"]}},
                                 {"packed": True, "host_plan": "vhp-12c-24gb-amd"}),
                                ({"out_of_stock": {"vc2-4c-8gb": ["nrt"]}}, {"validators": 6})):
            provider = FakeProvider(**options)
            with self.assertRaises(RigError) as refusal:
                self.up(provider, **values)
            self.assertIn("Nothing was created", str(refusal.exception))
            self.assertEqual(provider.count("POST", "/instances"), 0)
            self.assertEqual(provider.count("POST", "/ssh-keys"), 0)
            self.assertEqual(self.systemd.timers, {})
        with self.assertRaises(RigError):
            self.up(FakeProvider(), packed=True, host_plan="vc2-4c-8gb")   # too small for five validators
        self.assertEqual(ledger.packed_needs(25), (10, 22528))
        self.assertEqual(ledger.packed_needs(6), (2, 6144))

    def test_the_account_ceiling_is_checked_before_anything_is_created(self):
        self.ledger()
        provider = FakeProvider([theirs(f"other-{n}", []) for n in range(22)])
        with self.assertRaises(RigError) as refusal:
            self.up(provider, packed=True, max_account_machines=30)       # 22 held + 9 wanted
        self.assertIn("holds 22 machines and this run needs 9", str(refusal.exception))
        self.assertEqual(provider.count("POST", "/instances"), 0)
        self.assertEqual(provider.count("POST", "/ssh-keys"), 0)
        self.assertEqual(self.systemd.timers, {})
        self.assertEqual(ledger.Ledger(self.home.path).load()["runs"], [])
        provider.instances.pop("id-other-0")                              # 21 held + 9 wanted fits
        self.assertEqual(self.up(provider, packed=True, max_account_machines=30), 0)
        self.assertEqual(cli.argument_parser().parse_args(
            ["cloud", "up", "--operator-ip", "203.0.113.5"]).max_account_machines, 30)

    def test_the_instance_limit_refusal_tries_no_fallback(self):
        book = self.ledger()
        provider = FakeProvider(limit=5, limit_text="You have reached the maximum number of active instances "
                                                    "for this account")
        with self.assertRaises(RigError) as refusal:
            self.up(provider)                                             # 25 validators, unpacked
        self.assertIn("machine limit", str(refusal.exception))
        self.assertNotIn("FALLING BACK", self.text.getvalue())
        self.assertEqual(provider.created, 5)                             # nothing of a 13-validator attempt
        self.assertEqual(provider.instances, {})                          # swept
        self.assertTrue(book.load()["runs"][0]["settled"])
        self.assertEqual(len(self.systemd.stopped), 1)


class Watchdog(CloudCase):
    def test_deletes_even_when_the_state_folder_cannot_be_written(self):
        self.ledger()
        self.record_run()
        provider = FakeProvider([ours("a")])
        with mock.patch.object(cloud, "retire", side_effect=OSError("No space left on device")), \
                mock.patch.object(cloud.Home, "lock", side_effect=OSError("Read-only file system")):
            code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                        lambda _: None, attempts=2)
        self.assertEqual(provider.deleted(), ["id-a"])       # the machines go all the same
        self.assertEqual(code, 2)                             # and it does not call that finished
        self.assertFalse(self.home.read_run(RUN)["clean"])
        self.assertIn("could not be marked retired", self.text.getvalue())
        self.assertIn("lock could not be taken", self.text.getvalue())
        # Retirement is attempted on its own, also when the lock is what fails.
        with mock.patch.object(cloud.Home, "lock", side_effect=OSError("Read-only file system")):
            cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                 lambda _: None, attempts=1)
        self.assertTrue((self.home.run_dir(RUN) / cloud.RETIRED).exists())

    def test_keeps_trying_until_verified_clean(self):
        self.ledger()
        self.record_run()
        provider = FakeProvider([ours("a")], stuck={"id-a"})
        pauses = []

        def sleep(seconds):
            pauses.append(seconds)
            if pauses.count(60) == 1:
                provider.stuck.clear()
        with mock.patch.object(cloud, "VERIFY_SECONDS", 0):
            code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd, sleep)
        self.assertEqual(code, 0)
        self.assertEqual(provider.instances, {})
        self.assertEqual([p for p in pauses if p >= 30][:2], [30, 60])
        self.assertEqual(self.systemd.stopped, [])  # a watchdog stops no timer

    def test_survives_every_kind_of_failure(self):
        self.ledger()
        self.record_run()
        provider = FakeProvider([ours("a")])
        faults = [RuntimeError("boom"), RigError("no key"), OSError("disk"), ValueError("bad")]

        def factory():
            if faults:
                raise faults.pop(0)
            return self.client(provider)
        code = cloud.watchdog_sweep(self.home, RUN, factory, self.systemd, lambda _: None)
        self.assertEqual(code, 0)
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertEqual(faults, [])

    def test_deletes_with_a_damaged_ledger_and_record_but_does_not_call_that_finished(self):
        provider = FakeProvider([ours("a")])
        self.home.path.mkdir(parents=True)
        (self.home.path / "ledger.json").write_text("{damaged")
        (self.home.path / "runs" / RUN).mkdir(parents=True)
        (self.home.path / "runs" / RUN / "run.json").write_text("not json")
        code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                    lambda _: None, attempts=3)
        self.assertEqual(provider.deleted(), ["id-a"])        # the machines go whatever the files say
        self.assertEqual(code, 2)                             # exit code 1 from the sweep is not success
        self.assertIn("sweep ended with code 1; not finished", self.text.getvalue())

    def test_without_the_lock_it_only_deletes(self):
        book = self.booked()
        book.intent(RUN, "l", "p", 55_000)
        book.created("l", "id-a")
        self.record_run()
        folder = self.home.run_dir(RUN)
        (folder / "watchdog.env").write_text("VULTR_API_KEY=x")
        (folder / "id_ed25519").write_text("secret")
        self.systemd.timers[cloud.unit_name(RUN)] = {}
        provider = FakeProvider([ours("a")])
        with self.home.lock():                                # a cloud up that has stalled
            code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                        lambda _: None, attempts=2)
            self.assertTrue((folder / cloud.RETIRED).exists())  # so that cloud up asks for nothing more
        self.assertEqual(code, 2)                             # it comes back until it can finish
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertIn("deleting machines only", self.text.getvalue())
        self.assertIsNone(book.load()["machines"][0]["gone_unix"])   # nothing settled
        self.assertFalse(book.load()["runs"][0]["settled"])
        self.assertTrue((folder / "watchdog.env").exists())          # no credential removed
        self.assertTrue((folder / "id_ed25519").exists())
        self.assertFalse(self.home.read_run(RUN)["clean"])
        self.assertEqual(self.systemd.stopped, [])
        # With the lock free again it finishes: settles, removes the credentials, marks the run clean.
        code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd, lambda _: None)
        self.assertEqual(code, 0)
        self.assertIsNotNone(book.load()["machines"][0]["gone_unix"])
        self.assertFalse((folder / "watchdog.env").exists())
        self.assertTrue(self.home.read_run(RUN)["clean"])

    def test_a_watchdog_leaves_another_runs_files_alone(self):
        self.ledger()
        self.record_run()
        self.record_run(OTHER_RUN)
        other = self.home.run_dir(OTHER_RUN)
        (other / "watchdog.env").write_text("VULTR_API_KEY=x")
        (self.home.run_dir(RUN) / "watchdog.env").write_text("VULTR_API_KEY=x")
        self.systemd.timers[cloud.unit_name(OTHER_RUN)] = {}
        code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(FakeProvider()), self.systemd,
                                    lambda _: None)
        self.assertEqual(code, 0)
        self.assertFalse((self.home.run_dir(RUN) / "watchdog.env").exists())
        self.assertTrue((other / "watchdog.env").exists())    # its timer is still pending and needs it
        self.assertFalse(self.home.read_run(OTHER_RUN)["clean"])
        self.assertEqual(self.systemd.stopped, [])

    def test_never_reports_clean_on_an_unfinished_listing(self):
        self.ledger()
        provider = FakeProvider([ours("a")], broken_listing_after=1)
        code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                    lambda _: None, attempts=4)
        self.assertEqual(code, 2)


@unittest.skipUnless(subprocess.run(["systemctl", "--user", "is-system-running"], capture_output=True,
                                    env=network.safe_env()).stdout.strip() in (b"running", b"degraded"),
                     "needs a systemd user manager")
class RealWatchdog(unittest.TestCase):
    """A real systemd user timer, a fake provider on loopback, and a parent that is killed."""

    def test_the_timer_outlives_its_parent_and_sweeps(self):
        instances = {"id-a": ours("a"), "id-live": theirs("live", [])}
        seen = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def reply(self, status, body=None):
                data = json.dumps(body).encode() if body is not None else b""
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                seen.append(("GET", self.path, self.headers.get("Authorization")))
                path = urllib.parse.urlparse(self.path).path
                if path == "/v2/instances":
                    return self.reply(200, {"instances": list(instances.values()),
                                            "meta": {"total": len(instances), "links": {"next": "", "prev": ""}}})
                found = instances.get(path.rsplit("/", 1)[1])
                self.reply(200 if found else 404, {"instance": found} if found else {"error": "gone"})

            def do_DELETE(self):
                seen.append(("DELETE", self.path, self.headers.get("Authorization")))
                instances.pop(self.path.rsplit("/", 1)[1], None)
                self.reply(204)

            def log_message(self, *args):
                pass

        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        state = Path(folder.name) / "state"
        run_id = time.strftime("%Y%m%d-%H%M%S") + "-" + os.urandom(2).hex()
        unit = cloud.unit_name(run_id)
        systemd = cloud.Systemd()
        self.addCleanup(systemd.stop, unit)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        sweeper = (f"import sys; sys.dont_write_bytecode = True; sys.path.insert(0, {str(HERE)!r})\n"
                   "from riglib import cloud, vultr\n"
                   f"home = cloud.Home({str(state)!r})\n"
                   f"api = 'http://127.0.0.1:{server.server_port}/v2'\n"
                   f"sys.exit(cloud.watchdog_sweep(home, {run_id!r}, "
                   "lambda: vultr.Vultr(vultr.key_from_environment(), api=api), cloud.Systemd()))\n")
        parent = (f"import sys, time; sys.dont_write_bytecode = True; sys.path.insert(0, {str(HERE)!r})\n"
                  "from riglib import cloud, ledger\n"
                  f"home = cloud.Home({str(state)!r})\n"
                  "ledger.Ledger.create(home.path)\n"
                  f"run = {{'run_id': {run_id!r}, 'clean': False, 'watchdog_deadline_unix': int(time.time()) + 4}}\n"
                  "home.write_run(run)\n"
                  f"cloud.start_watchdog(home, run, cloud.Systemd(), {KEY!r}, "
                  f"command=[sys.executable, '-c', {sweeper!r}])\n"
                  "print('armed', flush=True)\ntime.sleep(600)\n")
        child = subprocess.Popen([sys.executable, "-c", parent], stdout=subprocess.PIPE, text=True,
                                 env=network.safe_env())
        self.addCleanup(child.wait)
        self.assertEqual(child.stdout.readline().strip(), "armed")
        self.assertTrue(systemd.timer_active(unit))
        env_file = state / "runs" / run_id / "watchdog.env"
        self.assertEqual(env_file.stat().st_mode & 0o777, 0o600)
        child.send_signal(signal.SIGKILL)   # the command that armed the watchdog dies
        child.wait()
        child.stdout.close()
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline and (("id-a" in instances) or env_file.exists()):
            time.sleep(0.5)
        log = (state / "runs" / run_id / "watchdog.log").read_text()
        self.assertEqual(sorted(instances), ["id-live"], log)
        self.assertEqual([path for method, path, _ in seen if method == "DELETE"], ["/v2/instances/id-a"])
        self.assertTrue(all(auth == f"Bearer {KEY}" for _, _, auth in seen))
        self.assertFalse(env_file.exists(), log)             # the key file goes once verified clean
        self.assertNotIn(KEY, log)
        self.assertTrue(json.loads((state / "runs" / run_id / "run.json").read_text())["clean"])


class Layout(unittest.TestCase):
    def counts(self, validators):
        spread = ledger.region_spread(validators)
        return {region: spread.count(region) for region in ledger.REGIONS}

    def test_25_validators_sit_four_or_five_to_a_region(self):
        self.assertEqual(sorted(self.counts(25).values()), [4, 4, 4, 4, 4, 5])
        self.assertEqual(set(self.counts(25)), {"ewr", "sea", "lhr", "fra", "sgp", "nrt"})

    def test_13_and_6_validators(self):
        self.assertEqual(sorted(self.counts(13).values()), [2, 2, 2, 2, 2, 3])
        self.assertEqual(sorted(self.counts(6).values()), [1] * 6)

    def test_other_machines(self):
        machines = ledger.machine_layout(25, "vc2-2c-4gb")
        self.assertEqual(len(machines), 28)
        others = [(m["name"], m["region"]) for m in machines if m["role"] != "validator"]
        self.assertEqual(others, [("proxy", "fra"), ("client-near", "fra"), ("client-far", "nrt")])

    def test_refuses_counts_outside_the_supported_range(self):
        for count in (0, 3, 26):
            with self.assertRaises(RigError):
                ledger.region_spread(count)

    def test_plan_needs_no_key_and_makes_no_request(self):
        out = io.StringIO()
        real_home = cloud.Home
        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(os.environ, clear=True), \
                mock.patch.object(vultr, "http_transport", side_effect=AssertionError("network")), \
                mock.patch.object(cloud, "Home", lambda: real_home(Path(folder) / "state")), \
                contextlib.redirect_stdout(out):
            self.assertEqual(cli.main(["cloud", "plan"]), 0)
        self.assertIn("28 machines", out.getvalue())
        self.assertIn("about 3.08 dollars for 2 hours", out.getvalue())
        self.assertIn("estimate", out.getvalue())

    def test_a_command_that_needs_the_key_says_so(self):
        with mock.patch.dict(os.environ, clear=True), self.assertRaises(RigError):
            vultr.key_from_environment()
        with mock.patch.dict(os.environ, {"VULTR_API_KEY": "short"}), self.assertRaises(RigError):
            vultr.key_from_environment()


class WaitForMachines(unittest.TestCase):
    class Client:
        def __init__(self, statuses):
            self.statuses = statuses

        def instance(self, identifier):
            return {"id": identifier, "status": self.statuses[identifier], "main_ip": "198.51.100.7",
                    "tags": ["perf-rig", "perf-rig-run-20261218-010203-ab12"]}

    def test_the_wait_is_real_time_and_names_the_machine_that_is_not_active(self):
        run = {"run_id": "20261218-010203-ab12", "machines": [{"id": "a", "name": "proxy"}, {"id": "b", "name": "client-far"}]}
        now = [0.0]
        sleeps = []

        def sleep(seconds):
            sleeps.append(seconds)
            now[0] += 200  # each pass costs far more real time than the pause

        with self.assertRaises(cloud.RigError) as caught:
            cloud.wait_for_addresses(self.Client({"a": "active", "b": "pending"}), run, sleep,
                                     seconds=900, clock=lambda: now[0])
        self.assertEqual(len(sleeps), 5)
        self.assertIn("client-far (pending)", str(caught.exception))
        self.assertNotIn("proxy", str(caught.exception))
        self.assertEqual(run["machines"][0]["address"], "198.51.100.7")

    def test_the_wait_ends_when_every_machine_is_active(self):
        run = {"run_id": "20261218-010203-ab12", "machines": [{"id": "a", "name": "proxy"}]}
        cloud.wait_for_addresses(self.Client({"a": "active"}), run, lambda seconds: self.fail("slept"))
        self.assertEqual(run["machines"][0]["address"], "198.51.100.7")


class ProxyRegion(unittest.TestCase):
    def test_the_proxy_and_the_near_client_follow_the_region_asked_for(self):
        for machines in (ledger.machine_layout(6, "p", "ewr"), ledger.packed_layout(25, proxy="ewr")[0]):
            places = {m["name"]: m["region"] for m in machines if m["role"] in ("proxy", "client")}
            self.assertEqual(places, {"proxy": "ewr", "client-near": "ewr", "client-far": ledger.DISTANT_REGION})
        default = {m["name"]: m["region"] for m in ledger.packed_layout(25)[0]}
        self.assertEqual((default["proxy"], default["client-near"]), ("fra", "fra"))

    def test_an_unknown_region_is_refused_and_the_option_reaches_the_layout(self):
        with self.assertRaises(RigError):
            ledger.machine_layout(6, "p", "mars")
        args = cli.argument_parser().parse_args(
            ["cloud", "plan", "--validators", "25", "--packed", "--proxy-region", "ewr"])
        machines, _, _ = cloud.layouts_for(args)
        self.assertEqual(next(m["region"] for m in machines if m["name"] == "proxy"), "ewr")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            cli.argument_parser().parse_args(["cloud", "plan", "--proxy-region", "mars"])


FAKE_TOOLS = r"""
sysctl() {
  if [ "$1" = -n ]; then cat "$STATE/$2" 2>/dev/null || echo unset; return; fi
  if [ "$1" = -q ] && [ "$2" = -w ]; then echo "${3#*=}" > "$STATE/${3%%=*}"; return; fi
  if [ "$1" = -q ] && [ "$2" = -p ]; then
    while IFS= read -r line; do echo "${line#* = }" > "$STATE/${line%% = *}"; done < "$3"; return; fi
  return 1
}
modprobe() { echo "$@" >> "$STATE/modprobe"; }
ip() {
  shift
  case "$*" in
    "route show default") echo "default via 192.0.2.1 dev eth0 proto dhcp src 192.0.2.9 metric 100 initcwnd 40 initrwnd 40" ;;
    "route show dev perfrig") echo "10.213.77.0/24 proto kernel scope link src 10.213.77.7 " ;;
    "route change "*) echo "$*" >> "$STATE/changes"; echo "$*" | grep -o 'initcwnd [0-9]* initrwnd [0-9]*' > "$STATE/windows" || : > "$STATE/windows" ;;
    "route get "*) echo "$3 dev perfrig src 10.213.77.7 uid 0 $(cat "$STATE/windows" 2>/dev/null)" ;;
  esac
}
"""


class HostSettings(unittest.TestCase):
    def shell(self, script, state):
        return subprocess.run(["bash", "-seuo", "pipefail"], input=FAKE_TOOLS + script, text=True,
                              capture_output=True, env={"PATH": os.environ["PATH"], "STATE": str(state)})

    def test_parity_writes_the_three_settings_and_stock_puts_the_first_values_back(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            stock = {"net.ipv4.tcp_slow_start_after_idle": "1", "net.core.default_qdisc": "fq_codel",
                     "net.ipv4.tcp_congestion_control": "cubic"}
            for key, value in stock.items():
                (state / key).write_text(value + "\n")
            with mock.patch.object(remote, "TCP_FILE", str(state / "rig.conf")), \
                    mock.patch.object(remote, "TCP_STOCK", str(state / "stock")):
                for _ in range(2):  # a second run must not take parity for the stock values
                    done = self.shell(remote.tcp_script(), state)
                    self.assertEqual(done.returncode, 0, done.stderr)
                    self.assertEqual(remote.read_settings(done.stdout), remote.PARITY_TCP)
                self.assertIn("tcp_bbr", (state / "modprobe").read_text())
                self.assertIn("net.ipv4.tcp_congestion_control = bbr", (state / "rig.conf").read_text())
                back = self.shell(remote.tcp_script(stock=True), state)
                self.assertEqual(back.returncode, 0, back.stderr)
                self.assertEqual(remote.read_settings(back.stdout), stock)
                self.assertFalse((state / "rig.conf").exists())

    def test_the_initial_windows_go_on_both_routes_and_come_off_again(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            done = self.shell(remote.window_script(100, "10.213.77.1"), state)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(done.stdout.strip(), "100 100")
            self.assertEqual((state / "changes").read_text().splitlines(), [
                "route change default via 192.0.2.1 dev eth0 proto dhcp src 192.0.2.9 metric 100 "
                "initcwnd 100 initrwnd 100",
                "route change 10.213.77.0/24 proto kernel scope link src 10.213.77.7 dev perfrig "
                "initcwnd 100 initrwnd 100"])
            cleared = self.shell(remote.window_script(None, "10.213.77.1"), state)
            self.assertEqual(cleared.returncode, 0, cleared.stderr)
            self.assertEqual(cleared.stdout.strip(), "0 0")
            self.assertNotIn("initcwnd", (state / "changes").read_text().splitlines()[-1])

    class Ssh:
        def __init__(self, answer):
            self.answer, self.scripts = answer, []

        def run(self, address, script, timeout=0, check=True):
            self.scripts.append((address, script))
            return subprocess.CompletedProcess([], 0, self.answer(address, script), "")

    RUN = {"machines": [
        {"role": "validator", "name": "validator-0", "region": "ewr", "address": "198.51.100.1", "overlay": "10.213.77.1"},
        {"role": "proxy", "name": "proxy", "region": "fra", "address": "198.51.100.2", "overlay": "10.213.77.2"},
        {"role": "client", "name": "client-near", "region": "fra", "address": "198.51.100.3", "overlay": "10.213.77.3"}]}

    def test_a_machine_that_did_not_take_the_settings_fails_the_run(self):
        good = "".join(f"{key}={value}\n" for key, value in remote.PARITY_TCP.items())
        record = remote.ensure_tcp(self.Ssh(lambda address, script: good), self.RUN)
        self.assertEqual(record["values"], remote.PARITY_TCP)
        self.assertIn("parity", record["mode"])
        bad = good.replace("=bbr", "=cubic")
        with self.assertRaises(RigError) as caught:
            remote.ensure_tcp(self.Ssh(lambda address, script: bad if address.endswith(".2") else good), self.RUN)
        self.assertIn("proxy", str(caught.exception))
        self.assertIn("stock", remote.ensure_tcp(self.Ssh(lambda address, script: bad), self.RUN, stock=True)["mode"])

    def test_windows_are_set_on_the_proxy_and_the_validator_hosts_only_and_verified(self):
        ssh = self.Ssh(lambda address, script: "100 100\n")
        record = remote.ensure_windows(ssh, self.RUN, 100)
        self.assertEqual(sorted(address for address, _ in ssh.scripts), ["198.51.100.1", "198.51.100.2"])
        self.assertEqual((record["segments"], record["set_by_the_rig"]), (100, True))
        with self.assertRaises(RigError):
            remote.ensure_windows(self.Ssh(lambda address, script: "10 10\n"), self.RUN, 100)
        plain = remote.ensure_windows(self.Ssh(lambda address, script: "0 0\n"), self.RUN)
        self.assertEqual((plain["segments"], plain["set_by_the_rig"]), (10, False))


class SeriesChoice(unittest.TestCase):
    def test_series_are_chosen_by_name_and_run_in_the_rig_order(self):
        self.assertEqual(series.chosen(None), list(series.SERIES))
        self.assertEqual(series.chosen("payments-far, payments-near"), ["payments-near", "payments-far"])
        for bad in ("payments", ",", "payments-near,lanes"):
            with self.assertRaises(RigError):
                series.chosen(bad)

    def test_fastpay_only_runs_the_cycle_without_normal_payments(self):
        arguments = series.payments_arguments(20, 1000, cert=True, fastpay_only=True)
        self.assertEqual(arguments[:6], ["--step", "fastpay", "--payments-per-cycle", "10", "--count", "2"])
        self.assertIn("--cert", arguments)
        self.assertEqual(series.payments_arguments(20, 1000)[1], "all")
        self.assertEqual(series.payments_expected(20, True),
                         {"fast-payment": 20, "into-fastpay": 2, "out-of-fastpay": 2})
        self.assertEqual(series.payments_expected(20)["normal-payment"], 20)

    def test_a_shorter_schedule_is_estimated_shorter(self):
        everything = series.estimate_seconds(20, 1000, 60000)
        payments = series.estimate_seconds(20, 1000, 60000, names=["payments-near", "payments-far"])
        fast = series.estimate_seconds(20, 1000, 60000, names=["payments-near", "payments-far"], fastpay_only=True)
        one = series.estimate_seconds(20, 1000, 60000, names=["payments-near"], fastpay_only=True)
        self.assertTrue(everything > payments > fast > one)

    def test_the_summary_line_names_every_clock(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "payments-near"
            out.mkdir()
            series.write_lines(out / "measurements.jsonl", [{
                "step": "fast-payment", "tries": 20, "confirmed": 20, "refused": 0,
                "wait_ms": {"p50": 900, "p95": 950, "max": 990},
                "clocks_ms": {"APPLY": {"p50": 900}, "CERT": {"p50": 410}}}])
            self.assertEqual(series.summary_lines(folder), [
                "payments-near: fast-payment tries 20 confirmed 20 refused 0 p50 900 ms p95 950 ms max 990 ms"
                " APPLY p50 900 ms CERT p50 410 ms"])

    def test_the_cloud_run_options_parse(self):
        args = cli.argument_parser().parse_args([
            "cloud", "run", "--builds", "b", "--series", "payments-near", "--fastpay-only",
            "--initial-window", "100", "--stock-tcp"])
        self.assertEqual((args.series, args.fastpay_only, args.initial_window, args.stock_tcp),
                         ("payments-near", True, 100, True))


class FastpayDetail(unittest.TestCase):
    SAMPLES = [
        {"step": "into-fastpay", "accepted": True, "measured_at": "2026-12-18T10:00:00.000Z", "wait_ms": 4000},
        {"step": "fast-payment", "accepted": True, "id": "aa", "measured_at": "2026-12-18T10:00:10.000Z",
         "wait_ms": 1000.0, "clocks_ms": {"APPLY": 1000.0}},
        {"step": "fast-payment", "accepted": True, "id": "bb", "measured_at": "2026-12-18T10:00:20.250Z",
         "wait_ms": 900.0, "clocks_ms": {"APPLY": 900.0}}]

    def probe(self):
        first, second = fastpay.epoch_ms("2026-12-18T10:00:10.000Z"), fastpay.epoch_ms("2026-12-18T10:00:20.250Z")
        lines = []
        for base, slow in ((first, 300), (second, 320)):
            for validator, vote, apply in (("validator-0", 30, 60), ("validator-1", slow, 2 * slow)):
                lines.append({"k": "up", "v": validator, "m": "owned_sign_v3", "t": base + 5, "ms": vote,
                              "out": 20000, "in": 15000})
                lines.append({"k": "up", "v": validator, "m": "owned_apply_v3", "t": base + 400, "ms": apply,
                              "out": 280000, "in": 9000, "new": True})
        lines.append({"k": "up", "v": "validator-0", "m": "account", "t": first + 6, "ms": 3, "out": 90, "in": 300})
        lines.append({"k": "up", "v": "validator-0", "m": "owned_sign_v3", "t": first + 5000, "ms": 1, "out": 1, "in": 1})
        return lines

    def test_each_payment_gets_each_validators_vote_and_apply_time(self):
        self.assertEqual(fastpay.epoch_ms("1970-01-01T00:00:01.250Z"), 1250)
        rows = fastpay.per_validator(self.SAMPLES, self.probe())
        self.assertEqual([row["id"] for row in rows], ["aa", "bb"])
        self.assertEqual(rows[0]["vote_ms"], {"validator-0": 30, "validator-1": 300})
        self.assertEqual(rows[1]["apply_ms"], {"validator-0": 60, "validator-1": 640})
        self.assertEqual(rows[0]["apply_request_bytes"]["p50"], 280000)
        self.assertEqual(rows[0]["new_connections"], {"owned_sign_v3": 0, "owned_apply_v3": 2})
        regions = fastpay.by_region(rows, {"validator-0": "fra", "validator-1": "sea"})
        self.assertEqual(regions["fra"], {"vote_ms": 30, "validators": 1, "apply_ms": 60})
        self.assertEqual(regions["sea"]["apply_ms"], 600)

    def test_uploads_are_summed_from_the_first_vote_to_the_last_apply_reply(self):
        trace = [{"method": "account", "start_ms": 1, "end_ms": 5},
                 {"method": "owned_sign_v3", "start_ms": 100, "end_ms": 400},
                 {"method": "owned_sign_v3", "start_ms": 101, "end_ms": 300},
                 {"method": "owned_apply_v3", "clock": "CERT", "start_ms": 410, "end_ms": 500},
                 {"method": "owned_apply_v3", "start_ms": 510, "end_ms": 900},
                 {"method": "owned_fence_status", "start_ms": 950, "end_ms": 990},
                 {"method": "owned_sign_v3", "start_ms": 2000, "end_ms": 2300},
                 {"method": "owned_apply_v3", "start_ms": 2310, "end_ms": 2800}]
        writes = [{"k": "w", "t": 1, "n": 7}, {"k": "w", "t": 100.2, "n": 20000}, {"k": "w", "t": 101.1, "n": 20000},
                  {"k": "w", "t": 410.5, "n": 300000}, {"k": "w", "t": 510.5, "n": 300000},
                  {"k": "w", "t": 950, "n": 9}, {"k": "w", "t": 2000.5, "n": 20000}, {"k": "w", "t": 2310.1, "n": 280000}]
        self.assertEqual(fastpay.uploads(trace, writes), [640000, 300000])

    def test_addresses_and_the_token_are_taken_out_of_log_text(self):
        text = "routed to validator-3 (10.213.77.4:26653) token sekret from 198.51.100.7 v1.2 ok"
        self.assertEqual(fastpay.scrub(text, ["sekret"]),
                         "routed to validator-3 (<address>) token <removed> from <address> v1.2 ok")

    def test_the_files_are_written_beside_the_series(self):
        with tempfile.TemporaryDirectory() as folder:
            result = Path(folder)
            (result / "proxy-logs").mkdir()
            (result / "payments-near").mkdir()
            series.write_lines(result / "proxy-logs" / "probe.jsonl", self.probe())
            series.write_lines(result / "payments-near" / "samples.jsonl", self.SAMPLES)
            series.write_lines(result / "payments-near" / "trace.jsonl", [
                {"method": "owned_sign_v3", "start_ms": 10, "end_ms": 20},
                {"method": "owned_apply_v3", "start_ms": 30, "end_ms": 90}])
            series.write_lines(result / "payments-near" / "upload.jsonl", [{"k": "w", "t": 10.5, "n": 500},
                                                                           {"k": "w", "t": 30.5, "n": 700}])
            sizes = fastpay.write(result, ["payments-near", "payments-far"],
                                  {"validator-0": "fra", "validator-1": "sea"})
            self.assertEqual(sizes["owned_apply_v3"]["request_bytes"]["p50"], 280000)
            self.assertEqual(sizes["client_upload_bytes_per_fastpay_payment"]["payments-near"]["p50"], 1200)
            self.assertEqual(json.loads((result / "sizes.json").read_text()), sizes)
            self.assertEqual(len(series.read_lines(result / "payments-near" / "fastpay-validators.jsonl")), 2)
            self.assertEqual(json.loads((result / "fastpay-regions.json").read_text())["payments-near"]["sea"]["vote_ms"], 300)


NODE = next((path for path in ("/usr/bin/node", "/usr/local/bin/node") if os.access(path, os.X_OK)), None) \
    or __import__("shutil").which("node")


@unittest.skipUnless(NODE, "needs Node")
class Probe(unittest.TestCase):
    """The probe loaded into a real Node process that talks to a line server on loopback."""

    def serve(self, reply):
        import socket
        server = socket.socket()
        server.bind(("127.0.0.1", 0))
        server.listen(1)

        def answer():
            connection, _ = server.accept()
            with connection:
                data = b""
                for wanted in (1, 2):
                    while data.count(b"\n") < wanted:
                        data += connection.recv(65536)
                    connection.sendall(reply)
        thread = threading.Thread(target=answer, daemon=True)
        thread.start()
        return server, thread

    def node(self, port, role, out, script):
        env = {"PATH": os.environ["PATH"], "PERF_RIG_PROBE_ROLE": role, "PERF_RIG_PROBE_OUT": str(out),
               "PERF_RIG_PROBE_PORT": str(port), "RPC_FLEET": f"validator-7=127.0.0.1:{port}", "PORT": str(port)}
        done = subprocess.run([NODE, f"--require={HERE / 'probe.cjs'}", "-e", script], env=env,
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)

    SCRIPT = """
        const socket = require('node:net').connect(Number(process.env.PORT), '127.0.0.1');
        let replies = 0;
        socket.on('connect', () => socket.write(JSON.stringify({id: 'a', method: 'owned_apply_v3',
          params: {cert_json: 'x'.repeat(5000), secret: 'do-not-log'}}) + '\\n'));
        socket.on('data', chunk => {
          replies += chunk.toString().split('\\n').length - 1;
          if (replies === 1) { socket.write(Buffer.from('{"params":{},"method":"account"')); socket.write('}\\n'); }
          if (replies === 2) socket.end();
        });
    """

    def test_the_proxy_role_records_method_validator_sizes_and_time_and_nothing_else(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "logs" / "probe.jsonl"
            server, thread = self.serve(b'{"ok":true,"result":"' + b"y" * 300 + b'"}\n')
            self.node(server.getsockname()[1], "proxy", out, self.SCRIPT)
            thread.join(10)
            server.close()
            text = out.read_text()
            rows = [json.loads(line) for line in text.splitlines()]
            self.assertEqual([(row["v"], row["m"], row["in"]) for row in rows],
                             [("validator-7", "owned_apply_v3", 324), ("validator-7", "account", 324)])
            self.assertGreater(rows[0]["out"], 5000)
            self.assertEqual(rows[1]["out"], len('{"params":{},"method":"account"}\n'))
            self.assertEqual((rows[0].get("new"), rows[1].get("new")), (True, None))
            self.assertTrue(all(row["ms"] >= 0 and row["t"] > 1.7e12 for row in rows))
            self.assertNotIn("do-not-log", text)
            self.assertNotIn("127.0.0.1", text)

    def test_the_client_role_counts_bytes_written_to_the_proxy_port(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "upload.jsonl"
            server, thread = self.serve(b"{}\n")
            self.node(server.getsockname()[1], "client", out, self.SCRIPT)
            thread.join(10)
            server.close()
            rows = [json.loads(line) for line in out.read_text().splitlines()]
            self.assertEqual({row["k"] for row in rows}, {"w"})
            self.assertEqual(len(rows), 3)
            self.assertGreater(sum(row["n"] for row in rows), 5000)


class Remote(unittest.TestCase):
    def run_record(self):
        machines = ledger.machine_layout(6, "p")
        for index, machine in enumerate(machines):
            machine["address"] = f"198.51.100.{index + 10}"
        for machine in machines:
            machine["overlay"] = remote.overlay_plan(machines)[machine["name"]]
        return {"run_id": RUN, "operator_ip": "203.0.113.5", "machines": machines}

    def test_firewall_admits_only_the_operator_the_run_and_the_needed_ports(self):
        run = self.run_record()
        validator = run["machines"][2]
        rules = [line for line in remote.firewall_script(validator, run).splitlines() if "allow proto" in line]
        ssh = [line for line in rules if line.endswith("port 22 >/dev/null")]
        self.assertEqual(len(ssh), 1 + len(run["machines"]))
        self.assertIn("from 203.0.113.5 to any port 22", ssh[0])
        # The overlay's UDP port: from the run's other machines, at their public addresses, and no one else.
        overlay = [line for line in rules if "proto udp" in line]
        self.assertEqual(len(overlay), len(run["machines"]) - 1)
        self.assertTrue(all(f"port {remote.WG_PORT} " in line and "from 198.51.100." in line for line in overlay))
        self.assertFalse([line for line in overlay if "203.0.113.5" in line])
        # Validator ports: only from overlay addresses.
        peer = [line for line in rules if f"port {remote.P2P_BASE + 4} " in line]
        self.assertEqual(sorted(line.split()[5] for line in peer), [f"10.213.77.{n}" for n in range(1, 7)])
        rpc = [line for line in rules if f"port {remote.RPC_BASE + 2} " in line]
        self.assertEqual(sorted(line.split()[5] for line in rpc), ["10.213.77.3", "10.213.77.7"])
        self.assertEqual(len(rules), len(ssh) + len(overlay) + len(peer) + len(rpc))
        script = remote.firewall_script(validator, run)
        self.assertLess(script.index("default deny"), script.index("--force enable"))
        client = run["machines"][-1]
        self.assertFalse([line for line in remote.firewall_script(client, run).splitlines()
                          if "allow proto tcp" in line and not line.endswith("port 22 >/dev/null")])

    def test_every_machine_gets_a_private_overlay_address_the_node_accepts(self):
        import ipaddress
        machines = ledger.machine_layout(25, "p")
        plan = remote.overlay_plan(machines)
        self.assertEqual(len(set(plan.values())), 28)
        self.assertEqual((plan["validator-0"], plan["proxy"], plan["client-far"]),
                         ("10.213.77.1", "10.213.77.26", "10.213.77.28"))
        for address in plan.values():
            parsed = ipaddress.ip_address(address)
            self.assertTrue(parsed.is_private and not parsed.is_loopback)   # what the node's bind check wants
            self.assertEqual(remote.ip_literal(address), address)
        with self.assertRaises(RigError):
            remote.overlay_plan([{"name": str(n)} for n in range(251)])

    def test_the_overlay_is_a_full_mesh_and_binds_and_upstreams_use_it(self):
        run = self.run_record()
        keys = {m["name"]: f"key-{m['name']}" for m in run["machines"]}
        config = remote.overlay_config(run["machines"][0], run, keys)
        self.assertEqual(config.count("[Peer]"), len(run["machines"]) - 1)
        self.assertIn("Address = 10.213.77.1/24", config)
        self.assertIn("AllowedIPs = 10.213.77.2/32\nEndpoint = 198.51.100.11:51820", config)
        self.assertNotIn("PrivateKey", config)               # the private key never leaves its machine
        self.assertNotIn("key-validator-0", config)
        deployment = remote.Deployment.__new__(remote.Deployment)
        deployment.layout = network.Layout("/opt/perf-rig/net", "/n")
        deployment.validators = remote.by_role(run, "validator")
        deployment.names = [m["name"] for m in deployment.validators]
        deployment.timers, deployment.extra_validator_env = {}, {}
        scripts = []
        deployment.ssh = mock.Mock(run=lambda address, script, **k: scripts.append((address, script)))
        deployment.start_validator(deployment.validators[1])
        deployment.start_rpc(deployment.validators[1])
        for address, script in scripts:
            self.assertEqual(address, "198.51.100.11")                      # SSH: the public address
            self.assertIn("--bind-host 10.213.77.2", script)                # the service: the overlay
            self.assertNotIn("--bind-host 198.51.100", script)

    def test_an_existing_overlay_is_not_built_twice(self):
        run = self.run_record()
        run["overlay"] = {"ready": True, "firewall": remote.FIREWALL_VERSION}
        ssh = mock.Mock()
        remote.ensure_overlay(mock.Mock(), run, ssh)
        ssh.run.assert_not_called()
        run["overlay"]["firewall"] = 1                        # closed under older rules: renewed, not rebuilt
        with contextlib.redirect_stdout(io.StringIO()):
            remote.ensure_overlay(mock.Mock(), run, ssh)
        self.assertEqual(ssh.run.call_count, len(run["machines"]))
        self.assertTrue(all("ufw" in call.args[1] and "wg" not in call.args[1] for call in ssh.run.call_args_list))

    def test_a_failed_step_shows_the_units_own_error(self):
        self.assertEqual(remote.failure_text("", ""), "it printed nothing")
        self.assertEqual(remote.failure_text("\n\nfirst\nerror: bind refused\x07\n"), "error: bind refused?")
        self.assertEqual(remote.failure_text("first\nsecond\n"), "first | second")
        self.assertEqual(remote.failure_text("", "only output\n"), "only output")
        usage = "error: init failed: store exists\nusage:\n" + "  postfiat-node x\n" * 40
        self.assertEqual(remote.failure_text(usage), "error: init failed: store exists")
        ssh = remote.Ssh("/nonexistent", lambda address: address)
        failed = subprocess.CompletedProcess([], 1, "", "unit perf-rig-validator-0 did not come up:\n"
                                             "error: transport listener host would expose plaintext\n")
        with mock.patch.object(subprocess, "run", return_value=failed), self.assertRaises(RigError) as error:
            ssh.run("198.51.100.1", "true\n")
        self.assertIn("would expose plaintext", str(error.exception))
        self.assertNotIn("no error text", str(error.exception))

    def test_a_unit_that_stops_at_once_fails_the_step_with_its_log(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "validator-0.stderr.log").write_text("starting\nerror: bind refused by the node\n")
            stubs = "systemctl() { return 3; }\njournalctl() { :; }\n"   # the unit is not active
            script = stubs + remote.wait_unit("validator-0", Path(folder) / "never.ready", 30, log_dir=folder)
            started = time.monotonic()
            result = subprocess.run(["bash", "-seuo", "pipefail"], input=script, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertLess(time.monotonic() - started, 5)               # it does not wait out the timeout
            self.assertIn("perf-rig-validator-0 did not come up", result.stderr)
            self.assertIn("error: bind refused by the node", result.stderr)
            # A unit that is up and ready passes.
            (Path(folder) / "ok.ready").write_text("{}")
            up = "systemctl() { return 0; }\n" + remote.wait_unit("validator-0", Path(folder) / "ok.ready", 30,
                                                                   log_dir=folder)
            self.assertEqual(subprocess.run(["bash", "-seuo", "pipefail"], input=up, capture_output=True,
                                            text=True).returncode, 0)
            # With no ready file to wait for, it must simply stay up for a moment.
            stays = "systemctl() { return 0; }\n" + remote.wait_unit("proxy", seconds=5, log_dir=folder)
            self.assertEqual(subprocess.run(["bash", "-seuo", "pipefail"], input=stays, capture_output=True,
                                            text=True).returncode, 0)

    def test_ownership_is_checked_again_before_every_connection(self):
        run = self.run_record()
        run["machines"][0]["id"], address = "id-a", run["machines"][0]["address"]
        provider = FakeProvider([ours("a", main_ip=address)])
        client = vultr.Vultr(KEY, provider)
        ssh = remote.Ssh("/s", vultr.Guard(client, run))
        started = []

        def fake_run(command, **kwargs):
            started.append(command[0])
            return subprocess.CompletedProcess(command, 0, "", "")

        def fake_popen(command, **kwargs):
            started.append("forward")
            return mock.Mock()
        with mock.patch.object(subprocess, "run", fake_run), mock.patch.object(subprocess, "Popen", fake_popen):
            calls = (lambda: ssh.run(address, "true\n"), lambda: ssh.put(address, "/a", "/b"),
                     lambda: ssh.get(address, "/a", "/tmp/perf-rig-none/b"),
                     lambda: ssh.forward(address, 1234, address, 26650))
            for call in calls:
                call()
            self.assertEqual(started, ["ssh", "scp", "scp", "forward"])
            self.assertEqual(provider.count("GET", "/instances/id-a"), 4)   # asked afresh each time
            # The machine changes hands, changes address or disappears: nothing more is started.
            for change in (lambda: provider.instances["id-a"].update(tags=["production"]),
                           lambda: provider.instances["id-a"].update(tags=ours("a")["tags"], main_ip="198.51.100.99"),
                           lambda: provider.instances.clear()):
                change()
                for call in calls:
                    with self.assertRaises(RigError):
                        call()
            self.assertEqual(len(started), 4)
            with self.assertRaises(RigError):
                ssh.run("198.51.100.250", "true\n")                  # not a machine of this run at all
            self.assertEqual(len(started), 4)

    def test_the_tunnel_set_up_checks_the_proxy_host_as_well_as_the_client(self):
        checked, ran = [], []
        deployment = remote.Deployment.__new__(remote.Deployment)
        deployment.proxy = {"address": "198.51.100.20"}
        deployment.clients = {"client-near": {"address": "198.51.100.21"}}
        deployment.validators, deployment.extra_proxy_env, deployment.token = [], {}, "t"

        class Ssh:
            def guard(self, address):
                checked.append(address)

            def run(self, address, script, **kwargs):
                checked.append(address)
                ran.append((address, "perf-rig-tunnel" in script))
        deployment.ssh = Ssh()
        with mock.patch.object(network, "proxy_env", lambda *a, **k: {}):
            deployment.start_proxy()
        tunnel = ran.index(("198.51.100.21", True))
        self.assertEqual(checked[-2:], ["198.51.100.20", "198.51.100.21"])   # proxy, then client, then start
        self.assertEqual(ran[tunnel], ("198.51.100.21", True))

    def test_staged_keys_that_cannot_be_deleted_fail_the_build(self):
        with tempfile.TemporaryDirectory() as folder:
            deployment = remote.Deployment.__new__(remote.Deployment)
            deployment.forwards, deployment.stage = {}, Path(folder) / "stage"
            deployment.stage.mkdir()
            with mock.patch.object(remote.shutil, "rmtree", side_effect=OSError("busy")):
                with self.assertRaises(RigError):
                    deployment.stop()
            deployment.stop()
            self.assertFalse(deployment.stage.exists())

    def test_only_ip_literals_reach_a_command_line(self):
        for bad in ("example.org", "198.51.100.1 -oProxyCommand=x", "", None, "127.0.0.1", "::1", "$(id)"):
            with self.assertRaises(RigError):
                remote.ip_literal(bad)
        run = self.run_record()
        run["machines"][0]["address"] = "198.51.100.1; reboot"
        with self.assertRaises(RigError):
            remote.firewall_script(run["machines"][1], run)

    def test_ssh_uses_no_outside_configuration(self):
        options = remote.Ssh("/state/run", lambda address: address).options
        joined = " ".join(options)
        self.assertEqual(options[:2], ["-F", "/dev/null"])
        for needed in ("IdentitiesOnly=yes", "UserKnownHostsFile=/state/run/known_hosts",
                       "GlobalKnownHostsFile=/dev/null", "StrictHostKeyChecking=accept-new",
                       "BatchMode=yes", "ForwardAgent=no"):
            self.assertIn(needed, joined)

    def test_a_failed_copy_or_command_is_an_error(self):
        ssh = remote.Ssh("/nonexistent", lambda address: address)
        failed = subprocess.CompletedProcess([], 255, "", "boom")
        with mock.patch.object(subprocess, "run", return_value=failed):
            for call in (lambda: ssh.run("198.51.100.1", "true\n"),
                         lambda: ssh.put("198.51.100.1", "/a", "/b"),
                         lambda: ssh.get("198.51.100.1", "/a", "/tmp/perf-rig-none/b")):
                with self.assertRaises(RigError):
                    call()

    def test_children_never_receive_the_provider_key(self):
        captured = []

        def fake_run(command, **kwargs):
            captured.append(kwargs.get("env"))
            return subprocess.CompletedProcess(command, 0, "", "")
        with mock.patch.dict(os.environ, {"VULTR_API_KEY": KEY, "SSH_AUTH_SOCK": "/x", "PATH": "/bin"}):
            with mock.patch.object(subprocess, "run", fake_run):
                remote.Ssh("/s", lambda address: address).run("198.51.100.1", "true\n")
                remote.Ssh("/s", lambda address: address).put("198.51.100.1", "/a", "/b")
                network.run_tool(["/bin/true", "x"])
            env = network.safe_env({"EXTRA": "1"})
            # The local group holder is a child too, and every service inherits from the rig, not from it.
            group = procs.start_group()
            try:
                holder_env = Path(f"/proc/{group['holder_pid']}/environ").read_bytes().split(b"\0")
            finally:
                procs.stop_group(group)
            self.assertFalse([entry for entry in holder_env if entry.startswith(b"VULTR_API_KEY")])
            self.assertFalse([entry for entry in holder_env if entry.startswith(b"SSH_AUTH_SOCK")])
        for seen in (*captured, env):
            self.assertIsNotNone(seen)
            self.assertNotIn("VULTR_API_KEY", seen)
            self.assertNotIn("SSH_AUTH_SOCK", seen)
            self.assertEqual(seen["PYTHONDONTWRITEBYTECODE"], "1")
        self.assertEqual(env["EXTRA"], "1")

    def test_the_bundle_is_a_list_of_needed_files(self):
        with mock.patch.object(Path, "is_dir", lambda self: True):
            names = [str(path.relative_to(network.REPO)) for path in remote.bundle_files()]
        self.assertIn("wallet-proxy/server.js", names)
        self.assertIn("benchmarks/feature-payments/run", names)
        self.assertIn("wallet-extension/wasm/postfiat_wallet_wasm_bg.wasm", names)
        self.assertFalse([n for n in names if "test" in Path(n).name or n.startswith(("crates", "docs", "ops"))])
        self.assertFalse([n for n in names if "/results/" in n])
        tops = {n.split("/")[0] for n in names}
        self.assertEqual(tops, {"wallet-proxy", "wallet-extension", "benchmarks"})

    def test_a_schedule_that_cannot_finish_is_refused_with_its_estimate(self):
        args = argparse.Namespace(count=50, gap_ms=1000, heartbeat_ms=None, nudge_delay_ms=8000)
        run = {"watchdog_deadline_unix": 4 * 3600}
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            with self.assertRaises(RigError):
                remote.check_schedule(["a", "b", "a"], args, run, now=600)
            small = argparse.Namespace(count=10, gap_ms=1000, heartbeat_ms=5000, nudge_delay_ms=8000)
            self.assertGreater(remote.check_schedule(["a", "b", "a"], small, run, now=600), 0)
        self.assertIn("estimate: 3 builds x", out.getvalue())

    def test_each_build_gets_its_own_chain_name_and_stage_outside_the_results(self):
        with tempfile.TemporaryDirectory() as folder:
            home = cloud.Home(Path(folder) / "state")
            build = Path(folder) / "build"
            build.mkdir()
            for name in ("postfiat-node", "postfiat-root-account", "tool"):
                (build / name).write_text("#!/bin/sh\n")
                (build / name).chmod(0o700)
            args = argparse.Namespace(genesis_tool=str(build / "tool"), validator_env=None, proxy_env=None,
                                      heartbeat_ms=None)
            run = self.run_record()
            first = remote.Deployment(args, home, run, build, 0, None)
            again = remote.Deployment(args, home, run, build, 0, None)
        self.assertNotEqual(first.chain_id, again.chain_id)
        self.assertTrue(first.chain_id.startswith(f"perf-rig-{RUN}-1-"))
        self.assertEqual(first.stage.parent, home.run_dir(RUN) / "private")
        self.assertNotEqual(first.token, again.token)


class LocalNetwork(unittest.TestCase):
    def test_ports_are_distinct_and_spaced_as_the_node_expects(self):
        for count in (6, 13, 25):
            ports = network.spread_ports(count, lambda port: True)
            every = [*ports["p2p"], *ports["rpc"], ports["proxy"]]
            self.assertEqual(len(set(every)), 2 * count + 1)
            self.assertEqual(ports["p2p"], [ports["base"] + 2 * i for i in range(count)])
            self.assertEqual(ports["rpc"], [ports["base"] + 100 + i for i in range(count)])
            self.assertTrue(all(23000 <= port < 32000 for port in every))

    def test_a_busy_port_moves_the_whole_block(self):
        busy = {23004, 23300}
        self.assertEqual(network.spread_ports(6, lambda port: port not in busy)["base"], 23400)

    def test_stays_below_the_range_the_system_hands_out(self):
        probed = []
        with self.assertRaises(RigError):
            network.spread_ports(25, lambda port: probed.append(port) or False)
        self.assertLess(max(probed), 32768)

    def test_two_networks_started_together_get_different_blocks(self):
        me = {"holder_pid": os.getpid(), "holder_start": procs.start_time(os.getpid())}
        with tempfile.TemporaryDirectory() as folder:
            registry = Path(folder) / "state" / "ports.json"
            first = procs.reserve_ports(6, me, registry, lambda port: True)
            second = procs.reserve_ports(25, me, registry, lambda port: True)
            self.assertEqual((first["base"], second["base"]), (23000, 23200))
            registry.write_text(json.dumps([{"base": 23000, "pid": os.getpid(), "start": -1}]))
            self.assertEqual(procs.reserve_ports(6, me, registry, lambda port: True)["base"], 23000)

    def test_probe_sees_a_real_listener(self):
        import socket
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
            self.assertFalse(network.loopback_port_free(port))
        self.assertTrue(network.loopback_port_free(port))

    def test_only_test_chain_names_and_the_profile_cannot_rename_the_chain(self):
        for name in ("postfiat-testnet-1", "perf", "rig-local-1"):
            with self.assertRaises(RigError):
                network.genesis_template(name, 6)
        self.assertEqual(network.genesis_template("perf-rig-x", 25)["chain_id"], "perf-rig-x")
        with tempfile.TemporaryDirectory() as folder:
            for extra in ({"chain_id": "postfiat-testnet-1"}, {"validator_count": 3}, {"validator_profile": {}}):
                profile = Path(folder) / "profile.json"
                profile.write_text(json.dumps({"protocol_version": 1, **extra}))
                with mock.patch.object(network, "PROFILE_FILE", profile), self.assertRaises(RigError):
                    network.genesis_template("local-x", 6)

    def test_genesis_settings_are_the_r12_profile(self):
        template = network.genesis_template("local-x", 25)
        for field in ("consensus_v2_activation_height", "compact_vote_activation_height",
                      "fastpay_compact_recovery_activation_height", "fee_schedule_v1_activation_height",
                      "ordered_history_v2_activation_height", "heartbeat_block_activation_height",
                      "fastpay_pruning_v1_activation_height", "fastpay_recovery_v2_activation_height"):
            self.assertEqual(template[field], 1, field)
        self.assertEqual((template["chain_id"], template["validator_count"]), ("local-x", 25))
        self.assertEqual(template["root_account_hash"], "SHA3-384")

    def test_validator_command_carries_the_production_timers(self):
        layout = network.Layout("/x", "/bin/node")
        command = network.validator_command(layout, "validator-3", "127.0.0.1")
        for flag, value in (("--timeout-ms", "90000"), ("--heartbeat-ms", "60000"),
                            ("--view-timeout-ms", "120000"), ("--max-view-timeout-ms", "300000"),
                            ("--poll-ms", "250"), ("--round-timeout-ms", "60000")):
            self.assertEqual(command[command.index(flag) + 1], value)
        signer = network.signer_command(layout, "validator-3", {"chain_id": "local-x", "genesis_hash": "ab"}, 7)
        self.assertNotIn("--initialize-state", signer)
        self.assertIn("/x/private/keys/validator-3-link.json", signer)

    def test_the_timer_setting_reaches_the_rpc_service_too(self):
        self.assertEqual(network.rpc_env(), network.RPC_ENV)
        self.assertEqual(network.rpc_env({"OTHER": "1"}), network.RPC_ENV)
        extra = network.parse_env(["POSTFIAT_VALIDATOR_SEND_TIMERS=1", "POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1"])
        env = network.rpc_env(extra)
        self.assertEqual(env["POSTFIAT_VALIDATOR_SEND_TIMERS"], "1")
        self.assertNotIn("POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE", env)   # only the timer setting is shared
        self.assertEqual(env["POSTFIAT_FASTPAY_HOT_PATH"], "1")
        self.assertEqual(network.RPC_ENV, {"POSTFIAT_FASTPAY_HOT_PATH": "1"})  # the shared default is untouched
        self.assertTrue(network.no_tx_share(extra))
        self.assertFalse(network.no_tx_share({"POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE": "0"}))

    def test_reserved_settings_cannot_be_overridden(self):
        self.assertEqual(network.parse_env(["A_B=1", "C=x=y"]), {"A_B": "1", "C": "x=y"})
        for bad in ("novalue", "LISTEN_HOST=0.0.0.0", "RPC_FLEET=validator-0=203.0.113.1:1", "RPC_HOST=x",
                    "FASTPAY_CERTIFICATE_OUTBOX_PATH=/etc/x", "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE=/x",
                    "POSTFIAT_DATA_DIR=/var/lib/postfiat", "POSTFIAT_CHAIN_ID=postfiat-testnet-1",
                    "LD_PRELOAD=/x.so", "PATH=/x", "VULTR_API_KEY=k", "WALLET_PROXY_API_TOKEN=t",
                    "ALLOWED_ORIGINS=*", "NODE_OPTIONS=--require=/x", "A=line\nbreak"):
            with self.assertRaises(RigError, msg=bad):
                network.parse_env([bad])
        env = network.proxy_env(1, {"validator-0": ("127.0.0.1", 2)}, "/o", {"LISTEN_HOST": "0.0.0.0"})
        self.assertEqual(env["LISTEN_HOST"], "127.0.0.1")
        layout = network.Layout("/x", "/n")
        ready = network.validator_env(layout, "validator-0", {"POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE": "/e"})
        self.assertEqual(ready["POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE"],
                         "/x/data/validator-0/readiness/transport-validator.ready.json")

    def state(self, folder, **changes):
        me = {"pid": os.getpid(), "start": procs.start_time(os.getpid())}
        state = {"kind": "local", "root": str(Path(folder).resolve()), "chain": {"chain_id": "local-rig-6-x"},
                 "group": {"pgid": os.getpid(), "holder_pid": os.getpid(), "holder_start": me["start"]},
                 "services": [{"name": "s", **me}], **changes}
        (Path(folder) / local.STATE_FILE).write_text(json.dumps(state))

    def test_saved_state_is_checked_before_it_is_used(self):
        with tempfile.TemporaryDirectory() as folder:
            self.state(folder)
            self.assertEqual(local.read_state(folder)["kind"], "local")
            for changes in ({"root": "/tmp"}, {"root": "/var/lib/postfiat"}, {"kind": "cloud"},
                            {"chain": {"chain_id": "postfiat-testnet-1"}},
                            {"chain": {"chain_id": "perf-rig-x"}},
                            {"services": [{"name": "s", "pid": 1234}]},
                            {"services": [{"name": "s", "pid": 1234, "start": None}]},
                            {"group": {"pgid": 1, "holder_pid": 1, "holder_start": 5}},
                            {"group": {"pgid": 4000, "holder_pid": 4001, "holder_start": 5}},
                            {"group": {"pgid": 4000}}):
                self.state(folder, **changes)
                with self.assertRaises(RigError, msg=changes):
                    local.read_state(folder)

    def test_incomplete_process_records_are_never_signalled(self):
        for record in ({}, {"pid": 5000}, {"pid": 5000, "start": None}, {"pid": "5000", "start": 1},
                       {"pid": 1, "start": 1}, {"pid": 0, "start": 1}, None):
            with mock.patch.object(os, "kill", side_effect=AssertionError("signalled")), \
                    mock.patch.object(os, "killpg", side_effect=AssertionError("signalled")):
                with self.assertRaises(RigError):
                    procs.stop_one(record)
                with self.assertRaises(RigError):
                    procs.alive(record)

    def test_a_group_is_stopped_only_through_its_live_holder(self):
        group = procs.start_group()
        member = procs.spawn(group, "sleeper", ["sleep", "300"], {}, tempfile.mkdtemp(prefix="perf-rig-test-"))
        try:
            wrong = {**group, "holder_start": group["holder_start"] + 1}
            with self.assertRaises(RigError):
                procs.stop_group(wrong)           # not the holder the rig started
            self.assertTrue(procs.alive(member))
            self.assertEqual(procs.stop_group(group), (2, []))
            self.assertFalse(procs.alive(member))
            self.assertEqual(procs.group_members(group["pgid"]), [])
            self.assertEqual(procs.stop_group(group), (0, []))  # already gone: nothing is signalled
        finally:
            procs.stop_one(member)
            procs.stop_one({"pid": group["holder_pid"], "start": group["holder_start"]})

    def test_members_are_signalled_through_a_pidfd_and_never_by_number(self):
        group = procs.start_group()
        member = procs.spawn(group, "sleeper", ["sleep", "300"], {}, tempfile.mkdtemp(prefix="perf-rig-test-"))
        reports = []
        try:
            with mock.patch.object(os, "kill", side_effect=AssertionError("numeric signal")), \
                    mock.patch.object(os, "killpg", side_effect=AssertionError("numeric signal")):
                # No pidfd to be had: nothing is signalled, and the caller is told who was skipped.
                with mock.patch.object(os, "pidfd_open", side_effect=OSError("no pidfd")):
                    self.assertEqual(procs.send(member, signal.SIGTERM), "skipped")
                    count, skipped = procs.stop_group(group, seconds=0.3, report=reports.append)
                self.assertEqual((count, skipped), (0, [member["pid"]]))
                self.assertTrue(procs.alive(member))
                self.assertIn("could not stop", reports[0])
                # A process that left the group, or is not the recorded one, is not signalled.
                self.assertEqual(procs.send(member, signal.SIGTERM, group=group["pgid"] + 1), "gone")
                self.assertEqual(procs.send({**member, "start": member["start"] + 1}, signal.SIGTERM), "gone")
                self.assertTrue(procs.alive(member))
                opened = []
                real_open = os.pidfd_open

                def spy(pid, *flags):
                    opened.append(pid)
                    return real_open(pid, *flags)
                with mock.patch.object(os, "pidfd_open", spy):
                    self.assertEqual(procs.stop_group(group), (2, []))
            self.assertIn(member["pid"], opened)
            self.assertFalse(procs.alive(member))
        finally:
            procs.stop_one(member)
            procs.stop_one({"pid": group["holder_pid"], "start": group["holder_start"]})

    def test_a_failed_start_deletes_the_keys_whatever_the_stop_does(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "net"
            stops = []

            def generate(target, *rest):
                (Path(target) / "private" / "keys").mkdir(parents=True)
                (Path(target) / "private" / "keys" / "validator-0-active.json").write_text("secret")
                raise RigError("genesis failed")

            def stop(group, **kwargs):
                stops.append(group)
                raise RigError("the group would not stop")
            args = argparse.Namespace(validators=6, dir=str(root), node_bin="n", root_account_bin="r",
                                      genesis_tool="g", node="node", validator_env=None, proxy_env=None,
                                      heartbeat_ms=None)
            real_stop = procs.stop_group
            with mock.patch.object(network, "Tools", lambda *a: mock.Mock(node="n", root_account="r")), \
                    mock.patch.object(network, "generate_network", generate), \
                    mock.patch.object(procs, "reserve_ports", lambda count, group: network.spread_ports(
                        count, lambda port: True)), \
                    mock.patch.object(procs, "stop_group", stop), \
                    contextlib.redirect_stdout(io.StringIO()):
                with self.assertRaises(RigError):
                    local.up(args)
            self.assertEqual(len(stops), 1)
            self.assertFalse((root / "private").exists())          # deleted although the stop raised
            real_stop(stops[0])

    def test_down_fails_when_a_process_cannot_be_confirmed_gone(self):
        self.assertEqual(machine.cpu_model.__module__, "riglib.machine")
        group = procs.start_group()
        member = procs.spawn(group, "sleeper", ["sleep", "300"], {}, tempfile.mkdtemp(prefix="perf-rig-test-"))
        try:
            with mock.patch.object(procs, "send", return_value="skipped"):
                self.assertFalse(procs.stop_one(member))               # not signalled: not gone
                count, skipped = procs.stop_group(group, seconds=0.2, report=lambda text: None)
                self.assertTrue(skipped)
            with tempfile.TemporaryDirectory() as folder:
                state = {"kind": "local", "root": str(Path(folder).resolve()),
                         "chain": {"chain_id": "local-rig-6-x"}, "group": group,
                         "services": [{"name": "sleeper", **{k: member[k] for k in ("pid", "start")}}]}
                (Path(folder) / local.STATE_FILE).write_text(json.dumps(state))
                (Path(folder) / "private").mkdir()
                with mock.patch.object(procs, "stop_group", return_value=(0, [])), \
                        mock.patch.object(procs, "stop_one", return_value=False):
                    with self.assertRaises(RigError) as failure:
                        local.down(argparse.Namespace(dir=folder))
                self.assertIn("still running: sleeper", str(failure.exception))
                self.assertFalse((Path(folder) / "private").exists())
            # The holder is checked too: if it cannot be confirmed gone, the stop says so.
            real_one = procs.stop_one
            with mock.patch.object(procs, "stop_one", lambda record, seconds=20: False):
                count, skipped = procs.stop_group(group, report=lambda text: None)
            self.assertEqual(skipped, [group["holder_pid"]])
            self.assertTrue(real_one({"pid": group["holder_pid"], "start": group["holder_start"]}))
        finally:
            procs.stop_one(member)
            procs.stop_one({"pid": group["holder_pid"], "start": group["holder_start"]})

    def test_the_processor_name_is_read_from_proc_or_unknown(self):
        import platform
        with mock.patch.object(platform, "processor", side_effect=AssertionError("not to be called")):
            self.assertTrue(machine.cpu_model())
            with mock.patch.object(Path, "read_text", side_effect=OSError("no proc")):
                self.assertEqual(machine.cpu_model(), "unknown")
            with mock.patch.object(Path, "read_text", return_value="flags : x\nmodel name\t:   \n"):
                self.assertEqual(machine.cpu_model(), "unknown")
            with mock.patch.object(Path, "read_text", return_value="model name\t: Test CPU 9\n"):
                self.assertEqual(machine.cpu_model(), "Test CPU 9")
        self.assertFalse(hasattr(machine, "platform"))

    def test_down_reports_private_keys_it_could_not_delete(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "private").mkdir()
            with mock.patch.object(local.shutil, "rmtree", side_effect=OSError("busy")):
                with self.assertRaises(RigError) as failure:
                    local.remove_private(folder)
            self.assertIn("could not be deleted", str(failure.exception))
            local.remove_private(folder)
            self.assertFalse((Path(folder) / "private").exists())
            local.remove_private(folder)   # nothing there: fine

    def test_down_deletes_private_keys_even_when_the_stop_fails(self):
        with tempfile.TemporaryDirectory() as folder:
            self.state(folder)
            private = Path(folder) / "private" / "keys"
            private.mkdir(parents=True)
            (private / "validator-0-active.json").write_text("secret")
            with mock.patch.object(procs, "stop_group", side_effect=RigError("stuck")):
                with self.assertRaises(RigError):
                    local.down(argparse.Namespace(dir=folder))
            self.assertFalse((Path(folder) / "private").exists())




class Series(unittest.TestCase):
    def test_rows_written_at_the_very_end_still_get_their_nudge(self):
        runner = self.Runner([0])
        late = {"rows": 0}
        runner.fastpay_rows = lambda out: late["rows"]
        real = runner.execute

        def execute(arguments, out, fetch=True):
            code = real(arguments, out, fetch)
            if arguments[arguments.index("--step") + 1] == "all":
                late["rows"] = 2                              # written as the series process exits
            return code
        runner.execute = execute
        _, _, nudges = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                           Path("/local/payments"), 5, 1000, poll=30)
        self.assertEqual((nudges["attempted"], nudges["succeeded"]), (3, 3))   # the first, then one per late row

    def test_a_missing_sample_file_is_zero_rows_and_an_unreadable_one_is_an_error(self):
        with tempfile.TemporaryDirectory() as folder:
            runner = local.LocalRunner.__new__(local.LocalRunner)
            self.assertEqual(runner.fastpay_rows(folder), 0)                 # not there yet
            (Path(folder) / "samples.jsonl").write_text('{"step":"fast-payment"}\n')
            self.assertEqual(runner.fastpay_rows(folder), 1)
            with mock.patch.object(Path, "read_text", side_effect=PermissionError("denied")):
                with self.assertRaises(RigError):
                    runner.fastpay_rows(folder)
        answers = []

        class Ssh:
            def run(self, address, script, timeout=60, check=True):
                answer = answers.pop(0)
                if isinstance(answer, Exception):
                    raise answer
                return subprocess.CompletedProcess([], 0, answer, "")
        remote_runner = remote.RemoteRunner.__new__(remote.RemoteRunner)
        remote_runner.deployment = mock.Mock(ssh=Ssh(), chain_id="perf-rig-x")
        remote_runner.client = {"address": "198.51.100.21", "name": "client-near"}
        answers[:] = ["absent\n", "3\n", "0\n"]
        self.assertEqual([remote_runner.fastpay_rows("/r/payments") for _ in range(3)], [0, 3, 0])
        for bad in ("", "grep: error\n", RigError("a step on a rented machine failed (255)")):
            answers[:] = [bad]
            with self.assertRaises(RigError):
                remote_runner.fastpay_rows("/r/payments")

    def test_cycles_give_exactly_the_count(self):
        for count, expected in ((50, (10, 5)), (5, (5, 1)), (25, (5, 5)), (7, (7, 1)), (13, (1, 13)),
                                (1, (1, 1)), (24, (8, 3))):
            self.assertEqual(series.cycles(count), expected)
            self.assertEqual(expected[0] * expected[1], count)
        self.assertEqual(series.lane_counts(7), [2, 2, 1, 1, 1])
        self.assertEqual(sum(series.lane_counts(13)), 13)

    def test_non_positive_counts_are_refused(self):
        for bad in (0, -5, 2.5, "5", True):
            with self.assertRaises(RigError):
                series.check_count(bad)
        with contextlib.redirect_stderr(io.StringIO()):
            for argv in (["local", "run", "--dir", "/x", "--count", "0"],
                         ["local", "run", "--dir", "/x", "--count", "-3"]):
                with self.assertRaises(SystemExit):
                    cli.argument_parser().parse_args(argv)

    class Runner:
        proxy_url = "ws://127.0.0.1:1"

        def __init__(self, codes, rows=(), nudge_codes=()):
            self.codes, self.rows, self.calls = list(codes), list(rows), []
            self.nudge_codes, self.in_nudge, self.overlap = list(nudge_codes), False, False

        def path(self, out):
            return f"/remote/{Path(out).name}"

        def fastpay_rows(self, out):
            return self.rows.pop(0) if self.rows else 0

        def execute(self, arguments, out, fetch=True):
            step = arguments[arguments.index("--step") + 1]
            self.calls.append((step, arguments[arguments.index("--out") + 1],
                               Path(arguments[arguments.index("--trace") + 1]).name,
                               arguments[arguments.index("--root-1") + 1]))
            if step == "normal-payment":
                self.in_nudge = True
                time.sleep(0.02)
                self.in_nudge = False
                return self.nudge_codes.pop(0) if self.nudge_codes else 0
            time.sleep(0.3)
            return self.codes.pop(0)

    meta = {"release": "r", "commit": "abcdef123", "machines": "one machine", "network": "n", "validators": 6}
    pair = [("r1", "e1"), ("r2", "e2")]
    nudge = [("r3", "e3"), ("r4", "e4")]

    def test_a_failed_run_is_resumed_in_the_same_folder_with_a_new_trace(self):
        runner = self.Runner([1, 0])
        pauses = []
        code, attempts = series.run_resumable(runner, self.pair, self.meta, Path("/local/payments"),
                                              series.payments_arguments(5, 1000), pause=pauses.append)
        self.assertEqual((code, attempts), (0, 2))
        self.assertEqual(pauses, [series.RESUME_PAUSE_SECONDS])   # it waits before it resumes, not after success
        main = [call for call in runner.calls if call[0] == "all"]
        self.assertEqual([call[:3] for call in main], [("all", "/remote/payments", "trace.jsonl"),
                                                       ("all", "/remote/payments", "trace-2.jsonl")])

    def test_any_non_zero_exit_is_a_failure(self):
        for codes in ([1] * 8, [-9] * 8, [255, 2, -15, 1, 1, 1, 1, 1]):
            runner = self.Runner(codes)
            with mock.patch.object(series, "RESUME_PAUSE_SECONDS", 0):
                code, attempts, _ = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                                        Path("/x/p"), 5, 0, poll=0.01)
            self.assertEqual((code, attempts), (1, series.ATTEMPTS))

    def test_a_block_nudge_follows_each_fastpay_step(self):
        runner = self.Runner([0], rows=[0, 0, 1, 1, 3, 3, 3])
        code, _, nudges = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                              Path("/local/payments"), 5, 1000, poll=0.01)
        sent = [call for call in runner.calls if call[0] == "normal-payment"]
        self.assertEqual(code, 0)
        # One to prime the wallet, then one for every newly seen row, also when two rows appear at once.
        self.assertEqual(len(sent), 4)
        self.assertEqual((nudges["attempted"], nudges["succeeded"]), (4, 4))
        self.assertEqual(sent[0][1], "/remote/nudge-001")
        self.assertFalse(runner.in_nudge)                            # the watcher had stopped before the return

    def test_the_nudge_waits_before_it_makes_a_block(self):
        runner = self.Runner([0], rows=[0, 1, 1])
        stamps = {}
        real = runner.execute

        def execute(arguments, out, fetch=True):
            stamps.setdefault(Path(out).name, time.monotonic())
            return real(arguments, out, fetch)
        runner.execute = execute
        seen_rows = runner.fastpay_rows

        def rows(out):
            count = seen_rows(out)
            if count and "row" not in stamps:
                stamps["row"] = time.monotonic()
            return count
        runner.fastpay_rows = rows
        series.run_payments(runner, self.pair, self.nudge, self.meta, Path("/local/payments"), 5, 1000,
                            poll=0.01, nudge_delay=0.15)
        self.assertGreaterEqual(stamps["nudge-002"] - stamps["row"], 0.15)
        self.assertEqual(cli.argument_parser().parse_args(["local", "run", "--dir", "/x"]).nudge_delay_ms, 8000)

    def test_a_failed_first_nudge_or_a_broken_watcher_fails_the_series(self):
        # A nudge pair that fails is given up for the next one; a failed nudge is not counted as sent.
        spare = [("r5", "e5"), ("r6", "e6")]
        runner = self.Runner([0], rows=[0, 1, 1, 2, 2], nudge_codes=[1, 1, 0, 0, 0])
        with mock.patch.object(series, "RESUME_PAUSE_SECONDS", 0):
            code, attempts, nudges = series.run_payments(runner, self.pair, [self.nudge, spare], self.meta,
                                                         Path("/local/payments"), 5, 1000, poll=0.01)
        self.assertEqual((code, nudges["pairs_given_up"], nudges["without_nudges"]), (0, 1, False))
        self.assertEqual((nudges["attempted"], nudges["succeeded"]), (4, 3))
        used = [call[3] for call in runner.calls if call[0] == "normal-payment"]
        self.assertEqual(used, ["r3", "r3", "r5", "r5", "r5"])                  # the first pair twice, then the spare
        # With no pair left the series still runs, without nudges, and says so.
        runner = self.Runner([0], nudge_codes=[1] * 4)
        with mock.patch.object(series, "RESUME_PAUSE_SECONDS", 0):
            code, attempts, nudges = series.run_payments(runner, self.pair, [self.nudge, spare], self.meta,
                                                         Path("/local/payments"), 5, 1000, poll=0.01)
        self.assertEqual((code, attempts, nudges["without_nudges"], nudges["succeeded"]), (0, 1, True, 0))
        self.assertEqual(len([call for call in runner.calls if call[0] == "all"]), 1)
        broken = self.Runner([0])
        broken.fastpay_rows = mock.Mock(side_effect=OSError("cannot read the samples"))
        with self.assertRaises(RigError) as failure:
            series.run_payments(broken, self.pair, self.nudge, self.meta, Path("/local/p"), 5, 0, poll=0.01)
        self.assertIn("watcher failed", str(failure.exception))

    def empty_rounds(self, rows, count=3):
        clock, heights = [0.0], iter(range(100, 10_000))
        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.object(timeline, "empty_rounds", lambda collected, since: rows):
            code = series.run_empty_rounds(
                lambda: next(heights), lambda: folder, self.meta, Path(folder) / "empty", count, 1000,
                sleep=lambda seconds: clock.__setitem__(0, clock[0] + seconds), clock=lambda: clock[0])
            line, = series.read_lines(Path(folder) / "empty" / "measurements.jsonl")
            samples = series.read_lines(Path(folder) / "empty" / "samples.jsonl")
        return code, line, samples

    def round(self, height, wait):
        return {"height": height, "proposer": "validator-0", "wait_ms": wait,
                "interval_ms": {"build": 1, "votes": 2, "post_cert": 3}}

    def test_only_valid_distinct_empty_rounds_are_samples(self):
        code, line, samples = self.empty_rounds([self.round(1, 300), self.round(2, 310), self.round(3, 320)])
        self.assertEqual((code, line["confirmed"], len(samples)), (0, 3, 3))
        # No round time, a zero or a non-number is not a sample; a height seen twice counts once.
        bad = [self.round(1, 300), self.round(2, None), self.round(3, 0), self.round(4, "fast"),
               self.round(5, float("nan")), self.round(1, 305), self.round(6, 310)]
        code, line, samples = self.empty_rounds(bad)
        self.assertEqual(code, 1)                                   # two valid rounds are not three
        self.assertEqual((line["tries"], line["confirmed"], line["refused"]), (3, 2, 1))
        self.assertEqual([row["height"] for row in samples], [1, 6])
        self.assertEqual(line["wait_ms"]["max"], 310)
        self.assertEqual(series.fastpay_rows(
            '{"step":"normal-payment"}\n{"step":"into-fastpay"}\n{"step":"fast-payment"}\n'
            '{"step":"appoint-1"}\n{"step":"out-of-fastpay"}\n'), 3)

    def test_a_series_that_confirms_too_few_is_named(self):
        with tempfile.TemporaryDirectory() as folder:
            series.write_lines(Path(folder) / "measurements.jsonl", [
                {"step": "normal-payment", "confirmed": 10}, {"step": "into-fastpay", "confirmed": 1},
                {"step": "fast-payment", "confirmed": 1}, {"step": "normal-payment", "confirmed": 2, "lane": 1}])
            wanted = {"normal-payment": 10, "fast-payment": 10, "into-fastpay": 1, "out-of-fastpay": 1}
            self.assertEqual(series.shortfalls(folder, wanted),
                             ["fast-payment: confirmed 1 of 10", "out-of-fastpay: confirmed 0 of 1"])
            self.assertEqual(series.shortfalls(folder, {"normal-payment": 10}), [])
            self.assertEqual(series.shortfalls(Path(folder) / "missing", {"normal-payment": 1}),
                             ["normal-payment: confirmed 0 of 1"])

    def test_nearest_rank_and_estimate(self):
        values = list(range(1, 51))
        self.assertEqual(series.nearest_rank(values, 50), 25)
        self.assertEqual(series.nearest_rank(values, 95), 48)
        self.assertIsNone(series.wait_summary([]))
        self.assertGreater(series.estimate_seconds(50, 1000, 60000), series.estimate_seconds(50, 1000, 5000))


class WalletPairs(unittest.TestCase):
    def test_lock_port_follows_the_benchmark_formula(self):
        import hashlib
        digest = hashlib.sha256(b"pfaapfbb").digest()
        expected = 20000 + (digest[0] * 256 + digest[1]) % 40000
        self.assertEqual(wallets.lock_port("pfbb", "pfaa"), expected)
        self.assertEqual(wallets.lock_port("pfaa", "pfbb"), expected)

    def test_the_faucet_stays_under_each_validators_submission_limit(self):
        now, naps = [0.0], []

        def sleep(seconds):
            naps.append(seconds)
            now[0] += seconds
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "root.json"
            root.write_text(json.dumps({"address": "PFAA"}))
            rpcs = [("127.0.0.1", 1), ("127.0.0.1", 2)]
            faucet = wallets.Faucet(None, {}, root, rpcs, Path(folder) / "work", clock=lambda: now[0], sleep=sleep)
            used = [faucet.next_endpoint() for _ in range(2 * wallets.SUBMITS_PER_WINDOW)]
            self.assertEqual({used.count(entry) for entry in rpcs}, {wallets.SUBMITS_PER_WINDOW})  # spread evenly
            self.assertEqual(naps, [])
            faucet.next_endpoint()                             # both at the limit: it waits for the window
            self.assertGreaterEqual(sum(naps), wallets.SUBMIT_WINDOW_SECONDS)
            self.assertLess(wallets.SUBMITS_PER_WINDOW, 16)
            single = wallets.Faucet(None, {}, root, ("127.0.0.1", 9), Path(folder) / "w2")
            self.assertEqual(single.rpcs, [("127.0.0.1", 9)])

    def test_without_copies_every_submission_goes_to_the_next_proposer(self):
        height, submitted, asked = [10], [], []
        rpcs = [("127.0.0.1", 1), ("127.0.0.1", 2), ("127.0.0.1", 3)]

        def rpc_call(host, port, method, params=None, timeout=30):
            if method == "status":
                return {"block_height": height[0]}
            if method == "transfer_fee_quote":
                height[0] += 1                                  # a block is made between quote and submit
                return {"minimum_fee": 40, "sequence": 1}
            if method.startswith("mempool_submit"):
                submitted.append(((host, port), height[0]))
                return {}
            return {"balance": 10**9, "sequence": 0}

        def proposer(block):
            asked.append(block)
            return rpcs[block % 3]
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(wallets, "rpc_call", rpc_call), \
                mock.patch.object(wallets, "run_tool", lambda *a, **k: ""):
            root = Path(folder) / "root.json"
            root.write_text(json.dumps({"address": "PFAA"}))
            faucet = wallets.Faucet(mock.Mock(), {"chain_id": "local-x", "genesis_hash": "ab", "protocol_version": 1},
                                    root, rpcs, Path(folder) / "work", proposer=proposer)
            (Path(folder) / "work" / "pay-1.signed.json").write_text("{}")
            for _ in range(3):
                faucet.pay("pfbb", 5)
        # Each one went to the proposer of the block after the tip as it stood at submission.
        self.assertEqual(submitted, [(rpcs[(tip + 1) % 3], tip) for _, tip in submitted])
        self.assertEqual([tip for _, tip in submitted], [11, 12, 13])
        self.assertGreaterEqual(len(asked), 6)                  # chosen, and checked again before sending
        self.assertTrue(all(len(stamps) <= wallets.SUBMITS_PER_WINDOW for stamps in faucet.sent.values()))

    def test_a_submission_admitted_but_not_yet_final_is_waited_for(self):
        calls = []

        def rpc_call(host, port, method, params=None, timeout=30):
            calls.append(method)
            if method.startswith("mempool_submit"):
                raise RigError('x was refused: {"code": "rpc_finality_timeout", "message": "it stays pending"}')
            if method == "transfer_fee_quote":
                return {"minimum_fee": 40, "sequence": 1}
            return {"balance": 10**9 if calls.count("account") > 2 else 0}
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(wallets, "rpc_call", rpc_call), \
                mock.patch.object(wallets, "run_tool", lambda *a, **k: ""), \
                mock.patch.object(wallets, "wait_for", lambda check, seconds, what, poll=1: [
                    check() for _ in range(5)][-1] or self.fail("never arrived")):
            root = Path(folder) / "root.json"
            root.write_text(json.dumps({"address": "PFAA"}))
            faucet = wallets.Faucet(mock.Mock(), {"chain_id": "local-x", "genesis_hash": "ab", "protocol_version": 1},
                                    root, ("127.0.0.1", 1), Path(folder) / "work")
            (Path(folder) / "work" / "pay-1.signed.json").write_text("{}")
            faucet.pay("pfbb", 5)                            # the timeout is not fatal; the balance decides
            with mock.patch.object(wallets, "rpc_call", side_effect=RigError("was refused: bad_signature")):
                with self.assertRaises(RigError):
                    faucet.submit("mempool_submit_signed_transfer_finality", {})   # a real refusal still is

    def test_pairs_get_distinct_ports_below_the_system_range(self):
        made = []

        def make(name):
            made.append(name)
            return {"name": name, "address": f"pf{len(made):040x}"}

        pairs = wallets.create_pairs(7, make, usable=lambda port: wallets.usable_lock_port(port, lambda _: True))
        ports = [pair[1]["lock_port"] for pair in pairs]
        self.assertEqual(len(set(ports)), 7)
        self.assertTrue(all(20000 <= port < 23000 for port in ports))
        self.assertFalse(wallets.usable_lock_port(40000, lambda _: True))
        self.assertFalse(wallets.usable_lock_port(21000, lambda _: False))
        with self.assertRaises(RigError):
            wallets.create_pairs(1, make, usable=lambda port: False, attempts=3)


class Timeline(unittest.TestCase):
    def loop(self, **fields):
        return "validator-loop " + json.dumps({"schema": timeline.LOOP_SCHEMA, **fields})

    def collected(self, folder, extra_share=False):
        logs = Path(folder) / "logs"
        (logs / "validator-0").mkdir(parents=True)
        (logs / "validator-0" / "rpc-events.ndjson").write_text("{}\n")
        (logs / "validator-0-rpc.stderr.log").write_text("\n".join([
            "INFO not an event",
            self.loop(event="tx_admitted", node_id="validator-0", tx_id="aa", admission_ms=1010,
                      elapsed_ms=10.0, unix_ms=1010),
            self.loop(event="receipt_confirmed", node_id="validator-0", tx_id="aa", height=7, view=0,
                      receipt_confirmed_ms=1900, elapsed_ms=900.0, unix_ms=1900),
        ]) + "\n")
        shares = [self.loop(event="tx_shared", node_id="validator-0", entries=1, height=7, unix_ms=1030),
                  self.loop(event="tx_shared", node_id="validator-0", entries=1, height=6, unix_ms=1020)]
        if extra_share:
            shares.append(self.loop(event="tx_shared", node_id="validator-0", entries=1, height=7, unix_ms=1035))
        (logs / "validator-0.stderr.log").write_text("\n".join([
            *shares,
            self.loop(event="forward_sent", node_id="validator-0", to="validator-1", message_id="m1",
                      forward_sent_ms=1040, unix_ms=1040),
        ]) + "\n")
        (logs / "validator-1.stderr.log").write_text("\n".join([
            self.loop(event="forward_received", node_id="validator-1", message_id="m1", tx_ids=["aa"],
                      forward_received_ms=1050, unix_ms=1050, **{"from": "validator-0"}),
            self.loop(event="forward_admitted", node_id="validator-1", tx_id="aa", elapsed_ms=4.5,
                      forward_admitted_ms=1055, unix_ms=1055),
            self.loop(event="round_start", node_id="validator-1", height=7, view=0, round_start_ms=1100,
                      unix_ms=1100),
            self.loop(event="proposal_built", node_id="validator-1", height=7, view=0, batch_id="b",
                      proposal_built_ms=1300, unix_ms=1300),
            self.loop(event="certified", node_id="validator-1", height=7, view=0, batch_id="b",
                      certified_ms=1700, unix_ms=1700),
            self.loop(event="block", node_id="validator-1", height=7, view=0, kind="transactions",
                      transactions=1, round_ms=720, round_timings_ms={"proposal_ms": 200}, unix_ms=1820),
            self.loop(event="block", node_id="validator-1", height=8, view=0, kind="heartbeat",
                      transactions=0, round_ms=300, round_timings_ms={"proposal_ms": 50}, unix_ms=5000),
        ]) + "\n")
        return timeline.collect_logs(logs, ["validator-0", "validator-1"], Path(folder) / "out")

    def test_a_payment_is_followed_across_validators_by_its_id(self):
        with tempfile.TemporaryDirectory() as folder:
            collected = self.collected(folder)
            self.assertTrue((collected / "validator-0" / "rpc-events.ndjson").exists())
            # The validator loop's own event file is collected from the data folder.
            loop = Path(folder) / "data" / "validator-1" / "validator-loop"
            loop.mkdir(parents=True)
            (loop / "events.jsonl").write_text('{"event":"receipt_wait"}\n')
            again = timeline.collect_logs(Path(folder) / "logs", ["validator-0", "validator-1"],
                                          Path(folder) / "out", data=Path(folder) / "data")
            self.assertEqual((again / "validator-1" / timeline.LOOP_EVENTS).read_text(),
                             '{"event":"receipt_wait"}\n')
            self.assertFalse((again / "validator-0" / timeline.LOOP_EVENTS).exists())
            rows = timeline.payment_timeline(collected, [{"id": "aa", "wait_ms": 901.5}, {"id": "zz"}],
                                             ["validator-0", "validator-1"], "baseline")
        self.assertEqual(len(rows), 1)
        row = rows[0]
        self.assertEqual((row["id"], row["height"], row["receiver"], row["proposer"], row["target"]),
                         ("aa", 7, "validator-0", "validator-1", "validator-1"))
        self.assertEqual(row["unix_ms"], {
            "rpc_start_est": 1000.0, "admitted": 1010, "shared": 1030, "sent": 1040, "received": 1050,
            "forward_admitted": 1055, "round_start": 1100, "built": 1300, "certified": 1700,
            "block_logged": 1820, "receipt": 1900})
        self.assertEqual(row["interval_ms"], {
            "admission": 10.0, "to_share": 20, "queue": 90, "build": 200, "votes": 400, "post_cert": 120,
            "receipt_lag_approx": 80, "round": 720})
        self.assertEqual(row["hops"]["validator-1"],
                         {"sent": 1040, "received": 1050, "admitted": 1055, "admission_ms": 4.5})
        self.assertEqual(row["unknown"], [])

    def test_a_step_that_cannot_be_tied_to_the_payment_is_reported_unknown(self):
        with tempfile.TemporaryDirectory() as folder:
            collected = self.collected(folder, extra_share=True)
            row, = timeline.payment_timeline(collected, [{"id": "aa"}], ["validator-0", "validator-1"], "x")
        self.assertIsNone(row["unix_ms"]["shared"])
        self.assertIsNone(row["interval_ms"]["to_share"])
        self.assertEqual(row["unknown"], ["shared"])

    def test_empty_rounds_are_the_idle_blocks_in_the_window(self):
        with tempfile.TemporaryDirectory() as folder:
            collected = self.collected(folder)
            rows = timeline.empty_rounds(collected, since_ms=2000)
            self.assertEqual(timeline.empty_rounds(collected, since_ms=6000), [])
        self.assertEqual([(row["height"], row["proposer"], row["wait_ms"]) for row in rows],
                         [(8, "validator-1", 300)])


if __name__ == "__main__":
    unittest.main()
