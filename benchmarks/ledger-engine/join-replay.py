#!/usr/bin/env python3
"""Join measured heights to the verified public snapshot and summarize isolated transactions."""
import argparse
import csv
import json
from collections import defaultdict
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("snapshot", type=Path, help="unpacked public snapshot with plain JSON")
parser.add_argument("keyed_log", type=Path)
parser.add_argument("main_log", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()


def measurements(path, prefix, columns):
    found = {}
    for line in path.read_text().splitlines():
        if line.startswith(prefix):
            raw = line[len(prefix):].split(",")
            h = int(raw.pop(0))
            if h in found or len(raw) != columns:
                raise ValueError(f"duplicate or malformed row at {h}")
            found[h] = raw
    if "test result: ok. 1 passed;" not in path.read_text():
        raise ValueError(f"missing final replay verification in {path}")
    return found


def kinds(archived):
    payload = archived["payload_json"]
    if payload.startswith("pf-pq-refs-v1\n"):
        _, actions = json.loads(payload.split("\n", 1)[1])
        return ["pq_payment_v1" if "pq_body_v1" in action else action["kind"] for action in actions]
    result = []
    batch = json.loads(payload)
    # Execution emits one receipt for a storage record and its authorization.
    authorizations = {
        record["authorization_amendment_id"]
        for group in ("storage_commitment_activations", "storage_commitment_cancellations")
        for record in batch.get(group, [])
    }
    for group, transactions in batch.items():
        if not isinstance(transactions, list):
            continue
        for tx in transactions:
            if archived["batch_kind"] == "governance":
                if group != "amendments" or tx["amendment_id"] not in authorizations:
                    result.append("governance." + group)
            elif group == "atomic_swap_transactions":
                result.append("atomic_swap")
            elif group == "actions":
                result.append(tx["kind"])
            elif group == "fastlane_primary_transactions":
                operation = tx["operation"]
                kind = "fastlane." + operation["kind"]
                if kind == "fastlane.control":
                    kind += "." + operation["certificate"]["action"]["kind"]
                result.append(kind)
            else:
                result.append(tx["unsigned"]["transaction_kind"])
    return result


keyed = measurements(args.keyed_log, "LEDGER_ROW ", 5)
main = measurements(args.main_log, "MAIN_ROW ", 2)
with (args.snapshot / "blocks.json").open() as f:
    blocks = json.load(f)["blocks"]
with (args.snapshot / "batch_archive.json").open() as f:
    archived = {r["batch_id"]: r for r in json.load(f)["batches"]}
heights = set(range(1, len(blocks) + 1))
if len(blocks) != 2259 or set(keyed) != heights or set(main) != heights:
    raise ValueError("incomplete archive coverage")
expected_tip = "37e32467f7db5b2c40080d6035db06b7fcd6d1b9177737fd9ec8f83202b2f7c74c916527797f15d025e05df4a8b7c952"
if blocks[-1]["header"]["block_hash"] != expected_tip:
    raise ValueError("unexpected public archive tip")
catalog = Path(__file__).with_name("transaction-fields.csv")
with catalog.open() as f:
    possible = {r["kind"]: set(filter(None, r["possible_write_fields"].split("|"))) for r in csv.DictReader(f)}
observed = defaultdict(list)
args.output.mkdir(parents=True, exist_ok=True)
with (args.output / "blocks.csv").open("w") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(("height", "block_id", "changed", "keyed_us", "paired_storage_us", "paired_primary_root_us",
                "main_storage_us", "main_primary_root_us", "fastpay_pre_effects", "kinds", "changed_fields"))
    for block in blocks:
        header = block["header"]
        height = header["height"]
        count, us, paired_storage, paired_root, fields = keyed[height]
        batch = archived[header["batch_id"]]
        ops = kinds(batch)
        if len(ops) != len(block["receipt_ids"]):
            raise ValueError(f"transaction attribution count at {height}")
        effects = block.get("fastpay_pre_state_effects", [])
        sources = ops + ["fastpay.pre_state." + effect["operation"] for effect in effects]
        actual = set(filter(None, fields.split("|")))
        if batch["batch_kind"] == "transparent" and "nfts" in actual:
            sources.append("block.nft_activation")
        allowed = set().union(*(possible[kind] for kind in sources))
        if not actual <= allowed:
            raise ValueError(f"unexpected fields at {height} for {sources}: {actual - allowed}")
        w.writerow((height, header["block_hash"], count, us, paired_storage, paired_root, *main[height], len(effects),
                    "|".join(ops), fields))
        # A block delta cannot be divided between two transactions or between
        # a transaction and a pre-state fence without intermediate snapshots.
        if len(ops) == 1 and not effects:
            kind = ops[0]
            observed[kind].append((int(count), height, actual))

with (args.output / "isolated-transactions.csv").open("w") as f:
    w = csv.writer(f, lineterminator="\n")
    w.writerow(("kind", "isolated_blocks", "max_changed", "first_height_at_max", "observed_changed_fields"))
    for kind in sorted(possible):
        rows = observed[kind]
        max_count = max((r[0] for r in rows), default=None)
        where = next((h for count,h,_ in rows if count == max_count), None)
        fields = set().union(*(r[2] for r in rows))
        w.writerow((kind, len(rows), max_count, where, "|".join(sorted(fields))))
