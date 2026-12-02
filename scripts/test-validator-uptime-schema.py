#!/usr/bin/env python3
"""Reference verifier and test for the postfiat-validator-uptime-v1 feed.

The contract itself is scripts/validator_uptime_contract.py, the executable form
of docs/specs/validator-uptime-feed-v1.md. This file tests it.

  python3 scripts/test-validator-uptime-schema.py                  run every check
  python3 scripts/test-validator-uptime-schema.py --write-fixture  rebuild the fixture files
                                                                   and the freshness vectors

What is checked:
  1. The feed and observer-keyset JSON Schemas are valid Draft 2020-12.
  2. The committed fixture equals the one this script builds (same bytes).
  3. Every observer signature is a real ML-DSA-65 signature, verified against
     the pinned observer keyset. Nothing in the feed is trusted without it.
  4. Every field of a validator row is either signed directly or recomputed
     from signed fields (derive_row), so whoever serves the feed controls none.
  5. One wrong observer does not stop the feed; two wrong observers make it
     indeterminate, which blocks new grants and never revokes anyone.
  5a. Freshness (the shared vectors, also read by the Rust checker): two fresh
     observers that agree are enough; a stale observer is ignored, never
     counted, and never a reason to refuse a bundle made while it was fresh.
  6. The access lifecycle: pending, active, lapsed (14 days of grace), revoked.

The fixture keys come from fixed public seeds below. They are test keys.
"""

from __future__ import annotations

import copy
import datetime as dt
import hashlib
import json
from pathlib import Path
import sys
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from validator_uptime_contract import (  # noqa: E402
    DAY,
    EVALUATION_HORIZON_DAYS,
    GRACE_PERIOD_DAYS,
    LIVENESS_THRESHOLD_BPS,
    MAX_FUTURE_SKEW_SECONDS,
    MIN_OBSERVED_DAYS,
    QUORUM_THRESHOLD,
    RECOVERY_CONSECUTIVE_DAYS,
    SIGNING_CONTEXT,
    STALE_AFTER_SECONDS,
    FeedRejected,
    canonical_json_bytes,
    check_row,
    derive_row,
    format_utc,
    midnight,
    next_row,
    observer_claim_body,
    parse_utc,
    reconcile,
    verify_feed as contract_verify_feed,
)

from dilithium_py.ml_dsa import ML_DSA_65
import jsonschema
from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_DIR = ROOT / "docs/specs/schemas"
SCHEMA_PATH = SCHEMA_DIR / "postfiat-validator-uptime-v1.schema.json"
FIXTURE_PATH = SCHEMA_DIR / "postfiat-validator-uptime-v1.fixture.json"
KEYSET_SCHEMA_PATH = SCHEMA_DIR / "postfiat-observer-keyset-v1.schema.json"
KEYSET_FIXTURE_PATH = SCHEMA_DIR / "postfiat-observer-keyset-v1.fixture.json"
VECTORS_PATH = SCHEMA_DIR / "postfiat-validator-uptime-v1.freshness-vectors.json"
# Metric v2 (chains with the block clock only, decision D3): its own fixture,
# so the v1 fixture and vectors stay byte for byte what they were.
METRIC_V2_FIXTURE_PATH = SCHEMA_DIR / "postfiat-validator-uptime-v1.metric-v2.fixture.json"

def verify_signature(public_key_hex: str, message: bytes, signature_hex: str) -> bool:
    return ML_DSA_65.verify(bytes.fromhex(public_key_hex), message, bytes.fromhex(signature_hex), ctx=SIGNING_CONTEXT)


def verify_feed(feed: dict[str, Any], **kwargs: Any) -> dict[str, Any]:
    return contract_verify_feed(feed, verify_signature=verify_signature, **kwargs)


# --------------------------------------------------------------------------- fixture

FIXTURE_WINDOW_END = dt.date(2026, 11, 27)
FIXTURE_CHAIN = {
    "network": "l1-testnet",
    "chain_id": "postfiat-testnet-1",
    "genesis_hash": hashlib.sha3_384(b"postfiat-validator-uptime-v1 fixture genesis").hexdigest(),
}
FIXTURE_OBSERVERS = [
    ("observer-us-east-1", "us-east", "postfiat-foundation", "2026-11-27T01:38:00Z"),
    ("observer-eu-central-2", "eu-central", "independent-operator-a", "2026-11-27T01:39:00Z"),
    ("observer-ap-northeast-3", "ap-northeast", "independent-operator-b", "2026-11-27T01:40:00Z"),
]
IDLE_DAYS = {dt.date(2026, 11, 1), dt.date(2026, 11, 8)}  # the chain made no block on these days
BLOCKS_PER_BUSY_DAY = 200


def fixture_keypair(label: str) -> tuple[bytes, bytes]:
    return ML_DSA_65.key_derive(hashlib.sha256(f"postfiat-validator-uptime-v1 fixture key {label}".encode()).digest())


def fixture_days(first: dt.date, signed_for: Any, incomplete: set[dt.date]) -> list[dict[str, Any]]:
    window_start = FIXTURE_WINDOW_END - EVALUATION_HORIZON_DAYS * DAY
    days, height, day = [], 1000, window_start
    while day < FIXTURE_WINDOW_END:
        committed = 0 if day in IDLE_DAYS else BLOCKS_PER_BUSY_DAY
        from_height, to_height = (None, None) if committed == 0 else (height + 1, height + committed)
        height += committed
        if day >= first:
            complete = day not in incomplete
            signed = min(committed, signed_for(day))
            days.append(
                {
                    "date": day.isoformat(),
                    "complete": complete,
                    "from_height": from_height,
                    "to_height": to_height,
                    "committed_blocks": committed,
                    "signed_blocks": signed,
                    "participation_bps": signed * 10000 // committed if complete and committed else None,
                }
            )
        day += DAY
    return days


def build_fixture() -> tuple[dict[str, Any], dict[str, Any]]:
    window_start = FIXTURE_WINDOW_END - EVALUATION_HORIZON_DAYS * DAY
    d = dt.date
    validator_keys = [fixture_keypair(f"validator-{i}")[0].hex() for i in range(6)]

    def claims_for(observer_index: int) -> list[dict[str, Any]]:
        # Observer 3 polled across midnight once, so one day is incomplete for it.
        incomplete = {d(2026, 11, 15)} if observer_index == 2 else set()
        # Observers read the same certificates and vote records, so they count the same votes.
        specs = [
            # healthy for the whole window
            dict(state="active", first=window_start, signed=lambda day: 198, grace=None, floor=None),
            # ratified four days ago: day-0 ramp-in
            dict(state="active", first=d(2026, 11, 23), signed=lambda day: 197, grace=None, floor=None),
            # six days offline, then three passing days: recovered
            dict(
                state="active",
                first=window_start,
                signed=lambda day: 0 if d(2026, 11, 18) <= day <= d(2026, 11, 23) else 196,
                grace=None,
                floor="2026-11-24",
            ),
            # below 95% since 20 November, in grace since the 24th, one passing day so far
            dict(
                state="lapsed",
                first=window_start,
                signed=lambda day: 150 if d(2026, 11, 20) <= day <= d(2026, 11, 25) else 196,
                grace="2026-11-24T00:00:00Z",
                floor=None,
            ),
            # offline since 5 November, grace ran out, still in the registry
            dict(
                state="revoked",
                first=window_start,
                signed=lambda day: 196 if day < d(2026, 11, 5) else 0,
                grace=None,
                floor=None,
            ),
            # applied, not ratified
            dict(state="pending", first=None, signed=None, grace=None, floor=None),
        ]
        claims = []
        for index, spec in enumerate(specs):
            claims.append(
                derive_row(
                    validator_id=f"validator-{index}",
                    ml_dsa_public_key=validator_keys[index],
                    registry_active=spec["state"] != "pending",
                    access_state=spec["state"],
                    first_active_date=spec["first"].isoformat() if spec["first"] else None,
                    grace_started_at=spec["grace"],
                    recovery_floor_date=spec["floor"],
                    days=fixture_days(spec["first"], spec["signed"], incomplete) if spec["first"] else [],
                    window_end=FIXTURE_WINDOW_END,
                )
            )
        return claims

    feed: dict[str, Any] = {
        "schema": "postfiat-validator-uptime-v1",
        "schema_version": 1,
        "generated_at": "2026-11-27T01:40:10Z",
        "chain": FIXTURE_CHAIN,
        "quorum_policy": {
            "observer_keyset_id": "postfiat-observer-keyset-fixture-v1",
            "observer_count": 3,
            "quorum_threshold": QUORUM_THRESHOLD,
            "algorithm_id": "ML-DSA-65",
            "signing_context": SIGNING_CONTEXT.decode(),
            "stale_after_seconds": STALE_AFTER_SECONDS,
            "max_future_skew_seconds": MAX_FUTURE_SKEW_SECONDS,
            "indeterminate_behavior": "block_new_bindings_and_credits_preserve_existing_access",
        },
        "window_spec": {
            "metric_version": "accepted-votes-observer-brackets-v1",
            "credit_sources": ["precommit_certificate", "prepare_certificate", "proposer_vote_record"],
            "time_basis": "observer_brackets",
            "max_observation_gap_seconds": 900,
            "evaluation_horizon_days": EVALUATION_HORIZON_DAYS,
            "min_observed_days": MIN_OBSERVED_DAYS,
            "liveness_threshold_bps": LIVENESS_THRESHOLD_BPS,
            "grace_period_days": GRACE_PERIOD_DAYS,
            "recovery_consecutive_days": RECOVERY_CONSECUTIVE_DAYS,
            "window_start": format_utc(midnight(window_start)),
            "window_end": format_utc(midnight(FIXTURE_WINDOW_END)),
        },
        "validators": [],
        "observer_attestations": [],
    }
    keyset: dict[str, Any] = {
        "schema": "postfiat.observer_keyset.v1",
        "keyset_id": "postfiat-observer-keyset-fixture-v1",
        "chain": FIXTURE_CHAIN,
        "threshold": QUORUM_THRESHOLD,
        "total_observers": 3,
        "algorithm_id": "ML-DSA-65",
        "signing_context": SIGNING_CONTEXT.decode(),
        "observers": [],
    }
    tip_height = 1000 + BLOCKS_PER_BUSY_DAY * (EVALUATION_HORIZON_DAYS - len(IDLE_DAYS))
    for index, (oid, region, group, observed_at) in enumerate(FIXTURE_OBSERVERS):
        public_key, _ = fixture_keypair(oid)
        keyset["observers"].append(
            {"observer_id": oid, "region": region, "operator_group": group, "public_key_hex": public_key.hex()}
        )
        att = {
            "observer_id": oid,
            "region": region,
            "operator_group": group,
            "observed_at": observed_at,
            "committee_epoch": 12,
            "finalized_height": tip_height,
            "finalized_block_hash": hashlib.sha3_384(f"fixture block {tip_height}".encode()).hexdigest(),
            "registry_root": hashlib.sha3_384(b"fixture registry root").hexdigest(),
            "validator_claims": claims_for(index),
            "algorithm_id": "ML-DSA-65",
            "public_key_hex": public_key.hex(),
        }
        feed["observer_attestations"].append(att)
        sign_attestation(feed, att, oid)
    feed["validators"], _ = reconcile(feed["observer_attestations"], window_start=window_start)
    return feed, keyset


def sign_attestation(feed: dict[str, Any], att: dict[str, Any], key_label: str) -> None:
    body = canonical_json_bytes(observer_claim_body(feed, att))
    att["claim_digest_sha256"] = hashlib.sha256(body).hexdigest()
    att["signature_hex"] = ML_DSA_65.sign(fixture_keypair(key_label)[1], body, ctx=SIGNING_CONTEXT, deterministic=True).hex()


def build_metric_v2_fixture(feed: dict[str, Any]) -> dict[str, Any]:
    """The v1 fixture under metric v2: every day also states its on-time votes
    (here nine in ten of the signed ones), every observer signs again."""
    v2 = copy.deepcopy(feed)
    v2["window_spec"]["metric_version"] = "accepted-votes-observer-brackets-v2"
    v2["window_spec"]["credit_sources"] = [
        "precommit_certificate", "prepare_certificate", "block_certificate", "late_vote_on_chain",
    ]
    for att in v2["observer_attestations"]:
        for claim in att["validator_claims"]:
            for day in claim["days"]:
                day["on_time_blocks"] = day["signed_blocks"] - day["signed_blocks"] // 10
        sign_attestation(v2, att, att["observer_id"])
    v2["validators"], _ = reconcile(v2["observer_attestations"])
    return v2


def run_metric_v2_tests(schema: Draft202012Validator, v2: dict[str, Any], keyset: dict[str, Any]) -> int:
    now = parse_utc(v2["generated_at"]) + dt.timedelta(seconds=30)
    check = lambda f: verify_feed(f, schema=schema, keyset=keyset, now_utc=now)  # noqa: E731
    ok = check(v2)
    assert len(ok["verified_observers"]) == 3 and not ok["rejected_observers"], ok
    cases = 1
    # A v1 credit list under the v2 name: each allowed alone, not the pair.
    bad = copy.deepcopy(v2)
    bad["window_spec"]["credit_sources"] = ["precommit_certificate", "prepare_certificate", "proposer_vote_record"]
    expect_rejected("v2 with the v1 credit sources", lambda: check(bad))
    cases += 1

    def one_observer(edit: Any, reason: str) -> None:
        bad = copy.deepcopy(v2)
        att = bad["observer_attestations"][0]
        edit(att["validator_claims"][0]["days"][0])
        sign_attestation(bad, att, att["observer_id"])
        # Served as the two good observers' rows, as a bundler would.
        bad["validators"], _ = reconcile(bad["observer_attestations"][1:])
        result = check(bad)
        assert att["observer_id"] in result["rejected_observers"], result
        assert reason in result["rejected_observers"][att["observer_id"]], result

    one_observer(lambda day: day.pop("on_time_blocks"), "on_time_blocks is on every day under metric v2")
    one_observer(lambda day: day.update(on_time_blocks=day["signed_blocks"] + 1), "on_time_blocks exceeds")
    cases += 2
    return cases


def dump_fixture(obj: Any) -> str:
    """Indented JSON with each day on one line, so the fixture stays readable."""
    text = json.dumps(obj, indent=2, ensure_ascii=False)
    marker = '"date": '
    out, lines, i = [], text.split("\n"), 0
    while i < len(lines):
        if lines[i].strip() == "{" and i + 1 < len(lines) and lines[i + 1].strip().startswith(marker):
            indent = lines[i][: len(lines[i]) - len(lines[i].lstrip())]
            j, parts = i + 1, []
            while not lines[j].strip().startswith("}"):
                parts.append(lines[j].strip())
                j += 1
            out.append(f"{indent}{{{' '.join(parts)}{lines[j].strip()}")
            i = j + 1
        else:
            out.append(lines[i])
            i += 1
    return "\n".join(out) + "\n"


# --------------------------------------------------------------------------- tests


def expect_rejected(label: str, fn: Any) -> None:
    try:
        fn()
    except FeedRejected:
        return
    raise AssertionError(f"expected the feed to be rejected: {label}")


def resign_all(feed: dict[str, Any]) -> None:
    for att in feed["observer_attestations"]:
        sign_attestation(feed, att, att["observer_id"])


def run_feed_tests(schema: Draft202012Validator, feed: dict[str, Any], keyset: dict[str, Any]) -> int:
    now = parse_utc(feed["generated_at"]) + dt.timedelta(seconds=30)
    window_start = parse_utc(feed["window_spec"]["window_start"]).date()
    check = lambda f, **kw: verify_feed(f, schema=schema, keyset=keyset, now_utc=kw.pop("now", now), **kw)  # noqa: E731
    cases = 0

    ok = check(feed)
    assert ok["verified_observers"] == sorted(o[0] for o in FIXTURE_OBSERVERS) and not ok["indeterminate"]
    assert ok["allow_new_bindings"] and ok["allow_credit_grants"] and not ok["validators_without_quorum"]
    states = {v["validator_id"]: (v["access_state"], v["access_state_reason"]) for v in ok["validators"]}
    assert states == {
        "validator-0": ("active", "healthy_liveness"),
        "validator-1": ("active", "day0_ramp_in"),
        "validator-2": ("active", "recovered_3day_streak"),
        "validator-3": ("lapsed", "below_liveness_threshold"),
        "validator-4": ("revoked", "grace_expired"),
        "validator-5": ("pending", "awaiting_ratification"),
    }, states
    cases += 1

    # Stale: valid, indeterminate, blocks new grants, revokes nobody.
    stale = check(feed, now=now + dt.timedelta(seconds=3700))
    assert stale["indeterminate"] and not stale["allow_new_bindings"] and not stale["allow_credit_grants"]
    assert stale["revoke_existing_access"] is False and stale["validators"] == []
    cases += 1

    # --- the signature layer
    def one_bad(mutate: Any, reason: str) -> None:
        """One observer is wrong: the served rows no longer match, and a rebuilt 2-of-3 feed passes."""
        bad = copy.deepcopy(feed)
        mutate(bad)
        expect_rejected(reason, lambda: check(bad))
        rebuilt = copy.deepcopy(bad)
        good = [a for a in rebuilt["observer_attestations"] if a["observer_id"] != FIXTURE_OBSERVERS[0][0]]
        rebuilt["validators"], _ = reconcile(good, window_start=window_start)
        result = check(rebuilt)
        assert list(result["rejected_observers"]) == [FIXTURE_OBSERVERS[0][0]], result["rejected_observers"]
        assert reason in result["rejected_observers"][FIXTURE_OBSERVERS[0][0]], result["rejected_observers"]
        assert not result["indeterminate"] and len(result["validators"]) == 6

    first = lambda f: f["observer_attestations"][0]  # noqa: E731
    one_bad(lambda f: first(f).update(signature_hex="00" * 3309), "signature does not verify")
    one_bad(lambda f: first(f).update(signature_hex=f["observer_attestations"][1]["signature_hex"]), "signature does not verify")
    one_bad(lambda f: first(f).update(claim_digest_sha256="0" * 64), "claim_digest_sha256")
    one_bad(lambda f: first(f).update(region="eu-west"), "region differs")
    cases += 4

    def self_signed_key(f: dict[str, Any]) -> None:
        # A validly signed attestation under a key that is not the pinned one.
        first(f)["public_key_hex"] = fixture_keypair("intruder")[0].hex()
        sign_attestation(f, first(f), "intruder")

    one_bad(self_signed_key, "public_key_hex differs")
    cases += 1

    def unsigned_change(field: str, value: Any) -> None:
        # Change a signed fact in one claim without re-signing.
        def mutate(f: dict[str, Any]) -> None:
            first(f)["validator_claims"][3][field] = value

        one_bad(mutate, "claim_digest_sha256")

    unsigned_change("access_state", "active")
    unsigned_change("grace_started_at", "2026-11-26T00:00:00Z")
    unsigned_change("removal_proposal_eligible", True)
    unsigned_change("consecutive_passing_days", 3)
    cases += 4

    # Three invented observers, each with a valid signature of its own: nothing counts.
    bad = copy.deepcopy(feed)
    for index, att in enumerate(bad["observer_attestations"]):
        att["observer_id"] = f"invented-observer-{index}"
        att["public_key_hex"] = fixture_keypair(att["observer_id"])[0].hex()
        sign_attestation(bad, att, att["observer_id"])
    result = check(bad)
    assert result["indeterminate"] and result["verified_observers"] == [] and not result["allow_credit_grants"]
    cases += 1

    # --- the served rows are covered by the signatures
    for field, value in (
        ("removal_proposal_eligible", True),
        ("grace_started_at", "2026-11-26T00:00:00Z"),
        ("consecutive_passing_days", 3),
        ("finance_hub_access", False),
        ("reward_eligible", True),
        ("source_observer_id", "observer-us-east-1"),
    ):
        bad = copy.deepcopy(feed)
        bad["validators"][3][field] = value
        expect_rejected(f"served row changed: {field}", lambda: check(bad))
        cases += 1
    bad = copy.deepcopy(feed)
    bad["validators"] = bad["validators"][:-1]
    expect_rejected("served row dropped", lambda: check(bad))
    cases += 1

    # --- a signed claim that does not follow from its own facts is one wrong observer
    def signed_nonsense(mutate_claim: Any, reason: str) -> None:
        def mutate(f: dict[str, Any]) -> None:
            mutate_claim(first(f)["validator_claims"])
            sign_attestation(f, first(f), first(f)["observer_id"])

        one_bad(mutate, reason)

    signed_nonsense(lambda c: c[4].update(finance_hub_access=True), "finance_hub_access")
    signed_nonsense(lambda c: c[4].update(research_api_keys_active=True), "research_api_keys_active")
    signed_nonsense(lambda c: c[3].update(reward_eligible=True), "reward_eligible")
    signed_nonsense(lambda c: c[0].update(mean_daily_participation_bps=10000), "mean_daily_participation_bps")
    signed_nonsense(lambda c: c[0]["days"][0].update(participation_bps=10000), "participation_bps")
    signed_nonsense(lambda c: c[0]["days"].pop(5), "days must list every window day")
    signed_nonsense(lambda c: c[3].update(grace_expires_at="2026-12-31T00:00:00Z"), "grace_expires_at")
    signed_nonsense(lambda c: c[1].update(first_active_date="2026-10-01"), "days must list every window day")
    cases += 8

    # --- schema: the fixed numbers cannot be moved
    for path, value in (
        (("window_spec", "liveness_threshold_bps"), 9400),
        (("window_spec", "grace_period_days"), 7),
        (("window_spec", "metric_version"), "precommit-qc-observer-brackets-v1"),
        (("window_spec", "credit_sources"), ["precommit_certificate"]),
        (("quorum_policy", "quorum_threshold"), 1),
        (("undeclared_extra",), True),
    ):
        bad = copy.deepcopy(feed)
        target = bad
        for key in path[:-1]:
            target = target[key]
        target[path[-1]] = value
        expect_rejected(f"schema: {'.'.join(path)}", lambda: check(bad))
        cases += 1
    bad = copy.deepcopy(feed)
    first(bad)["signature_hex"] = "aa" * 100
    expect_rejected("schema: truncated signature", lambda: check(bad))
    bad = copy.deepcopy(feed)
    bad["observer_attestations"].append(copy.deepcopy(first(bad)))
    expect_rejected("schema: four attestations", lambda: check(bad))
    bad = copy.deepcopy(feed)
    bad["observer_attestations"][1] = copy.deepcopy(first(bad))
    expect_rejected("one observer twice", lambda: check(bad))
    cases += 3

    # --- time
    def reobserved(observer_index: int, when: str) -> dict[str, Any]:
        other = copy.deepcopy(feed)
        att = other["observer_attestations"][observer_index]
        att["observed_at"] = when
        sign_attestation(other, att, att["observer_id"])
        return other

    result_holder: dict[str, Any] = {}

    def served_mismatch(f: dict[str, Any], reason: str) -> None:
        f["validators"], _ = reconcile(f["observer_attestations"][1:], window_start=window_start)
        result_holder["r"] = check(f)
        assert reason in result_holder["r"]["rejected_observers"][FIXTURE_OBSERVERS[0][0]], result_holder["r"]

    served_mismatch(reobserved(0, format_utc(now + dt.timedelta(seconds=120))), "in the future")
    served_mismatch(reobserved(0, "2026-11-27T00:30:00Z"), "stale")
    cases += 2
    # An older feed cannot replace a newer one.
    accepted = check(feed)["accepted"]
    newer = {oid: format_utc(parse_utc(ts) + dt.timedelta(seconds=5)) for oid, ts in accepted.items()}
    replay = check(feed, last_accepted=newer)
    assert replay["indeterminate"] and all("older than" in r for r in replay["rejected_observers"].values())
    assert not check(feed, last_accepted=accepted)["indeterminate"]
    cases += 1
    # Another chain.
    other_keyset = copy.deepcopy(keyset)
    other_keyset["chain"] = {**keyset["chain"], "chain_id": "postfiat-other-1"}
    expect_rejected("other chain", lambda: verify_feed(feed, schema=schema, keyset=other_keyset, now_utc=now))
    cases += 1
    # The same chain and the same observer keys under another keyset id: an
    # old-generation feed is not read under the new keyset.
    next_keyset = copy.deepcopy(keyset)
    next_keyset["keyset_id"] = keyset["keyset_id"] + "-next"
    expect_rejected("other keyset id", lambda: verify_feed(feed, schema=schema, keyset=next_keyset, now_utc=now))
    cases += 1

    # --- disagreement
    # One observer disagrees on a state: the other two carry the row.
    split = copy.deepcopy(feed)
    claims = first(split)["validator_claims"]
    claims[3] = derive_row(
        **{k: claims[3][k] for k in ("validator_id", "ml_dsa_public_key", "registry_active", "first_active_date", "days")},
        access_state="revoked",
        grace_started_at=None,
        recovery_floor_date=None,
        window_end=FIXTURE_WINDOW_END,
    )
    sign_attestation(split, first(split), first(split)["observer_id"])
    split["validators"], no_quorum = reconcile(split["observer_attestations"], window_start=window_start)
    result = check(split)
    row = result["validators"][3]
    assert no_quorum == [] and row["access_state"] == "lapsed"
    assert row["agreeing_observer_ids"] == ["observer-ap-northeast-3", "observer-eu-central-2"]
    cases += 1
    # With only two observers and a disagreement, that validator has no quorum; the rest are unaffected.
    split["observer_attestations"] = split["observer_attestations"][:2]
    split["validators"], no_quorum = reconcile(split["observer_attestations"], window_start=window_start)
    result = check(split)
    assert no_quorum == ["validator-3"] == result["validators_without_quorum"] and len(result["validators"]) == 5
    cases += 1
    # Two observers that agree on the state and disagree on the credit do not
    # agree. With three, the two that match carry the row; with those two
    # alone, the validator has no quorum and nobody acts on either claim.
    credit = copy.deepcopy(feed)
    claim = first(credit)["validator_claims"][0]
    assert claim["access_state"] == "active" and claim["reward_eligible"]
    facts = {k: claim[k] for k in ("validator_id", "ml_dsa_public_key", "registry_active", "access_state",
                                     "grace_started_at", "recovery_floor_date")}
    # This observer missed most days: the same state, too few observed days for the credit.
    thin_days = [{**d, "complete": False, "participation_bps": None} if i >= 5 else d for i, d in enumerate(claim["days"])]
    first(credit)["validator_claims"][0] = derive_row(**facts, first_active_date=claim["first_active_date"], days=thin_days,
                                                       window_end=FIXTURE_WINDOW_END)
    thin = first(credit)["validator_claims"][0]
    assert thin["access_state"] == "active" and thin["liveness_met"] and not thin["reward_eligible"], thin
    sign_attestation(credit, first(credit), first(credit)["observer_id"])
    credit["validators"], no_quorum = reconcile(credit["observer_attestations"], window_start=window_start)
    row = check(credit)["validators"][0]
    assert no_quorum == [] and row["reward_eligible"] and first(credit)["observer_id"] not in row["agreeing_observer_ids"]
    credit["observer_attestations"] = credit["observer_attestations"][:2]
    credit["validators"], no_quorum = reconcile(credit["observer_attestations"], window_start=window_start)
    result = check(credit)
    assert no_quorum == [claim["validator_id"]] == result["validators_without_quorum"]
    cases += 1
    # Middle score of three, lower score of two.
    scores = copy.deepcopy(feed)
    for index, signed in enumerate((199, 197, 198)):
        claim = scores["observer_attestations"][index]["validator_claims"][0]
        for day in claim["days"]:
            if day["committed_blocks"]:
                day["signed_blocks"] = signed
                if day["complete"]:
                    day["participation_bps"] = signed * 10000 // day["committed_blocks"]
        scores["observer_attestations"][index]["validator_claims"][0] = derive_row(
            **{
                k: claim[k]
                for k in (
                    "validator_id",
                    "ml_dsa_public_key",
                    "registry_active",
                    "access_state",
                    "first_active_date",
                    "grace_started_at",
                    "recovery_floor_date",
                    "days",
                )
            },
            window_end=FIXTURE_WINDOW_END,
        )
    resign_all(scores)
    scores["validators"], _ = reconcile(scores["observer_attestations"], window_start=window_start)
    assert check(scores)["validators"][0]["source_observer_id"] == "observer-ap-northeast-3"
    scores["observer_attestations"] = scores["observer_attestations"][:2]
    scores["validators"], _ = reconcile(scores["observer_attestations"], window_start=window_start)
    assert check(scores)["validators"][0]["source_observer_id"] == "observer-eu-central-2"
    cases += 1
    return cases


# --------------------------------------------------------------------------- freshness vectors
#
# Shared with the Rust checker (crates/node/src/validator_uptime.rs reads the
# same file). Each attestation is one of the fixture's, re-signed at another
# observed_at and, for a dissenting observer, with validator-3 already revoked.
# Each vector names the attestations a bundle carries, the attestations its
# served `validators` array was rebuilt from, the reader's clock and memory, and
# the outcome the spec requires. The outcomes are written by hand, not computed.

OBS_US, OBS_EU, OBS_AP = (o[0] for o in FIXTURE_OBSERVERS)


def dissent_claim(feed: dict[str, Any]) -> dict[str, Any]:
    claim = next(c for c in feed["observer_attestations"][0]["validator_claims"] if c["validator_id"] == "validator-3")
    return derive_row(
        **{k: claim[k] for k in ("validator_id", "ml_dsa_public_key", "registry_active", "first_active_date", "days")},
        access_state="revoked",
        grace_started_at=None,
        recovery_floor_date=None,
        window_end=FIXTURE_WINDOW_END,
    )


AGREEMENT_KEY = ("ml_dsa_public_key", "registry_active", "liveness_met", "access_state", "reward_eligible",
                 "grace_started_at")


def redated_claim(feed: dict[str, Any], vid: str, **dates: Any) -> dict[str, Any]:
    """A fixture claim with another first_active_date or recovery_floor_date that agrees on every key field."""
    claim = next(c for c in feed["observer_attestations"][0]["validator_claims"] if c["validator_id"] == vid)
    facts = {k: claim[k] for k in ("validator_id", "ml_dsa_public_key", "registry_active", "access_state",
                                   "first_active_date", "grace_started_at", "recovery_floor_date", "days")}
    facts.update(dates)
    if "first_active_date" in dates and dates["first_active_date"] is not None:
        facts["days"] = [d for d in facts["days"] if d["date"] >= dates["first_active_date"]]
    out = derive_row(**facts, window_end=FIXTURE_WINDOW_END)
    check_row(out, FIXTURE_WINDOW_END - EVALUATION_HORIZON_DAYS * DAY, FIXTURE_WINDOW_END)
    assert all(out[k] == claim[k] for k in AGREEMENT_KEY), (vid, dates)
    assert any(out[k] != claim[k] for k in dates), (vid, dates)
    return out


def overlay_attestation(feed: dict[str, Any], entry: dict[str, Any]) -> dict[str, Any]:
    """An attestation of the vectors file: the fixture's attestation of `base`, overlaid."""
    att = copy.deepcopy(next(a for a in feed["observer_attestations"] if a["observer_id"] == entry["base"]))
    att["observed_at"] = entry["observed_at"]
    replace = {c["validator_id"]: c for c in entry["replace_claims"]}
    att["validator_claims"] = [replace.get(c["validator_id"], c) for c in att["validator_claims"]]
    att["claim_digest_sha256"] = entry["claim_digest_sha256"]
    att["signature_hex"] = entry["signature_hex"]
    return att


def build_vectors(feed: dict[str, Any]) -> dict[str, Any]:
    dissent = [dissent_claim(feed)]
    # A restarted observer without the activation file dates validator-0 from
    # an older day (spec 5.2, both <= window_start); another reads validator-2's
    # recovery a day later; validator-1 differs after window_start; validator-4
    # crosses the window_start vs window_start + 1 boundary.
    firstdate = [redated_claim(feed, "validator-0", first_active_date="2026-09-01")]
    floor = [redated_claim(feed, "validator-2", recovery_floor_date="2026-11-25")]
    later_firstdate = [redated_claim(feed, "validator-1", first_active_date="2026-11-24")]
    boundary_firstdate = [redated_claim(feed, "validator-4", first_active_date="2026-10-29")]

    # A signed claim dated outside 1970 to 9999. No reader can derive one, so it
    # is built by hand: the fixture claim with only first_active_date changed.
    def hand_dated(first: str) -> list[dict[str, Any]]:
        claim = copy.deepcopy(feed["observer_attestations"][0]["validator_claims"][0])
        claim["first_active_date"] = first
        return [claim]
    pool_spec = {
        "us-east@01:38": (OBS_US, "2026-11-27T01:38:00Z", []),
        "eu-central@01:39": (OBS_EU, "2026-11-27T01:39:00Z", []),
        "ap-northeast@01:40": (OBS_AP, "2026-11-27T01:40:00Z", []),
        "us-east-dissent@01:38": (OBS_US, "2026-11-27T01:38:00Z", dissent),
        "eu-central@02:20": (OBS_EU, "2026-11-27T02:20:00Z", []),
        "ap-northeast@02:20": (OBS_AP, "2026-11-27T02:20:00Z", []),
        "ap-northeast@02:50": (OBS_AP, "2026-11-27T02:50:00Z", []),
        "us-east-dissent@02:50": (OBS_US, "2026-11-27T02:50:00Z", dissent),
        "us-east@01:42": (OBS_US, "2026-11-27T01:42:00Z", []),
        "us-east-older-first-date@01:38": (OBS_US, "2026-11-27T01:38:00Z", firstdate),
        "us-east-older-first-date@02:20": (OBS_US, "2026-11-27T02:20:00Z", firstdate),
        "us-east-later-first-date@01:38": (OBS_US, "2026-11-27T01:38:00Z", later_firstdate),
        "us-east-later-first-date@02:20": (OBS_US, "2026-11-27T02:20:00Z", later_firstdate),
        "us-east-boundary-first-date@01:38": (OBS_US, "2026-11-27T01:38:00Z", boundary_firstdate),
        "us-east-later-floor@01:38": (OBS_US, "2026-11-27T01:38:00Z", floor),
        "us-east-year-0000-first-date@01:38": (OBS_US, "2026-11-27T01:38:00Z", hand_dated("0000-01-01")),
        "us-east-1969-first-date@01:38": (OBS_US, "2026-11-27T01:38:00Z", hand_dated("1969-12-31")),
    }
    attestations = {}
    for name, (base, observed_at, replace) in pool_spec.items():
        att = copy.deepcopy(next(a for a in feed["observer_attestations"] if a["observer_id"] == base))
        att["observed_at"] = observed_at
        swap = {c["validator_id"]: c for c in replace}
        att["validator_claims"] = [swap.get(c["validator_id"], c) for c in att["validator_claims"]]
        sign_attestation(feed, att, base)
        attestations[name] = {
            "base": base,
            "observed_at": observed_at,
            "replace_claims": replace,
            "claim_digest_sha256": att["claim_digest_sha256"],
            "signature_hex": att["signature_hex"],
        }
    # The fixture's ap-northeast attestation with one hex digit of its signature changed.
    forged = copy.deepcopy(attestations["ap-northeast@01:40"])
    sig = forged["signature_hex"]
    forged["signature_hex"] = ("0" if sig[0] != "0" else "1") + sig[1:]
    attestations["ap-northeast-forged@01:40"] = forged

    all_three = [OBS_AP, OBS_EU, OBS_US]
    six = [f"validator-{i}" for i in range(6)]

    def agree(ids: list[str], **special: list[str]) -> dict[str, list[str]]:
        return {v: special.get(v.replace("-", "_"), ids) for v in six if special.get(v.replace("-", "_"), ids)}

    def vector(name: str, carried: list[str], served_from: list[str], now: str, expect: dict[str, Any],
               last_accepted: dict[str, str] | None = None, keyset_threshold: int | None = None,
               keyset_changes: list[dict[str, Any]] | None = None, generated_at: str | None = None) -> dict[str, Any]:
        out = {"name": name, "attestations": carried, "served_from": served_from, "now": now,
               "last_accepted": last_accepted or {}, "expect": expect}
        if keyset_threshold is not None:
            out["keyset_threshold"] = keyset_threshold
        if keyset_changes is not None:
            out["keyset_changes"] = keyset_changes
        if generated_at is not None:
            out["generated_at"] = generated_at
        return out

    not_a_keyset_file = "observer keyset is not a postfiat.observer_keyset.v1 file"
    bad_key = "observer `observer-ap-northeast-3` invalid ML-DSA-65 public key"
    two_fresh = ["us-east@01:38", "eu-central@01:39"]

    served_mismatch = "the validators array is not what the verified signed claims give"
    unreadable = "the last time accepted from this observer is not a UTC timestamp"
    bad_keyset = "observer keyset is not a 2-of-3 ML-DSA-65 postfiat.observer_keyset.v1"

    fixture_three = ["us-east@01:38", "eu-central@01:39", "ap-northeast@01:40"]
    vectors = [
        vector("three fresh observers agree", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": all_three, "rejected_observers": {},
                "validators_without_quorum": [], "agreement": agree(all_three)}),
        vector("two fresh observers agree; the third went stale after the bundle was made",
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"],
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"], "2026-11-27T02:40:00Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "stale"}, "validators_without_quorum": [],
                "agreement": agree([OBS_AP, OBS_EU])}),
        vector("two fresh observers agree; the stale third is left out of the served rows",
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"],
               ["eu-central@02:20", "ap-northeast@02:20"], "2026-11-27T02:40:00Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "stale"}, "validators_without_quorum": [],
                "agreement": agree([OBS_AP, OBS_EU])}),
        vector("two fresh observers agree; the fresh third disagrees on validator-3",
               ["us-east-dissent@01:38", "eu-central@01:39", "ap-northeast@01:40"],
               ["us-east-dissent@01:38", "eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": all_three, "rejected_observers": {},
                "validators_without_quorum": [], "agreement": agree(all_three, validator_3=[OBS_AP, OBS_EU])}),
        vector("one fresh observer and two stale ones",
               ["us-east@01:38", "eu-central@01:39", "ap-northeast@02:50"],
               ["us-east@01:38", "eu-central@01:39", "ap-northeast@02:50"], "2026-11-27T02:50:30Z",
               {"outcome": "indeterminate", "verified_observers": [OBS_AP],
                "rejected_observers": {OBS_EU: "stale", OBS_US: "stale"}, "validators_without_quorum": [],
                "agreement": {}}),
        vector("two stale observers agree; the one fresh observer disagrees",
               ["us-east-dissent@02:50", "eu-central@01:39", "ap-northeast@01:40"],
               ["eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T02:50:30Z",
               {"outcome": "indeterminate", "verified_observers": [OBS_US],
                "rejected_observers": {OBS_AP: "stale", OBS_EU: "stale"}, "validators_without_quorum": [],
                "agreement": {}}),
        vector("a stale observer cannot complete one validator's quorum",
               ["us-east-dissent@02:50", "eu-central@01:39", "ap-northeast@02:50"],
               ["us-east-dissent@02:50", "eu-central@01:39", "ap-northeast@02:50"], "2026-11-27T02:50:30Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_US],
                "rejected_observers": {OBS_EU: "stale"}, "validators_without_quorum": ["validator-3"],
                "agreement": agree([OBS_AP, OBS_US], validator_3=[])}),
        vector("an old bundle replayed whole after an hour", fixture_three, fixture_three, "2026-11-27T02:42:20Z",
               {"outcome": "indeterminate", "verified_observers": [],
                "rejected_observers": {o: "stale" for o in all_three}, "validators_without_quorum": [],
                "agreement": {}}),
        vector("an old bundle replayed whole after a newer one was accepted", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z",
               {"outcome": "indeterminate", "verified_observers": [],
                "rejected_observers": {o: "older than the last attestation accepted from this observer"
                                       for o in all_three},
                "validators_without_quorum": [], "agreement": {}},
               last_accepted={OBS_US: "2026-11-27T01:38:05Z", OBS_EU: "2026-11-27T01:39:05Z",
                              OBS_AP: "2026-11-27T01:40:05Z"}),
        vector("one observer older than the one already accepted; two fresh agree", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US],
                "rejected_observers": {OBS_AP: "older than the last attestation accepted from this observer"},
                "validators_without_quorum": [], "agreement": agree([OBS_EU, OBS_US])},
               last_accepted={OBS_AP: "2026-11-27T01:40:20Z"}),
        vector("served rows that no honest bundle of these attestations gives",
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"],
               ["us-east@01:38", "eu-central@02:20"], "2026-11-27T02:40:00Z",
               {"outcome": "refused", "reason": served_mismatch}),
        vector("a future-dated third is excused by the served-array rule",
               ["us-east@01:42", "eu-central@01:39", "ap-northeast@01:40"],
               ["us-east@01:42", "eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "observed_at is in the future"}, "validators_without_quorum": [],
                "agreement": agree([OBS_AP, OBS_EU])}),
        vector("a bundle older than the one accepted from one observer is still read on the other two",
               fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "older than the last attestation accepted from this observer"},
                "validators_without_quorum": [], "agreement": agree([OBS_AP, OBS_EU])},
               last_accepted={OBS_US: "2026-11-27T01:39:30Z"}),
        vector("an unreadable memory entry drops that observer outright: garbage",
               fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": served_mismatch}, last_accepted={OBS_AP: "garbage"}),
        vector("an unreadable memory entry drops that observer outright: an offset instead of Z",
               fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": served_mismatch},
               last_accepted={OBS_AP: "2026-11-27T01:40:20+00:00"}),
        vector("an unreadable memory entry drops that observer outright: a date without a time",
               fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": served_mismatch}, last_accepted={OBS_AP: "2026-11-28"}),
        vector("an unreadable memory entry drops that observer; served rows without it are read",
               fixture_three, ["us-east@01:38", "eu-central@01:39"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US],
                "rejected_observers": {OBS_AP: unreadable}, "validators_without_quorum": [],
                "agreement": agree([OBS_EU, OBS_US])},
               last_accepted={OBS_AP: "garbage"}),
        vector("a stale observer with an unreadable memory entry is not excused",
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"],
               ["us-east@01:38", "eu-central@02:20", "ap-northeast@02:20"], "2026-11-27T02:40:00Z",
               {"outcome": "refused", "reason": served_mismatch}, last_accepted={OBS_US: "garbage"}),
        vector("a keyset with threshold 0 is refused", ["ap-northeast-forged@01:40"], [], "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": bad_keyset}, keyset_threshold=0),
        vector("a keyset with threshold 1 is refused", ["ap-northeast@01:40"], ["ap-northeast@01:40"],
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": bad_keyset}, keyset_threshold=1),
        # --- timestamps: one form, year 1970 to 9999
        vector("a memory entry in year 0000 drops that observer outright", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": served_mismatch},
               last_accepted={OBS_AP: "0000-01-01T00:00:00Z"}),
        vector("a memory entry before 1970 drops that observer outright", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": served_mismatch},
               last_accepted={OBS_AP: "1969-12-31T23:59:59Z"}),
        vector("a memory entry in year 0000, served rows without that observer", fixture_three, two_fresh,
               "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US],
                "rejected_observers": {OBS_AP: unreadable}, "validators_without_quorum": [],
                "agreement": agree([OBS_EU, OBS_US])},
               last_accepted={OBS_AP: "0000-01-01T00:00:00Z"}),
        vector("generated_at in year 0000 is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": "is not a UTC timestamp"}, generated_at="0000-01-01T00:00:00Z"),
        vector("generated_at before 1970 is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": "is not a UTC timestamp"}, generated_at="1969-12-31T23:59:59Z"),
        vector("a signed claim dated in year 0000 drops that observer",
               ["us-east-year-0000-first-date@01:38", "eu-central@01:39", "ap-northeast@01:40"],
               ["eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "`0000-01-01` is not a UTC date of the form YYYY-MM-DD from 1970 to 9999"},
                "validators_without_quorum": [], "agreement": agree([OBS_AP, OBS_EU])}),
        vector("a signed claim dated before 1970 drops that observer",
               ["us-east-1969-first-date@01:38", "eu-central@01:39", "ap-northeast@01:40"],
               ["eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_AP, OBS_EU],
                "rejected_observers": {OBS_US: "`1969-12-31` is not a UTC date of the form YYYY-MM-DD from 1970 to 9999"},
                "validators_without_quorum": [], "agreement": agree([OBS_AP, OBS_EU])}),
        # --- the pinned keyset file: exact fields, exact types, lowercase keys
        vector("a keyset with an extra top-level field is refused", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": not_a_keyset_file},
               keyset_changes=[{"path": ["note"], "set": "x"}]),
        vector("a keyset with an extra field in an observer entry is refused", fixture_three, fixture_three,
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": not_a_keyset_file},
               keyset_changes=[{"path": ["observers", 0, "note"], "set": "x"}]),
        vector("a keyset without chain is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": not_a_keyset_file}, keyset_changes=[{"path": ["chain"], "remove": True}]),
        vector("a keyset without keyset_id is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": not_a_keyset_file},
               keyset_changes=[{"path": ["keyset_id"], "remove": True}]),
        vector("a keyset with threshold as text is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": not_a_keyset_file},
               keyset_changes=[{"path": ["threshold"], "set": "2"}]),
        vector("a keyset with threshold true is refused", fixture_three, fixture_three, "2026-11-27T01:40:40Z",
               {"outcome": "refused", "reason": not_a_keyset_file},
               keyset_changes=[{"path": ["threshold"], "set": True}]),
        vector("a keyset with a pinned key in uppercase hex is refused", fixture_three, two_fresh,
               "2026-11-27T01:40:40Z", {"outcome": "refused", "reason": bad_key},
               keyset_changes=[{"path": ["observers", 2, "public_key_hex"], "uppercase": True}]),
        # --- two counted observers must also agree on the dates (founder decision;
        #     first_active_date values on or before window_start count as equal)
        vector("two counted observers that agree on the dates form every row", two_fresh, two_fresh,
               "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US], "rejected_observers": {},
                "validators_without_quorum": [], "agreement": agree([OBS_EU, OBS_US])}),
        vector("two counted observers whose first_active_date both fall on or before window_start agree",
               ["us-east-older-first-date@01:38", "eu-central@01:39"],
               ["us-east-older-first-date@01:38", "eu-central@01:39"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US], "rejected_observers": {},
                "validators_without_quorum": [], "agreement": agree([OBS_EU, OBS_US])}),
        vector("two counted observers that differ on recovery_floor_date form no row for that validator",
               ["us-east-later-floor@01:38", "eu-central@01:39"],
               ["us-east-later-floor@01:38", "eu-central@01:39"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US], "rejected_observers": {},
                "validators_without_quorum": ["validator-2"],
                "agreement": agree([OBS_EU, OBS_US], validator_2=[])}),
        vector("three counted observers, one with another first_active_date: the middle row, as before",
               ["us-east-older-first-date@01:38", "eu-central@01:39", "ap-northeast@01:40"],
               ["us-east-older-first-date@01:38", "eu-central@01:39", "ap-northeast@01:40"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": all_three, "rejected_observers": {},
                "validators_without_quorum": [], "agreement": agree(all_three)}),
        vector("a stale third leaves two whose first_active_date both fall on or before window_start: they agree",
               ["us-east-older-first-date@02:20", "eu-central@02:20", "ap-northeast@01:40"],
               ["us-east-older-first-date@02:20", "eu-central@02:20", "ap-northeast@01:40"], "2026-11-27T02:45:00Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US],
                "rejected_observers": {OBS_AP: "stale"}, "validators_without_quorum": [],
                "agreement": agree([OBS_EU, OBS_US])}),
        vector("two counted observers that differ on first_active_date after window_start form no row for that validator",
               ["us-east-later-first-date@01:38", "eu-central@01:39"],
               ["us-east-later-first-date@01:38", "eu-central@01:39"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US], "rejected_observers": {},
                "validators_without_quorum": ["validator-1"],
                "agreement": agree([OBS_EU, OBS_US], validator_1=[])}),
        vector("a stale third leaves two that differ on first_active_date after window_start: no row for that validator",
               ["us-east-later-first-date@02:20", "eu-central@02:20", "ap-northeast@01:40"],
               ["us-east-later-first-date@02:20", "eu-central@02:20", "ap-northeast@01:40"], "2026-11-27T02:45:00Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US],
                "rejected_observers": {OBS_AP: "stale"}, "validators_without_quorum": ["validator-1"],
                "agreement": agree([OBS_EU, OBS_US], validator_1=[])}),
        vector("two counted observers with first_active_date on window_start vs one day after form no row for that validator",
               ["us-east-boundary-first-date@01:38", "eu-central@01:39"],
               ["us-east-boundary-first-date@01:38", "eu-central@01:39"], "2026-11-27T01:40:40Z",
               {"outcome": "accepted", "verified_observers": [OBS_EU, OBS_US], "rejected_observers": {},
                "validators_without_quorum": ["validator-4"],
                "agreement": agree([OBS_EU, OBS_US], validator_4=[])}),
    ]
    # Pin the bytes as well as the outcome, so two readers cannot each pass
    # with different rows: the served array each test rebuilds, and for a read
    # feed the source observer of each row and the rows acted on, byte for byte.
    # These are computed here by the reference reader and frozen in the file.
    pool_atts = {name: overlay_attestation(feed, entry) for name, entry in attestations.items()}
    keyset = build_fixture()[1]
    schema = Draft202012Validator(json.loads(SCHEMA_PATH.read_text(encoding="utf-8")))
    window_start = parse_utc(feed["window_spec"]["window_start"]).date()
    for v in vectors:
        served, _ = reconcile([pool_atts[n] for n in v["served_from"]], window_start=window_start)
        v["served_sha256"] = hashlib.sha256(canonical_json_bytes(served)).hexdigest()
        if v["expect"]["outcome"] == "refused":
            continue
        bundle = copy.deepcopy(feed)
        bundle["observer_attestations"] = [pool_atts[n] for n in v["attestations"]]
        bundle["validators"] = served
        result = verify_feed(bundle, schema=schema, keyset=keyset, now_utc=parse_utc(v["now"]),
                             last_accepted=v["last_accepted"])
        v["expect"]["sources"] = {r["validator_id"]: r["source_observer_id"] for r in result["validators"]}
        v["expect"]["rows_sha256"] = hashlib.sha256(canonical_json_bytes(result["validators"])).hexdigest()
    return {
        "schema": "postfiat-validator-uptime-v1.freshness-vectors",
        "about": "Spec section 4: two fresh observers that agree are enough; a stale observer is ignored. "
                 "Built by scripts/test-validator-uptime-schema.py --write-fixture from the fixture feed and keyset.",
        "fixture": "postfiat-validator-uptime-v1.fixture.json",
        "keyset": "postfiat-observer-keyset-v1.fixture.json",
        "attestations": attestations,
        "vectors": vectors,
    }


def vector_keyset(keyset: dict[str, Any], vector: dict[str, Any]) -> dict[str, Any]:
    """The pinned keyset of a vector: the fixture keyset with the vector's changes."""
    out = copy.deepcopy(keyset)
    if "keyset_threshold" in vector:
        out["threshold"] = vector["keyset_threshold"]
    for change in vector.get("keyset_changes", []):
        *parents, last = change["path"]
        target = out
        for key in parents:
            target = target[key]
        if change.get("remove"):
            del target[last]
        elif change.get("uppercase"):
            target[last] = target[last].upper()
        else:
            target[last] = change["set"]
    return out


def vector_feed(feed: dict[str, Any], vectors: dict[str, Any], vector: dict[str, Any]) -> dict[str, Any]:
    pool = vectors["attestations"]
    window_start = parse_utc(feed["window_spec"]["window_start"]).date()
    out = copy.deepcopy(feed)
    out["generated_at"] = vector.get("generated_at", vector["now"])
    out["observer_attestations"] = [overlay_attestation(feed, pool[name]) for name in vector["attestations"]]
    out["validators"], _ = reconcile(
        [overlay_attestation(feed, pool[name]) for name in vector["served_from"]],
        window_start=window_start,
    )
    return out


def run_vector_tests(schema: Draft202012Validator, feed: dict[str, Any], keyset: dict[str, Any],
                     vectors: dict[str, Any]) -> int:
    for vector in vectors["vectors"]:
        name, expect = vector["name"], vector["expect"]
        bundle = vector_feed(feed, vectors, vector)
        served = hashlib.sha256(canonical_json_bytes(bundle["validators"])).hexdigest()
        assert served == vector["served_sha256"], f"{name}: served bytes {served}"
        pinned = vector_keyset(keyset, vector)
        run = lambda: verify_feed(bundle, schema=schema, keyset=pinned, now_utc=parse_utc(vector["now"]),  # noqa: E731
                                  last_accepted=vector["last_accepted"])
        if expect["outcome"] == "refused":
            try:
                run()
            except FeedRejected as exc:
                assert expect["reason"] in str(exc), f"{name}: {exc}"
                print(f"  vector ok: {name}: refused: {exc}")
                continue
            raise AssertionError(f"expected the feed to be refused: {name}")
        result = run()
        outcome = "indeterminate" if result["indeterminate"] else "accepted"
        got = {
            "outcome": outcome,
            "verified_observers": result["verified_observers"],
            "rejected_observers": result["rejected_observers"],
            "validators_without_quorum": result["validators_without_quorum"],
            "agreement": {row["validator_id"]: row["agreeing_observer_ids"] for row in result["validators"]},
            "sources": {row["validator_id"]: row["source_observer_id"] for row in result["validators"]},
            "rows_sha256": hashlib.sha256(canonical_json_bytes(result["validators"])).hexdigest(),
        }
        assert got == expect, f"{name}: {got} != {expect}"
        if outcome == "indeterminate":
            assert not result["allow_new_bindings"] and not result["allow_credit_grants"]
            assert result["revoke_existing_access"] is False and result["validators"] == []
        # Nothing the consumer acts on comes from a dropped observer.
        assert all(row["source_observer_id"] in result["verified_observers"] for row in result["validators"]), name
        print(f"  vector ok: {name}: {outcome} verified={len(result['verified_observers'])} "
              f"rows={len(result['validators'])}")
    return len(vectors["vectors"])


def run_lifecycle_tests() -> int:
    end = dt.date(2026, 11, 27)
    start = end - EVALUATION_HORIZON_DAYS * DAY
    key = "ab" * 1952

    def days(first: dt.date, until: dt.date, signed: Any, idle: Any = lambda day: False) -> list[dict[str, Any]]:
        out, day, height = [], max(first, until - EVALUATION_HORIZON_DAYS * DAY), 0
        while day < until:
            committed = 0 if idle(day) else 100
            out.append(
                {
                    "date": day.isoformat(),
                    "complete": True,
                    "from_height": height + 1 if committed else None,
                    "to_height": height + committed if committed else None,
                    "committed_blocks": committed,
                    "signed_blocks": signed(day) if committed else 0,
                    "participation_bps": signed(day) * 100 if committed else None,
                }
            )
            height += committed
            day += DAY
        return out

    def step(previous: Any, registry_active: bool, day_list: list[dict[str, Any]], today: dt.date = end, at: Any = None) -> dict[str, Any]:
        row = next_row(
            previous,
            validator_id="v",
            ml_dsa_public_key=key,
            registry_active=registry_active,
            days=day_list,
            window_end=today,
            observed_at=at or midnight(today) + dt.timedelta(hours=1),
        )
        check_row(row, today - EVALUATION_HORIZON_DAYS * DAY, today)
        return row

    checks = 0
    # 1. Pending stays pending until ratified.
    row = step(None, False, [])
    assert row["access_state"] == "pending" and not row["finance_hub_access"]
    checks += 1
    # 2. Ratified: active at once, with access and credit, before any day is observed.
    row = step(row, True, [])
    assert (row["access_state"], row["access_state_reason"]) == ("active", "day0_ramp_in")
    assert row["first_active_date"] == "2026-11-27" and row["reward_eligible"] and row["finance_hub_access"]
    checks += 1
    # 3. Ramp-in falls into grace when the observed days are below 95%.
    ramp = {**row, "first_active_date": "2026-11-22"}
    row = step(ramp, True, days(dt.date(2026, 11, 22), end, lambda day: 94))
    assert (row["access_state"], row["access_state_reason"]) == ("lapsed", "below_liveness_threshold")
    assert row["grace_started_at"] == "2026-11-27T00:00:00Z" and row["grace_expires_at"] == "2026-12-11T00:00:00Z"
    assert row["finance_hub_access"] and row["research_api_keys_active"] and not row["reward_eligible"]
    checks += 1
    # 4. Steady state at the exact boundary: 25 observed days at 95%.
    steady = derive_row(
        validator_id="v", ml_dsa_public_key=key, registry_active=True, access_state="active",
        first_active_date="2026-01-01", grace_started_at=None, recovery_floor_date=None, days=[], window_end=end,
    )
    five_idle = lambda day: day < start + 5 * DAY  # noqa: E731
    row = step(steady, True, days(start, end, lambda day: 95, five_idle))
    assert (row["access_state_reason"], row["observed_days"], row["reward_eligible"]) == ("healthy_liveness", 25, True)
    checks += 1
    # 5. A quiet chain (24 days with blocks) holds the credit and keeps the access. Nobody is punished for it.
    six_idle = lambda day: day < start + 6 * DAY  # noqa: E731
    row = step(steady, True, days(start, end, lambda day: 100, six_idle))
    assert (row["access_state"], row["access_state_reason"]) == ("active", "insufficient_observed_days")
    assert row["finance_hub_access"] and not row["reward_eligible"]
    checks += 1
    # 6. A chain with no blocks at all leaves everyone as they were.
    row = step(steady, True, days(start, end, lambda day: 0, lambda day: True))
    assert row["access_state"] == "active" and row["observed_days"] == 0 and row["liveness_met"]
    checks += 1
    # 7. Steady state below 95% enters grace.
    outage = lambda day: 0 if day >= end - 6 * DAY else 100  # noqa: E731
    lapsed = step(steady, True, days(start, end, outage))
    assert lapsed["access_state"] == "lapsed" and lapsed["mean_daily_participation_bps"] == 8000
    checks += 1
    # 8. Removal from the registry enters grace too.
    row = step(steady, False, days(start, end, lambda day: 100))
    assert (row["access_state"], row["access_state_reason"]) == ("lapsed", "removed_from_registry")
    checks += 1
    # 9. Two passing days are not a recovery.
    def after(n: int) -> tuple[dt.date, list[dict[str, Any]]]:
        today = end + n * DAY
        return today, days(start, today, lambda day: 0 if end - 6 * DAY <= day < end else 100)

    today, day_list = after(2)
    row = step(lapsed, True, day_list, today)
    assert row["access_state"] == "lapsed" and row["consecutive_passing_days"] == 2
    checks += 1
    # 10. Three passing days recover at once, though the 30-day mean is still below 95%.
    today, day_list = after(3)
    recovered = step(row, True, day_list, today)
    assert (recovered["access_state"], recovered["access_state_reason"]) == ("active", "recovered_3day_streak")
    assert recovered["recovery_floor_date"] == "2026-11-27" and recovered["reward_eligible"]
    assert recovered["mean_daily_participation_bps"] == 10000 and recovered["observed_days"] == 3
    checks += 1
    # 11. The recovered validator stays active through the next days, and the floor ends after 30 days.
    today, day_list = after(10)
    row = step(recovered, True, day_list, today)
    assert row["access_state"] == "active" and row["recovery_floor_date"] == "2026-11-27"
    today = dt.date(2026, 12, 27)
    row = step(row, True, days(today - EVALUATION_HORIZON_DAYS * DAY, today, lambda day: 100), today)
    assert (row["recovery_floor_date"], row["access_state_reason"]) == (None, "healthy_liveness")
    checks += 1
    # 12. Grace runs out by the clock: one second before, still lapsed; at the instant, revoked.
    today, day_list = end + 14 * DAY, days(end - 16 * DAY, end + 14 * DAY, lambda day: 0)
    at_edge = parse_utc(lapsed["grace_expires_at"])
    row = step(lapsed, True, days(end - 17 * DAY, end + 13 * DAY, lambda day: 0), end + 13 * DAY, at_edge - dt.timedelta(seconds=1))
    assert row["access_state"] == "lapsed"
    revoked = step(row, True, day_list, today, at_edge)
    assert (revoked["access_state"], revoked["access_state_reason"]) == ("revoked", "grace_expired")
    assert not revoked["finance_hub_access"] and not revoked["research_api_keys_active"]
    assert not revoked["reward_eligible"] and revoked["removal_proposal_eligible"]
    checks += 1
    # 13. Revoked and already out of the registry: nothing left to propose.
    row = step(revoked, False, day_list, today)
    assert row["access_state_reason"] == "removed_from_registry" and not row["removal_proposal_eligible"]
    checks += 1
    # 14. A revoked validator comes back with three passing days.
    today = end + 20 * DAY
    row = step(revoked, True, days(today - EVALUATION_HORIZON_DAYS * DAY, today, lambda day: 100 if day >= today - 3 * DAY else 0), today)
    assert (row["access_state"], row["access_state_reason"]) == ("active", "recovered_3day_streak")
    checks += 1
    # 15. An idle chain during grace does not stop the clock and does not count as recovery.
    row = step(lapsed, True, days(end - 17 * DAY, end + 13 * DAY, lambda day: 0, lambda day: day >= end), end + 13 * DAY)
    assert row["access_state"] == "lapsed"
    checks += 1
    # 16. Too few days to judge. A validator long past its ramp-in whose
    # observer saw only three days, all bad, keeps its access and earns no
    # credit; it does not start grace on three days.
    old = {"ml_dsa_public_key": key, "access_state": "active", "first_active_date": (end - 200 * DAY).isoformat(),
           "grace_started_at": None, "recovery_floor_date": None}
    sparse = days(start, end, lambda day: 50, lambda day: day < end - 3 * DAY)
    row = step(old, True, sparse)
    assert (row["access_state"], row["access_state_reason"], row["observed_days"]) == ("active", "insufficient_observed_days", 3)
    assert row["liveness_met"] and row["finance_hub_access"] and not row["reward_eligible"]
    # With 25 observed days the same score is judged, and grace starts.
    row = step(old, True, days(start, end, lambda day: 50, lambda day: day < end - 25 * DAY))
    assert (row["access_state"], row["observed_days"]) == ("lapsed", 25)
    # Inside the ramp-in every day counts from the first: three bad days start grace.
    young = {**old, "first_active_date": (end - 3 * DAY).isoformat()}
    row = step(young, True, days(end - 3 * DAY, end, lambda day: 50))
    assert row["access_state"] == "lapsed"
    checks += 1
    # 17. Day 0 of the ramp-in: access and the credit from the day of ratification, before any day is observed.
    row = step(None, True, [])
    assert (row["access_state_reason"], row["observed_days"], row["reward_eligible"]) == ("day0_ramp_in", 0, True)
    checks += 1
    return checks


def main() -> int:
    feed_schema_json = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
    keyset_schema_json = json.loads(KEYSET_SCHEMA_PATH.read_text(encoding="utf-8"))
    Draft202012Validator.check_schema(feed_schema_json)
    Draft202012Validator.check_schema(keyset_schema_json)
    schema = Draft202012Validator(feed_schema_json)

    feed, keyset = build_fixture()
    if "--write-fixture" in sys.argv[1:]:
        FIXTURE_PATH.write_text(dump_fixture(feed), encoding="utf-8")
        KEYSET_FIXTURE_PATH.write_text(dump_fixture(keyset), encoding="utf-8")
        VECTORS_PATH.write_text(dump_fixture(build_vectors(feed)), encoding="utf-8")
        METRIC_V2_FIXTURE_PATH.write_text(dump_fixture(build_metric_v2_fixture(feed)), encoding="utf-8")
        print(f"wrote {FIXTURE_PATH.relative_to(ROOT)}, {KEYSET_FIXTURE_PATH.relative_to(ROOT)}, "
              f"{VECTORS_PATH.relative_to(ROOT)} and {METRIC_V2_FIXTURE_PATH.relative_to(ROOT)}")
        return 0
    if FIXTURE_PATH.read_text(encoding="utf-8") != dump_fixture(feed):
        raise AssertionError("the committed feed fixture is not the one this script builds; run --write-fixture")
    if KEYSET_FIXTURE_PATH.read_text(encoding="utf-8") != dump_fixture(keyset):
        raise AssertionError("the committed keyset fixture is not the one this script builds; run --write-fixture")
    vectors = build_vectors(feed)
    if VECTORS_PATH.read_text(encoding="utf-8") != dump_fixture(vectors):
        raise AssertionError("the committed freshness vectors are not the ones this script builds; run --write-fixture")
    Draft202012Validator(keyset_schema_json).validate(keyset)
    metric_v2 = build_metric_v2_fixture(feed)
    if METRIC_V2_FIXTURE_PATH.read_text(encoding="utf-8") != dump_fixture(metric_v2):
        raise AssertionError("the committed metric v2 fixture is not the one this script builds; run --write-fixture")
    v1_with_on_time = copy.deepcopy(feed)
    att = v1_with_on_time["observer_attestations"][0]
    att["validator_claims"][0]["days"][0]["on_time_blocks"] = 0
    sign_attestation(v1_with_on_time, att, att["observer_id"])
    v1_with_on_time["validators"], _ = reconcile(v1_with_on_time["observer_attestations"][1:])
    rejected = verify_feed(v1_with_on_time, schema=schema, keyset=keyset,
                           now_utc=parse_utc(feed["generated_at"]) + dt.timedelta(seconds=30))["rejected_observers"]
    assert "on none under v1" in rejected.get(att["observer_id"], ""), rejected

    feed_cases = run_feed_tests(schema, feed, keyset)
    metric_v2_cases = run_metric_v2_tests(schema, metric_v2, keyset) + 1
    vector_cases = run_vector_tests(schema, feed, keyset, vectors)
    lifecycle_checks = run_lifecycle_tests()
    print(
        f"validator_uptime_schema=ok fixture_validators={len(feed['validators'])} "
        f"observers={len(feed['observer_attestations'])} signatures=verified "
        f"feed_cases={feed_cases} freshness_vectors={vector_cases} metric_v2_cases={metric_v2_cases} "
        f"lifecycle_checks={lifecycle_checks}"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (AssertionError, ValueError, jsonschema.ValidationError, jsonschema.SchemaError) as exc:
        print(f"validator_uptime_schema=FAILED: {exc}", file=sys.stderr)
        raise SystemExit(1)
