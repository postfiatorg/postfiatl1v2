"""Refusal paths of scripts/release-replay-check, with small local fixtures.

The candidate is a stub that answers `snapshot-import-signed` and
`verify-blocks` the way postfiat-node does (a status report or a verification
report on stdout, `error: ...` on stderr); the real run is in the release
process. Each test says which exit code and which first line it expects.
"""

from __future__ import annotations

import hashlib
import http.server
import importlib.machinery
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "release-replay-check"
STEM = "postfiat-wan-devnet-2-h3-20261130T060020Z"
HEIGHT = 3
TIP_HASH = "ab" * 48
STATE_ROOT = "cd" * 48
PUBLISHER = "pf" + "11" * 20
PINNED_KEY_SHA256 = "67de1bf85c5a291526856ce55a6344db3118d4d5a87d15d7eede31361beb8cf7"
DAY = 86400

STUB = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
args = sys.argv[1:]
log = Path(os.environ["STUB_LOG"])
with log.open("a") as f:
    f.write(" ".join(args) + "\n")
def opt(name):
    return args[args.index(name) + 1]
def behave(prefix):
    # The ways a candidate stops on a runner, or crashes, as the tests need them.
    if os.environ.get(prefix + "_SIGNAL"):
        os.kill(os.getpid(), int(os.environ[prefix + "_SIGNAL"]))
    if os.environ.get(prefix + "_PANIC"):
        print("thread 'main' panicked at crates/node/src/main.rs:1:1:", file=sys.stderr)
        sys.exit(101)
    if os.environ.get(prefix + "_ALLOC"):
        # Rust's allocator abort: no `error:` line, then SIGABRT.
        print("memory allocation of 1073741824 bytes failed", file=sys.stderr, flush=True)
        os.abort()
    if os.environ.get(prefix + "_STDOUT"):
        print(os.environ[prefix + "_STDOUT"])
        sys.exit(0)
def fail(message):
    # Like postfiat-node: warnings, then the error, then the usage text.
    print("warning: legacy state upgraded", file=sys.stderr)
    if os.environ.get("STUB_WARNING"):
        print(os.environ["STUB_WARNING"], file=sys.stderr)
    print("error: " + message, file=sys.stderr)
    print("usage:\n  postfiat-node verify-blocks [--data-dir PATH]", file=sys.stderr)
    print("Direct state mutation commands require POSTFIAT_ALLOW_DIRECT_STATE=1.", file=sys.stderr)
    sys.exit(1)
if args[0] == "snapshot-import-signed":
    data = Path(opt("--data-dir"))
    snap = Path(opt("--snapshot-dir"))
    if not (snap / "snapshot.signed-manifest.json").is_file():
        fail("missing signed snapshot manifest")
    behave("STUB_IMPORT")
    if os.environ.get("STUB_IMPORT_ERROR"):
        fail(os.environ["STUB_IMPORT_ERROR"])
    data.mkdir(parents=True)
    (data / "imported").write_text("yes")
    print(json.dumps({"chain_id": "postfiat-wan-devnet-2", "block_height": %(height)d,
                      "block_tip_hash": "%(tip)s", "state_root": "%(root)s"}))
elif args[0] == "verify-blocks":
    if not (Path(opt("--data-dir")) / "imported").is_file():
        fail("nothing imported")
    behave("STUB_VERIFY")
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
        self.write_snapshot(exported_unix=int(time.time()) - 3600)
        self.candidate = self.tmp / "candidate"
        self.candidate.write_text(STUB)
        self.candidate.chmod(0o755)
        self.log = self.tmp / "candidate.log"
        self.log.write_text("")

    def tearDown(self) -> None:
        subprocess.run(["chmod", "-R", "u+w", str(self.tmp)], check=False)
        subprocess.run(["rm", "-r", str(self.tmp)], check=False)

    def write_snapshot(self, exported_unix: int) -> None:
        tar_name = f"{STEM}.tar"
        signed = {"publisher": PUBLISHER, "manifest": {
            "chain_id": "postfiat-wan-devnet-2", "block_height": HEIGHT, "exported_unix": exported_unix}}
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w") as tar:
            for name, body in (("snapshot.signed-manifest.json", json.dumps(signed).encode()),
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

    def write_latest(self) -> None:
        (self.archive / "latest.json").write_text(json.dumps(self.latest))

    def serve(self, cut_tar: int = 0, redirect_tar: bool = False, fail_key_then_list: str | None = None) -> str:
        """Serve the archive over HTTP; cut the first `cut_tar` tar downloads in half.

        With `fail_key_then_list`, the first key download fails and latest.json then names that tar."""
        archive, left, test = self.archive, [cut_tar], self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args: object) -> None:
                pass

            def do_GET(self) -> None:
                name = self.path.lstrip("/")
                if fail_key_then_list and name == "snapshot-publisher.public.json" \
                        and test.latest["file"] != fail_key_then_list:
                    test.latest["file"] = fail_key_then_list
                    test.write_latest()
                    self.send_response(503)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                if redirect_tar and name.endswith(".tar"):
                    self.send_response(302)
                    self.send_header("Location", f"http://localhost:{self.server.server_port}/{name}")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                body = (archive / name).read_bytes()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                if name.endswith(".tar") and left[0] > 0:
                    left[0] -= 1
                    body = body[: len(body) // 2]
                self.wfile.write(body)

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_port}/latest.json"

    def run_check(self, *extra: str, env: dict[str, str] | None = None, key_sha256: str | None = None,
                  url: str | None = None, work: str = "work", key_file: bool = True) -> subprocess.CompletedProcess[str]:
        full_env = dict(os.environ, STUB_LOG=str(self.log), **(env or {}))
        pin = [] if key_sha256 == "default" else ["--publisher-key-sha256", key_sha256 or self.key_sha256]
        key = ["--publisher-key-file", str(self.key_file)] if key_file else []
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.candidate),
             "--snapshot-url", url or (self.archive / "latest.json").as_uri(),
             *key, *pin,
             "--work-dir", str(self.tmp / work), *extra],
            capture_output=True, text=True, env=full_env, timeout=60)

    def candidate_calls(self) -> list[str]:
        return [line.split()[0] for line in self.log.read_text().splitlines()]

    def test_every_block_matches(self) -> None:
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"PASS: the candidate replayed {HEIGHT} blocks from height 1", result.stdout)
        self.assertEqual(self.candidate_calls(), ["snapshot-import-signed", "verify-blocks"])
        exported = time.strftime("%Y-%m-%dT%H", time.gmtime(time.time() - 3600))
        self.assertRegex(result.stdout, rf"\[age +\] ok .* exported {exported}:\d\d:\d\dZ \(1\.0 h ago\), height {HEIGHT}")
        self.assertRegex(result.stdout, rf"PASS: .*snapshot exported {exported}:\d\d:\d\dZ at height {HEIGHT}")

    def test_retries_a_download_that_was_cut_off(self) -> None:
        result = self.run_check("--retry-pause-seconds", "0", url=self.serve(cut_tar=1))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("attempt 1 of 4 failed", result.stderr)
        self.assertIn(f"{STEM}.tar: received", result.stderr)

    def test_a_download_cut_off_every_time_is_the_archive_or_network(self) -> None:
        result = self.run_check("--retry-pause-seconds", "0", "--download-attempts", "2",
                                url=self.serve(cut_tar=9))
        self.assertEqual(result.returncode, 7, result.stdout + result.stderr)
        self.assertIn("FAIL download: archive or network, not the candidate: re-run the job", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_a_failed_attempt_leaves_no_tar_when_the_retry_lists_another(self) -> None:
        newer = "postfiat-wan-devnet-2-h3-20261130T120020Z.tar"
        (self.archive / newer).write_bytes((self.archive / self.latest["file"]).read_bytes())
        result = self.run_check("--retry-pause-seconds", "0", key_file=False,
                                url=self.serve(fail_key_then_list=newer))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("attempt 1 of 4 failed", result.stderr)
        self.assertEqual(sorted(path.name for path in (self.tmp / "work").glob("*.tar")), [newer])

    def test_a_killed_candidate_is_the_runner(self) -> None:
        for phase, calls in (("IMPORT", ["snapshot-import-signed"]),
                             ("VERIFY", ["snapshot-import-signed", "verify-blocks"])):
            with self.subTest(phase=phase):
                self.log.write_text("")
                result = self.run_check(env={f"STUB_{phase}_SIGNAL": "9"}, work=f"work-{phase}")
                self.assertEqual(result.returncode, 8, result.stdout + result.stderr)
                self.assertIn("runner, not the candidate: re-run", result.stderr)
                self.assertIn("signal 9 (SIGKILL)", result.stderr)
                self.assertEqual(self.candidate_calls(), calls)

    def test_a_full_disk_is_the_runner(self) -> None:
        error = "replay store write failed: No space left on device (os error 28)"
        result = self.run_check(env={"STUB_VERIFY_ERROR": error})
        self.assertEqual(result.returncode, 8, result.stdout + result.stderr)
        self.assertIn("FAIL replay: runner, not the candidate: re-run", result.stderr)
        self.assertIn(error, result.stderr)

    def test_an_allocator_abort_is_the_runner(self) -> None:
        result = self.run_check(env={"STUB_VERIFY_ALLOC": "1"})
        self.assertEqual(result.returncode, 8, result.stdout + result.stderr)
        self.assertIn("FAIL replay: runner, not the candidate: re-run", result.stderr)
        self.assertIn("memory allocation of 1073741824 bytes failed", result.stderr)

    def test_the_candidates_own_error_comes_before_a_runner_warning(self) -> None:
        mismatch = f"block 2 ordered-history v2 replay state root {'ef' * 48} does not match header {STATE_ROOT}"
        cases = (("memory-replay", "STUB_VERIFY_ERROR", mismatch, "Cannot allocate memory (os error 12)", 6,
                  "FAIL replay: first differing height 2"),
                 ("disk-replay", "STUB_VERIFY_ERROR", mismatch, "No space left on device (os error 28)", 6,
                  "FAIL replay: first differing height 2"),
                 ("memory-import", "STUB_IMPORT_ERROR", "signed snapshot manifest signature is invalid",
                  "memory allocation of 4096 bytes failed", 5, "FAIL import: signed snapshot manifest"),
                 ("disk-import", "STUB_IMPORT_ERROR", "signed snapshot manifest signature is invalid",
                  "Disk quota exceeded (os error 122)", 5, "FAIL import: signed snapshot manifest"))
        for name, variable, error, warning, code, line in cases:
            with self.subTest(name):
                result = self.run_check(env={variable: error, "STUB_WARNING": f"warning: cache skipped: {warning}"},
                                        work=f"work-{name}")
                self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                self.assertIn(line, result.stderr)
                self.assertNotIn("re-run", result.stderr)

    def test_output_that_is_not_json_is_the_runner(self) -> None:
        result = self.run_check(env={"STUB_IMPORT_STDOUT": "{\"chain_id\": \"postfiat-wan"})
        self.assertEqual(result.returncode, 8, result.stdout + result.stderr)
        self.assertIn("FAIL import: runner, not the candidate: re-run", result.stderr)
        self.assertNotIn("Traceback", result.stderr)

    def test_a_crashed_candidate_is_not_a_refusal(self) -> None:
        for name, env in (("segv", {"STUB_VERIFY_SIGNAL": "11"}), ("panic", {"STUB_VERIFY_PANIC": "1"})):
            with self.subTest(name):
                result = self.run_check(env=env, work=f"work-{name}")
                self.assertEqual(result.returncode, 10, result.stdout + result.stderr)
                self.assertIn("FAIL replay: the candidate crashed", result.stderr)

    def test_refuses_a_snapshot_older_than_seven_days(self) -> None:
        self.write_snapshot(exported_unix=int(time.time()) - 8 * DAY)
        result = self.run_check()
        self.assertEqual(result.returncode, 9, result.stdout + result.stderr)
        self.assertIn("FAIL age: the signed snapshot was exported", result.stderr)
        self.assertIn(f"(8.0 days ago) at height {HEIGHT}; the limit is 7 days", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_refuses_a_tar_name_outside_the_pattern(self) -> None:
        names = ("../" + STEM + ".tar", "data:,x", "file:x", "postfiat-wan-devnet-2-h3-fixture.tar",
                 "postfiat-wan-devnet-2-h4-20261130T060020Z.tar", "other-chain-h3-20261130T060020Z.tar")
        for index, name in enumerate(names):
            with self.subTest(name):
                self.latest["file"] = name
                self.write_latest()
                result = self.run_check(work=f"work-{index}")
                self.assertEqual(result.returncode, 3, result.stdout + result.stderr)
                self.assertIn(f"FAIL download: latest.json names `{name}`", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_refuses_a_redirect_to_another_host(self) -> None:
        result = self.run_check(url=self.serve(redirect_tar=True))
        self.assertEqual(result.returncode, 3, result.stdout + result.stderr)
        self.assertIn("redirects to another host", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_the_default_pin_is_the_devnet2_publisher_key(self) -> None:
        result = self.run_check(key_sha256="default")
        self.assertEqual(result.returncode, 4, result.stdout + result.stderr)
        self.assertIn(f"the pinned key is {PINNED_KEY_SHA256}", result.stderr)
        self.assertEqual(self.candidate_calls(), [])

    def test_peak_memory_is_bytes_on_macos_and_kib_on_linux(self) -> None:
        loader = importlib.machinery.SourceFileLoader("release_replay_check", str(SCRIPT))
        spec = importlib.util.spec_from_loader(loader.name, loader)
        module = importlib.util.module_from_spec(spec)
        loader.exec_module(module)
        self.assertEqual(module.peak_mib(3 << 20, "darwin"), 3)
        self.assertEqual(module.peak_mib(3 << 10, "linux"), 3)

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
