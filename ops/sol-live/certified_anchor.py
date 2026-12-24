#!/usr/bin/env python3
"""Verify a public capture locally and export the current Solana epoch for governance."""

import argparse
import hashlib
import json
import struct
import subprocess
import tempfile
import urllib.request
from pathlib import Path

from solders.hash import Hash
from solders.pubkey import Pubkey

MAINNET = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def metadata(slot, ranks, shreds, epoch, schedule):
    first = epoch["absoluteSlot"] - epoch["slotIndex"]
    size = schedule["slotsPerEpoch"]
    require(
        not schedule["warmup"]
        and size == epoch["slotsInEpoch"]
        and first == epoch["epoch"] * size,
        "unexpected mainnet epoch schedule",
    )
    require(
        first <= slot <= epoch["absoluteSlot"], "bank outside current finalized epoch"
    )
    require(len(shreds) >= 131 and len(ranks) >= 20, "truncated archive")
    count = struct.unpack_from("<I", ranks, 16)[0]
    require(count and len(ranks) == 20 + count * 56, "invalid validator count")
    keys = sorted(ranks[i : i + 48] for i in range(20, len(ranks), 56))
    require(len(set(keys)) == count, "duplicate validator")
    table = struct.pack("<I", count) + b"".join(keys)
    return {
        "genesis_b58": MAINNET,
        "genesis_hash": bytes(Hash.from_string(MAINNET)).hex(),
        "shred_version": struct.unpack_from("<H", shreds, 52 + 77)[0],
        "slots_per_epoch": size,
        "epoch_warmup": False,
        "certified_bank_slot": slot,
        "anchor_slot": first,
        "anchor": {
            "epoch": epoch["epoch"],
            "validator_set_hash": hashlib.sha256(
                b"postfiat.pfusdc.solana.validator_set.v1" + ranks
            ).hexdigest(),
            "total_stake": str(int.from_bytes(ranks[:16], "little")),
            "known_key_table_hash": hashlib.sha256(
                b"postfiat.pfusdc.solana.known_keys.v1" + table
            ).hexdigest(),
        },
        "ranked_validators": count,
    }


def export(bank, capture, output, rpc, vault, binding):
    slot = int(bank.name)
    output.parent.mkdir(parents=True, exist_ok=True)
    require(not output.exists(), "output exists")
    require(not (bank / "path").exists(), "expected direct certificate")
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        stage = Path(tmp) / "verified"
        archive = stage / "archive"
        source = archive / str(slot)
        source.mkdir(parents=True)
        for name in ("validators", "state", "shreds", "certificate", "finalized-id"):
            path = bank / name
            require(path.is_file() and not path.is_symlink(), f"invalid {name}")
            (source / name).write_bytes(path.read_bytes())
        state = (source / "state").read_bytes()
        require(state[32:96] == bytes(vault) + bytes(binding), "wrong vault or route")
        result = subprocess.run(
            [capture, "build", archive, str(slot), stage / "witness"],
            check=True,
            capture_output=True,
            text=True,
            timeout=120,
        )
        require(rpc("getGenesisHash", []) == MAINNET, "wrong Solana genesis")
        public = rpc(
            "getBlock",
            [
                slot,
                {
                    "commitment": "finalized",
                    "transactionDetails": "none",
                    "rewards": False,
                    "maxSupportedTransactionVersion": 0,
                },
            ],
        )
        # The certificate signs a block ID, while getBlock returns a PoH hash.
        shreds = (source / "shreds").read_bytes()
        require(
            struct.unpack_from("<QQ", shreds) == (slot, public["parentSlot"])
            and str(Hash.from_bytes(state[136:168])) == public["blockhash"]
            and str(Hash.from_bytes(state[2256:2288])) == public["previousBlockhash"],
            "bank or parent differs from finalized RPC",
        )
        ranks = (source / "validators").read_bytes()
        meta = metadata(
            slot,
            ranks,
            shreds,
            rpc("getEpochInfo", [{"commitment": "finalized"}]),
            rpc("getEpochSchedule", []),
        )
        (stage / "validators").write_bytes(ranks)
        (stage / "anchor-meta.json").write_text(json.dumps(meta, indent=2) + "\n")
        stage.rename(output)
        print(result.stdout.strip(), result.stderr.strip())
        print(json.dumps(meta))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "bank", type=Path, help="archive directory named by certified slot"
    )
    parser.add_argument("output", type=Path, help="new export directory")
    parser.add_argument("--capture", default="pfusdc-sol-capture")
    parser.add_argument("--vault", required=True, type=Pubkey.from_string)
    parser.add_argument("--binding", required=True, type=Hash.from_string)
    parser.add_argument("--rpc", default="https://api.mainnet-beta.solana.com")
    args = parser.parse_args()

    def rpc(method, params):
        body = json.dumps(
            {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
        ).encode()
        request = urllib.request.Request(
            args.rpc, body, {"Content-Type": "application/json"}
        )
        with urllib.request.urlopen(request, timeout=20) as response:
            return json.load(response)["result"]

    export(args.bank, args.capture, args.output, rpc, args.vault, args.binding)


if __name__ == "__main__":
    main()
