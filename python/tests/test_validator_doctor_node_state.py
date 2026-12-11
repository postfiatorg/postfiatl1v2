"""scripts/testnet-validator-doctor: the node_state.json fallback reads the node id."""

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

NODE_STATE = '{\n  "node_id": "validator-3",\n  "status": "initialized",\n  "last_run_unix": 0\n}\n'
# node_state.json as the node writes it (write_node_state in crates/storage):
# pretty JSON, then the keyed integrity line.
TAGGED_NODE_STATE = NODE_STATE + "pftmac1:" + "ab" * 48 + "\n"

# Every command fails, `status` included, as it does when the data folder's
# integrity check fails.
STUB_NODE = """#!{python}
import sys
sys.stderr.write("error: status failed: integrity MAC mismatch\\n")
sys.exit(1)
"""


def load():
    loader = importlib.machinery.SourceFileLoader("testnet_validator_doctor", str(SCRIPT))
    spec = importlib.util.spec_from_loader("testnet_validator_doctor", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


class NodeStateFallbackTest(unittest.TestCase):
    def run_doctor(self, node_state: str) -> dict:
        module = load()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            data_dir = root / "validator-3"
            data_dir.mkdir()
            (data_dir / "node_state.json").write_text(node_state, encoding="utf-8")
            node = root / "postfiat-node"
            node.write_text(STUB_NODE.replace("{python}", sys.executable), encoding="utf-8")
            node.chmod(0o755)
            output = root / "report.json"
            with contextlib.redirect_stdout(io.StringIO()):
                module.main([
                    "--data-dir", str(data_dir), "--no-build", "--node-bin", str(node),
                    "--log-dir", str(root / "logs"), "--output", str(output),
                    "--command-timeout-seconds", "30",
                    "--validator-service-template", "postfiat-{node_id}.service",
                ])
            report = json.loads(output.read_text(encoding="utf-8"))
        return report["validators"][0]

    def test_tagged_node_state_gives_the_node_id_when_status_fails(self):
        validator = self.run_doctor(TAGGED_NODE_STATE)
        self.assertIn("status_unavailable", validator["criticals"])
        self.assertEqual(validator["node_id"], "validator-3")
        self.assertEqual(validator["services"]["validator"]["unit"], "postfiat-validator-3.service")

    def test_untagged_node_state_still_gives_the_node_id(self):
        validator = self.run_doctor(NODE_STATE)
        self.assertIn("status_unavailable", validator["criticals"])
        self.assertEqual(validator["node_id"], "validator-3")
        self.assertEqual(validator["services"]["validator"]["unit"], "postfiat-validator-3.service")


if __name__ == "__main__":
    unittest.main()
