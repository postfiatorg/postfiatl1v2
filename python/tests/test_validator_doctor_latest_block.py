"""scripts/testnet-validator-doctor: latest_committed_block comes from the node."""

from __future__ import annotations

import base64
import contextlib
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "testnet-validator-doctor"

# A data folder's blocks.json as the node writes it: pretty JSON, then the
# keyed integrity line (crates/storage/src/integrity.rs). The blocks
# themselves are in blocks.append.jsonl, which the doctor must not need.
TAGGED_BLOCKS_JSON = '{\n  "blocks": []\n}\npftmac1:' + "ab" * 48 + "\n"

# Answers `rpc --method blocks` with reply.json, records every call, and
# fails every other command the way a stopped node's tools can.
STUB_NODE = """#!{python}
import json, pathlib, sys
here = pathlib.Path(__file__).resolve().parent
with open(here / "calls.jsonl", "a", encoding="utf-8") as calls:
    calls.write(json.dumps(sys.argv[1:]) + "\\n")
args = sys.argv[1:]
if args[:1] == ["rpc"] and "blocks" in args:
    reply = here / "reply.json"
    if not reply.exists():
        sys.stderr.write("stub node: cannot open the block store\\n")
        sys.exit(1)
    sys.stdout.write(reply.read_text(encoding="utf-8"))
    sys.exit(0)
sys.stderr.write("stub node: not answered\\n")
sys.exit(1)
"""


def load():
    loader = importlib.machinery.SourceFileLoader("testnet_validator_doctor", str(SCRIPT))
    spec = importlib.util.spec_from_loader("testnet_validator_doctor", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def full_block(height: int, voters: list[str]) -> dict:
    names = ["validator-0", "validator-1", "validator-2"]
    return {
        "header": {
            "height": height, "view": 0, "parent_hash": "p" * 96, "batch_id": "x" * 96,
            "batch_kind": "transfer", "block_hash": "h" * 96, "proposer": "validator-0",
            "receipt_count": 1, "state_root": "s" * 96, "certificate_id": "c" * 96,
            "certificate": {
                "validators": names, "quorum": 3, "registry_root": "r" * 96,
                "votes": [{"vote_id": "v" * 96, "validator": name, "accept": True,
                           "algorithm_id": "ML-DSA-65", "registry_root": "r" * 96,
                           "signature_hex": "ef" * 3309} for name in voters],
            },
        },
        "receipt_ids": ["t" * 96],
    }


def compact_block(height: int, positions: list[int]) -> dict:
    names = ["validator-0", "validator-1", "validator-2", "validator-3"]
    root = bytes(48)
    raw = struct.pack(">BB48sHH", 1, 1, root, len(names), len(positions))
    for position in positions:
        raw += struct.pack(">HBH", position, 1, 3309) + bytes(3309)
    record = full_block(height, [])
    record["header"]["certificate"] = {
        "validators": names, "quorum": 3, "registry_root": root.hex(),
        "vote_set": base64.b64encode(raw).decode(),
    }
    return record


def rpc_reply(result, ok: bool = True, error=None) -> dict:
    return {"version": "postfiat-local-rpc-v1", "id": "local-1", "ok": ok,
            "result": result, "error": error, "events": []}


class LatestCommittedBlockTest(unittest.TestCase):
    def run_doctor(self, reply: dict | None) -> tuple[dict, list[list[str]]]:
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            data_dir = root / "validator-0"
            data_dir.mkdir()
            (data_dir / "blocks.json").write_text(TAGGED_BLOCKS_JSON, encoding="utf-8")
            stub_dir = root / "bin"
            stub_dir.mkdir()
            node = stub_dir / "postfiat-node"
            node.write_text(STUB_NODE.replace("{python}", sys.executable), encoding="utf-8")
            node.chmod(0o755)
            if reply is not None:
                (stub_dir / "reply.json").write_text(json.dumps(reply), encoding="utf-8")
            output = root / "report.json"
            with contextlib.redirect_stdout(io.StringIO()):
                module.main([
                    "--data-dir", str(data_dir), "--no-build", "--node-bin", str(node),
                    "--log-dir", str(root / "logs"), "--output", str(output),
                    "--command-timeout-seconds", "30",
                ])
            report = json.loads(output.read_text(encoding="utf-8"))
            calls_path = stub_dir / "calls.jsonl"
            calls = [json.loads(line) for line in calls_path.read_text().splitlines()]
            calls = [[arg.replace(str(data_dir), "<data-dir>") for arg in call] for call in calls]
        return report["validators"][0]["latest_committed_block"], calls

    def test_trailer_tagged_store_reports_the_nodes_last_block(self):
        latest, calls = self.run_doctor(
            rpc_reply([full_block(3, ["validator-0", "validator-2"])]))
        self.assertIn(["rpc", "--data-dir", "<data-dir>", "--method", "blocks", "--limit", "1"], calls)
        self.assertEqual(latest["available"], True, latest)
        self.assertEqual(latest["height"], 3)
        self.assertEqual(latest["block_id"], "h" * 96)
        self.assertEqual(latest["certificate_id"], "c" * 96)
        self.assertEqual(latest["certificate_vote_count"], 2)

    def test_compact_certificate_votes_are_counted(self):
        latest, _ = self.run_doctor(rpc_reply([compact_block(5, [0, 1, 3])]))
        self.assertEqual(latest["available"], True, latest)
        self.assertEqual(latest["height"], 5)
        self.assertEqual(latest["certificate_vote_count"], 3)

    def test_empty_chain_is_genesis_not_an_error(self):
        latest, _ = self.run_doctor(rpc_reply([]))
        self.assertEqual(latest, {"available": True, "height": 0, "block_id": "genesis",
                                  "certificate_id": None, "certificate_vote_count": None})

    def test_node_command_failure_is_unavailable_with_a_reason(self):
        latest, _ = self.run_doctor(None)
        self.assertEqual(latest["available"], False)
        self.assertTrue(latest["reason"].startswith("rpc_blocks_failed: "), latest)
        self.assertIn("cannot open the block store", latest["reason"])

    def test_rpc_error_reply_is_unavailable_with_a_reason(self):
        latest, _ = self.run_doctor(rpc_reply(None, ok=False, error={"code": "storage"}))
        self.assertEqual(latest["available"], False)
        self.assertTrue(latest["reason"].startswith("rpc_blocks_error: "), latest)


if __name__ == "__main__":
    unittest.main()
