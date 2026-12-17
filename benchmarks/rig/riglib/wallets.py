"""Make test wallets and fund them from the genesis faucet, through a validator's RPC port."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

from .network import RigError, loopback_port_free, rpc_call, run_tool, wait_for

LOCK_PORTS = range(20000, 23000)

ADDRESS_NAMESPACE = "postfiat.address.v1"
EVERYDAY_SCHEME = "ML-DSA-87"


def domain_args(chain):
    return [chain["chain_id"], chain["genesis_hash"], str(chain["protocol_version"])]


def create_pair(tools, chain, folder, name):
    """One root backup and one everyday backup, as the payment benchmark reads them."""
    root = folder / f"{name}-root.json"
    everyday = folder / f"{name}-everyday.json"
    address = run_tool([tools.root_account, "create", *domain_args(chain), root]).strip().lower()
    public = folder / f"{name}-everyday.public"
    run_tool([tools.root_account, "everyday", everyday, public])
    return {"name": name, "address": address, "root": str(root), "everyday": str(everyday),
            "files": [str(root), str(everyday), str(public)]}


def lock_port(first, second):
    """The loopback port the payment benchmark listens on to keep a wallet pair to one run.
    It is derived from the two addresses, between 20000 and 59999."""
    digest = hashlib.sha256("".join(sorted([first, second])).encode()).digest()
    return 20000 + int.from_bytes(digest[:2], "big") % 40000


def usable_lock_port(port, probe=loopback_port_free):
    """Below the rig's own ports and below the range the system hands to outgoing
    connections: a busy validator network uses thousands of those at random."""
    return LOCK_PORTS.start <= port < LOCK_PORTS.stop and probe(port)


def create_pairs(count, make, usable=usable_lock_port, attempts=400):
    """`count` wallet pairs whose lock ports are usable and differ. `make(name)` makes
    one wallet; the second wallet of a pair is made again until the pair's port fits."""
    pairs, taken = [], set()
    for lane in range(count):
        first = make(f"pair-{lane}-wallet-1")
        for attempt in range(attempts):
            second = make(f"pair-{lane}-wallet-2-try-{attempt}")
            port = lock_port(first["address"], second["address"])
            if port not in taken and usable(port):
                taken.add(port)
                pairs.append([first, {**second, "lock_port": port}])
                break
            for path in second.get("files", []):
                Path(path).unlink(missing_ok=True)
        else:
            raise RigError("no wallet pair with a free lock port was found")
    return pairs


class Faucet:
    """The genesis account. It appoints an everyday key once, then pays out."""

    def __init__(self, tools, chain, root_backup, rpc, work):
        self.tools, self.chain, self.rpc = tools, chain, rpc
        self.root = Path(root_backup)
        self.work = Path(work)
        self.work.mkdir(parents=True, exist_ok=True)
        self.everyday = self.work / "faucet-everyday.json"
        self.address = json.loads(self.root.read_text())["address"].lower()

    def call(self, method, params=None, timeout=240):
        return rpc_call(*self.rpc, method, params, timeout=timeout)

    def quote(self, method, params):
        """A fee quote. Just after a block the validator may still hold the transaction
        it has applied; the quote is refused until that entry is cleared."""
        def attempt():
            try:
                return self.call(method, params)
            except RigError as error:
                if "stale pending" in str(error):
                    return None
                raise
        return wait_for(attempt, 180, f"a {method} answer", poll=1)

    def account(self, address):
        return self.call("account", {"address": address})

    def appoint(self):
        tools, work = self.tools, self.work
        run_tool([tools.root_account, "everyday", self.everyday, work / "faucet-everyday.public"])
        consent = work / "faucet-consent.json"
        run_tool([tools.root_account, "consent", *domain_args(self.chain), self.address, "0",
                  self.everyday, consent])
        operation = {"operation": "appoint_everyday_key", **json.loads(consent.read_text())}
        quote = self.quote("asset_fee_quote", {"source": self.address,
                                               "operation_json": json.dumps(operation)})
        signed = work / "faucet-appoint.json"
        run_tool([tools.root_account, "appoint", *domain_args(self.chain), self.root, consent,
                  str(quote["minimum_fee"]), signed])
        self.call("mempool_submit_signed_asset_transaction_finality",
                  {"signed_asset_transaction_json": signed.read_text()})
        wait_for(lambda: self.account(self.address).get("root_authority", {}).get("epoch") == 1,
                 300, "the faucet's everyday key", poll=1)

    def pay(self, to, amount):
        quote = self.quote("transfer_fee_quote", {"from": self.address, "to": to, "amount": amount})
        unsigned = self.work / f"pay-{quote['sequence']}.unsigned.json"
        signed = self.work / f"pay-{quote['sequence']}.signed.json"
        unsigned.write_text(json.dumps({
            "chain_id": self.chain["chain_id"], "genesis_hash": self.chain["genesis_hash"],
            "protocol_version": self.chain["protocol_version"],
            "address_namespace": ADDRESS_NAMESPACE, "transaction_kind": "transparent_transfer",
            "signature_algorithm_id": EVERYDAY_SCHEME, "from": self.address, "to": to,
            "amount": amount, "fee": quote["minimum_fee"], "sequence": quote["sequence"]}))
        run_tool([self.tools.root_account, "sign", "transfer", self.everyday, "1", unsigned, signed])
        self.call("mempool_submit_signed_transfer_finality",
                  {"signed_transfer_json": signed.read_text()})

        def arrived():
            try:
                return self.account(to).get("balance", 0) >= amount
            except RigError:
                return False
        wait_for(arrived, 300, f"funds at {to[:10]}", poll=1)
