"""Root-profile recovery filings go through the Rust builder, compact from the chain's activation
height and in tags 6/7 before it; default-profile ones keep tags 6/7. FastPay orders start one
block back, and a vote refused as too early is asked for again with the same signed order."""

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
from postfiat_rpc import wallet as wallet_module
from postfiat_rpc.client import RpcError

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


class FastPayEndpoint(Endpoint):
    """An endpoint at block 20 with one coin, whose validator refuses the first votes it is asked for."""

    def __init__(self, committee_start=1, key_start=1, refusals=0, reason="NotYetValid"):
        super().__init__(20)
        self.committee_start = committee_start
        self.key_start = key_start
        self.refusals = refusals
        self.reason = reason
        self.sent = []

    def account(self, address):
        first = {"epoch": 1, "active_from_height": 1, "superseded_at_height": self.key_start}
        current = {"epoch": 2, "active_from_height": self.key_start, "superseded_at_height": None}
        return {"address": address, "public_key_hex": "aa",
                "root_authority": {"epoch": 2, "everyday_scheme": "ML-DSA-87", "epochs": [first, current]}}

    def owned_objects_all(self, public_key):
        assert public_key == "aa"
        return {"objects": [{"id": "coin", "version": 1, "asset": "PFT", "value": 100}]}

    def fastpay_recovery_committee(self, epoch=3):
        report = super().fastpay_recovery_committee(epoch)
        return {**report, "committee": {**COMMITTEE, "valid_from_height": self.committee_start}}

    def call_response(self, method, params):
        self.sent.append((method, params["order_json"]))
        if len(self.sent) <= self.refusals:
            raise RpcError(method, {"code": f"{method}_failed", "message": f"refused: {self.reason}"})
        return {"result": {"validator_id": params["validator_id"], "signature_hex": "cc"}}


class FastPayOrderTest(unittest.TestCase):
    def setUp(self):
        self.work = Path(tempfile.mkdtemp(prefix="root-account-order-"))
        self.addCleanup(shutil.rmtree, self.work)

    def recovery_window(self, endpoint):
        output = self.work / "order.json"
        output.unlink(missing_ok=True)
        args = argparse.Namespace(command="prepare-unwrap", endpoint="rpc", genesis=None, owner="owner",
                                  recipient="recipient", object_id="coin", amount=10, fee=1, valid_blocks=8,
                                  recovery_blocks=20, output=output)
        genesis = {"chain_id": DOMAIN["chain_id"], "protocol_version": 1}
        with mock.patch.object(root_account, "verified_chain", return_value=(endpoint, endpoint.status(), genesis)), \
                mock.patch.object(root_account, "checked_address", side_effect=lambda address: address), \
                contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(root_account.prepare(args), 0)
        recovery = json.loads(output.read_text(encoding="utf-8"))["recovery"]
        self.assertEqual(recovery["owner_key_epoch"], 2)
        return tuple(recovery[f] for f in ("valid_from_height", "expires_at_height", "recovery_closes_at_height"))

    def collect_votes(self, endpoint, family):
        order = self.work / "signed.json"
        order.write_text(json.dumps(certificate(True)), encoding="utf-8")
        topology = self.work / "topology.json"
        topology.write_text(json.dumps({"peers": [{"node_id": "v0", "host": "h", "rpc_port": 1}]}), encoding="utf-8")
        args = argparse.Namespace(command="fastpay", topology=topology, family=family, order=order,
                                  certificate_only=True)
        printed = io.StringIO()
        with mock.patch.object(root_account, "PostFiatRpcClient", return_value=endpoint), \
                mock.patch.object(wallet_module, "FASTPAY_TOO_EARLY_WAIT_SECONDS", 0.01), \
                contextlib.redirect_stdout(printed):
            self.assertEqual(root_account.settle_fastpay(args), 0)
        return json.loads(printed.getvalue())["certificate"]["votes"]

    def test_an_order_starts_one_block_back(self):
        self.assertEqual(self.recovery_window(FastPayEndpoint()), (19, 27, 39))

    def test_an_order_never_starts_before_the_committee(self):
        self.assertEqual(self.recovery_window(FastPayEndpoint(committee_start=19)), (19, 27, 39))
        self.assertEqual(self.recovery_window(FastPayEndpoint(committee_start=20)), (20, 28, 40))

    def test_an_order_never_starts_before_the_current_key(self):
        self.assertEqual(self.recovery_window(FastPayEndpoint(key_start=19)), (19, 27, 39))
        self.assertEqual(self.recovery_window(FastPayEndpoint(key_start=20)), (20, 28, 40))

    def test_a_too_early_vote_is_asked_for_again_with_the_same_signed_order(self):
        for family, method in (("transfer", "owned_sign_v3"), ("unwrap", "owned_unwrap_sign_v3")):
            with self.subTest(family=family):
                endpoint = FastPayEndpoint(refusals=1)
                self.assertEqual(self.collect_votes(endpoint, family), [{"validator_id": "v0", "signature_hex": "cc"}])
                signed = json.dumps(certificate(True), separators=(",", ":"))
                self.assertEqual(endpoint.sent, [(method, signed)] * 2)

    def test_resends_are_limited_and_only_for_a_too_early_vote(self):
        resends = wallet_module.FASTPAY_TOO_EARLY_RESENDS
        for reason, sent in (("NotYetValid", resends + 1), ("OwnerAuthFailed", 1)):
            with self.subTest(reason=reason):
                endpoint = FastPayEndpoint(refusals=resends + 1, reason=reason)
                with self.assertRaises(RpcError):
                    self.collect_votes(endpoint, "transfer")
                self.assertEqual(len(endpoint.sent), sent)


if __name__ == "__main__":
    unittest.main()
