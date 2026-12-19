"""Offline checks for r14 issuer guards. No wallet, remote host or RPC required."""

import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import nav_issuer as nav


class IssuerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        (root / "accounts").mkdir()
        nav.save(root / "accounts/addresses.json", {"accounts": {"b24-issuer": "issuer"}})
        nav.save(root / "asset_ids.json", {"B24_ASSET_ID": "coin", "PFUSDC_ASSET_ID": "cash"})
        for name, value in (("BASE", root), ("WORK", root / "r14")):
            ctx = patch.object(nav, name, value)
            ctx.start()
            self.addCleanup(ctx.stop)
        self.coin = nav.Issuer("B24")
        self.op = dict(
            operation="nav_epoch_finalize",
            issuer="issuer",
            asset_id="coin",
            epoch=1,
            reserve_packet_hash="packet",
        )
        self.identity = dict(chain_id=nav.CHAIN, genesis_hash=nav.GENESIS)

    def test_wrong_genesis_or_one_mixed_validator_refuses(self):
        def status(method, node):
            return dict(
                self.identity,
                validator_count=6,
                deployment_validator_id=f"validator-{node}",
                build_git_revision="73e34beb" if node != 3 else "ed18b2f6",
                deployment_runtime_artifacts={"binary_sha256": "bb" * 32},
                deployment_manifest_verified=True,
                block_height=12,
                block_tip_hash="tip",
                block_tip_time_ms=int(time.time() * 1000),
            )

        with (
            patch.object(nav.rpc, "read", side_effect=status),
            self.assertRaises(nav.release_pin.Refusal),
        ):
            nav.fleet()
        with self.assertRaises(ValueError):
            nav.identity(dict(self.identity, genesis_hash="old"))

    def test_unresolved_intent_blocks_repeat_even_without_reply(self):
        nav.save(self.coin.path / "nav_epoch_finalize.intent", self.op)
        with patch.object(nav.rpc, "call") as call, self.assertRaisesRegex(ValueError, "reconcile"):
            self.coin.send(self.op, self.coin.path)
        call.assert_not_called()

    def test_no_unrelated_operations(self):
        for change in [dict(operation="mint"), dict(issuer="other"), dict(asset_id="other")]:
            with self.assertRaises(ValueError):
                self.coin.send(dict(self.op, **change), self.coin.path)

    def test_conflicting_active_profile_or_halt(self):
        p = dict(asset_id="coin", halted=False)
        for rows in [[p, p], [dict(p, halted=True)]]:
            with self.assertRaises(ValueError):
                nav.active({"active_nav_profiles": rows}, "coin")

    def test_header_height_and_receipt_index(self):
        kind = self.op["operation"]
        tx = dict(
            self.identity,
            confirmed=True,
            proof_id="proof",
            tx_id="tx",
            receipt=dict(accepted=True, tx_id="tx"),
            receipt_index=1,
            receipt_count=2,
            block_count=24,
            block=dict(
                header=dict(certificate="cert", batch_id="b", height=21, receipt_count=2),
                receipt_ids=["other", "tx"],
            ),
            transaction_rows=[
                {
                    "accepted": True,
                    "tx_id": "tx",
                    "batch_id": "b",
                    "block_height": 21,
                    "from": "issuer",
                    "transaction_kind": kind,
                }
            ],
        )
        self.assertEqual(nav.finalized(tx, kind, "issuer")["height"], 21)
        for key, value in [
            ("confirmed", False),
            ("receipt_index", 0),
            ("proof_id", ""),
            ("receipt", dict(accepted=False, tx_id="tx")),
        ]:
            with self.assertRaises(ValueError):
                nav.finalized(dict(tx, **{key: value}), kind, "issuer")

    def test_never_rebind_an_existing_nav_asset(self):
        with (
            patch.object(nav, "offline", return_value={"profile_id": "new"}),
            patch.object(self.coin, "check", return_value={"profile_id": "old"}),
            patch.object(self.coin, "send") as send,
            self.assertRaisesRegex(ValueError, "differs"),
        ):
            self.coin.register({})
        send.assert_not_called()

    def test_old_packet_blocks_the_next_submission(self):
        with (
            patch.object(self.coin, "check", return_value={"finalized_epoch": 1}),
            patch.object(self.coin, "send") as send,
            self.assertRaisesRegex(ValueError, "epoch"),
        ):
            self.coin.publish(self.coin.path, 1, b"", b"")
        send.assert_not_called()


if __name__ == "__main__":
    unittest.main()
