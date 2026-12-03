use super::*;
use crate::execution_actions::{
    execute_asset_orchard_private_primary_issue_action,
    execute_asset_orchard_private_primary_redeem_action,
};
use postfiat_privacy_orchard::{
    build_asset_orchard_wallet_note, encrypted_output_hash, swap_binding_hash,
    verify_serialized_asset_orchard_swap_action_with_cutover, AssetOrchardActionPublicFields,
    AssetOrchardBoundedBytes, AssetOrchardFieldElement, AssetOrchardPricingClaim,
    AssetOrchardPricingPublicFields, AssetOrchardPrivateEgressAction,
    AssetOrchardPrivateEgressVerifyingKey, AssetOrchardProofBytes,
    AssetOrchardSpendAuthSignature, AssetOrchardSwapAction, AssetOrchardSwapBindingHash,
    AssetOrchardSwapVerifyingKey, RandomizedVerificationKeyFields, ASSET_ORCHARD_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_ACTION_VERSION_V1, ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
    ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY, ASSET_ORCHARD_CIRCUIT_ID_V5,
    ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES, ASSET_ORCHARD_POOL_ID_V1,
    ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY, ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    ASSET_ORCHARD_PROOF_SYSTEM_ID_V1,
};

fn cutover_swap_action(genesis: &Genesis, circuit_id: &str) -> AssetOrchardSwapAction {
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
    let rks = [note0.note.pk_d.clone(), note1.note.pk_d.clone()];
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
    action.validate().expect("swap test action validates");
    action
}

fn cutover_swap_payload(genesis: &Genesis, circuit_id: &str) -> ShieldedSwapActionPayload {
    ShieldedSwapActionPayload {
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

fn set_governed_sound_circuits_height_for_test(
    store: &NodeStore,
    activation_height: Option<u64>,
    tip_height: u64,
) {
    let genesis = store.read_genesis().expect("genesis");
    let mut governance = store.read_governance().expect("governance");
    governance.amendments.retain(|amendment| {
        amendment.kind != GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT
    });
    if let Some(height) = activation_height {
        governance.apply(GovernanceAmendment {
            amendment_id: format!("sound-circuits-{height}"),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            protocol_version: genesis.protocol_version,
            instance_id: "cutover-test".to_string(),
            proposal_id: format!("sound-circuits-{height}"),
            certificate_id: format!("sound-circuits-{height}"),
            proposer: "validator-0".to_string(),
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            kind: GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT.to_string(),
            value: height as u32,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support: vec!["validator-0".to_string()],
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
        });
    }
    store.write_governance(&governance).expect("write governance");
    let mut tip = store.read_chain_tip().expect("read tip");
    tip.height = tip_height;
    tip.state_root = current_replicated_state_root(store, &genesis).expect("state root");
    store.write_chain_tip(&tip).expect("write tip");
}

#[test]
fn asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically()
{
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
    let shielded = store.read_shielded().expect("shielded");
    let route = ledger.pftl_uniswap_routes[0].clone();
    let no_policy = postfiat_types::AssetOrchardEgressPolicyRegistry::default();

    const ACTIVATION_HEIGHT: u64 = 800;
    let unset = AssetExecutionCompatibility::strict();
    let governed = AssetExecutionCompatibility::strict()
        .with_asset_orchard_sound_circuits_v1_activation_height(Some(ACTIVATION_HEIGHT));

    // --- 1. Swap live + archive replay: strictly height-gated, never bypassed by archive_replay ---
    for (label, compat, height, archive_replay, circuit_id, expected_code, expected_msg_substr) in [
        // Unset: v4 live; v3 replay-only (live refused with exact public/main string, replay passes);
        // premature v5 refused on BOTH live and replay with exact public/main unsupported error.
        (
            "swap unset live v4",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap unset live v3",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v4`",
        ),
        (
            "swap unset replay v3",
            unset,
            850,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap unset live v5 refused",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
            "unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap unset replay v5 refused",
            unset,
            850,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
            "unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        // Before H (H-1 = 799): identical pre-cutover behaviour; premature v5 refused on BOTH paths.
        (
            "swap pre-H live v4",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap pre-H replay v4",
            governed,
            ACTIVATION_HEIGHT - 1,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap pre-H live v5 refused",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
            "unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap pre-H replay v5 refused",
            governed,
            ACTIVATION_HEIGHT - 1,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
            "unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        // At/after H (800): ONLY v5 passes; v4 and v3 are refused identically on BOTH live and replay.
        (
            "swap at-H live v5",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap at-H replay v5",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "asset_orchard_spend_authorization_failed",
            "spend authorization",
        ),
        (
            "swap at-H live v4 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap at-H replay v4 refused",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap at-H live v3 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "swap at-H replay v3 refused",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.swap.pricing_bound.v5`",
        ),
    ] {
        let payload = cutover_swap_payload(&genesis, circuit_id);
        let receipt = execute_shielded_swap_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-swap-batch",
            height,
            0,
            &payload,
            archive_replay,
            compat,
        );
        assert_eq!(receipt.code, expected_code, "{label}: {receipt:?}");
        assert!(
            receipt.message.contains(expected_msg_substr),
            "{label}: expected `{expected_msg_substr}` in `{}`",
            receipt.message
        );
    }
    // Live and archive_replay produce identical receipts at height >= H for every swap circuit.
    for circuit_id in [
        ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
        ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
        ASSET_ORCHARD_CIRCUIT_ID_V5,
    ] {
        let payload = cutover_swap_payload(&genesis, circuit_id);
        let live = execute_shielded_swap_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-swap-batch",
            ACTIVATION_HEIGHT,
            0,
            &payload,
            false,
            governed,
        );
        let replay = execute_shielded_swap_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-swap-batch",
            ACTIVATION_HEIGHT,
            0,
            &payload,
            true,
            governed,
        );
        assert_eq!(live, replay, "swap live vs replay mismatch at H for {circuit_id}");
    }

    // --- 2. Private egress live + archive replay ---
    for (label, compat, height, archive_replay, circuit_id, expected_code, expected_msg_substr) in [
        (
            "egress unset live v2 passes gate",
            unset,
            850,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress unset live v1 refused with public/main message",
            unset,
            850,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "is replay-only; live verification requires `asset_orchard.private_egress.v2`",
        ),
        (
            "egress unset replay v1 passes gate",
            unset,
            850,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress unset live v3 refused at validate stage",
            unset,
            850,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress unset replay v3 refused at validate stage",
            unset,
            850,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress pre-H live v2 passes gate",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress pre-H replay v3 refused",
            governed,
            ACTIVATION_HEIGHT - 1,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "egress at-H live v3 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress at-H replay v3 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress at-H live v2 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
        ),
        (
            "egress at-H replay v2 refused",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
        ),
        (
            "egress at-H live v1 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
        ),
        (
            "egress at-H replay v1 refused",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
        ),
    ] {
        let payload = cutover_private_egress_payload(&genesis, &fixture.base_asset_id, circuit_id);
        let receipt = execute_asset_orchard_private_egress_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-egress-batch",
            height,
            0,
            &payload,
            &no_policy,
            archive_replay,
            compat,
        );
        assert_eq!(receipt.code, expected_code, "{label}: {receipt:?}");
        assert!(
            receipt.message.contains(expected_msg_substr),
            "{label}: expected `{expected_msg_substr}` in `{}`",
            receipt.message
        );
    }
    // Live and archive_replay produce identical receipts at height >= H for every egress circuit.
    for circuit_id in [
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
    ] {
        let payload = cutover_private_egress_payload(&genesis, &fixture.base_asset_id, circuit_id);
        let live = execute_asset_orchard_private_egress_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-egress-batch",
            ACTIVATION_HEIGHT,
            0,
            &payload,
            &no_policy,
            false,
            governed,
        );
        let replay = execute_asset_orchard_private_egress_action(
            &genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            "cutover-egress-batch",
            ACTIVATION_HEIGHT,
            0,
            &payload,
            &no_policy,
            true,
            governed,
        );
        assert_eq!(live, replay, "egress live vs replay mismatch at H for {circuit_id}");
    }

    // --- 3. Private primary issue & redeem live + archive replay ---
    for is_redeem in [false, true] {
        let schema = if is_redeem {
            ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1
        } else {
            ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1
        };
        let bad_payload_code = if is_redeem {
            "asset_orchard_private_primary_redeem_bad_payload"
        } else {
            "asset_orchard_private_primary_issue_bad_payload"
        };
        for (label, compat, height, archive_replay, circuit_id, expected_code, expected_msg_substr)
            in [
                (
                    "primary pre-H live v2 passes gate",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary pre-H replay v2 passes gate",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary pre-H live v3 refused at validate stage",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    bad_payload_code,
                    "private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
                ),
                (
                    "primary pre-H replay v3 refused at validate stage",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    bad_payload_code,
                    "private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
                ),
                (
                    "primary pre-H replay v1 refused (private primary has no v1 allowance)",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
                    bad_payload_code,
                    "private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v1`",
                ),
                (
                    "primary at-H live v3 passes gate",
                    governed,
                    ACTIVATION_HEIGHT,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary at-H replay v3 passes gate",
                    governed,
                    ACTIVATION_HEIGHT,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary at-H live v2 refused",
                    governed,
                    ACTIVATION_HEIGHT,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_egress_legacy_circuit_replay_only",
                    "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
                ),
                (
                    "primary at-H replay v2 refused",
                    governed,
                    ACTIVATION_HEIGHT,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_egress_legacy_circuit_replay_only",
                    "is replay-only; live verification requires `asset_orchard.private_egress.v3`",
                ),
            ]
        {
            let payload = cutover_private_primary_payload(
                &genesis,
                &route.route_id,
                &route.settlement_asset_id,
                &route.native_nav_asset_id,
                schema,
                circuit_id,
            );
            let receipt = if is_redeem {
                execute_asset_orchard_private_primary_redeem_action(
                    &genesis,
                    &mut ledger.clone(),
                    &mut shielded.clone(),
                    "cutover-primary-batch",
                    height,
                    0,
                    &payload,
                    archive_replay,
                    compat,
                )
            } else {
                execute_asset_orchard_private_primary_issue_action(
                    &genesis,
                    &mut ledger.clone(),
                    &mut shielded.clone(),
                    "cutover-primary-batch",
                    height,
                    0,
                    &payload,
                    archive_replay,
                    compat,
                )
            };
            assert_eq!(
                receipt.code, expected_code,
                "is_redeem={is_redeem} {label}: {receipt:?}"
            );
            assert!(
                receipt.message.contains(expected_msg_substr),
                "is_redeem={is_redeem} {label}: expected `{expected_msg_substr}` in `{}`",
                receipt.message
            );
        }
        // Live and archive_replay produce identical receipts at height >= H for every primary circuit.
        for circuit_id in [
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
        ] {
            let payload = cutover_private_primary_payload(
                &genesis,
                &route.route_id,
                &route.settlement_asset_id,
                &route.native_nav_asset_id,
                schema,
                circuit_id,
            );
            let exec = |archive_replay: bool| {
                if is_redeem {
                    execute_asset_orchard_private_primary_redeem_action(
                        &genesis,
                        &mut ledger.clone(),
                        &mut shielded.clone(),
                        "cutover-primary-batch",
                        ACTIVATION_HEIGHT,
                        0,
                        &payload,
                        archive_replay,
                        governed,
                    )
                } else {
                    execute_asset_orchard_private_primary_issue_action(
                        &genesis,
                        &mut ledger.clone(),
                        &mut shielded.clone(),
                        "cutover-primary-batch",
                        ACTIVATION_HEIGHT,
                        0,
                        &payload,
                        archive_replay,
                        governed,
                    )
                }
            };
            assert_eq!(
                exec(false),
                exec(true),
                "primary is_redeem={is_redeem} live vs replay mismatch at H for {circuit_id}"
            );
        }
    }

    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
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
        swap_json: serde_json::to_string(&malformed_new_swap_action).expect("malformed v5 swap"),
    };
    let mut bad_ps_new_swap_action = cutover_swap_action(&genesis, ASSET_ORCHARD_CIRCUIT_ID_V5);
    bad_ps_new_swap_action.proof_system_id = "bogus.proof.system".to_string();
    let bad_ps_new_swap = ShieldedSwapActionPayload {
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
fn status_read_only_fields_and_verifier_prewarm_follow_sound_circuits_cutover() {
    let fixture = pricing_read_fixture(10, |_, _| {});
    let store = NodeStore::new(&fixture.data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let baseline_state_root = current_replicated_state_root(&store, &genesis).expect("state root");

    // 1. Unset: status omits the read-only fields, state root unchanged, prewarm warms BOTH generations.
    let unset_status = status(NodeOptions {
        data_dir: fixture.data_dir.clone(),
    })
    .expect("status unset");
    assert_eq!(unset_status.block_height, 10);
    assert_eq!(
        unset_status.asset_orchard_sound_circuits_v1_activation_height,
        None
    );
    assert_eq!(unset_status.asset_orchard_sound_circuits_v1_active, None);
    let unset_json = serde_json::to_value(&unset_status).expect("status json");
    assert!(unset_json
        .get("asset_orchard_sound_circuits_v1_activation_height")
        .is_none());
    assert!(unset_json
        .get("asset_orchard_sound_circuits_v1_active")
        .is_none());
    assert_eq!(unset_status.state_root, baseline_state_root);

    assert!(should_prewarm_pre_cutover_asset_orchard_verifying_keys(
        &fixture.data_dir
    ));
    prewarm_asset_orchard_verifying_keys(
        should_prewarm_pre_cutover_asset_orchard_verifying_keys(&fixture.data_dir),
        true,
        true,
    )
    .expect("prewarm unset");
    assert!(AssetOrchardSwapVerifyingKey::is_cached_for_circuit(
        ASSET_ORCHARD_CIRCUIT_ID_V5
    ));
    assert!(AssetOrchardSwapVerifyingKey::is_cached_for_circuit(
        ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY
    ));
    assert!(AssetOrchardPrivateEgressVerifyingKey::is_cached_for_circuit(
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3
    ));
    assert!(AssetOrchardPrivateEgressVerifyingKey::is_cached_for_circuit(
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    ));

    // 2. Scheduled before H=12 (tip=10 => next=11 < 12): active=Some(false).
    set_governed_sound_circuits_height_for_test(&store, Some(12), 10);
    let before_status = status(NodeOptions {
        data_dir: fixture.data_dir.clone(),
    })
    .expect("status before H");
    assert_eq!(
        before_status.asset_orchard_sound_circuits_v1_activation_height,
        Some(12)
    );
    assert_eq!(
        before_status.asset_orchard_sound_circuits_v1_active,
        Some(false)
    );
    assert!(should_prewarm_pre_cutover_asset_orchard_verifying_keys(
        &fixture.data_dir
    ));
    prewarm_asset_orchard_verifying_keys(
        should_prewarm_pre_cutover_asset_orchard_verifying_keys(&fixture.data_dir),
        true,
        true,
    )
    .expect("prewarm pending");

    // 3. At H=12 (tip=11 => next=12 >= 12): active=Some(true) and pre-cutover prewarm is no longer required.
    set_governed_sound_circuits_height_for_test(&store, Some(12), 11);
    let at_status = status(NodeOptions {
        data_dir: fixture.data_dir.clone(),
    })
    .expect("status at H");
    assert_eq!(
        at_status.asset_orchard_sound_circuits_v1_activation_height,
        Some(12)
    );
    assert_eq!(at_status.asset_orchard_sound_circuits_v1_active, Some(true));
    assert!(!should_prewarm_pre_cutover_asset_orchard_verifying_keys(
        &fixture.data_dir
    ));

    // 4. After H=12 (tip=15 => next=16 >= 12): active=Some(true), and status read never mutates state.
    set_governed_sound_circuits_height_for_test(&store, Some(12), 15);
    assert!(!should_prewarm_pre_cutover_asset_orchard_verifying_keys(
        &fixture.data_dir
    ));
    let root_before_read = current_replicated_state_root(&store, &genesis).expect("state root");
    let after_status = status(NodeOptions {
        data_dir: fixture.data_dir.clone(),
    })
    .expect("status after H");
    assert_eq!(
        after_status.asset_orchard_sound_circuits_v1_activation_height,
        Some(12)
    );
    assert_eq!(
        after_status.asset_orchard_sound_circuits_v1_active,
        Some(true)
    );
    assert_eq!(after_status.state_root, root_before_read);
    assert_eq!(
        current_replicated_state_root(&store, &genesis).expect("state root after"),
        root_before_read
    );

    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
}

/// Real-proof differential (valid old v4/v2 accepting identically to `public/main` when unset,
/// valid new v5/v3 refused identically to `public/main` when unset) + Finding 3 end-to-end
/// builder & batch-wrapper cutover verification (unset, before H, at H, after H) across all
/// four Asset-Orchard action kinds: swap, private egress, private primary issue, private primary redeem.
#[test]
fn builders_batch_wrappers_and_real_proof_differential_switch_at_cutover_height() {
    let fixture = pricing_read_fixture(700, |ledger, _| {
        let base = ledger.nav_assets[0].asset_id.clone();
        let quote = ledger
            .asset_definitions
            .iter()
            .find(|asset| asset.code == "PFUSDC")
            .expect("quote")
            .asset_id
            .clone();
        let issuer = ledger.asset_definitions[0].issuer.clone();
        let holder = "rCutoverHolder0000000000000000001".to_string();
        ledger.accounts.push(Account {
            address: holder.clone(),
            balance: 100_000_000,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        // Set 1:1 atom NAV per unit (precision = 8 => 10^8 == NAV_USD_E8_UNIT) finalized at
        // height 700 so 10 atoms of quote <-> 10 atoms of NAVCoin matches both swap NAV-band
        // pricing and PFTL-Uniswap primary pricing at both 701 and H=710.
        ledger.nav_assets[0].nav_per_unit = postfiat_types::NAV_USD_E8_UNIT;
        ledger.nav_assets[0].circulating_supply = 1_000;
        ledger.nav_assets[0].finalized_at_height = 700;
        let mut quote_nav = postfiat_types::NavTrackedAsset::new(
            quote.clone(),
            issuer.clone(),
            issuer.clone(),
            ledger.nav_proof_profiles[0].profile_id.clone(),
            "USD",
            issuer.clone(),
        )
        .expect("quote NAV asset");
        quote_nav.finalized_epoch = 7;
        quote_nav.circulating_supply = 1_000;
        quote_nav.nav_per_unit = postfiat_types::NAV_USD_E8_UNIT;
        quote_nav.finalized_reserve_packet_hash = "ab".repeat(48);
        quote_nav.finalized_at_height = 700;
        ledger.nav_assets.push(quote_nav);
        for def in &mut ledger.asset_definitions {
            def.precision = 8;
            def.max_supply = Some(10_000_000);
        }
        let mut policy = postfiat_types::PftlUniswapPrimaryMarketPolicyV2 {
            spread_recipient: None,
            policy_hash: String::new(),
            policy_epoch: 2,
            issue_multiplier_bps: 10_000,
            redeem_multiplier_bps: 10_000,
            issue_capacity_atoms: 1_000_000,
            redeem_capacity_atoms: 1_000_000,
            max_order_atoms: 100_000,
            min_order_atoms: 1,
            valid_from_height: 1,
            expires_at_height: 2_000,
            max_nav_age_blocks: 1_000,
            pricing_nav_epoch: 7,
            pricing_reserve_packet_hash: "ab".repeat(48),
        };
        policy.policy_hash = policy.computed_hash();
        let mut route = governed_pricing_route(&base, &quote);
        route.route_family = "primary_pftl_mint".to_string();
        route.route_trust_class =
            postfiat_types::PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT.to_string();
        route.handoff_controller = format!("0x{}", "33".repeat(20));
        route.settlement_adapter = format!("0x{}", "44".repeat(20));
        route.live_value_enabled = true;
        route.authorized_valid_supply_atoms = 100;
        route.pftl_spendable_supply_atoms = 100;
        route
            .native_spendable_balances_atoms
            .insert(holder.clone(), 100);
        route.settlement_reserve_atoms = 100;
        route.v2 = Some(postfiat_types::PftlUniswapRouteV2State {
            funding_sequence: None,
            route_schema_version: postfiat_types::PFTL_UNISWAP_ROUTE_SCHEMA_V2,
            route_epoch: 2,
            outbound_verification_class: postfiat_types::PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY
                .to_string(),
            return_verification_class: postfiat_types::PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT
                .to_string(),
            primary_market_policy: policy,
            issue_capacity_used_atoms: 0,
            redeem_capacity_used_atoms: 0,
            non_nav_spread_atoms: 0,
            active_reservations: std::collections::BTreeMap::new(),
            export_entitlements: std::collections::BTreeMap::new(),
            terminal_reservations: std::collections::BTreeMap::new(),
            redemption_nonces: std::collections::BTreeMap::new(),
        });
        ledger.pftl_uniswap_routes.push(route);
        // Credit holder trustlines for both assets so egress/primary have a valid recipient trustline.
        for asset_id in [&base, &quote] {
            let mut line =
                TrustLine::new(&holder, &issuer, asset_id.clone(), 1_000_000, 0).expect("trustline");
            line.balance = 50;
            ledger.trustlines.push(line);
        }
    });
    let holder = "rCutoverHolder0000000000000000001".to_string();

    let data_dir = &fixture.data_dir;
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let genesis_bytes =
        asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).expect("genesis bytes");
    let route_id = store.read_ledger().expect("ledger").pftl_uniswap_routes[0]
        .route_id
        .clone();

    // Seed two real spendable Asset-Orchard notes (one base A666 = 10, one quote PFUSDC = 10)
    // directly into OrchardPoolState with matching wallet note files so we can prove swap,
    // private egress, private primary issue, and private primary redeem cleanly.
    let note_base = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        &fixture.base_asset_id,
        10,
        &"a1".repeat(32),
    )
    .expect("base wallet note");
    let note_quote = build_asset_orchard_wallet_note(
        &genesis.chain_id,
        genesis_bytes,
        genesis.protocol_version,
        &fixture.quote_asset_id,
        10,
        &"a2".repeat(32),
    )
    .expect("quote wallet note");
    let note_base_file = data_dir.join("note-base.json");
    let note_quote_file = data_dir.join("note-quote.json");
    fs::write(
        &note_base_file,
        serde_json::to_vec_pretty(&note_base).expect("base note json"),
    )
    .expect("write base note");
    fs::write(
        &note_quote_file,
        serde_json::to_vec_pretty(&note_quote).expect("quote note json"),
    )
    .expect("write quote note");
    let dry_claim = {
        let mut shielded = store.read_shielded().expect("shielded");
        let pool = shielded
            .orchard
            .get_or_insert_with(|| OrchardPoolState::empty(ASSET_ORCHARD_POOL_ID_V1.to_string()));
        ensure_orchard_root_history_for_apply(pool).expect("root history");
        pool.output_commitments
            .push(note_base.output_commitment.as_hex().to_string());
        pool.output_commitments
            .push(note_quote.output_commitment.as_hex().to_string());
        pool.asset_orchard_outputs
            .push(AssetOrchardEncryptedOutputRecord {
                output_commitment: note_base.output_commitment.as_hex().to_string(),
                encrypted_output: "aa".repeat(16),
            });
        pool.asset_orchard_outputs
            .push(AssetOrchardEncryptedOutputRecord {
                output_commitment: note_quote.output_commitment.as_hex().to_string(),
                encrypted_output: "bb".repeat(16),
            });
        credit_asset_orchard_balance(pool, &fixture.base_asset_id, 10)
            .expect("credit base shielded balance");
        credit_asset_orchard_balance(pool, &fixture.quote_asset_id, 10)
            .expect("credit quote shielded balance");
        append_orchard_current_root(pool).expect("append orchard root");
        store.write_shielded(&shielded).expect("write shielded");
        let ledger_check = store.read_ledger().expect("ledger check");
        ledger_check
            .validate_asset_state(&genesis.chain_id)
            .expect("initial asset state valid");
        ledger_check
            .validate_nav_state(&genesis.chain_id)
            .expect("initial nav state valid");
        verify_shielded_state(&shielded).expect("initial shielded state valid");
        verify_global_issued_asset_supply_caps(&ledger_check, &shielded)
            .expect("initial supply caps valid");
        // Dry-run both primary route transitions before building Halo2 proofs so any fixture
        // mismatch fails in milliseconds.
        let dry_policy_hash = ledger_check.pftl_uniswap_routes[0]
            .v2
            .as_ref()
            .expect("v2")
            .primary_market_policy
            .policy_hash
            .clone();
        let mut dry_issue_payload = cutover_private_primary_payload(
            &genesis,
            &route_id,
            &fixture.quote_asset_id,
            &fixture.base_asset_id,
            ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        );
        dry_issue_payload.subscriber = holder.clone();
        dry_issue_payload.route_epoch = 2;
        dry_issue_payload.policy_epoch = 2;
        dry_issue_payload.policy_hash = dry_policy_hash.clone();
        dry_issue_payload.pricing_nav_epoch = 7;
        dry_issue_payload.pricing_reserve_packet_hash = "ab".repeat(48);
        dry_issue_payload.reservation_id = "d9".repeat(48);
        dry_issue_payload.subscription_nonce = "e9".repeat(32);
        dry_issue_payload.mint_amount_atoms = 10;
        dry_issue_payload.settlement_value_atoms = 10;
        dry_issue_payload.expires_at_height = 1_500;
        let mut dry_issue_ledger = ledger_check.clone();
        apply_asset_orchard_private_primary_issue_route_transition(
            &mut dry_issue_ledger,
            &dry_issue_payload,
            701,
        )
        .expect("dry-run primary issue route transition");
        let mut dry_redeem_payload = cutover_private_primary_payload(
            &genesis,
            &route_id,
            &fixture.quote_asset_id,
            &fixture.base_asset_id,
            ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
        );
        dry_redeem_payload.subscriber = holder.clone();
        dry_redeem_payload.route_epoch = 2;
        dry_redeem_payload.policy_epoch = 2;
        dry_redeem_payload.policy_hash = dry_policy_hash;
        dry_redeem_payload.pricing_nav_epoch = 7;
        dry_redeem_payload.pricing_reserve_packet_hash = "ab".repeat(48);
        dry_redeem_payload.reservation_id = "d8".repeat(48);
        dry_redeem_payload.subscription_nonce = "e8".repeat(32);
        dry_redeem_payload.mint_amount_atoms = 10;
        dry_redeem_payload.settlement_value_atoms = 10;
        dry_redeem_payload.expires_at_height = 1_500;
        let mut dry_redeem_ledger = ledger_check.clone();
        apply_asset_orchard_private_primary_redeem_route_transition(
            &mut dry_redeem_ledger,
            &dry_redeem_payload,
            701,
            AssetExecutionCompatibility::strict(),
        )
        .expect("dry-run primary redeem route transition");
        let mut tip = store.read_chain_tip().expect("tip");
        tip.state_root = current_replicated_state_root(&store, &genesis).expect("state root");
        store.write_chain_tip(&tip).expect("write tip");
        let dry_pricing = asset_orchard_pricing_claim(pricing_read_options(&fixture, 701))
            .expect("dry-run swap pricing claim");
        assert_eq!(dry_pricing.status, "ok", "{dry_pricing:?}");
        let dry_claim = dry_pricing.pricing_claim.expect("dry pricing claim");
        assert_eq!(dry_claim.ratio_numerator, dry_claim.ratio_denominator);
        dry_claim
    };

    let pricing_claim_file = data_dir.join("swap-pricing-claim.json");
    fs::write(
        &pricing_claim_file,
        serde_json::to_vec(&dry_claim).expect("pricing claim json"),
    )
    .expect("write pricing claim");

    const H: u64 = 710;

    // --- Phase A: UNSET (tip=700, H=None) -> builders emit v4/v2; batch wrappers accept v4/v2 ---
    set_governed_sound_circuits_height_for_test(&store, None, 700);
    let swap_v4_file = data_dir.join("swap-v4.json");
    create_asset_orchard_swap_action(AssetOrchardSwapCreateOptions {
        data_dir: data_dir.clone(),
        input_note_files: [note_base_file.clone(), note_quote_file.clone()],
        output_note_seed_hexes: ["b1".repeat(32), "b2".repeat(32)],
        pricing_claim_file: pricing_claim_file.clone(),
        action_file: swap_v4_file.clone(),
        output_note_files: [
            data_dir.join("swap-v4-out0.json"),
            data_dir.join("swap-v4-out1.json"),
        ],
        overwrite: true,
    })
    .expect("build pre-cutover v4 swap");
    let swap_v4_json = fs::read_to_string(&swap_v4_file).expect("read v4 swap");
    let swap_v4_action: AssetOrchardSwapAction =
        serde_json::from_str(&swap_v4_json).expect("parse v4 swap");
    assert_eq!(swap_v4_action.circuit_id, ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY);
    let swap_v4_batch_file = data_dir.join("swap-v4.batch.json");
    let swap_v4_batch = create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v4_file.clone(),
        batch_file: swap_v4_batch_file.clone(),
    })
    .expect("wrap v4 swap batch while unset");

    let egress_v2_file = data_dir.join("egress-v2.json");
    create_asset_orchard_private_egress(AssetOrchardPrivateEgressCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_base_file.clone(),
        to: holder.clone(),
        asset_id: None,
        amount: None,
        fee: 0,
        policy_id: "cutover-test-policy".to_string(),
        disclosure_hash: "55".repeat(48),
        pending_output_commitments: Vec::new(),
        egress_file: egress_v2_file.clone(),
        overwrite: true,
    })
    .expect("build pre-cutover v2 private egress");
    let egress_v2_parsed: AssetOrchardPrivateEgressFile =
        read_json_file(&egress_v2_file, "egress v2").expect("read egress v2");
    assert_eq!(
        egress_v2_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    let egress_v2_batch_file = data_dir.join("egress-v2.batch.json");
    let egress_v2_batch =
        create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
            data_dir: data_dir.clone(),
            egress_file: egress_v2_file.clone(),
            batch_file: egress_v2_batch_file.clone(),
        })
        .expect("wrap v2 egress batch while unset");

    let primary_issue_v2_file = data_dir.join("primary-issue-v2.json");
    create_asset_orchard_private_primary_issue(AssetOrchardPrivatePrimaryIssueCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_quote_file.clone(),
        output_note_seed_hex: "c1".repeat(32),
        output_note_file: data_dir.join("primary-issue-v2-out.json"),
        route_id: route_id.clone(),
        subscriber: holder.clone(),
        ethereum_recipient: "0x1111111111111111111111111111111111111111".to_string(),
        reservation_id: "d1".repeat(48),
        subscription_nonce: "e1".repeat(32),
        mint_amount_atoms: 10,
        settlement_value_atoms: 10,
        expires_at_height: 1_500,
        pending_output_commitments: Vec::new(),
        action_file: primary_issue_v2_file.clone(),
        overwrite: true,
    })
    .expect("build pre-cutover v2 primary issue");
    let primary_issue_v2_parsed: AssetOrchardPrivatePrimaryIssueFile =
        read_json_file(&primary_issue_v2_file, "primary issue v2").expect("read primary issue v2");
    assert_eq!(
        primary_issue_v2_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    let primary_issue_v2_batch = create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v2_file.clone(),
            batch_file: data_dir.join("primary-issue-v2.batch.json"),
        },
    )
    .expect("wrap v2 primary issue batch while unset");

    let primary_redeem_v2_file = data_dir.join("primary-redeem-v2.json");
    create_asset_orchard_private_primary_redeem(AssetOrchardPrivatePrimaryRedeemCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_base_file.clone(),
        output_note_seed_hex: "c2".repeat(32),
        output_note_file: data_dir.join("primary-redeem-v2-out.json"),
        route_id: route_id.clone(),
        owner: holder.clone(),
        settlement_recipient: holder.clone(),
        redemption_id: "d2".repeat(48),
        redemption_nonce: "e2".repeat(32),
        nav_amount_atoms: 10,
        settlement_output_atoms: 10,
        expires_at_height: 1_500,
        pending_output_commitments: Vec::new(),
        action_file: primary_redeem_v2_file.clone(),
        overwrite: true,
    })
    .expect("build pre-cutover v2 primary redeem");
    let primary_redeem_v2_parsed: AssetOrchardPrivatePrimaryRedeemFile =
        read_json_file(&primary_redeem_v2_file, "primary redeem v2")
            .expect("read primary redeem v2");
    assert_eq!(
        primary_redeem_v2_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY
    );
    let primary_redeem_v2_batch = create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v2_file.clone(),
            batch_file: data_dir.join("primary-redeem-v2.batch.json"),
        },
    )
    .expect("wrap v2 primary redeem batch while unset");

    // --- Phase B: AT H=710 (tip=709 => next=710 >= 710) -> builders switch to v5/v3! ---
    set_governed_sound_circuits_height_for_test(&store, Some(H), H - 1);
    let swap_v5_file = data_dir.join("swap-v5.json");
    create_asset_orchard_swap_action(AssetOrchardSwapCreateOptions {
        data_dir: data_dir.clone(),
        input_note_files: [note_base_file.clone(), note_quote_file.clone()],
        output_note_seed_hexes: ["b3".repeat(32), "b4".repeat(32)],
        pricing_claim_file: pricing_claim_file.clone(),
        action_file: swap_v5_file.clone(),
        output_note_files: [
            data_dir.join("swap-v5-out0.json"),
            data_dir.join("swap-v5-out1.json"),
        ],
        overwrite: true,
    })
    .expect("build post-cutover v5 swap at H");
    let swap_v5_action: AssetOrchardSwapAction =
        serde_json::from_str(&fs::read_to_string(&swap_v5_file).expect("read v5 swap"))
            .expect("parse v5 swap");
    assert_eq!(swap_v5_action.circuit_id, ASSET_ORCHARD_CIRCUIT_ID_V5);
    let swap_v5_batch = create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v5_file.clone(),
        batch_file: data_dir.join("swap-v5.batch.json"),
    })
    .expect("wrap v5 swap batch at H");
    assert!(
        create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
            data_dir: data_dir.clone(),
            swap_file: swap_v4_file.clone(),
            batch_file: data_dir.join("swap-v4-at-h-rejected.batch.json"),
        })
        .is_err(),
        "batch wrapper must refuse v4 swap at height H"
    );

    let egress_v3_file = data_dir.join("egress-v3.json");
    create_asset_orchard_private_egress(AssetOrchardPrivateEgressCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_base_file.clone(),
        to: holder.clone(),
        asset_id: None,
        amount: None,
        fee: 0,
        policy_id: "cutover-test-policy".to_string(),
        disclosure_hash: "55".repeat(48),
        pending_output_commitments: Vec::new(),
        egress_file: egress_v3_file.clone(),
        overwrite: true,
    })
    .expect("build post-cutover v3 private egress at H");
    let egress_v3_parsed: AssetOrchardPrivateEgressFile =
        read_json_file(&egress_v3_file, "egress v3").expect("read egress v3");
    assert_eq!(
        egress_v3_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3
    );
    let egress_v3_batch =
        create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
            data_dir: data_dir.clone(),
            egress_file: egress_v3_file.clone(),
            batch_file: data_dir.join("egress-v3.batch.json"),
        })
        .expect("wrap v3 egress batch at H");
    assert!(
        create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
            data_dir: data_dir.clone(),
            egress_file: egress_v2_file.clone(),
            batch_file: data_dir.join("egress-v2-at-h-rejected.batch.json"),
        })
        .is_err(),
        "batch wrapper must refuse v2 egress at height H"
    );

    let primary_issue_v3_file = data_dir.join("primary-issue-v3.json");
    create_asset_orchard_private_primary_issue(AssetOrchardPrivatePrimaryIssueCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_quote_file.clone(),
        output_note_seed_hex: "c3".repeat(32),
        output_note_file: data_dir.join("primary-issue-v3-out.json"),
        route_id: route_id.clone(),
        subscriber: holder.clone(),
        ethereum_recipient: "0x1111111111111111111111111111111111111111".to_string(),
        reservation_id: "d3".repeat(48),
        subscription_nonce: "e3".repeat(32),
        mint_amount_atoms: 10,
        settlement_value_atoms: 10,
        expires_at_height: 1_500,
        pending_output_commitments: Vec::new(),
        action_file: primary_issue_v3_file.clone(),
        overwrite: true,
    })
    .expect("build post-cutover v3 primary issue at H");
    let primary_issue_v3_parsed: AssetOrchardPrivatePrimaryIssueFile =
        read_json_file(&primary_issue_v3_file, "primary issue v3").expect("read primary issue v3");
    assert_eq!(
        primary_issue_v3_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3
    );
    let primary_issue_v3_batch = create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v3_file.clone(),
            batch_file: data_dir.join("primary-issue-v3.batch.json"),
        },
    )
    .expect("wrap v3 primary issue batch at H");
    assert!(
        create_asset_orchard_private_primary_issue_batch(
            AssetOrchardPrivatePrimaryIssueBatchOptions {
                data_dir: data_dir.clone(),
                action_file: primary_issue_v2_file.clone(),
                batch_file: data_dir.join("primary-issue-v2-at-h-rejected.batch.json"),
            },
        )
        .is_err(),
        "batch wrapper must refuse v2 primary issue at height H"
    );

    let primary_redeem_v3_file = data_dir.join("primary-redeem-v3.json");
    create_asset_orchard_private_primary_redeem(AssetOrchardPrivatePrimaryRedeemCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_base_file.clone(),
        output_note_seed_hex: "c4".repeat(32),
        output_note_file: data_dir.join("primary-redeem-v3-out.json"),
        route_id: route_id.clone(),
        owner: holder.clone(),
        settlement_recipient: holder.clone(),
        redemption_id: "d4".repeat(48),
        redemption_nonce: "e4".repeat(32),
        nav_amount_atoms: 10,
        settlement_output_atoms: 10,
        expires_at_height: 1_500,
        pending_output_commitments: Vec::new(),
        action_file: primary_redeem_v3_file.clone(),
        overwrite: true,
    })
    .expect("build post-cutover v3 primary redeem at H");
    let primary_redeem_v3_parsed: AssetOrchardPrivatePrimaryRedeemFile =
        read_json_file(&primary_redeem_v3_file, "primary redeem v3")
            .expect("read primary redeem v3");
    assert_eq!(
        primary_redeem_v3_parsed.payload.circuit_id,
        ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3
    );
    let primary_redeem_v3_batch = create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v3_file.clone(),
            batch_file: data_dir.join("primary-redeem-v3.batch.json"),
        },
    )
    .expect("wrap v3 primary redeem batch at H");
    assert!(
        create_asset_orchard_private_primary_redeem_batch(
            AssetOrchardPrivatePrimaryRedeemBatchOptions {
                data_dir: data_dir.clone(),
                action_file: primary_redeem_v2_file.clone(),
                batch_file: data_dir.join("primary-redeem-v2-at-h-rejected.batch.json"),
            },
        )
        .is_err(),
        "batch wrapper must refuse v2 primary redeem at height H"
    );

    // --- Phase C: BEFORE H (tip=H-2 => next=H-1 < H): batch wrappers accept v4/v2 & refuse v5/v3 ---
    set_governed_sound_circuits_height_for_test(&store, Some(H), H - 2);
    assert!(create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v4_file.clone(),
        batch_file: data_dir.join("swap-v4-before-h.batch.json"),
    })
    .is_ok());
    assert!(create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v5_file.clone(),
        batch_file: data_dir.join("swap-v5-before-h-rejected.batch.json"),
    })
    .is_err());
    assert!(create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
        data_dir: data_dir.clone(),
        egress_file: egress_v2_file.clone(),
        batch_file: data_dir.join("egress-v2-before-h.batch.json"),
    })
    .is_ok());
    assert!(create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
        data_dir: data_dir.clone(),
        egress_file: egress_v3_file.clone(),
        batch_file: data_dir.join("egress-v3-before-h-rejected.batch.json"),
    })
    .is_err());
    assert!(create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v2_file.clone(),
            batch_file: data_dir.join("primary-issue-v2-before-h.batch.json"),
        },
    )
    .is_ok());
    assert!(create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v3_file.clone(),
            batch_file: data_dir.join("primary-issue-v3-before-h-rejected.batch.json"),
        },
    )
    .is_err());
    assert!(create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v2_file.clone(),
            batch_file: data_dir.join("primary-redeem-v2-before-h.batch.json"),
        },
    )
    .is_ok());
    assert!(create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v3_file.clone(),
            batch_file: data_dir.join("primary-redeem-v3-before-h-rejected.batch.json"),
        },
    )
    .is_err());

    // --- Phase D: AFTER H (tip=H+2 => next=H+3 > H): batch wrappers accept v5/v3 & refuse v4/v2 ---
    set_governed_sound_circuits_height_for_test(&store, Some(H), H + 2);
    assert!(create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v5_file,
        batch_file: data_dir.join("swap-v5-after-h.batch.json"),
    })
    .is_ok());
    assert!(create_shielded_swap_action_batch(ShieldedSwapActionBatchOptions {
        data_dir: data_dir.clone(),
        swap_file: swap_v4_file,
        batch_file: data_dir.join("swap-v4-after-h-rejected.batch.json"),
    })
    .is_err());
    assert!(create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
        data_dir: data_dir.clone(),
        egress_file: egress_v3_file,
        batch_file: data_dir.join("egress-v3-after-h.batch.json"),
    })
    .is_ok());
    assert!(create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
        data_dir: data_dir.clone(),
        egress_file: egress_v2_file,
        batch_file: data_dir.join("egress-v2-after-h-rejected.batch.json"),
    })
    .is_err());
    assert!(create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v3_file,
            batch_file: data_dir.join("primary-issue-v3-after-h.batch.json"),
        },
    )
    .is_ok());
    assert!(create_asset_orchard_private_primary_issue_batch(
        AssetOrchardPrivatePrimaryIssueBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_issue_v2_file,
            batch_file: data_dir.join("primary-issue-v2-after-h-rejected.batch.json"),
        },
    )
    .is_err());
    assert!(create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v3_file,
            batch_file: data_dir.join("primary-redeem-v3-after-h.batch.json"),
        },
    )
    .is_ok());
    assert!(create_asset_orchard_private_primary_redeem_batch(
        AssetOrchardPrivatePrimaryRedeemBatchOptions {
            data_dir: data_dir.clone(),
            action_file: primary_redeem_v2_file,
            batch_file: data_dir.join("primary-redeem-v2-after-h-rejected.batch.json"),
        },
    )
    .is_err());

    // --- Phase E: Real-proof execution differential when UNSET vs AT H (live == replay) ---
    set_governed_sound_circuits_height_for_test(&store, None, 700);
    let ledger = store.read_ledger().expect("ledger");
    let governance = store.read_governance().expect("governance");
    let shielded = store.read_shielded().expect("shielded");
    let bridge = store.read_bridge().expect("bridge");
    let baseline_root = replicated_state_root_of_parts(
        &store,
        &genesis,
        &governance,
        &ledger,
        &shielded,
        &bridge,
    )
    .expect("baseline root");
    let unset = AssetExecutionCompatibility::strict();
    let governed = AssetExecutionCompatibility::strict()
        .with_asset_orchard_sound_circuits_v1_activation_height(Some(H));
    let domain = orchard_authorizing_domain(&genesis, ASSET_ORCHARD_POOL_ID_V1).expect("domain");
    let verified_v4_swap =
        verify_serialized_asset_orchard_swap_action_with_cutover(&swap_v4_action, &domain, false)
            .expect("verify v4 swap");
    let expected_v4_swap_receipt = Receipt::accepted(
        asset_orchard_swap_receipt_id(&genesis, &swap_v4_action, &verified_v4_swap, "accepted")
            .expect("swap receipt id"),
        "asset-orchard swap verified and public pool state updated",
    );
    let expected_v2_egress_receipt = Receipt::accepted(
        asset_orchard_private_egress_receipt_id(&genesis, &egress_v2_parsed.payload, "accepted")
            .expect("egress receipt id"),
        "AssetOrchard private egress nullified typed note and credited public issued asset balance without disclosing note opening",
    );
    let expected_v2_issue_receipt = Receipt::accepted(
        asset_orchard_private_primary_receipt_id(
            &genesis,
            &primary_issue_v2_parsed.payload,
            "accepted",
            false,
        )
        .expect("primary issue receipt id"),
        private_primary_receipt_message(&route_id, false),
    );
    let expected_v2_redeem_receipt = Receipt::accepted(
        asset_orchard_private_primary_receipt_id(
            &genesis,
            &primary_redeem_v2_parsed.payload,
            "accepted",
            true,
        )
        .expect("primary redeem receipt id"),
        private_primary_receipt_message(&route_id, true),
    );

    // 1. With height UNSET: real valid old (v4/v2) batches ACCEPT field-for-field identically
    //    to public/main (and live == replay state root & receipt)!
    for (label, batch, expected_receipt) in [
        ("unset real v4 swap", &swap_v4_batch, &expected_v4_swap_receipt),
        ("unset real v2 egress", &egress_v2_batch, &expected_v2_egress_receipt),
        (
            "unset real v2 primary issue",
            &primary_issue_v2_batch,
            &expected_v2_issue_receipt,
        ),
        (
            "unset real v2 primary redeem",
            &primary_redeem_v2_batch,
            &expected_v2_redeem_receipt,
        ),
    ] {
        let mut live_ledger = ledger.clone();
        let mut live_shielded = shielded.clone();
        let live_receipts = execute_shielded_batch(
            &genesis,
            &mut live_ledger,
            &mut live_shielded,
            batch,
            701,
            unset,
            false,
            None,
            &governance,
            false,
        );
        let live_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &live_ledger,
            &live_shielded,
            &bridge,
        )
        .expect("live root");
        let mut replay_ledger = ledger.clone();
        let mut replay_shielded = shielded.clone();
        let replay_receipts = execute_shielded_batch(
            &genesis,
            &mut replay_ledger,
            &mut replay_shielded,
            batch,
            701,
            unset,
            false,
            None,
            &governance,
            true,
        );
        let replay_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &replay_ledger,
            &replay_shielded,
            &bridge,
        )
        .expect("replay root");
        assert_eq!(live_receipts.len(), 1);
        assert_eq!(
            &live_receipts[0], expected_receipt,
            "UNSET REAL VALID OLD RECEIPT MISMATCH [{label}]"
        );
        assert_eq!(live_receipts, replay_receipts, "live != replay [{label}]");
        assert_eq!(live_root, replay_root, "live root != replay root [{label}]");
        assert_ne!(live_root, baseline_root, "accepted action must advance state_root [{label}]");
    }

    // 2. With height UNSET: real cryptographically valid NEW (v5/v3) batches are REFUSED
    //    field-for-field identically to public/main (on BOTH live and replay, unchanged state_root)!
    for (label, batch, expected_code, expected_message) in [
        (
            "unset real v5 swap refused",
            &swap_v5_batch,
            "unsupported_asset_orchard_circuit",
            "unsupported_asset_orchard_circuit: unsupported_asset_orchard_circuit: unsupported asset-orchard circuit `asset_orchard.swap.pricing_bound.v5`",
        ),
        (
            "unset real v3 egress refused",
            &egress_v3_batch,
            "asset_orchard_private_egress_bad_payload",
            "unsupported_asset_orchard_private_egress_circuit: unsupported asset-orchard private egress circuit `asset_orchard.private_egress.v3`",
        ),
        (
            "unset real v3 primary issue refused",
            &primary_issue_v3_batch,
            "asset_orchard_private_primary_issue_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
        (
            "unset real v3 primary redeem refused",
            &primary_redeem_v3_batch,
            "asset_orchard_private_primary_redeem_bad_payload",
            "unsupported_asset_orchard_private_primary_issue_circuit: private-primary issue requires pinned one-note circuit `asset_orchard.private_egress.v2`, got `asset_orchard.private_egress.v3`",
        ),
    ] {
        let expected_receipt = Receipt::rejected(
            shielded_action_rejection_id(&batch.batch_id, 0, expected_code),
            expected_code,
            expected_message,
        );
        for archive_replay in [false, true] {
            let mut trial_ledger = ledger.clone();
            let mut trial_shielded = shielded.clone();
            let receipts = execute_shielded_batch(
                &genesis,
                &mut trial_ledger,
                &mut trial_shielded,
                batch,
                701,
                unset,
                false,
                None,
                &governance,
                archive_replay,
            );
            let root = replicated_state_root_of_parts(
                &store,
                &genesis,
                &governance,
                &trial_ledger,
                &trial_shielded,
                &bridge,
            )
            .expect("trial root");
            assert_eq!(
                receipts[0], expected_receipt,
                "UNSET REAL VALID NEW REFUSAL MISMATCH [{label} replay={archive_replay}]"
            );
            assert_eq!(root, baseline_root, "refused action must not mutate state_root");
        }
    }

    // 3. AT height H: real v5/v3 batches ACCEPT identically on live and replay, while real v4/v2
    //    batches are REFUSED identically on live and replay (state_root unchanged)!
    for (label, batch) in [
        ("at-H real v5 swap", &swap_v5_batch),
        ("at-H real v3 egress", &egress_v3_batch),
        ("at-H real v3 primary issue", &primary_issue_v3_batch),
        ("at-H real v3 primary redeem", &primary_redeem_v3_batch),
    ] {
        let mut live_ledger = ledger.clone();
        let mut live_shielded = shielded.clone();
        let live_receipts = execute_shielded_batch(
            &genesis,
            &mut live_ledger,
            &mut live_shielded,
            batch,
            H,
            governed,
            false,
            None,
            &governance,
            false,
        );
        let live_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &live_ledger,
            &live_shielded,
            &bridge,
        )
        .expect("live root");
        let mut replay_ledger = ledger.clone();
        let mut replay_shielded = shielded.clone();
        let replay_receipts = execute_shielded_batch(
            &genesis,
            &mut replay_ledger,
            &mut replay_shielded,
            batch,
            H,
            governed,
            false,
            None,
            &governance,
            true,
        );
        let replay_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &replay_ledger,
            &replay_shielded,
            &bridge,
        )
        .expect("replay root");
        assert!(live_receipts[0].accepted, "{label}: {live_receipts:?}");
        assert_eq!(live_receipts, replay_receipts, "{label} live != replay");
        assert_eq!(live_root, replay_root, "{label} live root != replay root");
        assert_ne!(live_root, baseline_root, "{label} must advance state_root");
    }
    for (label, batch) in [
        ("at-H real v4 swap refused", &swap_v4_batch),
        ("at-H real v2 egress refused", &egress_v2_batch),
        ("at-H real v2 primary issue refused", &primary_issue_v2_batch),
        ("at-H real v2 primary redeem refused", &primary_redeem_v2_batch),
    ] {
        let mut live_ledger = ledger.clone();
        let mut live_shielded = shielded.clone();
        let live_receipts = execute_shielded_batch(
            &genesis,
            &mut live_ledger,
            &mut live_shielded,
            batch,
            H,
            governed,
            false,
            None,
            &governance,
            false,
        );
        let live_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &live_ledger,
            &live_shielded,
            &bridge,
        )
        .expect("live root");
        let mut replay_ledger = ledger.clone();
        let mut replay_shielded = shielded.clone();
        let replay_receipts = execute_shielded_batch(
            &genesis,
            &mut replay_ledger,
            &mut replay_shielded,
            batch,
            H,
            governed,
            false,
            None,
            &governance,
            true,
        );
        let replay_root = replicated_state_root_of_parts(
            &store,
            &genesis,
            &governance,
            &replay_ledger,
            &replay_shielded,
            &bridge,
        )
        .expect("replay root");
        assert!(!live_receipts[0].accepted, "{label} must be refused at H");
        assert_eq!(live_receipts, replay_receipts, "{label} live != replay");
        assert_eq!(live_root, baseline_root, "{label} must not mutate live state_root");
        assert_eq!(replay_root, baseline_root, "{label} must not mutate replay state_root");
    }

    fs::remove_dir_all(data_dir).expect("cleanup");
}
