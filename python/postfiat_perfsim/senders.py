"""One sender per transaction type.

A type that can be sent on a chain whose validators run the block loop has a
real sender here. A type that cannot has a stub that says why and what it needs;
the result file lists it as `stubbed`, never as measured.

Type ids T1 to T7 are those of docs/specs/network-benchmark-v1.md, Section 4.
"""

from __future__ import annotations

import hashlib
import secrets
import threading
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from postfiat_rpc import navcoin
from postfiat_rpc.wallet import _issued_asset_id

from .txkit import Binaries, Sender, SendError, SendRecord, Wallet, create_wallet

# An offer with expiration_height 0 cannot be signed today: the quote answer
# leaves the field out and `wallet-sign-offer-transaction` then refuses the
# quote. A far height means the same thing for a run.
OFFER_FAR_EXPIRATION_HEIGHT = 1_000_000_000
TRANSFER_AMOUNT = 100
OFFER_AMOUNT = 1_000
SETUP_PARALLEL = 8


@dataclass
class Context:
    """What a sender needs to prepare its accounts on the run's chain."""

    chain_id: str
    binaries: Binaries
    endpoints: list[str]
    work_dir: Path
    faucet: Sender
    tx_deadline_seconds: float = 180.0

    def __post_init__(self) -> None:
        self.faucet_lock = threading.Lock()
        self._wallet_counter = 0
        self._counter_lock = threading.Lock()

    def new_sender(self, label: str, endpoint_index: int) -> Sender:
        with self._counter_lock:
            self._wallet_counter += 1
            name = f"{label}-{self._wallet_counter}"
        wallet = create_wallet(self.binaries, self.chain_id, self.work_dir / "wallets", name)
        return Sender(binaries=self.binaries, wallet=wallet,
                      endpoint=self.endpoints[endpoint_index % len(self.endpoints)],
                      work_dir=self.work_dir / "signing" / name, name=name,
                      tx_deadline_seconds=self.tx_deadline_seconds)

    def fund(self, wallet: Wallet, atoms: int) -> SendRecord:
        with self.faucet_lock:
            return self.faucet.must_send("setup_fund", "transfer",
                                         {"to": wallet.address, "amount": atoms})


def fresh_address() -> str:
    return "pf" + secrets.token_hex(20)


class TxType:
    """A transaction type the simulator can load."""

    key = ""
    benchmark_id = ""
    title = ""
    family = ""
    note = ""
    # What a result calls this type when a step ran it. A type measured with a
    # part left out says so in its status, so no reader takes it as whole.
    measured_status = "measured"

    def prepare(self, ctx: Context, senders: int, per_sender: int) -> list[Sender]:
        raise NotImplementedError

    def payload(self, sender_index: int, sender: Sender, sequence: int) -> dict[str, Any]:
        raise NotImplementedError

    def verify(self, ctx: Context, confirmed: int) -> dict[str, Any] | None:
        """A check on the chain's state after the load; None when the type has none."""

        return None


class Transfer(TxType):
    key = "transfer"
    benchmark_id = "T1"
    title = "Normal payment (transfer)"
    family = "transfer"

    def __init__(self, recipient: str = "fixed") -> None:
        if recipient not in ("fixed", "fresh"):
            raise ValueError("recipient must be `fixed` or `fresh`")
        self.recipient = recipient
        self.note = ("each transfer pays a new address, so the ledger grows by one account per "
                     "transfer" if recipient == "fresh" else
                     "each sender pays one address of its own, created by its first transfer")
        self._recipients: dict[int, str] = {}

    def prepare(self, ctx: Context, senders: int, per_sender: int) -> list[Sender]:
        made = [ctx.new_sender("transfer", index) for index in range(senders)]
        budget = per_sender * (TRANSFER_AMOUNT + 200) + 10_000
        for sender in made:
            ctx.fund(sender.wallet, budget)
        self._recipients = {index: fresh_address() for index in range(senders)}
        return made

    def payload(self, sender_index: int, sender: Sender, sequence: int) -> dict[str, Any]:
        to = fresh_address() if self.recipient == "fresh" else self._recipients[sender_index]
        return {"to": to, "amount": TRANSFER_AMOUNT}


class OrderBookSwap(TxType):
    """T3 as an order-book offer (decision D6 of network-benchmark-v1).

    One issuer creates two assets. A maker rests one large offer that gives the
    second asset for the first. Every measured transaction is a taker's
    `offer_create` that gives the first asset for the second at the same price,
    so each one crosses the book and settles a swap in its own block.
    """

    key = "order_book_swap"
    benchmark_id = "T3"
    title = "Order-book swap (offer_create that crosses a resting offer)"
    family = "offer"
    note = "two issued assets with trust lines; one fill per transaction"

    def __init__(self) -> None:
        self.maker: Sender | None = None
        self.asset_a = ""
        self.asset_b = ""
        self.maker_offer_amount = 0
        self.maker_offer_id = ""

    def prepare(self, ctx: Context, senders: int, per_sender: int) -> list[Sender]:
        issuer = ctx.new_sender("swap-issuer", 0)
        maker = ctx.new_sender("swap-maker", 1)
        takers = [ctx.new_sender("swap-taker", index) for index in range(senders)]
        issuer_lock = threading.Lock()
        suffix = secrets.token_hex(2).upper()
        codes = (f"PA{suffix}", f"PB{suffix}")
        ctx.fund(issuer.wallet, 2_000_000 + 400 * senders)
        ctx.fund(maker.wallet, 200_000)
        for code in codes:
            issuer.must_send("setup_asset_create", "asset", {
                "operation": "asset_create", "issuer": issuer.wallet.address, "code": code,
                "version": 1, "precision": 6, "display_name": f"perf {code}",
                "requires_authorization": False, "freeze_enabled": False,
                "clawback_enabled": False})
        self.asset_a, self.asset_b = (
            _issued_asset_id(ctx.chain_id, issuer.wallet.address, code, 1) for code in codes)
        total = senders * per_sender * OFFER_AMOUNT
        self.maker_offer_amount = max(total * 4, 1_000_000)

        def trust(sender: Sender, asset_id: str) -> None:
            sender.must_send("setup_trust_set", "asset", {
                "operation": "trust_set", "account": sender.wallet.address,
                "issuer": issuer.wallet.address, "asset_id": asset_id, "limit": 10**15,
                "authorized": False, "frozen": False, "reserve_paid": 10})

        def pay(to: Sender, asset_id: str, amount: int) -> None:
            with issuer_lock:
                issuer.must_send("setup_issued_payment", "asset", {
                    "operation": "issued_payment", "from": issuer.wallet.address,
                    "to": to.wallet.address, "issuer": issuer.wallet.address,
                    "asset_id": asset_id, "amount": amount})

        trust(maker, self.asset_a)
        trust(maker, self.asset_b)
        pay(maker, self.asset_b, self.maker_offer_amount)
        maker_record = maker.must_send("setup_resting_offer", "offer", {
            "operation": "offer_create", "owner": maker.wallet.address,
            "taker_gets_asset_id": self.asset_b, "taker_gets_amount": self.maker_offer_amount,
            "taker_pays_asset_id": self.asset_a, "taker_pays_amount": self.maker_offer_amount,
            "expiration_height": OFFER_FAR_EXPIRATION_HEIGHT})
        if not maker_record.tx_id:
            raise SendError("setup_failed", "the resting offer has no transaction id")
        self.maker = maker

        def prepare_taker(taker: Sender) -> None:
            ctx.fund(taker.wallet, per_sender * 400 + 20_000)
            trust(taker, self.asset_a)
            trust(taker, self.asset_b)
            pay(taker, self.asset_a, per_sender * OFFER_AMOUNT * 2)

        with ThreadPoolExecutor(max_workers=SETUP_PARALLEL) as pool:
            list(pool.map(prepare_taker, takers))
        return takers

    def payload(self, sender_index: int, sender: Sender, sequence: int) -> dict[str, Any]:
        return {
            "operation": "offer_create", "owner": sender.wallet.address,
            "taker_gets_asset_id": self.asset_a, "taker_gets_amount": OFFER_AMOUNT,
            "taker_pays_asset_id": self.asset_b, "taker_pays_amount": OFFER_AMOUNT,
            "expiration_height": OFFER_FAR_EXPIRATION_HEIGHT,
        }

    def remaining(self) -> int | None:
        """What is left of the maker's resting offer, read from the book."""

        assert self.maker is not None
        book = self.maker.client._call("book_offers", {  # noqa: SLF001 - no public wrapper takes these names
            "taker_gets_asset_id": self.asset_b, "taker_pays_asset_id": self.asset_a, "limit": 10})
        for offer in book.get("offers", []):
            if offer.get("owner") == self.maker.wallet.address:
                return int(offer["taker_gets_amount_remaining"])
        return None

    def verify(self, ctx: Context, confirmed: int) -> dict[str, Any] | None:
        remaining = self.remaining()
        filled = None if remaining is None else self.maker_offer_amount - remaining
        expected = confirmed * OFFER_AMOUNT
        return {
            "check": "the resting offer was filled by exactly the confirmed amount",
            "resting_offer_filled": filled,
            "expected_filled": expected,
            # Exactly: an offer that filled more than it asked for is as wrong as
            # one that did not cross.
            "pass": filled is not None and filled == expected,
        }


class NavReserveProof(TxType):
    """T5 on the `ledger-transparent` profile: the chain's cost of a NAV reserve
    submit without a proof check.

    network-benchmark-v1, Section 4.4, allows this and asks that it is reported
    as such: the `sp1-groth16` profile needs one GPU-made proof per asset and
    epoch (18 minutes each), which this simulator does not make. One asset per
    sender; each transaction submits the reserve packet of the next epoch.
    """

    key = "nav_reserve_submit"
    benchmark_id = "T5"
    title = "NAVCoin reserve proof (nav_reserve_submit, ledger-transparent profile)"
    family = "asset"
    note = ("ledger-transparent profile: the chain checks the reserve accounts' balances, not "
            "an SP1 proof; the proof check and the proving time are not in these numbers")
    RESERVE_ATOMS = 5_000_000
    measured_status = "measured_without_proof_check"

    def __init__(self) -> None:
        self._assets: dict[int, tuple[str, str]] = {}
        self._profile = navcoin.nav_proof_profile_id("ledger-transparent")

    def prepare(self, ctx: Context, senders: int, per_sender: int) -> list[Sender]:
        issuers = [ctx.new_sender("nav-issuer", index) for index in range(senders)]
        first = True
        for index, issuer in enumerate(issuers):
            reserve = ctx.new_sender("nav-reserve", index)
            ctx.fund(issuer.wallet, per_sender * 400 + 1_000_000)
            ctx.fund(reserve.wallet, self.RESERVE_ATOMS)
            if first:
                issuer.must_send("setup_nav_profile_register", "asset",
                                 navcoin.build_profile_register_operation(
                                     issuer.wallet.address, "ledger-transparent"))
                first = False
            code = f"PN{secrets.token_hex(2).upper()}"
            issuer.must_send("setup_asset_create", "asset", {
                "operation": "asset_create", "issuer": issuer.wallet.address, "code": code,
                "version": 1, "precision": 6, "display_name": f"perf {code}",
                "requires_authorization": False, "freeze_enabled": False,
                "clawback_enabled": False})
            asset_id = _issued_asset_id(ctx.chain_id, issuer.wallet.address, code, 1)
            issuer.must_send("setup_nav_asset_register", "asset", {
                "operation": "nav_asset_register", "issuer": issuer.wallet.address,
                "asset_id": asset_id, "reserve_operator": issuer.wallet.address,
                "proof_profile": self._profile, "valuation_unit": "pft_atoms",
                "redemption_account": issuer.wallet.address})
            self._assets[index] = (asset_id, reserve.wallet.address)
        return issuers

    def payload(self, sender_index: int, sender: Sender, sequence: int) -> dict[str, Any]:
        asset_id, reserve_account = self._assets[sender_index]
        epoch = sequence + 1
        packet_hash = hashlib.sha384(f"perfsim:{asset_id}:{epoch}".encode()).hexdigest()
        return {
            "operation": "nav_reserve_submit", "issuer": sender.wallet.address,
            "submitter": sender.wallet.address, "asset_id": asset_id, "epoch": epoch,
            "nav_per_unit": 1_000_000, "circulating_supply": self.RESERVE_ATOMS,
            "verified_net_assets": self.RESERVE_ATOMS, "proof_profile": self._profile,
            "source_root": packet_hash, "attestor_root": packet_hash,
            "reserve_packet_hash": packet_hash, "reserve_accounts": [reserve_account],
        }


@dataclass(frozen=True)
class Stub:
    """A type with no sender yet: why, and what has to exist first."""

    key: str
    benchmark_id: str
    title: str
    reason: str
    needs: str


LOOP_REASON = ("on a chain whose validators run the block loop, the loop proposes transparent "
               "batches only (network-benchmark-v1, Section 4.2)")

STUBS: dict[str, Stub] = {stub.key: stub for stub in (
    Stub("fast_payment", "T2", "Fast payment (owned-object payment outside blocks)",
         f"needs an active fast payment recovery committee, which only a governance batch sets "
         f"up; {LOOP_REASON}, so the committee cannot be created",
         "repair R6 of network-benchmark-v1 (the loop proposes governance batches), then a sender "
         "built on `send_fastpay` (`python/postfiat_rpc/wallet.py`)"),
    Stub("governance", "T4", "Governance (consensus changes: a governance batch)",
         f"a governance batch has no RPC and is carried by a certified round with "
         f"`--batch-kind governance`; {LOOP_REASON}, and a hand-started round collides with the loop",
         "repair R6 of network-benchmark-v1"),
    Stub("solana_bridge_in", "T6", "Solana bridge in (solana_bridge_proof_v1)",
         "each credit needs a real deposit in a Solana vault and an SP1 Groth16 proof made on a "
         "GPU prover (186 s each), checked against a route that a governance batch activates",
         "repair R6 for the route, then proofs recorded before the run"),
    Stub("solana_bridge_out", "T6", "Solana bridge out (vault_bridge_burn_to_redeem)",
         f"the burn needs an active Solana route and a credited balance; the route is activated "
         f"by governance; {LOOP_REASON}",
         "repair R6 for the route, and the inbound leg for a balance to burn"),
    Stub("private_payment", "T7", "Private payment (Orchard shielded action)",
         "while the block loop runs, the RPC refuses `private_action_submit` and "
         "`shield_batch_finality`, and the loop proposes no shielded batch",
         "repair R6 (its shielded half changes the Orchard path and is agreed with the owner "
         "first), then actions proven before the run"),
)}


def make_type(key: str, options: dict[str, Any] | None = None) -> TxType:
    options = options or {}
    if key == "transfer":
        return Transfer(recipient=options.get("recipient", "fixed"))
    if key == "order_book_swap":
        return OrderBookSwap()
    if key == "nav_reserve_submit":
        return NavReserveProof()
    raise KeyError(key)


MEASURED_KEYS = ("transfer", "order_book_swap", "nav_reserve_submit")
ALL_KEYS = MEASURED_KEYS + tuple(STUBS)
