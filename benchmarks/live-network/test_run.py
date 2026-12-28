"""Offline checks for the live-network reader. No live endpoints or keys required."""

import contextlib
import io
import json
from pathlib import Path
import runpy
import shlex
import subprocess
import unittest
from unittest.mock import patch

HERE = Path(__file__).parent
READER = runpy.run_path(str(HERE / "run"))
LAG_FIELD = READER["LAG_FIELD"]
EVENTS = (HERE / "events.sample.jsonl").read_bytes().splitlines()


def node(i):
    return {"ssh": f"example-{i}", "port": 1000 + i, "data_dir": "/sample data"}


def status(i):
    return {"node_id": chr(97 + i), "validator_count": 6, "genesis_hash": "e" * 96, "build_git_revision": "a" * 8,
            "block_height": 20 if i == 0 else 21, "block_tip_hash": "b" * 96,
            "state_root": "c" * 96}


class ReaderTests(unittest.TestCase):
    def setUp(self):
        self.argv = ["--inventory", "-", "--since", "1970-01-01T00:00:01Z",
                     "--release", "test", "--commit", "a" * 9]
        self.args = READER["argument_parser"]().parse_args(self.argv)
        self.args.since = 1000
        self.config = {"validators": [node(i) for i in range(6)]}
        self.statuses = [status(i) for i in range(25)]
        self.root = "c" * 96
        self.logs = {0: b"\n".join(line for line in EVENTS if json.loads(line)["node_id"] == "a"),
                     1: b"\n".join(line for line in EVENTS if json.loads(line)["node_id"] == "b")}

    def fake_run(self, args, **kwargs):
        self.assertEqual(args[0], "ssh")
        self.assertEqual(kwargs["stdin"], subprocess.DEVNULL)
        index = int(args[-2].split("-")[-1])
        command = shlex.split(args[-1])
        if command[0] == "grep":
            self.assertEqual(command[-1], "/sample data/validator-loop/events.jsonl")
            if index not in self.logs:
                raise subprocess.CalledProcessError(1, args)
            return subprocess.CompletedProcess(args, 0, self.logs[index])
        if command[0] == "python3":
            self.assertEqual(command[1:4], ["-B", "/tools/scripts/block-byte-account", "/sample data"])
            height = int(command[-2])
            result = {"height": height, "record_bytes": height * 100}
        else:
            self.assertEqual(command[0], "printf")
            self.assertEqual(command[-1], f"telnet://127.0.0.1:{1000 + index}")
            request = json.loads(command[2])
            self.assertIn(request["method"], ("status", "blocks"))
            if request["method"] == "status":
                body = self.statuses[index]
                if body is None:
                    raise subprocess.TimeoutExpired(args, 30)
            else:
                self.assertEqual(request["params"], {"from_height": 20, "limit": 1})
                body = [{"header": {"height": 20, "block_hash": "b" * 96, "state_root": self.root}}]
            result = {"id": request["id"], "version": request["version"], "ok": True, "result": body}
        return subprocess.CompletedProcess(args, 0, json.dumps(result).encode())

    def collect(self):
        with patch("subprocess.run", self.fake_run), patch("time.time_ns", return_value=200000000000):
            rows = READER["collect"](self.config, self.args)
        self.assertNotIn("example-", json.dumps(rows))
        self.assertNotIn("node_id", json.dumps(rows))
        return {row["benchmark_id"]: row for row in rows}

    def test_rounds_intervals_and_growth(self):
        self.config["validators"][0]["block_byte_account"] = "/tools/scripts/block-byte-account"
        rows = self.collect()
        row = rows["empty-round-time"]
        self.assertEqual(row["summary"], {"sample_count": 2, "p50_ms": 3000})
        stats = row["metrics"]
        self.assertEqual(stats["p90_ms"], 3400)
        self.assertNotIn("meets_target", stats)
        self.assertEqual(stats["round_ms"], dict(count=4, p50=3650, p90=4500, p99=4500, max=4500))
        self.assertEqual(stats["local_apply_ms"]["p50"], 20)
        self.assertEqual(stats["interval_ms"]["count"], 2)
        self.assertEqual(stats["interval_ms"]["p50"], 32500)
        self.assertEqual(stats["unknown_blocks"], 1)
        self.assertEqual(stats["nonempty_blocks"], 1)
        self.assertEqual((stats["view_changes"], stats["timeout_views"]), (1, 1))
        self.assertEqual((stats["view_change_events"], stats["timeout_votes"]), (2, 1))
        growth = rows[None]["metrics"]
        self.assertEqual(growth["p50_bytes"], 1150)
        self.assertEqual(growth["p95_bytes"], 1400)
        self.assertEqual(growth["bytes_per_day"], round(1175 * 4 * 86400000 / 194000))

    def test_fractional_local_apply_ms(self):
        event = json.loads(EVENTS[1])
        event["round_timings_ms"]["local_apply_ms"] = 12.375
        self.logs[0] = json.dumps(event).encode()
        stats = self.collect()["empty-round-time"]["metrics"]
        self.assertEqual(stats["unreadable_logs"], [])
        self.assertEqual(stats["samples"][0]["local_apply_ms"], 12.375)
        self.assertEqual(stats["local_apply_ms"]["p50"], 25)
        for invalid in (-0.1, True, "12", None, float("inf"), float("nan")):
            with self.subTest(value=invalid), contextlib.redirect_stderr(io.StringIO()):
                event["round_timings_ms"]["local_apply_ms"] = invalid
                self.logs[0] = json.dumps(event).encode()
                stats = self.collect()["empty-round-time"]["metrics"]
                self.assertEqual(stats["unreadable_logs"], [0])

    def test_empty_round_minimum_sample_count(self):
        self.args.round_targets_ms = READER["round_targets"]("3000,3500")
        blocks = [dict(event="block", height=h, transactions=0, round_ms=3000,
                       local_apply_ms=1.5, unix_ms=1000 * h) for h in range(100)]
        self.assertIsNone(READER["timing"](blocks[:-1], [], self.args)[2]["meets_target"])
        self.assertTrue(READER["timing"](blocks, [], self.args)[2]["meets_target"])
        self.assertIsNone(READER["timing"](blocks, [0], self.args)[2]["meets_target"])
        for block in blocks[:11]:
            block["round_ms"] = 3501
        self.assertFalse(READER["timing"](blocks, [], self.args)[2]["meets_target"])

    def test_status_and_replicas(self):
        self.statuses[0]["clock_warning"] = "clock behind tip"
        self.config["replicas"] = [node(6), node(7)]
        self.statuses[6].update({"block_height": 19, "replica_ready": True, LAG_FIELD: 2})
        self.statuses[7].update({"block_height": 20, "replica_ready": True, LAG_FIELD: 1})
        rows = self.collect()
        for row in rows.values():
            self.assertEqual(row["topology_profile"], "six-validators")
            self.assertTrue({"targets", "targets_ms", "meets_target"}.isdisjoint(row["metrics"]))
        health = rows["validators-online"]["metrics"]
        self.assertEqual((health["online_pct"], health["height_skew_blocks"]), (100, 1))
        self.assertEqual(health["common_height"], 20)
        self.assertTrue(health["agree"])
        self.assertTrue(health["samples"][0]["clock_warning"])
        self.assertFalse(health["samples"][1]["clock_warning"])
        self.assertEqual(rows["replica-lag"]["metrics"][LAG_FIELD], 2)
        self.args.max_height_skew = 0
        self.args.max_replica_lag = 1
        rows = self.collect()
        self.assertFalse(rows["replica-lag"]["metrics"]["meets_target"])
        self.assertFalse(rows["validators-online"]["metrics"]["meets_target"])
        self.assertEqual(rows["validators-online"]["metrics"]["targets"], {"height_skew_blocks_max": 0})
        self.root = "d" * 96
        health = self.collect()["validators-online"]["metrics"]
        self.assertFalse(health["agree"])
        self.assertFalse(health["state_root_match"])
        self.assertTrue(health["block_id_match"])

    def test_incomplete_and_failed_reads(self):
        self.args.min_validators_up = 6
        self.statuses[5] = None
        self.logs[1] = b"invalid"
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
            self.assertFalse(rows["validators-online"]["metrics"]["meets_target"])
            self.assertEqual(rows["validators-online"]["summary"]["success_rate"], 5 / 6)
            self.assertEqual(rows["empty-round-time"]["metrics"]["unreadable_logs"], [1, 5])
            self.statuses = [None] * 6
            self.logs.clear()
            rows = self.collect()
            self.assertEqual(list(rows), ["validators-online"])
            self.assertIsNone(rows["validators-online"]["metrics"]["agree"])

    def test_keep_alive_rpc_timeout_requires_a_complete_reply(self):
        body = {"version": READER["RPC_VERSION"], "id": "benchmark", "ok": True, "result": status(0)}
        line = json.dumps(body).encode() + b"\n"
        with patch("subprocess.run", side_effect=subprocess.CalledProcessError(28, [], output=line)):
            self.assertEqual(READER["rpc"](node(0), None), status(0))
        for code, output in [(28, line[:-1]), (28, b""), (28, None), (255, line)]:
            with self.subTest(code=code, output=output), patch(
                "subprocess.run", side_effect=subprocess.CalledProcessError(code, [], output=output)
            ):
                with self.assertRaises(subprocess.CalledProcessError):
                    READER["rpc"](node(0), None)
        for invalid in [b"{\n", line + line, line.replace(b"benchmark", b"other")]:
            with patch("subprocess.run", side_effect=subprocess.CalledProcessError(28, [], output=invalid)):
                with self.assertRaises(ValueError):
                    READER["rpc"](node(0), None)

    def test_25_validators_use_their_own_profile(self):
        self.config["validators"] = [node(i) for i in range(25)]
        with self.assertRaises(ValueError):
            self.collect()
        for row in self.statuses:
            row["validator_count"] = 25
        rows = self.collect()
        self.assertEqual(rows["validators-online"]["metrics"]["validators_up"], 25)
        self.assertEqual(rows["empty-round-time"]["topology_profile"], "25-validators")
        self.assertNotIn("meets_target", rows["empty-round-time"]["metrics"])
        self.assertEqual(rows["empty-round-time"]["metrics"]["round_ms"]["count"], 4)

    def test_cli_json_lines_and_sanitized_samples(self):
        self.config["replicas"] = [node(6)]
        self.statuses[6].update({"replica_ready": True, LAG_FIELD: 1})
        argv = ["run", *self.argv, "--profile", "example", "--validators-id", "health",
                "--rounds-id", "time", "--replica-lag-id", "delay", "--round-targets-ms", "3100,3700",
                "--min-validators-up", "6", "--max-height-skew", "1", "--max-replica-lag", "1"]
        output = io.StringIO()
        with patch("sys.argv", argv), patch("sys.stdin", io.StringIO(json.dumps(self.config))), \
                patch("subprocess.run", self.fake_run), patch("time.time_ns", return_value=200000000000), \
                contextlib.redirect_stdout(output):
            READER["main"]()
        rows = [json.loads(line) for line in output.getvalue().splitlines()]
        self.assertEqual([row["benchmark_id"] for row in rows], ["delay", "health", "time"])
        self.assertTrue(all(row["topology_profile"] == "example" for row in rows))
        lag, health, rounds = (row["metrics"] for row in rows)
        self.assertTrue(lag["meets_target"])
        self.assertTrue(health["meets_target"])
        self.assertEqual(health["targets"], {"validators_up_min": 6, "height_skew_blocks_max": 1})
        self.assertEqual(rounds["targets_ms"], {"p50_ms": 3100, "p90_ms": 3700})
        self.assertIsNone(rounds["meets_target"])
        self.assertEqual(rows[1]["measured_at"], "1970-01-01T00:03:20.000Z")
        self.assertNotIn("example-", output.getvalue())
        self.assertNotIn("node_id", output.getvalue())

    def test_partial_replica_and_wrong_log(self):
        self.config["replicas"] = [node(6), node(7)]
        self.statuses[6].update({"replica_ready": False, LAG_FIELD: 5})
        self.statuses[7].update({"replica_ready": False, LAG_FIELD: None})
        self.args.max_replica_lag = 3
        self.args.round_targets_ms = READER["round_targets"]("3100,3700")
        self.logs[0] = self.logs[1]
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
        lag = rows["replica-lag"]["metrics"]
        self.assertFalse(lag["replica_ready"])
        self.assertIsNone(lag["meets_target"])
        self.assertEqual(lag[LAG_FIELD], 5)
        self.assertIsNone(rows["empty-round-time"]["metrics"]["meets_target"])

    def test_unready_replica_set_still_reports_replica_lag(self):
        self.config["replicas"] = [node(6)]
        self.statuses[6].update({"node_role": "rpc_follower", "replica_ready": False, LAG_FIELD: None})
        self.args.max_replica_lag = 5
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
        self.assertEqual(rows["replica-lag"]["summary"], {"sample_count": 0})
        lag = rows["replica-lag"]["metrics"]
        self.assertEqual(lag["replica_count"], 1)
        self.assertIs(lag["replica_ready"], False)
        self.assertIsNone(lag[LAG_FIELD])
        self.assertEqual(lag["targets"], {f"{LAG_FIELD}_max": 5})
        self.assertIsNone(lag["meets_target"])
        self.assertEqual(lag["samples"], [])

    def test_down_replica_still_reports_replica_lag(self):
        self.config["replicas"] = [node(6)]
        self.statuses[6] = None
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
        self.assertEqual(rows["replica-lag"]["summary"], {"sample_count": 0})
        lag = rows["replica-lag"]["metrics"]
        self.assertEqual((lag["replica_count"], lag["replica_ready"], lag[LAG_FIELD]), (1, False, None))
        self.assertTrue({"targets", "meets_target"}.isdisjoint(lag))

    def test_conflicting_heights_and_no_empty_blocks(self):
        block = dict(event="block", height=5, transactions=1, round_ms=2500,
                     local_apply_ms=11, unix_ms=1000)
        benchmark, summary, metrics, _ = READER["timing"]([block, block], [], self.args)
        self.assertIsNone(benchmark)
        self.assertEqual(summary, {"sample_count": 1})
        self.assertNotIn("meets_target", metrics)
        with self.assertRaises(ValueError):
            READER["timing"]([block, dict(block, round_ms=5000)], [], self.args)

    def test_duplicate_and_mixed_inputs(self):
        self.statuses[1]["node_id"] = "a"
        with self.assertRaises(ValueError):
            self.collect()
        self.statuses[1] = status(1)
        self.statuses[1]["genesis_hash"] = "f" * 96
        with self.assertRaises(ValueError):
            self.collect()


if __name__ == "__main__":
    unittest.main()
