#!/usr/bin/env python3
"""Generate a source inventory of possible LedgerState writes (not a consensus input).

Run from any directory with tree-sitter and tree-sitter-rust installed. Follow
ledger-taking helpers from each dispatch arm, including shared fee handling.
The corrections below resolve narrowed dispatch and methods on indexed rows.
"""
import csv
from collections import defaultdict
from pathlib import Path
import re
import sys

from tree_sitter import Language, Parser
import tree_sitter_rust

ROOT = Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
PARSER = Parser(Language(tree_sitter_rust.language()))
LEDGER = (CRATES / "types/src/market_nav_asset_types.rs").read_text()
FIELDS = set(re.findall(r"pub (\w+):", LEDGER.split("pub struct LedgerState {")[1].split("\n}")[0]))
FIELD = r"(" + "|".join(sorted(FIELDS)) + r")\b"
MUT_METHOD = r"(?:iter_mut|as_mut|get_mut|push|extend|truncate|pop|remove|first_mut|last_mut|values_mut|sort\w*|clear|retain|entry|insert|swap_remove)"
FIELD_WRITE = re.compile(r"\." + FIELD + r"\s*(?:\.\s*" + MUT_METHOD + r"\s*\(|(?:\[[^\n]*?\]\s*(?:\.\w+\s*)?)?[+\-*/]?=(?!=))")
FIELD_BORROW = re.compile(r"&mut\s+[\w.]+\s*\.\s*" + FIELD)
CALL = re.compile(r"((?:\w+::)*)(\w+)\s*\(")

# Enum, dispatch function, shared collection writes of a signed transaction.
DISPATCH = {
    "AssetTransactionOperation": ("apply_asset_operation", {"accounts"}),
    "OfferTransactionOperation": ("apply_offer_operation", {"accounts"}),
    "EscrowTransactionOperation": ("apply_escrow_operation", {"accounts"}),
    "NftTransactionOperation": ("apply_nft_operation", {"accounts"}),
    "ShieldedAction": ("execute_shielded_batch_actions", set()),
    "FastLanePrimaryOperationV1": ("execute_fastlane_primary_transaction_with_compatibility", set()),
    "FastLaneControlActionV1": ("execute_fastlane_control_with_compatibility", set()),
}
funcs = defaultdict(list)
variants = {}
governance = {}


def items(node, path):
    for child in node.named_children:
        if child.type == "function_item":
            name = child.child_by_field_name("name").text.decode()
            args = child.child_by_field_name("parameters").text.decode()
            if "LedgerState" in args or (path.name == "market_nav_asset_types.rs" and "&mut self" in args):
                funcs[name].append((path, child.child_by_field_name("body")))
        elif child.type == "enum_item":
            name = child.child_by_field_name("name").text.decode()
            if name in DISPATCH or name == "BridgeAction":
                variants[name] = {}
                for v in child.child_by_field_name("body").named_children:
                    if v.type != "enum_variant":
                        continue
                    variant = v.child_by_field_name("name").text.decode()
                    attribute = v.prev_named_sibling
                    renamed = re.search(rb'rename = "([^"]+)"', attribute.text) if attribute and attribute.type == "attribute_item" else None
                    wire = renamed[1].decode() if renamed else re.sub(r"(?<!^)(?=[A-Z])", "_", variant).lower()
                    variants[name][variant] = wire
        elif child.type == "struct_item" and child.child_by_field_name("name").text == b"GovernanceActionBatch":
            governance.update(dict.fromkeys(re.findall(r"pub (\w+): Vec", child.text.decode()), set()))
        elif child.type in {"impl_item", "declaration_list"}:
            items(child, path)


def descendants(node):
    yield node
    for child in node.named_children:
        yield from descendants(child)


def writes(source, seen=None):
    if seen is None:
        seen = set()
    found = set(FIELD_WRITE.findall(source)) | set(FIELD_BORROW.findall(source))
    for qualifier, name in CALL.findall(source):
        for path, body in funcs.get(name, []):
            if qualifier and qualifier.split("::")[-2] not in {"crate", "self", "super", "postfiat_execution", path.stem}:
                continue
            if (name, path) in seen:
                continue
            seen.add((name, path))
            found.update(writes(body.text.decode(), seen))
    return found


def catalog():
    for crate in ("types", "execution", "node"):
        for path in sorted((CRATES / crate / "src").glob("*.rs")):
            if "test" not in path.name:
                items(PARSER.parse(path.read_bytes()).root_node, path)
    records = {}
    for enum, (handler, common) in DISPATCH.items():
        [(path, body)] = funcs[handler]
        arms = defaultdict(set)
        for node in descendants(body):
            if node.type != "match_arm":
                continue
            pattern = node.child_by_field_name("pattern").text.decode()
            for variant in re.findall(enum + r"::(\w+)", pattern):
                arms[variant].update(writes(node.child_by_field_name("value").text.decode()) | common)
        if set(arms) != set(variants[enum]):
            raise ValueError(f"dispatch does not cover {enum}")
        for variant, fields in arms.items():
            kind = variants[enum][variant]
            if enum.startswith("FastLane"):
                kind = ("fastlane.control." if enum.startswith("FastLaneControl") else "fastlane.") + kind
            records[kind] = (fields, path.relative_to(ROOT).as_posix() + "#" + handler)

    # apply_{release,export} mutates the indexed ExternalLaneState receiver.
    for kind in ("external_lane_release_v1", "external_lane_export_v1"):
        records[kind][0].add("external_lanes")
    # These entry points constrain the signed inner asset operation to AssetBurn.
    for kind in ("asset_orchard_ingress_v1", "asset_orchard_ingress_v2"):
        records[kind] = (records["asset_burn"][0].copy(), records[kind][1])
    for kind, function in {
        "transparent_transfer": "execute_transfer_with_compatibility",
        "payment_v2": "execute_payment_v2_with_compatibility",
        "atomic_swap": "execute_atomic_swap_transaction_with_compatibility",
        "fastpay.pre_state.transfer": "apply_owned_transfer_certificate_v3_with_fee_v1",
        "fastpay.pre_state.unwrap": "apply_owned_unwrap_certificate_v3_with_fee_v1",
        "block.nft_activation": "migrate_nfts_to_keyed_state_if_needed",
    }.items():
        [(path, _)] = funcs[function]
        records[kind] = (writes(function + "("), path.relative_to(ROOT).as_posix() + "#" + function)

    node = "crates/node/src/execution_actions.rs#"
    for kind in variants["BridgeAction"].values():
        records[kind] = (set(), node + "execute_bridge_batch")
    records["heartbeat"] = (set(), node + "execute_transparent_batch_with_orchard")
    # An ordinary amendment updates GovernanceState. Two existing amendment
    # families can also mutate the ledger. Route activation installs finality state.
    special = {
        "amendments": writes("apply_decision(") | writes("withdraw_fees("),
        "fastswap_bootstraps": writes("execute_fastswap_governance_bootstrap("),
        "fastpay_recovery_bootstraps": writes("execute_fastpay_recovery_governance_update_with_rules_v1("),
        "vault_bridge_route_profile_activations": {
            "fast_ingress_campaigns", "solana_route", "additional_solana_routes",
            "ethereum_arbitrum_finality_states", "arc_finality_states", "beacon_finality_states",
        },
        "validator_registry_updates": set(), "cobalt_authority_transitions": set(),
        "governance_agent_dry_runs": set(), "storage_commitment_activations": set(),
        "storage_commitment_cancellations": set(),
    }
    if set(governance) != set(special):
        raise ValueError("unclassified governance batch member")
    for kind, fields in special.items():
        records["governance." + kind] = (fields, node + "execute_governance_batch_with_replay")

    for fields, _ in records.values():
        for owner in ("fastpay_version_fences", "fastpay_recovery_reveals"):
            if owner in fields:
                fields.add(owner + ".certificate")
    return records


if __name__ == "__main__":
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("kind", "possible_write_fields", "dispatch"))
    for kind, (fields, source) in sorted(catalog().items()):
        writer.writerow((kind, "|".join(sorted(fields)), source))
