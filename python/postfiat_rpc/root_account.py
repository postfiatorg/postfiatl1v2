"""Submit transactions prepared by the offline postfiat-root-account signer."""

import argparse
import json
import hashlib
import secrets
import sys
import subprocess
import tempfile
import threading
from pathlib import Path

from .client import PostFiatRpcClient, RpcClientError
from .wallet import _vote_with_too_early_resends


def verified_chain(endpoint, genesis_file):
    client = PostFiatRpcClient(endpoint)
    status = client.status()
    digest = subprocess.run(
        ["postfiat-root-account", "genesis-digest", str(genesis_file)], capture_output=True, text=True, check=True
    ).stdout.strip()
    genesis = json.loads(genesis_file.read_text(encoding="utf-8"))
    if status["genesis_hash"] != digest or not genesis.get("root_account_hash"):
        raise ValueError("endpoint and root-account genesis must match")
    return client, status, genesis


def checked_address(display):
    lower = display[2:].lower()
    if len(lower) != 64 or any(c not in "0123456789abcdef" for c in lower):
        raise ValueError("expected a 32-byte root address")
    mask = hashlib.sha3_256(b"postfiat.address.checksum.v2\0" + lower.encode()).digest()
    checked = "".join(c.upper() if mask[i // 2] & (0x80 if i % 2 == 0 else 0x08) else c for i, c in enumerate(lower))
    if display != "pf" + checked:
        raise ValueError("expected a checksummed root address")
    return "pf" + lower


def object_recovery_address(public):
    prefix = b"PFOBJ\x01"
    if len(public) in (64, 2592):
        return None
    if not public.startswith(prefix) or len(public) <= len(prefix):
        raise ValueError("invalid FastPay receive descriptor")
    width = {1: 2592, 2: 64}.get(public[len(prefix)])
    offset = len(prefix) + 1
    if width is None or len(public) != offset + 32 + width:
        raise ValueError("invalid FastPay object-key suite or length")
    return "pf" + public[offset:offset + 32].hex()


def compact_filings_active(status):
    """Whether the chain takes compact recovery filings at the next block: node
    status reports the genesis fastpay_compact_recovery_activation_height and
    the next block reaches it."""
    activation = status.get("fastpay_compact_recovery_activation_height")
    return isinstance(activation, int) and status["block_height"] + 1 >= activation


def write_recovery_filing(output, operation, recovery, committee, status):
    """Write a recovery filing as a new file.

    A root-profile order (its recovery names an owner key epoch) is built and
    checked against the committee by the Rust signer: in the compact form once
    the chain's activation height is reached, in the tag 6/7 form before it.
    Any other order keeps the tag 6/7 form.
    """
    if recovery.get("owner_key_epoch") is None:
        with output.open("x", encoding="utf-8") as stream:
            json.dump({"operation": operation}, stream, separators=(",", ":"))
        return
    with tempfile.TemporaryDirectory(prefix="postfiat-recovery-filing-") as work:
        committee_file, collected_file = Path(work, "committee.json"), Path(work, "collected.json")
        committee_file.write_text(json.dumps(committee, separators=(",", ":")), encoding="utf-8")
        collected_file.write_text(json.dumps({"operation": operation}, separators=(",", ":")), encoding="utf-8")
        form = [] if compact_filings_active(status) else ["--text-form"]
        subprocess.run(["postfiat-root-account", "fastpay-recovery-filing", *form, str(committee_file),
                        str(collected_file), str(output)], capture_output=True, text=True, check=True)


def prepare(args):
    client, status, genesis = verified_chain(args.endpoint, args.genesis)
    owner = checked_address(args.owner)
    account = client.account(owner)
    authority = account.get("root_authority") or {}
    epoch = authority.get("epoch", 0)
    max_atoms = (1 << 64) - 1
    scheme = authority.get("everyday_scheme")
    allowed = ("ML-DSA-87", "SLH-DSA-SHAKE-256s")
    if epoch < 1 or scheme not in allowed or not account.get("public_key_hex"):
        raise ValueError("an appointed everyday key is required")
    if not 0 < args.amount <= max_atoms or (args.fee is not None and not 0 < args.fee <= max_atoms):
        raise ValueError("amount and fee must be positive 64-bit integers")
    chain = genesis["chain_id"]
    digest = status["genesis_hash"]
    version = genesis["protocol_version"]
    asset = getattr(args, "asset", "PFT")
    if asset != "PFT" and (len(asset) != 96 or any(c not in "0123456789abcdef" for c in asset)):
        raise ValueError("issued asset ID must be 96 lowercase hexadecimal digits")
    if args.command == "prepare-pay":
        recipient = checked_address(args.recipient)
        quote = client.transfer_fee_quote(owner, recipient, args.amount)
        if (quote["chain_id"], quote["genesis_hash"], quote["protocol_version"]) != (chain, digest, version):
            raise ValueError("fee quote and genesis must match")
        fee = quote["minimum_fee"] if args.fee is None else args.fee
        if fee < quote["minimum_fee"]:
            raise ValueError("fee is below the quoted minimum")
        body = {"chain_id": chain, "genesis_hash": digest, "protocol_version": version,
                "address_namespace": "postfiat.address.v1", "transaction_kind": "transparent_transfer",
                "signature_algorithm_id": scheme, "from": owner, "to": recipient,
                "sequence": quote["sequence"], "fee": fee, "amount": args.amount}
    elif args.command == "prepare-deposit":
        destination = args.recipient_key.read_bytes()
        recovery = object_recovery_address(destination)
        if getattr(args, "recovery_address", None) and checked_address(args.recovery_address) != recovery:
            raise ValueError("receive descriptor differs from the expected recovery address")
        if args.blocks < 1 or args.fee < 1:
            raise ValueError("invalid everyday public key, validity period or fee")
        body = {"domain": {"chain_id": chain, "genesis_hash": list(bytes.fromhex(digest)), "protocol_version": version},
                "source_address": owner, "source_pubkey": list(bytes.fromhex(account["public_key_hex"])),
                "sequence": account["sequence"] + 1, "fee_pft": args.fee, "destination_owner_pubkey": list(destination),
                "asset": asset, "amount_atoms": args.amount, "valid_through_height": status["block_height"] + args.blocks,
                "nonce": list(secrets.token_bytes(32))}
    else:
        recipient = checked_address(args.recipient)
        committee = client.fastpay_recovery_committee()
        if not committee["active"] or committee["genesis_hash"] != digest or committee["chain_id"] != chain:
            raise ValueError("active FastPay committee does not match genesis")
        committee = committee["committee"]
        object_key = account["public_key_hex"]
        if getattr(args, "object_descriptor", None):
            public = args.object_descriptor.read_bytes()
            if object_recovery_address(public) != owner:
                raise ValueError("selected object descriptor does not belong to this recovery address")
            object_key = public.hex()
        objects = client.owned_objects_all(object_key)["objects"]
        coin = next((c for c in objects if c["id"] == args.object_id), None)
        needed = args.amount + (args.fee if asset == "PFT" else 0)
        if not coin or coin["asset"] != asset or coin["value"] < needed:
            raise ValueError("selected object cannot fund the requested amount and fee")
        inputs = [{"id": coin["id"], "version": coin["version"]}]
        fee_id = getattr(args, "fee_object", None)
        if asset != "PFT":
            fee_coin = next((c for c in objects if c["id"] == fee_id and c["asset"] == "PFT"), None)
            if not fee_coin or fee_coin["value"] != args.fee:
                raise ValueError("select a native fee object holding the exact signed fee under the same credential")
            inputs.append({"id": fee_coin["id"], "version": fee_coin["version"]})
        elif fee_id:
            raise ValueError("a separate fee object applies only to issued principal")
        # One block back, so validators a block behind do not refuse the order as too
        # early. The committee and the appointed key must both be active at the start.
        start = max(status["block_height"] - 1, committee["valid_from_height"],
                    authority["epochs"][-1]["active_from_height"])
        if not 0 < args.valid_blocks < args.recovery_blocks:
            raise ValueError("recovery close must follow the order expiry")
        body = {"domain": {"schema": "postfiat-owned-certificate-domain-v3", "chain_id": chain,
                           "genesis_hash": digest, "protocol_version": version, "registry_id": committee["registry_root"]},
                "recovery": {"schema": "postfiat-fastpay-order-recovery-v1", "owner_key_epoch": epoch,
                             "committee_epoch": committee["committee_epoch"], "lock_id": "", "valid_from_height": start,
                             "expires_at_height": start + args.valid_blocks, "recovery_closes_at_height": start + args.recovery_blocks},
                "inputs": inputs, "to_address": recipient, "asset": asset,
                "amount": args.amount, "fee": args.fee, "nonce": 1 + secrets.randbelow((1 << 63) - 1)}
    if args.command in ("prepare-pay", "prepare-deposit"):
        body["everyday_intent"] = {"chain_hash": genesis["root_account_hash"], "epoch": epoch}
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(body, output, separators=(",", ":"))
    result = {"unsigned_file": str(args.output), "epoch": epoch, "height": status["block_height"]}
    if args.command == "prepare-deposit" and recovery:
        result["recovery_address"] = recovery
    print(json.dumps(result))
    return 0


def inspect_account(args):
    client, status, genesis = verified_chain(args.endpoint, args.genesis)
    address = args.address.lower()
    account = client.account(address)
    auth = account.get("root_authority") or {}
    meter = auth.get("spending") or {}
    width = genesis.get("account_window_blocks", 100)
    window = status["block_height"] // width
    used = meter.get("used", 0) if meter.get("window", 0) == window else 0
    limit = meter.get("limit")
    print(json.dumps({
        "address": address, "height": status["block_height"], "balance": account["balance"],
        "spend_sequence": account["sequence"], "root_sequence": auth.get("root_sequence", auth.get("epoch", 0)),
        "epoch": auth.get("epoch", 0), "guard": bool((auth.get("epochs") or [{}])[-1].get("guard")),
        "window_for_next_block": window, "window_blocks": width, "used": used,
        "limit": limit, "remaining": None if limit is None else max(0, limit - used),
        "prepaid_edit": auth.get("free_edit", False), "protection_fees": auth.get("protection_fees", 0),
        "offers": client.account_offers(address), "escrows": client.account_escrows(address),
        "trustlines": client.account_lines(address), "nfts": client.account_nfts(address),
    }, indent=2))
    return 0


def settle_fastpay(args):
    order = json.loads(args.order.read_text(encoding="utf-8"))
    topology = json.loads(args.topology.read_text(encoding="utf-8"))
    peers = {
        peer["node_id"]: PostFiatRpcClient(f"{peer['host']}:{peer['rpc_port']}", timeout_seconds=120)
        for peer in topology["peers"]
    }
    if not peers:
        raise ValueError("topology has no peers")
    endpoint = next(iter(peers.values()))
    order_domain = order["order"]["domain"]
    report = endpoint.fastpay_recovery_committee(order["order"]["recovery"]["committee_epoch"])
    if (not report.get("committee") or order_domain["chain_id"] != report["chain_id"]
            or order_domain["genesis_hash"] != report["genesis_hash"]
            or order_domain["registry_id"] != report["committee"]["registry_root"]):
        raise ValueError("signed order must name its recorded committee on this chain")
    cancelling = args.command == "cancel-fastpay"
    if cancelling:
        report = endpoint.fastpay_recovery_committee(args.attesting_epoch)
    if not report.get("committee") or (not cancelling and not report["active"]):
        raise ValueError("committee is unavailable for this order")
    committee = report["committee"]
    voters = [member["validator_id"] for member in committee["validators"]]
    if set(voters) - peers.keys():
        raise ValueError("topology is missing committee members")
    if cancelling:
        chain_status = endpoint.status()
        height = chain_status["block_height"] + 1
        if height < order["order"]["recovery"]["recovery_closes_at_height"]:
            raise ValueError("the signed order has not reached its decision height")
        tagged = {"operation": args.family, "signed_order": order}
        attestations = []
        for voter in voters:
            response = peers[voter].call_response("owned_cancel_attest_v3", {
                "validator_id": voter, "order_json": json.dumps(tagged, separators=(",", ":")),
            })["result"]
            if (response["validator_id"] != voter or response["committee_epoch"] != committee["committee_epoch"]
                    or response["domain"]["registry_id"] != committee["registry_root"]):
                raise ValueError("cancel attestation names a different committee or validator")
            attestations.append(response)
            if len(attestations) == committee["quorum"]:
                break
        operation = {"kind": "fast_pay_recovery_decision", "request": {
            "schema": "postfiat-fastpay-recovery-decision-request-v1", "submitted_at_height": height,
            "signed_order": tagged, "cancel_attestations": sorted(attestations, key=lambda row: row["validator_id"]),
        }}
        write_recovery_filing(args.output, operation, order["order"]["recovery"], committee, chain_status)
        print(json.dumps({"transaction_file": str(args.output), "attestations": len(attestations), "inclusion_height": height}))
        return 0
    prefix = "owned_unwrap" if args.family == "unwrap" else "owned"
    signed = json.dumps(order, separators=(",", ":"))

    def request_vote(client, order_json, validator_id):
        return client.call_response(
            prefix + "_sign_v3", {"validator_id": validator_id, "order_json": order_json}
        )["result"]

    # Votes are collected one after another, so nothing ends the wait before a resend early.
    never_finished = threading.Event()
    votes = [_vote_with_too_early_resends(request_vote, peers[v], signed, v, never_finished) for v in voters]
    certificate = {**order, "votes": votes[:committee["quorum"]]}
    if args.certificate_only:
        print(json.dumps({"certificate": certificate}, indent=2))
        return 0
    encoded = json.dumps(certificate, separators=(",", ":"))
    acknowledgements = [
        peers[v].call_response(prefix + "_apply_v3", {"validator_id": v, "cert_json": encoded})["result"]
        for v in voters
    ]
    print(json.dumps({"certificate": certificate, "acknowledgements": acknowledgements}, indent=2))
    return 0



def prepare_recovery(args):
    client, status, genesis = verified_chain(args.endpoint, args.genesis)
    record = json.loads(args.certificate.read_text(encoding="utf-8"))
    certificate = record.get("certificate", record)
    order = certificate["order"]
    domain = order["domain"]
    if (domain["chain_id"], domain["genesis_hash"], domain["protocol_version"]) != (
        genesis["chain_id"], status["genesis_hash"], genesis["protocol_version"]
    ):
        raise ValueError("certificate and endpoint must name the same chain")
    if not certificate["votes"]:
        raise ValueError("a certificate with committee votes is required")
    kind = "unwrap" if "to_address" in order else "transfer"
    height = status["block_height"] + 1
    close = order["recovery"]["recovery_closes_at_height"]
    if args.stage == "reveal":
        if height <= order["recovery"]["expires_at_height"]:
            raise ValueError("the signed order can still settle directly")
        if height >= close:
            raise ValueError("the certificate reveal window has closed")
        operation = {"kind": "fast_pay_recovery_reveal",
                     "certificate": {"operation": kind, "certificate": certificate}}
        committee = None
        if order["recovery"].get("owner_key_epoch") is not None:
            committee = client.fastpay_recovery_committee(order["recovery"]["committee_epoch"]).get("committee")
            if not committee:
                raise ValueError("the order committee is unavailable")
        write_recovery_filing(args.output, operation, order["recovery"], committee, status)
    else:
        if height < close:
            raise ValueError("the recorded decision height has not arrived")
        signed = {field: certificate[field] for field in ("order", "owner_pubkey_hex", "owner_signature_hex")}
        operation = {"kind": "fast_pay_recovery_decision", "request": {
            "schema": "postfiat-fastpay-recovery-decision-request-v1", "submitted_at_height": height,
            "signed_order": {"operation": kind, "signed_order": signed},
        }}
        # The confirmation carries no witnesses: tag 7, or from the chain's
        # activation height its compact form (the only form taken there).
        if order["recovery"].get("owner_key_epoch") is not None and compact_filings_active(status):
            with tempfile.TemporaryDirectory(prefix="postfiat-recovery-filing-") as work:
                text = Path(work, "confirm.json")
                text.write_text(json.dumps({"operation": operation}, separators=(",", ":")), encoding="utf-8")
                subprocess.run(["postfiat-root-account", "fastpay-compact-filing", str(text), str(args.output)],
                               capture_output=True, text=True, check=True)
        else:
            with args.output.open("x", encoding="utf-8") as output:
                json.dump({"operation": operation}, output, separators=(",", ":"))
    print(json.dumps({"transaction_file": str(args.output), "lock_id": order["recovery"]["lock_id"],
                      "inclusion_height": height}))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    submit = commands.add_parser("submit", help="Submit a signed transaction to the current proposer and wait for its receipt")
    submit.add_argument("endpoint", help="Proposer RPC host:port")
    submit.add_argument("kind", choices=("transfer", "asset", "deposit", "recovery", "escrow", "nft", "offer", "swap"))
    submit.add_argument("transaction", type=Path, help="Signed transaction JSON")
    fastpay = commands.add_parser("fastpay", help="Collect committee signatures for a signed order and apply its certificate")
    fastpay.add_argument("topology", type=Path, help="Network topology JSON with committee RPC endpoints")
    fastpay.add_argument("family", choices=("transfer", "unwrap"))
    fastpay.add_argument("order", type=Path, help="Signed FastPay v3 order JSON")
    fastpay.add_argument("--certificate-only", action="store_true", help="Collect votes and return the certificate for ordered recovery")
    cancel = commands.add_parser("cancel-fastpay", help="Collect cancel attestations for a current-owner-signed, expired order")
    cancel.add_argument("topology", type=Path, help="Network topology JSON with committee RPC endpoints")
    cancel.add_argument("family", choices=("transfer", "unwrap"))
    cancel.add_argument("order", type=Path, help="Current-authority signed FastPay cancellation order")
    cancel.add_argument("output", type=Path, help="New transaction file for submit recovery")
    cancel.add_argument("--attesting-epoch", type=int, help="Committee epoch retaining the version locks")
    recovery = commands.add_parser("prepare-recovery", help="Relay a certificate reveal or its fixed decision without new owner signatures")
    recovery.add_argument("endpoint", help="RPC host:port")
    recovery.add_argument("genesis", type=Path, help="Trusted public genesis")
    recovery.add_argument("stage", choices=("reveal", "confirm"))
    recovery.add_argument("certificate", type=Path, help="FastPay certificate JSON or the fastpay command output")
    recovery.add_argument("output", type=Path, help="New transaction file for submit recovery")
    objects = commands.add_parser("objects", help="List FastPay objects for an everyday public key")
    objects.add_argument("endpoint", help="RPC host:port")
    objects.add_argument("public_key", type=Path, help="Raw everyday public key or receive descriptor")
    inspect = commands.add_parser("inspect", help="Show root policy, next-block allowance, reserves, offers, escrows, trustlines and NFTs")
    inspect.add_argument("endpoint", help="RPC host:port")
    inspect.add_argument("address", help="Root account address")
    inspect.add_argument("genesis", type=Path, help="Public genesis JSON for this chain")
    for name, help_text in (("prepare-pay", "Quote a native payment and write its unsigned signer input"),
                            ("prepare-deposit", "Prepare an account deposit into FastPay"),
                            ("prepare-unwrap", "Prepare FastPay payment from a selected object")):
        prepare_cmd = commands.add_parser(name, help=help_text)
        prepare_cmd.add_argument("endpoint", help="RPC host:port")
        prepare_cmd.add_argument("genesis", type=Path, help="Trusted public root-account genesis file")
        prepare_cmd.add_argument("owner", help="Checksummed source address")
        if name != "prepare-pay":
            prepare_cmd.add_argument("--asset", default="PFT", help="PFT or the 96-digit issued asset ID")
        if name == "prepare-deposit":
            prepare_cmd.add_argument("recipient_key", type=Path, help="Recipient's appointed everyday public key or receive descriptor")
            prepare_cmd.add_argument("--recovery-address", help="Expected checksummed address of a dedicated receive descriptor")
            prepare_cmd.add_argument("--blocks", type=int, default=10, help="Deposit validity in blocks")
        else:
            prepare_cmd.add_argument("recipient", help="Checksummed destination address")
        if name == "prepare-unwrap":
            prepare_cmd.add_argument("--object-descriptor", type=Path, help="Dedicated object credential bound to the source address")
            prepare_cmd.add_argument("object_id", help="Principal object ID from the objects command")
            prepare_cmd.add_argument("--fee-object", help="Exact-value native fee object for an issued payment")
            prepare_cmd.add_argument("--valid-blocks", type=int, required=True, help="Number of blocks from the order's start to expiry")
            prepare_cmd.add_argument("--recovery-blocks", type=int, required=True, help="Number of blocks from the order's start to recovery close")
        prepare_cmd.add_argument("amount", type=int, help="Amount in atoms of the selected asset")
        prepare_cmd.add_argument("output", type=Path, help="New file for the offline signer")
        prepare_cmd.add_argument("--fee", type=int, default=None if name == "prepare-pay" else 1,
                                 help="Fee in native atoms. Native payment defaults to its current quote")
    args = parser.parse_args()
    try:
        if args.command == "prepare-recovery":
            return prepare_recovery(args)
        if args.command.startswith("prepare-"):
            return prepare(args)
        if args.command == "inspect":
            return inspect_account(args)
        if args.command in ("fastpay", "cancel-fastpay"):
            return settle_fastpay(args)
        if args.command == "objects":
            inventory = PostFiatRpcClient(args.endpoint).owned_objects_all(args.public_key.read_bytes().hex())
            print(json.dumps(inventory, indent=2))
            return 0
        method, field = {
            "transfer": ("mempool_submit_signed_transfer_finality", "signed_transfer_json"),
            "asset": ("mempool_submit_signed_asset_transaction_finality", "signed_asset_transaction_json"),
            "swap": ("mempool_submit_signed_atomic_swap_transaction_finality", "signed_atomic_swap_transaction_json"),
            "escrow": ("mempool_submit_signed_escrow_transaction_finality", "signed_escrow_transaction_json"),
            "offer": ("mempool_submit_signed_offer_transaction_finality", "signed_offer_transaction_json"),
            "nft": ("mempool_submit_signed_nft_transaction", "signed_nft_transaction_json"),
            "deposit": ("mempool_submit_fastlane_primary_finality", "fastlane_primary_json"),
            "recovery": ("mempool_submit_fastlane_primary_finality", "fastlane_primary_json"),
        }[args.kind]
        payload = args.transaction.read_text(encoding="utf-8")
        client = PostFiatRpcClient(args.endpoint, timeout_seconds=120)
        params = {field: payload}
        if args.kind == "swap":
            parent = client.status()
            params.update(proxy_required_current_height=parent["block_height"],
                          proxy_required_parent_hash=parent["block_tip_hash"],
                          proxy_required_state_root=parent["state_root"])
        response = client.call_response(method, params)
        if args.kind == "nft":
            print(json.dumps({"status": "admitted", "result": response["result"]}, indent=2))
            return 0
        result = response["result"]["finality"]
        print(json.dumps(result, indent=2))
        return 0 if result["confirmed"] and result["receipt"]["accepted"] else 1
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, RpcClientError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
