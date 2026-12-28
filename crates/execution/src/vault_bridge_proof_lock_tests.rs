use super::*;
use postfiat_types::{
    GovernanceAmendment, GovernanceState, VaultBridgeRouteProfileRecordV1,
    VaultBridgeRouteProfileV1,
    GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT as LOCK,
    GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT as AUTHORITY,
    VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1,
};

fn amendment(kind: &str, value: u32) -> GovernanceAmendment {
    GovernanceAmendment {
        kind: kind.into(),
        value,
        chain_id: "postfiat-local".into(),
        genesis_hash: "aa".repeat(48),
        protocol_version: 1,
        amendment_id: format!("{kind}:{value}"),
        instance_id: "instance".into(),
        proposal_id: "proposal".into(),
        certificate_id: "certificate".into(),
        proposer: "validator".into(),
        validators: vec!["validator".into()],
        quorum: 1,
        support: vec!["validator".into()],
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        votes: vec![],
        signed_authorizations: vec![],
    }
}

fn fixture() -> (
    Genesis,
    LedgerState,
    MlDsa65KeyPair,
    VaultBridgeRouteProfileV1,
) {
    let genesis = fixture_genesis("postfiat-local");
    let key = ml_dsa_65_keygen().unwrap();
    let issuer = fixture_address(&key.public_key);
    let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "pfUSDC", 1, 6).unwrap();
    let mut route: VaultBridgeRouteProfileV1 = serde_json::from_slice(include_bytes!(
        "../../../docs/evidence/arc-mvp-20260828/route-profile.corrected.json"
    ))
    .unwrap();
    route.asset_id = asset.asset_id.clone();
    route.activation_height = 5;
    let mut ledger = LedgerState::new(vec![fixture_account(
        issuer.clone(),
        100_000,
        Some(fixture_public(&key)),
    )]);
    ledger.asset_definitions.push(asset);
    let mut proof = arc_real_proof_propose_fixture().1.nav_proof_profiles[0].clone();
    proof.registered_by = issuer;
    ledger.nav_proof_profiles.push(
        proof
            .with_vault_bridge_route_policy_hash(route.profile_hash().unwrap())
            .unwrap(),
    );
    (genesis, ledger, key, route)
}

fn registration(
    genesis: &Genesis,
    ledger: &LedgerState,
    key: &MlDsa65KeyPair,
    id: &str,
    operator: &str,
) -> SignedAssetTransaction {
    let asset = &ledger.asset_definitions[0];
    signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        NAV_ASSET_REGISTER_TRANSACTION_KIND,
        ledger
            .account(&fixture_address(&key.public_key))
            .unwrap()
            .sequence
            + 1,
        AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
            asset_id: asset.asset_id.clone(),
            issuer: asset.issuer.clone(),
            reserve_operator: operator.into(),
            proof_profile: id.into(),
            valuation_unit: "USDC".into(),
            redemption_account: asset.issuer.clone(),
        }),
    )
}

fn weak_profiles(ledger: &mut LedgerState) -> Vec<String> {
    let proof = ledger.nav_proof_profiles[0].clone();
    let mut ids = vec!["legacy-oracle".to_string()];
    for kind in [
        NAV_PROFILE_VERIFIER_MULTI_FETCH,
        NAV_PROFILE_VERIFIER_PLACEHOLDER,
        NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT,
    ] {
        let confirmations = if kind == NAV_PROFILE_VERIFIER_MULTI_FETCH {
            6
        } else {
            0
        };
        let sibling = NavProofProfile::new_with_bridge_observer_min_confirmations(
            &proof.registered_by,
            kind,
            &proof.source_class,
            100,
            1,
            100,
            100,
            1,
            1,
            0,
            confirmations,
            &proof.vault_bridge_route_policy_hash,
            "",
            "",
            0,
            0,
        )
        .unwrap();
        ids.push(sibling.profile_id.clone());
        ledger.nav_proof_profiles.push(sibling);
    }
    let other = NavProofProfile::new(
        &proof.registered_by,
        NAV_PROFILE_VERIFIER_SP1_GROTH16,
        "not-a-bridge",
        100,
        1,
        100,
        100,
        1,
        0,
        0,
        &proof.valuation_policy_hash,
        &proof.sp1_program_vkey,
        "groth16",
        4096,
        16384,
    )
    .unwrap();
    let mut reserve = other.clone();
    reserve.source_class = proof.source_class;
    let reserve = reserve
        .with_nav_reserve_bindings(
            postfiat_types::NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1,
            "12".repeat(48),
            "13".repeat(48),
            10,
            false,
        )
        .unwrap();
    for profile in [other, reserve] {
        ids.push(profile.profile_id.clone());
        ledger.nav_proof_profiles.push(profile);
    }
    ids
}

#[test]
fn issuer_cannot_downgrade_any_bridge_proof_or_change_operator_on_failure() {
    let (genesis, mut ledger, key, _) = fixture();
    let weak = weak_profiles(&mut ledger);
    for kind in [
        NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1,
        NAV_PROFILE_VERIFIER_SP1_GROTH16,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1,
        NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
    ] {
        let mut state = ledger.clone();
        let mut proof = state.nav_proof_profiles[0].clone();
        proof.verifier_kind = kind.into();
        let proof = proof
            .with_vault_bridge_route_policy_hash("31".repeat(48))
            .unwrap();
        state.nav_proof_profiles.push(proof.clone());
        let tx = registration(&genesis, &state, &key, &proof.profile_id, "operator");
        let receipt = execute_asset_transaction(&genesis, &mut state, &tx, 1);
        assert!(receipt.accepted, "{receipt:?}");
        let before = state.clone();
        for id in &weak {
            let tx = registration(&genesis, &state, &key, id, "replacement");
            let receipt = execute_asset_transaction(&genesis, &mut state, &tx, 2);
            assert_eq!(receipt.code, "vault_bridge_proof_required", "{receipt:?}");
            assert_eq!(state, before);
        }
    }
}

fn govern(g: &mut GovernanceState, route: VaultBridgeRouteProfileV1) {
    let mut authorization = amendment(
        &postfiat_types::vault_bridge_route_amendment_kind(&route).unwrap(),
        route.route_epoch,
    );
    authorization.activation_height = route.activation_height;
    let record = VaultBridgeRouteProfileRecordV1 {
        schema: VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1.into(),
        profile_hash: route.profile_hash().unwrap(),
        authorized_height: route.activation_height,
        profile: route,
        governance_amendment_id: authorization.amendment_id.clone(),
        arc_bootstrap_hash: None,
    };
    record.validate().unwrap();
    g.amendments.push(authorization);
    g.vault_bridge_route_profiles.push(record);
}

#[test]
fn governed_registration_is_gated_and_binds_the_full_verifier_even_on_first_registration() {
    let _history = pin_historical_fixture();
    let (genesis, mut ledger, key, route) = fixture();
    let weak = weak_profiles(&mut ledger);
    let strict = AssetExecutionCompatibility::strict();
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    govern(&mut gov, route.clone());
    let legacy = gov.clone();
    gov.amendments.push(amendment(LOCK, 10));
    let rules = strict.with_governance_bindings(&gov);
    let old = strict.with_governance_bindings(&legacy);
    assert_ne!(rules.cache_key(), old.cache_key());
    for id in weak {
        let tx = registration(&genesis, &ledger, &key, &id, "operator");
        let mut before = ledger.clone();
        let mut historical = ledger.clone();
        let expected = execute_asset_transaction_with_replay_compatibility(
            &genesis,
            &mut historical,
            &tx,
            9,
            old,
        );
        assert!(expected.accepted, "{expected:?}");
        let replay = execute_asset_transaction_with_replay_compatibility(
            &genesis,
            &mut before,
            &tx,
            9,
            rules,
        );
        assert_eq!(replay, expected);
        assert_eq!(before, historical);
        assert!(ensure_vault_bridge_ingress_profile(&before, &route.asset_id, rules, 10).is_err());
        for height in [10, route.expires_at_height] {
            let mut trial = ledger.clone();
            let receipt = execute_asset_transaction_with_replay_compatibility(
                &genesis, &mut trial, &tx, height, rules,
            );
            assert_eq!(receipt.code, "vault_bridge_proof_required", "{receipt:?}");
            assert_eq!(trial, ledger);
        }
    }
    let proof = ledger.nav_proof_profiles[0].clone();
    let tx = registration(&genesis, &ledger, &key, &proof.profile_id, "operator");
    let receipt =
        crate::execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &tx, 10, rules);
    assert!(receipt.accepted, "{receipt:?}");
    ensure_vault_bridge_ingress_profile(&ledger, &route.asset_id, rules, 10).unwrap();
    for field in ["kind", "key", "source"] {
        let mut sibling = proof.clone();
        match field {
            "kind" => sibling.verifier_kind = NAV_PROFILE_VERIFIER_SP1_GROTH16.into(),
            "key" => sibling.sp1_program_vkey = format!("0x{}", "72".repeat(32)),
            _ => sibling.source_class = "vault_bridge:other".into(),
        }
        let other = sibling
            .with_vault_bridge_route_policy_hash(route.profile_hash().unwrap())
            .unwrap();
        let mut trial = ledger.clone();
        trial.nav_proof_profiles.push(other.clone());
        let tx = registration(&genesis, &trial, &key, &other.profile_id, "operator");
        let before = trial.clone();
        let receipt = crate::execute_asset_transaction_with_compatibility(
            &genesis, &mut trial, &tx, 11, rules,
        );
        assert_eq!(
            receipt.code, "vault_bridge_route_authority_mismatch",
            "{receipt:?}"
        );
        assert_eq!(trial, before);
    }
    let mut next = route.clone();
    next.route_epoch += 1;
    next.activation_height = 12;
    let rotated = proof
        .with_vault_bridge_route_policy_hash(next.profile_hash().unwrap())
        .unwrap();
    let tx = registration(&genesis, &ledger, &key, &rotated.profile_id, "new-operator");
    ledger.nav_proof_profiles.push(rotated);
    let receipt =
        crate::execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &tx, 11, rules);
    assert!(receipt.accepted, "{receipt:?}");
    assert!(ensure_vault_bridge_ingress_profile(&ledger, &route.asset_id, rules, 11).is_err());
    let staged_key = rules.cache_key();
    govern(&mut gov, next);
    let approved = strict.with_governance_bindings(&gov);
    assert_ne!(approved.cache_key(), staged_key);
    ensure_vault_bridge_ingress_profile(&ledger, &route.asset_id, approved, 12).unwrap();
}

#[test]
fn non_bridge_labels_still_rotate() {
    let (genesis, mut ledger, key, _) = fixture();
    for label in ["legacy-feed", "next-feed"] {
        let tx = registration(&genesis, &ledger, &key, label, "operator");
        let receipt = execute_asset_transaction(&genesis, &mut ledger, &tx, 10);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.nav_assets[0].proof_profile, label);
    }
}

#[test]
fn proof_rotation_preserves_operator_pinned_arc_deposit_through_finalization() {
    let (genesis, mut ledger, key, route) = fixture();
    let (_, arc, mut deposit) = arc_real_proof_propose_fixture();
    let operator = ml_dsa_65_keygen().unwrap();
    let address = fixture_address(&operator.public_key);
    ledger.accounts.push(fixture_account(
        address.clone(),
        100_000,
        Some(fixture_public(&operator)),
    ));
    let issuer = fixture_address(&key.public_key);
    deposit.asset_id = route.asset_id.clone();
    ledger.arc_finality_states = arc.arc_finality_states;
    let mut old = arc.nav_proof_profiles[0].clone();
    old.registered_by = address.clone();
    ledger.nav_proof_profiles.push(old.clone());
    let tx = registration(&genesis, &ledger, &key, &old.profile_id, &address);
    let receipt = execute_asset_transaction(&genesis, &mut ledger, &tx, 1);
    assert!(receipt.accepted, "{receipt:?}");
    apply_vault_bridge_deposit_propose_with_genesis(
        &genesis,
        &mut ledger,
        &deposit,
        2,
        AssetExecutionCompatibility::strict(),
    )
    .expect("real Arc proof admitted");

    let next = ledger.nav_proof_profiles[0].profile_id.clone();
    let before = ledger.clone();
    let unauthorized = registration(&genesis, &ledger, &operator, "legacy", &address);
    assert_eq!(
        execute_asset_transaction(&genesis, &mut ledger, &unauthorized, 3).code,
        "bad_asset_transaction_envelope"
    );
    assert_eq!(ledger, before);
    let drop_operator = registration(&genesis, &ledger, &key, &next, &issuer);
    let receipt = execute_asset_transaction(&genesis, &mut ledger, &drop_operator, 3);
    assert_eq!(receipt.code, "vault_bridge_operator_pinned", "{receipt:?}");
    assert_eq!(ledger, before);
    let rotate = registration(&genesis, &ledger, &key, &next, &address);
    let receipt = execute_asset_transaction(&genesis, &mut ledger, &rotate, 3);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        vault_bridge_route_policy_hash(
            vault_bridge_profile_for_asset(&ledger, &ledger.nav_assets[0]).unwrap()
        ),
        route.profile_hash().unwrap()
    );
    apply_vault_bridge_deposit_finalize(
        &mut ledger,
        &VaultBridgeDepositFinalizeOperation {
            asset_id: deposit.asset_id,
            evidence_root: deposit.evidence_root,
            finalizer: issuer,
        },
        4,
    )
    .expect("pinned proof remains finalizable");
    assert_eq!(
        ledger.vault_bridge_deposits[0].status,
        VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
    );
}

#[test]
fn signed_downgrade_replays_only_before_the_lock_and_authority_has_its_own_height() {
    let (genesis, mut ledger, key, route) = fixture();
    let observer = weak_profiles(&mut ledger)[1].clone();
    let proof = &ledger.nav_proof_profiles[0];
    let registration_tx = registration(&genesis, &ledger, &key, &proof.profile_id, "operator");
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(LOCK, 10));
    gov.amendments.push(amendment(AUTHORITY, 12));
    govern(&mut gov, route.clone());
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);

    let first = registration(&genesis, &ledger, &key, &observer, "operator");
    let replay = |state: &mut LedgerState, tx: &SignedAssetTransaction, height| {
        execute_asset_transaction_with_replay_compatibility(&genesis, state, tx, height, rules)
    };
    assert!(replay(&mut ledger.clone(), &first, 11).accepted);
    assert_eq!(
        replay(&mut ledger.clone(), &first, 12).code,
        "vault_bridge_proof_required"
    );
    assert!(replay(&mut ledger, &registration_tx, 8).accepted);
    let switch = registration(&genesis, &ledger, &key, &observer, "replacement");
    let mut old = ledger.clone();
    assert!(replay(&mut old, &switch, 9).accepted);
    assert_eq!(old.nav_assets[0].proof_profile, observer);

    // Even a successful historical downgrade cannot admit a fresh observer
    // deposit once the governed proof route takes effect.
    let mut evidence = arc_real_proof_propose_fixture().2.evidence;
    let hash = route.profile_hash().unwrap();
    evidence.route_binding =
        postfiat_types::vault_bridge_route_binding(&hash, route.route_epoch).unwrap();
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).unwrap();
    let propose = signed_asset_transaction_with_minimum_fee(
        &genesis,
        &old,
        &key,
        VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND,
        3,
        AssetTransactionOperation::VaultBridgeDepositPropose(VaultBridgeDepositProposeOperation {
            asset_id: route.asset_id,
            proposer: fixture_address(&key.public_key),
            evidence_root: vault_bridge_deposit_evidence_root(&evidence).unwrap(),
            evidence,
            policy_hash: hash,
            source_proof_kind: String::new(),
            source_proof_hash: String::new(),
            source_public_values_hash: String::new(),
            source_proof_bytes: vec![],
            source_public_values: vec![],
            expires_at_height: 200,
        }),
    );
    let historical = replay(&mut old.clone(), &propose, 9);
    assert!(historical.accepted, "{historical:?}");
    let poisoned = old.clone();
    assert_eq!(
        replay(&mut old, &propose, 12).code,
        "vault_bridge_route_authority_mismatch"
    );
    assert_eq!(old, poisoned);

    let before = ledger.clone();
    for height in [10, 11, 12, 13] {
        assert_eq!(
            replay(&mut ledger, &switch, height).code,
            "vault_bridge_proof_required"
        );
        assert_eq!(ledger, before);
    }
}

#[test]
fn proof_rotation_keeps_withdrawals_on_their_original_bucket() {
    let (genesis, mut ledger, key, route) = fixture();
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let proof = ledger.nav_proof_profiles[0].clone();
    let register = registration(&genesis, &ledger, &key, &proof.profile_id, &issuer);
    assert!(execute_asset_transaction(&genesis, &mut ledger, &register, 5).accepted);
    let mut bucket = VaultBridgeBucketState::new(
        &route.asset_id,
        route.source_domain(),
        route.profile_hash().unwrap(),
        6,
    )
    .unwrap();
    bucket.gross_receipt_atoms = 100;
    bucket.counted_value_atoms = 100;
    bucket.redemption_queue_atoms = 50;
    bucket.validate().unwrap();
    let redemption = VaultBridgeRedemption::new(
        &genesis.chain_id,
        "holder",
        &issuer,
        &route.asset_id,
        &bucket.bucket_id,
        route.source_domain(),
        7,
        50,
        1,
        "c4".repeat(48),
        format!("evm-erc20:{}:0x{}", route.source_chain_id, "33".repeat(20)),
        "d5".repeat(48),
        7,
    )
    .unwrap();
    let settlement = VaultBridgeRedeemSettleOperation {
        issuer_or_redemption_account: issuer.clone(),
        asset_id: route.asset_id,
        redemption_id: redemption.redemption_id.clone(),
        settlement_receipt_hash: "ee".repeat(48),
        settled_atoms: 50,
        withdrawal_observations: vec![],
    };
    ledger.vault_bridge_bucket_states.push(bucket);
    ledger.vault_bridge_redemptions.push(redemption);
    let next = proof
        .with_vault_bridge_route_policy_hash("df".repeat(48))
        .unwrap();
    let rotate = registration(&genesis, &ledger, &key, &next.profile_id, &issuer);
    ledger.nav_proof_profiles.push(next);
    assert!(execute_asset_transaction(&genesis, &mut ledger, &rotate, 8).accepted);
    apply_vault_bridge_redeem_settle(&mut ledger, &settlement, 9).unwrap();
    assert_eq!(
        ledger.vault_bridge_bucket_states[0].redemption_queue_atoms,
        0
    );
    assert_eq!(
        ledger.vault_bridge_redemptions[0].state,
        VAULT_BRIDGE_REDEMPTION_STATE_SETTLED
    );
}

#[test]
fn finalized_deposit_keeps_operator_pinned_past_expiry_and_cancelled_does_not() {
    let (genesis, mut ledger, key, route) = fixture();
    let (_, arc, mut deposit) = arc_real_proof_propose_fixture();
    let operator = ml_dsa_65_keygen().unwrap();
    let address = fixture_address(&operator.public_key);
    ledger.accounts.push(fixture_account(
        address.clone(),
        100_000,
        Some(fixture_public(&operator)),
    ));
    let issuer = fixture_address(&key.public_key);
    deposit.asset_id = route.asset_id.clone();
    ledger.arc_finality_states = arc.arc_finality_states;
    let mut old = arc.nav_proof_profiles[0].clone();
    old.registered_by = address.clone();
    ledger.nav_proof_profiles.push(old.clone());
    let tx = registration(&genesis, &ledger, &key, &old.profile_id, &address);
    assert!(execute_asset_transaction(&genesis, &mut ledger, &tx, 1).accepted);
    apply_vault_bridge_deposit_propose_with_genesis(
        &genesis,
        &mut ledger,
        &deposit,
        2,
        AssetExecutionCompatibility::strict(),
    )
    .expect("real Arc proof admitted");
    apply_vault_bridge_deposit_finalize(
        &mut ledger,
        &VaultBridgeDepositFinalizeOperation {
            asset_id: deposit.asset_id.clone(),
            evidence_root: deposit.evidence_root.clone(),
            finalizer: issuer.clone(),
        },
        3,
    )
    .expect("deposit finalized");
    let after_expiry = ledger.vault_bridge_deposits[0].expires_at_height + 10;
    let next = ledger.nav_proof_profiles[0].profile_id.clone();
    let drop_operator = registration(&genesis, &ledger, &key, &next, &issuer);
    let receipt = execute_asset_transaction(&genesis, &mut ledger, &drop_operator, after_expiry);
    assert_eq!(receipt.code, "vault_bridge_operator_pinned", "{receipt:?}");

    // Once cancelled instead of finalized, dropping the operator is permitted.
    ledger.vault_bridge_deposits[0].status =
        postfiat_types::VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED.to_string();
    let drop_after_cancel = registration(&genesis, &ledger, &key, &next, &issuer);
    let receipt =
        execute_asset_transaction(&genesis, &mut ledger, &drop_after_cancel, after_expiry);
    assert!(receipt.accepted, "{receipt:?}");
}

#[test]
fn solana_governed_route_is_excluded_from_evm_nav_registration_lock() {
    let (genesis, mut ledger, key, _) = fixture();
    let asset_id = ledger.asset_definitions[0].asset_id.clone();
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    gov.amendments.push(amendment(LOCK, 5));
    let client = postfiat_types::SolanaLightClient {
        epoch: 10,
        validator_set_hash: "04".repeat(32),
        total_stake: "600".into(),
        known_key_table_hash: "05".repeat(32),
        handoff: None,
    };
    let solana_route = VaultBridgeRouteProfileV1 {
        schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.into(),
        route_id: postfiat_types::SOLANA_USDC_ROUTE.into(),
        asset_id,
        source_chain_id: 0,
        vault_address: "07".repeat(32),
        token_address: "08".repeat(32),
        vault_runtime_code_hash: String::new(),
        token_runtime_code_hash: String::new(),
        route_epoch: 1,
        verifier_kind: postfiat_types::SOLANA_DEPOSIT_PROOF.into(),
        verifier_program_vkey: format!("0x{}", "01".repeat(32)),
        verifier_policy_hash: String::new(),
        verifier_proof_encoding: postfiat_types::NAV_SP1_PROOF_ENCODING_GROTH16.into(),
        evidence_tier: postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.into(),
        min_attestations: 0,
        minimum_confirmations: 0,
        min_challenge_bond: 0,
        max_proof_bytes: 4096,
        max_public_values_bytes: 16384,
        max_snapshot_age_blocks: 100,
        challenge_window_blocks: 1,
        max_epoch_gap_blocks: 100,
        settle_deadline_blocks: 10,
        activation_height: 5,
        expires_at_height: 1000,
        solana: Some(postfiat_types::SolanaRoutePins {
            safety: None,
            genesis_hash: "01".repeat(32),
            route_binding: postfiat_types::solana_deposit_route_binding(
                &genesis.chain_id,
                &genesis_hash(&genesis),
                postfiat_types::SOLANA_USDC_ROUTE,
                &"01".repeat(32),
                &"07".repeat(32),
            )
            .unwrap(),
            shred_version: 50093,
            handoff_program_vkey: format!("0x{}", "02".repeat(32)),
            slots_per_epoch: 100,
            epoch_warmup: false,
            recorder_program: "06".repeat(32),
            anchor_slot: 1010,
            anchor: client,
        }),
    };
    govern(&mut gov, solana_route);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);

    // A Solana-only governed route uses independent signed pins, so EVM NAV
    // label registration is unaffected until bound to an EVM proof profile.
    let tx = registration(&genesis, &ledger, &key, "solana-only-label", "operator");
    let receipt =
        crate::execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &tx, 6, rules);
    assert!(receipt.accepted, "{receipt:?}");

    // Once bound to an EVM proof profile, downgrading back to human signers is blocked.
    let weak = weak_profiles(&mut ledger);
    let proof_id = ledger.nav_proof_profiles[0].profile_id.clone();
    let bind = registration(&genesis, &ledger, &key, &proof_id, "operator");
    assert!(
        crate::execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &bind, 7, rules)
            .accepted
    );
    let downgrade = registration(&genesis, &ledger, &key, &weak[1], "operator");
    let receipt = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &downgrade,
        8,
        rules,
    );
    assert_eq!(receipt.code, "vault_bridge_proof_required", "{receipt:?}");
}
