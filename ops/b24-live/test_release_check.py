"""Post-roll checks must name both consumers even if the rehearsal tool is missing."""

import contextlib
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_release_pins as check


class ReleaseCheck(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.enterContext(patch.multiple(check.nav, BASE=root / "state", WORK=root, COORD=root))
        self.enterContext(patch.object(check.pin, "KNOWN", root / "known"))
        check.pin.KNOWN.write_text("")
        self.rows = [dict(build_git_revision="abcdef12", deployment_manifest_verified=True,
                          deployment_runtime_artifacts=dict(binary_sha256="a" * 64)) for _ in range(6)]
        self.enterContext(patch.object(check.nav, "fleet_statuses", return_value=self.rows))
        self.output = self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def test_new_roll(self):
        evidence = check.nav.WORK / "pq-testnet-1-r16/evidence"
        evidence.mkdir(parents=True)
        source = "abcdef12" * 5
        (evidence / "source-revision").write_text(source)
        (evidence / "binary.sha256").write_text("a" * 64 + "  postfiat-node")
        (check.nav.WORK / "capture-root").write_text(str(check.nav.WORK))
        self.assertEqual(check.main(), 1)
        text = self.output.getvalue()
        for job in check.JOBS:
            self.assertIn("FAIL " + job, text)
        self.assertEqual(text.count(f"rehearsal_tool.sh pq-testnet-1-r16 {source} " + "a" * 64), 2)
        self.assertEqual(check.pin.KNOWN.read_text(), "")

    def test_split_roll_has_no_build_command(self):
        self.rows[-1]["build_git_revision"] = "01234567"
        self.assertEqual(check.main(), 2)
        self.assertNotIn("rehearsal_tool.sh", self.output.getvalue())

    def test_current_family_only(self):
        with patch.object(check.pin, "release", return_value=dict(name="pq-testnet-1-r16", tool_sha256="ok")) as release:
            self.assertEqual(check.main(), 0)
            release.return_value["name"] = "pq-testnet-1-r13"
            self.assertEqual(check.main(), 1)
