"""Offline spending and teardown tests. No live reader or API credentials."""

from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nav_issuer as nav

with patch.dict(sys.modules, {"nav_reading_run": types.ModuleType("nav_reading_run")}):
    import r14_daily as daily
    import nav_gpu as gpu


class LimitTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = root = Path(tmp.name)
        for child in ["phase5", "b24-daily", "capture"]:
            (root / child).mkdir()
        nav.save(root / "capture/plan.json", {"runId": "prior"})
        nav.save(root / "capture/cost-preflight.json", {"resource_time_bound_usd": 8.0333})
        self.ledger = root / "phase5/aws-budget.json"
        nav.save(self.ledger, {"prior_phase2": {"runs": []}, "runs": []})
        for ctx in (
            patch.multiple(daily, LANE=root, DAILY=root / "b24-daily", PRIOR=root),
            patch.object(gpu, "WORK", root),
        ):
            ctx.start()
            self.addCleanup(ctx.stop)

    def test_costs_rounded_up_and_prior_capture_counted(self):
        with self.assertRaisesRegex(ValueError, "per-capture"):
            daily.reserve("a", "9.001", "2026-12", True)
        self.assertEqual(str(daily.reserve("a", "8.0333", "2026-12", True)), "8.04")
        with self.assertRaisesRegex(ValueError, "already reserved"):
            daily.reserve("a", "8", "2026-12", True)
        nav.save(self.ledger, {"prior_phase2": {"runs": []}, "runs": [{"reserved_upper_usd": 231}]})
        with self.assertRaisesRegex(ValueError, "cap exhausted"):
            daily.reserve("b", "8", "2027-01", True)
        self.assertEqual(len(nav.load(daily.DAILY / "monthly-budget.json")["months"]["2026-12"]), 1)

    def test_circuit_manifest_survives_fetcher_chdir(self):
        with patch.object(Path, "read_bytes", return_value=b"stub"):
            # fetch-circuits checks sums from the installed circuit directory.
            self.assertIn("python3 fetch-circuits.py /content/circuits.sha256", gpu.start_script())

    def test_open_rentals_and_cumulative_gpu_limit(self):
        directory = gpu.budget()
        for i in range(8):
            p = directory / str(i)
            p.mkdir()
            nav.save(p / "rental.json", dict(label="b24-" + str(i), start=100, id=123))
            with self.assertRaisesRegex(ValueError, "open rental"):
                gpu.budget()
            other = dict(label="unrelated", id=42, start_date=100)
            target = dict(label="b24-" + str(i), id=123, start_date=100)
            replies = [dict(instances=[other, target]), dict(success=True), dict(instances=[other])]
            with patch.object(gpu, "api", side_effect=replies) as api, patch.object(gpu.time, "sleep"):
                gpu.cleanup(p)
                self.assertEqual(api.call_args_list[1].args, ("DELETE", "instances/123/", {}))
        with self.assertRaisesRegex(ValueError, "GPU budget exhausted"):
            gpu.budget()

    def test_timer_cannot_bootstrap_or_spend_a_third_time(self):
        with patch.object(nav, "Issuer") as issuer:
            coin = issuer.return_value
            coin.path = self.root
            coin.check.return_value = None
            coin.proof_status.return_value = {"packets": []}
            for i in range(2):
                p = self.root / ("epoch-1-failed-" + str(i))
                p.mkdir()
                nav.save(p / "reservation.json", {})
            with self.assertRaisesRegex(ValueError, "bootstrap capture limit"):
                daily.run("bootstrap")
            with self.assertRaisesRegex(ValueError, "first run requires"):
                daily.run("execute")

    def test_now_keeps_daily_spend_and_replay_guards(self):
        with patch.object(nav, "Issuer") as issuer, patch.object(daily, "prepare") as prepare:
            coin = issuer.return_value
            coin.path = self.root
            coin.proof_status.return_value = {"packets": []}
            coin.check.return_value = None
            with self.assertRaisesRegex(ValueError, "first run"):
                daily.run("now")
            coin.check.return_value = {"finalized_epoch": 1}
            with patch.object(daily, "previous", return_value=10**15):
                daily.run("now")
            (self.root / "epoch-2").mkdir()
            with patch.object(daily, "previous", return_value=1):
                with self.assertRaisesRegex(ValueError, "already attempted"):
                    daily.run("now")
            prepare.assert_not_called()

    def test_connections_may_retry_only_for_reads(self):
        with (
            patch.object(nav.rpc, "call", side_effect=[ConnectionResetError(), {"found": True}]) as call,
            patch.object(nav.time, "sleep"),
        ):
            self.assertTrue(nav.query("asset_info")["found"])
            with self.assertRaisesRegex(ValueError, "not a read"):
                nav.query("mempool_submit_signed_asset_transaction_finality")
            self.assertEqual(call.call_count, 2)
