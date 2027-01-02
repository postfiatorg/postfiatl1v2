"""Blocks of a validator profile chain, read by the SDK, the PQ wallets and the uptime observer.

Such a chain votes with ML-DSA-87, or with the emergency SLH-DSA keys, and its block
certificate names the precommit in the commit instead of carrying votes of its own.
"""
import base64
import copy
import datetime as dt
import importlib.machinery
import importlib.util
import json
from pathlib import Path
import struct
from unittest.mock import Mock, patch

import pytest

from postfiat_rpc.compact_votes import accepting_voters, block_voters

# Scheme: compact tag, public key bytes, signature bytes.
SCHEMES = {"ML-DSA-65": (1, 1952, 3309), "ML-DSA-87": (2, 2592, 4627), "SLH-DSA-SHA2-256s": (3, 64, 29792)}
NAMES = [f"validator-{i}" for i in range(6)]
CHAIN = {"chain_id": "profile-fixture", "genesis_hash": "0a" * 48}
SIGNERS = (0, 1, 2, 4, 5)


def vote_set(kind, root, signers, tag, length):
    raw = struct.pack(">BB48sHH", 1, kind, bytes.fromhex(root), len(NAMES), len(signers))
    return base64.b64encode(raw + b"".join(struct.pack(">HBH", p, tag, length) + bytes(length) for p in signers)).decode()


def profile_block(height=8, scheme="ML-DSA-87", signers=SIGNERS):
    """A header and its registry, in the shape the `blocks` and `validators` methods return."""
    tag, key_bytes, signature_bytes = SCHEMES[scheme]
    registry = {**CHAIN, "schema": "postfiat-validators-v2", "height": height, "registry_root": "01" * 48,
                "committee_root": "02" * 48, "vote_scheme": scheme, "validator_count": len(NAMES),
                "validators": [{"node_id": n, "algorithm_id": scheme, "public_key_hex": f"{i:02x}" * key_bytes}
                               for i, n in enumerate(NAMES)]}
    block_hash = f"{height:096x}"

    def qc(phase, kind):
        return {"phase": phase, "round": {"height": height, "view": 0}, "certificate_id": f"{kind:02x}" * 48,
                "block": {"height": height, "block_id": block_hash}, "validators": NAMES, "quorum": 5,
                "domain": {**CHAIN, "committee_root": "02" * 48},
                "vote_set": vote_set(kind, "02" * 48, signers, tag, signature_bytes)}

    header = {"height": height, "block_hash": block_hash, "parent_hash": f"{height - 1:096x}", "state_root": "03" * 48,
              "proposer": NAMES[0], "certificate_id": "03" * 48,
              "consensus_v2_commit": {"prepare_qc": qc("prepare", 2), "precommit_qc": qc("precommit", 3)},
              "certificate": {"validators": NAMES, "quorum": 5, "registry_root": "01" * 48,
                              "precommit": {"certificate_id": "03" * 48, "signer_positions": list(signers)}}}
    return header, registry


def node(blocks):
    """A client of a node that serves these (header, registry) pairs."""
    client = Mock()
    tip = blocks[-1][0]
    client.status.return_value = {**CHAIN, "compact_vote_activation_height": 1, "block_height": tip["height"]}
    client.validators.side_effect = lambda height: {h["height"]: r for h, r in blocks}[height]
    client.blocks.side_effect = lambda from_height, limit: [
        {"header": h, "receipt_ids": ["tx"]} for h, _ in blocks if h["height"] >= from_height][:limit]
    return client


@pytest.mark.parametrize("scheme", ["ML-DSA-87", "SLH-DSA-SHA2-256s"])
def test_votes_of_every_scheme_are_read_through_the_precommit(scheme):
    header, registry = profile_block(scheme=scheme)
    voters = accepting_voters(node([(header, registry)]), 8, header["certificate"], header)
    assert voters == {NAMES[p] for p in SIGNERS}


def test_a_profile_chain_does_not_vote_with_ml_dsa_65():
    header, registry = profile_block(scheme="ML-DSA-65")
    with pytest.raises(ValueError, match="unsupported compact vote scheme"):
        block_voters(header, registry, 8)


def ordinary_block():
    """The same block on a chain without a profile: the certificate carries its own ML-DSA-65 votes."""
    header, registry = profile_block(scheme="ML-DSA-65")
    registry["schema"] = "postfiat-validators-v1"
    del registry["vote_scheme"]
    del header["certificate"]["precommit"]
    header["certificate"]["vote_set"] = vote_set(1, "01" * 48, SIGNERS, *SCHEMES["ML-DSA-65"][::2])
    return header, registry


def test_an_ordinary_block_keeps_its_direct_votes():
    assert block_voters(*ordinary_block(), 8) == [NAMES[p] for p in SIGNERS]


def test_direct_votes_on_a_profile_chain_are_refused():
    header, registry = profile_block()
    del header["certificate"]["precommit"]
    header["certificate"]["vote_set"] = vote_set(1, "01" * 48, SIGNERS, *SCHEMES["ML-DSA-87"][::2])
    for commit in (header["consensus_v2_commit"], None):
        header["consensus_v2_commit"] = commit
        with pytest.raises(ValueError, match="names no precommit"):
            block_voters(header, registry, 8)


def test_a_reference_on_an_ordinary_chain_is_refused():
    header, _ = profile_block(scheme="ML-DSA-65")
    _, registry = ordinary_block()
    with pytest.raises(ValueError, match="no validator profile"):
        block_voters(header, registry, 8)


@pytest.mark.parametrize("schema", [None, "postfiat-validators-v3"])
def test_an_unknown_registry_schema_is_refused(schema):
    header, registry = ordinary_block()
    registry["schema"] = schema
    with pytest.raises(ValueError, match="registry schema"):
        block_voters(header, registry, 8)


@pytest.mark.parametrize("same", [False, True])
def test_a_header_with_another_certificate_is_refused(same):
    header, registry = profile_block()
    certificate = copy.deepcopy(header["certificate"])
    if not same:
        certificate["precommit"]["signer_positions"] = [0, 1, 2, 3, 5]
        with pytest.raises(ValueError, match="carries another certificate"):
            accepting_voters(node([(header, registry)]), 8, certificate, header)
    else:
        assert len(accepting_voters(node([(header, registry)]), 8, certificate, header)) == 5


def test_a_block_before_activation_cannot_name_a_precommit():
    header, registry = profile_block()
    client = node([(header, registry)])
    client.status.return_value["compact_vote_activation_height"] = 9
    with pytest.raises(ValueError, match="before activation"):
        accepting_voters(client, 8, header["certificate"], header)


def positions(value):
    return lambda c, q, r, h: c["precommit"].update(signer_positions=value)


REFUSED = {
    "position of a validator that did not vote": (positions([0, 1, 2, 3, 5]), "differs from its precommit"),
    "one position missing": (positions([0, 1, 2, 4]), "differs from its precommit"),
    "a position given as a boolean": (positions([False, True, 2, 4, 5]), "must be integers"),
    "a position given as a float": (positions([0, 1, 2.0, 4, 5]), "must be integers"),
    "no list of positions": (positions(None), "must be integers"),
    "positions out of order": (positions([1, 0, 2, 4, 5]), "differs from its precommit"),
    "unknown field in the reference": (lambda c, q, r, h: c["precommit"].update(extra=1), "differs from its precommit"),
    "another precommit": (lambda c, q, r, h: c["precommit"].update(certificate_id="04" * 48), "differs from its precommit"),
    "a header under another certificate": (lambda c, q, r, h: h.update(certificate_id="04" * 48), "differs from its precommit"),
    "a header of another block": (lambda c, q, r, h: h.update(block_hash="04" * 48), "differs from its precommit"),
    "another registry": (lambda c, q, r, h: c.update(registry_root="04" * 48), "differs from its precommit"),
    "another committee": (lambda c, q, r, h: c.update(validators=NAMES[:5]), "differs from its precommit"),
    "another quorum": (lambda c, q, r, h: c.update(quorum=4), "differs from its precommit"),
    "a second set of votes": (lambda c, q, r, h: c.update(vote_set=q["vote_set"]), "ambiguous"),
    "a list of votes as well": (lambda c, q, r, h: c.update(votes=[]), "ambiguous"),
    "a commit without a precommit": (
        lambda c, q, r, h: h["consensus_v2_commit"].pop("precommit_qc"), "the commit has none"),
    "a commit with an empty precommit": (
        lambda c, q, r, h: h["consensus_v2_commit"].update(precommit_qc=None), "the commit has none"),
    "a prepare certificate": (lambda c, q, r, h: q.update(phase="prepare"), "differs from its precommit"),
    "the precommit of another round": (lambda c, q, r, h: q["round"].update(height=7), "differs from its precommit"),
    "the precommit of another block": (lambda c, q, r, h: q["block"].update(height=7), "differs from its precommit"),
    "votes under another scheme": (
        lambda c, q, r, h: q.update(vote_set=vote_set(3, "02" * 48, SIGNERS, 1, 3309)), "differs from registered key"),
    "a scheme no validator votes with": (lambda c, q, r, h: r.update(vote_scheme="SLH-DSA-SHAKE-256s"), "unsupported"),
    "a key of another scheme": (lambda c, q, r, h: r["validators"][3].update(algorithm_id="ML-DSA-65"), "registry"),
    "a key of the wrong size": (lambda c, q, r, h: r["validators"][3].update(public_key_hex="00" * 1952), "registry"),
    "a profile registry that names no scheme": (lambda c, q, r, h: r.pop("vote_scheme"), "unsupported"),
}


@pytest.mark.parametrize("name", REFUSED)
def test_refused(name):
    header, registry = copy.deepcopy(profile_block())
    change, message = REFUSED[name]
    assert len(block_voters(header, registry, 8)) == 5
    change(header["certificate"], header["consensus_v2_commit"]["precommit_qc"], registry, header)
    with pytest.raises(ValueError, match=message):
        block_voters(header, registry, 8)


def test_a_reference_without_a_commit_is_refused():
    header, registry = profile_block()
    client = node([(header, registry)])
    with pytest.raises(ValueError, match="has no commit"):
        accepting_voters(client, 8, header["certificate"])
    header["consensus_v2_commit"] = None
    with pytest.raises(ValueError, match="has no commit"):
        block_voters(header, registry, 8)


def test_wallet_accepts_a_checkpoint_on_a_profile_chain():
    from postfiat_rpc import pq_wallet

    header, registry = profile_block()
    client = node([(header, registry)])
    pool = pq_wallet.PQ_POOL_ID
    client.private_pool_snapshot.return_value = {
        **CHAIN, "protocol_version": 1, "pool_id": pool, "finalized_height": 8, "pq_last_page": None,
        "finalized_block_hash": header["block_hash"], "finalized_state_root": header["state_root"],
        "counts": {"outputs": 0, "assets": 0},
        "snapshot_token": f"pps1:{pool}:8:{header['block_hash']}:{header['state_root']}"}
    with patch.object(pq_wallet, "pq_public_pages", return_value=[]):
        assert pq_wallet.snapshot(client)[1]["height"] == 8
        header["certificate"]["precommit"]["signer_positions"] = [0, 1, 2, 3, 5]
        with pytest.raises(ValueError, match="differs from its precommit"):
            pq_wallet.snapshot(client)


def test_browser_confirms_a_payment_on_a_profile_chain():
    from postfiat_rpc import pq_browser

    header, registry = profile_block()
    browser = object.__new__(pq_browser.BrowserWallet)
    browser.net = {**CHAIN, "protocol_version": 1}
    browser.validator = node([(header, registry)])
    browser.validator.receipts.return_value = [
        {"tx_id": "tx", "accepted": True, "code": "accepted", "fee_charged": 1}]
    browser.row = lambda db, intent: {"phase": "sent", "wire": "{}", "pool": "pool"}
    browser.require_review = browser.request = lambda row: None
    with patch.object(pq_browser, "private_action_hash", return_value="action"), \
            patch.object(pq_browser.hashlib, "sha3_384") as digest:
        digest.return_value.hexdigest.return_value = header["batch_id"] = "batch"
        browser.gateway = Mock()
        browser.gateway.call.return_value = {
            "schema": pq_browser.SCHEMA, "intent_id": "intent", "action_hash": "action", "state": "accepted",
            "accepted": True, "code": "accepted", "fee": 1, "batch_id": "batch", "inclusion_height": 8,
            "transaction_id": "tx", "state_root": header["state_root"], "block_hash": header["block_hash"],
            "finality": {"certificate_json": json.dumps(header["certificate"])}}
        assert browser.receipt(Mock(), "intent")["state"] == "final"


def test_observer_counts_attendance_across_a_change_of_scheme():
    path = Path(__file__).resolve().parents[2] / "scripts/validator-uptime-observer.py"
    loader = importlib.machinery.SourceFileLoader("profile_uptime_observer", str(path))
    observer = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    loader.exec_module(observer)
    chain = [profile_block(1), profile_block(2), profile_block(3, "SLH-DSA-SHA2-256s", range(6))]

    class Source:
        spec, validator_id, tip = "in-process", None, 1

        def call(self, method, params=None):
            header, registry = chain[(params or {}).get("height", self.tip) - 1]
            if method == "status":
                return {**CHAIN, "compact_vote_activation_height": 1, "block_height": self.tip,
                        "block_tip_hash": header["block_hash"]}
            if method == "validators":
                return registry
            assert method == "blocks"
            first = params["from_height"]
            return [{"header": h} for h, _ in chain[first - 1:first - 1 + params["limit"]]]

    source = Source()
    now = dt.datetime(2026, 12, 21, 12, tzinfo=dt.timezone.utc)
    state = observer.poll(None, [source], "l1-testnet", now)
    source.tip = 3
    state = observer.poll(state, [source], "l1-testnet", now + dt.timedelta(minutes=5))
    credited = {h: b["credited"] for h, b in state["days"]["2026-12-21"]["blocks"].items()}
    assert credited == {"2": [NAMES[p] for p in SIGNERS], "3": NAMES}
    assert observer.all_certificate_voters(*chain[1]) == {NAMES[p] for p in SIGNERS}
    with pytest.raises(observer.ObserverError, match="unexpected compact block certificate"):
        observer.all_certificate_voters({"certificate": chain[1][0]["certificate"]})
