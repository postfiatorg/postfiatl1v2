from __future__ import annotations

import argparse
import json
import os
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest import mock


SCRIPT = Path(__file__).resolve().parents[2] / "scripts" / "testnet-monitor-snapshot"


class MonitorSnapshotTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.module = runpy.run_path(str(SCRIPT))

    def args(self, **overrides: object) -> argparse.Namespace:
        values = {
            "critical_height_lag": 1,
            "warn_height_lag": 0,
            "warn_rpc_p95_ms": 1000.0,
            "critical_rpc_p95_ms": 5000.0,
            "warn_mempool_pending": 100,
            "critical_mempool_pending": 1000,
            "warn_recent_rejected_receipts": 0,
            "warn_clock_skew_ms": 1000,
            "critical_clock_skew_ms": 5000,
            "warn_certificate_participation_ppm": 800000,
            "warn_disk_available_ppm": 150000,
            "critical_disk_available_ppm": 50000,
            "warn_proof_verify_ms": 5000.0,
            "critical_proof_verify_ms": 15000.0,
            "critical_proof_metric_stale_ms": 300000,
            "warn_rpc_active_connection_ppm": 750000,
            "critical_rpc_active_connection_ppm": 950000,
            "include_account_tx_history": False,
            "account_tx_history_require_row": False,
        }
        values.update(overrides)
        return argparse.Namespace(**values)

    def monitor(self, **overrides: object) -> dict[str, object]:
        monitor: dict[str, object] = {
            "ok": True,
            "block_height": 10,
            "validator_count": 1,
            "rpc_latency": {"p95_ms": 10.0},
            "write_posture": "read_only",
            "observed_unix_ms": 1000,
            "consensus": {
                "recent_certificate_window_blocks": 10,
                "local_recent_certificate_participation_ppm": 1_000_000,
            },
            "mempool": {"pending_count": 0},
            "recent_receipts": {
                "sample_count": 1,
                "accepted_count": 1,
                "rejected_count": 0,
                "unknown_count": 0,
            },
            "account_tx_index": {"effective_usable": True, "disk_usable": True},
            "account_canary": {"enabled": False},
            "storage": {
                "filesystem_total_bytes": 1_000_000,
                "filesystem_available_bytes": 500_000,
                "filesystem_available_ppm": 500_000,
            },
            "proofs": {
                "last_verify_micros": 1000,
                "last_observed_unix_ms": 1000,
            },
            "rpc": {
                "active_connections": 1,
                "active_connection_limit": 64,
                "active_connection_utilization_ppm": 15625,
                "peak_active_connections": 1,
                "accepted_connection_count": 10,
            },
        }
        monitor.update(overrides)
        return monitor

    def checks(self, monitor: dict[str, object], **args: object) -> dict[str, object]:
        return self.module["monitor_checks"](
            [monitor],
            {
                "doctor_ok": True,
                "checks": {"chain_consistent": True, "registry_root_consistent": True},
            },
            {"passed": None, "endpoints": []},
            self.args(**args),
        )

    def test_operational_thresholds_fail_closed(self) -> None:
        self.assertEqual(self.checks(self.monitor())["status"], "ok")
        self.assertIn(
            "rpc_latency_p95_critical",
            self.checks(self.monitor(rpc_latency={"p95_ms": 5001.0}))["criticals"],
        )
        self.assertIn(
            "mempool_pending_critical",
            self.checks(self.monitor(mempool={"pending_count": 1001}))["criticals"],
        )
        self.assertIn(
            "disk_available_critical",
            self.checks(
                self.monitor(
                    storage={
                        "filesystem_total_bytes": 1_000_000,
                        "filesystem_available_bytes": 49_999,
                        "filesystem_available_ppm": 49_999,
                    }
                )
            )["criticals"],
        )
        self.assertIn(
            "proof_verify_latency_critical",
            self.checks(
                self.monitor(
                    proofs={
                        "last_verify_micros": 15_000_001,
                        "last_observed_unix_ms": 1000,
                    }
                )
            )["criticals"],
        )
        self.assertIn(
            "rpc_active_connections_critical",
            self.checks(
                self.monitor(
                    rpc={
                        "active_connections": 64,
                        "active_connection_limit": 64,
                        "active_connection_utilization_ppm": 1_000_000,
                        "peak_active_connections": 64,
                        "accepted_connection_count": 100,
                    }
                )
            )["criticals"],
        )
        self.assertIn(
            "recent_rejected_receipts_warn",
            self.checks(
                self.monitor(
                    recent_receipts={
                        "sample_count": 1,
                        "accepted_count": 0,
                        "rejected_count": 1,
                        "unknown_count": 0,
                    }
                )
            )["warnings"],
        )
        self.assertIn(
            "recent_receipt_semantics_unknown",
            self.checks(
                self.monitor(
                    recent_receipts={
                        "sample_count": 1,
                        "accepted_count": 0,
                        "rejected_count": 0,
                        "unknown_count": 1,
                    }
                )
            )["criticals"],
        )
        self.assertIn(
            "local_certificate_participation_warn",
            self.checks(
                self.monitor(
                    consensus={
                        "recent_certificate_window_blocks": 10,
                        "local_recent_certificate_participation_ppm": 799999,
                    }
                )
            )["warnings"],
        )
        clock_report = self.module["monitor_checks"](
            [self.monitor(observed_unix_ms=1000), self.monitor(observed_unix_ms=6001)],
            {
                "doctor_ok": True,
                "checks": {"chain_consistent": True, "registry_root_consistent": True},
            },
            {"passed": None, "endpoints": []},
            self.args(),
        )
        self.assertIn("validator_clock_skew_critical", clock_report["criticals"])

    def run_main_until_network(self, *argv: str) -> list[list[str]]:
        """Run main() with `run_local` mocked; it launches the RPC doctor, the
        first network call, so a recorded command means validation passed."""
        calls: list[list[str]] = []

        class NetworkStepReached(Exception):
            pass

        def fake_run_local(command: list[str]) -> None:
            calls.append(command)
            raise NetworkStepReached

        with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(
            self.module["main"].__globals__, {"run_local": fake_run_local}
        ):
            try:
                self.module["main"]([*argv, "--log-dir", str(Path(tmp) / "logs")])
            except NetworkStepReached:
                pass
        return calls

    def test_nonfinite_latency_thresholds_rejected_before_network(self) -> None:
        for flag in (
            "--warn-rpc-p95-ms",
            "--critical-rpc-p95-ms",
            "--warn-proof-verify-ms",
            "--critical-proof-verify-ms",
        ):
            for value in ("nan", "inf", "-inf", "1e999"):
                with self.subTest(flag=flag, value=value):
                    calls: list[list[str]] = []
                    with self.assertRaisesRegex(SystemExit, f"^{flag} must be finite"):
                        calls = self.run_main_until_network(f"{flag}={value}")
                    self.assertEqual(calls, [])

    def test_finite_ordered_latency_thresholds_reach_network_step(self) -> None:
        for argv in (
            (),
            ("--warn-rpc-p95-ms", "250.5", "--critical-rpc-p95-ms", "1000"),
            ("--warn-rpc-p95-ms", "0", "--critical-rpc-p95-ms", "0"),
            ("--warn-proof-verify-ms", "100", "--critical-proof-verify-ms", "200"),
        ):
            with self.subTest(argv=argv):
                calls = self.run_main_until_network(*argv)
                self.assertEqual(len(calls), 1)
                self.assertEqual(calls[0][0], "scripts/testnet-rpc-doctor")
        with self.assertRaisesRegex(SystemExit, "RPC latency thresholds"):
            self.run_main_until_network(
                "--warn-rpc-p95-ms", "5000", "--critical-rpc-p95-ms", "1000"
            )

    def test_high_rpc_latency_alerts_with_valid_thresholds(self) -> None:
        def latency(p95_ms: float) -> dict[str, object]:
            return self.checks(self.monitor(rpc_latency={"p95_ms": p95_ms}))

        self.assertEqual(latency(1000.0)["status"], "ok")
        warned = latency(4000.0)
        self.assertEqual(warned["status"], "warning")
        self.assertEqual(warned["warnings"], ["rpc_latency_p95_warn"])
        critical = latency(9000.0)
        self.assertEqual(critical["status"], "critical")
        self.assertIn("rpc_latency_p95_critical", critical["criticals"])
        self.assertNotIn("rpc_latency_p95_warn", critical["warnings"])

    def test_proof_latency_distinguishes_no_history_from_unavailable(self) -> None:
        no_history = self.checks(
            self.monitor(
                proofs={"last_verify_micros": 0, "last_observed_unix_ms": 0}
            )
        )
        self.assertEqual(no_history["status"], "ok")
        self.assertNotIn("proof_latency_unavailable", no_history["warnings"])

        unavailable = self.checks(self.monitor(proofs={}))
        self.assertEqual(unavailable["status"], "warning")
        self.assertIn("proof_latency_unavailable", unavailable["warnings"])

    def proof_checks(self, *proofs: dict[str, object]) -> dict[str, object]:
        return self.module["monitor_checks"](
            [self.monitor(proofs=endpoint_proofs) for endpoint_proofs in proofs],
            {
                "doctor_ok": True,
                "checks": {"chain_consistent": True, "registry_root_consistent": True},
            },
            {"passed": None, "endpoints": []},
            self.args(),
        )

    def test_proof_latency_unavailable_when_any_endpoint_lacks_valid_timing(self) -> None:
        valid = {"last_verify_micros": 1000, "last_observed_unix_ms": 1000}
        for broken in (
            {},
            {"last_verify_micros": None, "last_observed_unix_ms": None},
            {"last_verify_micros": 0, "last_observed_unix_ms": 5000},
            {"last_verify_micros": -1, "last_observed_unix_ms": 1000},
            {"last_verify_micros": "1000", "last_observed_unix_ms": 1000},
        ):
            with self.subTest(broken=broken):
                for order in ((valid, broken), (broken, valid)):
                    report = self.proof_checks(*order)
                    self.assertEqual(report["status"], "warning")
                    self.assertIn("proof_latency_unavailable", report["warnings"])

        slow = {"last_verify_micros": 15_000_001, "last_observed_unix_ms": 1000}
        critical_with_missing = self.proof_checks(slow, {})
        self.assertEqual(critical_with_missing["status"], "critical")
        self.assertIn("proof_verify_latency_critical", critical_with_missing["criticals"])
        self.assertIn("proof_latency_unavailable", critical_with_missing["warnings"])

    def test_proof_latency_all_zero_no_history_stays_ok(self) -> None:
        no_history = {"last_verify_micros": 0, "last_observed_unix_ms": 0}
        valid = {"last_verify_micros": 1000, "last_observed_unix_ms": 1000}
        for endpoints in ((no_history, no_history), (valid, no_history)):
            with self.subTest(endpoints=endpoints):
                report = self.proof_checks(*endpoints)
                self.assertEqual(report["status"], "ok")
                self.assertNotIn("proof_latency_unavailable", report["warnings"])

    def test_proof_latency_thresholds_apply_across_endpoints(self) -> None:
        def proofs(micros: int) -> dict[str, object]:
            return {"last_verify_micros": micros, "last_observed_unix_ms": 1000}

        fast = proofs(1000)
        at_warn = self.proof_checks(fast, proofs(5_000_000))
        self.assertEqual(at_warn["status"], "ok")

        warn = self.proof_checks(fast, proofs(5_000_001))
        self.assertEqual(warn["status"], "warning")
        self.assertIn("proof_verify_latency_warn", warn["warnings"])
        self.assertNotIn("proof_verify_latency_critical", warn["criticals"])

        at_critical = self.proof_checks(fast, proofs(15_000_000))
        self.assertIn("proof_verify_latency_warn", at_critical["warnings"])
        self.assertNotIn("proof_verify_latency_critical", at_critical["criticals"])

        critical = self.proof_checks(fast, proofs(15_000_001))
        self.assertEqual(critical["status"], "critical")
        self.assertIn("proof_verify_latency_critical", critical["criticals"])
        self.assertNotIn("proof_verify_latency_warn", critical["warnings"])

    NO_MEMPOOL = object()

    def mempool_checks(self, *mempools: object) -> dict[str, object]:
        monitors = []
        for mempool in mempools:
            monitor = self.monitor(mempool=mempool)
            if mempool is self.NO_MEMPOOL:
                del monitor["mempool"]
            monitors.append(monitor)
        return self.module["monitor_checks"](
            monitors,
            {
                "doctor_ok": True,
                "checks": {"chain_consistent": True, "registry_root_consistent": True},
            },
            {"passed": None, "endpoints": []},
            self.args(),
        )

    def assert_mempool_unavailable(self, report: dict[str, object]) -> None:
        self.assertEqual(report["status"], "critical")
        self.assertIn("mempool_pending_unavailable", report["criticals"])
        self.assertNotIn("mempool_pending_critical", report["criticals"])
        self.assertNotIn("mempool_pending_warn", report["warnings"])

    def test_mempool_pending_unavailable_or_invalid_is_critical(self) -> None:
        for broken in (
            {},
            {"pending_count": None},
            {"pending_count": True},
            {"pending_count": False},
            {"pending_count": -1},
            {"pending_count": "3"},
            {"pending_count": 3.0},
        ):
            with self.subTest(mempool=broken):
                self.assert_mempool_unavailable(self.mempool_checks(broken))

    def test_mempool_section_missing_or_not_object_is_critical(self) -> None:
        for broken in (self.NO_MEMPOOL, None, [], 3):
            label = "<no mempool key>" if broken is self.NO_MEMPOOL else broken
            with self.subTest(mempool=label):
                self.assert_mempool_unavailable(self.mempool_checks(broken))

    def test_mempool_pending_unavailable_on_any_endpoint_skips_thresholds(self) -> None:
        valid = {"pending_count": 0}
        missing = {"pending_count": None}
        for endpoints in ((valid, missing), (missing, valid)):
            with self.subTest(endpoints=endpoints):
                self.assert_mempool_unavailable(self.mempool_checks(*endpoints))
        for high in ({"pending_count": 101}, {"pending_count": 1001}):
            with self.subTest(high=high):
                self.assert_mempool_unavailable(self.mempool_checks(high, {}))

    def test_mempool_pending_thresholds_unchanged_for_valid_readings(self) -> None:
        def pending(*counts: int) -> dict[str, object]:
            return self.mempool_checks(*({"pending_count": count} for count in counts))

        for counts in ((0,), (100,), (0, 100)):
            with self.subTest(counts=counts):
                report = pending(*counts)
                self.assertEqual(report["status"], "ok")
                self.assertEqual(report["warnings"], [])
                self.assertEqual(report["criticals"], [])
        for counts in ((101,), (1000,), (0, 101)):
            with self.subTest(counts=counts):
                report = pending(*counts)
                self.assertEqual(report["status"], "warning")
                self.assertEqual(report["warnings"], ["mempool_pending_warn"])
                self.assertEqual(report["criticals"], [])
        for counts in ((1001,), (100, 1001)):
            with self.subTest(counts=counts):
                report = pending(*counts)
                self.assertEqual(report["status"], "critical")
                self.assertEqual(report["criticals"], ["mempool_pending_critical"])
                self.assertEqual(report["warnings"], [])

    def test_endpoint_monitor_reads_metrics_from_their_actual_sections(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.module["endpoint_monitor"].__globals__["ROOT"] = root
            metrics_path = root / "metrics.json"
            receipts_path = root / "receipts.json"
            mempool_path = root / "mempool.json"
            metrics_path.write_text(
                json.dumps(
                    {
                        "result": {
                            "observed_unix_ms": 123456,
                            "consensus": {
                                "block_certificate_count": 7,
                                "block_certificate_vote_count": 35,
                                "recent_certificate_window_blocks": 7,
                                "recent_certificate_vote_count": 35,
                                "local_recent_certificate_vote_count": 6,
                                "local_recent_certificate_participation_ppm": 857142,
                            },
                            "ordering": {
                                "block_height": 7,
                                "ordered_batch_count": 7,
                                "archived_batch_count": 6,
                            },
                            "execution": {"receipt_count": 9},
                            "storage": {
                                "replicated_state_file_count": 17,
                                "filesystem_total_bytes": 1000,
                                "filesystem_available_bytes": 250,
                                "filesystem_available_ppm": 250000,
                            },
                            "proofs": {
                                "last_verify_micros": 123456,
                                "last_observed_unix_ms": 123000,
                            },
                            "rpc": {
                                "active_connections": 48,
                                "active_connection_limit": 64,
                                "active_connection_utilization_ppm": 750000,
                                "peak_active_connections": 63,
                                "accepted_connection_count": 100,
                            },
                            "mempool": {"pending": 3},
                        }
                    }
                ),
                encoding="utf-8",
            )
            receipts_path.write_text(
                json.dumps(
                    {
                        "result": [
                            {"accepted": True, "code": "accepted"},
                            {"accepted": False, "code": "bad_sequence"},
                        ]
                    }
                ),
                encoding="utf-8",
            )
            mempool_path.write_text(json.dumps({"result": {"pending": []}}), encoding="utf-8")
            endpoint = {
                "summary": {
                    "ok": True,
                    "write_posture": "read_only",
                    "validator_count": 1,
                },
                "methods": [
                    {"method": "metrics", "response_file": "metrics.json", "latency_ms": 1},
                    {"method": "receipts", "response_file": "receipts.json", "latency_ms": 1},
                    {"method": "mempool_status", "response_file": "mempool.json", "latency_ms": 1},
                ],
            }
            report = self.module["endpoint_monitor"](endpoint)
            self.assertEqual(report["storage"]["block_height"], 7)
            self.assertEqual(report["storage"]["ordered_batch_count"], 7)
            self.assertEqual(report["storage"]["archived_batch_count"], 6)
            self.assertEqual(report["storage"]["receipt_count"], 9)
            self.assertEqual(report["storage"]["replicated_state_file_count"], 17)
            self.assertEqual(report["storage"]["filesystem_available_ppm"], 250000)
            self.assertEqual(report["proofs"]["last_verify_micros"], 123456)
            self.assertEqual(report["rpc"]["active_connections"], 48)
            self.assertEqual(
                report["rpc"]["active_connection_utilization_ppm"], 750000
            )
            self.assertEqual(report["mempool"]["pending_count"], 3)
            self.assertEqual(report["observed_unix_ms"], 123456)
            self.assertEqual(report["consensus"]["block_certificate_count"], 7)
            self.assertEqual(
                report["consensus"]["local_recent_certificate_participation_ppm"],
                857142,
            )
            self.assertEqual(report["recent_receipts"]["accepted_count"], 1)
            self.assertEqual(report["recent_receipts"]["rejected_count"], 1)

    def run_main_with_doctor(self, root: Path, fake_doctor) -> int:  # noqa: ANN001
        """Run main() with the script's `subprocess` replaced, so `run_local`
        starts `fake_doctor` instead of scripts/testnet-rpc-doctor."""
        subprocess_module = mock.Mock(run=fake_doctor, PIPE=-1)
        with mock.patch.dict(
            self.module["run_local"].__globals__, {"subprocess": subprocess_module}
        ):
            return self.module["main"]([
                "--endpoint", "validator-0=127.0.0.1:1",
                "--endpoint", "validator-1=127.0.0.1:2",
                "--no-build",
                "--log-dir", str(root / "logs"),
                "--alert-spool-dir", str(root / "alerts"),
                "--output", str(root / "snapshot.json"),
            ])

    def test_failed_rpc_doctor_report_still_writes_critical_snapshot_and_alert(self) -> None:
        # testnet-rpc-doctor writes its report and exits 1 when doctor_ok is
        # false (here validator-1 does not answer). The snapshot must still be
        # written as critical with rpc_doctor_failed, and one alert spooled.
        calls: list[list[str]] = []

        def fake_doctor(command, **kwargs):  # noqa: ANN001, ANN202
            calls.append(command)
            output = Path(command[command.index("--output") + 1])
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps({
                "doctor_ok": False,
                "checks": {
                    "doctor_ok": False,
                    "all_endpoints_ok": False,
                    "chain_consistent": True,
                    "registry_root_consistent": True,
                },
                "endpoints": [
                    {"summary": {"label": "validator-0", "ok": True, "block_height": 3}, "methods": []},
                    {"summary": {"label": "validator-1", "ok": False}, "methods": []},
                ],
            }))
            return mock.Mock(returncode=1, stdout="testnet_rpc_doctor_status=failed\n", stderr="")

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = self.run_main_with_doctor(root, fake_doctor)
            self.assertEqual(code, 1)
            self.assertEqual(len(calls), 1)
            self.assertEqual(calls[0][0], "scripts/testnet-rpc-doctor")
            report = json.loads((root / "snapshot.json").read_text())
            self.assertIs(report["doctor_ok"], False)
            self.assertIs(report["monitor_ok"], False)
            self.assertEqual(report["checks"]["status"], "critical")
            self.assertIn("rpc_doctor_failed", report["checks"]["criticals"])
            self.assertEqual(report["checks"]["online_endpoint_count"], 1)
            alerts = list((root / "alerts").iterdir())
            self.assertEqual(len(alerts), 1)
            event = json.loads(alerts[0].read_text())
            self.assertEqual(event["severity"], "critical")
            self.assertIn("rpc_doctor_failed", event["criticals"])

    def test_rpc_doctor_failure_without_report_still_raises_and_ignores_stale_report(self) -> None:
        # A doctor that exits non-zero without writing a report (usage error,
        # missing postfiat-rpc-sdk) still raises, even when a passing report from
        # an earlier run sits at the same path: that stale report is never read.

        def fake_doctor(command, **kwargs):  # noqa: ANN001, ANN202
            return mock.Mock(
                returncode=1,
                stdout="",
                stderr="postfiat-rpc-sdk binary missing: target/debug/postfiat-rpc-sdk\n",
            )

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            stale = root / "logs" / "rpc-doctor.json"
            stale.parent.mkdir(parents=True)
            stale.write_text(json.dumps({
                "doctor_ok": True,
                "checks": {"doctor_ok": True, "chain_consistent": True, "registry_root_consistent": True},
                "endpoints": [],
            }))
            with self.assertRaisesRegex(RuntimeError, "postfiat-rpc-sdk binary missing"):
                self.run_main_with_doctor(root, fake_doctor)
            self.assertFalse((root / "snapshot.json").exists())
            self.assertFalse((root / "alerts").exists())

    def test_alert_event_spool_is_private_durable_and_contains_semantics(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            spool = Path(temporary) / "alerts"
            report = {
                "schema": "postfiat-testnet-monitor-snapshot-v1",
                "generated_utc": "2026-07-16T08:30:00Z",
                "checks": {
                    "status": "critical",
                    "warnings": ["recent_rejected_receipts_warn"],
                    "criticals": ["chain_inconsistent"],
                    "monitor_ok": False,
                },
                "monitor_ok": False,
            }
            first = self.module["write_alert_event"](report, spool)
            second = self.module["write_alert_event"](report, spool)

            self.assertEqual(first, second)
            self.assertEqual(first.parent, spool)
            self.assertEqual(os.stat(first).st_mode & 0o777, 0o600)
            events = list(spool.glob("*.json"))
            self.assertEqual(events, [first])
            event = json.loads(first.read_text(encoding="utf-8"))
            self.assertEqual(event["schema"], "postfiat.monitor-alert.v1")
            self.assertEqual(event["severity"], "critical")
            self.assertEqual(event["event_id"], first.stem)
            self.assertEqual(event["criticals"], ["chain_inconsistent"])
            self.assertEqual(
                event["warnings"], ["recent_rejected_receipts_warn"]
            )
            self.assertEqual(event["incident"]["severity"], "SEV-1")
            self.assertEqual(event["incident"]["acknowledge_within_minutes"], 5)
            self.assertEqual(event["incident"]["public_update_within_minutes"], 30)
            self.assertEqual(
                event["incident"]["runbook"],
                "docs/runbooks/incident-response.md",
            )

    def test_alert_event_spool_rejects_symlink_directory(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            destination = root / "unexpected-destination"
            destination.mkdir()
            spool = root / "alerts"
            spool.symlink_to(destination, target_is_directory=True)
            report = {
                "schema": "postfiat-testnet-monitor-snapshot-v1",
                "generated_utc": "2026-07-16T08:31:00Z",
                "checks": {
                    "status": "warning",
                    "warnings": ["proof_latency_unavailable"],
                    "criticals": [],
                },
                "monitor_ok": True,
            }
            with self.assertRaisesRegex(RuntimeError, "private directory"):
                self.module["write_alert_event"](report, spool)
            self.assertEqual(list(destination.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
