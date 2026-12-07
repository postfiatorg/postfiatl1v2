"""Offline regression tests for RC1/RC2 watcher, deposit index, and governed vkey selection."""

import hashlib
import importlib.util
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

OPS_LIVE = Path(__file__).resolve().parent
REPO = OPS_LIVE.parents[1]
RELAY_DIR = REPO / "tools/pfusdc-sol-relay"
sys.path.insert(0, str(OPS_LIVE))
sys.path.insert(0, str(RELAY_DIR))

from solders.pubkey import Pubkey  # noqa: E402
import source  # noqa: E402


def _b58(raw: bytes) -> str:
    alphabet = source.ALPHABET
    number, out = int.from_bytes(raw, "big"), ""
    while number:
        number, rest = divmod(number, 58)
        out = alphabet[rest] + out
    return "1" * (len(raw) - len(raw.lstrip(b"\0"))) + out


def _load_relay_service_with_stubs(tmp: Path, manifest_path: Path):
    """Load ops/sol-live/relay-service.py without touching live state directories."""
    live_stub = types.ModuleType("live")
    live_stub.ASSET = "aa" * 32
    live_stub.CHAIN = b"postfiat-test"
    live_stub.ISSUER = "pf" + "01" * 32
    live_stub.INSTANCE = "mainnet"
    live_stub.SHARED_STATE = tmp / "shared"
    live_stub.KEY = str(tmp / "key")
    live_stub.NODE = "http://127.0.0.1:0"
    live_stub.PEERS = [["127.0.0.1", 9200]]
    live_stub.PFTL_GENESIS = bytes([0xCC]) * 48
    live_stub.ROOT = REPO
    live_stub.STATE = tmp / "state"
    live_stub.read = lambda path: __import__("json").loads(Path(path).read_text())

    def _save(path, value):
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(__import__("json").dumps(value))

    live_stub.save = _save
    live_stub.sol = lambda *args, **kwargs: None

    profile_stub = types.ModuleType("profile")
    profile_stub.CAPTURE = tmp / "capture"
    profile_stub.MANIFEST = manifest_path
    profile_stub.table = lambda prior: b""

    with mock.patch.dict(sys.modules, {"live": live_stub, "profile": profile_stub}):
        # Reload deposit_index bound to live_stub
        sys.modules.pop("deposit_index", None)
        import deposit_index

        spec = importlib.util.spec_from_file_location(
            "relay_service_under_test", OPS_LIVE / "relay-service.py"
        )
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return live_stub, deposit_index, mod


class RelayWatcherRc2Test(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.elf_dir = self.tmp / "manifest_dir" / "elf"
        self.elf_dir.mkdir(parents=True)
        self.manifest = self.tmp / "manifest_dir" / "program-info.json"
        self.v3_deposit_vkey = "0x" + "aa" * 32
        self.keys_vkey = "0x" + "bb" * 32
        self.handoff_vkey = "0x" + "cc" * 32
        entries = []
        for kind, name, vkey in [
            ("aggregate", "agg", self.v3_deposit_vkey),
            ("key_table", "kt", self.keys_vkey),
            ("handoff", "ho", self.handoff_vkey),
        ]:
            p = self.elf_dir / name
            data = f"elf-{name}".encode()
            p.write_bytes(data)
            entries.append(
                {
                    "kind": kind,
                    "elf_path": f"elf/{name}",
                    "elf_sha256": hashlib.sha256(data).hexdigest(),
                    "program_vkey": vkey,
                }
            )
        self.manifest.write_text(__import__("json").dumps({"programs": entries}))
        self.live_stub, self.deposit_index, self.relay_service = (
            _load_relay_service_with_stubs(self.tmp, self.manifest)
        )

    def _mock_block(self, slot, sig, vault_hex, receipt_pubkey, recipient_bytes):
        nonce = bytes([0x55]) * 32
        ix_data = bytes([1]) + (5_000_000).to_bytes(8, "little") + recipient_bytes + nonce
        keys = [_b58(bytes([i + 1]) * 32) for i in range(8)]
        keys[5] = str(receipt_pubkey)
        keys.append(_b58(bytes.fromhex(vault_hex)))
        return {
            "transactions": [
                {
                    "transaction": {
                        "signatures": [sig],
                        "message": {
                            "accountKeys": keys,
                            "recentBlockhash": keys[0],
                            "instructions": [
                                {
                                    "programIdIndex": 8,
                                    "accounts": list(range(8)),
                                    "data": _b58(ix_data),
                                }
                            ],
                        },
                    },
                    "meta": {"err": None},
                }
            ]
        }

    def test_rc2_only_slot_creates_and_runs_job_before_cursor_advances(self):
        vault = "11" * 32
        slot = 420
        sig = _b58(bytes([7]) * 64)
        receipt_key = Pubkey.from_bytes(bytes([0x66]) * 32)
        events = [{"address": str(receipt_key), "tag": "PFSOLRC2"}]
        block = self._mock_block(slot, sig, vault, receipt_key, bytes([0xAB]) * 32)

        order = []
        checkpoint = self.tmp / "cursor.json"
        cursor = {"slot": slot - 1, "epoch": 10, "ranks": 400}

        class FakeRelay:
            def create(self, kind, ref):
                self.assert_cursor_not_advanced()
                order.append(("create", kind, ref))
                return (self_tmp / "job", True)

            def run(self, job):
                self.assert_cursor_not_advanced()
                order.append(("run", str(job)))
                return {"status": "accepted"}

            def assert_cursor_not_advanced(self):
                assert cursor["slot"] == slot - 1
                assert not checkpoint.exists()

        self_tmp = self.tmp
        cfg = {"vault_program": vault}
        with mock.patch.object(self.deposit_index, "sol", return_value=block):
            ok = self.relay_service.process_slot(
                cfg,
                FakeRelay(),
                cursor,
                checkpoint,
                "http://rpc.test",
                self.tmp / "archive",
                self.tmp / "state",
                slot,
                {"epoch": 10, "events": events},
            )
        self.assertTrue(ok)
        self.assertEqual(order, [("create", "deposit", sig), ("run", str(self.tmp / "job"))])
        self.assertEqual(cursor["slot"], slot)
        self.assertEqual(self.live_stub.read(checkpoint)["slot"], slot)

    def test_rc2_failure_does_not_advance_cursor(self):
        vault = "11" * 32
        slot = 421
        sig = _b58(bytes([8]) * 64)
        receipt_key = Pubkey.from_bytes(bytes([0x67]) * 32)
        events = [{"address": str(receipt_key), "tag": "PFSOLRC2"}]
        block = self._mock_block(slot, sig, vault, receipt_key, bytes([0xAB]) * 32)
        checkpoint = self.tmp / "cursor-fail.json"
        cursor = {"slot": slot - 1, "epoch": 10, "ranks": 400}

        class FailingRelay:
            def create(self, kind, ref):
                return (self.tmp / "job", True)

            def run(self, job):
                raise RuntimeError("prover unavailable")

        relay = FailingRelay()
        relay.tmp = self.tmp
        with mock.patch.object(self.deposit_index, "sol", return_value=block):
            with self.assertRaisesRegex(RuntimeError, "prover unavailable"):
                self.relay_service.process_slot(
                    {"vault_program": vault},
                    relay,
                    cursor,
                    checkpoint,
                    "http://rpc.test",
                    self.tmp / "archive",
                    self.tmp / "state",
                    slot,
                    {"epoch": 10, "events": events},
                )
        self.assertEqual(cursor["slot"], slot - 1)
        self.assertFalse(checkpoint.exists())

    def test_deposits_at_handles_both_rc1_and_rc2(self):
        vault = "11" * 32
        for tag, rlen, slot in [("PFSOLRC1", 20, 501), ("PFSOLRC2", 32, 502)]:
            sig = _b58(bytes([slot % 200]) * 64)
            receipt_key = Pubkey.from_bytes(bytes([slot % 200]) * 32)
            events = [{"address": str(receipt_key), "tag": tag}]
            block = self._mock_block(slot, sig, vault, receipt_key, bytes([0x33]) * rlen)
            with mock.patch.object(self.deposit_index, "sol", return_value=block):
                sigs = self.deposit_index.deposits_at(
                    self.tmp / f"state-{tag}", "http://rpc.test", vault, slot, events
                )
            self.assertEqual(sigs, [sig])

    def _activation(self, deposit_vkey):
        return {
            "profile_hash": "99" * 48,
            "tx_id": "88" * 32,
            "validators": [{"root": "77" * 32}],
            "profile": {
                "route_id": "solana-mainnet-usdc-v1",
                "vault_address": "11" * 32,
                "verifier_program_vkey": deposit_vkey,
                "solana": {
                    "recorder_program": "22" * 32,
                    "route_binding": "33" * 32,
                    "genesis_hash": "44" * 32,
                    "handoff_program_vkey": self.handoff_vkey,
                    "anchor": {"epoch": 10},
                },
            },
        }

    def test_configure_selects_rc2_for_v3_manifest_and_preserves_legacy_rc1_vkey(self):
        cfg_v3 = self.relay_service.configure(
            self._activation(self.v3_deposit_vkey), "http://rpc.test"
        )
        self.assertEqual(cfg_v3["deposit_vkey"], self.v3_deposit_vkey)
        self.assertEqual(cfg_v3["deposit_receipt_format"], "rc2")

        legacy_vkey = "0x00503a8b7322a326ebd7a347b388641c9916e573328ba7f665808d7627a932f6"
        with mock.patch.dict(
            "os.environ",
            {"SOL_LEGACY_PROVER_SOCKET": "/run/legacy.sock", "SOL_LEGACY_DEPOSIT_ELF": ""},
            clear=False,
        ):
            cfg_legacy = self.relay_service.configure(
                self._activation(legacy_vkey), "http://rpc.test"
            )
        self.assertEqual(cfg_legacy["deposit_vkey"], legacy_vkey)
        self.assertEqual(cfg_legacy["deposit_vkey_pending"], self.v3_deposit_vkey)
        self.assertEqual(cfg_legacy["deposit_receipt_format"], "rc1")
        self.assertEqual(cfg_legacy["deposit_elf"], "")
        self.assertEqual(cfg_legacy["legacy_prover_socket"], "/run/legacy.sock")

        archived_vkey = "0x00d6660363b12c0f79e50ca5ec8217db5c852e3b24a4ffa2ae62a38bad5c2c77"
        cfg_archived = self.relay_service.configure(
            self._activation(archived_vkey), "http://rpc.test"
        )
        self.assertEqual(cfg_archived["deposit_vkey"], archived_vkey)
        self.assertEqual(cfg_archived["deposit_receipt_format"], "rc1")
        self.assertEqual(cfg_archived["deposit_elf"], "")

        with mock.patch.dict(
            "os.environ",
            {
                "SOL_LEGACY_PROVER_SOCKET": cfg_v3["prover_socket"],
                "SOL_LEGACY_DEPOSIT_ELF": "",
            },
            clear=False,
        ):
            with self.assertRaisesRegex(ValueError, "distinct from RC2 prover_socket"):
                self.relay_service.configure(
                    self._activation(legacy_vkey), "http://rpc.test"
                )

        with self.assertRaisesRegex(ValueError, "governed deposit vkey"):
            self.relay_service.configure(
                self._activation("0x" + "ff" * 32), "http://rpc.test"
            )


if __name__ == "__main__":
    unittest.main()
