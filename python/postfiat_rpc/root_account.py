"""Submit transactions prepared by the offline postfiat-root-account signer."""

import argparse
import json
import sys
import subprocess
from pathlib import Path

from .client import PostFiatRpcClient, RpcClientError


def inspect_account(args):
    """Use the node's exported genesis, whose exact bytes identify its configured window."""
    client = PostFiatRpcClient(args.endpoint)
    status = client.status()
    digest = subprocess.run(
        ["postfiat-root-account", "genesis-digest", str(args.genesis)], capture_output=True, text=True, check=True
    ).stdout.strip()
    if status["genesis_hash"] != digest:
        raise ValueError("genesis digest differs from the node")
    genesis = json.loads(args.genesis.read_text(encoding="utf-8"))
    if not genesis.get("root_account_hash"):
        raise ValueError("the genesis does not select root accounts")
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
    order_domain = order["order"]["domain"]
    report = next(iter(peers.values())).fastpay_recovery_committee(order["order"]["recovery"]["committee_epoch"])
    committee = report["committee"]
    if (not report["active"] or order_domain["chain_id"] != report["chain_id"]
            or order_domain["genesis_hash"] != report["genesis_hash"]
            or order_domain["registry_id"] != committee["registry_root"]):
        raise ValueError("signed order must name the active committee on this chain")
    voters = [member["validator_id"] for member in committee["validators"]]
    if set(voters) - peers.keys():
        raise ValueError("topology is missing committee members")
    prefix = "owned_unwrap" if args.family == "unwrap" else "owned"
    signed = json.dumps(order, separators=(",", ":"))
    votes = [
        peers[v].call_response(prefix + "_sign_v3", {"validator_id": v, "order_json": signed})["result"]
        for v in voters
    ]
    certificate = {**order, "votes": votes[:committee["quorum"]]}
    encoded = json.dumps(certificate, separators=(",", ":"))
    acknowledgements = [
        peers[v].call_response(prefix + "_apply_v3", {"validator_id": v, "cert_json": encoded})["result"]
        for v in voters
    ]
    print(json.dumps({"certificate": certificate, "acknowledgements": acknowledgements}, indent=2))
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    submit = commands.add_parser("submit", help="Submit a signed transaction to the current proposer and wait for its receipt")
    submit.add_argument("endpoint", help="Proposer RPC host:port")
    submit.add_argument("kind", choices=("transfer", "asset", "deposit"))
    submit.add_argument("transaction", type=Path, help="Signed transaction JSON")
    fastpay = commands.add_parser("fastpay", help="Collect committee signatures for a signed order and apply its certificate")
    fastpay.add_argument("topology", type=Path, help="Network topology JSON with committee RPC endpoints")
    fastpay.add_argument("family", choices=("transfer", "unwrap"))
    fastpay.add_argument("order", type=Path, help="Signed FastPay v3 order JSON")
    objects = commands.add_parser("objects", help="List FastPay objects for an everyday public key")
    objects.add_argument("endpoint", help="RPC host:port")
    objects.add_argument("public_key", type=Path, help="Raw everyday public-key file")
    inspect = commands.add_parser("inspect", help="Show root policy, next-block allowance, reserves, offers, escrows, trustlines and NFTs")
    inspect.add_argument("endpoint", help="RPC host:port")
    inspect.add_argument("address", help="Root account address")
    inspect.add_argument("genesis", type=Path, help="Public genesis JSON for this chain")
    args = parser.parse_args()
    try:
        if args.command == "inspect":
            return inspect_account(args)
        if args.command == "fastpay":
            return settle_fastpay(args)
        if args.command == "objects":
            inventory = PostFiatRpcClient(args.endpoint).owned_objects_all(args.public_key.read_bytes().hex())
            print(json.dumps(inventory, indent=2))
            return 0
        method, field = {
            "transfer": ("mempool_submit_signed_transfer_finality", "signed_transfer_json"),
            "asset": ("mempool_submit_signed_asset_transaction_finality", "signed_asset_transaction_json"),
            "deposit": ("mempool_submit_fastlane_primary_finality", "fastlane_primary_json"),
        }[args.kind]
        payload = args.transaction.read_text(encoding="utf-8")
        response = PostFiatRpcClient(args.endpoint, timeout_seconds=120).call_response(method, {field: payload})
        result = response["result"]["finality"]
        print(json.dumps(result, indent=2))
        return 0 if result["confirmed"] and result["receipt"]["accepted"] else 1
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, RpcClientError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
