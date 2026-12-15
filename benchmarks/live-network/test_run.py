"""Offline checks for the live-network reader. No live endpoints or keys required."""

import argparse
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
EVENTS = (HERE / "events.sample.jsonl").read_bytes().splitlines()


def node(i):
    return {"ssh": f"example-{i}", "port": 1000 + i, "data_dir": "/sample data"}


def status(i):
    return {"node_id": chr(97 + i), "validator_count": 6, "genesis_hash": "e" * 96, "build_git_revision": "a" * 8,
            "block_height": 20 if i == 0 else 21, "block_tip_hash": "b" * 96,
            "state_root": "c" * 96}


class ReaderTests(unittest.TestCase):
    def setUp(self):
        self.args = argparse.Namespace(identity=None, commit="a" * 9, since=1000,
                                       release="test", profile="example")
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
        row = rows["l1.consensus.round_empty.live6"]
        self.assertEqual(row["summary"], {"sample_count": 2, "p50_ms": 3000})
        stats = row["metrics"]
        self.assertEqual(stats["p90_ms"], 3400)
        self.assertTrue(stats["meets_target"])
        self.assertEqual(stats["round_ms"], dict(count=4, p50=3650, p90=4500, p99=4500, max=4500))
        self.assertEqual(stats["local_apply_ms"]["p50"], 20)
        self.assertEqual(stats["interval_ms"]["count"], 2)
        self.assertEqual(stats["interval_ms"]["p50"], 32500)
        self.assertEqual(stats["unknown_blocks"], 1)
        self.assertEqual(stats["nonempty_blocks"], 1)
        self.assertEqual((stats["view_changes"], stats["timeout_views"]), (1, 1))
        growth = rows[None]["metrics"]
        self.assertEqual(growth["p50_bytes"], 1150)
        self.assertEqual(growth["p95_bytes"], 1400)
        self.assertEqual(growth["bytes_per_day"], round(1175 * 4 * 86400000 / 194000))

    def test_status_and_replicas(self):
        self.config["replicas"] = [node(6), node(7)]
        self.statuses[6].update(block_height=19, replica_ready=True, replica_lag_blocks=2)
        self.statuses[7].update(block_height=20, replica_ready=True, replica_lag_blocks=1)
        rows = self.collect()
        health = rows["l1.live.validators"]["metrics"]
        self.assertEqual((health["online_pct"], health["height_skew_blocks"]), (100, 1))
        self.assertEqual(health["common_height"], 20)
        self.assertTrue(health["agree"])
        self.assertEqual(rows["l1.replica.lag_blocks"]["metrics"]["replica_lag_blocks"], 2)
        self.root = "d" * 96
        health = self.collect()["l1.live.validators"]["metrics"]
        self.assertFalse(health["agree"])
        self.assertFalse(health["state_root_match"])
        self.assertTrue(health["block_id_match"])

    def test_incomplete_and_failed_reads(self):
        self.statuses[5] = None
        self.logs[1] = b"invalid"
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
            self.assertEqual(rows["l1.live.validators"]["summary"]["success_rate"], 5 / 6)
            self.assertEqual(rows["l1.consensus.round_empty.live6"]["metrics"]["unreadable_logs"], [1, 5])
            self.statuses = [None] * 6
            self.logs.clear()
            rows = self.collect()
            self.assertEqual(list(rows), ["l1.live.validators"])
            self.assertIsNone(rows["l1.live.validators"]["metrics"]["agree"])

    def test_25_validators_never_score_as_six(self):
        self.config["validators"] = [node(i) for i in range(25)]
        with self.assertRaises(ValueError):
            self.collect()
        for row in self.statuses:
            row["validator_count"] = 25
        rows = self.collect()
        self.assertEqual(rows["l1.live.validators"]["metrics"]["validators_up"], 25)
        self.assertNotIn("l1.consensus.round_empty.live6", rows)
        self.assertEqual(rows[None]["metrics"]["round_ms"]["count"], 4)

    def test_cli_json_lines_and_sanitized_samples(self):
        argv = ["run", "--inventory", "-", "--since", "1970-01-01T00:00:01Z",
                "--release", "test", "--commit", self.args.commit, "--profile", "example"]
        output = io.StringIO()
        with patch("sys.argv", argv), patch("sys.stdin", io.StringIO(json.dumps(self.config))), \
                patch("subprocess.run", self.fake_run), patch("time.time_ns", return_value=200000000000), \
                contextlib.redirect_stdout(output):
            READER["main"]()
        rows = [json.loads(line) for line in output.getvalue().splitlines()]
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[1]["measured_at"], "1970-01-01T00:03:20.000Z")
        self.assertNotIn("example-", output.getvalue())
        self.assertNotIn("node_id", output.getvalue())

    def test_partial_replica_and_wrong_log(self):
        self.config["replicas"] = [node(6), node(7)]
        self.statuses[6].update(replica_ready=False, replica_lag_blocks=5)
        self.statuses[7].update(replica_ready=False, replica_lag_blocks=None)
        self.logs[0] = self.logs[1]
        with contextlib.redirect_stderr(io.StringIO()):
            rows = self.collect()
        lag = rows["l1.replica.lag_blocks"]["metrics"]
        self.assertFalse(lag["replica_ready"])
        self.assertIsNone(lag["meets_target"])
        self.assertEqual(lag["replica_lag_blocks"], 5)
        self.assertIsNone(rows["l1.consensus.round_empty.live6"]["metrics"]["meets_target"])

    def test_conflicting_heights_and_no_empty_blocks(self):
        block = dict(event="block", height=5, transactions=1, round_ms=2500,
                     local_apply_ms=11, unix_ms=1000)
        benchmark, summary, metrics, _ = READER["timing"]([block, block], 6, [])
        self.assertIsNone(benchmark)
        self.assertEqual(summary, {"sample_count": 1})
        self.assertNotIn("meets_target", metrics)
        with self.assertRaises(ValueError):
            READER["timing"]([block, dict(block, round_ms=5000)], 6, [])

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
