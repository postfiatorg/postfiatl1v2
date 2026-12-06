"""Submit transactions prepared by the offline postfiat-root-account signer."""

import argparse
import json
import sys
from pathlib import Path

from .client import PostFiatRpcClient, RpcClientError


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
    args = parser.parse_args()
    try:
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
    except (OSError, ValueError, KeyError, RpcClientError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
