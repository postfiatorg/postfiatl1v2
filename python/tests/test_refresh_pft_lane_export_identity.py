"""Unit tests for scripts/refresh-pft-lane-export-identity without GitHub."""
from __future__ import annotations

import hashlib
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
LOADER = importlib.machinery.SourceFileLoader("refresh_pft_lane_export_identity",
                                              str(ROOT / "scripts/refresh-pft-lane-export-identity"))
SPEC = importlib.util.spec_from_loader(LOADER.name, LOADER)
refresh = importlib.util.module_from_spec(SPEC)
LOADER.exec_module(refresh)

COPIED = (
    "programs/pft-lane-export/Cargo.lock",
    "programs/pft-lane-export/Cargo.toml",
    "programs/pft-lane-export/README.md",
    "programs/pft-lane-export/program-info.json",
    "programs/pft-lane-export/releases.json",
    "programs/pft-lane-export/elf/pft-lane-export-program",
    refresh.INVENTORY,
)
NEW_ELF = b"\x7fELF a different guest"
NEW_KEY = "0x00" + "ab" * 31


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class RefreshTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        for relative in COPIED:
            (self.tmp / relative).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / relative, self.tmp / relative)
        subprocess.run(["git", "init", "-q", str(self.tmp)], check=True)
        subprocess.run(["git", "-C", str(self.tmp), "-c", "user.name=Test", "-c", "user.email=test@example.org",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "source", "--allow-empty"], check=True)
        self.source = subprocess.check_output(["git", "-C", str(self.tmp), "rev-parse", "HEAD"], text=True).strip()
        self.committed = json.loads((ROOT / "programs/pft-lane-export/program-info.json").read_text())

    def report(self, run_id, *, elf=NEW_ELF, key=NEW_KEY, source_commit=None):
        source_commit = source_commit or self.source
        program = ROOT / "programs/pft-lane-export"
        info = dict(self.committed, elf_sha256=sha256(elf), program_vkey=key, source_commit=source_commit,
                    cargo_lock_sha256=sha256((program / "Cargo.lock").read_bytes()),
                    cargo_toml_sha256=sha256((program / "Cargo.toml").read_bytes()),
                    proof_status="elf_and_vkey_derived_no_proof_generated_not_committed")
        directory = Path(tempfile.mkdtemp(prefix=f"report-{run_id}-", dir=self.tmp))
        (directory / "pft-lane-export-program").write_bytes(elf)
        info_bytes = (json.dumps(info, indent=2) + "\n").encode()
        (directory / "program-info.json").write_bytes(info_bytes)
        (directory / "SHA256SUMS").write_text(
            f"{sha256(elf)}  pft-lane-export-program\n{sha256(info_bytes)}  program-info.json\n")
        return refresh.load_build({"run_id": run_id, "attempt": 1, "event": "push", "head_sha": source_commit,
                                   "artifact_id": run_id + 1, "artifact_digest": "sha256:" + "11" * 32,
                                   "dir": directory})

    def test_two_matching_runs_write_every_identity_file(self):
        builds = [self.report(1), self.report(2)]
        refresh.apply(self.tmp, builds, "a linked crate changed", "20990101")
        program = self.tmp / "programs/pft-lane-export"
        self.assertEqual((program / "elf/pft-lane-export-program").read_bytes(), NEW_ELF)
        info = json.loads((program / "program-info.json").read_text())
        self.assertEqual((info["elf_sha256"], info["program_vkey"]), (sha256(NEW_ELF), NEW_KEY))
        self.assertEqual(info["proof_status"], refresh.COMMITTED_PROOF_STATUS)
        self.assertEqual(info["source_commit"], self.source)
        release = json.loads((program / "releases.json").read_text())["releases"][-1]
        self.assertEqual(release["id"], "pft-lane-export-v1-20990101")
        self.assertEqual((release["elf_sha256"], release["program_vkey"], release["source_commit"]),
                         (info["elf_sha256"], info["program_vkey"], info["source_commit"]))
        self.assertEqual([run["run_id"] for run in release["runs"]], [1, 2])
        inventory = json.loads((self.tmp / refresh.INVENTORY).read_text())
        entry = next(s for s in inventory["systems"] if s.get("proof_system_id") == refresh.PROOF_SYSTEM_ID)
        self.assertEqual((entry["elf_sha256"], entry["program_vkey"]), (sha256(NEW_ELF), NEW_KEY))
        readme = (program / "README.md").read_text()
        self.assertIn(f"- ELF sha256: `{sha256(NEW_ELF)}`", readme)
        self.assertIn(f"- Verifying key: `{NEW_KEY}`", readme)

    def test_runs_that_disagree_are_refused(self):
        with self.assertRaises(refresh.RefreshError):
            refresh.apply(self.tmp, [self.report(1), self.report(2, elf=b"\x7fELF other")], "r", "20990101")
        with self.assertRaises(refresh.RefreshError):
            refresh.apply(self.tmp, [self.report(1), self.report(2, key="0x00" + "cd" * 31)], "r", "20990101")

    def test_runs_from_another_source_tree_are_refused_even_with_matching_manifests(self):
        other = self.report(2, source_commit="d0" * 20)
        for builds in ([self.report(1), other], [self.report(3, source_commit="d0" * 20), other]):
            with self.assertRaisesRegex(refresh.RefreshError, "this checkout"):
                refresh.apply(self.tmp, builds, "r", "20990101")
        with self.assertRaisesRegex(refresh.RefreshError, "GitHub run head"):
            refresh.load_build(dict(other, head_sha=self.source))

    def test_archive_is_verified_before_extraction(self):
        raw = io.BytesIO()
        names = ("pft-lane-export-program", "program-info.json", "SHA256SUMS")
        with zipfile.ZipFile(raw, "w") as archive:
            for name in names:
                archive.writestr(name, name)
        data = raw.getvalue()
        target = self.tmp / "download"
        with self.assertRaisesRegex(refresh.RefreshError, "digest"):
            refresh.unpack_report(data, "sha256:" + "11" * 32, target)
        self.assertFalse(target.exists())
        refresh.unpack_report(data, "sha256:" + sha256(data), target)
        self.assertEqual({file.read_text() for file in target.iterdir()}, set(names))

    def test_one_run_is_not_enough(self):
        build = self.report(1)
        with self.assertRaises(refresh.RefreshError):
            refresh.apply(self.tmp, [build, build], "r", "20990101")

    def test_another_guest_lockfile_is_refused(self):
        (self.tmp / "programs/pft-lane-export/Cargo.lock").write_text("# changed\n")
        with self.assertRaises(refresh.RefreshError):
            refresh.apply(self.tmp, [self.report(1), self.report(2)], "r", "20990101")

    def test_the_committed_identity_is_not_refreshed(self):
        elf = (ROOT / "programs/pft-lane-export/elf/pft-lane-export-program").read_bytes()
        builds = [self.report(1, elf=elf, key=self.committed["program_vkey"]),
                  self.report(2, elf=elf, key=self.committed["program_vkey"])]
        with self.assertRaises(refresh.RefreshError):
            refresh.apply(self.tmp, builds, "r", "20990101")

    def test_a_pinned_key_needs_a_governed_rotation_not_a_refresh(self):
        path = self.tmp / "programs/pft-lane-export/releases.json"
        releases = json.loads(path.read_text())
        self.assertEqual(releases["verifier_pins"], [])
        releases["verifier_pins"] = [{"network": "base-sepolia", "verifier": "0x" + "12" * 20,
                                      "program_vkey": self.committed["program_vkey"]}]
        path.write_text(json.dumps(releases, indent=2) + "\n")
        with self.assertRaisesRegex(refresh.RefreshError, "governed key rotation"):
            refresh.apply(self.tmp, [self.report(1), self.report(2)], "r", "20990101")

    def test_a_report_whose_sums_do_not_match_is_refused(self):
        build = self.report(1)
        (build["dir"] / "pft-lane-export-program").write_bytes(b"tampered")
        with self.assertRaises(refresh.RefreshError):
            refresh.load_build(build)

    def test_missing_or_null_verifier_pins_fails_closed(self):
        path = self.tmp / "programs/pft-lane-export/releases.json"
        for value in ("__missing__", None, {}, "none"):
            releases = json.loads((ROOT / "programs/pft-lane-export/releases.json").read_text())
            if value == "__missing__":
                releases.pop("verifier_pins", None)
            else:
                releases["verifier_pins"] = value
            path.write_text(json.dumps(releases, indent=2) + "\n")
            with self.assertRaisesRegex(refresh.RefreshError, "verifier_pins must be a list"):
                refresh.apply(self.tmp, [self.report(1), self.report(2)], "r", "20990101")

    def test_duplicate_run_ids_are_refused(self):
        b1 = self.report(1)
        b2 = self.report(2)
        with self.assertRaisesRegex(refresh.RefreshError, "distinct runs"):
            refresh.apply(self.tmp, [b1, b1, b2], "r", "20990101")

    def test_same_day_release_id_gets_suffix(self):
        existing_date = "20990101"
        refresh.apply(self.tmp, [self.report(1), self.report(2)], "first", existing_date)
        other_elf = b"\x7fELF second guest"
        other_key = "0x00" + "cd" * 31
        refresh.apply(self.tmp, [self.report(3, elf=other_elf, key=other_key),
                                 self.report(4, elf=other_elf, key=other_key)], "second", existing_date)
        ids = [r["id"] for r in json.loads((self.tmp / "programs/pft-lane-export/releases.json").read_text())["releases"]]
        self.assertEqual(ids[-2:], [f"pft-lane-export-v1-{existing_date}", f"pft-lane-export-v1-{existing_date}-2"])

    def test_readme_validation_failure_leaves_earlier_files_untouched(self):
        program = self.tmp / "programs/pft-lane-export"
        old_elf = (program / "elf/pft-lane-export-program").read_bytes()
        old_info = (program / "program-info.json").read_text()
        old_releases = (program / "releases.json").read_text()
        (program / "README.md").write_text("# missing identity lines\n")
        with self.assertRaisesRegex(refresh.RefreshError, "README"):
            refresh.apply(self.tmp, [self.report(1), self.report(2)], "r", "20990101")
        self.assertEqual((program / "elf/pft-lane-export-program").read_bytes(), old_elf)
        self.assertEqual((program / "program-info.json").read_text(), old_info)
        self.assertEqual((program / "releases.json").read_text(), old_releases)

    def test_invalid_date_is_refused(self):
        with self.assertRaisesRegex(refresh.RefreshError, "invalid --date"):
            refresh.apply(self.tmp, [self.report(1), self.report(2)], "r", "2099-01-01")


if __name__ == "__main__":
    unittest.main()
