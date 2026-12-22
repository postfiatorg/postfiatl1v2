#!/usr/bin/env python3
"""Join Rust wire names to reviewed policy and evidence. Offline, standard library only."""
import argparse
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = ROOT / "docs/specs/chain-governance-v1.md"
POLICY = Path(__file__).with_suffix(".tsv")
START = "<!-- governance:start -->"
END = "<!-- governance:end -->"
# These move value or submit data under existing policy. Classify new variants explicitly.
DATA = set("""
RootPayment FundProtection IssuedPayment IssuedPaymentV2 AssetBurn YoloTargetSubmitV1
NavReserveSubmit NavReserveChallenge NavEpochFinalize MarketOpsFinalize FxFixReservationCreateV1
FxFixReservationReleaseV1 NavMintAtNav NavRedeemAtNav NavRedeemSettle NavReserveAttest
VaultBridgeDepositPropose VaultBridgeDepositChallenge VaultBridgeDepositAttest
VaultBridgeDepositFinalize SolanaBridgeProof VaultBridgeDepositClaim VaultBridgeReceiptSubmit
VaultBridgeReceiptCount VaultBridgeMintFromReceipts VaultBridgeBurnToRedeem VaultBridgeRedeemSettle
VaultBridgeNavSubscriptionAllocate PftlUniswapPrimarySubscribe PftlUniswapOrderReserve
PftlUniswapOrderRelease PftlUniswapPrimarySubscribeV2 PftlUniswapRedemptionFund
PftlUniswapPrimaryRedeem PftlUniswapExportDebit PftlUniswapDestinationConsume
PftlUniswapRefundSource PftlUniswapReturnImport ExternalLaneReleaseV1 ExternalLaneExportV1
BridgeHoldClaim BridgeHoldReturn ArcHeaderSync ArcDepositCancel
""".split())
SPECIAL = set("""
SOLANA_ACTIVATION_HEIGHT DEX_GRID_PREFIX BRIDGE_QUORUM_V2_PREFIX
PQ_REHEARSAL_V1 PQ_REHEARSAL_FEE_PREFIX PQ_FEE_WITHDRAW_PREFIX PQ_EXIT_FREEZE_UNTIL_V1
FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1 FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1
GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1 COBALT_AUTHORITY_TRANSITION_ACTIVATE
COBALT_AUTHORITY_TRANSITION_ROLLBACK
""".split())


def members(source, kind, name):
    # Fail closed on layout changes rather than returning an empty set.
    block = re.search(rf"pub {kind} {name}\s*\{{(.*?)^\}}", source, re.M | re.S)
    if not block:
        raise ValueError(f"cannot locate {name}")
    pattern = (r"\bpub\s+(\w+)\s*:" if kind == "struct" else
               r"^    ([A-Z]\w*)\s*(?=[({,])")
    result = set(re.findall(pattern, block[1], re.M))
    if not result:
        raise ValueError(f"cannot read {name}")
    return result


def discover(root=ROOT):
    types = root / "crates/types/src"
    cobalt = root / "crates/consensus_cobalt/src"
    rules = (cobalt / "internal_validation.rs").read_text()
    validation = rules.split("fn validate_domain_amendment_kind(", 1)[1].split(
        "fn validate_amendment_value(", 1)[0]
    if "fn validate_amendment_value(" not in rules or "match kind {" not in validation:
        raise ValueError("review amendment dispatcher layout")
    plain = set(re.findall(r"\b(?:GOVERNANCE_KIND_\w+|PQ_REHEARSAL_V1|SOLANA_ACTIVATION_HEIGHT)\b",
                           validation.split("match kind {")[-1]))
    selectors = set(re.findall(r"\b[A-Z][A-Z0-9_]+\b", validation))
    found = {}

    def add(key, file, unit="–"):
        if key in found:
            raise ValueError(f"duplicate action {key}")
        found[key] = (file.relative_to(root), unit)

    for file in sorted((root / "crates").glob("*/src/**/*.rs")):
        source = file.read_text()
        if "const " not in source:
            continue
        for name, value in re.findall(r'\bconst\s+(\w+)\s*:\s*&str\s*=\s*"([^"]+)"', source):
            if (name.startswith(("GOVERNANCE_KIND_", "VALIDATOR_REGISTRY_OP_"))
                    or name in SPECIAL
                    or (types in file.parents and name in selectors and not name.startswith("INVALID_"))
                    or (types in file.parents and re.search(
                        r"(?:PAUSE|HALT|ROUTE|REGISTER|POLICY).*TRANSACTION_KIND", name))
                    or re.search(r"GOVERNANCE_.*KIND_PREFIX|^COBALT_AUTHORITY_TRANSITION_(?!SCHEMA)", name)):
                if name.startswith("VALIDATOR_REGISTRY_OP_"):
                    value = "registry." + value
                if "TRANSACTION_KIND" in name:
                    # These variants are joined to the enum below by their wire names.
                    value = "tx." + value
                add(value, file, "Q" if name in plain else "–")
    for literal in re.findall(
            r'(?:kind\s*==\s*|kind\.(?:starts_with|strip_prefix)\(\s*|^\s*\|?\s*)"([a-z0-9_:]+)"',
            validation, re.M):
        if literal + ":" not in found and literal not in found:
            add(literal, cobalt / "internal_validation.rs")
    for filename, kind, name, prefix, excluded in [
        ("shielded_bridge_governance.rs", "struct", "GovernanceActionBatch", "batch.", {"batch_id"}),
        ("validator_profile/changes.rs", "enum", "Change", "profile.", set()),
        ("root_accounts/governance.rs", "struct", "GovernanceApproval", "root.",
         {"nonce", "inclusion_height", "witnesses", "roster_effective_height", "lane_control"}),
        ("root_accounts/governance.rs", "enum", "LaneControlChange", "lane.", set()),
        ("shielded_bridge_governance.rs", "enum", "BridgeAction", "", {"Transfer"}),
        ("fastswap_types.rs", "enum", "FastLaneControlActionV1", "fastlane.", set()),
        ("fastswap_types.rs", "enum", "FastAssetControlActionV1", "fastasset.", set()),
        ("fastswap_types.rs", "enum", "FastLanePrimaryOperationV1", "primary.",
         {"Deposit", "OwnedDeposit", "Redeem", "FastPayRecoveryReveal", "FastPayRecoveryDecision",
          "FastPayCompactRecoveryReveal", "FastPayCompactRecoveryDecision"}),
        ("transactions_mempool_receipts.rs", "enum", "AssetTransactionOperation", "tx.", DATA),
    ]:
        file = types / filename
        source = file.read_text()
        aliases = dict((variant, wire) for wire, variant in re.findall(
            r'#\[serde\(rename = "([^"]+)"\)\]\s+(\w+)\(', source))
        for field in sorted(members(source, kind, name) - excluded):
            wire = re.sub(r"(?<!^)(?=[A-Z])", "_", field).lower()
            if prefix in ("tx.", ""):
                wire = aliases.get(field, wire)
            if prefix == "tx." and prefix + wire in found:
                continue
            add(prefix + wire, file)
    return found


def render(found, policy):
    rows = ["| Action | Authority | Threshold | Scheme | Earliest | Cancel or reverse | Unit | Rehearsal | Testnet-1 block |",
            "|---|---|---|---|---|---|---|---|---|"]
    remaining = dict(found)
    for line in policy.splitlines():
        if not line or line.startswith("#"):
            continue
        key, who, count, scheme, when, undo, unit, drill, live = line.split("\t")
        if key not in remaining:
            raise ValueError(f"stale or duplicate policy: {key}")
        file, test = remaining.pop(key)
        if live != "–":
            live = ", ".join(f"[{int(h)}](https://postfiat-explorer-api.fly.dev/api/explorer/v1/block/{int(h)})"
                             for h in live.split(","))
        cells = [f"[`{key}`](../../{file})", who, count, scheme, when, undo,
                 test if unit == "auto" else unit, drill, live]
        if any(not c.strip() or "|" in c for c in cells):
            raise ValueError(f"incomplete policy: {key}")
        rows.append("| " + " | ".join(cells) + " |")
    if remaining:
        raise ValueError("unclassified governed actions: " + ", ".join(sorted(remaining)))
    return "\n".join(rows)


def update(doc, table):
    if doc.count(START) != 1 or doc.count(END) != 1 or doc.index(START) >= doc.index(END):
        raise ValueError("expected a single marked governance inventory")
    return doc.split(START)[0] + START + "\n\n" + table + "\n\n" + END + doc.split(END)[1]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    actions = discover()
    before = SPEC.read_text()
    after = update(before, render(actions, POLICY.read_text()))
    if args.write:
        SPEC.write_text(after)
    elif before != after:
        raise SystemExit("Stale inventory. Review chain_governance.tsv and run scripts/chain_governance.py --write")
    print(f"{len(actions)} governed rows checked")
