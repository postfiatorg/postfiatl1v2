"""Portable cursor validation and deterministic restart at every boundary."""
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

from postfiat_rpc.client import RpcProtocolError
from postfiat_rpc.history_sync import LedgerCheckpoint, iter_ledger_history


class Source:
    def __init__(self):
        self.headers = [dict(height=i, parent_hash=f"block{i-1}" if i > 1 else "genesis",
                             block_hash=f"block{i}", state_root=f"root{i}") for i in range(1, 5)]

    def status(self):
        return dict(chain_id="test", genesis_hash="g", protocol_version=1,
                    block_height=4, block_tip_hash="block4", state_root="root4")

    def blocks(self, *, from_height, limit):
        return [{"header": h} for h in self.headers if h["height"] >= from_height][:limit]


class HistoryTests(unittest.TestCase):
    def test_resume_from_each_boundary(self):
        expected = [cursor for _, cursor in iter_ledger_history(Source())]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "checkpoint"
            self.assertIsNone(LedgerCheckpoint.load(path))
            for cut in range(1, len(expected) + 1):
                expected[cut-1].save(path)
                suffix = list(iter_ledger_history(Source(), LedgerCheckpoint.load(path), page_size=2))
                self.assertEqual(expected[:cut] + [c for _, c in suffix], expected)

    def test_reject_wrong_anchor_and_domain(self):
        cursor = next(iter_ledger_history(Source()))[1]
        for field, value in (("block_hash", "other"), ("state_root", "other"), ("height", 6),
                             ("chain_id", "other"), ("protocol_version", 2), ("genesis_hash", "other")):
            with self.subTest(field=field), self.assertRaises(RpcProtocolError):
                list(iter_ledger_history(Source(), replace(cursor, **{field: value})))

    def test_missing_parent_or_tip_mismatch(self):
        for index, field in ((1, "parent_hash"), (3, "state_root")):
            source = Source()
            source.headers[index][field] = "other"
            with self.assertRaises(RpcProtocolError):
                list(iter_ledger_history(source))

    def test_failed_replacement_keeps_previous_checkpoint(self):
        first, second = [c for _, c in iter_ledger_history(Source())][:2]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "cursor"
            first.save(path)
            with patch("os.replace", side_effect=OSError("injected failure")), self.assertRaises(OSError):
                second.save(path)
            self.assertEqual(LedgerCheckpoint.load(path), first)
            self.assertEqual(list(path.parent.iterdir()), [path])
