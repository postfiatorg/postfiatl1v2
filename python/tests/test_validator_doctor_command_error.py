"""scripts/testnet-validator-doctor: a failed node command reports the node's error.

On a failed command postfiat-node prints `error: ...`, then its whole usage
text (a `usage:` line and about 70 KB), then sometimes a second `error: ...`
line when storage does not close cleanly
(crates/node/src/main_parts/cli_dispatch.rs). The doctor must report the error
lines, not the tail of the usage text.
"""

from __future__ import annotations

import contextlib
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "testnet-validator-doctor"

ERROR_LINE = (
    "error: status failed: integrity MAC mismatch in genesis `/data/genesis.json`; "
    "refusing to load possibly tampered state"
)
CLOSE_ERROR_LINE = "error: transactional storage clean shutdown failed: lock held"
# The shape of print_usage (crates/node/src/main_parts/runtime_helpers.rs): a
# `usage:` line, indented command lines, a few unindented ones, a blank line
# and the closing note.
USAGE = (
    "usage:\n"
    + "".join(
        f"  postfiat-node example-command-{index} --data-dir PATH --flag VALUE\n"
        for index in range(400)
    )
    + "postfiat-node transfer [--data-dir PATH] --to ADDRESS --amount AMOUNT\n"
    + "\n"
    + "Direct state mutation commands require POSTFIAT_ALLOW_DIRECT_STATE=1 and are debug-only.\n"
)

# Every command fails the way the node fails: the error line, the usage text,
# then the storage close error.
STUB_NODE = """#!{python}
import sys
sys.stderr.write({stderr})
sys.exit(1)
"""


def load():
    loader = importlib.machinery.SourceFileLoader("testnet_validator_doctor", str(SCRIPT))
    spec = importlib.util.spec_from_loader("testnet_validator_doctor", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def failing(stderr: str = "", stdout: str = "") -> list[str]:
    code = (
        "import sys\n"
        f"sys.stdout.write({stdout!r})\n"
        f"sys.stderr.write({stderr!r})\n"
        "sys.exit(1)\n"
    )
    return [sys.executable, "-c", code]


class DoctorReportTest(unittest.TestCase):
    def test_every_failed_node_command_reports_both_error_lines(self) -> None:
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            data_dir = root / "validator-0"
            data_dir.mkdir()
            # validate-local-keys only runs when the key file exists; the stub
            # never reads it.
            (data_dir / "validator_keys.json").write_text("{}\n", encoding="utf-8")
            node = root / "postfiat-node"
            stub = STUB_NODE.replace("{python}", sys.executable).replace(
                "{stderr}", repr(ERROR_LINE + "\n" + USAGE + CLOSE_ERROR_LINE + "\n")
            )
            node.write_text(stub, encoding="utf-8")
            node.chmod(0o755)
            output = root / "report.json"
            with contextlib.redirect_stdout(io.StringIO()):
                module.main([
                    "--data-dir", str(data_dir), "--no-build", "--node-bin", str(node),
                    "--log-dir", str(root / "logs"), "--output", str(output),
                    "--command-timeout-seconds", "30",
                ])
            report = json.loads(output.read_text(encoding="utf-8"))
        validator = report["validators"][0]
        commands = validator["commands"]
        expected = ERROR_LINE + "\n" + CLOSE_ERROR_LINE
        for name in (
            "status",
            "verify_state",
            "metrics",
            "history_status",
            "account_tx_index_status",
            "validate_local_keys",
        ):
            with self.subTest(command=name):
                self.assertFalse(commands[name]["ok"])
                self.assertEqual(commands[name]["error"], expected)
        self.assertEqual(validator["account_tx_index"]["reason"], expected)


class RunCommandErrorTest(unittest.TestCase):
    def setUp(self) -> None:
        self.module = load()

    def error(self, stderr: str = "", stdout: str = "") -> str:
        result = self.module.run_command(failing(stderr, stdout), timeout_seconds=30.0)
        self.assertFalse(result["ok"])
        self.assertEqual(result["returncode"], 1)
        return result["error"]

    def test_usage_text_after_the_error_is_dropped(self) -> None:
        self.assertEqual(self.error(ERROR_LINE + "\n" + USAGE), ERROR_LINE)

    def test_warnings_before_the_error_are_kept(self) -> None:
        warning = "warning: storage format v2 is deprecated"
        self.assertEqual(
            self.error(warning + "\n" + ERROR_LINE + "\n" + USAGE),
            warning + "\n" + ERROR_LINE,
        )

    def test_error_text_containing_usage_is_kept(self) -> None:
        line = "error: missing value for --data-dir; usage: --data-dir PATH"
        self.assertEqual(
            self.error(line + "\n" + USAGE + CLOSE_ERROR_LINE + "\n"),
            line + "\n" + CLOSE_ERROR_LINE,
        )

    def test_error_lines_are_still_redacted(self) -> None:
        line = 'error: peer 203.0.113.7 rejected {"private_key_hex": "abcd"}'
        error = self.error(line + "\n" + USAGE)
        self.assertEqual(
            error,
            'error: peer <ip> rejected {"<redacted-secret-field>": "<redacted>"}',
        )


class RunCommandUnchangedGuardTest(unittest.TestCase):
    """Guards: these cases have no usage text and pass on main too."""

    def setUp(self) -> None:
        self.module = load()

    def error(self, stderr: str = "", stdout: str = "") -> str:
        result = self.module.run_command(failing(stderr, stdout), timeout_seconds=30.0)
        self.assertFalse(result["ok"])
        return result["error"]

    def test_long_error_without_usage_keeps_the_last_1000_characters(self) -> None:
        text = "error: " + " ".join(f"part-{index:04d}" for index in range(300))
        self.assertGreater(len(text), 1000)
        self.assertEqual(self.error(text + "\n"), text[-1000:])

    def test_stdout_is_used_when_stderr_is_empty(self) -> None:
        reply = '{"ok": false, "error": "no block store"}'
        self.assertEqual(self.error(stdout=reply + "\n"), reply)

    def test_no_output_reports_command_failed(self) -> None:
        self.assertEqual(self.error(), "command failed")


if __name__ == "__main__":
    unittest.main()
