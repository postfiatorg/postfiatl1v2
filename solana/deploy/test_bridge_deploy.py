"""Offline mock tests for solana/deploy/bridge.py and route_binding.py."""

import hashlib
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

DEPLOY_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(DEPLOY_DIR))

from solders.hash import Hash  # noqa: E402
from solders.keypair import Keypair  # noqa: E402
from solders.pubkey import Pubkey  # noqa: E402

import bridge  # noqa: E402
import route_binding as rb  # noqa: E402


class BridgeInitializeRouteBindingTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.vault = Keypair()
        self.recorder = Keypair()
        self.payer = Keypair()
        self.mint = Pubkey.from_string(bridge.MINTS["EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG"])
        self.sol_genesis = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG"

    def _run_initialize(self, extra_argv):
        sent = []
        accounts = {
            str(self.mint): {
                "owner": str(bridge.TOKEN),
                "data": b"\x00" * 44 + b"\x06\x01" + b"\x00" * 36,
            }
        }
        config_key = bridge.pda(self.vault.pubkey(), b"config")
        custody_key = bridge.pda(self.vault.pubkey(), b"custody")

        class FakeCluster:
            def __init__(self, args):
                self.genesis = outer.sol_genesis
                self.owner = outer.payer.pubkey()
                self.level = {"commitment": "confirmed"}

            def account(self, key):
                return accounts.get(str(key))

            def send(self, label, instructions, *signers, wait=True):
                sent.append((label, instructions))
                ix = instructions[0]
                params = ix.data[1:]
                accounts[str(config_key)] = {
                    "owner": str(outer.vault.pubkey()),
                    "data": bytes(outer.mint) + params + b"\x00" * 16,
                }
                accounts[str(custody_key)] = {
                    "owner": str(bridge.TOKEN),
                    "data": bytes(outer.mint) + bytes(config_key) + b"\x00" * 44 + b"\x01" + b"\x00" * 56,
                }
                return "sig"

            def event(self, **record):
                pass

        outer = self
        keys = {"vault": self.vault, "recorder": self.recorder}
        argv = [
            "bridge.py",
            "initialize",
            "--rpc",
            "https://devnet.example",
            "--payer",
            str(self.tmp / "payer.json"),
            *extra_argv,
        ]
        with (
            mock.patch.object(sys, "argv", argv),
            mock.patch.object(bridge, "DIRECTORY", self.tmp),
            mock.patch.object(bridge, "load", lambda path: keys[Path(path).stem]),
            mock.patch.object(bridge, "Cluster", FakeCluster),
        ):
            bridge.main()
        return sent, accounts[str(config_key)]["data"]

    def test_initialize_accepts_new_root_account_destination_genesis_and_checks_route(self):
        new_chain = "postfiat-pq-devnet-1"
        new_pftl_genesis = "ab" * 48
        expected = hashlib.sha256(
            rb.DOMAIN
            + new_chain.encode()
            + bytes.fromhex(new_pftl_genesis)
            + b"solana-devnet-usdc-v1"
            + bytes(Hash.from_string(self.sol_genesis))
            + bytes(self.vault.pubkey())
        ).digest()

        sent, cfg_data = self._run_initialize(
            [
                "--chain-id",
                new_chain,
                "--pftl-genesis",
                new_pftl_genesis,
                "--route",
                expected.hex(),
            ]
        )
        self.assertEqual(len(sent), 1)
        self.assertEqual(sent[0][0], "vault.initialize")
        self.assertEqual(cfg_data[32:64], expected)
        self.assertEqual(
            struct.unpack("<QQ", cfg_data[64:80]),
            (bridge.PER_CAP, bridge.TOTAL_CAP),
        )

    def test_initialize_rejects_mismatched_route_before_sending(self):
        new_chain = "postfiat-pq-devnet-1"
        new_pftl_genesis = "ab" * 48
        with self.assertRaisesRegex(RuntimeError, "route binding mismatch"):
            self._run_initialize(
                [
                    "--chain-id",
                    new_chain,
                    "--pftl-genesis",
                    new_pftl_genesis,
                    "--route",
                    "00" * 32,
                ]
            )

    def test_default_route_binding_preserves_historical_destination(self):
        expected = rb.route_binding(self.sol_genesis, self.vault.pubkey())
        sent, cfg_data = self._run_initialize(["--route", expected.hex()])
        self.assertEqual(len(sent), 1)
        self.assertEqual(cfg_data[32:64], expected)

    def test_explicit_route_id_rejects_mismatched_public_devnet_genesis_before_sending(self):
        new_chain = "postfiat-pq-devnet-1"
        new_pftl_genesis = "ab" * 48
        # Compute the digest for mainnet route on a public devnet genesis; even with a matching
        # --route check, initialize must fail closed before sending vault.initialize.
        mismatched = hashlib.sha256(
            rb.DOMAIN
            + new_chain.encode()
            + bytes.fromhex(new_pftl_genesis)
            + b"solana-mainnet-usdc-v1"
            + bytes(Hash.from_string(self.sol_genesis))
            + bytes(self.vault.pubkey())
        ).digest()
        with self.assertRaisesRegex(ValueError, "Solana genesis differs from route ID"):
            self._run_initialize(
                [
                    "--chain-id",
                    new_chain,
                    "--pftl-genesis",
                    new_pftl_genesis,
                    "--route-id",
                    "solana-mainnet-usdc-v1",
                    "--route",
                    mismatched.hex(),
                ]
            )

    def test_explicit_route_id_allows_private_devnet_and_refuses_mainnet_on_private_genesis(self):
        private_genesis = str(Hash(bytes([0x42]) * 32))
        new_chain = "postfiat-pq-devnet-1"
        new_pftl_genesis = "cd" * 48
        binding = rb.route_binding(
            private_genesis,
            self.vault.pubkey(),
            chain_id=new_chain,
            pftl_genesis=new_pftl_genesis,
            route_id="solana-devnet-usdc-v1",
        )
        self.assertEqual(len(binding), 32)
        with self.assertRaisesRegex(ValueError, "Solana genesis differs from route ID"):
            rb.route_binding(
                private_genesis,
                self.vault.pubkey(),
                chain_id=new_chain,
                pftl_genesis=new_pftl_genesis,
                route_id="solana-mainnet-usdc-v1",
            )


if __name__ == "__main__":
    unittest.main()
