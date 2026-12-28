use super::*;
use postfiat_privacy_orchard::{
    build_asset_orchard_wallet_note, encrypted_output_hash, swap_binding_hash, AssetOrchardActionPublicFields,
    AssetOrchardBoundedBytes, AssetOrchardFieldElement, AssetOrchardPricingClaim,
    AssetOrchardPricingPublicFields, AssetOrchardPrivateEgressAction, AssetOrchardProofBytes,
    AssetOrchardSpendAuthSignature, AssetOrchardSwapAction, AssetOrchardSwapBindingHash, RandomizedVerificationKeyFields, ASSET_ORCHARD_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_ACTION_VERSION_V1, ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY, ASSET_ORCHARD_CIRCUIT_ID_V5,
    ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES, ASSET_ORCHARD_POOL_ID_V1,
    ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    ASSET_ORCHARD_PROOF_SYSTEM_ID_V1,
};

fn cutover_swap_action(genesis: &Genesis, circuit_id: &str) -> AssetOrchardSwapAction {
    cutover_swap_fixture(genesis, circuit_id, false)
}

fn cutover_swap_fixture(
    genesis: &Genesis,
    circuit_id: &str,
    signed: bool,
) -> AssetOrchardSwapAction {
    let genesis_bytes =
        asset_orchard_domain_genesis_hash(&genesis_hash(genesis)).expect("genesis hash");
    let pool_domain = AssetOrchardSwapAction::expected_pool_domain(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
    )
    .expect("pool domain");
    let note0 = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        "a651",
        10,
        &"11".repeat(32),
    )
    .expect("note0");
    let note1 = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        "pfUSDC",
        18,
        &"22".repeat(32),
    )
    .expect("note1");
    let anchor = asset_orchard_test_field(b"cutover-swap-anchor");
    let nullifiers = [
        asset_orchard_test_field(b"cutover-swap-nf-0"),
        asset_orchard_test_field(b"cutover-swap-nf-1"),
    ];
    let output_commitments = vec![
        asset_orchard_test_field(b"cutover-swap-out-0"),
        asset_orchard_test_field(b"cutover-swap-out-1"),
    ];
    use orchard::primitives::redpallas::{SigningKey, SpendAuth, VerificationKey};
    let keys = [7u8, 11].map(|seed| SigningKey::<SpendAuth>::try_from([seed; 32]).unwrap());
    let rks = if signed {
        keys.each_ref().map(|k| {
            let bytes: [u8; 32] = (&VerificationKey::from(k)).into();
            AssetOrchardPoint::parse_hex(bytes_to_hex(&bytes)).unwrap()
        })
    } else {
        [note0.note.pk_d.clone(), note1.note.pk_d.clone()]
    };
    let encrypted_outputs = vec![
        AssetOrchardBoundedBytes::from_bytes(b"eo0", ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES)
            .expect("eo0"),
        AssetOrchardBoundedBytes::from_bytes(b"eo1", ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES)
            .expect("eo1"),
    ];
    let (accounting_inputs, accounting_outputs) =
        asset_orchard_conserving_accounting(&output_commitments);
    let base_tag = AssetTag::derive("a651").expect("base tag");
    let quote_tag = AssetTag::derive("pfUSDC").expect("quote tag");
    let pricing_claim = AssetOrchardPricingClaim {
        nav_epoch: 59,
        reserve_packet_hash: "ab".repeat(48),
        ratio_numerator: 9,
        ratio_denominator: 5,
        mode: "at_nav_with_band".to_string(),
        band_bps: 0,
        base_asset_tag_lo: base_tag.lo,
        base_asset_tag_hi: base_tag.hi,
        quote_asset_tag_lo: quote_tag.lo,
        quote_asset_tag_hi: quote_tag.hi,
    };
    let fields = AssetOrchardActionPublicFields {
        pool_domain,
        anchor: anchor.to_field().expect("anchor field"),
        nullifiers: [
            nullifiers[0].to_field().expect("nf0"),
            nullifiers[1].to_field().expect("nf1"),
        ],
        randomized_verification_keys: [
            RandomizedVerificationKeyFields::from_affine(rks[0].to_affine().expect("rk0"))
                .expect("rk0 fields"),
            RandomizedVerificationKeyFields::from_affine(rks[1].to_affine().expect("rk1"))
                .expect("rk1 fields"),
        ],
        output_commitments: [
            output_commitments[0].to_field().expect("cmx0"),
            output_commitments[1].to_field().expect("cmx1"),
        ],
        encrypted_output_hashes: [
            encrypted_output_hash(0, b"eo0").expect("eo0 hash"),
            encrypted_output_hash(1, b"eo1").expect("eo1 hash"),
        ],
        pricing: AssetOrchardPricingPublicFields {
            base_asset_tag: base_tag,
            quote_asset_tag: quote_tag,
            ratio_numerator: pricing_claim.ratio_numerator,
            ratio_denominator: pricing_claim.ratio_denominator,
            commitment: pricing_claim.commitment_fields().expect("commitment"),
        },
        fee: 0,
    };
    let binding = AssetOrchardSwapBindingHash::from_bytes(&swap_binding_hash(&fields).expect("h"));
    let sig = AssetOrchardSpendAuthSignature::parse_hex("33".repeat(64)).expect("sig");
    let action = AssetOrchardSwapAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain),
        anchor,
        nullifiers: nullifiers.to_vec(),
        randomized_verification_keys: rks.to_vec(),
        output_commitments,
        encrypted_outputs,
        accounting_inputs,
        accounting_outputs,
        pricing_claim,
        swap_binding_hash: binding,
        fee: 0,
        proof: AssetOrchardProofBytes::from_bytes(&[1u8; 64]).expect("proof"),
        spend_authorization_signatures: vec![sig.clone(), sig],
    };
    let mut action = action;
    if signed {
        let sighash = action
            .sighash(&genesis.chain_id, genesis_bytes, genesis.protocol_version)
            .unwrap();
        action.spend_authorization_signatures = keys
            .iter()
            .map(|k| {
                AssetOrchardSpendAuthSignature::from_orchard(&k.sign(rand::rngs::OsRng, &sighash))
            })
            .collect();
    }
    action.validate().expect("swap test action validates");
    action
}

fn cutover_swap_payload(genesis: &Genesis, circuit_id: &str) -> ShieldedSwapActionPayload {
    ShieldedSwapActionPayload {
        relayer: None,
        swap_json: serde_json::to_string(&cutover_swap_action(genesis, circuit_id))
            .expect("swap json"),
    }
}

fn cutover_private_egress_payload(
    genesis: &Genesis,
    asset_id: &str,
    circuit_id: &str,
) -> AssetOrchardPrivateEgressActionPayload {
    let genesis_bytes =
        asset_orchard_domain_genesis_hash(&genesis_hash(genesis)).expect("genesis hash");
    let pool_domain = AssetOrchardSwapAction::expected_pool_domain(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
    )
    .expect("pool domain");
    let note = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        asset_id,
        10,
        &"44".repeat(32),
    )
    .expect("note");
    let tag = AssetTag::derive(asset_id).expect("tag");
    AssetOrchardPrivateEgressActionPayload {
        relayer: None,
        association: None,
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        to: address_from_public_key(&[3u8; 1952]),
        asset_id: asset_id.to_string(),
        amount: 10,
        fee: 0,
        policy_id: "cutover-test-policy".to_string(),
        disclosure_hash: "55".repeat(32),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain)
            .as_hex()
            .to_string(),
        anchor: asset_orchard_test_field(b"cutover-egress-anchor")
            .as_hex()
            .to_string(),
        nullifier: asset_orchard_test_field(b"cutover-egress-nf")
            .as_hex()
            .to_string(),
        randomized_verification_key: note.note.pk_d.as_hex().to_string(),
        asset_tag_lo: tag.lo,
        asset_tag_hi: tag.hi,
        exit_binding_hash: "00".repeat(64),
        proof: "77".repeat(64),
        spend_authorization_signature: "88".repeat(64),
    }
}

fn cutover_private_primary_payload_with_inner(
    genesis: &Genesis,
    route_id: &str,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    schema: &str,
    outer_circuit_id: &str,
    inner_circuit_id: &str,
) -> AssetOrchardPrivatePrimaryIssueActionPayload {
    let is_redeem = schema == ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1;
    let genesis_bytes =
        asset_orchard_domain_genesis_hash(&genesis_hash(genesis)).expect("genesis hash");
    let pool_domain = AssetOrchardSwapAction::expected_pool_domain(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
    )
    .expect("pool domain");
    let note = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        settlement_asset_id,
        1_000_000,
        &"99".repeat(32),
    )
    .expect("note");
    let settlement_tag = AssetTag::derive(settlement_asset_id).expect("settlement tag");
    let native_tag = AssetTag::derive(native_nav_asset_id).expect("native tag");
    let (output_tag, output_amount) = if is_redeem {
        (settlement_tag, 1_005_000)
    } else {
        (native_tag, 1_000_000)
    };
    let output_validity = AssetOrchardPrivateEgressAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: inner_circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain),
        anchor: asset_orchard_test_field(b"cutover-primary-out-anchor"),
        nullifier: asset_orchard_test_field(b"cutover-primary-out-nf"),
        randomized_verification_key: note.note.g_d.clone(),
        asset_tag_lo: output_tag.lo,
        asset_tag_hi: output_tag.hi,
        amount: output_amount,
        fee: 0,
        exit_binding_hash: AssetOrchardSwapBindingHash::from_bytes(&[0u8; 64]),
        proof: AssetOrchardProofBytes::from_bytes(&[0x34; 64]).expect("out proof"),
        spend_authorization_signature: AssetOrchardSpendAuthSignature::parse_hex("56".repeat(64))
            .expect("out sig"),
    };
    AssetOrchardPrivatePrimaryIssueActionPayload {
        relayer: None,
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: schema.to_string(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
        route_id: route_id.to_string(),
        subscriber: address_from_public_key(&[5u8; 1952]),
        ethereum_recipient: "0x1111111111111111111111111111111111111111".to_string(),
        reservation_id: "11".repeat(48),
        subscription_nonce: "22".repeat(32),
        route_epoch: 2,
        policy_epoch: 2,
        policy_hash: "33".repeat(48),
        pricing_nav_epoch: 1,
        pricing_reserve_packet_hash: "55".repeat(48),
        mint_amount_atoms: 1_000_000,
        settlement_value_atoms: 1_005_000,
        expires_at_height: 1_000,
        output_commitment: asset_orchard_test_field(b"cutover-primary-out-cmx")
            .as_hex()
            .to_string(),
        encrypted_output: "ab".repeat(64),
        output_validity_action_json: serde_json::to_string(&output_validity)
            .expect("output validity json"),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
        circuit_id: outer_circuit_id.to_string(),
        pool_domain: AssetOrchardFieldElement::from_field(pool_domain)
            .as_hex()
            .to_string(),
        anchor: asset_orchard_test_field(b"cutover-primary-anchor")
            .as_hex()
            .to_string(),
        nullifier: asset_orchard_test_field(b"cutover-primary-nf")
            .as_hex()
            .to_string(),
        randomized_verification_key: note.note.pk_d.as_hex().to_string(),
        settlement_asset_tag_lo: settlement_tag.lo,
        settlement_asset_tag_hi: settlement_tag.hi,
        native_nav_asset_tag_lo: native_tag.lo,
        native_nav_asset_tag_hi: native_tag.hi,
        primary_binding_hash: "00".repeat(64),
        proof: "9a".repeat(64),
        spend_authorization_signature: "bc".repeat(64),
    }
}

fn cutover_private_primary_payload(
    genesis: &Genesis,
    route_id: &str,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    schema: &str,
    circuit_id: &str,
) -> AssetOrchardPrivatePrimaryIssueActionPayload {
    cutover_private_primary_payload_with_inner(
        genesis,
        route_id,
        settlement_asset_id,
        native_nav_asset_id,
        schema,
        circuit_id,
        circuit_id,
    )
}

/// Replaces the governed activation height of `kind` in `governance` (none
/// when `activation_height` is `None`), as a ratified amendment would set it.
pub(super) fn set_governed_activation_height_for_test(
    genesis: &Genesis,
    governance: &mut GovernanceState,
    kind: &str,
    activation_height: Option<u64>,
) {
    governance
        .amendments
        .retain(|amendment| amendment.kind != kind);
    if let Some(height) = activation_height {
        let id = format!("{kind}-{height}");
        governance.apply(GovernanceAmendment {
            amendment_id: id.clone(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            protocol_version: genesis.protocol_version,
            instance_id: "cutover-test".to_string(),
            proposal_id: id.clone(),
            certificate_id: id,
            proposer: "validator-0".to_string(),
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            kind: kind.to_string(),
            value: u32::try_from(height).expect("activation height fits an amendment value"),
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support: vec!["validator-0".to_string()],
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
        });
    }
}

/// Finding 2 differential test (unset activation height vs `public/main` `6f5d014b3`):
/// Every expected `Receipt` (`accepted`, `tx_id`, `code`, `message`, fee fields), `batch_id`,
/// and `state_root` below is derived directly from `git show public/main:...`:
///   - `public/main:crates/node/src/execution_actions.rs`:
///       * `execute_shielded_swap_action`: calls `verify_serialized_asset_orchard_swap_action` (live)
///         or `verify_serialized_asset_orchard_swap_action_for_archive_replay` (replay); rejects with
///         `tx_id = shielded_action_rejection_id(batch_id, index, error.code())`, `code = error.code()`,
///         `message = error.to_string()`.
///       * `execute_asset_orchard_private_egress_action`: calls `validate_asset_orchard_private_egress_payload`
///         first (rejects with `tx_id = shielded_action_rejection_id(batch_id, index, "asset_orchard_private_egress_bad_payload")`,
///         `code = "asset_orchard_private_egress_bad_payload"`, `message = error.to_string()`); then
///         enters `apply_asset_orchard_private_egress_action_to_state` (verifier failures reject with
///         `tx_id = asset_orchard_private_egress_receipt_id(genesis, payload, "bad_payload")`,
///         `code = "asset_orchard_private_egress_bad_payload"`, `message = error.to_string()`).
///       * `execute_asset_orchard_private_primary_{issue,redeem}_action`: calls
///         `validate_asset_orchard_private_primary_{issue,redeem}_payload` first (rejects with
///         `tx_id = shielded_action_rejection_id(batch_id, index, "asset_orchard_private_primary_{issue,redeem}_bad_payload")`,
///         `code = "asset_orchard_private_primary_{issue,redeem}_bad_payload"`, `message = error.to_string()`);
///         then enters `apply_asset_orchard_private_primary_action_to_state` (verifier failures reject with
///         `tx_id = asset_orchard_private_primary_receipt_id(genesis, payload, "asset_orchard_private_primary_issue_bad_proof", is_redeem)`,
///         `code = "asset_orchard_private_primary_issue_bad_proof"`, `message = error.to_string()`).
///   - `public/main:crates/privacy_orchard/src/asset_orchard.rs`:
///       * `supported_asset_orchard_swap_circuit_id`: accepts `{v3, v4}`, rejects `v5` with
///         `unsupported_asset_orchard_circuit: unsupported asset-orchard circuit \`asset_orchard.swap.pricing_bound.v5\``.
///       * `supported_asset_orchard_private_egress_circuit_id`: accepts `{v1, v2}`, rejects `v3` with
///         `unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit \`asset_orchard.private_egress.v3\``.
///       * `AssetOrchardPrivatePrimaryIssueAction::validate`: accepts only outer `v2` (rejects `v3` or `v1` with
///         `unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit \`asset_orchard.private_egress.v2\`, got \`{circuit_id}\``),
///         and calls `output_validity_action.validate()` (accepts inner `{v1, v2}`, rejects inner `v3`).
///   - `public/main:crates/privacy_orchard/src/verify.rs`:
///       * `validate_asset_orchard_swap_vk_policy`: live rejects `v3` with
///         `asset_orchard_legacy_circuit_replay_only: asset-orchard circuit \`asset_orchard.swap.pricing_bound.v3\` is replay-only; live verification requires \`asset_orchard.swap.pricing_bound.v4\``.
///       * `validate_asset_orchard_private_egress_vk_policy`: live rejects `v1` with
///         `asset_orchard_private_egress_legacy_circuit_replay_only: asset-orchard private egress circuit \`asset_orchard.private_egress.v1\` is replay-only; live verification requires \`asset_orchard.private_egress.v2\``.
#[test]
fn unset_activation_height_differential_table_matches_public_main_field_for_field() {
    let fixture = pricing_read_fixture(700, |ledger, _| {
        let base = ledger.nav_assets[0].asset_id.clone();
        let quote = ledger
            .asset_definitions
            .iter()
            .find(|asset| asset.code == "PFUSDC")
            .expect("quote")
            .asset_id
            .clone();
        ledger
            .pftl_uniswap_routes
            .push(governed_pricing_route(&base, &quote));
    });
    let store = NodeStore::new(&fixture.data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let ledger = store.read_ledger().expect("ledger");
    let governance = store.read_governance().expect("governance");
    let shielded = store.read_shielded().expect("shielded");
    let bridge = store.read_bridge().expect("bridge");
    let route = ledger.pftl_uniswap_routes[0].clone();
    let baseline_state_root = replicated_state_root_of_parts(
        &store,
        &genesis,
        &governance,
        &ledger,
        &shielded,
        &bridge,
    )
    .expect("baseline state root");
    let unset = AssetExecutionCompatibility::strict();
    assert_eq!(unset.asset_orchard_sound_circuits_v1_activation_height, None);

    let run_single_action_batch = |action: ShieldedAction, archive_replay: bool| -> (String, Receipt, String) {
        let batch = build_shielded_action_batch(&genesis, vec![action]).expect("shielded batch");
        let batch_id = batch.batch_id.clone();
        let mut trial_ledger = ledger.clone();
        let mut trial_shielded = shielded.clone();
        let receipts = execute_shielded_batch(
            &genesis,
            &mut trial_ledger,
            &mut trial_shielded,
            &batch,
            701,
            unset,
            false,
            None,
            &governance,
            archive_replay,
        );
        assert_eq!(receipts.len(), 1);
        let state_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &trial_ledger,
            &trial_shielded,
            &bridge,
        )
        .expect("trial state root");
        (batch_id, receipts.into_iter().next().unwrap(), state_root)
    };

    // Build all differential test payloads.
    let valid_new_swap = cutover_swap_payload(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V5);
    let mut malformed_new_swap_action = cutover_swap_action(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V5);
    malformed_new_swap_action.fee = 1;
    malformed_new_swap_action.nullifiers[1] = malformed_new_swap_action.nullifiers[0].clone();
    malformed_new_swap_action.swap_binding_hash = AssetOrchardSwapBindingHash::from_bytes(&[0u8; 64]);
    let malformed_new_swap = ShieldedSwapActionPayload {
        relayer: None,
        swap_json: serde_json::to_string(&malformed_new_swap_action).expect("malformed v5 swap"),
    };
    let mut bad_ps_new_swap_action = cutover_swap_action(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V5);
    bad_ps_new_swap_action.proof_system_id = "bogus.proof.system".to_string();
    let bad_ps_new_swap = ShieldedSwapActionPayload {
        relayer: None,
        swap_json: serde_json::to_string(&bad_ps_new_swap_action).expect("bad ps v5 swap"),
    };
    let oldest_swap = cutover_swap_payload(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY);

    let valid_new_egress = cutover_private_egress_payload(
        &genesis,
        &fixture.base_asset_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    );
    let mut malformed_new_egress_after_circuit = valid_new_egress.clone();
    malformed_new_egress_after_circuit.proof = "00".repeat(3);
    let mut malformed_new_egress_zero_amount = valid_new_egress.clone();
    malformed_new_egress_zero_amount.amount = 0;
    let oldest_egress = cutover_private_egress_payload(
        &genesis,
        &fixture.base_asset_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    );

    let valid_new_primary_issue = cutover_private_primary_payload(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    );
    let mut malformed_new_primary_issue = valid_new_primary_issue.clone();
    malformed_new_primary_issue.route_id = "nonexistent-route".to_string();
    malformed_new_primary_issue.mint_amount_atoms = 0;
    let mixed_v2_outer_v3_inner_issue = cutover_private_primary_payload_with_inner(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    );
    let oldest_primary_issue = cutover_private_primary_payload(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    );
    let mixed_v2_outer_v1_inner_issue = cutover_private_primary_payload_with_inner(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    );

    let valid_new_primary_redeem = cutover_private_primary_payload(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    );
    let mut malformed_new_primary_redeem = valid_new_primary_redeem.clone();
    malformed_new_primary_redeem.route_id = "nonexistent-route".to_string();
    malformed_new_primary_redeem.mint_amount_atoms = 0;
    let mixed_v2_outer_v3_inner_redeem = cutover_private_primary_payload_with_inner(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    );
    let oldest_primary_redeem = cutover_private_primary_payload(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    );
    let mixed_v2_outer_v1_inner_redeem = cutover_private_primary_payload_with_inner(
        &genesis,
        &route.route_id,
        &route.settlement_asset_id,
        &route.native_nav_asset_id,
        ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    );

    enum ExpectedTxId {
        ShieldedRejection(&'static str),
        EgressReceipt(&'static str),
        PrimaryReceipt(&'static str, bool),
    }

    let cases: Vec<(&str, ShieldedAction, bool, ExpectedTxId, &'static str, &'static str)> = vec![
        // --- Swap ---
        // Note: on public/main (`verify.rs:563-581`, `execution_actions.rs:5172-5178`), errors
        // returned by `AssetOrchardSwapAction::validate()` / `verify_spend_authorization()` are
        // `AssetOrchardError` converted via `From<AssetOrchardError> for OrchardVerificationError`
        // (`Self::new(error.code(), error.to_string())`), then displayed as `"{code}: {message}"`,
        // producing the exact double-prefixed string below. Errors constructed directly as
        // `OrchardVerificationError::new(...)` (e.g. `validate_asset_orchard_swap_vk_policy`)
        // carry a single prefix.
        (
            "swap valid new (v5) live",
            ShieldedAction::ShieldedSwapV1(valid_new_swap.clone()),
            false,
            ExpectedTxId::ShieldedRejection("unsupported_asset_orchard_circuit"),
            "unsupported_asset_orchard_circuit",
            "unsupported_asset_orchard_circuit: unsupported_asset_orchard_circuit: unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap valid new (v5) replay",
            ShieldedAction::ShieldedSwapV1(valid_new_swap),
            true,
            ExpectedTxId::ShieldedRejection("unsupported_asset_orchard_circuit"),
            "unsupported_asset_orchard_circuit",
            "unsupported_asset_orchard_circuit: unsupported_asset_orchard_circuit: unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap malformed new (v5, fee=1/dup-nf/bad-binding) live",
            ShieldedAction::ShieldedSwapV1(malformed_new_swap.clone()),
            false,
            ExpectedTxId::ShieldedRejection("unsupported_asset_orchard_circuit"),
            "unsupported_asset_orchard_circuit",
            "unsupported_asset_orchard_circuit: unsupported_asset_orchard_circuit: unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap malformed new (v5, fee=1/dup-nf/bad-binding) replay",
            ShieldedAction::ShieldedSwapV1(malformed_new_swap),
            true,
            ExpectedTxId::ShieldedRejection("unsupported_asset_orchard_circuit"),
            "unsupported_asset_orchard_circuit",
            "unsupported_asset_orchard_circuit: unsupported_asset_orchard_circuit: unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap malformed new (v5, bad proof_system_id checked before circuit_id)",
            ShieldedAction::ShieldedSwapV1(bad_ps_new_swap),
            false,
            ExpectedTxId::ShieldedRejection("unsupported_asset_orchard_proof_system"),
            "unsupported_asset_orchard_proof_system",
            "unsupported_asset_orchard_proof_system: unsupported_asset_orchard_proof_system: unsupported asset-orchard proof system `bogus.proof.system`",
        ),
        (
            "swap oldest generation (v3) live",
            ShieldedAction::ShieldedSwapV1(oldest_swap.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_legacy_circuit_replay_only"),
            "asset_orchard_legacy_circuit_replay_only",
            "asset_orchard_legacy_circuit_replay_only: asset-orchard circuit `asset_orchard.swap.pricing_bound.v3` is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v4`",
        ),
        (
            "swap oldest generation (v3) replay passes VK gate to spend auth",
            ShieldedAction::ShieldedSwapV1(oldest_swap),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_spend_authorization_failed"),
            "asset_orchard_spend_authorization_failed",
            "asset_orchard_spend_authorization_failed: asset_orchard_spend_authorization_failed: asset-orchard spend authorization signature 0 failed",
        ),
        // --- Private Egress ---
        (
            "egress valid new (v3) live",
            ShieldedAction::AssetOrchardPrivateEgressV1(valid_new_egress.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_egress_bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress valid new (v3) replay",
            ShieldedAction::AssetOrchardPrivateEgressV1(valid_new_egress),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_egress_bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress malformed new (v3, bad proof) live",
            ShieldedAction::AssetOrchardPrivateEgressV1(malformed_new_egress_after_circuit),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_egress_bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress malformed new (v3, amount=0 checked before action.validate) live",
            ShieldedAction::AssetOrchardPrivateEgressV1(malformed_new_egress_zero_amount),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_egress_bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "AssetOrchard private egress amount must be nonzero",
        ),
        (
            "egress oldest generation (v1) live uses egress receipt_id format",
            ShieldedAction::AssetOrchardPrivateEgressV1(oldest_egress.clone()),
            false,
            ExpectedTxId::EgressReceipt("bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "asset_orchard_private_egress_legacy_circuit_replay_only: asset-orchard private egress circuit `asset_orchard.private_egress.v1` is replay-only; live verification requires `asset_orchard.private_egress.v2`",
        ),
        (
            "egress oldest generation (v1) replay passes VK gate to exit binding",
            ShieldedAction::AssetOrchardPrivateEgressV1(oldest_egress.clone()),
            true,
            ExpectedTxId::EgressReceipt("bad_payload"),
            "asset_orchard_private_egress_bad_payload",
            "asset_orchard_private_egress_exit_binding_mismatch: private egress exit_binding_hash does not match recipient/asset/policy fields",
        ),
        // --- Private Primary Issue ---
        (
            "primary issue valid new (v3) live",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(valid_new_primary_issue.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary issue valid new (v3) replay",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(valid_new_primary_issue),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary issue malformed new (v3, missing route + mint=0) fails at validate before route lookup",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(malformed_new_primary_issue),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary issue malformed mixed (outer v2, inner v3) fails at inner validate",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(mixed_v2_outer_v3_inner_issue),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "primary issue oldest generation (v1) live",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(oldest_primary_issue.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v1`",
        ),
        (
            "primary issue oldest generation (v1) replay",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(oldest_primary_issue),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_issue_bad_payload"),
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v1`",
        ),
        (
            "primary issue mixed (outer v2, inner v1) passes validate into apply matching public/main",
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(mixed_v2_outer_v1_inner_issue.clone()),
            false,
            ExpectedTxId::PrimaryReceipt("asset_orchard_private_primary_issue_bad_proof", false),
            "asset_orchard_private_primary_issue_bad_proof",
            "asset_orchard_private_primary_issue_binding_mismatch: private-primary action binding does not match its governed route and output fields",
        ),
        // --- Private Primary Redeem ---
        (
            "primary redeem valid new (v3) live",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(valid_new_primary_redeem.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary redeem valid new (v3) replay",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(valid_new_primary_redeem),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary redeem malformed new (v3, missing route + mint=0) fails at validate before route lookup",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(malformed_new_primary_redeem),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "primary redeem malformed mixed (outer v2, inner v3) fails at inner validate",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(mixed_v2_outer_v3_inner_redeem),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "primary redeem oldest generation (v1) live",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(oldest_primary_redeem.clone()),
            false,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v1`",
        ),
        (
            "primary redeem oldest generation (v1) replay",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(oldest_primary_redeem),
            true,
            ExpectedTxId::ShieldedRejection("asset_orchard_private_primary_redeem_bad_payload"),
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v1`",
        ),
        (
            "primary redeem mixed (outer v2, inner v1) passes validate into apply matching public/main",
            ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(mixed_v2_outer_v1_inner_redeem.clone()),
            false,
            ExpectedTxId::PrimaryReceipt("asset_orchard_private_primary_issue_bad_proof", true),
            "asset_orchard_private_primary_issue_bad_proof",
            "asset_orchard_private_primary_issue_binding_mismatch: private-primary action binding does not match its governed route and output fields",
        ),
    ];

    for (label, action, archive_replay, expected_tx_id_kind, expected_code, expected_message) in
        cases
    {
        let (batch_id, receipt, state_root) =
            run_single_action_batch(action.clone(), archive_replay);
        let expected_tx_id = match expected_tx_id_kind {
            ExpectedTxId::ShieldedRejection(code) => shielded_action_rejection_id(&batch_id, 0, code),
            ExpectedTxId::EgressReceipt(suffix) => {
                asset_orchard_private_egress_receipt_id(&genesis, &oldest_egress, suffix)
                    .expect("egress receipt id")
            }
            ExpectedTxId::PrimaryReceipt(code, is_redeem) => {
                let payload = if is_redeem {
                    &mixed_v2_outer_v1_inner_redeem
                } else {
                    &mixed_v2_outer_v1_inner_issue
                };
                asset_orchard_private_primary_receipt_id(&genesis, payload, code, is_redeem)
                    .expect("primary receipt id")
            }
        };
        let expected_receipt = Receipt::rejected(expected_tx_id, expected_code, expected_message);
        assert_eq!(
            receipt, expected_receipt,
            "DIFFERENTIAL MISMATCH [{label}]:\n  actual:   {receipt:?}\n  expected: {expected_receipt:?}"
        );
        assert_eq!(
            state_root, baseline_state_root,
            "DIFFERENTIAL state_root mutated on rejected action [{label}]"
        );
    }

    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
}

#[test]
fn orchard_new_chain_enforces_cutovers_and_mixed_block_budget_before_verification() {
    let genesis = Genesis::for_new_chain("postfiat-local", 1);
    let governance = genesis.initial_governance();
    let compat = asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    assert!(compat.orchard_ingress_binding_v1_active(1));
    assert!(compat.asset_orchard_sound_circuits_v1_active(1));
    let native = ShieldedAction::OrchardV1(postfiat_types::OrchardActionPayload {
        action_json: String::new(),
    });
    let swap = ShieldedAction::ShieldedSwapV1(ShieldedSwapActionPayload {
        relayer: None,
        swap_json: String::new(),
    });
    let mut actions = vec![native.clone(); 8];
    actions.extend(vec![swap; 4]);
    let mut batch = build_shielded_action_batch(&genesis, actions).unwrap();
    assert!(!batch.atomic);
    verify_shielded_action_batch_id(&genesis, &batch).unwrap();
    batch.actions.push(native);
    let error = verify_shielded_action_batch_id(&genesis, &batch).unwrap_err();
    assert_eq!(error.to_string(), "orchard_block_verification_budget_exceeded");
    batch.atomic = true;
    assert!(consensus_artifacts::check_orchard_block_budget(&genesis, &batch).is_err());
    let historical = Genesis::new("postfiat-local");
    consensus_artifacts::check_orchard_block_budget(&historical, &batch).unwrap();
}

#[test]
fn orchard_root_fifo_prunes_only_expired_anchors() {
    let mut pool = OrchardPoolState::empty(ASSET_ORCHARD_POOL_ID_V1);
    let cap = crate::lifecycle_queries::DEFAULT_ORCHARD_ROOT_RETENTION;
    for i in 0..=cap {
        pool.root_history.push(OrchardRootRecord { root: i.to_string(), output_count: i });
    }
    pool.accepted_anchors = vec!["0".to_owned(), "1".to_owned()];
    retain_recent_orchard_roots(&mut pool, cap as usize);
    assert_eq!(pool.root_history.len(), cap as usize);
    assert_eq!(pool.root_history[0].output_count, 1);
    assert_eq!(pool.root_history.last().unwrap().output_count, cap);
    assert_eq!(pool.accepted_anchors, ["1"]);
    assert!(!orchard_anchor_is_retained_for_apply(&pool, "0").unwrap());
}

#[test]
fn orchard_native_output_ovk_survives_reopen() {
    let dir = std::env::temp_dir().join(format!("orchard-ovk-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let first = native_output_ovk(&dir).unwrap();
    let second = native_output_ovk(&dir).unwrap();
    assert!(*first == *second);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fee_schedule_v1_relayer_authentication_burn_and_replay() {
    use crate::fee_schedule_v1::{execute, Budget};
    let genesis = Genesis::for_new_chain("postfiat-local", 1);
    let key = ml_dsa_65_keygen_from_seed(&[42; 32]);
    let payer = address_from_public_key(&key.public_key);
    let governance = genesis.initial_governance();
    let rules = asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    let mut ledger = LedgerState::new(vec![Account::new(&payer, 1_000_000, None)]);
    let swap = cutover_swap_fixture(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V5, true);
    let mut pool = OrchardPoolState::empty(&swap.pool_id);
    pool.root_history.push(OrchardRootRecord {
        root: swap.anchor.as_hex().into(),
        output_count: 0,
    });
    let mut shielded = ShieldedState::empty();
    shielded.orchard = Some(pool);
    let mut action = ShieldedAction::ShieldedSwapV1(ShieldedSwapActionPayload {
        swap_json: serde_json::to_string(&swap).unwrap(),
        relayer: None,
    });
    assert!(!serde_json::to_string(&action).unwrap().contains("relayer"));
    let amount = sign_orchard_relayer_fee(
        &genesis.chain_id,
        &mut action,
        1,
        &key.public_key,
        &key.private_key,
        None,
    )
    .unwrap();
    assert_eq!(
        amount,
        42_016 + (serde_json::to_vec(&action).unwrap().len() as u64).div_ceil(512)
    );
    assert!(sign_orchard_relayer_fee(
        &genesis.chain_id,
        &mut action,
        1,
        &key.public_key,
        &key.private_key,
        Some(amount - 1)
    )
    .is_err());
    let mut altered = action.clone();
    if let ShieldedAction::ShieldedSwapV1(p) = &mut altered {
        let mut swap = swap.clone();
        swap.proof = AssetOrchardProofBytes::from_bytes(&[2; 64]).unwrap();
        p.swap_json = serde_json::to_string(&swap).unwrap();
    }
    let mut budget = Budget::default();
    let r = execute(
        &genesis,
        1,
        rules,
        &mut ledger,
        &mut shielded,
        &altered,
        &mut budget,
        false,
        "id",
        0,
        |_, _, _| panic!("proof substitution must fail before verification"),
    )
    .unwrap();
    assert_eq!(r.code, "bad_signature");
    assert_eq!(ledger.account(&payer).unwrap().balance, 1_000_000);
    budget.charge_signatures(4093).unwrap();
    assert!(budget.charge_signatures(1).is_err());
    let mut budget = Budget::default();
    let before = shielded.clone();
    let invalid = |l: &mut LedgerState, s: &mut ShieldedState, _: &mut bool| {
        assert_eq!(l.account(&payer).unwrap().balance, 1_000_000 - amount);
        s.orchard = None;
        Ok(Receipt::rejected(
            "proof",
            "asset_orchard_swap_proof_verification_failed",
            "invalid",
        ))
    };
    let r = execute(
        &genesis,
        1,
        rules,
        &mut ledger,
        &mut shielded,
        &action,
        &mut budget,
        true,
        "id",
        0,
        invalid,
    )
    .unwrap();
    assert!(!r.accepted);
    assert_eq!(ledger.account(&payer).unwrap().sequence, 0);
    assert!(execute(
        &genesis,
        1,
        rules,
        &mut ledger,
        &mut shielded,
        &action,
        &mut budget,
        true,
        "id",
        0,
        |_, _, _| panic!("repeat invalid proof")
    )
    .is_err());
    let gov = genesis.initial_governance();
    // Two authenticated failures consume 2,100 units. Neither subsequent
    // swap fits the remaining 900 units or consumes a fee or sequence.
    let mut capped = ledger.clone();
    let mut actions = Vec::new();
    for sequence in 1..=4 {
        let mut tx = action.clone();
        sign_orchard_relayer_fee(
            &genesis.chain_id,
            &mut tx,
            sequence,
            &key.public_key,
            &key.private_key,
            Some(amount),
        )
        .unwrap();
        actions.push(tx);
    }
    let capped_batch = build_shielded_action_batch(&genesis, actions).unwrap();
    let rows = crate::execution_actions::execute_shielded_batch(
        &genesis,
        &mut capped,
        &mut shielded,
        &capped_batch,
        1,
        rules,
        false,
        None,
        &gov,
        false,
    );
    assert_eq!(rows.len(), 4);
    assert!(rows[..2]
        .iter()
        .all(|row| row.code == "tec_invalid_proof" && row.fee_burned == amount));
    for row in &rows[2..] {
        assert_eq!(row.code, "rejectedDiscretionaryBudget");
        assert_eq!(row.fee_burned, 0);
    }
    let charged = capped.account(&payer).unwrap();
    assert_eq!(
        (charged.balance, charged.sequence),
        (1_000_000 - 2 * amount, 2)
    );
    assert_eq!(shielded, before);
    let mut atomic_ledger = ledger.clone();
    let atomic = ShieldedActionBatch::new_atomic("atomic", vec![action.clone()]);
    let failed = crate::execution_actions::execute_shielded_batch(
        &genesis,
        &mut atomic_ledger,
        &mut shielded,
        &atomic,
        1,
        rules,
        false,
        Some(1),
        &gov,
        false,
    )
    .remove(0);
    assert_eq!(failed.code, "tec_invalid_proof");
    assert_eq!(atomic_ledger.account(&payer).unwrap().sequence, 1);
    assert_eq!(
        atomic_ledger.account(&payer).unwrap().balance,
        1_000_000 - amount
    );
    assert_eq!(shielded, before);
    let batch = build_shielded_action_batch(&genesis, vec![action.clone()]).unwrap();
    let r = crate::execution_actions::execute_shielded_batch(
        &genesis,
        &mut ledger,
        &mut shielded,
        &batch,
        1,
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &gov),
        false,
        None,
        &gov,
        false,
    )
    .remove(0);
    assert_eq!(r.code, "tec_invalid_proof");
    assert_eq!(
        (r.fee_charged, r.fee_burned, r.minimum_fee),
        (amount, amount, amount)
    );
    assert_eq!(shielded, before);
    let replay = execute(
        &genesis,
        1,
        rules,
        &mut ledger,
        &mut shielded,
        &action,
        &mut budget,
        false,
        "id",
        0,
        |_, _, _| panic!("replay"),
    )
    .unwrap();
    assert_eq!(replay.code, "bad_sequence");
    let account = ledger.account(&payer).unwrap();
    assert_eq!((account.balance, account.sequence), (1_000_000 - amount, 1));
    sign_orchard_relayer_fee(
        &genesis.chain_id,
        &mut action,
        2,
        &key.public_key,
        &key.private_key,
        Some(50_000),
    )
    .unwrap();
    let ok = execute(
        &genesis,
        1,
        rules,
        &mut ledger,
        &mut shielded,
        &action,
        &mut budget,
        false,
        "id",
        0,
        |_, _, _| Ok(Receipt::accepted("ok", "valid")),
    )
    .unwrap();
    assert_eq!(
        (ok.fee_burned, ledger.account(&payer).unwrap().sequence),
        (50_000, 2)
    );
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn fee_schedule_v1_root_transfer_funds_private_relayer() {
    use crate::fee_schedule_v1::{active, asset_metrics, authorize, Budget};
    use postfiat_rpc_sdk::root_accounts::{
        sign_control, Domain, EverydayBackup, Operation, RootBackup,
    };
    use postfiat_types::root_accounts::{ChainHash, RootAddress};
    let mut g = Genesis::new("postfiat-local");
    g.root_account_hash = Some(ChainHash::Sha3_384);
    g.fee_schedule_v1_activation_height = Some(1);
    super::fastpay_account_epoch::registrations::register(&mut g).unwrap();
    let governance = g.initial_governance();
    assert!(active(&g, &governance, 2));
    let domain = Domain {
        chain_hash: g.root_account_hash.unwrap(),
        chain_id: g.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&g)).unwrap().try_into().unwrap(),
        protocol_version: g.protocol_version,
    };
    let root = RootBackup::generate(&domain).unwrap();
    let day = EverydayBackup::generate().unwrap();
    let mut ledger = LedgerState::new(vec![Account::new(
        root.address.to_string(),
        5_000_000,
        None,
    )]);
    ledger.everyday_key_owners = Some(Default::default());
    let rules = asset_execution_compatibility_for_genesis_and_governance(&g, &governance);
    let appoint = sign_control(
        &root,
        &domain,
        Operation::Appoint(day.consent(&domain, root.address, 0).unwrap()),
        1,
        0,
        1500,
    )
    .unwrap();
    let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
        &g,
        &mut ledger,
        &serde_json::from_slice(&appoint).unwrap(),
        1,
        rules,
    );
    assert!(receipt.accepted, "{receipt:?}");
    let key = ml_dsa_65_keygen_from_seed(&[43; 32]);
    let payer = postfiat_types::fee_payer_address_v1(g.root_account_hash, &key.public_key);
    assert!(RootAddress::is_canonical(&payer));
    let transfer = postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
        postfiat_rpc_sdk::WalletAccount::Appointed {
            chain_hash: domain.chain_hash,
            backup: &day,
            owner: root.address,
            epoch: 1,
            chain_id: &g.chain_id,
            genesis_hash: &genesis_hash(&g),
            protocol_version: g.protocol_version,
        },
        postfiat_rpc_sdk::WalletSignTransferFields {
            chain_id: g.chain_id.clone(),
            genesis_hash: genesis_hash(&g),
            protocol_version: g.protocol_version,
            to: payer.clone(),
            amount: 1_000_000,
            fee: 1500,
            sequence: 1,
        },
    )
    .unwrap();
    let receipt = postfiat_execution::execute_transfer_with_compatibility(
        &g,
        &mut ledger,
        &transfer,
        2,
        rules,
    );
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(ledger.account(&payer).unwrap().balance, 1_000_000);

    let mut action =
        ShieldedAction::ShieldedSwapV1(cutover_swap_payload(&g, ASSET_ORCHARD_CIRCUIT_ID_V5));
    let amount = sign_orchard_relayer_fee_for_profile(
        &g.chain_id,
        g.root_account_hash,
        &mut action,
        1,
        &key.public_key,
        &key.private_key,
        None,
    )
    .unwrap();
    let (_, Some(fee)) = asset_metrics(&action).unwrap() else {
        panic!("missing carrier")
    };
    assert_eq!(fee.fee_payer, payer);
    let debited = authorize(&g, &ledger, &action, fee, &mut Budget::default()).unwrap();
    assert_eq!((debited.balance, debited.sequence), (1_000_000 - amount, 1));
    let mut unrelated = fee.clone();
    unrelated.fee_payer = root.address.to_string();
    unrelated.sequence = ledger.account(&unrelated.fee_payer).unwrap().sequence + 1;
    assert_eq!(
        authorize(&g, &ledger, &action, &unrelated, &mut Budget::default()),
        Err("sender_mismatch")
    );
}
