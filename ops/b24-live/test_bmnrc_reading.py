"""Offline scheduler tests. No external adapter, issuer keys or RPCs required."""

from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nav_issuer as nav

adapter = types.ModuleType("stakehub")
adapter.tokenized_equity = types.SimpleNamespace(PublicClient=object, FELIX="https://example.org")
with patch.dict(sys.modules, {"stakehub": adapter}):
    import bmnrc_reading as bm


class ScheduledReading(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.coin = Mock(path=self.root)
        self.row = dict(profile_id="profile", finalized_epoch=0)
        self.coin.check.return_value = self.row
        self.coin.proof_status.return_value = {"packets": []}
        self.journal = self.root / "epoch-1"
        self.policy = dict(max_price_age_seconds=120, max_block_age_seconds=1800)
        self.day = "2026-12-21"
        self.tick = dict(timestamp_ms=2_000_000)
        self.bundle = {
            "report": {"ethereum": {"timestamp": 1000}, "hedge": self.tick},
            "evidence": {"prices": [self.tick]},
        }
        nav.save(self.root / "registration.json", {})
        self.stub(bm, "check_committee")
        self.stub(nav, "offline", return_value=self.row)
        self.stub(nav, "query", return_value=dict(
            chain_id=nav.CHAIN, genesis_hash=nav.GENESIS, block_height=100,
        ))
        self.stub(bm.time, "time_ns", return_value=2_000_000_000_000)
        self.collect = self.stub(bm, "collect", return_value=self.bundle)
        self.prove = self.stub(bm, "prove")

    def stub(self, obj, name, **kwargs):
        ctx = patch.object(obj, name, **kwargs)
        self.addCleanup(ctx.stop)
        return ctx.start()

    def attempt(self):
        return bm.run(self.coin, self.policy, {}, {}, True, self.day)

    def test_check_uses_scheduled_release_gate_without_collecting(self):
        self.coin.check.side_effect = nav.release_pin.Refusal("unknown fleet")
        with (patch.object(sys, "argv", ["reader", "check"]),
              patch.object(nav, "Issuer", return_value=self.coin),
              patch.object(bm, "inputs", return_value=(self.policy, {}, {})),
              self.assertRaisesRegex(nav.release_pin.Refusal, "unknown fleet")):
            bm.main()
        self.collect.assert_not_called()
        self.prove.assert_not_called()

    def test_stale_felix_defers_before_collection_or_intent(self):
        self.policy["tokens"] = [{"symbol": "BMNRon"}]
        self.stub(bm.time, "time", return_value=2000)
        client = self.stub(bm, "Client")
        client.return_value.request.return_value = dict(timestamp=1_879_999)
        self.assertFalse(self.attempt())
        self.collect.assert_not_called()
        self.prove.assert_not_called()
        self.assertFalse(self.journal.exists())

    def test_freshness_rechecked_after_final_rpc(self):
        self.tick["timestamp_ms"] -= 120_000
        bm.fresh_at_binding(self.bundle, self.policy)
        for timestamp in (1_879_999, 2_000_001):
            self.tick["timestamp_ms"] = timestamp
            with self.assertRaisesRegex(ValueError, "expired market"):
                bm.fresh_at_binding(self.bundle, self.policy)
        self.bundle["report"]["ethereum"]["timestamp"] = 199
        with self.assertRaisesRegex(ValueError, "expired source"):
            bm.fresh_at_binding(self.bundle, self.policy)

    def test_failed_proof_recollects_into_new_directory(self):
        self.stub(bm, "price_check", return_value=True)
        self.prove.side_effect = [ValueError("proof"), None]
        with self.assertRaisesRegex(ValueError, "proof"):
            self.attempt()
        self.assertTrue(self.attempt())
        self.assertEqual(self.collect.call_count, 2)
        a, b = self.prove.call_args_list
        self.assertNotEqual(a.args[1], b.args[1])
        self.assertEqual(b.args[-2:], (100, 1))

    def test_resume_requires_submit_receipt_and_no_finalize_intent(self):
        self.journal.mkdir()
        op = dict(operation="nav_reserve_submit", epoch=1)
        nav.save(self.journal / "nav_reserve_submit.intent", op)
        with self.assertRaisesRegex(ValueError, "reconcile"):
            self.attempt()
        self.coin.send.assert_not_called()
        nav.save(self.journal / "nav_reserve_submit.json", {})
        nav.save(self.journal / "day.json", self.day)
        self.assertTrue(self.attempt())
        self.coin.send.assert_called_once_with(op, self.journal)
        self.coin.finish.assert_called_once_with(self.journal)
        nav.save(self.journal / "nav_epoch_finalize.intent", {})
        with self.assertRaisesRegex(ValueError, "inspect finalization"):
            self.attempt()
        self.collect.assert_not_called()

    def test_same_day_skips_and_next_day_advances_epoch(self):
        self.journal.mkdir()
        self.row.update(finalized_epoch=1, finalized_reserve_packet_hash="packet")
        nav.save(self.journal / "complete.json", self.row)
        nav.save(self.journal / "day.json", self.day)
        self.assertTrue(self.attempt())
        self.collect.assert_not_called()
        self.stub(bm, "price_check", return_value=True)
        self.day = "2026-12-22"
        self.assertTrue(self.attempt())
        self.assertEqual(self.prove.call_args.args[-1], 2)

    def test_packet_without_local_evidence_blocks_collection(self):
        self.coin.proof_status.return_value = {"packets": [{"epoch": 1}]}
        with self.assertRaisesRegex(ValueError, "pending packet"):
            self.attempt()
        self.collect.assert_not_called()
