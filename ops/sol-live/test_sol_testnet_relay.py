"""Offline checks for Solana anchor import and the operator relay."""

import importlib.util
import os
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import certified_anchor as anchor


def load_relay():
    spec = importlib.util.spec_from_file_location(
        "relay", Path(__file__).with_name("sol_testnet_relay.py")
    )
    module = importlib.util.module_from_spec(spec)
    env = {
        f"SOL_{name}": "unused"
        for name in [
            "RELAY_HOME",
            "PROVER_SOCKET",
            "CAPTURE",
            "VERIFY_HOST",
            "ROOT_CLI",
            "SIGNER_FILE",
            "OBSERVER_CONFIG",
        ]
    }
    env.update(
        SOL_L1_GENESIS="11" * 48,
        SOL_ASSET="22" * 48,
        SOL_SUBMITTER="pf" + "33" * 32,
        SOL_VAULT_HEX="44" * 32,
        SOL_ROUTE_BINDING="55" * 32,
        SOL_VALIDATOR_PORTS="1 2",
        SOL_TEST_OPERATOR="11111111111111111111111111111111",
        SOL_TEST_RECIPIENT="pf" + "34" * 32,
    )
    with patch.dict(os.environ, env):
        spec.loader.exec_module(module)
    return module


relay = load_relay()


class AnchorTests(unittest.TestCase):
    def setUp(self):
        epoch = {"absoluteSlot": 107, "slotIndex": 7, "slotsInEpoch": 50, "epoch": 2}
        self.args = (bytes(131), epoch, {"warmup": False, "slotsPerEpoch": 50})
        self.ranks = struct.pack("<QQI", 1, 0, 1) + bytes(48) + struct.pack("<Q", 1)

    def test_epoch_boundary(self):
        meta = anchor.metadata(105, self.ranks, *self.args)
        self.assertEqual(meta["anchor_slot"], 100)
        self.assertEqual(meta["certified_bank_slot"], 105)
        for slot in (99, 108):
            with self.assertRaises(ValueError):
                anchor.metadata(slot, self.ranks, *self.args)

    def test_reject_missing_or_repeated_validator(self):
        for ranks in (
            self.ranks[:-1],
            struct.pack("<QQI", 2, 0, 2) + 2 * self.ranks[20:],
        ):
            with self.assertRaises(ValueError):
                anchor.metadata(104, ranks, *self.args)


class RelayTests(unittest.TestCase):
    def test_solana_archive_requires_receipt_and_contiguous_tip(self):
        import json

        profile = {
            "route_id": relay.ROUTE_ID,
            "activation_height": 42,
            "route_epoch": 1,
        }
        amendment = {
            "amendment_id": "a",
            "chain_id": relay.CHAIN_ID,
            "genesis_hash": relay.GENESIS_HASH,
            "activation_height": 42,
            "value": 1,
            "kind": f"vault_bridge_route_v1:{relay.ASSET_ID}:digest",
        }
        payload = {
            "batch_id": "batch",
            "vault_bridge_route_profile_activations": [
                {"profile": profile, "amendment": amendment}
            ],
        }
        blocks = [
            {
                "header": {
                    "height": 42,
                    "batch_id": "batch",
                    "batch_kind": "governance",
                    "block_hash": "block",
                },
                "receipt_ids": ["a"],
            },
            {
                "header": {
                    "height": 43,
                    "batch_kind": "transparent",
                    "block_hash": "tip",
                    "parent_hash": "block",
                }
            },
        ]
        receipt = {"tx_id": "a", "accepted": True, "code": "accepted"}

        def rpc(port, method, params=None):
            self.assertEqual(port, 1)
            return {
                "status": {
                    "chain_id": relay.CHAIN_ID,
                    "genesis_hash": relay.GENESIS_HASH,
                    "block_height": 43,
                    "block_tip_hash": "tip",
                },
                "blocks": blocks,
                "batch_archive": [
                    {
                        "batch_id": "batch",
                        "batch_kind": "governance",
                        "payload_json": json.dumps(payload),
                    }
                ],
                "receipts": [receipt],
            }[method]

        with tempfile.TemporaryDirectory() as work:
            pin = Path(work) / "profile.json"
            pin.write_text(json.dumps(profile))
            with (
                patch.dict(
                    os.environ,
                    SOL_PROFILE_FILE=str(pin),
                    SOL_ACTIVATION_BLOCK="block",
                    SOL_PROFILE_HASH="digest",
                ),
                patch.object(relay, "pftl_rpc", rpc),
            ):
                self.assertEqual(
                    relay.archived_route(1)["governance_amendment_id"], "a"
                )
                for row, edits in [
                    (receipt, {"accepted": False}),
                    (receipt, {"tx_id": "wrong"}),
                    (amendment, {"kind": "other"}),
                    (amendment, {"genesis_hash": "wrong"}),
                    (blocks[0], {"receipt_ids": []}),
                    (blocks[0]["header"], {"block_hash": "other"}),
                    (blocks[1]["header"], {"parent_hash": "gap"}),
                    (blocks[1]["header"], {"height": 44}),
                    (
                        blocks[1]["header"],
                        {"batch_kind": "governance", "batch_id": "batch"},
                    ),
                    (profile, {"route_epoch": 2}),
                ]:
                    with (
                        self.subTest(edits=edits),
                        patch.dict(row, edits),
                        self.assertRaises(ValueError),
                    ):
                        relay.archived_route(1)

    def test_route_domain_and_activation(self):
        epoch = {"epoch": 2, "absoluteSlot": 107, "slotIndex": 7}
        sol = {
            "anchor": {"epoch": 2},
            "anchor_slot": 100,
            "route_binding": relay.ROUTE_BINDING,
            "genesis_hash": bytes(anchor.Hash.from_string(anchor.MAINNET)).hex(),
        }
        profile = {
            "asset_id": relay.ASSET_ID,
            "route_id": relay.ROUTE_ID,
            "vault_address": relay.VAULT_HEX,
            "solana": sol,
            "token_address": "c6fa7af3bedbad3a3d65f36aabc97431b1bbe4c2d2f6e0e47ca60203452f5d61",
            "verifier_program_vkey": relay.DEPOSIT_VKEY,
            "activation_height": 9,
            "expires_at_height": 12,
        }
        r = {
            "profile": profile,
            "active": True,
            "current_height": 10,
            "profile_hash": "bb" * 48,
            "chain_id": relay.CHAIN_ID,
            "genesis_hash": relay.GENESIS_HASH,
        }
        self.assertEqual(relay.validate_route(r, epoch)[0], r["profile_hash"])
        for bad in (
            {"active": False},
            {"current_height": 8},
            {"current_height": 12},
            {"chain_id": "other"},
            {"genesis_hash": "00" * 48},
        ):
            with self.assertRaises(ValueError):
                relay.validate_route({**r, **bad}, epoch)
        for field in (
            "vault_address",
            "token_address",
            "verifier_program_vkey",
            "asset_id",
        ):
            with self.assertRaises(ValueError):
                relay.validate_route(
                    {**r, "profile": {**profile, field: "other"}}, epoch
                )
        for bad in (
            {"anchor_slot": 99},
            {"anchor": {"epoch": 1}},
            {"route_binding": "ab" * 32},
        ):
            with self.assertRaises(ValueError):
                relay.validate_route(
                    {**r, "profile": {**profile, "solana": {**sol, **bad}}}, epoch
                )

    def test_proof_must_include_the_same_credit(self):
        receipt = {
            "receipt_address": "66" * 32,
            "pftl_recipient": relay.SUBMITTER,
            "amount_atoms": "1",
            "nonce": "77" * 32,
            "depositor": "00" * 32,
        }
        journal = (
            b"PFSOLDP3"
            + bytes(49)
            + struct.pack("<Q", 123)
            + bytes(98)
            + bytes.fromhex(relay.VAULT_HEX + relay.ROUTE_BINDING)
            + struct.pack("<II", 2, 1)
            + bytes(32)
            + bytes.fromhex("66" * 32 + "33" * 32)
            + struct.pack("<Q", 1)
            + bytes.fromhex("77" * 32)
            + bytes(32)
        )
        relay.check_credit(journal, 123, [receipt])
        for idx in (0, 57, 163, 195, 231, 267, 299, 331, 339, 371):
            altered = bytearray(journal)
            altered[idx] ^= 1
            with self.assertRaises(ValueError):
                relay.check_credit(bytes(altered), 123, [receipt])

    def test_submission_fence_survives_restart(self):
        with tempfile.TemporaryDirectory() as name:
            base = Path(name)
            token = base / "credential"
            token.write_text("offline")
            with patch.multiple(
                relay,
                STATE_DIR=base,
                JOBS_DIR=base / "jobs",
                RECEIPTS_DIR=base / "receipts",
                TOKEN_FILE=token,
            ):
                daemon = relay.RelayDaemon()
                sig = "1" * 64
                with patch.object(daemon, "enqueue"):
                    job, _ = daemon.create_or_get(sig)
                daemon._stage_start(
                    job["job_id"], "submitted", retryable=False, status="submitting"
                )
                restarted = relay.RelayDaemon()
                with patch.object(restarted.pool, "submit") as submit:
                    replay, seen = restarted.create_or_get(sig)
                    self.assertTrue(seen)
                    self.assertEqual(replay["status"], "submitting")
                    submit.assert_not_called()

    def test_confirmation_requires_matching_accepted_row(self):
        row = {
            "accepted": True,
            "tx_id": "x",
            "block_height": 82,
            "transaction_kind": "solana_bridge_proof_v1",
        }
        row["from"] = relay.SUBMITTER
        fin = {
            "chain_id": relay.CHAIN_ID,
            "genesis_hash": relay.GENESIS_HASH,
            "tx_id": "x",
            "receipt": {"tx_id": "x", "accepted": True},
            "confirmed": True,
            "transaction_rows": [row],
        }
        self.assertEqual(relay.confirmed_height(fin, "x"), 82)
        for bad in (
            {"receipt": {}},
            {"confirmed": False},
            {"transaction_rows": []},
            {"tx_id": "other"},
            {"receipt": {"tx_id": "x", "accepted": False}},
        ):
            with self.assertRaises(ValueError):
                relay.confirmed_height({**fin, **bad}, "x")


if __name__ == "__main__":
    unittest.main()
