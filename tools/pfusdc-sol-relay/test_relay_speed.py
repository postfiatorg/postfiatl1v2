"""Relay steps before the proof: source lookups and the native check.

Fakes only: no Solana RPC, no prover, no host binary. Run from the repository root with
`python3 -m unittest discover -s tools/pfusdc-sol-relay -p 'test_*.py'`.
"""

import hashlib
import io
import json
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
import threading
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import jobs  # noqa: E402
import prover  # noqa: E402
import source  # noqa: E402
from storage import Invalid, load, save  # noqa: E402

ALPHABET = source.ALPHABET
SIG = "5" * 88
VAULT = "11" * 32


def b58(raw):
    number, out = int.from_bytes(raw, "big"), ""
    while number:
        number, rest = divmod(number, 58)
        out = ALPHABET[rest] + out
    return "1" * (len(raw) - len(raw.lstrip(b"\0"))) + out


GENESIS = "22" * 32


def transaction(slot=7):
    """A finalized getTransaction result with one deposit to VAULT."""
    data = bytes([1]) + (5).to_bytes(8, "little") + bytes(20) + bytes(32)
    keys = [b58(bytes([i + 1]) * 32) for i in range(8)] + [b58(bytes.fromhex(VAULT))]
    return {
        "slot": slot,
        "transaction": {
            "signatures": [SIG],
            "message": {
                "accountKeys": keys,
                "recentBlockhash": keys[0],
                "instructions": [{"programIdIndex": 8, "accounts": list(range(8)), "data": b58(data)}],
            },
        },
        "meta": {"err": None},
    }


class FakeRpc:
    """Solana JSON-RPC by method: a list of replies (None, a result or an exception) per method."""

    def __init__(self, **replies):
        self.replies = replies
        self.calls = []

    def __call__(self, config, method, params):
        self.calls.append(method)
        queue = self.replies[method]
        reply = queue.pop(0) if len(queue) > 1 else queue[0]
        if isinstance(reply, Exception):
            raise reply
        return reply


def too_many_requests():
    return urllib.error.HTTPError("https://rpc", 429, "Too Many Requests", {}, io.BytesIO(b""))


class LocateTest(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.cfg = {
            "solana_rpc": "https://rpc.example",
            "solana_genesis_hash": GENESIS,
            "vault_program": VAULT,
            "archived_transactions": str(self.dir / "finalized-transactions"),
        }
        (self.dir / "finalized-transactions").mkdir()
        self.sleeps = []
        getattr(source, "GENESIS_CHECKED", set()).clear()
        patcher = mock.patch.object(source.time, "sleep", self.sleeps.append)
        patcher.start()
        self.addCleanup(patcher.stop)

    def locate(self, rpc):
        with mock.patch.object(source, "rpc", rpc):
            return source.locate(self.cfg, "deposit", SIG)

    def test_held_transaction_and_checked_genesis_need_no_public_rpc_call(self):
        first = FakeRpc(getTransaction=[transaction()], getGenesisHash=[b58(bytes.fromhex(GENESIS))])
        self.locate(first)
        # The relay loop already holds the next deposit's finalized transaction.
        save(self.dir / "finalized-transactions" / (SIG + ".json"), transaction(slot=9))
        again = FakeRpc(getTransaction=[AssertionError("refetched")], getGenesisHash=[AssertionError("refetched")])
        self.assertEqual(self.locate(again)["slot"], 9)
        self.assertEqual(again.calls, [])

    def test_genesis_is_read_once_per_process_and_rpc(self):
        rpc = FakeRpc(getTransaction=[transaction()], getGenesisHash=[b58(bytes.fromhex(GENESIS))])
        self.locate(rpc)
        (self.dir / "finalized-transactions" / (SIG + ".json")).unlink()
        self.locate(rpc)
        self.assertEqual(rpc.calls.count("getGenesisHash"), 1)
        self.assertEqual(rpc.calls.count("getTransaction"), 2)

    def test_a_held_transaction_still_checks_the_rpc_genesis_once(self):
        save(self.dir / "finalized-transactions" / (SIG + ".json"), transaction())
        rpc = FakeRpc(getTransaction=[AssertionError("refetched")], getGenesisHash=[b58(bytes(32))])
        with self.assertRaisesRegex(Invalid, "genesis differs"):
            self.locate(rpc)

    def test_null_results_back_off_up_to_a_cap(self):
        rpc = FakeRpc(getTransaction=[None] * 7 + [transaction()], getGenesisHash=[b58(bytes.fromhex(GENESIS))])
        self.assertEqual(self.locate(rpc)["slot"], 7)
        first, cap = source.NULL_POLL_FIRST_SECONDS, source.NULL_POLL_MAX_SECONDS
        self.assertEqual(self.sleeps, [min(first * 2**i, cap) for i in range(7)])
        self.assertEqual(self.sleeps[-1], cap)
        # The method limit is 40 calls per 10 s; the poll stays far below it.
        self.assertGreaterEqual(first, 0.5)

    def test_rate_limited_poll_backs_off_instead_of_crashing(self):
        limited = RuntimeError("Solana getTransaction failed: {'code': 429, 'message': 'Too many requests'}")
        rpc = FakeRpc(
            getTransaction=[too_many_requests(), None, limited, transaction()],
            getGenesisHash=[b58(bytes.fromhex(GENESIS))],
        )
        self.assertEqual(self.locate(rpc)["slot"], 7)
        self.assertEqual(len(self.sleeps), 3)

    def test_other_rpc_errors_still_fail(self):
        rpc = FakeRpc(getTransaction=[None, RuntimeError("Solana getTransaction failed: invalid param")],
                      getGenesisHash=[b58(bytes.fromhex(GENESIS))])
        with self.assertRaisesRegex(RuntimeError, "invalid param"):
            self.locate(rpc)

    def test_rate_limited_genesis_check_backs_off_instead_of_crashing(self):
        save(self.dir / "finalized-transactions" / (SIG + ".json"), transaction())
        limited = RuntimeError("Solana getGenesisHash failed: {'code': 429, 'message': 'Too many requests'}")
        rpc = FakeRpc(getTransaction=[AssertionError("refetched")],
                      getGenesisHash=[too_many_requests(), limited, b58(bytes.fromhex(GENESIS))])
        self.assertEqual(self.locate(rpc)["slot"], 7)
        self.assertEqual(rpc.calls, ["getGenesisHash"] * 3)
        self.assertEqual(len(self.sleeps), 2)


class NativeCheckTest(unittest.TestCase):
    """The host's native check runs while the proof is requested and still gates the submit."""

    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        cfg = {"state": str(self.dir / "state"), "ledger": "stub", "anchor": {}, "prover": "warm",
               "deposit_vkey": "0x01", "profile_hash": "H"}
        self.relay = jobs.Relay(cfg)
        self.job = self.relay.create("deposit", SIG)[0]
        self.events = []
        self.proof_started = threading.Event()
        self.native_error = None
        self.prove_error = None
        location = {"kind": "deposit", "slot": 7, "signature": SIG, "receipts": []}
        fakes = {
            "locate": lambda *args: location,
            "capture": lambda *args: None,
            "build": lambda cfg, location, job: (job / "witness.bin").write_bytes(b"witness"),
            "native_journal": self.native,
            "journal": lambda public: {},
            "bind": lambda location, decoded: [],
            "prove": self.prove,
        }
        for name, fake in fakes.items():
            patcher = mock.patch.object(jobs, name, fake)
            patcher.start()
            self.addCleanup(patcher.stop)

    def native(self, cfg, kind, job):
        self.events.append("native start")
        overlapped = self.proof_started.wait(2)
        self.events.append("native end" if overlapped else "native end before proof")
        if self.native_error:
            raise self.native_error
        (job / "native.bin").write_bytes(b"journal")
        return b"journal"

    def prove(self, cfg, kind, job, native=None):
        self.events.append("proof start")
        self.proof_started.set()
        if self.prove_error:
            raise self.prove_error
        (job / "public.bin").write_bytes(b"journal")
        (job / "proof.bin").write_bytes(b"proof")
        save(job / "prover-timing.json", {})
        if native is not None:
            native()  # the warm prover compares its journal with the native one here
        if (job / "public.bin").read_bytes() != (job / "native.bin").read_bytes():
            raise Invalid("warm prover journal differs from native verification")
        return "warm"

    def run_job(self):
        return self.relay.run(self.job, proof_only=True)

    def test_native_check_runs_while_the_proof_is_requested(self):
        state = self.run_job()
        self.assertIn("proof_done", state["timings"])
        self.assertIn("native end", self.events)
        self.assertNotIn("native end before proof", self.events)

    def test_native_refusal_blocks_the_submit_whatever_the_proof_says(self):
        self.native_error = Invalid("native verifier refused captured witness")
        with self.assertRaisesRegex(Invalid, "native verifier refused"):
            self.run_job()
        state = load(self.job / "job.json")
        self.assertEqual(state["status"], "failed")
        self.assertFalse(state["retryable"])
        self.assertNotIn("proof_done", state["timings"])
        # A proof whose witness the native check refused is never offered to other deposits.
        self.assertEqual(list((self.relay.root / "proof-cache").glob("*/complete")), [])

    def test_native_refusal_wins_over_a_failed_proof(self):
        self.native_error = Invalid("native verifier refused captured witness")
        self.prove_error = RuntimeError("prover socket refused")
        with self.assertRaisesRegex(Invalid, "native verifier refused"):
            self.run_job()
        self.assertFalse(load(self.job / "job.json")["retryable"])

    def test_route_binding_from_the_native_journal_still_gates(self):
        self.relay.cfg["route_binding"] = "ff" * 32
        with self.assertRaisesRegex(Invalid, "vault binding differs"):
            self.run_job()
        self.assertNotIn("proof_done", load(self.job / "job.json")["timings"])

    def test_signing_preparation_waits_for_the_native_journal(self):
        # The signing preparation starts before the proof stage and reads native.bin, which the
        # native check now writes during the proof. It must wait for it, not crash the relay.
        class Reached(Exception):
            pass

        def prepare(kind, path, generation):
            (path / "native.bin").read_bytes()
            raise Reached()

        self.relay.cfg["warm_signer"] = "signer"
        self.relay.ledger.pool = ThreadPoolExecutor(2)
        self.addCleanup(self.relay.ledger.pool.shutdown)
        self.relay.ledger.prepare = prepare
        with mock.patch.object(jobs, "journal", lambda public: {"slot": 7, "block_id": "b"}):
            with self.assertRaises(Reached):
                self.relay.run(self.job)

    def test_a_cached_proof_reaches_the_job_only_after_the_native_check(self):
        self.run_job()
        # Another deposit in the same block has the same witness and hits the proof cache.
        job = self.relay.create("deposit", "6" * 88)[0]
        self.native_error = Invalid("native verifier refused captured witness")
        with self.assertRaisesRegex(Invalid, "native verifier refused"):
            self.relay.run(job, proof_only=True)
        self.assertFalse((job / "public.bin").exists())
        self.assertFalse((job / "proof.bin").exists())


class WarmProveTest(unittest.TestCase):
    def test_warm_prove_waits_for_the_native_check_before_comparing(self):
        job = Path(tempfile.mkdtemp())
        (job / "witness.bin").write_bytes(b"witness")
        cfg = {"deposit_elf": "elf", "deposit_vkey": "0x01", "prover": "warm", "prover_socket": "sock", "host": "host"}

        def run(argv, check):
            report = {
                "witness_sha256": hashlib.sha256(b"witness").hexdigest(),
                "public_values": list(b"journal"),
                "proof_hex": "00",
                "program_vkey": "0x01",
            }
            Path(argv[-1]).write_text(json.dumps(report))

        def native():
            (job / "native.bin").write_bytes(b"journal")

        with mock.patch.object(prover.subprocess, "run", run), mock.patch.object(prover, "verify"):
            self.assertEqual(prover.prove(cfg, "deposit", job, native=native), "warm")
        self.assertEqual((job / "public.bin").read_bytes(), b"journal")


class RootRecipientFormatTest(unittest.TestCase):
    def _journal(self, magic, *, recipient_bytes, slot=1011, tip=None):
        out = bytearray(magic)
        out.extend(bytes([4]) * 32)
        out.extend((600).to_bytes(16, "little"))
        out.append(1)
        out.extend(slot.to_bytes(8, "little"))
        out.extend(bytes([3]) * 32)
        out.extend((50093).to_bytes(2, "little"))
        out.extend(bytes([6]) * 64)
        out.extend(bytes.fromhex(VAULT))
        out.extend(bytes([8]) * 32)
        out.extend((1).to_bytes(4, "little"))
        out.extend((1).to_bytes(4, "little"))
        out.extend(bytes([9]) * 32)  # deposit_id
        out.extend(bytes([6]) * 32)  # receipt_address (keys[5] in transaction())
        out.extend(recipient_bytes)
        out.extend((5_000_000).to_bytes(8, "little"))
        out.extend(bytes([12]) * 32)  # nonce
        out.extend(bytes([1]) * 32)  # depositor (keys[0] in transaction())
        if tip is not None:
            out.extend(tip.to_bytes(8, "little"))
        return bytes(out)

    def test_v3_32_byte_deposit_location_and_bind(self):
        recipient = bytes([0xAB]) * 32
        nonce = bytes([12]) * 32
        data = bytes([1]) + (5_000_000).to_bytes(8, "little") + recipient + nonce
        keys = [b58(bytes([i + 1]) * 32) for i in range(8)] + [b58(bytes.fromhex(VAULT))]
        tx = {
            "slot": 1011,
            "transaction": {
                "signatures": [SIG],
                "message": {
                    "accountKeys": keys,
                    "recentBlockhash": keys[0],
                    "instructions": [{"programIdIndex": 8, "accounts": list(range(8)), "data": b58(data)}],
                },
            },
            "meta": {"err": None},
        }
        loc = source.deposit_location(tx, SIG, VAULT)
        self.assertEqual(loc["receipts"][0]["pftl_recipient"], "pf" + recipient.hex())
        self.assertEqual(loc["receipts"][0]["nonce"], nonce.hex())

        pub = source.journal(self._journal(b"PFSOLDP3", recipient_bytes=recipient))
        self.assertEqual(pub["receipts"][0]["pftl_recipient"], "pf" + recipient.hex())
        self.assertEqual(pub["receipts"][0]["amount_atoms"], "5000000")
        selected = source.bind(loc, pub)
        self.assertEqual(len(selected), 1)
        self.assertEqual(selected[0]["pftl_recipient"], "pf" + recipient.hex())

        pub_anc = source.journal(self._journal(b"PFSOLDP4", recipient_bytes=recipient, tip=1101))
        self.assertEqual(pub_anc["certificate_slot"], 1101)
        self.assertEqual(pub_anc["receipts"][0]["pftl_recipient"], "pf" + recipient.hex())

    def test_legacy_and_v3_journal_lengths_are_strictly_separated(self):
        legacy = self._journal(b"PFSOLDP1", recipient_bytes=bytes([0x11]) * 20)
        decoded_legacy = source.journal(legacy)
        self.assertEqual(decoded_legacy["receipts"][0]["pftl_recipient"], "pf" + "11" * 20)

        legacy_anc = self._journal(b"PFSOLDP2", recipient_bytes=bytes([0x11]) * 20, tip=1101)
        self.assertEqual(source.journal(legacy_anc)["certificate_slot"], 1101)

        with self.assertRaises(Invalid):
            source.journal(self._journal(b"PFSOLDP3", recipient_bytes=bytes([0x11]) * 20))
        with self.assertRaises(Invalid):
            source.journal(self._journal(b"PFSOLDP1", recipient_bytes=bytes([0x11]) * 32))
        with self.assertRaises(Invalid):
            source.journal(self._journal(b"PFSOLDP4", recipient_bytes=bytes([0x11]) * 32, tip=1011))

    def test_native_journal_selects_legacy_rc1_or_rc2_verifier_and_enforces_magic(self):
        legacy_vkey = "0x00503a8b7322a326ebd7a347b388641c9916e573328ba7f665808d7627a932f6"
        v3_vkey = "0x0008c4d8abed7c608aec72b44bd29c6aceac9ea850619af9c68b55e3e21aef27"
        self.assertEqual(prover.host_kind({"deposit_vkey": legacy_vkey}, "deposit"), "deposit-legacy-v1")
        self.assertEqual(
            prover.host_kind({"deposit_vkey": legacy_vkey, "deposit_receipt_format": "rc1"}, "deposit"),
            "deposit-legacy-v1",
        )
        self.assertEqual(
            prover.host_kind({"deposit_vkey": v3_vkey, "deposit_receipt_format": "rc2"}, "deposit"),
            "deposit",
        )
        self.assertEqual(prover.host_kind({"deposit_vkey": v3_vkey}, "deposit"), "deposit")

        # Verify native_journal passes the selected kind to the host inspect command.
        job = Path(tempfile.mkdtemp())
        (job / "witness.bin").write_bytes(b"w")
        seen = []

        def fake_run(argv, check):
            seen.append(argv)
            Path(argv[4]).write_bytes(b"out")

        with mock.patch.object(prover.subprocess, "run", fake_run):
            prover.native_journal({"host": "host", "deposit_receipt_format": "rc1"}, "deposit", job)
            prover.native_journal({"host": "host", "deposit_receipt_format": "rc2"}, "deposit", job)
        self.assertEqual(seen[0][1:3], ["inspect", "deposit-legacy-v1"])
        self.assertEqual(seen[1][1:3], ["inspect", "deposit"])

        # Strict journal magic check in Relay.run refuses cross-format native journals.
        for fmt, vkey, bad_journal, expected_msg in [
            ("rc1", legacy_vkey, self._journal(b"PFSOLDP3", recipient_bytes=bytes([0xAB]) * 32), "legacy RC1 route"),
            ("rc2", v3_vkey, self._journal(b"PFSOLDP1", recipient_bytes=bytes([0x11]) * 20), "root RC2 route"),
        ]:
            work = Path(tempfile.mkdtemp())
            cfg = {
                "state": str(work / "state"),
                "ledger": "stub",
                "anchor": {},
                "prover": "cpu",
                "deposit_vkey": vkey,
                "deposit_receipt_format": fmt,
                "profile_hash": "H",
            }
            relay = jobs.Relay(cfg)
            jpath = relay.create("deposit", SIG)[0]
            location = {"kind": "deposit", "slot": 1011, "signature": SIG, "receipts": []}
            with (
                mock.patch.object(jobs, "locate", lambda *a: location),
                mock.patch.object(jobs, "capture", lambda *a: None),
                mock.patch.object(jobs, "build", lambda c, l, p: (p / "witness.bin").write_bytes(b"w")),
                mock.patch.object(jobs, "native_journal", lambda c, k, p: bad_journal),
            ):
                with self.assertRaisesRegex(Invalid, expected_msg):
                    relay.run(jpath, proof_only=True)

    def test_cold_cache_proving_routes_rc2_and_legacy_rc1_safely(self):
        rc2_vkey = "0x0008c4d8abed7c608aec72b44bd29c6aceac9ea850619af9c68b55e3e21aef27"
        rc1_agg_vkey = "0x00503a8b7322a326ebd7a347b388641c9916e573328ba7f665808d7627a932f6"
        rc1_mono_vkey = "0x00261c92add760ef9bdb5e396780a70d473aa5cf967918af128da12a8a650226"
        rc1_archived_vkey = "0x00d6660363b12c0f79e50ca5ec8217db5c852e3b24a4ffa2ae62a38bad5c2c77"

        def run_cold_cache(cfg_overrides, journal_bytes):
            work = Path(tempfile.mkdtemp())
            cfg = {
                "state": str(work / "state"),
                "ledger": "stub",
                "anchor": {},
                "prover": "warm",
                "prover_socket": "/run/rc2-warm.sock",
                "host": "/bin/mock-host",
                "deposit_elf": "/elf/rc2-agg",
                "profile_hash": "H",
                **cfg_overrides,
            }
            relay = jobs.Relay(cfg)
            jpath = relay.create("deposit", SIG)[0]
            location = {"kind": "deposit", "slot": 1011, "signature": SIG, "receipts": []}
            calls = []

            def fake_subprocess_run(argv, check=False, env=None):
                calls.append(argv)
                if argv[0] == "python3":
                    # Warm prover client: [python3, prove.py, socket, mode, groth16, witness, response]
                    report = {
                        "witness_sha256": hashlib.sha256(b"w").hexdigest(),
                        "public_values": list(journal_bytes),
                        "proof_hex": "00",
                        "program_vkey": cfg["deposit_vkey"],
                    }
                    Path(argv[6]).write_text(json.dumps(report))
                elif argv[1] == "prove":
                    # Host CPU prove: [host, prove, elf, witness, groth16, out_dir, host_kind]
                    out_dir = Path(argv[5])
                    (out_dir / "proof.bin").write_bytes(b"\x00")
                    (out_dir / "public.bin").write_bytes(journal_bytes)
                    (out_dir / "vkey").write_text(cfg["deposit_vkey"])
                elif argv[1] == "inspect":
                    Path(argv[4]).write_bytes(journal_bytes)

            with (
                mock.patch.object(jobs, "locate", lambda *a: location),
                mock.patch.object(jobs, "capture", lambda *a: None),
                mock.patch.object(jobs, "build", lambda c, l, p: (p / "witness.bin").write_bytes(b"w")),
                mock.patch.object(prover.subprocess, "run", fake_subprocess_run),
                mock.patch.object(prover, "verify", lambda *a: None),
            ):
                # Proof cache is empty before run.
                self.assertEqual(list((relay.root / "proof-cache").glob("*")), [])
                state = relay.run(jpath, proof_only=True)
            return state, calls

        rc2_journal = self._journal(b"PFSOLDP3", recipient_bytes=bytes([0xAB]) * 32)
        rc1_journal = self._journal(b"PFSOLDP1", recipient_bytes=bytes([0x11]) * 20)

        # 1. RC2 cold cache -> RC2 warm socket with parallel mode + native inspect deposit.
        state, calls = run_cold_cache(
            {"deposit_vkey": rc2_vkey, "deposit_receipt_format": "rc2"}, rc2_journal
        )
        self.assertIn("proof_done", state["timings"])
        warm_calls = [c for c in calls if c[0] == "python3"]
        inspect_calls = [c for c in calls if c[0] == "/bin/mock-host" and c[1] == "inspect"]
        self.assertEqual((warm_calls[0][2], warm_calls[0][3]), ("/run/rc2-warm.sock", "parallel"))
        self.assertEqual(inspect_calls[0][2], "deposit")

        # 2. RC1 aggregate cold cache WITH legacy_prover_socket -> routes to legacy socket (never RC2 socket).
        state, calls = run_cold_cache(
            {
                "deposit_vkey": rc1_agg_vkey,
                "deposit_receipt_format": "rc1",
                "legacy_prover_socket": "/run/rc1-legacy.sock",
            },
            rc1_journal,
        )
        self.assertIn("proof_done", state["timings"])
        warm_calls = [c for c in calls if c[0] == "python3"]
        inspect_calls = [c for c in calls if c[0] == "/bin/mock-host" and c[1] == "inspect"]
        self.assertEqual((warm_calls[0][2], warm_calls[0][3]), ("/run/rc1-legacy.sock", "parallel"))
        self.assertEqual(inspect_calls[0][2], "deposit-legacy-v1")

        # 3. RC1 aggregate cold cache WITHOUT legacy_prover_socket -> fails closed, never calls RC2 warm socket.
        with self.assertRaisesRegex(Invalid, "legacy_prover_socket"):
            run_cold_cache(
                {"deposit_vkey": rc1_agg_vkey, "deposit_receipt_format": "rc1", "deposit_elf": ""},
                rc1_journal,
            )

        # 4. RC1 monolithic cold cache WITH legacy_deposit_elf -> routes to CPU host prove deposit-legacy-v1 (never RC2 warm socket).
        state, calls = run_cold_cache(
            {
                "deposit_vkey": rc1_mono_vkey,
                "deposit_receipt_format": "rc1",
                "deposit_elf": "",
                "legacy_deposit_elf": "/elf/rc1-mono",
            },
            rc1_journal,
        )
        self.assertIn("proof_done", state["timings"])
        self.assertEqual([c for c in calls if c[0] == "python3"], [])
        prove_calls = [c for c in calls if c[0] == "/bin/mock-host" and c[1] == "prove"]
        self.assertEqual((prove_calls[0][2], prove_calls[0][6]), ("/elf/rc1-mono", "deposit-legacy-v1"))

        # 5. RC1 monolithic (archived DP1 key) WITH legacy_prover_socket -> uses monolithic "deposit" mode, not "parallel".
        state, calls = run_cold_cache(
            {
                "deposit_vkey": rc1_archived_vkey,
                "deposit_receipt_format": "rc1",
                "legacy_prover_socket": "/run/rc1-mono.sock",
            },
            rc1_journal,
        )
        self.assertIn("proof_done", state["timings"])
        warm_calls = [c for c in calls if c[0] == "python3"]
        self.assertEqual((warm_calls[0][2], warm_calls[0][3]), ("/run/rc1-mono.sock", "deposit"))

        # 6. RC1 monolithic WITHOUT legacy ELF or legacy socket -> fails closed, never calls RC2 warm socket.
        with self.assertRaisesRegex(Invalid, "legacy_deposit_elf or legacy_prover_socket"):
            run_cold_cache(
                {"deposit_vkey": rc1_archived_vkey, "deposit_receipt_format": "rc1", "deposit_elf": ""},
                rc1_journal,
            )

        # 7. RC1 aggregate WITH legacy_prover_socket == RC2 prover_socket -> fails closed.
        with self.assertRaisesRegex(Invalid, "distinct from RC2 prover_socket"):
            run_cold_cache(
                {
                    "deposit_vkey": rc1_agg_vkey,
                    "deposit_receipt_format": "rc1",
                    "legacy_prover_socket": "/run/rc2-warm.sock",
                },
                rc1_journal,
            )

        # 8. RC1 aggregate WITH ELF only (no legacy_prover_socket) -> fails closed.
        with self.assertRaisesRegex(Invalid, "legacy_prover_socket"):
            run_cold_cache(
                {
                    "deposit_vkey": rc1_agg_vkey,
                    "deposit_receipt_format": "rc1",
                    "legacy_deposit_elf": "/elf/rc1-agg",
                },
                rc1_journal,
            )

    def test_legacy_rc1_readiness_and_prover_backend_agreement(self):
        import http.client
        import socket
        import threading

        import http_api
        import prover

        rc1_agg_vkey = "0x00503a8b7322a326ebd7a347b388641c9916e573328ba7f665808d7627a932f6"
        rc1_mono_vkey = "0x00d6660363b12c0f79e50ca5ec8217db5c852e3b24a4ffa2ae62a38bad5c2c77"

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            token_file = root / "token"
            token_file.write_text("secret-token\n")
            host_file = root / "host"
            host_file.write_bytes(b"host")
            key_file = root / "key"
            key_file.write_bytes(b"key")
            elf_file = root / "legacy.elf"
            elf_file.write_bytes(b"elf")
            rc2_sock_path = root / "rc2.sock"
            legacy_sock_path = root / "legacy.sock"
            alias_sock_path = root / "rc2-alias.sock"
            alias_sock_path.symlink_to(rc2_sock_path)

            rc2_sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            legacy_sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                rc2_sock.bind(str(rc2_sock_path))
                legacy_sock.bind(str(legacy_sock_path))

                class FakeLedger:
                    def route(self):
                        return {}

                class FakeRelay:
                    def __init__(self, cfg):
                        self.cfg = cfg
                        self.route = cfg["route_id"]
                        self.ledger = FakeLedger()
                        self.jobs = root / "jobs"
                        self.jobs.mkdir(exist_ok=True)

                def check_readiness(overrides):
                    cfg = {
                        "http_token_file": str(token_file),
                        "host": str(host_file),
                        "key_file": str(key_file),
                        "ledger": "node",
                        "prover": "warm",
                        "prover_socket": str(rc2_sock_path),
                        "route_id": "solana-mainnet-usdc-v1",
                        "profile_hash": "99" * 48,
                        "deposit_receipt_format": "rc1",
                        "deposit_elf": "",
                        **overrides,
                    }
                    server, workers = http_api.make_server(FakeRelay(cfg), 0)
                    port = server.server_address[1]
                    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
                    thread.start()
                    try:
                        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
                        conn.request("GET", "/api/bridge/readiness?route=solana-mainnet-usdc-v1")
                        resp = conn.getresponse()
                        body = json.loads(resp.read())
                        conn.close()
                        return resp.status, body, cfg
                    finally:
                        server.shutdown()
                        server.server_close()
                        workers.shutdown(wait=False)
                        thread.join(timeout=2)

                # (a) Legacy aggregate + ELF-only (no legacy_prover_socket) -> 503 AND backend refusal.
                status, body, cfg = check_readiness(
                    {"deposit_vkey": rc1_agg_vkey, "legacy_deposit_elf": str(elf_file), "deposit_elf": str(elf_file)}
                )
                self.assertEqual(status, 503, body)
                self.assertFalse(body["ready"])
                with self.assertRaises(Invalid):
                    prover.legacy_rc1_deposit_backend(cfg, check_paths=False)

                # (b) Legacy aggregate + legacy_prover_socket == prover_socket (and symlink alias) -> 503 AND backend refusal.
                for same_sock in (str(rc2_sock_path), str(alias_sock_path)):
                    status, body, cfg = check_readiness(
                        {"deposit_vkey": rc1_agg_vkey, "legacy_prover_socket": same_sock}
                    )
                    self.assertEqual(status, 503, body)
                    self.assertIn("distinct", body["message"])
                    with self.assertRaisesRegex(Invalid, "distinct"):
                        prover.legacy_rc1_deposit_backend(cfg, check_paths=False)

                # (c) Legacy aggregate + distinct usable legacy_prover_socket -> 200 readiness.
                status, body, cfg = check_readiness(
                    {"deposit_vkey": rc1_agg_vkey, "legacy_prover_socket": str(legacy_sock_path)}
                )
                self.assertEqual(status, 200, body)
                self.assertTrue(body["ready"])
                self.assertEqual(
                    prover.legacy_rc1_deposit_backend(cfg, check_paths=True),
                    ("warm", str(legacy_sock_path), "parallel", ""),
                )

                # (d) Legacy monolithic + ELF-only -> 200; same-as-RC2 socket -> 503.
                status, body, cfg = check_readiness(
                    {"deposit_vkey": rc1_mono_vkey, "legacy_deposit_elf": str(elf_file)}
                )
                self.assertEqual(status, 200, body)
                self.assertEqual(
                    prover.legacy_rc1_deposit_backend(cfg, check_paths=True),
                    ("cpu", "", "", str(elf_file)),
                )
                status, body, cfg = check_readiness(
                    {
                        "deposit_vkey": rc1_mono_vkey,
                        "legacy_deposit_elf": str(elf_file),
                        "legacy_prover_socket": str(rc2_sock_path),
                    }
                )
                self.assertEqual(status, 503, body)
                with self.assertRaisesRegex(Invalid, "distinct"):
                    prover.legacy_rc1_deposit_backend(cfg, check_paths=False)
            finally:
                rc2_sock.close()
                legacy_sock.close()


if __name__ == "__main__":
    unittest.main()
