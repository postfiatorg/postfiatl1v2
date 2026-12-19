#!/usr/bin/env python3
"""Live Option D PFSOLRC2 Solana -> postfiat-testnet-1 bridge relay + wallet HTTP API (:8187)."""

import argparse
import hashlib
import hmac
import json
import os
import re
import shlex
import socket
import struct
import subprocess
import tempfile
import threading
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from solders.pubkey import Pubkey

RELAY_ERRORS = (
    OSError,
    ValueError,
    KeyError,
    IndexError,
    TypeError,
    RuntimeError,
    subprocess.SubprocessError,
)

# All deployment-specific paths and identities stay outside the source tree.
ROOT = Path(__file__).resolve().parents[2]
BASE = Path(os.environ["SOL_RELAY_HOME"])
STATE_DIR = BASE / "wallet-state"
JOBS_DIR = STATE_DIR / "jobs"
RECEIPTS_DIR = BASE / "receipts"
TOKEN_FILE = BASE / "wallet-api-token"
RELAY_CONFIG_FILE = BASE / "wallet-relay.json"
PROVER_SOCKET = Path(os.environ["SOL_PROVER_SOCKET"])
PROVE_SCRIPT = ROOT / "tools/pfusdc-sol-ingress-host/scripts/prove.py"
CAPTURE_BIN = Path(os.environ["SOL_CAPTURE"])
INGRESS_HOST = Path(os.environ["SOL_VERIFY_HOST"])
OBSERVER_RECEIPT_SCRIPT = Path(__file__).with_name("observer-receipt.py")
ROOT_CLI = Path(os.environ["SOL_ROOT_CLI"])
EVERYDAY_KEY = Path(os.environ["SOL_SIGNER_FILE"])
OBSERVER_SSH = ["ssh", "-F", os.environ["SOL_OBSERVER_CONFIG"], "obs"]
ROUTE_ID = "solana-mainnet-usdc-v1"
CHAIN_ID = "postfiat-testnet-1"
GENESIS_HASH = os.environ["SOL_L1_GENESIS"]
ASSET_ID = os.environ["SOL_ASSET"]
SUBMITTER = os.environ["SOL_SUBMITTER"]
VAULT_HEX = os.environ["SOL_VAULT_HEX"]
OPERATOR = os.environ.get("SOL_TEST_OPERATOR")
TEST_RECIPIENT = os.environ["SOL_TEST_RECIPIENT"] if OPERATOR else None
VAULT = Pubkey.from_bytes(bytes.fromhex(VAULT_HEX))
VAULT_B58 = str(VAULT)
CUSTODY_B58 = str(Pubkey.find_program_address([b"custody"], VAULT)[0])
ROUTE_BINDING = os.environ["SOL_ROUTE_BINDING"]
MANIFEST = ROOT / "programs/pfusdc-sol-mainnet-ingress/program-info.json"
DEPOSIT_VKEY = next(
    p["program_vkey"]
    for p in json.loads(MANIFEST.read_text())["programs"]
    if p["kind"] == "aggregate"
)
SOLANA_RPCS = os.environ.get(
    "SOL_MAINNET_RPC",
    "https://api.mainnet-beta.solana.com,https://solana-rpc.publicnode.com",
).split(",")
VALIDATOR_PORTS = list(map(int, os.environ["SOL_VALIDATOR_PORTS"].split()))
HTTP_PORT = int(os.environ.get("SOL_WALLET_API_PORT", "8187"))
ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"


def b58encode(raw):
    # The capture tool parses the route binding as a Solana hash (base58), not hex.
    n = int.from_bytes(raw, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = ALPHABET[r] + out
    return ALPHABET[0] * (len(raw) - len(raw.lstrip(b"\0"))) + out


def b58decode(value, size=None):
    n = 0
    for c in value:
        idx = ALPHABET.find(c)
        if idx < 0:
            raise ValueError("invalid base58")
        n = n * 58 + idx
    raw = b"\0" * (len(value) - len(value.lstrip("1"))) + n.to_bytes(
        (n.bit_length() + 7) // 8, "big"
    )
    if size is not None and len(raw) != size:
        raise ValueError(f"expected {size} bytes, got {len(raw)}")
    return raw


def now_s():
    return time.time_ns() / 1e9


def atomic_json(path: Path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(data, separators=(",", ":")).encode() + b"\n"
    fd, tmp = tempfile.mkstemp(dir=path.parent)
    try:
        os.write(fd, raw)
        os.close(fd)
        os.replace(tmp, path)
    except Exception:
        try:
            os.close(fd)
        except OSError:
            pass
        Path(tmp).unlink(missing_ok=True)
        raise


def sol_rpc(method, params, timeout=15):
    body = json.dumps(
        {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
    ).encode()
    last_err = None
    for url in SOLANA_RPCS:
        try:
            req = urllib.request.Request(
                url,
                data=body,
                headers={
                    "Content-Type": "application/json",
                    "User-Agent": "postfiat-sol-relay/1",
                },
            )
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                payload = json.loads(resp.read().decode())
            if "error" in payload:
                raise RuntimeError(f"Solana {method}: {payload['error']}")
            return payload["result"]
        except RELAY_ERRORS as exc:
            last_err = exc
    raise RuntimeError(f"Solana RPC {method} unavailable: {last_err}")


def pftl_rpc(port, method, params=None, timeout=30):
    with socket.create_connection(("localhost", port), timeout=10) as s:
        s.settimeout(timeout)
        req = {
            "version": "postfiat-local-rpc-v1",
            "id": f"sol-{int(time.time() * 1000)}",
            "method": method,
            "params": params or {},
        }
        s.sendall((json.dumps(req) + "\n").encode())
        reply = json.loads(s.makefile().readline())
    if not reply.get("ok"):
        raise RuntimeError(f"PFTL RPC {method} :{port}: {reply.get('error')}")
    return reply["result"]


def pftl_any(method, params=None, timeout=20):
    last_err = None
    for port in VALIDATOR_PORTS:
        try:
            return pftl_rpc(port, method, params, timeout=timeout)
        except RELAY_ERRORS as exc:
            last_err = exc
    raise RuntimeError(f"All PFTL validators failed {method}: {last_err}")


def next_proposer_port():
    st = pftl_any("status", {}, timeout=8)
    h = int(st["block_height"])
    return VALIDATOR_PORTS[(h + 1) % len(VALIDATOR_PORTS)], h


def make_job_id(sig: str) -> str:
    payload = json.dumps([ROUTE_ID, "deposit", sig], separators=(",", ":")).encode()
    return "0x" + hashlib.sha256(payload).hexdigest()


def parse_deposit_tx(result, sig):
    tx, meta = result["transaction"], result["meta"]
    if tx["signatures"][0] != sig or meta is None or meta["err"] is not None:
        raise ValueError("tx signature mismatch or failed on Solana")
    msg = tx["message"]
    loaded = meta.get("loadedAddresses") or {}
    keys = msg["accountKeys"] + loaded.get("writable", []) + loaded.get("readonly", [])
    calls = list(msg["instructions"])
    for grp in meta.get("innerInstructions") or []:
        calls.extend(grp["instructions"])
    receipts = []
    for call in calls:
        if b58decode(keys[call["programIdIndex"]], 32).hex() != VAULT_HEX:
            continue
        data = (
            b58decode(call["data"])
            if call.get("data") and len(call["data"]) <= 160
            else b""
        )
        if len(call["accounts"]) != 8 or not data or data[0] != 1:
            continue
        if len(data) == 73:
            recip_bytes = data[9:41]
            nonce_bytes = data[41:73]
        else:
            continue
        addrs = [b58decode(keys[i], 32).hex() for i in call["accounts"]]
        receipts.append(
            {
                "program_id": VAULT_HEX,
                "receipt_address": addrs[5],
                "depositor": addrs[0],
                "amount_atoms": str(int.from_bytes(data[1:9], "little")),
                "pftl_recipient": "pf" + recip_bytes.hex(),
                "nonce": nonce_bytes.hex(),
            }
        )
    if not receipts:
        raise ValueError("finalized tx has no deposit instruction for this vault")
    return result["slot"], receipts


def check_prover_health():
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(6)
        sock.connect(str(PROVER_SOCKET))
        sock.sendall(b"status\n")
        sock.shutdown(socket.SHUT_WR)
        with sock.makefile("rb") as f:
            resp = json.loads(f.readline(512))
    if resp.get("error") != "expected guest mode byte_length":
        raise RuntimeError(f"unexpected prover status: {resp}")


def check_observer_slot():
    body = json.dumps(
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getSlot",
            "params": [{"commitment": "finalized"}],
        }
    )
    command = [
        "curl",
        "-fsS",
        "-m",
        "4",
        "-H",
        "content-type: application/json",
        "-d",
        body,
        "http://localhost:18899",
    ]
    run = subprocess.run(
        [*OBSERVER_SSH, shlex.join(command)],
        capture_output=True,
        text=True,
        timeout=15,
        check=True,
    )
    return int(json.loads(run.stdout)["result"])


def archived_route(port):
    """r14's generic family lookup deliberately skips Solana ingress profiles."""
    profile = json.loads(Path(os.environ["SOL_PROFILE_FILE"]).read_text())
    first = profile["activation_height"]
    digest = os.environ["SOL_PROFILE_HASH"]
    block_hash = os.environ["SOL_ACTIVATION_BLOCK"]
    status = pftl_rpc(port, "status")
    tip = status["block_height"]
    if (status["chain_id"], status["genesis_hash"]) != (
        CHAIN_ID,
        GENESIS_HASH,
    ) or tip < first:
        raise ValueError("activation missing on this chain")
    # Link the pinned activation block through the committed tip. Fail closed on
    # gaps or a new governance action affecting this Solana route.
    parent = None
    activation = None
    height = first
    while height <= tip:
        blocks = pftl_rpc(
            port, "blocks", {"from_height": height, "limit": min(16, tip - height + 1)}
        )
        if not blocks:
            raise ValueError("missing committed blocks")
        for block in blocks:
            h = block["header"]
            if (
                h["height"] != height
                or height > tip
                or (parent is not None and h["parent_hash"] != parent)
            ):
                raise ValueError("discontinuous route history")
            parent = h["block_hash"]
            if height == first and (
                parent != block_hash or h["batch_kind"] != "governance"
            ):
                raise ValueError("wrong activation block")
            height += 1
            if h["batch_kind"] != "governance":
                continue
            entries = pftl_rpc(
                port,
                "batch_archive",
                {"batch_id": h["batch_id"], "batch_kind": "governance", "limit": 2},
            )
            if (
                len(entries) != 1
                or entries[0]["batch_id"] != h["batch_id"]
                or entries[0]["batch_kind"] != "governance"
            ):
                raise ValueError("missing governance archive")
            payload = json.loads(entries[0]["payload_json"])
            if payload["batch_id"] != h["batch_id"]:
                raise ValueError("governance payload mismatch")
            for item in payload.get("vault_bridge_route_profile_activations", []):
                p = item["profile"]
                if p["route_id"] != ROUTE_ID:
                    continue
                m = item["amendment"]
                aid = m["amendment_id"]
                if (
                    activation is not None
                    or h["height"] != first
                    or p != profile
                    or m["activation_height"] != first
                    or m["chain_id"] != CHAIN_ID
                    or m["genesis_hash"] != GENESIS_HASH
                    or m["value"] != profile["route_epoch"]
                    or m["kind"] != f"vault_bridge_route_v1:{ASSET_ID}:{digest}"
                    or aid not in block["receipt_ids"]
                ):
                    raise ValueError("different or superseding Solana activation")
                rows = pftl_rpc(port, "receipts", {"tx_id": aid})
                if (
                    len(rows) != 1
                    or rows[0]["tx_id"] != aid
                    or rows[0]["accepted"] is not True
                    or rows[0]["code"] != "accepted"
                ):
                    raise ValueError("no accepted activation receipt")
                activation = aid
    if not activation or parent != status["block_tip_hash"]:
        raise ValueError("activation not linked to committed tip")
    return {
        "active": True,
        "chain_id": CHAIN_ID,
        "genesis_hash": GENESIS_HASH,
        "profile_hash": digest,
        "profile": profile,
        "governance_amendment_id": activation,
        "current_height": tip,
    }


def checked_route():
    for port in VALIDATOR_PORTS:
        try:
            report = archived_route(port)
            break
        except (OSError, RuntimeError):
            continue
    else:
        raise RuntimeError("no readable Solana activation archive")
    epoch = sol_rpc("getEpochInfo", [{"commitment": "finalized"}])
    return validate_route(report, epoch)


def validate_route(report, epoch):
    p = report["profile"]
    pins = p["solana"]
    if not (
        report["active"] is True
        and report["chain_id"] == CHAIN_ID
        and report["genesis_hash"] == GENESIS_HASH
        and p["asset_id"] == ASSET_ID
        and p["route_id"] == ROUTE_ID
        and p["vault_address"] == VAULT_HEX
        and p["token_address"]
        == bytes(
            Pubkey.from_string("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v")
        ).hex()
        and p["verifier_program_vkey"] == DEPOSIT_VKEY
        and pins["route_binding"] == ROUTE_BINDING
        and pins["genesis_hash"]
        == "45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0"
        and pins["anchor"]["epoch"] == epoch["epoch"]
        and epoch["absoluteSlot"] - epoch["slotIndex"]
        <= pins["anchor_slot"]
        <= epoch["absoluteSlot"]
        and p["activation_height"] <= report["current_height"] < p["expires_at_height"]
        and re.fullmatch("[0-9a-f]{96}", report["profile_hash"])
    ):
        raise ValueError("inactive, stale or mismatched Solana route")
    return report["profile_hash"], pins["anchor_slot"], epoch


def verify_proof(work, proof):
    witness = work / "witness.bin"
    native = work / "native.bin"
    raw = work / "proof.bin"
    if proof["program_vkey"] != DEPOSIT_VKEY:
        raise ValueError("unexpected proof program")
    subprocess.run(
        [INGRESS_HOST, "inspect", "deposit", witness, native], check=True, timeout=60
    )
    if bytes(proof["public_values"]) != native.read_bytes():
        raise ValueError("proof journal differs from the local witness")
    raw.write_bytes(bytes.fromhex(proof["proof_hex"]))
    subprocess.run(
        [INGRESS_HOST, "verify-groth16", DEPOSIT_VKEY, raw, native],
        check=True,
        timeout=60,
    )


def check_credit(journal, slot, receipts):
    # DepositPublicValues::encode and StatePublicValues::encode in the ingress guest.
    # Refuse a second credit in an operator-only run, even in the same certified slot.
    if journal[:8] not in (b"PFSOLDP3", b"PFSOLDP4") or len(journal) < 235:
        raise ValueError("unknown deposit journal")
    if struct.unpack_from("<Q", journal, 57)[0] != slot or journal[
        163:227
    ] != bytes.fromhex(VAULT_HEX + ROUTE_BINDING):
        raise ValueError("incorrect slot or vault")
    count = struct.unpack_from("<I", journal, 231)[0]
    ancestry_bytes = 8 if journal[:8] == b"PFSOLDP4" else 0
    if (
        not receipts
        or len(journal) != 235 + 168 * count + ancestry_bytes
        or (OPERATOR and count != 1)
    ):
        raise ValueError("unexpected number of credits")
    rows = [journal[i + 32 : i + 168] for i in range(235, 235 + 168 * count, 168)]
    for r in receipts:
        expected = (
            bytes.fromhex(r["receipt_address"] + r["pftl_recipient"][2:])
            + struct.pack("<Q", int(r["amount_atoms"]))
            + bytes.fromhex(r["nonce"] + r["depositor"])
        )
        if expected not in rows:
            raise ValueError("proof omits requested credit")


def confirmed_height(fin, tx_id):
    receipt = fin.get("receipt") or {}
    rows = fin.get("transaction_rows") or []
    if not (
        tx_id
        and fin.get("confirmed") is True
        and fin.get("tx_id") == tx_id
        and fin.get("chain_id") == CHAIN_ID
        and fin.get("genesis_hash") == GENESIS_HASH
        and receipt.get("tx_id") == tx_id
        and receipt.get("accepted") is True
        and len(rows) == 1
        and rows[0].get("tx_id") == tx_id
        and rows[0].get("accepted") is True
        and rows[0].get("from") == SUBMITTER
        and rows[0].get("transaction_kind") == "solana_bridge_proof_v1"
    ):
        raise ValueError("missing confirmed Solana credit")
    return rows[0]["block_height"]


class RelayDaemon:
    def __init__(self):
        STATE_DIR.mkdir(parents=True, exist_ok=True)
        JOBS_DIR.mkdir(parents=True, exist_ok=True)
        RECEIPTS_DIR.mkdir(parents=True, exist_ok=True)
        self.lock = threading.Lock()
        self.submit_lock = threading.Lock()
        self.prover_lock = threading.Lock()
        self.in_flight = set()
        self.pool = ThreadPoolExecutor(max_workers=2)
        self.health = {"ok": False, "checked_at": 0, "message": "starting"}
        self.token = TOKEN_FILE.read_text().strip()
        if not self.token:
            raise ValueError("empty relay credential")

    def refresh_health(self):
        try:
            digest, first, epoch = checked_route()
            slot = check_observer_slot()
            if abs(slot - epoch["absoluteSlot"]) > 150:
                raise ValueError("observer not caught up")
            check_prover_health()
            st = pftl_any("status", {}, timeout=8)
            atomic_json(
                RELAY_CONFIG_FILE,
                {
                    "ledger": "node",
                    "http_token_file": TOKEN_FILE.name,
                    "deposit_vkey": DEPOSIT_VKEY,
                    "vault_program": VAULT_HEX,
                    "profile_hash": digest,
                    "route_binding": ROUTE_BINDING,
                    "state": str(STATE_DIR),
                    "current_epoch": epoch["epoch"],
                },
            )
            atomic_json(STATE_DIR / "epoch.json", epoch["epoch"])
            self.health = {
                "ok": True,
                "checked_at": time.time(),
                "observer_slot": slot,
                "digest": digest,
                "first": first,
                "pftl_height": st["block_height"],
                "chain_id": st["chain_id"],
                "message": "ok",
            }
            print(
                f"[health] HEALTHY: observer_slot={slot} pftl_height={st['block_height']}",
                flush=True,
            )
        except RELAY_ERRORS as exc:
            self.health = {
                "ok": False,
                "checked_at": time.time(),
                "message": str(exc)[:200],
            }
            print(f"[health] UNHEALTHY: {exc}", flush=True)

    def job_path(self, jid: str) -> Path:
        clean = jid.removeprefix("0x")
        if not re.fullmatch(r"[0-9a-f]{64}", clean):
            raise ValueError("invalid job id")
        return JOBS_DIR / clean / "job.json"

    def load_job(self, jid: str):
        p = self.job_path(jid)
        if not p.is_file():
            return None
        return json.loads(p.read_text())

    def all_jobs(self):
        out = []
        if not JOBS_DIR.is_dir():
            return out
        for child in JOBS_DIR.iterdir():
            jf = child / "job.json"
            if jf.is_file():
                try:
                    out.append(json.loads(jf.read_text()))
                except (OSError, ValueError) as exc:
                    print(f"[jobs] unreadable state: {exc}", flush=True)
        return out

    def create_or_get(self, sig: str):
        b58decode(sig, 64)
        jid = make_job_id(sig)
        jf = self.job_path(jid)
        with self.lock:
            if jf.is_file():
                state = json.loads(jf.read_text())
                replay = True
            else:
                t = now_s()
                state = {
                    "schema": "postfiat-trustless-bridge-job-v2",
                    "ok": True,
                    "job_id": jid,
                    "request": {
                        "route_id": ROUTE_ID,
                        "kind": "deposit",
                        "reference": sig,
                        "deposit_tx_hash": sig,
                    },
                    "route_id": ROUTE_ID,
                    "source_chain_id": 0,
                    "ledger": "node",
                    "observer_attestor_enabled": False,
                    "status": "pending",
                    "retryable": True,
                    "created_at": t,
                    "updated_at_unix": t,
                    "receipts": [],
                    "stage_history": [],
                }
                atomic_json(jf, state)
                replay = False
        if state["status"] != "accepted" and state.get("retryable"):
            self.enqueue(sig)
        return state, replay

    def _stage_start(self, jid, stage, **extra):
        with self.lock:
            st = self.load_job(jid)
            t = now_s()
            st["stage_history"].append(
                {"stage": stage, "status": "running", "started_at": t}
            )
            st["status"] = "running"
            st.update(extra)
            st["updated_at_unix"] = t
            atomic_json(self.job_path(jid), st)

    def _stage_done(self, jid, stage, **extra):
        with self.lock:
            st = self.load_job(jid)
            t = now_s()
            for row in reversed(st["stage_history"]):
                if row["stage"] == stage and row["status"] == "running":
                    row["status"] = "completed"
                    row["ended_at"] = t
                    break
            st.update(extra)
            st["updated_at_unix"] = t
            atomic_json(self.job_path(jid), st)

    def _stage_fail(self, jid, stage, msg, retryable=True):
        with self.lock:
            st = self.load_job(jid)
            t = now_s()
            for row in reversed(st["stage_history"]):
                if row["stage"] == stage and row["status"] == "running":
                    row["status"] = "failed"
                    row["ended_at"] = t
                    break
            st["status"] = "failed"
            st["retryable"] = retryable
            st["error"] = str(msg)[:300]
            st["updated_at_unix"] = t
            atomic_json(self.job_path(jid), st)

    def enqueue(self, sig: str):
        jid = make_job_id(sig)
        with self.lock:
            if jid in self.in_flight or not self.load_job(jid).get("retryable"):
                return
            self.in_flight.add(jid)
        self.pool.submit(self._process, sig, jid)

    def _process(self, sig: str, jid: str):
        stage = "finality_seen"
        try:
            st = self.load_job(jid)
            if not st or not st.get("retryable") or st.get("status") == "accepted":
                return
            work_dir = self.job_path(jid).parent
            print(f"[job {jid[:10]}] processing Solana deposit {sig}", flush=True)

            # 1. Wait for finalized Solana transaction
            self._stage_start(jid, "finality_seen")
            tx_res = None
            for _ in range(90):
                tx_res = sol_rpc(
                    "getTransaction",
                    [
                        sig,
                        {
                            "commitment": "finalized",
                            "encoding": "json",
                            "maxSupportedTransactionVersion": 0,
                        },
                    ],
                )
                if tx_res is not None:
                    break
                time.sleep(2)
            if tx_res is None:
                raise RuntimeError("timed out waiting for Solana finalized transaction")
            slot, receipts = parse_deposit_tx(tx_res, sig)
            if OPERATOR and (
                len(receipts) != 1
                or receipts[0]["depositor"] != bytes(Pubkey.from_string(OPERATOR)).hex()
                or receipts[0]["pftl_recipient"] != TEST_RECIPIENT
                or not 0 < int(receipts[0]["amount_atoms"]) <= 1_000_000
            ):
                raise ValueError("not an operator deposit")
            digest, first, epoch = checked_route()
            if not first <= slot <= epoch["absoluteSlot"]:
                raise ValueError("deposit outside active route window")
            req = self.load_job(jid)["request"]
            req["pftl_recipient"] = receipts[0]["pftl_recipient"]
            self._stage_done(
                jid, "finality_seen", request=req, receipts=receipts, slot=slot
            )
            print(
                f"[job {jid[:10]}] finalized slot={slot} recipient={receipts[0]['pftl_recipient']} atoms={receipts[0]['amount_atoms']}",
                flush=True,
            )

            # 2. Capture certified block from Observer
            stage = "capture_done"
            self._stage_start(jid, stage)
            local_slot_dir = RECEIPTS_DIR / str(slot)
            if not (local_slot_dir / "certificate").is_file():
                script = OBSERVER_RECEIPT_SCRIPT.read_text()
                deadline = time.time() + 180
                last_reason = "observer capture pending"
                while time.time() < deadline:
                    run = subprocess.run(
                        [
                            *OBSERVER_SSH,
                            shlex.join(
                                [
                                    "python3",
                                    "-",
                                    str(slot),
                                    sig,
                                    VAULT_B58,
                                    b58encode(bytes.fromhex(ROUTE_BINDING)),
                                ]
                            ),
                        ],
                        check=False,
                        input=script,
                        capture_output=True,
                        text=True,
                        timeout=60,
                    )
                    if run.returncode == 0:
                        break
                    last_reason = (
                        run.stderr.strip().splitlines() or ["observer error"]
                    )[-1]
                    if "awaiting" not in last_reason and run.returncode != 255:
                        raise RuntimeError(f"observer export failed: {last_reason}")
                    time.sleep(3)
                else:
                    raise RuntimeError(f"observer export timeout: {last_reason}")
                with tempfile.TemporaryDirectory(dir=RECEIPTS_DIR) as tmp:
                    stage_dir = Path(tmp) / str(slot)
                    stage_dir.mkdir()
                    names = [
                        "certificate",
                        "validators",
                        "shreds",
                        "state",
                        "finalized-id",
                        "path",
                    ]
                    subprocess.run(
                        [
                            "rsync",
                            "-rt",
                            "--max-size=256m",
                            "-e",
                            shlex.join(OBSERVER_SSH[:-1]),
                            *["--include=" + name for name in names],
                            "--exclude=*",
                            f"obs:/work/g/sol-live/receipts/{slot}/",
                            str(stage_dir) + "/",
                        ],
                        check=True,
                        timeout=120,
                    )
                    subprocess.run(
                        [
                            CAPTURE_BIN,
                            "verify-receipt-block",
                            tmp,
                            str(slot),
                            (stage_dir / "finalized-id").read_text().strip(),
                            VAULT_B58,
                            b58encode(bytes.fromhex(ROUTE_BINDING)),
                        ],
                        check=True,
                        timeout=120,
                    )
                    stage_dir.rename(local_slot_dir)
            self._stage_done(jid, stage)

            # 3. Build witness
            stage = "witness_built"
            self._stage_start(jid, stage)
            witness_path = work_dir / "witness.bin"
            if not witness_path.is_file():
                subprocess.run(
                    [
                        str(CAPTURE_BIN),
                        "build",
                        str(RECEIPTS_DIR),
                        str(slot),
                        str(witness_path),
                    ],
                    check=True,
                    timeout=120,
                )
            self._stage_done(jid, stage)

            # 4. Generate SP1 Groth16 proof on the warm prover
            stage = "proof_done"
            self._stage_start(jid, stage)
            proof_path = work_dir / "proof.json"
            if not proof_path.is_file():
                with self.prover_lock:
                    subprocess.run(
                        [
                            "python3",
                            str(PROVE_SCRIPT),
                            str(PROVER_SOCKET),
                            "parallel",
                            "groth16",
                            str(witness_path),
                            str(proof_path),
                        ],
                        check=True,
                        timeout=660,
                    )
            proved = json.loads(proof_path.read_text())
            verify_proof(work_dir, proved)
            check_credit(bytes(proved["public_values"]), slot, receipts)
            self._stage_done(jid, stage)
            print(
                f"[job {jid[:10]}] proof generated ok ({len(proved['proof_hex']) // 2} bytes)",
                flush=True,
            )

            # 5 & 6. Sign with Option D everyday key & submit to postfiat-testnet-1
            with self.submit_lock:
                stage = "signed"
                self._stage_start(jid, stage)
                op = {
                    "operation": "solana_bridge_proof_v1",
                    "submitter": SUBMITTER,
                    "profile_hash": digest,
                    "proof_kind": "sp1-solana-alpenglow-finality-v1",
                    "proof": list(bytes.fromhex(proved["proof_hex"])),
                    "public_values": list(proved["public_values"]),
                }
                if checked_route()[0] != digest:
                    raise RuntimeError("route changed while proving")
                port, _h = next_proposer_port()
                q = pftl_rpc(
                    port,
                    "asset_fee_quote",
                    {
                        "source": SUBMITTER,
                        "operation_json": json.dumps(op, separators=(",", ":")),
                    },
                    timeout=30,
                )
                if (
                    q.get("chain_id") != CHAIN_ID
                    or q.get("genesis_hash") != GENESIS_HASH
                    or q.get("transaction_kind") != op["operation"]
                ):
                    raise ValueError("fee quote domain mismatch")
                unsigned = {
                    "chain_id": CHAIN_ID,
                    "genesis_hash": GENESIS_HASH,
                    "protocol_version": q["protocol_version"],
                    "address_namespace": "postfiat.address.v1",
                    "transaction_kind": "solana_bridge_proof_v1",
                    "signature_algorithm_id": "ML-DSA-87",
                    "source": SUBMITTER,
                    "fee": int(q["minimum_fee"]),
                    "sequence": q["sequence"],
                    **op,
                }
                with tempfile.TemporaryDirectory(prefix="sol-sign-") as td:
                    u_f = Path(td) / "u.json"
                    s_f = Path(td) / "s.json"
                    u_f.write_text(json.dumps(unsigned))
                    subprocess.run(
                        [
                            str(ROOT_CLI),
                            "sign",
                            "asset",
                            str(EVERYDAY_KEY),
                            "1",
                            str(u_f),
                            str(s_f),
                        ],
                        capture_output=True,
                        check=True,
                        timeout=30,
                    )
                    signed_str = s_f.read_text()
                self._stage_done(jid, stage)

                stage = "submitted"
                # Persist the submission fence before touching the network.
                self._stage_start(jid, stage, retryable=False, status="submitting")
                sub = pftl_rpc(
                    port,
                    "mempool_submit_signed_asset_transaction_finality",
                    {"signed_asset_transaction_json": signed_str},
                    timeout=240,
                )
                fin = sub["finality"]
                tx_id = fin["tx_id"]
                atomic_json(work_dir / "finality.json", fin)
                height = confirmed_height(fin, tx_id)
                self._stage_done(jid, stage, tx_id=tx_id)
                stage = "credited"
                self._stage_start(jid, stage)
                readback = pftl_rpc(port, "tx", {"tx_id": tx_id}, timeout=30)
                if confirmed_height(readback, tx_id) != height:
                    raise ValueError("credit height mismatch")
                self._stage_done(
                    jid,
                    stage,
                    status="accepted",
                    retryable=False,
                    tx_id=tx_id,
                    receipt_code="ACCEPTED",
                    receipt_id=tx_id,
                    block_height=height,
                )
                print(
                    f"[job {jid[:10]}] CREDITED ON POSTFIAT-TESTNET-1 tx_id={tx_id}",
                    flush=True,
                )
        except RELAY_ERRORS as exc:
            print(f"[job {jid[:10]}] FAILED at {stage}: {exc}", flush=True)
            self._stage_fail(
                jid, stage, exc, retryable=stage not in ("submitted", "credited")
            )
        finally:
            with self.lock:
                self.in_flight.discard(jid)

    def custody_watcher_loop(self):
        print(
            f"[watcher] watching custody {CUSTODY_B58} on vault {VAULT_B58} on {CHAIN_ID}",
            flush=True,
        )
        while True:
            try:
                health = self.health
                if not health.get("ok") or time.time() - health["checked_at"] > 90:
                    time.sleep(5)
                    continue
                rows = (
                    sol_rpc(
                        "getSignaturesForAddress",
                        [CUSTODY_B58, {"commitment": "finalized", "limit": 25}],
                        timeout=15,
                    )
                    or []
                )
                for row in reversed(rows):
                    if row.get("err") or int(row.get("slot", 0)) < health["first"]:
                        continue
                    sig = row["signature"]
                    jid = make_job_id(sig)
                    existing = self.load_job(jid)
                    if existing and existing.get("status") == "accepted":
                        continue
                    self.create_or_get(sig)
            except RELAY_ERRORS as exc:
                print(f"[watcher] poll note: {exc}", flush=True)
            time.sleep(10)

    def health_loop(self):
        while True:
            self.refresh_health()
            time.sleep(20)


def preflight():
    """Read-only CLI. Report independent gates even if the first one fails."""

    def route():
        digest, first, epoch = checked_route()
        return {"profile_hash": digest, "anchor_slot": first, "epoch": epoch["epoch"]}

    def observer():
        slot = check_observer_slot()
        finalized = sol_rpc("getSlot", [{"commitment": "finalized"}])
        if abs(finalized - slot) > 150:
            raise ValueError(f"observer slot {slot}, finalized {finalized}")
        return slot

    failed = False
    for name, check in (
        ("route", route),
        ("observer", observer),
        ("prover", check_prover_health),
    ):
        try:
            detail = check()
            print(name, "OK", detail if detail is not None else "")
        except RELAY_ERRORS as error:
            failed = True
            print(name, "unavailable", str(error)[:240])
    return int(failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="test route, observer and prover without signing or starting a server",
    )
    if parser.parse_args().check:
        raise SystemExit(preflight())
    daemon = RelayDaemon()
    daemon.refresh_health()
    threading.Thread(target=daemon.health_loop, daemon=True).start()
    threading.Thread(target=daemon.custody_watcher_loop, daemon=True).start()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

        def send_json(self, code, payload):
            raw = json.dumps(payload, separators=(",", ":")).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self):
            self._handle()

        def do_POST(self):
            self._handle()

        def _handle(self):
            try:
                url = urlsplit(self.path)
                q = parse_qs(url.query)
                if url.path.startswith("/api/bridge/jobs") and not hmac.compare_digest(
                    self.headers.get("Authorization", "").encode(),
                    ("Bearer " + daemon.token).encode(),
                ):
                    return self.send_json(
                        403, {"ok": False, "code": "bridge_session_required"}
                    )
                if self.command == "POST" and url.path == "/api/bridge/jobs":
                    n = int(self.headers.get("Content-Length", "0"))
                    if not 0 < n <= 8192:
                        return self.send_json(
                            400, {"ok": False, "code": "invalid_request"}
                        )
                    body = json.loads(self.rfile.read(n))
                    if body.get("route_id") != ROUTE_ID:
                        return self.send_json(
                            400, {"ok": False, "code": "unsupported_route"}
                        )
                    sig = body.get("deposit_tx_hash") or body.get("signature")
                    state, replay = daemon.create_or_get(sig)
                    return self.send_json(
                        202,
                        {
                            **state,
                            "idempotent_replay": replay,
                            "idempotency_key": body.get("idempotency_key"),
                        },
                    )
                if (
                    self.command == "GET"
                    and url.path == "/api/bridge/readiness"
                    and q.get("route") == [ROUTE_ID]
                ):
                    h = daemon.health
                    if OPERATOR:
                        return self.send_json(
                            503,
                            {
                                "ok": False,
                                "ready": False,
                                "message": "operator testing only",
                                "operator_ready": bool(
                                    h.get("ok") and time.time() - h["checked_at"] < 90
                                ),
                            },
                        )
                    if not h.get("ok") or time.time() - h.get("checked_at", 0) > 120:
                        return self.send_json(
                            503,
                            {
                                "ok": False,
                                "ready": False,
                                "route_id": ROUTE_ID,
                                "message": h.get("message", "unhealthy"),
                            },
                        )
                    return self.send_json(
                        200,
                        {
                            "ok": True,
                            "ready": True,
                            "route_profile_hash": h["digest"],
                            "route_id": ROUTE_ID,
                            "source_chain_id": 0,
                            "source_proof_kind": "sp1-solana-alpenglow-finality-v1",
                            "program_vkey": DEPOSIT_VKEY,
                            "observer_attestor_enabled": False,
                            "ledger": "node",
                        },
                    )
                if self.command == "GET" and url.path == "/api/bridge/jobs":
                    recipient = (q.get("recipient", [""])[0] or "").lower()
                    if not re.fullmatch(r"pf(?:[0-9a-f]{40}|[0-9a-f]{64})", recipient):
                        return self.send_json(
                            400, {"ok": False, "code": "invalid_recipient"}
                        )
                    limit = max(1, min(100, int(q.get("limit", ["20"])[0])))
                    jobs = [
                        j
                        for j in daemon.all_jobs()
                        if j.get("request", {}).get("pftl_recipient") == recipient
                        or any(
                            r.get("pftl_recipient") == recipient
                            for r in j.get("receipts", [])
                        )
                    ]
                    jobs.sort(key=lambda j: j.get("created_at", 0), reverse=True)
                    return self.send_json(
                        200,
                        {
                            "ok": True,
                            "schema": "postfiat-trustless-bridge-job-list-v1",
                            "recipient": recipient,
                            "jobs": jobs[:limit],
                        },
                    )
                if self.command == "GET" and url.path.startswith("/api/bridge/jobs/"):
                    jid = url.path.removeprefix("/api/bridge/jobs/")
                    st = daemon.load_job(jid)
                    if not st:
                        return self.send_json(
                            404, {"ok": False, "code": "bridge_job_not_found"}
                        )
                    return self.send_json(200, st)
                return self.send_json(
                    404, {"ok": False, "code": "bridge_job_not_found"}
                )
            except RELAY_ERRORS as exc:
                return self.send_json(
                    400,
                    {"ok": False, "code": "bridge_error", "message": str(exc)[:200]},
                )

    srv = ThreadingHTTPServer(("localhost", HTTP_PORT), Handler)
    print(
        f"[api] listening on localhost:{HTTP_PORT} chain={CHAIN_ID} vault={VAULT_B58}",
        flush=True,
    )
    srv.serve_forever()


if __name__ == "__main__":
    main()
