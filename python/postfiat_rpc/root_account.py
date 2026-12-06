"""Submit transactions prepared by the offline postfiat-root-account signer."""

import argparse
import json
import sys
from pathlib import Path

from .client import PostFiatRpcClient, RpcClientError


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    submit = commands.add_parser("submit", help="Submit a signed transaction to the current proposer and wait for its receipt")
    submit.add_argument("endpoint", help="Proposer RPC host:port")
    submit.add_argument("kind", choices=("transfer", "asset", "deposit"))
    submit.add_argument("transaction", type=Path, help="Signed transaction JSON")
    args = parser.parse_args()
    method, field = {
        "transfer": ("mempool_submit_signed_transfer_finality", "signed_transfer_json"),
        "asset": ("mempool_submit_signed_asset_transaction_finality", "signed_asset_transaction_json"),
        "deposit": ("mempool_submit_fastlane_primary_finality", "fastlane_primary_json"),
    }[args.kind]
    try:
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
