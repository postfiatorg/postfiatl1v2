"""Clock skew in testnet-monitor-snapshot compares clocks, not the RPC doctor's read time.

The RPC doctor reads the endpoints one after another, so a later endpoint's
`metrics.observed_unix_ms` is taken later even when every validator shares one
clock. The doctor records when it sent each request (`requested_unix_ms`) and how
long it took (`latency_ms`); the monitor compares each node's clock with the
middle of its own request and reports the spread of those offsets.
"""
from __future__ import annotations

import argparse
import json
import runpy
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).resolve().parents[2] / "scripts" / "testnet-monitor-snapshot"


class MonitorClockSkewTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.module = runpy.run_path(str(SCRIPT))

    def args(self) -> argparse.Namespace:
        return argparse.Namespace(
            critical_height_lag=1,
            warn_height_lag=0,
            warn_rpc_p95_ms=1000.0,
            critical_rpc_p95_ms=5000.0,
            warn_mempool_pending=100,
            critical_mempool_pending=1000,
            warn_recent_rejected_receipts=0,
            warn_clock_skew_ms=1000,
            critical_clock_skew_ms=5000,
            warn_certificate_participation_ppm=800000,
            warn_disk_available_ppm=150000,
            critical_disk_available_ppm=50000,
            warn_proof_verify_ms=5000.0,
            critical_proof_verify_ms=15000.0,
            critical_proof_metric_stale_ms=300000,
            warn_rpc_active_connection_ppm=750000,
            critical_rpc_active_connection_ppm=950000,
            include_account_tx_history=False,
            account_tx_history_require_row=False,
        )

    def endpoint(
        self, root: Path, label: str, read: tuple[int, int] | None, with_request_time: bool
    ) -> dict:
        """One doctor endpoint entry; `read` is (request sent at, node clock in the answer)."""
        methods = []
        if read is not None:
            requested, observed = read
            path = root / f"{label}-metrics.json"
            path.write_text(
                json.dumps({"result": {"observed_unix_ms": observed}}), encoding="utf-8"
            )
            call = {"method": "metrics", "ok": True, "latency_ms": 10.0, "response_file": path.name}
            if with_request_time:
                call["requested_unix_ms"] = requested
            methods.append(call)
        return {
            "summary": {"label": label, "ok": True, "block_height": 7, "validator_count": 6},
            "methods": methods,
        }

    def check(self, *reads: tuple[int, int] | None, with_request_time: bool = True) -> dict:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.module["endpoint_monitor"].__globals__["ROOT"] = root
            monitors = [
                self.module["endpoint_monitor"](
                    self.endpoint(root, f"validator-{index}", read, with_request_time)
                )
                for index, read in enumerate(reads)
            ]
        return self.module["monitor_checks"](
            monitors,
            {
                "doctor_ok": True,
                "checks": {"chain_consistent": True, "registry_root_consistent": True},
            },
            {"passed": None, "endpoints": []},
            self.args(),
        )

    def test_six_validators_on_one_clock_read_in_turn_have_no_skew(self) -> None:
        # One clock, endpoints read 715 ms apart (as the doctor did on a local
        # six-validator network); each node answers 5 ms after the request is sent.
        report = self.check(*[(1000 + 715 * index, 1005 + 715 * index) for index in range(6)])
        self.assertNotIn("validator_clock_skew_warn", report["warnings"])
        self.assertNotIn("validator_clock_skew_critical", report["criticals"])
        self.assertEqual(report["validator_clock_skew_ms"], 0)

    def test_clock_six_seconds_ahead_is_critical_when_read_time_hides_it(self) -> None:
        # validator-0 is 6,000 ms ahead and read first; validator-1 is right and read
        # 6,000 ms later, so both answers carry the same observed_unix_ms.
        report = self.check((1000, 7005), (7000, 7005))
        self.assertEqual(report["validator_clock_skew_ms"], 6000)
        self.assertIn("validator_clock_skew_critical", report["criticals"])

    def test_endpoint_without_metrics_does_not_bring_back_read_time(self) -> None:
        # validator-2 gave no metrics answer; the other five are one clock read in turn.
        reads = [(1000 + 715 * index, 1005 + 715 * index) for index in range(6)]
        reads[2] = None
        report = self.check(*reads)
        self.assertNotIn("validator_clock_skew_warn", report["warnings"])
        self.assertNotIn("validator_clock_skew_critical", report["criticals"])
        self.assertEqual(report["validator_clock_skew_ms"], 0)

    def test_guard_reports_without_request_times_keep_comparing_clocks_as_read(self) -> None:
        # Guard, passes on the base by design: an older doctor report has no
        # requested_unix_ms, and the skew stays the spread of observed_unix_ms.
        report = self.check((1000, 1005), (1100, 7105), with_request_time=False)
        self.assertEqual(report["validator_clock_skew_ms"], 6100)
        self.assertIn("validator_clock_skew_critical", report["criticals"])


if __name__ == "__main__":
    unittest.main()
