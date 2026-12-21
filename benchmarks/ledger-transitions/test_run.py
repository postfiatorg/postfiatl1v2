"""Small offline tests for evidence integrity."""
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import batch_probe
from pathlib import Path
from shutil import copytree

HERE = Path(__file__).resolve().parent


class SampleTests(unittest.TestCase):
    def check(self, directory, error=None):
        result = subprocess.run([sys.executable, HERE / "run.py", "--check", directory],
                                capture_output=True, text=True)
        if error:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(len(result.stdout.splitlines()), 18)

    def test_recorded_samples(self):
        self.check(HERE / "sample")
        self.check(HERE / "repeat")

    def test_nested_and_matched_samples(self):
        for label, filename, field, reason in (
            ("loop", "loop.csv", -1, "inconsistent timers"),
            ("order", "reverse.csv", -1, "unexpected measurement"),
        ):
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                directory = copytree(HERE / label, Path(tmp) / label)
                cmd = [sys.executable, "-B", HERE / f"{label}_probe.py", "--check", directory]
                result = subprocess.run(cmd, capture_output=True, text=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(len(result.stdout.splitlines()), 5)
                path = directory / filename
                rows = path.read_text().splitlines()
                data = rows[1].split(",")
                data[field] = "0"
                rows[1] = ",".join(data)
                path.write_text("\n".join(rows) + "\n")
                info = directory / f"{label}.json"
                meta = json.loads(info.read_text())
                meta["hashes"][filename] = hashlib.sha256(path.read_bytes()).hexdigest()
                info.write_text(json.dumps(meta))
                result = subprocess.run(cmd, capture_output=True, text=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(reason, result.stderr)

    def test_compiler_boundary(self):
        with self.assertRaisesRegex(ValueError, "review the new loop"):
            batch_probe.generate("transfer src.balance dst.balance 7", "changed")
        loop = "example rule"
        with patch.object(batch_probe, "LOOP_SHA", hashlib.sha256(loop.encode()).hexdigest()):
            self.assertIn("checked_add(7u64)", batch_probe.generate(
                (HERE / "move.ledger").read_text(), loop))
            for instruction in ("transfer src.balance dst.trustline_id 7",
                                "transfer src.balance dst.balance 0",
                                "transfer src.balance dst.balance -1",
                                f"transfer src.balance dst.balance {2**64}"):
                with self.assertRaises(ValueError):
                    batch_probe.generate(instruction, loop)

    def test_batch_evidence(self):
        result = subprocess.run([sys.executable, "-B", HERE / "batch_probe.py",
                                 "--check", HERE / "batch"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(result.stdout.splitlines()), 5)

    def test_mutations(self):
        for change, reason in (("digest", "changed input"), ("lost", "incomplete"),
                               ("duplicate", "reordered"), ("zero", "invalid time"), ("nested", "invalid nested")):
            with self.subTest(change=change), tempfile.TemporaryDirectory() as tmp:
                directory = copytree(HERE / "sample", Path(tmp) / "run")
                path = directory / ("signed.csv" if change == "nested" else "lines.csv")
                rows = path.read_text().splitlines()
                if change == "nested":
                    rows[1] = "100,1,10,6,6"
                elif change == "duplicate":
                    rows[1] = rows[2]
                elif change == "zero":
                    rows[1] = rows[1].rsplit(",", 1)[0] + ",0"
                else:
                    rows.pop()
                path.write_text("\n".join(rows) + "\n")
                if change != "digest":
                    info = directory / "environment.json"
                    meta = json.loads(info.read_text())
                    meta["sha256"][path.name] = hashlib.sha256(path.read_bytes()).hexdigest()
                    info.write_text(json.dumps(meta))
                self.check(directory, reason)


if __name__ == "__main__":
    unittest.main()
