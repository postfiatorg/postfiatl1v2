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

from riglib import (cli, cloud, ledger, local, network, procs, remote, series, timeline,  # noqa: E402
                    vultr, wallets)
from riglib.network import RigError  # noqa: E402

KEY = "TESTKEY0123456789abcdef"
RUN = "20261217-101010-abcd"
OTHER_RUN = "20261217-111111-0f0f"
PUBLIC_KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGZha2VrZXlmYWtla2V5ZmFrZWtleWZha2VrZXlmYWtl test"
STRANGER_KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHN0cmFuZ2Vyc3RyYW5nZXJzdHJhbmdlcnN0cmFuZ2Vy other"


def ours(name, run=RUN, **more):
    return {"id": f"id-{name}", "label": name, "tags": ["perf-rig", f"perf-rig-run-{run}"],
            "status": "active", "main_ip": "198.51.100.7", **more}


def theirs(name, tags):
    return {"id": f"id-{name}", "label": name, "tags": tags, "status": "active", "main_ip": "203.0.113.9"}


class FakeProvider:
    """The provider as a transport function. It records every request."""

    def __init__(self, instances=(), **options):
        self.instances = {i.get("id", f"no-id-{n}"): i for n, i in enumerate(instances)}
        self.limit = options.get("limit")            # machines the account may hold at once
        self.stuck = set(options.get("stuck", ()))   # ids that survive deletion
        self.page_size = options.get("page_size", 500)
        self.cyclic = options.get("cyclic", False)
        self.wrong_total = options.get("wrong_total", False)
        self.untagged_create = options.get("untagged_create", False)
        self.broken_listing_after = options.get("broken_listing_after")  # unfiltered listings allowed
        self.before = options.get("before")          # hook(method, path) ahead of every request
        self.prices = {"vc2-4c-8gb": 0.055, "vc2-2c-4gb": 0.027}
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
                return 400, {"error": "instance limit reached\nfor key " + KEY}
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
        if method == "GET" and path == "/os":
            return self.page([{"id": 2284, "name": cloud.SYSTEM_IMAGE}], "os", query)
        if method == "GET" and path == "/plans":
            return self.page([{"id": k, "hourly_cost": v} for k, v in self.prices.items()], "plans", query)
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
    def __init__(self, works=True):
        self.works, self.timers, self.stopped = works, {}, []

    def start_timer(self, unit, seconds, env_file, log, command):
        if not self.works:
            raise RigError("the watchdog timer could not be created")
        self.timers[unit] = {"seconds": seconds, "env": Path(env_file).read_text(), "command": command}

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
                                     "operator_ip": "203.0.113.5", "watchdog": False, "run": None, **values})

    def client(self, provider):
        return vultr.Vultr(KEY, provider)

    def ledger(self):
        return ledger.Ledger.create(self.home.path)

    def sweep(self, provider, **more):
        return cloud.sweep(self.args(), self.home, self.client(provider), self.systemd,
                           sleep=lambda _: None, **more)

    def up(self, provider, prepare=lambda home, run: None, **values):
        with mock.patch.object(cloud, "make_keys", lambda folder: PUBLIC_KEY):
            return cloud.up(self.args(**values), self.home, self.client(provider), self.systemd,
                            sleep=lambda _: None, prepare=prepare, key=KEY)

    def record_run(self, run_id=RUN, **more):
        run = {"run_id": run_id, "clean": False, **more}
        self.home.write_run(run)
        return run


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
        self.record_run(ssh_key=record)
        self.ledger()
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
                                 runner=lambda args, home, run: called.append(change) or 0)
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
            with self.assertRaises(vultr.Refused):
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
        provider = FakeProvider([ours("a")], broken_listing_after=0)
        self.assertEqual(self.sweep(provider), 2)
        self.assertEqual(provider.deleted(), ["id-a"])  # the delete went out; the proof did not come back
        self.assertEqual(self.systemd.stopped, [])
        self.assertFalse(self.home.read_run(RUN)["clean"])
        self.assertIn("SWEEP NOT VERIFIED", self.text.getvalue())

    def test_the_final_check_reads_the_unfiltered_account(self):
        provider = FakeProvider([ours("a")])
        self.ledger()
        self.sweep(provider)
        self.assertGreaterEqual(provider.unfiltered, 1)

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
        good = {"schema": ledger.SCHEMA, "runs": [], "machines": []}
        machine = {"run_id": RUN, "label": "l", "plan": "p", "price": 5, "intent_unix": 1,
                   "id": "a", "gone_unix": None}
        for damage in ("{not json", json.dumps({**good, "schema": "v1"}), json.dumps({"schema": ledger.SCHEMA}),
                       json.dumps({**good, "machines": [{**machine, "price": -1}]}),
                       json.dumps({**good, "machines": [{**machine, "price": 5.5}]}),
                       json.dumps({**good, "machines": [{**machine, "price": True}]}),
                       json.dumps({**good, "machines": [machine, {**machine, "label": "m"}]}),
                       json.dumps({**good, "machines": [machine, {**machine, "id": "b"}]}),
                       json.dumps({**good, "runs": [{"run_id": RUN, "reserved": 1e999, "started_unix": 1,
                                                     "settled": False}]}).replace("Infinity", "1e999")):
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
        self.assertEqual(ledger.reservation(28, 55_000), 6_930_000)
        self.assertEqual(ledger.cost(28, 55_000, 7200), 3_080_000)
        self.assertEqual(ledger.effective_cap(None), 150_000_000)
        self.assertEqual(ledger.effective_cap(20), 20_000_000)
        self.assertEqual(ledger.effective_cap(1000), 150_000_000)
        for bad in (0, -1, float("nan"), float("inf"), float("-inf")):
            with self.assertRaises(RigError):
                ledger.effective_cap(bad)
        self.assertEqual(self.client(FakeProvider()).plan_price("vc2-4c-8gb"), 55_000)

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
        self.assertEqual(seen["runs"][0]["reserved"], 6_930_000)
        self.assertFalse(seen["runs"][0]["settled"])
        self.assertEqual(len(seen["machines"]), 1)           # the intent of the machine being asked for
        self.assertIsNone(seen["machines"][0]["id"])
        self.assertEqual(len(seen["timers"]), 1)             # the watchdog was already waiting
        self.assertIn(f"VULTR_API_KEY={KEY}", next(iter(seen["timers"].values()))["env"])
        self.assertEqual(len(book.load()["machines"]), 28)
        self.assertEqual(book.committed(), 6_930_000)        # an open run counts at its reservation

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
        book = self.ledger()
        book.reserve(RUN, 1_000_000, ledger.HARD_CAP, now=0)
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
        book.intent(RUN, "a", "p", 55_000, now=0)
        self.assertEqual(book.committed(now=60), 55_000)
        self.assertEqual(book.committed(now=2 * 3600 + 1), 165_000)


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
        self.assertEqual(self.systemd.timers[run["watchdog_unit"]]["seconds"], 4 * 3600)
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

        def broken(home, run):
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

        def broken(home, run):
            raise RigError("ssh failed")
        with mock.patch.object(cloud, "VERIFY_SECONDS", 0), self.assertRaises(RigError):
            self.up(provider, prepare=broken)
        self.assertEqual(self.systemd.stopped, [])
        self.assertEqual(len(self.systemd.timers), 1)
        self.assertIn("NOT VERIFIED", self.text.getvalue())

    def test_an_untagged_create_reply_stops_the_run_and_sweeps(self):
        self.ledger()
        provider = FakeProvider(untagged_create=True)
        with self.assertRaises(vultr.Uncertain):
            self.up(provider)
        self.assertEqual(provider.count("POST", "/instances"), 1)
        self.assertEqual(provider.deleted(), [])              # not provably ours: never deleted
        self.assertIn("remove it by hand", self.text.getvalue())


class Watchdog(CloudCase):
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
        provider = FakeProvider([ours("a")])
        faults = [RuntimeError("boom"), RigError("no key"), OSError("disk"), ValueError("bad")]

        def factory():
            if faults:
                raise faults.pop(0)
            return self.client(provider)
        self.home.path.mkdir(parents=True)
        (self.home.path / "ledger.json").write_text("{damaged")
        (self.home.path / "runs" / RUN).mkdir(parents=True)
        (self.home.path / "runs" / RUN / "run.json").write_text("not json")
        code = cloud.watchdog_sweep(self.home, RUN, factory, self.systemd, lambda _: None)
        self.assertEqual(code, 0)
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertEqual(faults, [])

    def test_does_not_stop_for_a_held_lock(self):
        self.ledger()
        provider = FakeProvider([ours("a")])
        with self.home.lock():
            code = cloud.watchdog_sweep(self.home, RUN, lambda: self.client(provider), self.systemd,
                                        lambda _: None)
        self.assertEqual(code, 0)
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertIn("sweeping regardless", self.text.getvalue())

    def test_never_reports_clean_on_an_unfinished_listing(self):
        provider = FakeProvider([ours("a")], broken_listing_after=0)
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
                  f"run = {{'run_id': {run_id!r}, 'clean': False}}\n"
                  "home.write_run(run)\n"
                  f"cloud.start_watchdog(home, run, cloud.Systemd(), {KEY!r}, seconds=3, "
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
        self.assertEqual(others, [("proxy", "fra"), ("client-near", "fra"), ("client-far", "sgp")])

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


class Remote(unittest.TestCase):
    def run_record(self):
        machines = ledger.machine_layout(6, "p")
        for index, machine in enumerate(machines):
            machine["address"] = f"198.51.100.{index + 10}"
        return {"run_id": RUN, "operator_ip": "203.0.113.5", "machines": machines}

    def test_firewall_admits_only_the_operator_the_run_and_the_needed_ports(self):
        run = self.run_record()
        validator = run["machines"][2]
        rules = [line for line in remote.firewall_script(validator, run).splitlines() if "allow proto" in line]
        ssh = [line for line in rules if line.endswith("port 22 >/dev/null")]
        self.assertEqual(len(ssh), 1 + len(run["machines"]))
        self.assertIn("from 203.0.113.5 to any port 22", ssh[0])
        peer = [line for line in rules if f"port {remote.P2P_BASE + 4} " in line]
        self.assertEqual(len(peer), 6)
        rpc = [line for line in rules if f"port {remote.RPC_BASE + 2} " in line]
        self.assertEqual(sorted(line.split()[5] for line in rpc), ["198.51.100.12", "198.51.100.16"])
        self.assertEqual(len(rules), len(ssh) + len(peer) + len(rpc))
        script = remote.firewall_script(validator, run)
        self.assertIn("ufw default deny incoming", script)
        self.assertLess(script.index("default deny"), script.index("--force enable"))
        client = run["machines"][-1]
        self.assertTrue(all(line.endswith("port 22 >/dev/null") for line in
                            remote.firewall_script(client, run).splitlines() if "allow proto" in line))

    def test_only_ip_literals_reach_a_command_line(self):
        for bad in ("example.org", "198.51.100.1 -oProxyCommand=x", "", None, "127.0.0.1", "::1", "$(id)"):
            with self.assertRaises(RigError):
                remote.ip_literal(bad)
        run = self.run_record()
        run["machines"][0]["address"] = "198.51.100.1; reboot"
        with self.assertRaises(RigError):
            remote.firewall_script(run["machines"][1], run)

    def test_ssh_uses_no_outside_configuration(self):
        options = remote.Ssh("/state/run").options
        joined = " ".join(options)
        self.assertEqual(options[:2], ["-F", "/dev/null"])
        for needed in ("IdentitiesOnly=yes", "UserKnownHostsFile=/state/run/known_hosts",
                       "GlobalKnownHostsFile=/dev/null", "StrictHostKeyChecking=accept-new",
                       "BatchMode=yes", "ForwardAgent=no"):
            self.assertIn(needed, joined)

    def test_a_failed_copy_or_command_is_an_error(self):
        ssh = remote.Ssh("/nonexistent")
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
                remote.Ssh("/s").run("198.51.100.1", "true\n")
                remote.Ssh("/s").put("198.51.100.1", "/a", "/b")
                network.run_tool(["/bin/true", "x"])
            env = network.safe_env({"EXTRA": "1"})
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
        args = argparse.Namespace(count=50, gap_ms=1000, heartbeat_ms=None)
        run = {"watchdog_deadline_unix": 4 * 3600}
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            with self.assertRaises(RigError):
                remote.check_schedule(["a", "b", "a"], args, run, now=600)
            small = argparse.Namespace(count=10, gap_ms=1000, heartbeat_ms=5000)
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
            first = remote.Deployment(args, home, run, build, 0)
            again = remote.Deployment(args, home, run, build, 0)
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
            self.assertEqual(procs.stop_group(group), 2)
            self.assertFalse(procs.alive(member))
            self.assertEqual(procs.group_members(group["pgid"]), [])
            self.assertEqual(procs.stop_group(group), 0)  # already gone: nothing is signalled
        finally:
            procs.stop_one(member)
            procs.stop_one({"pid": group["holder_pid"], "start": group["holder_start"]})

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

        def __init__(self, codes, rows=()):
            self.codes, self.rows, self.calls = list(codes), list(rows), []

        def path(self, out):
            return f"/remote/{Path(out).name}"

        def fastpay_rows(self, out):
            return self.rows.pop(0) if self.rows else 0

        def execute(self, arguments, out, fetch=True):
            step = arguments[arguments.index("--step") + 1]
            self.calls.append((step, arguments[arguments.index("--out") + 1],
                               Path(arguments[arguments.index("--trace") + 1]).name))
            if step == "normal-payment":
                return 0
            time.sleep(0.2)
            return self.codes.pop(0)

    meta = {"release": "r", "commit": "abcdef123", "machines": "one machine", "network": "n", "validators": 6}
    pair = [("r1", "e1"), ("r2", "e2")]
    nudge = [("r3", "e3"), ("r4", "e4")]

    def test_a_failed_run_is_resumed_in_the_same_folder_with_a_new_trace(self):
        runner = self.Runner([1, 0])
        code, attempts, _ = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                                Path("/local/payments"), 5, 1000, poll=0.01)
        self.assertEqual((code, attempts), (0, 2))
        main = [call for call in runner.calls if call[0] == "all"]
        self.assertEqual(main, [("all", "/remote/payments", "trace.jsonl"),
                                ("all", "/remote/payments", "trace-2.jsonl")])

    def test_any_non_zero_exit_is_a_failure(self):
        for codes in ([1, 1, 1], [-9, -9, -9], [255, 2, -15]):
            runner = self.Runner(codes)
            code, attempts, _ = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                                    Path("/x/p"), 5, 0, poll=0.01)
            self.assertEqual((code, attempts), (1, 3))

    def test_a_block_nudge_follows_each_fastpay_step(self):
        runner = self.Runner([0], rows=[0, 0, 1, 1, 2, 3, 3])
        code, _, nudges = series.run_payments(runner, self.pair, self.nudge, self.meta,
                                              Path("/local/payments"), 5, 1000, poll=0.01)
        sent = [call for call in runner.calls if call[0] == "normal-payment"]
        self.assertEqual(code, 0)
        self.assertEqual(nudges, len(sent))
        self.assertEqual(len(sent), 4)  # one to prime the wallet, then one per new FastPay row
        self.assertEqual(sent[0][1], "/remote/nudge-001")
        self.assertEqual(series.fastpay_rows(
            '{"step":"normal-payment"}\n{"step":"into-fastpay"}\n{"step":"fast-payment"}\n'
            '{"step":"appoint-1"}\n{"step":"out-of-fastpay"}\n'), 3)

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
