"""Offline checks for the rig. No provider, no network and no key are needed.

  python3 -m unittest discover -s benchmarks/rig
"""

import argparse
import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from riglib import cli, cloud, ledger, network, procs, series, timeline, vultr, wallets  # noqa: E402
from riglib.network import RigError  # noqa: E402


def instance(name, tags, status="active"):
    return {"id": f"id-{name}", "label": name, "tags": tags, "status": status,
            "main_ip": "192.0.2.1"}


class FakeProvider:
    """A mocked HTTP layer. It records every request and never leaves the process."""

    def __init__(self, instances=(), refuse_after=None, stuck=(), prices=None):
        self.instances = {i["id"]: i for i in instances}
        self.refuse_after = refuse_after  # the account's limit on machines alive at once
        self.stuck = set(stuck)  # ids that survive deletion
        self.prices = prices or {"vc2-4c-8gb": 0.055, "vc2-2c-4gb": 0.027}
        self.keys = {}
        self.requests = []
        self.created = 0

    def __call__(self, method, url, body, key):
        assert key == "test-key"
        path = url.split("/v2", 1)[1].split("?")[0]
        self.requests.append((method, path))
        if method == "GET" and path == "/instances":
            # Deliberately ignores the tag filter, as a careless provider might.
            return 200, {"instances": list(self.instances.values()), "meta": {"links": {"next": ""}}}
        if method == "POST" and path == "/instances":
            if self.refuse_after is not None and len(self.instances) >= self.refuse_after:
                return 400, {"error": "instance limit reached"}
            self.created += 1
            made = {"id": f"new-{self.created}", "label": body["label"], "tags": body["tags"],
                    "status": "active", "main_ip": f"198.51.100.{self.created % 250}",
                    "region": body["region"], "plan": body["plan"]}
            self.instances[made["id"]] = made
            return 202, {"instance": made}
        if method == "DELETE" and path.startswith("/instances/"):
            identity = path.rsplit("/", 1)[1]
            if identity not in self.stuck:
                self.instances.pop(identity, None)
            return 204, None
        if method == "GET" and path == "/os":
            return 200, {"os": [{"id": 2284, "name": cloud.SYSTEM_IMAGE}]}
        if method == "GET" and path == "/plans":
            return 200, {"plans": [{"id": k, "hourly_cost": v} for k, v in self.prices.items()]}
        if method == "POST" and path == "/ssh-keys":
            self.keys["key-1"] = {"id": "key-1", "name": body["name"]}
            return 201, {"ssh_key": self.keys["key-1"]}
        if method == "GET" and path == "/ssh-keys":
            return 200, {"ssh_keys": [*self.keys.values(), {"id": "mine", "name": "laptop"}]}
        if method == "DELETE" and path.startswith("/ssh-keys/"):
            self.keys.pop(path.rsplit("/", 1)[1], None)
            return 204, None
        raise AssertionError(f"unexpected request {method} {path}")

    def deleted(self):
        return [path.rsplit("/", 1)[1] for method, path in self.requests
                if method == "DELETE" and path.startswith("/instances/")]


class CloudCase(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.ledger_path = Path(self.folder.name) / "state" / "ledger.json"
        self.quiet = contextlib.redirect_stdout(io.StringIO())
        self.quiet.__enter__()
        self.addCleanup(self.quiet.__exit__, None, None, None)

    def arguments(self, **values):
        return argparse.Namespace(**{"ledger": str(self.ledger_path), "cap": None, "validators": 25,
                                     "plan": ledger.DEFAULT_PLAN, **values})

    def client(self, provider):
        return vultr.Vultr("test-key", provider)


class TagOnlyDeletion(CloudCase):
    def test_sweep_never_touches_an_untagged_machine(self):
        provider = FakeProvider([
            instance("rig-a", ["perf-rig", "perf-rig-run-1"]),
            instance("live-validator", []),
            instance("old-chain", ["production"]),
            instance("look-alike", ["perf-rig-old", "not-perf-rig"]),
            instance("rig-b", ["perf-rig"]),
        ])
        code = cloud.sweep(self.arguments(), self.client(provider), sleep=lambda _: None)
        self.assertEqual(code, 0)
        self.assertEqual(sorted(provider.deleted()), ["id-rig-a", "id-rig-b"])
        self.assertEqual(sorted(provider.instances), ["id-live-validator", "id-look-alike", "id-old-chain"])
        # Every request about one machine was a deletion of a tagged one.
        touched = {path for method, path in provider.requests if path.startswith("/instances/")}
        self.assertEqual(touched, {"/instances/id-rig-a", "/instances/id-rig-b"})

    def test_delete_refuses_an_untagged_machine_before_any_request(self):
        provider = FakeProvider()
        for tags in ([], None, ["perf-rig-run-1"], ["PERF-RIG"]):
            with self.assertRaises(RigError):
                self.client(provider).delete_instance({"id": "x", "tags": tags})
        self.assertEqual(provider.requests, [])

    def test_listing_drops_untagged_machines(self):
        provider = FakeProvider([instance("a", ["perf-rig"]), instance("b", [])])
        self.assertEqual([i["label"] for i in self.client(provider).rig_instances()], ["a"])

    def test_the_client_has_no_other_way_to_change_a_machine(self):
        source = (HERE / "riglib" / "vultr.py").read_text()
        self.assertEqual(source.count('"DELETE", f"/instances/'), 1)
        for verb in ('"PATCH"', '"PUT"', "/halt", "/reboot", "/start", "/reinstall"):
            self.assertNotIn(verb, source)
        for name in ("cloud.py", "remote.py"):
            other = (HERE / "riglib" / name).read_text()
            # Short messages: the files are long.
            self.assertFalse("._call(" in other, f"{name} reaches past the client's named requests")
            self.assertFalse("http_transport" in other, f"{name} makes its own requests")
            self.assertFalse("urllib" in other, f"{name} makes its own requests")

    def test_only_rig_access_keys_are_removed(self):
        provider = FakeProvider()
        client = self.client(provider)
        client.create_ssh_key("perf-rig-run-7", "ssh-ed25519 AAAA test")
        cloud.sweep(self.arguments(), client, sleep=lambda _: None)
        self.assertEqual(provider.keys, {})
        self.assertNotIn(("DELETE", "/ssh-keys/mine"), provider.requests)
        with self.assertRaises(RigError):
            client.delete_ssh_key({"id": "mine", "name": "laptop"})


class SweepExitCode(CloudCase):
    def test_zero_when_the_account_is_clean(self):
        provider = FakeProvider([instance("a", ["perf-rig"])])
        self.assertEqual(cloud.sweep(self.arguments(), self.client(provider), sleep=lambda _: None), 0)

    def test_non_zero_while_a_tagged_machine_remains(self):
        provider = FakeProvider([instance("a", ["perf-rig"]), instance("b", ["perf-rig"])],
                                stuck={"id-b"})
        code = cloud.sweep(self.arguments(), self.client(provider), wait_seconds=30,
                           sleep=lambda _: None)
        self.assertNotEqual(code, 0)

    def test_command_line_exit_code(self):
        provider = FakeProvider([instance("a", ["perf-rig"])], stuck={"id-a"})
        with mock.patch.object(cloud, "default_client", lambda: self.client(provider)), \
                mock.patch.object(cloud, "SWEEP_WAIT_SECONDS", 0):
            self.assertNotEqual(cli.main(["cloud", "sweep", "--ledger", str(self.ledger_path)]), 0)


class CostCap(CloudCase):
    def test_plan_is_28_machines_and_about_three_dollars(self):
        machines = ledger.machine_layout(25, ledger.DEFAULT_PLAN)
        self.assertEqual(len(machines), 28)
        self.assertAlmostEqual(ledger.layout_cost(machines, 2), 3.08, places=2)

    def test_plan_needs_no_key_and_makes_no_request(self):
        out = io.StringIO()
        with mock.patch.dict(os.environ, clear=True), \
                mock.patch.object(vultr, "http_transport", side_effect=AssertionError("network")), \
                contextlib.redirect_stdout(out):
            self.assertEqual(cli.main(["cloud", "plan", "--ledger", str(self.ledger_path)]), 0)
        self.assertIn("28 machines", out.getvalue())
        self.assertIn("about 3.08 dollars for 2 hours", out.getvalue())

    def test_a_command_that_needs_the_key_says_so(self):
        with mock.patch.dict(os.environ, clear=True):
            with self.assertRaises(RigError):
                vultr.key_from_environment()

    def test_refuses_a_run_that_would_pass_the_cap(self):
        book = ledger.Ledger(self.ledger_path)
        book.add("old", "m1", "old", "vc2-4c-8gb", 148.0, now=0)
        book.close(now=3600)
        machines = ledger.machine_layout(25, ledger.DEFAULT_PLAN)
        with self.assertRaises(RigError) as refusal:
            book.check_start(machines, ledger.effective_cap())
        self.assertIn("refusing to start", str(refusal.exception))

    def test_up_refuses_before_creating_anything(self):
        book = ledger.Ledger(self.ledger_path)
        book.add("old", "m1", "old", "vc2-4c-8gb", 148.0, now=0)
        book.close(now=3600)
        provider = FakeProvider()
        with self.assertRaises(RigError):
            cloud.up(self.arguments(), self.client(provider), sleep=lambda _: None)
        self.assertNotIn(("POST", "/instances"), provider.requests)
        self.assertNotIn(("POST", "/ssh-keys"), provider.requests)

    def test_cap_can_be_lowered_and_never_raised(self):
        self.assertEqual(ledger.effective_cap(None), 150.0)
        self.assertEqual(ledger.effective_cap(20), 20)
        self.assertEqual(ledger.effective_cap(1000), 150.0)
        with self.assertRaises(RigError):
            ledger.effective_cap(0)
        book = ledger.Ledger(self.ledger_path)
        with self.assertRaises(RigError):
            book.check_start(ledger.machine_layout(25, ledger.DEFAULT_PLAN), ledger.effective_cap(5))

    def test_running_total_counts_started_hours(self):
        book = ledger.Ledger(self.ledger_path)
        book.add("r", "a", "a", "vc2-4c-8gb", 0.055, now=0)
        book.add("r", "b", "b", "vc2-4c-8gb", 0.055, now=0)
        self.assertAlmostEqual(book.total(now=60), 0.11)          # the first hour is billed at once
        self.assertAlmostEqual(book.total(now=2 * 3600 + 1), 0.33)
        book.close({"a"}, now=3600)
        self.assertAlmostEqual(book.total(now=10 * 3600), 0.055 + 0.55)
        self.assertAlmostEqual(json.loads(self.ledger_path.read_text())["total_usd"], 0.11)

    def test_an_unknown_plan_has_no_guessed_price(self):
        with self.assertRaises(RigError):
            ledger.layout_cost(ledger.machine_layout(6, "mystery-plan"), 2)


class Fallback(CloudCase):
    def rent(self, provider, validators=25):
        arguments = self.arguments(validators=validators)
        book = ledger.Ledger(self.ledger_path)
        run = {"run_id": "t1"}
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            machines = cloud.rent(arguments, self.client(provider), book, run, 150.0, None, 2284,
                                  "key-1", sleep=lambda _: None)
        return machines, out.getvalue(), book

    def test_full_layout_when_the_provider_allows_it(self):
        provider = FakeProvider()
        machines, text, _ = self.rent(provider)
        self.assertEqual(len(machines), 28)
        self.assertNotIn("FALLING BACK", text)
        for made in provider.instances.values():
            self.assertEqual(made["tags"], ["perf-rig", "perf-rig-run-t1"])

    def test_falls_back_to_13_and_says_so_loudly(self):
        provider = FakeProvider(refuse_after=20)
        machines, text, book = self.rent(provider)
        self.assertEqual(sum(1 for m in machines if m["role"] == "validator"), 13)
        self.assertEqual(len(machines), 16)
        self.assertIn("FALLING BACK TO 13 VALIDATORS", text)
        self.assertIn("!!!!", text)
        # The 20 machines of the refused attempt were deleted before the second attempt.
        self.assertEqual(len(provider.deleted()), 20)
        self.assertEqual(len(provider.instances), 16)
        open_machines = [m for m in book.data["machines"] if "deleted_unix" not in m]
        self.assertEqual(len(open_machines), 16)
        # The clean-up between the attempts removes machines only, not the run's access key.
        self.assertFalse(any(path.startswith("/ssh-keys") for _, path in provider.requests))

    def test_gives_up_cleanly_when_13_is_refused_too(self):
        provider = FakeProvider(refuse_after=0)
        with self.assertRaises(RigError):
            self.rent(provider)
        self.assertEqual(provider.instances, {})


class Watchdog(CloudCase):
    def test_deadline_is_four_hours_after_the_start(self):
        self.assertEqual(ledger.watchdog_deadline(1000), 1000 + 4 * 3600)

    def test_sleeps_in_short_steps_and_is_due_at_the_deadline(self):
        self.assertEqual(ledger.watchdog_sleep(0, 14400), 60)
        self.assertEqual(ledger.watchdog_sleep(14390, 14400), 10)
        self.assertEqual(ledger.watchdog_sleep(14400, 14400), 0)
        self.assertEqual(ledger.watchdog_sleep(99999, 14400), 0)

    def test_sweeps_at_the_deadline_whatever_the_run_state(self):
        provider = FakeProvider([instance("a", ["perf-rig"]), instance("live", [])])
        now = [0]
        sleeps = []

        def sleep(seconds):
            sleeps.append(seconds)
            now[0] += seconds

        code = cloud.watchdog(self.arguments(deadline_unix=14400), lambda: self.client(provider),
                              clock=lambda: now[0], sleep=sleep)
        self.assertEqual(code, 0)
        self.assertEqual(sum(sleeps), 14400)
        self.assertEqual(provider.deleted(), ["id-a"])
        self.assertEqual(max(sleeps), 60)

    def test_does_not_sweep_early(self):
        provider = FakeProvider([instance("a", ["perf-rig"])])
        now = [0]

        def sleep(seconds):
            now[0] += seconds
            if now[0] < 14400:
                self.assertEqual(provider.deleted(), [])

        cloud.watchdog(self.arguments(deadline_unix=14400), lambda: self.client(provider),
                       clock=lambda: now[0], sleep=sleep)

    def test_keeps_trying_when_a_sweep_fails(self):
        provider = FakeProvider([instance("a", ["perf-rig"])], stuck={"id-a"})
        calls = []

        def sleep(seconds):
            calls.append(seconds)
            if len([s for s in calls if s == cloud.WATCHDOG_RETRY_SECONDS]) == 2:
                provider.stuck.clear()

        with mock.patch.object(cloud, "SWEEP_WAIT_SECONDS", 0):
            code = cloud.watchdog(self.arguments(deadline_unix=0), lambda: self.client(provider),
                                  clock=lambda: 1, sleep=sleep)
        self.assertEqual(code, 0)
        self.assertEqual(provider.instances, {})

    def test_up_starts_the_watchdog_before_the_first_machine(self):
        provider = FakeProvider()
        order = []
        real_start = cloud.start_watchdog

        def fake_start(args, run):
            order.append(("watchdog", provider.created))
            return {"pid": 0, "start": None}

        def no_ssh(args, run):
            order.append(("prepare", provider.created))

        import riglib.remote as remote
        with mock.patch.object(cloud, "start_watchdog", fake_start), \
                mock.patch.object(remote, "prepare_machines", no_ssh), \
                mock.patch.object(cloud, "make_access_key", lambda folder, run: (None, "ssh-ed25519 A t")):
            self.assertEqual(cloud.up(self.arguments(), self.client(provider), sleep=lambda _: None), 0)
        self.assertEqual(order, [("watchdog", 0), ("prepare", 28)])
        self.assertTrue(callable(real_start))
        run = cloud.read_current(self.arguments())
        self.assertEqual(run["watchdog_deadline_unix"], run["started_unix"] + 4 * 3600)
        self.assertEqual(run["validators"], 25)


class RegionSpread(unittest.TestCase):
    def counts(self, validators):
        spread = ledger.region_spread(validators)
        return {region: spread.count(region) for region in ledger.REGIONS}

    def test_25_validators_sit_four_or_five_to_a_region(self):
        counts = self.counts(25)
        self.assertEqual(sorted(counts.values()), [4, 4, 4, 4, 4, 5])
        self.assertEqual(set(counts), {"ewr", "sea", "lhr", "fra", "sgp", "nrt"})

    def test_13_validators(self):
        self.assertEqual(sorted(self.counts(13).values()), [2, 2, 2, 2, 2, 3])

    def test_6_validators_one_to_a_region(self):
        self.assertEqual(sorted(self.counts(6).values()), [1] * 6)

    def test_other_machines(self):
        machines = ledger.machine_layout(25, "vc2-2c-4gb")
        others = [(m["name"], m["region"]) for m in machines if m["role"] != "validator"]
        self.assertEqual(others, [("proxy", "fra"), ("client-near", "fra"), ("client-far", "sgp")])
        self.assertEqual({m["plan"] for m in machines}, {"vc2-2c-4gb"})

    def test_refuses_counts_outside_the_supported_range(self):
        for count in (0, 3, 26):
            with self.assertRaises(RigError):
                ledger.region_spread(count)


class LocalPorts(unittest.TestCase):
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
        ports = network.spread_ports(6, lambda port: port not in busy)
        self.assertEqual(ports["base"], 23400)

    def test_stays_below_the_range_the_system_hands_out(self):
        with self.assertRaises(RigError):
            network.spread_ports(6, lambda port: False)
        probed = []
        with self.assertRaises(RigError):
            network.spread_ports(25, lambda port: probed.append(port) or False)
        self.assertLess(max(probed), 32768)

    def test_two_networks_started_together_get_different_blocks(self):
        me = {"holder_pid": os.getpid(), "holder_start": procs.start_time(os.getpid())}
        gone = {"holder_pid": os.getpid(), "holder_start": -1}
        with tempfile.TemporaryDirectory() as folder:
            registry = Path(folder) / "state" / "ports.json"
            free = lambda port: True  # noqa: E731
            first = procs.reserve_ports(6, me, registry, free)
            second = procs.reserve_ports(25, me, registry, free)
            self.assertEqual((first["base"], second["base"]), (23000, 23200))
            # A record whose holder is gone no longer holds its block.
            registry.write_text(json.dumps([{"base": 23000, "pid": gone["holder_pid"], "start": -1}]))
            self.assertEqual(procs.reserve_ports(6, me, registry, free)["base"], 23000)

    def test_probe_sees_a_real_listener(self):
        import socket
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            port = listener.getsockname()[1]
            self.assertFalse(network.loopback_port_free(port))
        self.assertTrue(network.loopback_port_free(port))


class NetworkRules(unittest.TestCase):
    def test_only_test_chain_names(self):
        for name in ("postfiat-testnet-1", "perf", "rig-local-1"):
            with self.assertRaises(RigError):
                network.genesis_template(name, 6)
        self.assertEqual(network.genesis_template("local-x", 6)["validator_count"], 6)
        self.assertEqual(network.genesis_template("perf-rig-x", 25)["chain_id"], "perf-rig-x")

    def test_genesis_settings_are_the_r12_profile(self):
        template = network.genesis_template("local-x", 25)
        for field in ("consensus_v2_activation_height", "compact_vote_activation_height",
                      "fastpay_compact_recovery_activation_height", "fee_schedule_v1_activation_height",
                      "ordered_history_v2_activation_height", "heartbeat_block_activation_height",
                      "fastpay_pruning_v1_activation_height", "fastpay_recovery_v2_activation_height"):
            self.assertEqual(template[field], 1, field)
        self.assertEqual(template["replicated_state_v2_activation_height"], 0)
        self.assertIs(template["orchard_resource_limits_v1"], True)
        self.assertEqual(template["root_account_hash"], "SHA3-384")

    def test_validator_command_carries_the_production_timers(self):
        layout = network.Layout("/x", "/bin/node")
        command = network.validator_command(layout, "validator-3", "127.0.0.1")
        self.assertEqual(command[1], "transport-validator-node")
        for flag, value in (("--timeout-ms", "90000"), ("--heartbeat-ms", "60000"),
                            ("--view-timeout-ms", "120000"), ("--max-view-timeout-ms", "300000"),
                            ("--poll-ms", "250"), ("--round-timeout-ms", "60000")):
            self.assertEqual(command[command.index(flag) + 1], value)
        signer = network.signer_command(layout, "validator-3", {"chain_id": "local-x", "genesis_hash": "ab"}, 7)
        self.assertIn("--link-key-file", signer)
        self.assertNotIn("--initialize-state", signer)

    def test_extra_settings_are_key_value_pairs(self):
        self.assertEqual(network.parse_env(["A_B=1", "C=x=y"]), {"A_B": "1", "C": "x=y"})
        with self.assertRaises(RigError):
            network.parse_env(["novalue"])


class Series(unittest.TestCase):
    def test_cycles_keep_the_inventory_small(self):
        self.assertEqual(series.cycles(50), (10, 5))
        self.assertEqual(series.cycles(5), (5, 1))
        self.assertEqual(series.lane_counts(50), [10] * 5)
        self.assertEqual(series.lane_counts(5), [1] * 5)
        self.assertEqual(series.lane_counts(7), [2, 2, 1, 1, 1])

    def test_a_failed_run_is_resumed_in_the_same_folder_with_a_new_trace(self):
        calls = []

        class Runner:
            proxy_url = "ws://127.0.0.1:1"

            def path(self, out):
                return f"/remote/{Path(out).name}"

            def execute(self, arguments, out):
                calls.append((arguments[arguments.index("--out") + 1],
                              arguments[arguments.index("--trace") + 1]))
                return 0 if len(calls) == 2 else 1

        meta = {"release": "r", "commit": "abcdef123", "machines": "one machine"}
        pair = [("r1", "e1"), ("r2", "e2")]
        code, attempts = series.run_payments(Runner(), pair, meta, Path("/local/payments"), 5, 1000)
        self.assertEqual((code, attempts), (0, 2))
        self.assertEqual(calls, [("/remote/payments", "/remote/payments/trace.jsonl"),
                                 ("/remote/payments", "/remote/payments/trace-2.jsonl")])
        calls.clear()

        class Broken(Runner):
            def execute(self, arguments, out):
                calls.append(1)
                return 1

        self.assertEqual(series.run_payments(Broken(), pair, meta, Path("/x/p"), 5, 0), (1, 3))
        self.assertEqual(len(calls), 3)

    def test_nearest_rank(self):
        values = list(range(1, 51))
        self.assertEqual(series.nearest_rank(values, 50), 25)
        self.assertEqual(series.nearest_rank(values, 95), 48)
        self.assertIsNone(series.wait_summary([]))


class WalletPairs(unittest.TestCase):
    def test_lock_port_follows_the_benchmark_formula(self):
        # sha256 of the two addresses in sorted order; first two bytes; 20000 + n % 40000.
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

        pairs = wallets.create_pairs(6, make, usable=lambda port: wallets.usable_lock_port(port, lambda _: True))
        ports = [pair[1]["lock_port"] for pair in pairs]
        self.assertEqual(len(set(ports)), 6)
        self.assertTrue(all(20000 <= port < 23000 for port in ports))
        for first, second in pairs:
            self.assertEqual(wallets.lock_port(first["address"], second["address"]), second["lock_port"])
        self.assertFalse(wallets.usable_lock_port(40000, lambda _: True))
        self.assertFalse(wallets.usable_lock_port(21000, lambda _: False))
        with self.assertRaises(RigError):
            wallets.create_pairs(1, make, usable=lambda port: False, attempts=3)


class Timeline(unittest.TestCase):
    def loop(self, **fields):
        return "validator-loop " + json.dumps({"schema": timeline.LOOP_SCHEMA, **fields})

    def collected(self, folder):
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
        (logs / "validator-0.stderr.log").write_text("\n".join([
            self.loop(event="tx_shared", node_id="validator-0", entries=1, height=7, unix_ms=1030),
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

    def test_a_payment_is_followed_across_validators(self):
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
        self.assertEqual(row["hops"]["validator-0"]["sent"], None)
        # The same top-level fields as the 17 December timeline files.
        self.assertEqual(set(row), {"id", "phase", "height", "view", "receiver", "proposer", "target",
                                    "verified_forced", "wait_ms", "unix_ms", "interval_ms", "hops",
                                    "round_timings_ms"})

    def test_empty_rounds_are_the_idle_blocks_in_the_window(self):
        with tempfile.TemporaryDirectory() as folder:
            collected = self.collected(folder)
            rows = timeline.empty_rounds(collected, since_ms=2000)
            self.assertEqual(timeline.empty_rounds(collected, since_ms=6000), [])
        self.assertEqual([(row["height"], row["proposer"], row["wait_ms"]) for row in rows],
                         [(8, "validator-1", 300)])


if __name__ == "__main__":
    unittest.main()
