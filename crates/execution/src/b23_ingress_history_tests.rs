use super::*;
use postfiat_types::NAV_SP1_PROOF_ENCODING_GROTH16;

// History reading for Ethereum ingress deposits made before the anchored
// beacon route: block 319 of postfiat-wan-devnet-2 carries an accepted deposit
// whose proof commits the 26-field public values.

const H319_FIXTURE: &str =
    include_str!("../tests/fixtures/ethereum_ingress_h319_legacy_deposit.json");
/// Verifying key of the pre-anchor Ethereum-finality guest that proved block 319.
const H319_PROGRAM_VKEY: &str =
    "0x00a9f8f037da18dd1aa5a7b0f478df0c7c9fae411ee62b339baf48dc2505076e";

struct H319Deposit {
    evidence: VaultBridgeDepositEvidence,
    evidence_root: String,
    policy_hash: String,
    source_proof_hash: String,
    source_public_values_hash: String,
    proof: Vec<u8>,
    public_values: Vec<u8>,
}

fn decode_hex(text: &str) -> Result<Vec<u8>, std::num::ParseIntError> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16))
        .collect()
}

fn h319_deposit() -> H319Deposit {
    let fixture: serde_json::Value = serde_json::from_str(H319_FIXTURE).expect("fixture");
    let text = |key: &str| fixture[key].as_str().expect(key).to_string();
    H319Deposit {
        evidence: serde_json::from_value(fixture["evidence"].clone()).expect("evidence"),
        evidence_root: text("evidence_root"),
        policy_hash: text("policy_hash"),
        source_proof_hash: text("source_proof_hash"),
        source_public_values_hash: text("source_public_values_hash"),
        proof: decode_hex(&text("source_proof_hex")).expect("proof hex"),
        public_values: decode_hex(&text("source_public_values_hex")).expect("values hex"),
    }
}

fn h319_profile(deposit: &H319Deposit, manifest_hash: &str) -> NavProofProfile {
    NavProofProfile::new(
        "operator",
        NAV_PROFILE_VERIFIER_SP1_GROTH16,
        format!("vault_bridge:{}", deposit.evidence.source_domain()),
        7_200,
        1,
        7_200,
        7_200,
        0,
        0,
        0,
        manifest_hash,
        H319_PROGRAM_VKEY,
        NAV_SP1_PROOF_ENCODING_GROTH16,
        DEFAULT_MAX_NAV_SP1_PROOF_BYTES,
        DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES,
    )
    .expect("SP1 profile")
    .with_vault_bridge_route_policy_hash(deposit.policy_hash.clone())
    .expect("route-bound profile")
}

fn h319_anchor(policy_hash: &str) -> postfiat_types::PfUsdcBeaconFinalityStateV1 {
    postfiat_types::PfUsdcBeaconFinalityStateV1 {
        schema: postfiat_types::PFUSDC_BEACON_FINALITY_STATE_SCHEMA_V1.to_string(),
        route_profile_hash: policy_hash.to_string(),
        route_epoch: 11,
        source_chain_id: 1,
        vault_address: "0x8583409ddbac984ec195dfa06a21103d92403c1e".to_string(),
        token_address: "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48".to_string(),
        route_binding: "11".repeat(32),
        finalized_beacon_root: "22".repeat(32),
        finalized_slot: 1,
        current_sync_committee_root: "33".repeat(32),
    }
}

#[test]
fn ethereum_ingress_rejects_h319_legacy_proof_with_or_without_beacon_anchor() {
    let deposit = h319_deposit();
    let legacy = postfiat_types::PfUsdcEthereumIngressPublicValuesLegacyV1::from_canonical_bytes(
        &deposit.public_values,
    )
    .expect("the historical fixture is a valid 26-field journal");
    let profile = h319_profile(&deposit, &legacy.manifest_hash);
    verify_bounded_sp1_groth16(
        &profile,
        NAV_PROFILE_VERIFIER_SP1_GROTH16,
        &deposit.proof,
        &deposit.public_values,
    )
    .expect("the old proof itself verifies");
    let mut ledger = LedgerState::new(Vec::new());
    let asset = AssetDefinition::new("postfiat-wan-devnet-2", "operator", "PFUSDC", 1, 6).unwrap();
    let asset_id = asset.asset_id.clone();
    ledger.asset_definitions.push(asset);
    ledger.nav_assets.push(
        NavTrackedAsset::new(
            asset_id.clone(),
            "operator",
            "operator",
            &profile.profile_id,
            "usd_1e6",
            "operator",
        )
        .unwrap(),
    );
    ledger.nav_proof_profiles.push(profile);
    let mut anchor = h319_anchor(&deposit.policy_hash);
    anchor.route_binding = deposit.evidence.route_binding.clone();
    let operation = VaultBridgeDepositProposeOperation {
        proposer: "proposer".into(),
        asset_id,
        evidence: deposit.evidence,
        evidence_root: deposit.evidence_root,
        policy_hash: deposit.policy_hash,
        source_proof_kind: SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1.into(),
        source_proof_hash: deposit.source_proof_hash,
        source_public_values_hash: deposit.source_public_values_hash,
        source_proof_bytes: deposit.proof,
        source_public_values: deposit.public_values,
        expires_at_height: 1_000,
    };
    let mut wrong_profile = anchor.clone();
    wrong_profile.route_profile_hash = "ab".repeat(48);
    let mut wrong_binding = anchor.clone();
    wrong_binding.route_binding = "cd".repeat(32);
    for (state, expected) in [
        (None, "pfusdc_beacon_finality_state_missing"),
        (Some(wrong_profile), "pfusdc_beacon_finality_state_missing"),
        (Some(wrong_binding), "pfusdc_beacon_finality_state_missing"),
        (
            Some(anchor.clone()),
            "ethereum_ingress_anchored_public_values_required",
        ),
    ] {
        let mut trial = ledger.clone();
        if let Some(state) = state {
            trial.beacon_finality_states.push(state);
        }
        let before = trial.beacon_finality_states.clone();
        let error = apply_vault_bridge_deposit_propose_with_genesis(
            &Genesis::new("postfiat-wan-devnet-2"),
            &mut trial,
            &operation,
            319,
            AssetExecutionCompatibility::strict(),
        )
        .expect_err("an old proof cannot authenticate a starting sync committee");
        assert_eq!(error.0, expected, "{error:?}");
        assert!(trial.vault_bridge_deposits.is_empty());
        assert_eq!(trial.beacon_finality_states, before);
    }

    let pending = VaultBridgeDepositRecord::new_with_source_nullifier(
        operation.asset_id.clone(),
        operation.evidence_root.clone(),
        operation.evidence.clone(),
        operation.policy_hash.clone(),
        operation.source_proof_kind.clone(),
        operation.source_proof_hash.clone(),
        operation.source_public_values_hash.clone(),
        legacy.deposit_nullifier,
        operation.proposer.clone(),
        319,
        operation.expires_at_height,
    )
    .unwrap();
    let mut unanchored = ledger.clone();
    unanchored.vault_bridge_deposits.push(pending.clone());
    let error = apply_vault_bridge_deposit_finalize(
        &mut unanchored,
        &VaultBridgeDepositFinalizeOperation {
            finalizer: "finalizer".into(),
            asset_id: operation.asset_id.clone(),
            evidence_root: operation.evidence_root.clone(),
        },
        321,
    )
    .expect_err("an unanchored pending record cannot finalize");
    assert_eq!(error.0, "pfusdc_beacon_finality_state_missing");
    assert_eq!(unanchored.vault_bridge_deposits[0], pending);

    ledger.beacon_finality_states.push(anchor);
    let mut corrupted = operation;
    corrupted.source_proof_bytes[0] ^= 1;
    corrupted.source_proof_hash =
        postfiat_types::pfusdc_ingress_proof_hash_v1(&corrupted.source_proof_bytes);
    let error = apply_vault_bridge_deposit_propose_with_genesis(
        &Genesis::new("postfiat-wan-devnet-2"),
        &mut ledger,
        &corrupted,
        319,
        AssetExecutionCompatibility::strict(),
    )
    .expect_err("matching digests still require Groth16 verification");
    assert_eq!(error.0, "sp1_proof_invalid");
    assert!(ledger.vault_bridge_deposits.is_empty());
}
