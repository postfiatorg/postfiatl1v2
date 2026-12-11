"""Root-profile recovery filings go through the Rust builder, compact from the chain's activation
height and in tags 6/7 before it; default-profile ones keep tags 6/7."""

import argparse
import contextlib
import io
import json
import os
import shutil
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from postfiat_rpc import root_account

# Stands in for postfiat-root-account: records its arguments and writes a compact filing, or with
# --text-form the collected filing itself.
FAKE_SIGNER = """#!{python}
import json, sys
from pathlib import Path
Path(sys.argv[0] + ".calls").open("a").write(json.dumps(sys.argv[1:]) + "\\n")
args = [arg for arg in sys.argv[2:] if arg != "--text-form"]
compact = "--text-form" not in sys.argv
if sys.argv[1] == "fastpay-compact-filing":
    collected, output, epoch = json.loads(Path(args[0]).read_text()), args[1], None
else:
    committee = json.loads(Path(args[0]).read_text())
    collected, output, epoch = json.loads(Path(args[1]).read_text()), args[2], committee["committee_epoch"]
kind = {{"fast_pay_recovery_reveal": "fast_pay_compact_recovery_reveal",
        "fast_pay_recovery_decision": "fast_pay_compact_recovery_decision"}}[collected["operation"]["kind"]]
with open(output, "x") as out:
    json.dump({{"operation": {{"kind": kind, "compact": "AA=="}}, "epoch": epoch}} if compact else collected, out)
"""

DOMAIN = {"chain_id": "fixture", "genesis_hash": "ab" * 48, "protocol_version": 1, "registry_id": "cd" * 48}
COMMITTEE = {"committee_epoch": 3, "quorum": 1, "registry_root": "cd" * 48,
             "validators": [{"validator_id": "v0", "public_key_hex": "00"}]}


def certificate(root):
    recovery = {"committee_epoch": 3, "lock_id": "11" * 48, "expires_at_height": 5, "recovery_closes_at_height": 20}
    if root:
        recovery["owner_key_epoch"] = 1
    return {"order": {"domain": DOMAIN, "recovery": recovery, "inputs": [], "outputs": []},
            "owner_pubkey_hex": "aa", "owner_signature_hex": "bb", "votes": [{"validator_id": "v0", "signature_hex": "cc"}]}


class Endpoint:
    def __init__(self, height, activation=1):
        self.height = height
        self.activation = activation

    def status(self):
        status = {"block_height": self.height, "genesis_hash": DOMAIN["genesis_hash"]}
        if self.activation is not None:
            status["fastpay_compact_recovery_activation_height"] = self.activation
        return status

    def fastpay_recovery_committee(self, epoch):
        assert epoch == 3
        return {"committee": COMMITTEE, "active": True, "chain_id": DOMAIN["chain_id"],
                "genesis_hash": DOMAIN["genesis_hash"]}

    def call_response(self, method, params):
        assert method == "owned_cancel_attest_v3"
        return {"result": {"validator_id": params["validator_id"], "committee_epoch": 3,
                           "domain": {"registry_id": DOMAIN["registry_id"]}}}


class RecoveryFilingTest(unittest.TestCase):
    def setUp(self):
        self.work = Path(tempfile.mkdtemp(prefix="root-account-filing-"))
        self.addCleanup(shutil.rmtree, self.work)
        signer = self.work / "bin" / "postfiat-root-account"
        signer.parent.mkdir()
        signer.write_text(FAKE_SIGNER.format(python=sys.executable), encoding="utf-8")
        signer.chmod(signer.stat().st_mode | stat.S_IXUSR)
        self.calls = Path(str(signer) + ".calls")
        path = mock.patch.dict(os.environ, {"PATH": f"{signer.parent}{os.pathsep}{os.environ['PATH']}"})
        path.start()
        self.addCleanup(path.stop)

    def prepare_recovery(self, root, stage, height, activation=1):
        record = self.work / f"certificate-{root}-{stage}.json"
        record.write_text(json.dumps({"certificate": certificate(root)}), encoding="utf-8")
        output = self.work / f"filing-{root}-{stage}.json"
        genesis = {"chain_id": DOMAIN["chain_id"], "protocol_version": 1}
        args = argparse.Namespace(endpoint="rpc", genesis=None, stage=stage, certificate=record, output=output)
        endpoint = Endpoint(height, activation)
        with mock.patch.object(root_account, "verified_chain", return_value=(endpoint, endpoint.status(), genesis)), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(root_account.prepare_recovery(args), 0)
        return json.loads(output.read_text(encoding="utf-8"))

    def cancel(self, root, activation=1):
        order = self.work / f"order-{root}.json"
        signed = {field: certificate(root)[field] for field in ("order", "owner_pubkey_hex", "owner_signature_hex")}
        order.write_text(json.dumps(signed), encoding="utf-8")
        topology = self.work / "topology.json"
        topology.write_text(json.dumps({"peers": [{"node_id": "v0", "host": "h", "rpc_port": 1}]}), encoding="utf-8")
        output = self.work / f"cancel-{root}.json"
        args = argparse.Namespace(command="cancel-fastpay", topology=topology, family="transfer", order=order,
                                  output=output, attesting_epoch=3, certificate_only=False)
        with mock.patch.object(root_account, "PostFiatRpcClient", return_value=Endpoint(30, activation)), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(root_account.settle_fastpay(args), 0)
        return json.loads(output.read_text(encoding="utf-8"))

    def signer_calls(self):
        if not self.calls.exists():
            return []
        return [json.loads(line) for line in self.calls.read_text(encoding="utf-8").splitlines()]

    def test_root_profile_reveal_and_cancel_are_compacted_by_the_rust_builder(self):
        self.assertEqual(self.prepare_recovery(True, "reveal", 10),
                         {"operation": {"kind": "fast_pay_compact_recovery_reveal", "compact": "AA=="}, "epoch": 3})
        self.assertEqual(self.cancel(True)["operation"]["kind"], "fast_pay_compact_recovery_decision")
        calls = self.signer_calls()
        self.assertEqual([call[0] for call in calls], ["fastpay-recovery-filing"] * 2)
        self.assertTrue(calls[1][3].endswith("cancel-True.json"))

    def test_default_profile_keeps_the_tag_6_and_7_form(self):
        reveal = self.prepare_recovery(False, "reveal", 10)
        self.assertEqual(reveal["operation"]["kind"], "fast_pay_recovery_reveal")
        self.assertEqual(reveal["operation"]["certificate"]["certificate"], certificate(False))
        cancel = self.cancel(False)["operation"]
        self.assertEqual(cancel["kind"], "fast_pay_recovery_decision")
        self.assertEqual(cancel["request"]["submitted_at_height"], 31)
        self.assertEqual(len(cancel["request"]["cancel_attestations"]), 1)
        self.assertEqual(self.signer_calls(), [])

    def test_confirmation_is_compact_only_from_the_activation_height(self):
        confirm = self.prepare_recovery(True, "confirm", 30, activation=None)
        self.assertEqual(confirm["operation"]["kind"], "fast_pay_recovery_decision")
        self.assertNotIn("cancel_attestations", confirm["operation"]["request"])
        self.assertEqual(self.signer_calls(), [])
        (self.work / "filing-True-confirm.json").unlink()
        compact = self.prepare_recovery(True, "confirm", 30, activation=31)
        self.assertEqual(compact["operation"]["kind"], "fast_pay_compact_recovery_decision")
        self.assertEqual([call[0] for call in self.signer_calls()], ["fastpay-compact-filing"])

    def test_before_the_activation_height_root_filings_use_the_text_form(self):
        for activation in (None, 12):
            reveal = self.prepare_recovery(True, "reveal", 10, activation)
            self.assertEqual(reveal["operation"]["kind"], "fast_pay_recovery_reveal")
            output = self.work / "filing-True-reveal.json"
            output.unlink()
        cancel = self.cancel(True, activation=None)
        self.assertEqual(cancel["operation"]["kind"], "fast_pay_recovery_decision")
        calls = self.signer_calls()
        self.assertEqual([call[:2] for call in calls], [["fastpay-recovery-filing", "--text-form"]] * 3)

    def test_a_refused_root_filing_writes_no_file(self):
        self.calls.parent.joinpath("postfiat-root-account").write_text(f"#!{sys.executable}\nraise SystemExit(1)\n")
        with self.assertRaises(root_account.subprocess.CalledProcessError):
            self.prepare_recovery(True, "reveal", 10)
        self.assertFalse((self.work / "filing-True-reveal.json").exists())


if __name__ == "__main__":
    unittest.main()
