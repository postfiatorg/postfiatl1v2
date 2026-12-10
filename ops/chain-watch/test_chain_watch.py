import contextlib
import io
import json
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import chain_watch


class _MockRpcHandler(socketserver.StreamRequestHandler):
    def handle(self):
        line = self.rfile.readline()
        if not line:
            return
        req = json.loads(line.decode("utf-8"))
        self.server.requests.append(req)
        raw_reply = self.server.get_raw_reply()
        if raw_reply is not None:
            if callable(raw_reply):
                raw_reply(self.wfile)
            else:
                self.wfile.write(raw_reply)
                self.wfile.flush()
            return
        status = self.server.get_status()
        response = {"version": "postfiat-local-rpc-v1", "id": req.get("id"), "result": status}
        self.wfile.write((json.dumps(response) + "\n").encode("utf-8"))
        self.wfile.flush()


class _MockRpcServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, initial_status=None, raw_reply=None):
        self._lock = threading.Lock()
        self._status = dict(initial_status) if initial_status is not None else {}
        self._raw_reply = raw_reply
        self.requests = []
        super().__init__(("127.0.0.1", 0), _MockRpcHandler)
        self._thread = threading.Thread(
            target=self.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True
        )
        self._thread.start()

    @property
    def port(self):
        return self.server_address[1]

    def get_status(self):
        with self._lock:
            return dict(self._status)

    def get_raw_reply(self):
        with self._lock:
            return self._raw_reply

    def set_raw_reply(self, raw_reply):
        with self._lock:
            self._raw_reply = raw_reply

    def set_tip(self, height, tip_hash=None, state_root="root-0"):
        with self._lock:
            self._raw_reply = None
            self._status = {
                "block_height": height,
                "block_tip_hash": tip_hash if tip_hash is not None else f"tip-{height}",
                "state_root": state_root,
            }

    def stop(self):
        self.shutdown()
        self.server_close()
        self._thread.join(timeout=5)


class _Clock:
    def __init__(self, start=1_700_000_000.0):
        self.now = float(start)

    def __call__(self):
        return self.now

    def advance(self, seconds):
        self.now += seconds
        return self.now


class ChainWatchTests(unittest.TestCase):
    def setUp(self):
        self.tmpdir = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmpdir.cleanup)
        self.state_file = Path(self.tmpdir.name) / "state.json"
        self.servers = []

    def _start_servers(self, count=2, height=100):
        started = []
        for _ in range(count):
            srv = _MockRpcServer(
                {
                    "block_height": height,
                    "block_tip_hash": f"tip-{height}",
                    "state_root": f"root-{height}",
                }
            )
            self.servers.append(srv)
            self.addCleanup(self._safe_stop, srv)
            started.append(srv)
        return started

    def _start_raw_server(self, raw_reply):
        srv = _MockRpcServer(raw_reply=raw_reply)
        self.servers.append(srv)
        self.addCleanup(self._safe_stop, srv)
        return srv

    @staticmethod
    def _safe_stop(srv):
        try:
            srv.stop()
        except Exception:
            pass

    @staticmethod
    def _endpoints_arg(servers):
        return ",".join(f"validator-{idx}=127.0.0.1:{srv.port}" for idx, srv in enumerate(servers))

    def _run(self, argv, *, clock=None, environ=None):
        stdout = io.StringIO()
        stderr = io.StringIO()
        env = {} if environ is None else environ
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = chain_watch.main(argv, clock=clock, environ=env)
        return code, stdout.getvalue(), stderr.getvalue()

    def _base_args(self, servers, *extra):
        return [
            "--rpc-endpoints",
            self._endpoints_arg(servers),
            "--state-file",
            str(self.state_file),
            *extra,
        ]

    def _read_state(self):
        return json.loads(self.state_file.read_text(encoding="utf-8"))

    def test_01_advancing_blocks_update_height_since(self):
        servers = self._start_servers(count=2, height=10)
        clock = _Clock(1_000.0)

        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 10", out)
        state = self._read_state()
        self.assertEqual(state["height"], 10)
        self.assertEqual(state["height_since"], 1_000.0)

        for srv in servers:
            srv.set_tip(11)
        clock.advance(120.0)

        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 11", out)
        state = self._read_state()
        self.assertEqual(state["height"], 11)
        self.assertEqual(state["height_since"], 1_120.0)
        self.assertEqual(servers[0].requests[0]["method"], "status")

    def test_02_idle_for_one_heartbeat_is_ok(self):
        servers = self._start_servers(count=2, height=20)
        clock = _Clock(2_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.advance(300.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 20", out)
        state = self._read_state()
        self.assertEqual(state["height_since"], 2_000.0)
        self.assertEqual(state["bad_checks"], 0)

    def test_03_idle_for_two_heartbeats_fires_stall_alert_immediately(self):
        servers = self._start_servers(count=2, height=30)
        clock = _Clock(3_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.advance(600.0)

        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertIn("no new block for 600s (stuck at height 30, threshold 600s)", out)
        state = self._read_state()
        self.assertEqual(state["bad_checks"], 1)
        self.assertEqual(state["last_alert"], 3_600.0)
        self.assertEqual(state["height_since"], 3_000.0)

    def test_04_repeat_alert_cooldown(self):
        servers = self._start_servers(count=2, height=40)
        clock = _Clock(4_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.advance(600.0)
        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 1)

        # Still stalled 120s later: repeat suppressed.
        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("no new block for 720s", out)
        self.assertEqual(self._read_state()["last_alert"], 4_600.0)

        # Still stalled at +3600s from first alert: alert fires again.
        clock.advance(3_480.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertIn("no new block for 4200s", out)
        self.assertEqual(self._read_state()["last_alert"], 8_200.0)

    def test_17_new_problem_inside_cooldown_alerts(self):
        # Validator down twice: alert. The chain then stalls inside the cooldown
        # of that alert: the stall alerts on its first stalled check (#494).
        servers = self._start_servers(count=3, height=40)
        clock = _Clock(4_000.0)
        servers[2].stop()

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertNotIn("no new block", out)

        # Height has been 40 since t=4000; at t=4600 the stall threshold (600s)
        # is reached, 480s into the 3600s cooldown of the first alert.
        clock.advance(360.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertNotIn("no new block", out)
        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertIn("not answering: validator-2", out)
        self.assertIn("no new block for 600s", out)
        state = self._read_state()
        self.assertEqual(state["last_alert"], 4_600.0)
        self.assertEqual(state["alerted_kinds"], ["not-answering", "stall"])

        # Both kinds already alerted: the cooldown holds the repeat.
        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("no new block for 720s", out)

        # A healthy check clears the alerted kinds.
        servers[2] = self._start_servers(count=1, height=41)[0]
        for srv in servers[:2]:
            srv.set_tip(41)
        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("(recovered)", out)
        self.assertEqual(self._read_state()["alerted_kinds"], [])

    def test_18_old_state_without_alerted_kinds_keeps_cooldown(self):
        # A state file written before `alerted_kinds` existed: inside the
        # cooldown a new kind does not alert, as before.
        servers = self._start_servers(count=2, height=40)
        servers[1].stop()
        self.state_file.write_text(
            json.dumps(
                {
                    "bad_checks": 2,
                    "last_alert": 4_000.0,
                    "height": 40,
                    "height_since": 3_400.0,
                    "checked": 4_000.0,
                }
            ),
            encoding="utf-8",
        )
        clock = _Clock(4_120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("no new block for 720s", out)
        self.assertNotIn("alerted_kinds", self._read_state())

    def test_05_recovery_when_height_advances(self):
        servers = self._start_servers(count=2, height=50)
        clock = _Clock(5_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.advance(600.0)
        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 1)

        for srv in servers:
            srv.set_tip(51)
        clock.advance(120.0)

        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 51 (recovered)", out)
        state = self._read_state()
        self.assertEqual(state["bad_checks"], 0)
        self.assertEqual(state["last_alert"], 0)
        self.assertEqual(state["height"], 51)
        self.assertEqual(state["height_since"], 5_720.0)

    def test_06_upgrade_from_part1_state_without_height_since(self):
        servers = self._start_servers(count=2, height=60)
        self.state_file.write_text(
            json.dumps({"bad_checks": 0, "last_alert": 0, "height": 60, "checked": 1_000.0}),
            encoding="utf-8",
        )
        clock = _Clock(5_000.0)

        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 60", out)
        state = self._read_state()
        self.assertEqual(state["height"], 60)
        self.assertEqual(state["height_since"], 5_000.0)

    def test_07_heartbeat_seconds_zero_disables_stall_check(self):
        servers = self._start_servers(count=2, height=70)
        clock = _Clock(7_000.0)

        self.assertEqual(
            self._run(self._base_args(servers, "--heartbeat-seconds", "0"), clock=clock)[0],
            0,
        )
        clock.advance(10_000.0)
        code, out, _ = self._run(
            self._base_args(servers, "--heartbeat-seconds", "0"), clock=clock
        )
        self.assertEqual(code, 0)
        self.assertIn("ok: 2 validators at height 70", out)

    def test_08_all_validators_unreachable_preserves_height_and_height_since(self):
        servers = self._start_servers(count=2, height=80)
        clock = _Clock(8_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        for srv in servers:
            srv.stop()

        clock.advance(120.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertIn("not answering:", out)
        state = self._read_state()
        self.assertEqual(state["height"], 80)
        self.assertEqual(state["height_since"], 8_000.0)
        self.assertEqual(state["bad_checks"], 1)

        clock.advance(120.0)
        code, _, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        state = self._read_state()
        self.assertEqual(state["height"], 80)
        self.assertEqual(state["height_since"], 8_000.0)
        self.assertEqual(state["bad_checks"], 2)

        # When validators return still stuck at height 80 past the threshold, stall age was preserved.
        recovered_servers = self._start_servers(count=2, height=80)
        clock.now = 8_600.0
        code, out, _ = self._run(
            self._base_args(recovered_servers, "--repeat-alert-seconds", "0"),
            clock=clock,
        )
        self.assertEqual(code, 1)
        self.assertIn("no new block for 600s (stuck at height 80, threshold 600s)", out)

    def test_09_backward_clock_jump_clamps_height_since_and_last_alert(self):
        servers = self._start_servers(count=2, height=90)
        clock = _Clock(9_000.0)

        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)
        clock.now = 8_500.0  # clock jumped backwards

        code, out, _ = self._run(self._base_args(servers, "--json"), clock=clock)
        self.assertEqual(code, 0)
        payload = json.loads(out)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["stalled_seconds"], 0.0)
        self.assertEqual(payload["height_since"], 8_500.0)

        # Stall timing resumes from the clamped clock (8500 + 600 = 9100), not 9600.
        clock.advance(600.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertIn("no new block for 600s (stuck at height 90, threshold 600s)", out)
        self.assertEqual(self._read_state()["last_alert"], 9_100.0)

        # Backward clock jump during ongoing alert cooldown clamps last_alert so
        # cooldown is not prolonged by the backward jump.
        servers[1].stop()
        clock.now = 7_000.0
        code, _, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 0)
        self.assertEqual(self._read_state()["last_alert"], 7_000.0)

        # After 3600s from 7000 (at 10600), repeat alert fires cleanly.
        clock.advance(3_600.0)
        code, _, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertEqual(self._read_state()["last_alert"], 10_600.0)

    def test_10_part1_regressions_validator_down_and_tip_disagreement(self):
        # Validator down: 1st check exit 0, 2nd check exit 1.
        servers = self._start_servers(count=2, height=100)
        clock = _Clock(10_000.0)
        servers[1].stop()

        code1, out1, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code1, 0)
        self.assertIn("not answering: validator-1", out1)

        clock.advance(120.0)
        code2, out2, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code2, 1)
        self.assertIn("not answering: validator-1", out2)

        # Tip disagreement: 1st check exit 0, 2nd check exit 1.
        self.state_file.unlink()
        servers2 = self._start_servers(count=2, height=200)
        servers2[1].set_tip(201, tip_hash="tip-201")
        clock2 = _Clock(20_000.0)

        code1, out1, _ = self._run(self._base_args(servers2), clock=clock2)
        self.assertEqual(code1, 0)
        self.assertIn("validators disagree:", out1)

        clock2.advance(120.0)
        code2, out2, _ = self._run(self._base_args(servers2), clock=clock2)
        self.assertEqual(code2, 1)
        self.assertIn("validators disagree:", out2)

    def test_11_cli_validation_returns_exit_code_2(self):
        bad_cases = [
            ["--heartbeat-seconds", "-1"],
            ["--heartbeat-seconds", "nan"],
            ["--heartbeat-seconds", "inf"],
            ["--heartbeat-seconds", "1e308", "--stall-heartbeats", "2"],
            ["--stall-heartbeats", "0"],
            ["--stall-heartbeats", "nan"],
            ["--bad-checks", "0"],
            ["--repeat-alert-seconds", "-5"],
            ["--repeat-alert-seconds", "nan"],
            ["--state-file", ""],
            ["--state-file", "   "],
            ["--rpc-endpoints", ""],
            ["--rpc-endpoints", "127.0.0.1"],
            ["--rpc-endpoints", "127.0.0.1:notaport"],
            ["--rpc-endpoints", "127.0.0.1:+27650"],
            ["--rpc-endpoints", "127.0.0.1:27_650"],
            ["--rpc-endpoints", "127.0.0.1:70000"],
            ["--rpc-endpoints", "::1:27650"],
            ["--rpc-endpoints", "[::1]"],
            ["--rpc-endpoints", "=127.0.0.1:27650"],
            ["--rpc-endpoints", "val0=127.0.0.1:27650,"],
        ]
        for argv in bad_cases:
            with self.subTest(argv=argv):
                code, _, err = self._run(argv)
                self.assertEqual(code, 2)
                self.assertTrue(err.strip())

        # Invalid env vars return exit code 2.
        for bad_env in [
            {"CHAIN_WATCH_HEARTBEAT_SECONDS": "abc"},
            {"CHAIN_WATCH_HEARTBEAT_SECONDS": "nan"},
            {"CHAIN_WATCH_STALL_HEARTBEATS": "0"},
            {"CHAIN_WATCH_STATE": "   "},
        ]:
            with self.subTest(environ=bad_env):
                code, _, err = self._run([], environ=bad_env)
                self.assertEqual(code, 2)
                self.assertTrue(err.strip())

        # Subprocess verification: invalid CLI arg exits 2 and does not require pft_wallet.
        proc = subprocess.run(
            [sys.executable, str(Path(chain_watch.__file__)), "--heartbeat-seconds", "-1"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 2)

    def test_12_json_output_schema(self):
        servers = self._start_servers(count=2, height=120)
        clock = _Clock(12_000.0)

        code, out, _ = self._run(self._base_args(servers, "--json"), clock=clock)
        self.assertEqual(code, 0)
        payload = json.loads(out)
        expected_keys = {
            "ok",
            "alert",
            "recovered",
            "checked",
            "validators_total",
            "validators_up",
            "height",
            "height_since",
            "stalled_seconds",
            "stall_threshold_seconds",
            "bad_checks",
            "last_alert",
            "problems",
            "message",
        }
        self.assertEqual(set(payload.keys()), expected_keys)
        self.assertTrue(payload["ok"])
        self.assertFalse(payload["alert"])
        self.assertFalse(payload["recovered"])
        self.assertEqual(payload["validators_total"], 2)
        self.assertEqual(payload["validators_up"], 2)
        self.assertEqual(payload["height"], 120)
        self.assertEqual(payload["height_since"], 12_000.0)
        self.assertEqual(payload["stalled_seconds"], 0.0)
        self.assertEqual(payload["stall_threshold_seconds"], 600.0)
        self.assertEqual(payload["bad_checks"], 0)
        self.assertEqual(payload["last_alert"], 0)
        self.assertEqual(payload["problems"], [])

        # Verify stalled JSON output as well.
        clock.advance(600.0)
        code, out, _ = self._run(self._base_args(servers, "--json"), clock=clock)
        self.assertEqual(code, 1)
        stalled_payload = json.loads(out)
        self.assertFalse(stalled_payload["ok"])
        self.assertTrue(stalled_payload["alert"])
        self.assertEqual(stalled_payload["stalled_seconds"], 600.0)
        self.assertEqual(len(stalled_payload["problems"]), 1)

    def test_13_majority_height_and_monotonic_height_since(self):
        # Partial outage with only a lagging validator answering does NOT reset height_since.
        servers = self._start_servers(count=3, height=100)
        clock = _Clock(1_000.0)
        self.assertEqual(self._run(self._base_args(servers), clock=clock)[0], 0)

        servers[0].set_tip(95)
        servers[1].stop()
        servers[2].stop()
        clock.advance(300.0)

        code, out, _ = self._run(self._base_args(servers, "--json"), clock=clock)
        self.assertEqual(code, 0)
        payload = json.loads(out)
        self.assertEqual(payload["height"], 100)
        self.assertEqual(payload["height_since"], 1_000.0)
        self.assertEqual(payload["stalled_seconds"], 300.0)

        # Continuing stalled past 600s still fires stall alarm against height 100.
        clock.advance(300.0)
        code, out, _ = self._run(self._base_args(servers), clock=clock)
        self.assertEqual(code, 1)
        self.assertIn("no new block for 600s (stuck at height 100, threshold 600s)", out)

        # Genuine test-chain reset (all validators up and unanimous) resets height and height_since.
        self.state_file.unlink()
        reset_servers = self._start_servers(count=3, height=100)
        clock_reset = _Clock(5_000.0)
        self.assertEqual(self._run(self._base_args(reset_servers), clock=clock_reset)[0], 0)
        for srv in reset_servers:
            srv.set_tip(1)
        clock_reset.advance(700.0)
        code, out, _ = self._run(self._base_args(reset_servers, "--json"), clock=clock_reset)
        self.assertEqual(code, 0)
        payload = json.loads(out)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["height"], 1)
        self.assertEqual(payload["height_since"], 5_700.0)
        self.assertEqual(payload["stalled_seconds"], 0.0)

        # 5-vs-1 disagreement: strict majority height (100) wins over 1 outlier ahead (101).
        reads_5v1 = [
            (f"v{i}", {"block_height": 100, "block_tip_hash": "tip-100", "state_root": "r"}, None)
            for i in range(5)
        ] + [
            ("v5", {"block_height": 101, "block_tip_hash": "tip-101", "state_root": "r"}, None),
        ]
        prev = {"height": 100, "height_since": 1_000.0, "bad_checks": 0, "last_alert": 0}
        state, report, code = chain_watch.evaluate_check(reads_5v1, prev, now=1_600.0)
        self.assertEqual(code, 1)
        self.assertEqual(state["height"], 100)
        self.assertEqual(state["height_since"], 1_000.0)
        self.assertEqual(report["stalled_seconds"], 600.0)

        # 3-vs-3 tie: keeps prev_height (100) when present in observed heights.
        reads_3v3 = [
            (f"v{i}", {"block_height": 100, "block_tip_hash": "tip-100", "state_root": "r"}, None)
            for i in range(3)
        ] + [
            (f"v{i}", {"block_height": 101, "block_tip_hash": "tip-101", "state_root": "r"}, None)
            for i in range(3, 6)
        ]
        state, report, code = chain_watch.evaluate_check(reads_3v3, prev, now=1_600.0)
        self.assertEqual(code, 1)
        self.assertEqual(state["height"], 100)
        self.assertEqual(state["height_since"], 1_000.0)
        self.assertEqual(report["stalled_seconds"], 600.0)

        # 3-vs-3 tie with prev_height absent from observed heights falls back to max (101).
        prev_old = {"height": 99, "height_since": 1_000.0, "bad_checks": 0, "last_alert": 0}
        state, report, _ = chain_watch.evaluate_check(reads_3v3, prev_old, now=1_600.0)
        self.assertEqual(state["height"], 101)
        self.assertEqual(state["height_since"], 1_600.0)
        self.assertEqual(report["stalled_seconds"], 0.0)

        # Empty reads raises ValueError.
        with self.assertRaises(ValueError):
            chain_watch.evaluate_check([], {}, now=1_000.0)

    def test_14_ipv6_endpoint_parsing(self):
        parsed = chain_watch.parse_rpc_endpoints("val0=[::1]:27650,[::1]:27651")
        self.assertEqual(parsed, [("val0", "::1", 27650), ("[::1]:27651", "::1", 27651)])

        for bad in ["::1:27650", "[::1]", "[::1]:abc", "val0=::1:27650"]:
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    chain_watch.parse_rpc_endpoints(bad)

    def test_15_malformed_rpc_responses_and_monotonic_deadline(self):
        bad_payloads = [
            json.dumps({"result": {"block_height": "10", "block_tip_hash": "tip"}}) + "\n",
            json.dumps({"result": {"block_height": True, "block_tip_hash": "tip"}}) + "\n",
            json.dumps({"result": {"block_height": -1, "block_tip_hash": "tip"}}) + "\n",
            json.dumps({"result": {"block_height": 10, "block_tip_hash": {}}}) + "\n",
            json.dumps({"result": {"block_height": 10, "block_tip_hash": []}}) + "\n",
            json.dumps({"result": {"block_height": 10, "block_tip_hash": ""}}) + "\n",
            json.dumps({"ok": False, "result": {"block_height": 10, "block_tip_hash": "tip"}}) + "\n",
            json.dumps({"error": "internal error"}) + "\n",
            "x" * (chain_watch.MAX_RPC_RESPONSE_BYTES + 128) + "\n",
        ]
        for raw in bad_payloads:
            with self.subTest(raw=raw[:80]):
                srv = self._start_raw_server(raw.encode("utf-8"))
                name, status, err = chain_watch.read_rpc_endpoint(("v0", "127.0.0.1", srv.port))
                self.assertEqual(name, "v0")
                self.assertIsNone(status)
                self.assertTrue(err)

        # Drip-feed response slower than total monotonic read_timeout must time out cleanly.
        def slow_drip(wfile):
            for _ in range(20):
                try:
                    wfile.write(b"{")
                    wfile.flush()
                except OSError:
                    return
                time.sleep(0.05)

        slow_srv = self._start_raw_server(slow_drip)
        started = time.monotonic()
        _, status, err = chain_watch.read_rpc_endpoint(
            ("slow", "127.0.0.1", slow_srv.port),
            connect_timeout=1.0,
            read_timeout=0.15,
        )
        elapsed = time.monotonic() - started
        self.assertIsNone(status)
        self.assertTrue(err)
        self.assertLess(elapsed, 0.8)

    def test_16_unwritable_state_file_returns_exit_code_2(self):
        servers = self._start_servers(count=2, height=160)
        clock = _Clock(16_000.0)

        # State path pointing to an existing directory triggers OSError -> exit 2.
        dir_as_state = Path(self.tmpdir.name) / "state_dir"
        dir_as_state.mkdir()
        code, _, err = self._run(
            [
                "--rpc-endpoints",
                self._endpoints_arg(servers),
                "--state-file",
                str(dir_as_state),
            ],
            clock=clock,
        )
        self.assertEqual(code, 2)
        self.assertIn("Error: chain watch state:", err)

        # State path beneath a regular file cannot create parent dir -> exit 2.
        blocker = Path(self.tmpdir.name) / "not_a_dir"
        blocker.write_text("x", encoding="utf-8")
        code, _, err = self._run(
            [
                "--rpc-endpoints",
                self._endpoints_arg(servers),
                "--state-file",
                str(blocker / "state.json"),
            ],
            clock=clock,
        )
        self.assertEqual(code, 2)
        self.assertIn("Error: chain watch state:", err)

    def test_corrupt_state_file_and_env_overrides(self):
        servers = self._start_servers(count=2, height=130)
        self.state_file.write_text("{corrupt json", encoding="utf-8")
        clock = _Clock(13_000.0)
        env = {
            "CHAIN_WATCH_HEARTBEAT_SECONDS": "60",
            "CHAIN_WATCH_STALL_HEARTBEATS": "3",
            "CHAIN_WATCH_STATE": str(self.state_file),
        }

        code, out, _ = self._run(
            ["--rpc-endpoints", self._endpoints_arg(servers), "--json"],
            clock=clock,
            environ=env,
        )
        self.assertEqual(code, 0)
        payload = json.loads(out)
        self.assertEqual(payload["stall_threshold_seconds"], 180.0)

        clock.advance(180.0)
        code, _, _ = self._run(
            ["--rpc-endpoints", self._endpoints_arg(servers)],
            clock=clock,
            environ=env,
        )
        self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
