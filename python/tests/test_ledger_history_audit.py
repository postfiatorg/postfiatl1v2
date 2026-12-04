"""Exercise the actual offline entry point twice per fixture and retain its streams."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
CLI = ROOT / "scripts/ledger-history-audit"
FIXTURES = Path(__file__).parent / "fixtures/ledger_history_audit"
GUARD = """
import os
import sys
def guard(event, args):
    writes = os.O_CREAT | os.O_TRUNC | os.O_APPEND | os.O_RDWR | os.O_WRONLY
    if (event.startswith("socket.") or
        (event == "open" and args[2] & writes) or
        event in {"os.remove", "os.rename", "os.mkdir", "os.rmdir", "os.chmod",
                  "os.link", "os.symlink", "os.truncate", "os.utime", "subprocess.Popen"}):
        os._exit(90)
sys.addaudithook(guard)
"""
# Each mutation starts from the same checked-in documents. Paths are JSON keys or indices.
CASES = {
    "valid": ([], 0, None, None),
    "gap": ([], 1,
            "height_mismatch", "history.blocks[1].header.height"),
    "reordered": ([], 1, "height_mismatch", "history.blocks[0].header.height"),
    "broken-link": ([("history", ["blocks", 2, "header", "parent_hash"], "0"*96)], 1,
                    "parent_mismatch", "history.blocks[2].header.parent_hash"),
    "checkpoint-hash": ([("checkpoint", ["checkpoint_block_hash"], "0"*96)], 1,
                        "checkpoint_hash_mismatch", "history.blocks[1].header.block_hash"),
    "checkpoint-root": ([("checkpoint", ["checkpoint_state_root"], "0"*96)], 1,
                        "checkpoint_root_mismatch", "history.blocks[1].header.state_root"),
    "checkpoint-certificate": ([("checkpoint", ["certificate_id"], "other")], 1,
                               "checkpoint_certificate_mismatch", "history.blocks[1].header.certificate_id"),
    "chain": ([("tip", ["chain_id"], "other")], 1, "identity_mismatch", "tip.chain_id"),
    "genesis": ([("tip", ["genesis_hash"], "0"*96)], 1, "identity_mismatch", "tip.genesis_hash"),
    "protocol": ([("tip", ["protocol_version"], 2)], 1, "identity_mismatch", "tip.protocol_version"),
    "unverified": ([("checkpoint", ["verified"], False)], 1, "unverified_checkpoint", "checkpoint.verified"),
    "tip-root": ([("tip", ["state_root"], "0"*96)], 1, "tip_root_mismatch", "tip.state_root"),
    "truncated": ([], 1, "tip_height_mismatch", "history.blocks.length"),
    "pruned": ([("tip", ["history_base_height"], 2)], 0, None, None),
    "pruned-empty": ([("tip", ["history_base_height"], 2)], 0, None, None),
    "wrong-anchor": ([("tip", ["history_base_height"], 1)], 1, "checkpoint_out_of_range", "checkpoint.checkpoint_height"),
    "bool-height": ([("tip", ["height"], True)], 2, "invalid_field", "tip.height"),
    "duplicate-key": ([], 2, "invalid_json", "history"),
}


def materialize(case, changes, directory):
    docs = {key: json.loads((FIXTURES / (file + ".json")).read_bytes())
            for key, file in (("history", "valid"), ("tip", "tip"), ("checkpoint", "checkpoint"))}
    blocks = docs["history"]["blocks"]
    if case == "gap":
        del blocks[1]
    elif case == "reordered":
        blocks[0], blocks[1] = blocks[1], blocks[0]
    elif case == "pruned":
        del blocks[:2]
    elif case == "pruned-empty":
        docs["tip"].update(height=2, block_hash=blocks[1]["header"]["block_hash"],
                           state_root=blocks[1]["header"]["state_root"])
        blocks.clear()
    elif case == "truncated":
        blocks.pop()
    for document, path, value in changes:
        obj = docs[document]
        for key in path[:-1]:
            obj = obj[key]
        obj[path[-1]] = value
    for name, doc in docs.items():
        raw = json.dumps(doc)
        if case == "duplicate-key" and name == "history":
            raw = '{"blocks":[],"blocks":[]}'
        (directory / (name + ".json")).write_text(raw + "\n")


class AuditMatrix(unittest.TestCase):
    def test_matrix(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(os.environ.get("AUDIT_EVIDENCE_DIR", scratch)).resolve()
            root.mkdir(parents=True, exist_ok=True)
            Path(scratch, "sitecustomize.py").write_text(GUARD)
            env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1", PYTHONPATH=scratch)
            for probe in ("import socket; socket.socket()", "open('forbidden', 'w')"):
                denied = subprocess.run([sys.executable, "-c", probe], cwd=scratch, env=env)
                self.assertEqual(denied.returncode, 90)
            args = ["--history", "history.json", "--tip", "tip.json", "--checkpoint", "checkpoint.json"]
            for case, (changes, status, code, location) in CASES.items():
                with self.subTest(case=case):
                    work = root / case
                    work.mkdir(exist_ok=True)
                    materialize(case, changes, work)
                    runs = []
                    for attempt in (1, 2):
                        run = subprocess.run([str(CLI), *args], cwd=work, env=env,
                                             capture_output=True, timeout=10)
                        runs.append((run.returncode, run.stdout, run.stderr))
                        prefix = work / f"run-{attempt}"
                        prefix.with_suffix(".stdout").write_bytes(run.stdout)
                        prefix.with_suffix(".stderr").write_bytes(run.stderr)
                        prefix.with_suffix(".exit").write_text(f"{run.returncode}\n")
                        print(f"{case} run {attempt}: ledger-history-audit {' '.join(args)}"
                              f" -> exit {run.returncode} {run.stdout.decode().strip()}", flush=True)
                    self.assertEqual(runs[0], runs[1])
                    actual_status, stdout, stderr = runs[0]
                    self.assertEqual(stderr, b"")
                    self.assertEqual(actual_status, status)
                    report = json.loads(stdout)
                    self.assertEqual(report["ok"], status == 0)
                    self.assertEqual((report.get("code"), report.get("location")), (code, location))
                    if status == 0:
                        self.assertEqual(report["blocks_checked"], {"pruned": 1, "pruned-empty": 0}.get(case, 3))
                        self.assertEqual(report["tip_height"], 2 if case == "pruned-empty" else 3)
