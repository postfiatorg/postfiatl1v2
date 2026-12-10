"""scripts/block-byte-account: the parts of a block add up to the record."""

from __future__ import annotations

import base64
import contextlib
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import struct
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "block-byte-account"


def load():
    loader = importlib.machinery.SourceFileLoader("block_byte_account", str(SCRIPT))
    spec = importlib.util.spec_from_loader("block_byte_account", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def v2_vote(phase: str, validator: str) -> dict:
    return {
        "schema": "postfiat-consensus-vote-v2",
        "domain": {"schema": "d", "chain_id": "c", "genesis_hash": "g" * 96,
                   "protocol_version": 1, "committee_epoch": 0, "committee_root": "r" * 96},
        "round": {"height": 3, "view": 0},
        "phase": phase,
        "block": {"height": 3, "block_id": "b" * 96},
        "validator": validator,
        "signature": {"algorithm_id": "ML-DSA-65", "signer": validator,
                      "public_key_hex": "ab" * 1952, "signature_hex": "cd" * 3309},
    }


def qc(phase: str, names: list[str]) -> dict:
    return {"schema": "q", "round": {"height": 3, "view": 0}, "phase": phase,
            "validators": names, "quorum": 3, "votes": [v2_vote(phase, n) for n in names],
            "certificate_id": "i" * 96}


def block(n: int) -> dict:
    names = [f"validator-{i}" for i in range(n)]
    return {
        "header": {
            "height": 3, "view": 0, "parent_hash": "p" * 96, "batch_id": "x" * 96,
            "certificate": {
                "validators": names, "quorum": 3, "registry_root": "r" * 96,
                "votes": [{"vote_id": "v" * 96, "validator": name, "accept": True,
                           "algorithm_id": "ML-DSA-65", "registry_root": "r" * 96,
                           "signature_hex": "ef" * 3309} for name in names],
            },
            "consensus_v2_commit": {"schema": "c", "proposal": {"signature": {"signature_hex": "00"}},
                                    "prepare_qc": qc("prepare", names),
                                    "precommit_qc": qc("precommit", names)},
            "block_hash": "h" * 96,
        },
        "receipt_ids": ["t" * 96],
    }


class BlockByteAccountTest(unittest.TestCase):
    def test_parts_and_vote_fields_add_up_to_the_record(self):
        module = load()
        record = block(4)
        report = module.account(record, {"batch_id": "x" * 96, "payload_json": '{"a":"b"}'})
        total = len(json.dumps(record, separators=(",", ":")))
        self.assertEqual(report["record_bytes"], total)
        self.assertEqual(sum(n for _, n, _ in report["parts"]), total)
        votes = {name: count for name, _, count in report["parts"] if count is not None}
        self.assertEqual(votes, {"block certificate: votes": 4, "prepare_qc: votes": 4,
                                 "precommit_qc: votes": 4})
        prepare = report["votes"]["prepare_qc vote (ConsensusV2Vote)"]
        self.assertEqual(prepare["public_key_decoded_bytes"], 1952)
        self.assertEqual(prepare["signature_decoded_bytes"], 3309)
        self.assertEqual(sum(n for _, n in prepare["fields"]), prepare["bytes"])
        certificate = report["votes"]["block certificate vote (BlockCertificateVote)"]
        self.assertEqual(certificate["public_key_decoded_bytes"], 0)
        self.assertEqual(report["transactions"]["payload_json_bytes"], 9)

    def test_compact_vote_field_sizes_include_all_four_certificate_kinds(self):
        module = load()
        record = block(1)
        header = record["header"]
        commit = header["consensus_v2_commit"]
        commit["timeout_certificate"] = qc("timeout", ["validator-0"])
        certificates = (header["certificate"], commit["prepare_qc"], commit["precommit_qc"],
                        commit["timeout_certificate"])
        for kind, certificate in enumerate(certificates, 1):
            del certificate["votes"]
            certificate["quorum"] = 1
            root = bytes(48)
            if kind == 1:
                certificate["registry_root"] = root.hex()
            else:
                certificate["domain"] = {"committee_root": root.hex()}
            raw = struct.pack(">BB48sHHHBH", 1, kind, root, 1, 1, 0, 1, 3309) + bytes(3309)
            certificate["vote_set"] = base64.b64encode(raw).decode()
        proposal_raw = struct.pack(">BB48sHHHBH", 1, 5, root, 1, 1, 0, 1, 3309) + bytes(3309)
        commit["proposal"] = {"signature_set": base64.b64encode(proposal_raw).decode(),
                              "proposer": "validator-0", "domain": {"committee_root": root.hex()}}
        commit["prior_qcs"] = [commit["prepare_qc"], commit["precommit_qc"]]
        report = module.account(record, None)
        self.assertEqual(len(report["votes"]), 7)
        for name, table in report["votes"].items():
            self.assertIn("compact binary record", name)
            self.assertEqual(table["bytes"], 3314)
            self.assertEqual(table["signature_decoded_bytes"], 3309)
            self.assertEqual(table["public_key_decoded_bytes"], 0)
            self.assertEqual(sum(n for _, n in table["fields"]), table["bytes"])

    def test_reads_an_authenticated_jsonl_log_and_picks_the_height(self):
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "blocks.append.jsonl"
            rows = []
            for height in (1, 2):
                record = block(4)
                record["header"]["height"] = height
                rows.append(json.dumps({"pftmac": "v1", "chain": "genesis", "record": record, "mac": "m"}))
            path.write_text("\n".join(rows) + "\n")
            blocks = module.load_blocks(Path(folder))
            self.assertEqual([b["header"]["height"] for b in blocks], [1, 2])

    def test_data_folder_merges_tagged_blocks_json_and_the_append_log(self):
        # After snapshot-import (or a prune) blocks.json holds the old blocks
        # with an integrity line, and new blocks go to the append log.
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            write_state(Path(folder) / "blocks.json", {"blocks": [at_height(1), at_height(2)]})
            write_envelopes(Path(folder) / "blocks.append.jsonl", [at_height(2), at_height(3)])
            blocks = module.load_blocks(Path(folder))
            self.assertEqual([b["header"]["height"] for b in blocks], [1, 2, 3])

    def test_tagged_blocks_json_without_an_append_log_loads(self):
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            write_state(Path(folder) / "blocks.json", {"blocks": [at_height(1), at_height(2)]})
            blocks = module.load_blocks(Path(folder))
            self.assertEqual([b["header"]["height"] for b in blocks], [1, 2])
            self.assertEqual(module.load_blocks(Path(folder) / "blocks.json"), blocks)

    def test_appended_block_must_match_or_extend_blocks_json(self):
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            write_state(Path(folder) / "blocks.json", {"blocks": [at_height(1), at_height(2)]})
            changed = at_height(2)
            changed["header"]["view"] = 1
            write_envelopes(Path(folder) / "blocks.append.jsonl", [changed])
            with self.assertRaisesRegex(SystemExit, "appended block height 2 conflicts"):
                module.load_blocks(Path(folder))
            write_envelopes(Path(folder) / "blocks.append.jsonl", [at_height(4)])
            with self.assertRaisesRegex(SystemExit, "height 4 does not extend materialized tip 2"):
                module.load_blocks(Path(folder))

    def test_default_batch_lookup_reads_tagged_archive_beside_the_append_archive(self):
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            record = at_height(1)
            write_envelopes(Path(folder) / "blocks.append.jsonl", [record])
            batch = {"batch_kind": "transfer", "batch_id": record["header"]["batch_id"],
                     "payload_json": '{"a":"b"}'}
            other = {"batch_kind": "transfer", "batch_id": "y" * 96, "payload_json": "{}"}
            write_state(Path(folder) / "batch_archive.json", {"batches": [batch]})
            write_envelopes(Path(folder) / "batch_archive.append.jsonl", [other])
            self.assertEqual(module.find_batch(Path(folder), batch["batch_id"]), batch)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                module.main([folder, "--json"])
            self.assertEqual(json.loads(out.getvalue())["transactions"]["payload_json_bytes"], 9)


def at_height(height: int) -> dict:
    record = block(1)
    record["header"]["height"] = height
    return record


def write_state(path: Path, value: dict) -> None:
    """A state file as a data folder holds it: pretty JSON, then the integrity line."""
    path.write_text(json.dumps(value, indent=2) + "\npftmac1:" + "ab" * 48 + "\n")


def write_envelopes(path: Path, records: list) -> None:
    path.write_text("".join(json.dumps({"pftmac": "v1", "chain": "c" * 96, "record": record, "mac": "m" * 96}) + "\n"
                            for record in records))


if __name__ == "__main__":
    unittest.main()
