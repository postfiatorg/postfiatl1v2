"""Wallets and the quote, sign, submit steps the senders share.

Signing runs the repository's own binaries (`postfiat-node wallet-sign-transfer`,
`postfiat-rpc-sdk wallet-sign-asset-transaction` and
`wallet-sign-offer-transaction`), so the simulator signs exactly as a wallet does.
"""

from __future__ import annotations

import json
import os
import secrets
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable

from postfiat_rpc.client import RPC_VERSION, PostFiatRpcClient, RpcError

FINALITY_METHODS = {
    "transfer": ("mempool_submit_signed_transfer_finality", "signed_transfer_json"),
    "asset": ("mempool_submit_signed_asset_transaction_finality", "signed_asset_transaction_json"),
    "offer": ("mempool_submit_signed_offer_transaction_finality", "signed_offer_transaction_json"),
}


class SendError(RuntimeError):
    """A transaction that ended without a final block; `code` is the refusal code."""

    def __init__(self, code: str, message: str, *, refusals: list[dict[str, Any]] | None = None):
        super().__init__(f"{code}: {message}")
        self.code = code
        self.message = message
        self.refusals = refusals or []


@dataclass(frozen=True)
class Binaries:
    node: str
    sdk: str


@dataclass(frozen=True)
class Wallet:
    address: str
    key_file: Path
    backup_file: Path | None = None


@dataclass
class SendRecord:
    """What `tx.jsonl` keeps for one transaction (network-benchmark-v1, Section 9.1)."""

    tx_type: str
    sender: str
    endpoint: str
    first_try_unix_ms: int
    submit_unix_ms: int | None = None
    confirmed_unix_ms: int | None = None
    tx_id: str | None = None
    height: int | None = None
    # confirmed: in a final block and accepted.
    # refused:   in a final block with a rejected receipt (the chain's answer is no).
    # abandoned: no final answer when the deadline passed, whatever the last refusal was.
    # not_sent:  the client could not sign it.
    # Only `confirmed` is a success; the other three fail check C8.
    status: str = "abandoned"
    code: str | None = None
    refusals: list[dict[str, Any]] | None = None
    step: str | None = None
    ended_unix_ms: int | None = None
    # From the first try to the confirmation, or to the moment the sender gave
    # up, on the monotonic clock: a step of the wall clock is not in it.
    elapsed_ms: int | None = None
    # Set by the driver on the record it makes for a claim whose sender broke
    # off: what happened. None on every record a sender wrote itself.
    detail: str | None = None

    def to_json(self) -> dict[str, Any]:
        out = dict(self.__dict__)
        out["refusals"] = self.refusals or []
        if self.status == "confirmed":
            out["confirm_ms"] = self.elapsed_ms
        return out


def now_ms() -> int:
    return time.time_ns() // 1_000_000


def _run(args: list[str], *, input_text: str | None = None) -> str:
    result = subprocess.run(args, capture_output=True, text=True, input=input_text, timeout=120)
    if result.returncode != 0:
        lines = result.stderr.strip().splitlines() or ["(no stderr)"]
        raise SendError("local_sign_failed", lines[0][:600])
    return result.stdout


def offer_quote_request(source: str, payload: dict[str, Any], request_id: str) -> dict[str, Any]:
    """The `offer_fee_quote` request a sender sends, as the repository's wallet
    writes it down for the SDK's signer: the same version, id, method and
    parameters that `PostFiatRpcClient.offer_fee_quote_response` sends."""

    return {"version": RPC_VERSION, "id": request_id, "method": "offer_fee_quote",
            "params": {"source": source,
                       "operation_json": json.dumps(payload, separators=(",", ":"))}}


def create_wallet(binaries: Binaries, chain_id: str, wallet_dir: Path, name: str) -> Wallet:
    """A new ML-DSA wallet. The seed is written to a 0600 file and never printed."""

    wallet_dir.mkdir(parents=True, exist_ok=True)
    seed_file = wallet_dir / f"{name}.seed"
    fd = os.open(seed_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w") as handle:
        handle.write(secrets.token_hex(32))
    key_file = wallet_dir / f"{name}.key.json"
    backup_file = wallet_dir / f"{name}.backup.json"
    report = json.loads(_run([
        binaries.node, "wallet-keygen", "--chain-id", chain_id, "--master-seed-hex-file",
        str(seed_file), "--key-file", str(key_file), "--backup-file", str(backup_file),
    ]))
    return Wallet(address=report["address"], key_file=key_file, backup_file=backup_file)


def load_key_wallet(key_file: Path) -> Wallet:
    """A wallet from a bare key file (the chain's faucet key). Transfers only."""

    address = json.loads(Path(key_file).read_text())["address"]
    return Wallet(address=address, key_file=Path(key_file))


def refusal_code(error: Exception) -> str:
    if isinstance(error, RpcError):
        detail = getattr(error, "error", None)
        if isinstance(detail, dict) and isinstance(detail.get("code"), str):
            return detail["code"]
        text = str(error)
        marker = " failed with "
        if marker in text:
            return text.split(marker, 1)[1].split(":", 1)[0].strip()
        return "rpc_error"
    if isinstance(error, SendError):
        return error.code
    if isinstance(error, (TimeoutError, ConnectionError, OSError)):
        return "client_" + type(error).__name__
    return "client_" + type(error).__name__


class Sender:
    """One account and its RPC endpoint. Not shared between threads."""

    def __init__(self, *, binaries: Binaries, wallet: Wallet, endpoint: str, work_dir: Path,
                 name: str, timeout_seconds: float = 120.0, tx_deadline_seconds: float = 180.0,
                 retry_sleep_seconds: float = 0.2,
                 client_factory: Callable[[str, float], Any] | None = None):
        self.binaries = binaries
        self.wallet = wallet
        self.endpoint = endpoint
        self.name = name
        self.work_dir = work_dir
        self.work_dir.mkdir(parents=True, exist_ok=True)
        self.tx_deadline_seconds = tx_deadline_seconds
        self.retry_sleep_seconds = retry_sleep_seconds
        factory = client_factory or (lambda ep, t: PostFiatRpcClient(ep, timeout_seconds=t))
        self.client = factory(endpoint, timeout_seconds)
        self._counter = 0

    # -- the three steps ---------------------------------------------------

    def _quote(self, family: str, payload: dict[str, Any]) -> dict[str, Any]:
        self._counter += 1
        request_id = f"perfsim-{self.name}-q{self._counter}"
        if family == "transfer":
            return self.client.transfer_fee_quote_response(
                self.wallet.address, payload["to"], payload["amount"], request_id=request_id)
        if family == "asset":
            return self.client.asset_fee_quote_response(
                self.wallet.address, payload, request_id=request_id)
        if family == "offer":
            # The SDK signs an offer quote only for the request the caller sent
            # (postfiatl1v2 #523), so the request is written down as the wallet
            # writes it and handed to the signer with the quote. An SDK from
            # before that change ignores the extra file.
            (self.work_dir / "offer-request.json").write_text(json.dumps(offer_quote_request(
                self.wallet.address, payload, request_id)))
            return self.client.offer_fee_quote_response(
                self.wallet.address, payload, request_id=request_id)
        raise ValueError(f"unknown family {family}")

    def _sign(self, family: str, quote_response: dict[str, Any]) -> str:
        quote_file = self.work_dir / f"{family}-quote.json"
        quote_file.write_text(json.dumps(quote_response))
        if family == "transfer":
            return _run([self.binaries.node, "wallet-sign-transfer", "--key-file",
                         str(self.wallet.key_file), "--quote-file", str(quote_file)]).strip()
        if self.wallet.backup_file is None:
            raise SendError("local_sign_failed", f"{family} signing needs a wallet backup file")
        command = ("wallet-sign-asset-transaction" if family == "asset"
                   else "wallet-sign-offer-transaction")
        argv = [self.binaries.sdk, command, "--backup-file", str(self.wallet.backup_file)]
        if family == "offer":
            argv += ["--quote-request", str(self.work_dir / "offer-request.json")]
        return _run([*argv, "--quote-response", str(quote_file), "--output", "-"]).strip()

    def send(self, tx_type: str, family: str, payload: dict[str, Any], *,
             step: str | None = None) -> SendRecord:
        """Quote, sign and submit for finality; retry refusals until the deadline.

        The time to confirm (M1) runs from the first try to the answer that says
        the transaction is in a final block; every retried refusal is inside it.
        """

        record = SendRecord(tx_type=tx_type, sender=self.wallet.address, endpoint=self.endpoint,
                            first_try_unix_ms=now_ms(), step=step)
        refusals: list[dict[str, Any]] = []
        started = time.monotonic()
        deadline = started + self.tx_deadline_seconds
        method, param = FINALITY_METHODS[family]
        signed: str | None = None
        while True:
            try:
                if signed is None:
                    signed = self._sign(family, self._quote(family, payload))
                if record.submit_unix_ms is None:
                    record.submit_unix_ms = now_ms()
                self._counter += 1
                response = self.client.call_response(
                    method, {param: signed}, request_id=f"perfsim-{self.name}-s{self._counter}")
                result = response.get("result") or {}
                finality = result.get("finality") or {}
                if finality.get("confirmed") is not True:
                    raise SendError("finality_not_confirmed", json.dumps(finality)[:300])
                record.confirmed_unix_ms = now_ms()
                record.tx_id = result.get("tx_id") or finality.get("tx_id")
                header = ((finality.get("block") or {}).get("header") or {})
                record.height = header.get("height")
                receipt = finality.get("receipt") or {}
                if receipt and receipt.get("accepted") is False:
                    record.status = "refused"
                    record.code = receipt.get("code") or "receipt_rejected"
                else:
                    record.status = "confirmed"
                break
            except Exception as error:  # noqa: BLE001 - every failure is recorded by its code.
                code = refusal_code(error)
                refusals.append({"unix_ms": now_ms(), "code": code, "message": str(error)[:300]})
                if "was final with rejected receipt" in str(error):
                    # In a final block, but the chain refused it: an answer, not a retry.
                    record.status = "refused"
                    record.code = "final_rejected_receipt:" + (
                        str(error).split("rejected receipt `", 1)[-1].split("`", 1)[0])
                    record.confirmed_unix_ms = None
                    break
                if code == "local_sign_failed":
                    record.status = "not_sent"
                    record.code = code
                    break
                if time.monotonic() >= deadline:
                    record.status = "abandoned"
                    record.code = code
                    break
                # A quote goes stale when a block lands between quote and submit.
                if not code.startswith("client_"):
                    signed = None
                time.sleep(self.retry_sleep_seconds)
        record.refusals = refusals
        record.ended_unix_ms = now_ms()
        record.elapsed_ms = int(round((time.monotonic() - started) * 1000.0))
        return record

    def must_send(self, tx_type: str, family: str, payload: dict[str, Any]) -> SendRecord:
        record = self.send(tx_type, family, payload, step="setup")
        if record.status != "confirmed":
            raise SendError(record.code or "setup_failed",
                            f"setup {tx_type} from {self.name} did not confirm: "
                            f"{(record.refusals or [{}])[-1].get('message', '')}",
                            refusals=record.refusals)
        return record
