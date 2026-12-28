#!/usr/bin/env python3
"""Prepare and replay the last 200 certified blocks of the signed 2259 archive."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

from importlib import import_module

fixture = import_module("prepare-parent")
START = 2060
END = 2259


def prepare(replay, work, node, tests, replayed_ledger=None):
    latest = json.loads((replay / "latest.json").read_bytes())
    verified = json.loads((replay / "replay.out").read_bytes())
    if (latest["sha256"] != fixture.SNAPSHOT_SHA256 or not verified["verified"]
            or latest["height"] != END or latest["block_hash"] != verified["tip_hash"]):
        raise ValueError("expected the verified signed 2259 archive")
    parent = work / "parent"
    parent.mkdir(parents=True)
    snapshot = replay / "unpacked" / Path(latest["file"]).stem
    for name in ("genesis.json", "governance.json", "bridge.json", "shielded.json",
                 "faucet_account.json", "validator_registry.json", "validator_registry_genesis.json",
                 "node_state.json", "mempool.json", "owned_locks.json", "owned_locks.wal",
                 "fastpay_speculative_effects_v1.json"):
        shutil.copyfile(snapshot / name, parent / name)
    shutil.copytree(snapshot / "pq_pool_pages_v1", parent / "pq_pool_pages_v1")
    shutil.copytree(replay / "store" / "pq_bodies_v1", parent / "pq_bodies_v1")

    def load(name):
        return json.loads((snapshot / name).read_bytes())

    log = load("blocks.json")
    tail = log["blocks"][-200:]
    del log["blocks"][-200:]
    prior = log["blocks"][-1]["header"]
    assert prior["height"] == START - 1 and prior["block_hash"] == tail[0]["header"]["parent_hash"]
    fixture.write_json(parent / "blocks.json", log)
    del log
    archive = load("batch_archive.json")
    batches = archive["batches"][-200:]
    del archive["batches"][-200:]
    fixture.write_json(parent / "batch_archive.json", archive)
    receipts = load("receipts.json")
    ordered = load("ordered_batches.json")
    for height, block, entry, receipt, batch_id in zip(
            range(START, END + 1), tail, batches, receipts[-200:], ordered[-200:], strict=True):
        h = block["header"]
        assert (h["height"], h["batch_id"], h["batch_kind"]) == (height, batch_id, "transparent")
        assert entry["batch_id"] == batch_id and block["receipt_ids"] == [receipt["tx_id"]]
        assert not block.get("fastpay_pre_state_effects")
        dest = work / str(height)
        dest.mkdir()
        fixture.write_json(dest / "block.json", block)
        fixture.write_json(dest / "receipts.json", [receipt])
        (dest / "batch.json").write_text(entry["payload_json"])
    fixture.write_json(parent / "ordered_batches.json", ordered[:-200])
    fixture.write_json(parent / "receipts.json", receipts[:-200])
    tip = dict(load("snapshot_manifest.json"))
    fixture.write_json(parent / "chain_tip.json", dict(
        schema="postfiat-chain-tip-v1", chain_id=latest["chain_id"], genesis_hash=tip["genesis_hash"],
        protocol_version=tip["protocol_version"], height=prior["height"], block_hash=prior["block_hash"],
        state_root=prior["state_root"], ordered_batch_count=len(ordered)-200,
        receipt_count=len(receipts)-200, history_base_height=0))

    # Replay computes the predecessor ledger. The rebuild independently checks
    # that the entire parent (including governance, bridge and shielded) matches.
    if replayed_ledger:
        shutil.copyfile(replayed_ledger, parent / "ledger.json")
    else:
        subprocess.run([tests, "tests::block_ledger_work::archived_replay_rows", "--exact", "--ignored"],
                       check=True, env={**os.environ, "POSTFIAT_BLOCK_PROFILE_TRACE": "1",
                                        "POSTFIAT_BLOCK_PROFILE_STORE": str(replay / "store"),
                                        "POSTFIAT_BLOCK_PROFILE_PARENT_LEDGER": str(parent / "ledger.json")})
    subprocess.run([tests, "tests::block_ledger_work::seal_profile_parent", "--exact", "--ignored"],
                   check=True, env={**os.environ, "POSTFIAT_BLOCK_PROFILE_PARENT": str(parent)})
    subprocess.run([node, "storage-rebuild-transactional", "--offline-confirmed", "--data-dir",
                    parent, "--output-dir", parent / "generation", "--expected-tip", prior["block_hash"],
                    "--expected-state-root", prior["state_root"]], check=True)
    for height in range(START, END + 1):
        dest = work / str(height)
        subprocess.run([node, "block-certificate-from-archive", "--data-dir", parent,
                        "--block-file", dest / "block.json", "--batch-file", dest / "batch.json",
                        "--certificate-file", dest / "certificate.json"], check=True,
                       stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("verified_replay_dir", "new_fixture_dir", "node_binary", "node_libtest_binary"):
        parser.add_argument(arg, type=Path)
    parser.add_argument("--replayed-ledger", type=Path, help="reuse the ledger exported by the height-2059 replay probe")
    args = parser.parse_args()
    prepare(*(path.resolve() if path else None for path in vars(args).values()))
