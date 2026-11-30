"""Refusal paths of scripts/release-replay-check, with small local fixtures.

The candidate is a stub that answers `snapshot-import-signed` and
`verify-blocks` the way postfiat-node does (a status report or a verification
report on stdout, `error: ...` on stderr); the real run is in the release
process. Each test says which exit code and which first line it expects.
"""

from __future__ import annotations

import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "release-replay-check"
STEM = "postfiat-wan-devnet-2-h3-fixture"
HEIGHT = 3
TIP_HASH = "ab" * 48
STATE_ROOT = "cd" * 48
PUBLISHER = "pf" + "11" * 20

STUB = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
args = sys.argv[1:]
log = Path(os.environ["STUB_LOG"])
with log.open("a") as f:
    f.write(" ".join(args) + "\n")
def opt(name):
    return args[args.index(name) + 1]
def fail(message):
    # Like postfiat-node: warnings, then the error, then the usage text.
    print("warning: legacy state upgraded", file=sys.stderr)
    print("error: " + message, file=sys.stderr)
    print("usage:\n  postfiat-node verify-blocks [--data-dir PATH]", file=sys.stderr)
    print("Direct state mutation commands require POSTFIAT_ALLOW_DIRECT_STATE=1.", file=sys.stderr)
    sys.exit(1)
if args[0] == "snapshot-import-signed":
    data = Path(opt("--data-dir"))
    snap = Path(opt("--snapshot-dir"))
    if not (snap / "snapshot.signed-manifest.json").is_file():
        fail("missing signed snapshot manifest")
    if os.environ.get("STUB_IMPORT_ERROR"):
        fail(os.environ["STUB_IMPORT_ERROR"])
    data.mkdir(parents=True)
    (data / "imported").write_text("yes")
    print(json.dumps({"chain_id": "postfiat-wan-devnet-2", "block_height": %(height)d,
                      "block_tip_hash": "%(tip)s", "state_root": "%(root)s"}))
elif args[0] == "verify-blocks":
    if not (Path(opt("--data-dir")) / "imported").is_file():
        fail("nothing imported")
    if os.environ.get("STUB_VERIFY_ERROR"):
        fail(os.environ["STUB_VERIFY_ERROR"])
    print(json.dumps({"verified": True, "block_count": %(height)d,
                      "tip_hash": "%(tip)s", "state_root": "%(root)s"}))
else:
    fail("unknown command")
''' % {"height": HEIGHT, "tip": TIP_HASH, "root": STATE_ROOT}


class ReleaseReplayCheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="release-replay-check-"))
        self.archive = self.tmp / "archive"
        self.archive.mkdir()
        key = {"schema": "postfiat.snapshot_publisher_key.v1", "publisher": PUBLISHER,
               "algorithm_id": "ML-DSA-65", "public_key_hex": "00" * 32}
        self.key_file = self.archive / "snapshot-publisher.public.json"
        self.key_file.write_text(json.dumps(key))
        self.key_sha256 = hashlib.sha256(self.key_file.read_bytes()).hexdigest()
        tar_name = f"{STEM}.tar"
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w") as tar:
            for name, body in (("snapshot.signed-manifest.json", b"{}"),
                               ("snapshot_manifest.json", b"{}"),
                               ("blocks.json", b"[]")):
                info = tarfile.TarInfo(f"{STEM}/{name}")
                info.size = len(body)
                tar.addfile(info, io.BytesIO(body))
        (self.archive / tar_name).write_bytes(buffer.getvalue())
        self.latest = {"chain_id": "postfiat-wan-devnet-2", "height": HEIGHT,
                       "block_hash": TIP_HASH, "state_root": STATE_ROOT, "file": tar_name,
                       "sha256": hashlib.sha256(buffer.getvalue()).hexdigest(),
                       "publisher": PUBLISHER}
        self.write_latest()
        self.candidate = self.tmp / "candidate"
        self.candidate.write_text(STUB)
        self.candidate.chmod(0o755)
        self.log = self.tmp / "candidate.log"
        self.log.write_text("")

    def tearDown(self) -> None:
        subprocess.run(["chmod", "-R", "u+w", str(self.tmp)], check=False)
        subprocess.run(["rm", "-r", str(self.tmp)], check=False)

    def write_latest(self) -> None:
        (self.archive / "latest.json").write_text(json.dumps(self.latest))

    def run_check(self, *extra: str, env: dict[str, str] | None = None,
                  key_sha256: str | None = None) -> subprocess.CompletedProcess[str]:
        full_env = dict(os.environ, STUB_LOG=str(self.log), **(env or {}))
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.candidate),
             "--snapshot-url", (self.archive / "latest.json").as_uri(),
             "--publisher-key-file", str(self.key_file),
             "--publisher-key-sha256", key_sha256 or self.key_sha256,
             "--work-dir", str(self.tmp / "work"), *extra],
            capture_output=True, text=True, env=full_env, timeout=60)

    def candidate_calls(self) -> list[str]:
        return [line.split()[0] for line in self.log.read_text().splitlines()]

    def test_every_block_matches(self) -> None:
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"PASS: the candidate replayed {HEIGHT} blocks from height 1", result.stdout)
        self.assertEqual(self.candidate_calls(), ["snapshot-import-signed", "verify-blocks"])

    def test_refuses_a_tar_whose_sha256_differs(self) -> None:
        self.latest["sha256"] = "00" * 32
        self.write_latest()
        result = self.run_check()
        self.assertEqual(result.returncode, 3, result.stdout + result.stderr)
        self.assertIn("FAIL sha256:", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_refuses_a_publisher_key_that_is_not_the_pinned_one(self) -> None:
        result = self.run_check(key_sha256="ee" * 32)
        self.assertEqual(result.returncode, 4, result.stdout + result.stderr)
        self.assertIn("FAIL publisher-key:", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_refuses_a_listing_signed_by_another_publisher(self) -> None:
        self.latest["publisher"] = "pf" + "22" * 20
        self.write_latest()
        result = self.run_check()
        self.assertEqual(result.returncode, 4, result.stdout + result.stderr)
        self.assertIn("FAIL publisher-key:", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_refuses_a_signature_the_candidate_rejects(self) -> None:
        result = self.run_check(env={"STUB_IMPORT_ERROR": "signed snapshot manifest signature is invalid"})
        self.assertEqual(result.returncode, 5, result.stdout + result.stderr)
        self.assertIn("FAIL import: signed snapshot manifest signature is invalid", result.stderr)
        self.assertEqual(self.candidate_calls(), ["snapshot-import-signed"])

    def test_names_the_first_differing_block_in_the_replay(self) -> None:
        error = (f"block 2 ordered-history v2 replay state root {'ef' * 48} "
                 f"does not match header {STATE_ROOT}")
        result = self.run_check(env={"STUB_VERIFY_ERROR": error})
        self.assertEqual(result.returncode, 6, result.stdout + result.stderr)
        self.assertIn("FAIL replay: first differing height 2", result.stderr)
        self.assertIn(error, result.stderr)

    def test_names_the_first_differing_block_when_the_import_replay_finds_it(self) -> None:
        error = "snapshot block verification failed: block 2 replay receipt ids mismatch: replayed [] ; expected [\"x\"]"
        result = self.run_check(env={"STUB_IMPORT_ERROR": error})
        self.assertEqual(result.returncode, 6, result.stdout + result.stderr)
        self.assertIn("FAIL import: first differing height 2", result.stderr)

    def test_refuses_a_store_whose_tip_is_not_the_listed_one(self) -> None:
        self.latest["state_root"] = "99" * 48
        self.write_latest()
        result = self.run_check()
        self.assertEqual(result.returncode, 5, result.stdout + result.stderr)
        self.assertIn("FAIL import: imported tip", result.stderr)

    def test_refuses_a_work_dir_that_is_not_empty(self) -> None:
        (self.tmp / "work").mkdir()
        (self.tmp / "work" / "left-over").write_text("x")
        result = self.run_check()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(self.candidate_calls(), [])


if __name__ == "__main__":
    unittest.main()
