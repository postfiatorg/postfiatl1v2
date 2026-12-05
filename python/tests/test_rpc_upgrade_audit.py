import copy
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from postfiat_ops import rpc_upgrade_audit as audit

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path("python/tests/fixtures/rpc_upgrade")
CLI = "scripts/rpc-upgrade-audit"
CASES = {
    "compatible": (0, "compatible", ""),
    "removed": (1, "method_removed", "/methods/fee"),
    "result-drift": (1, "result_contract_changed", "/methods/fee/fee-1/response/result/minimum_transfer_fee"),
    "malformed": (1, "malformed_envelope", "/methods/fee/fee-1/response/id"),
    "error-change": (1, "error_contract_changed", "/methods/account/account-1/response/error/code"),
}


class UpgradeAudit(unittest.TestCase):
    def test_offline_cli_matrix(self):
        with tempfile.TemporaryDirectory() as scratch:
            Path(scratch, "sitecustomize.py").write_text(
                "import os, sys\ndef guard(event, args):\n"
                "    if event.startswith('socket.'):\n        os._exit(90)\n"
                "sys.addaudithook(guard)\n")
            env = dict(os.environ, PYTHONPATH=scratch, PYTHONDONTWRITEBYTECODE="1")
            denied = subprocess.run([sys.executable, "-c", "import socket; socket.socket()"], env=env)
            self.assertEqual(denied.returncode, 90)
            print("offline socket guard probe: exit 90", flush=True)
            for case, (status, code, path) in CASES.items():
                cmd = [CLI, str(FIXTURES / "baseline.json"), str(FIXTURES / (case + ".json"))]
                previous = None
                for attempt in (1, 2):
                    run = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, timeout=10)
                    print(f"$ {' '.join(cmd)}\nrun={attempt} exit={run.returncode} stderr={run.stderr!r}"
                          f"\n{run.stdout.decode().rstrip()}", flush=True)
                    self.assertEqual((run.returncode, run.stderr), (status, b""), case)
                    report = json.loads(run.stdout)
                    self.assertEqual((report["code"], report["path"]), (code, path))
                    if previous is not None:
                        self.assertEqual(run.stdout, previous)
                    previous = run.stdout

    def test_capture_and_diagnostic_schemas(self):
        from jsonschema import Draft202012Validator
        validators = {}
        for kind in ("capture", "diagnostic"):
            schema = json.loads((ROOT / "python/postfiat_ops/rpc_audit_schemas"
                                 / f"{kind}-v1.json").read_bytes())
            Draft202012Validator.check_schema(schema)
            validators[kind] = Draft202012Validator(schema)
        for path in (ROOT / FIXTURES).glob("*.json"):
            validators["capture"].validate(json.loads(path.read_bytes()))
            run = subprocess.run([CLI, str(FIXTURES / "baseline.json"), path],
                                 cwd=ROOT, capture_output=True, timeout=10)
            validators["diagnostic"].validate(json.loads(run.stdout))

    def test_invalid_comparisons(self):
        base = json.loads((ROOT / FIXTURES / "baseline.json").read_bytes())["methods"]
        candidate = copy.deepcopy(base)
        candidate["fee"]["fee-1"]["params"]["different"] = True
        with self.assertRaises(audit.Finding) as raised:
            audit.audit(base, candidate)
        self.assertEqual(raised.exception.report["code"], "params_changed")
        bad = copy.deepcopy(base)
        bad["fee"]["fee-1"]["response"]["ok"] = 1
        with self.assertRaises(audit.Finding) as raised:
            audit.audit(bad, base)
        self.assertEqual((raised.exception.status, raised.exception.report["code"]), (2, "baseline_invalid"))
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp, "bad.json")
            for raw in (b'{"release":0,"release":1}', b'NaN', b'[]', b'\xff'):
                path.write_bytes(raw)
                with self.assertRaises(audit.Finding):
                    audit.captures(path, "baseline", set())

    def test_nested_result_rows(self):
        contract = audit.shape([{"rows": [{"value": True, "optional": 2}, {"value": False}]}])
        audit.compare_shape(contract, {"rows": [], "extra": 0}, "")
        audit.compare_shape(contract, {"rows": [{"value": True}]}, "")
        with self.assertRaises(audit.Finding) as raised:
            audit.compare_shape(contract, {"rows": [{"value": 1}]}, "")
        self.assertEqual(raised.exception.report["path"], "/rows/0/value")

    def test_placeholder_error_and_invalid_error_fields(self):
        methods = json.loads((ROOT / FIXTURES / "baseline.json").read_bytes())["methods"]
        candidate = copy.deepcopy(methods)
        response = candidate["account"]["account-1"]["response"]
        response["id"] = "remote-2"
        audit.audit(methods, candidate)
        response["error"]["message"] = 42
        with self.assertRaises(audit.Finding) as raised:
            audit.audit(methods, candidate)
        self.assertEqual(raised.exception.report["path"],
                         "/methods/account/account-1/response/error/message")
        self.assertEqual(raised.exception.report["code"], "error_contract_changed")

    def test_mutating_methods_and_unknown_capture_versions(self):
        doc = json.loads((ROOT / FIXTURES / "baseline.json").read_bytes())
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch, "input.json")
            doc["methods"]["submit"] = doc["methods"].pop("fee")
            for version in (audit.CAPTURE, "v2"):
                doc["schema"] = version
                path.write_text(json.dumps(doc))
                with self.assertRaises(audit.Finding) as raised:
                    audit.captures(path, "candidate", {"account", "fee"})
                self.assertEqual(raised.exception.status, 2)
