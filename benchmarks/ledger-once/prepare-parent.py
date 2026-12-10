#!/usr/bin/env python3
"""Prepare the verified parent and public inputs for timing archived block 2259."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

SNAPSHOT_SHA256 = "5b773d01f8d6ae966eb7b4417a4e9a7a64f694a0e30323247597e7b07d902f8e"


def write_json(path, value):
    path.write_text(json.dumps(value, separators=(",", ":")) + "\n")


def prepare(replay, output, node, tests):
    latest = json.loads((replay / "latest.json").read_bytes())
    if latest["height"] != 2259 or latest["sha256"] != SNAPSHOT_SHA256:
        raise ValueError("this fixture requires the signed height-2259 snapshot named in README")
    verified = json.loads((replay / "replay.out").read_bytes())
    if not verified["verified"] or verified["tip_hash"] != latest["block_hash"]:
        raise ValueError("run release-replay-check to completion first")

    snapshot = replay / "unpacked" / Path(latest["file"]).stem
    output.mkdir()
    parent = output / "parent"
    parent.mkdir()
    for name in ("genesis.json", "governance.json", "bridge.json", "shielded.json",
                 "faucet_account.json", "validator_registry.json", "validator_registry_genesis.json",
                 "node_state.json", "mempool.json", "owned_locks.json", "owned_locks.wal",
                 "fastpay_speculative_effects_v1.json"):
        shutil.copyfile(snapshot / name, parent / name)
    shutil.copytree(snapshot / "pq_pool_pages_v1", parent / "pq_pool_pages_v1")
    shutil.copytree(replay / "store" / "pq_bodies_v1", parent / "pq_bodies_v1")

    def load(name):
        return json.loads((snapshot / name).read_bytes())

    blocks = load("blocks.json")
    block = blocks["blocks"].pop()
    prior = blocks["blocks"][-1]["header"]
    assert block["header"]["block_hash"] == verified["tip_hash"]
    assert prior["block_hash"] == block["header"]["parent_hash"]
    write_json(parent / "blocks.json", blocks)
    del blocks
    archive = load("batch_archive.json")
    entry = archive["batches"].pop()
    assert entry["batch_id"] == block["header"]["batch_id"]
    write_json(parent / "batch_archive.json", archive)
    del archive
    receipts = load("receipts.json")
    receipt = receipts.pop()
    assert block["receipt_ids"] == [receipt["tx_id"]] and receipt["accepted"]
    write_json(parent / "receipts.json", receipts)
    ordered = load("ordered_batches.json")
    assert ordered.pop() == entry["batch_id"]
    write_json(parent / "ordered_batches.json", ordered)

    # This specific block has one transfer, no newly anchored effects, a new
    # recipient and a fee burn. Full rebuild below checks the resulting root.
    assert not block.get("fastpay_pre_state_effects")
    batch = json.loads(entry["payload_json"])
    [transfer] = batch["transactions"]
    tx = transfer["unsigned"]
    ledger = load("ledger.json")
    accounts = {account["address"]: account for account in ledger["accounts"]}
    sender, recipient = accounts[tx["from"]], accounts[tx["to"]]
    assert sender["sequence"] == tx["sequence"] and receipt["state_expansion_fee"] > 0
    assert recipient["balance"] == tx["amount"] and recipient["sequence"] == 0
    assert not recipient.get("public_key_hex")
    ledger["accounts"].remove(recipient)
    sender["sequence"] -= 1
    sender["balance"] += tx["amount"] + tx["fee"]
    write_json(parent / "ledger.json", ledger)
    manifest = load("snapshot_manifest.json")
    tip = dict(schema="postfiat-chain-tip-v1", chain_id=latest["chain_id"],
               genesis_hash=manifest["genesis_hash"], protocol_version=manifest["protocol_version"],
               height=prior["height"], block_hash=prior["block_hash"], state_root=prior["state_root"],
               ordered_batch_count=len(ordered), receipt_count=len(receipts), history_base_height=0)
    write_json(parent / "chain_tip.json", tip)

    write_json(output / "archived-block.json", block)
    (output / "archived-batch.json").write_text(entry["payload_json"])
    subprocess.run([tests, "tests::block_ledger_work::seal_profile_parent", "--exact", "--ignored"],
                   check=True, env={**os.environ, "POSTFIAT_BLOCK_PROFILE_PARENT": str(parent)})
    subprocess.run([node, "storage-rebuild-transactional", "--offline-confirmed", "--data-dir",
                    parent, "--output-dir", parent / "generation", "--expected-tip", prior["block_hash"],
                    "--expected-state-root", prior["state_root"]], check=True)
    subprocess.run([node, "block-certificate-from-archive", "--data-dir", replay / "store",
                    "--block-file", output / "archived-block.json", "--batch-file",
                    output / "archived-batch.json", "--certificate-file", output / "certificate.json"],
                   check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("verified_replay_dir", "new_fixture_dir", "node_binary", "node_libtest_binary"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    prepare(*(path.resolve() for path in vars(args).values()))
