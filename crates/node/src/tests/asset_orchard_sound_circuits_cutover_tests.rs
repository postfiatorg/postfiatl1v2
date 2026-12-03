use super::*;
use crate::execution_actions::{
    execute_asset_orchard_private_primary_issue_action,
    execute_asset_orchard_private_primary_redeem_action,
};
use postfiat_privacy_orchard::{
    build_asset_orchard_wallet_note, encrypted_output_hash, swap_binding_hash,
    AssetOrchardActionPublicFields, AssetOrchardBoundedBytes, AssetOrchardFieldElement,
    AssetOrchardPricingClaim, AssetOrchardPricingPublicFields,
    AssetOrchardPrivateEgressAction, AssetOrchardProofBytes, AssetOrchardSpendAuthSignature,
    AssetOrchardSwapAction, AssetOrchardSwapBindingHash, RandomizedVerificationKeyFields,
    ASSET_ORCHARD_ACTION_SCHEMA_V1, ASSET_ORCHARD_ACTION_VERSION_V1,
    ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY, ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
    ASSET_ORCHARD_CIRCUIT_ID_V5, ASSET_ORCHARD_ENCRYPTED_OUTPUT_MAX_BYTES,
    ASSET_ORCHARD_POOL_ID_V1, ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3, ASSET_ORCHARD_PROOF_SYSTEM_ID_V1,
};

fn cutover_swap_payload(genesis: &Genesis, circuit_id: &str) -> ShieldedSwapActionPayload {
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
    ShieldedSwapActionPayload {
        swap_json: serde_json::to_string(&action).expect("swap json"),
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

fn cutover_private_primary_payload(
    genesis: &Genesis,
    route_id: &str,
    settlement_asset_id: &str,
    native_nav_asset_id: &str,
    schema: &str,
    circuit_id: &str,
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
        circuit_id: circuit_id.to_string(),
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
        circuit_id: circuit_id.to_string(),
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

#[test]
fn asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_paths() {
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

    // --- 1. Swap live path + archive replay ---
    for (label, compat, height, archive_replay, circuit_id, expected_code) in [
        // Unset keeps today's v4 behaviour: v4 passes policy gate (reaches spend sig),
        // v3 is replay-only, premature v5 is unsupported.
        (
            "swap unset v4",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
        ),
        (
            "swap unset v3",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
        ),
        (
            "swap unset v5",
            unset,
            850,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
        ),
        // Before H (H-1 = 799): identical pre-cutover behaviour.
        (
            "swap pre-H v4",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
        ),
        (
            "swap pre-H v5",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "unsupported_asset_orchard_circuit",
        ),
        // From H (800): v5 is live; v4 and v3 are refused with named replay-only code.
        (
            "swap at-H v5",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "asset_orchard_spend_authorization_failed",
        ),
        (
            "swap at-H v4 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
        ),
        (
            "swap at-H v3 refused",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_legacy_circuit_replay_only",
        ),
        // Archive replay accepts v3, v4, and v5 past the circuit-ID gate.
        (
            "swap replay v3",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V3_REPLAY,
            "asset_orchard_spend_authorization_failed",
        ),
        (
            "swap replay v4",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V4_REPLAY,
            "asset_orchard_spend_authorization_failed",
        ),
        (
            "swap replay v5",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_CIRCUIT_ID_V5,
            "asset_orchard_spend_authorization_failed",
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
    }

    // --- 2. Private egress live path + archive replay ---
    for (label, compat, height, archive_replay, circuit_id, expected_code, expected_msg_substr) in [
        (
            "egress unset v2 passes gate",
            unset,
            850,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress unset v3 refused pre-cutover",
            unset,
            850,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "not active before the governed sound-circuits activation height",
        ),
        (
            "egress pre-H v2 passes gate",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress pre-H v3 refused",
            governed,
            ACTIVATION_HEIGHT - 1,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "not active before the governed sound-circuits activation height",
        ),
        (
            "egress at-H v3 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress at-H v2 refused with named code",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only",
        ),
        (
            "egress at-H v1 refused with named code",
            governed,
            ACTIVATION_HEIGHT,
            false,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_legacy_circuit_replay_only",
            "is replay-only",
        ),
        (
            "egress replay v1 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress replay v2 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
        ),
        (
            "egress replay v3 passes gate",
            governed,
            ACTIVATION_HEIGHT,
            true,
            ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
            "asset_orchard_private_egress_bad_payload",
            "exit_binding_hash does not match",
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

    // --- 3. Private primary issue & redeem live paths + archive replay ---
    for is_redeem in [false, true] {
        let schema = if is_redeem {
            ASSET_ORCHARD_PRIVATE_PRIMARY_REDEEM_ACTION_SCHEMA_V1
        } else {
            ASSET_ORCHARD_PRIVATE_PRIMARY_ISSUE_ACTION_SCHEMA_V1
        };
        for (label, compat, height, archive_replay, circuit_id, expected_code, expected_msg_substr)
            in [
                (
                    "primary pre-H v2 passes gate",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary pre-H v3 refused",
                    governed,
                    ACTIVATION_HEIGHT - 1,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "not active before the governed sound-circuits activation height",
                ),
                (
                    "primary at-H v3 passes gate",
                    governed,
                    ACTIVATION_HEIGHT,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary at-H v2 refused with named code",
                    governed,
                    ACTIVATION_HEIGHT,
                    false,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_egress_legacy_circuit_replay_only",
                    "is replay-only",
                ),
                (
                    "primary replay v2 passes gate",
                    governed,
                    ACTIVATION_HEIGHT,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V2_REPLAY,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
                ),
                (
                    "primary replay v3 passes gate",
                    governed,
                    ACTIVATION_HEIGHT,
                    true,
                    ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V3,
                    "asset_orchard_private_primary_issue_bad_proof",
                    "private-primary action binding does not match",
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
    }

    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
}
