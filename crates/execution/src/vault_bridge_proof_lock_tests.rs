use super::*;
use postfiat_types::{
    GovernanceAmendment, GovernanceState, VaultBridgeRouteProfileRecordV1,
    VaultBridgeRouteProfileV1,
    GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT as LOCK,
    GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT as AUTHORITY,
    VAULT_BRIDGE_ROUTE_PROFILE_RECORD_SCHEMA_V1,
};

pub(crate) fn amendment(kind: &str, value: u32) -> GovernanceAmendment {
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

fn execute_locked(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    tx: &SignedAssetTransaction,
    height: u64,
) -> Receipt {
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(amendment(LOCK, 1));
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    crate::execute_asset_transaction_with_compatibility(genesis, ledger, tx, height, rules)
}

#[test]
fn only_a_scheduled_lock_activates_the_rule() {
    let strict = AssetExecutionCompatibility::strict();
    assert!(strict.bridge_verification_rules_active(1));
    assert!(!strict.vault_bridge_proof_lock_v1_active(u64::MAX));
    let mut gov = GovernanceState::new(1);
    assert_eq!(gov.vault_bridge_proof_lock_v1_activation_height(), None);
    assert!(!strict
        .with_governance_bindings(&gov)
        .vault_bridge_proof_lock_v1_active(u64::MAX));
    gov.amendments.push(amendment(LOCK, 10));
    let rules = strict.with_governance_bindings(&gov);
    assert!(!rules.vault_bridge_proof_lock_v1_active(9));
    assert!(rules.vault_bridge_proof_lock_v1_active(10));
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
    registration_for_asset(
        genesis,
        ledger,
        key,
        &ledger.asset_definitions[0],
        id,
        operator,
    )
}

fn registration_for_asset(
    genesis: &Genesis,
    ledger: &LedgerState,
    key: &MlDsa65KeyPair,
    asset: &AssetDefinition,
    id: &str,
    operator: &str,
) -> SignedAssetTransaction {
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
        let receipt = execute_locked(&genesis, &mut state, &tx, 1);
        assert!(receipt.accepted, "{receipt:?}");
        let before = state.clone();
        for id in &weak {
            let tx = registration(&genesis, &state, &key, id, "replacement");
            let receipt = execute_locked(&genesis, &mut state, &tx, 2);
            assert_eq!(receipt.code, "vault_bridge_proof_required", "{receipt:?}");
            assert_eq!(state, before);
        }
    }
}

pub(crate) fn govern(g: &mut GovernanceState, route: VaultBridgeRouteProfileV1) {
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
        let receipt = execute_locked(&genesis, &mut ledger, &tx, 10);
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
    let receipt = execute_locked(&genesis, &mut ledger, &tx, 1);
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
        execute_locked(&genesis, &mut ledger, &unauthorized, 3).code,
        "bad_asset_transaction_envelope"
    );
    assert_eq!(ledger, before);
    let drop_operator = registration(&genesis, &ledger, &key, &next, &issuer);
    let receipt = execute_locked(&genesis, &mut ledger, &drop_operator, 3);
    assert_eq!(receipt.code, "vault_bridge_operator_pinned", "{receipt:?}");
    assert_eq!(ledger, before);
    let rotate = registration(&genesis, &ledger, &key, &next, &address);
    let receipt = execute_locked(&genesis, &mut ledger, &rotate, 3);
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

fn proofless_deposit_fixture(
    observer_approved: bool,
) -> (Genesis, LedgerState, MlDsa65KeyPair, GovernanceState) {
    let (genesis, mut ledger, key, mut route) = fixture();
    if observer_approved {
        // Match the multi-fetch profile in weak_profiles exactly.
        route.verifier_kind = NAV_PROFILE_VERIFIER_MULTI_FETCH.into();
        route.evidence_tier =
            postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_INDEPENDENTLY_OBSERVED.into();
        route.verifier_policy_hash.clear();
        route.verifier_program_vkey.clear();
        route.verifier_proof_encoding.clear();
        route.max_proof_bytes = 0;
        route.max_public_values_bytes = 0;
        route.max_epoch_gap_blocks = 100;
        route.settle_deadline_blocks = 100;
        route.min_challenge_bond = 1;
        route.min_attestations = 1;
        route.minimum_confirmations = 6;
        ledger.nav_proof_profiles[0] = ledger.nav_proof_profiles[0]
            .clone()
            .with_vault_bridge_route_policy_hash(route.profile_hash().unwrap())
            .unwrap();
    }
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(amendment(AUTHORITY, 5));
    govern(&mut governance, route.clone());
    governance.amendments.push(amendment(LOCK, 10));
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let issuer = fixture_address(&key.public_key);
    let proof = ledger.nav_proof_profiles[0].profile_id.clone();
    let weak = weak_profiles(&mut ledger)[1].clone();
    let bind = registration(&genesis, &ledger, &key, &proof, &issuer);
    let execute = |ledger: &mut LedgerState, tx: &SignedAssetTransaction, height| {
        crate::execute_asset_transaction_with_compatibility(&genesis, ledger, tx, height, rules)
    };
    assert!(execute(&mut ledger, &bind, 5).accepted);
    let switch = registration(&genesis, &ledger, &key, &weak, &issuer);
    assert!(execute(&mut ledger, &switch, 6).accepted);

    let mut evidence = arc_real_proof_propose_fixture().2.evidence;
    let hash = route.profile_hash().unwrap();
    evidence.route_binding = vault_bridge_route_binding(&hash, route.route_epoch).unwrap();
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).unwrap();
    let root = vault_bridge_deposit_evidence_root(&evidence).unwrap();
    ledger.trustlines.push(
        TrustLine::new(
            &evidence.pftl_recipient,
            &issuer,
            &route.asset_id,
            evidence.amount_atoms,
            0,
        )
        .unwrap(),
    );
    let mut record = VaultBridgeDepositRecord::new(
        &route.asset_id,
        &root,
        evidence.clone(),
        &hash,
        "",
        "",
        "",
        &issuer,
        7,
        200,
    )
    .unwrap();
    let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
    record.attestations.push(VaultBridgeDepositAttestation {
        attestor: issuer.clone(),
        pass: true,
        observation_root: vault_bridge_deposit_observation_root(&observation).unwrap(),
        attested_at_height: 8,
        observation: Some(observation),
    });
    record.validate().unwrap();
    ledger.vault_bridge_deposits.push(record);
    (genesis, ledger, key, governance)
}

fn deposit_operations(
    ledger: &LedgerState,
) -> (
    VaultBridgeDepositFinalizeOperation,
    VaultBridgeDepositClaimOperation,
) {
    let record = &ledger.vault_bridge_deposits[0];
    let evidence = &record.evidence;
    let finalize = VaultBridgeDepositFinalizeOperation {
        asset_id: record.asset_id.clone(),
        evidence_root: record.evidence_root.clone(),
        finalizer: ledger.nav_assets[0].issuer.clone(),
    };
    let claim = VaultBridgeDepositClaimOperation {
        claimer: evidence.pftl_recipient.clone(),
        asset_id: record.asset_id.clone(),
        evidence_root: record.evidence_root.clone(),
        policy_hash: record.policy_hash.clone(),
        route_epoch: 0,
        recipient: evidence.pftl_recipient.clone(),
        amount_atoms: evidence.amount_atoms,
    };
    (finalize, claim)
}

#[test]
fn proofless_deposits_from_the_vote_window_cannot_finalize_or_mint_after_activation() {
    let (genesis, mut ledger, key, governance) = proofless_deposit_fixture(false);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let issuer = fixture_address(&key.public_key);
    let proof = ledger.nav_proof_profiles[0].profile_id.clone();
    let execute = |ledger: &mut LedgerState, tx: &SignedAssetTransaction, height| {
        crate::execute_asset_transaction_with_compatibility(&genesis, ledger, tx, height, rules)
    };
    let (finalize, claim) = deposit_operations(&ledger);
    let pending = ledger.clone();
    apply_vault_bridge_deposit_finalize_with_compatibility(&mut ledger, &finalize, 9, rules)
        .unwrap();
    let claimed =
        simulate_vault_bridge_deposit_claim(&genesis, &ledger, &claim, 9, rules, &[]).unwrap();
    assert_eq!(claimed.trustlines[0].balance, claim.amount_atoms);
    for restore in [false, true] {
        let mut trial = pending.clone();
        let mut finalized = ledger.clone();
        let expected = if restore {
            let bind = registration(&genesis, &trial, &key, &proof, &issuer);
            assert!(execute(&mut trial, &bind, 9).accepted);
            assert!(execute(&mut finalized, &bind, 9).accepted);
            "vault_bridge_proof_required"
        } else {
            "vault_bridge_route_authority_mismatch"
        };
        let before = trial.clone();
        assert_eq!(
            apply_vault_bridge_deposit_finalize_with_compatibility(
                &mut trial, &finalize, 10, rules,
            )
            .unwrap_err()
            .0,
            expected
        );
        assert_eq!(trial, before);
        assert_eq!(
            simulate_vault_bridge_deposit_claim(&genesis, &finalized, &claim, 10, rules, &[],)
                .unwrap_err()
                .0,
            expected
        );
    }
}

fn receipt_operations(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    recipient: &str,
) -> (VaultBridgeReceiptCountOperation, SignedAssetTransaction) {
    let record = &ledger.vault_bridge_deposits[0];
    let evidence = &record.evidence;
    let nav = &mut ledger.nav_assets[0];
    nav.finalized_epoch = 1;
    nav.finalized_at_height = 9;
    nav.finalized_reserve_packet_hash = "c4".repeat(48);
    nav.nav_per_unit = VAULT_BRIDGE_UNIT;
    ledger.trustlines.push(
        TrustLine::new(
            recipient,
            &nav.issuer,
            &record.asset_id,
            evidence.amount_atoms,
            0,
        )
        .unwrap(),
    );
    let receipt = pending_receipt(genesis, record);
    let count = VaultBridgeReceiptCountOperation {
        operator: nav.issuer.clone(),
        asset_id: record.asset_id.clone(),
        receipt_id: receipt.receipt_id.clone(),
        haircut_bps: 0,
        counted_value_atoms: receipt.amount_atoms,
        evidence_root: record.evidence_root.clone(),
        policy_hash: record.policy_hash.clone(),
    };
    let mint = VaultBridgeMintFromReceiptsOperation {
        issuer: nav.issuer.clone(),
        to: recipient.into(),
        asset_id: record.asset_id.clone(),
        bucket_id: receipt.bucket_id.clone(),
        amount_atoms: receipt.amount_atoms,
        receipt_ids: vec![receipt.receipt_id.clone()],
        epoch: 1,
        reserve_packet_hash: nav.finalized_reserve_packet_hash.clone(),
    };
    ledger.vault_bridge_receipts.push(receipt);
    let tx = signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND,
        ledger.account(&mint.issuer).unwrap().sequence + 1,
        AssetTransactionOperation::VaultBridgeMintFromReceipts(mint),
    );
    (count, tx)
}

fn pending_receipt(genesis: &Genesis, record: &VaultBridgeDepositRecord) -> VaultBridgeReceipt {
    let evidence = &record.evidence;
    VaultBridgeReceipt::new(
        &genesis.chain_id,
        &record.asset_id,
        evidence.source_domain(),
        evidence.source_asset_ref(),
        VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
        evidence.amount_atoms,
        evidence.source_tx_or_attestation(),
        evidence.finality_ref(),
        evidence.vault_id(),
        &record.policy_hash,
        9,
        record.expires_at_height,
        Some(evidence.clone()),
    )
    .unwrap()
}

fn finalized_proofless_fixture() -> (Genesis, LedgerState, MlDsa65KeyPair, GovernanceState) {
    let (genesis, mut ledger, key, governance) = proofless_deposit_fixture(false);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let issuer = fixture_address(&key.public_key);
    let (finalize, _) = deposit_operations(&ledger);
    apply_vault_bridge_deposit_finalize_with_compatibility(&mut ledger, &finalize, 9, rules)
        .unwrap();
    // Restoring the approved binding cannot turn an attestation into a proof.
    let restore = registration(
        &genesis,
        &ledger,
        &key,
        &ledger.nav_proof_profiles[0].profile_id,
        &issuer,
    );
    assert!(
        crate::execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &restore,
            9,
            rules
        )
        .accepted
    );
    (genesis, ledger, key, governance)
}

fn assert_pre_activation_replay(
    genesis: &Genesis,
    replay: &mut LedgerState,
    tx: &SignedAssetTransaction,
    rules: AssetExecutionRules<'_>,
) {
    let mut historical = replay.clone();
    let expected = crate::execute_asset_transaction(genesis, &mut historical, tx, 9);
    assert!(expected.accepted, "{expected:?}");
    assert_eq!(
        execute_asset_transaction_with_replay_compatibility(genesis, replay, tx, 9, rules),
        expected
    );
    assert_eq!(*replay, historical);
    #[cfg(feature = "keyed-ledger")]
    {
        let root = |state: &LedgerState| {
            postfiat_state_engine::bare_root(postfiat_types::keyed_ledger::entries(state).unwrap())
                .unwrap()
        };
        assert_eq!(root(replay), root(&historical));
    }
}

#[test]
fn proofless_receipts_cannot_be_counted_or_minted_across_activation() {
    let (genesis, mut ledger, key, governance) = finalized_proofless_fixture();
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let recipient = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);
    let (count, mint) = receipt_operations(&genesis, &mut ledger, &key, &recipient);
    let before = ledger.clone();
    assert_eq!(
        apply_vault_bridge_receipt_count(&mut ledger, &count, 10, false, rules)
            .unwrap_err()
            .0,
        "vault_bridge_proof_required"
    );
    assert_eq!(ledger, before);

    // Count before activation so the mint itself must check the backing.
    let mut historical = ledger.clone();
    apply_vault_bridge_receipt_count(
        &mut historical,
        &count,
        9,
        false,
        AssetExecutionCompatibility::strict(),
    )
    .unwrap();
    apply_vault_bridge_receipt_count(&mut ledger, &count, 9, false, rules).unwrap();
    assert_eq!(ledger, historical);
    let before = ledger.clone();
    assert_pre_activation_replay(&genesis, &mut ledger.clone(), &mint, rules);
    for height in [10, 11] {
        let result = crate::execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &mint,
            height,
            rules,
        );
        assert_eq!(result.code, "vault_bridge_proof_required", "{result:?}");
        assert_eq!(ledger, before);
    }
}

fn finalized_proved_fixture() -> (
    Genesis,
    LedgerState,
    MlDsa65KeyPair,
    VaultBridgeRouteProfileV1,
) {
    let (genesis, mut ledger, key, route) = fixture();
    let (_, arc, mut deposit) = arc_real_proof_propose_fixture();
    let issuer = fixture_address(&key.public_key);
    deposit.asset_id = route.asset_id.clone();
    ledger.arc_finality_states = arc.arc_finality_states;
    let mut profile = arc.nav_proof_profiles[0].clone();
    profile.registered_by = issuer.clone();
    let bind = registration(&genesis, &ledger, &key, &profile.profile_id, &issuer);
    ledger.nav_proof_profiles.push(profile);
    assert!(execute_locked(&genesis, &mut ledger, &bind, 1).accepted);
    apply_vault_bridge_deposit_propose_with_genesis(
        &genesis,
        &mut ledger,
        &deposit,
        2,
        AssetExecutionCompatibility::strict(),
    )
    .unwrap();
    let finalize = VaultBridgeDepositFinalizeOperation {
        asset_id: deposit.asset_id,
        evidence_root: deposit.evidence_root,
        finalizer: issuer,
    };
    apply_vault_bridge_deposit_finalize(&mut ledger, &finalize, 3).unwrap();
    (genesis, ledger, key, route)
}

#[test]
fn proved_receipt_can_be_counted_and_minted_after_activation() {
    let (genesis, mut ledger, key, _) = finalized_proved_fixture();
    let recipient = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);
    let (count, mint) = receipt_operations(&genesis, &mut ledger, &key, &recipient);
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(amendment(LOCK, 10));
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    apply_vault_bridge_receipt_count(&mut ledger, &count, 10, false, rules).unwrap();
    let mut missing = ledger.clone();
    missing.vault_bridge_deposits.clear();
    let refused = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut missing,
        &mint,
        11,
        rules,
    );
    assert_eq!(refused.code, "vault_bridge_deposit_not_finalized");
    let result = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &mint,
        11,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    assert_eq!(ledger.trustlines[0].balance, count.counted_value_atoms);
}

fn nav_subscription(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
) -> SignedAssetTransaction {
    let issuer = fixture_address(&key.public_key);
    let asset = AssetDefinition::new(&genesis.chain_id, &issuer, "NAV", 2, 6).unwrap();
    let nav =
        NavTrackedAsset::new(&asset.asset_id, &issuer, &issuer, "nav", "USDC", &issuer).unwrap();
    ledger.nav_assets.push(nav);
    let receipt = &ledger.vault_bridge_receipts[0];
    let allocation = VaultBridgeNavSubscriptionAllocateOperation {
        operator: issuer.clone(),
        nav_asset_id: asset.asset_id.clone(),
        settlement_asset_id: receipt.asset_id.clone(),
        settlement_bucket_id: receipt.bucket_id.clone(),
        settlement_receipt_id: receipt.receipt_id.clone(),
        settlement_amount_atoms: 1,
        consume_supply_owner: None,
        consume_supply_allocation_id: None,
        nav_recipient: None,
        subscription_id: None,
    };
    ledger.asset_definitions.push(asset);
    signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND,
        ledger.account(&issuer).unwrap().sequence + 1,
        AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(allocation),
    )
}

// The subscription covers one atom. A two-atom payout must draw a second
// atom from the free balance of the counted receipt.
fn nav_settlement(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    owner: &str,
    amount: u64,
) -> SignedAssetTransaction {
    let nav = &ledger.nav_assets[1];
    let allocation = &mut ledger.vault_bridge_allocations[0];
    allocation.retired_at_height = allocation.created_at_height;
    let redemption = NavRedemption::new_with_unit_scale(
        &genesis.chain_id,
        owner,
        &nav.issuer,
        &nav.asset_id,
        1,
        amount,
        1,
        VAULT_BRIDGE_UNIT,
        VAULT_BRIDGE_UNIT.into(),
        "ab".repeat(48),
    )
    .unwrap();
    let settle = NavRedeemSettleOperation {
        issuer: nav.issuer.clone(),
        asset_id: nav.asset_id.clone(),
        redemption_id: redemption.redemption_id.clone(),
        settlement_receipt_hash: "0c".repeat(48),
        settlement_asset_id: allocation.asset_id.clone(),
        settlement_bucket_id: allocation.bucket_id.clone(),
        settlement_allocation_id: allocation.allocation_id.clone(),
        settlement_amount_atoms: amount,
    };
    ledger.nav_redemptions.push(redemption);
    signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        NAV_REDEEM_SETTLE_TRANSACTION_KIND,
        ledger.account(&nav.issuer).unwrap().sequence + 1,
        AssetTransactionOperation::NavRedeemSettle(settle),
    )
}

#[test]
fn proofless_receipt_cannot_fund_nav_subscription_or_redemption_top_up_across_activation() {
    let (genesis, mut ledger, key, governance) = finalized_proofless_fixture();
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let owner = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);
    let (count, _) = receipt_operations(&genesis, &mut ledger, &key, &owner);
    apply_vault_bridge_receipt_count(&mut ledger, &count, 9, false, rules).unwrap();

    let check_boundary = |state: &mut LedgerState, tx: &SignedAssetTransaction, expected: &str| {
        let before = state.clone();
        let refused =
            crate::execute_asset_transaction_with_compatibility(&genesis, state, tx, 10, rules);
        assert_eq!(refused.code, expected, "{refused:?}");
        assert_eq!(*state, before);
        assert_pre_activation_replay(&genesis, state, tx, rules);
    };
    let allocate = nav_subscription(&genesis, &mut ledger, &key);
    check_boundary(&mut ledger, &allocate, "vault_bridge_proof_required");

    // Releasing existing collateral alone must remain possible.
    let mut release = ledger.clone();
    let covered = nav_settlement(&genesis, &mut release, &key, &owner, 1);
    let result = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut release,
        &covered,
        10,
        rules,
    );
    assert!(result.accepted, "{result:?}");

    let top_up = nav_settlement(&genesis, &mut ledger, &key, &owner, 2);
    check_boundary(
        &mut ledger,
        &top_up,
        "insufficient_vault_bridge_receipt_capacity",
    );
}

#[test]
fn nav_redemption_top_up_skips_an_older_proofless_receipt_in_the_same_bucket() {
    let (genesis, mut ledger, key, route) = finalized_proved_fixture();
    let mut governance = GovernanceState::new(1);
    governance
        .amendments
        .extend([amendment(AUTHORITY, 5), amendment(LOCK, 10)]);
    govern(&mut governance, route);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let owner = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);

    // Count a distinct legacy deposit before the real Arc receipt in this bucket.
    let proved = ledger.vault_bridge_deposits.remove(0);
    let mut old = proved.clone();
    old.evidence.nonce = "ab".repeat(32);
    old.evidence.log_index += 1;
    old.evidence.deposit_id = vault_bridge_deposit_id(&old.evidence).unwrap();
    old.evidence_root = vault_bridge_deposit_evidence_root(&old.evidence).unwrap();
    old.source_proof_kind.clear();
    old.source_proof_hash.clear();
    old.source_public_values_hash.clear();
    old.validate().unwrap();
    ledger.vault_bridge_deposits.push(old);
    ledger.vault_bridge_deposits.push(proved);
    let (count, _) = receipt_operations(&genesis, &mut ledger, &key, &owner);
    apply_vault_bridge_receipt_count(&mut ledger, &count, 9, false, rules).unwrap();
    let allocate = nav_subscription(&genesis, &mut ledger, &key);
    assert_pre_activation_replay(&genesis, &mut ledger, &allocate, rules);
    // Restore the approved binding while retaining the historical bucket.
    ledger.nav_assets[0].proof_profile = ledger.nav_proof_profiles[0].profile_id.clone();
    let top_up = nav_settlement(&genesis, &mut ledger, &key, &owner, 2);
    let settle = |state: &mut LedgerState| {
        crate::execute_asset_transaction_with_compatibility(&genesis, state, &top_up, 11, rules)
    };
    let before = ledger.clone();
    assert_eq!(
        settle(&mut ledger).code,
        "insufficient_vault_bridge_receipt_capacity"
    );
    assert_eq!(ledger, before);

    let proved = &ledger.vault_bridge_deposits[1];
    let receipt = pending_receipt(&genesis, proved);
    assert_eq!(receipt.bucket_id, ledger.vault_bridge_receipts[0].bucket_id);
    let proved_count = VaultBridgeReceiptCountOperation {
        receipt_id: receipt.receipt_id.clone(),
        evidence_root: proved.evidence_root.clone(),
        ..count
    };
    ledger.vault_bridge_receipts.push(receipt);
    apply_vault_bridge_receipt_count(&mut ledger, &proved_count, 9, false, rules).unwrap();
    let mut replay = ledger.clone();
    assert_pre_activation_replay(&genesis, &mut replay, &top_up, rules);
    assert_eq!(replay.vault_bridge_receipts[0].allocated_value_atoms, 2);
    assert_eq!(replay.vault_bridge_receipts[1].allocated_value_atoms, 0);

    let result = settle(&mut ledger);
    assert!(result.accepted, "{result:?}");
    assert_eq!(
        ledger.vault_bridge_receipts[0],
        before.vault_bridge_receipts[0]
    );
    assert_eq!(ledger.vault_bridge_receipts[1].allocated_value_atoms, 1);
    assert_eq!(ledger.trustlines[0].balance, 2);
}

#[test]
fn proved_receipt_can_top_up_nav_redemption_across_activation() {
    let (genesis, mut ledger, key, route) = finalized_proved_fixture();
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(amendment(AUTHORITY, 5));
    governance.amendments.push(amendment(LOCK, 10));
    govern(&mut governance, route);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let owner = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);
    let (count, _) = receipt_operations(&genesis, &mut ledger, &key, &owner);
    apply_vault_bridge_receipt_count(&mut ledger, &count, 9, false, rules).unwrap();
    let allocate = nav_subscription(&genesis, &mut ledger, &key);
    let result = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &allocate,
        9,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    let top_up = nav_settlement(&genesis, &mut ledger, &key, &owner, 2);
    let result = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &top_up,
        10,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    assert_eq!(ledger.vault_bridge_receipts[0].allocated_value_atoms, 2);
    assert_eq!(ledger.trustlines[0].balance, 2);
}

#[test]
fn approved_observer_route_keeps_all_six_deposit_and_receipt_operations_open() {
    let (genesis, mut ledger, key, governance) = proofless_deposit_fixture(true);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&governance);
    let (finalize, claim) = deposit_operations(&ledger);
    apply_vault_bridge_deposit_finalize_with_compatibility(&mut ledger, &finalize, 10, rules)
        .unwrap();
    simulate_vault_bridge_deposit_claim(&genesis, &ledger, &claim, 10, rules, &[]).unwrap();

    let owner = fixture_address(&ml_dsa_65_keygen().unwrap().public_key);
    let (count, mint) = receipt_operations(&genesis, &mut ledger, &key, &owner);
    apply_vault_bridge_receipt_count(&mut ledger, &count, 10, false, rules).unwrap();
    let execute = |state: &mut LedgerState, tx: &SignedAssetTransaction| {
        let result =
            crate::execute_asset_transaction_with_compatibility(&genesis, state, tx, 10, rules);
        assert!(result.accepted, "{result:?}");
    };
    execute(&mut ledger.clone(), &mint);
    let allocate = nav_subscription(&genesis, &mut ledger, &key);
    execute(&mut ledger, &allocate);
    let top_up = nav_settlement(&genesis, &mut ledger, &key, &owner, 2);
    execute(&mut ledger, &top_up);
    assert_eq!(ledger.vault_bridge_receipts[0].allocated_value_atoms, 2);
}

fn queued_withdrawal(
    operator: Option<&str>,
) -> (
    Genesis,
    LedgerState,
    MlDsa65KeyPair,
    VaultBridgeRouteProfileV1,
    VaultBridgeRedeemSettleOperation,
) {
    let (genesis, mut ledger, key, route) = fixture();
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let proof = ledger.nav_proof_profiles[0].clone();
    let register = registration(
        &genesis,
        &ledger,
        &key,
        &proof.profile_id,
        operator.unwrap_or(&issuer),
    );
    assert!(execute_locked(&genesis, &mut ledger, &register, 5).accepted);
    let mut bucket = VaultBridgeBucketState::new(
        &route.asset_id,
        route.source_domain(),
        route.profile_hash().unwrap(),
        6,
    )
    .unwrap();
    bucket.gross_receipt_atoms = 100;
    bucket.counted_value_atoms = 50;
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
        asset_id: route.asset_id.clone(),
        redemption_id: redemption.redemption_id.clone(),
        settlement_receipt_hash: "ee".repeat(48),
        settled_atoms: 50,
        withdrawal_observations: vec![],
    };
    ledger.vault_bridge_bucket_states.push(bucket);
    ledger.vault_bridge_redemptions.push(redemption);
    (genesis, ledger, key, route, settlement)
}

#[test]
fn proof_rotation_keeps_withdrawals_on_their_original_bucket() {
    let (genesis, mut ledger, key, _, settlement) = queued_withdrawal(None);
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let next = ledger.nav_proof_profiles[0]
        .clone()
        .with_vault_bridge_route_policy_hash("df".repeat(48))
        .unwrap();
    let rotate = registration(&genesis, &ledger, &key, &next.profile_id, &issuer);
    ledger.nav_proof_profiles.push(next);
    assert!(execute_locked(&genesis, &mut ledger, &rotate, 8).accepted);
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

fn register_sibling(ledger: &mut LedgerState, registrant: &str) -> String {
    let mut sibling = ledger.nav_proof_profiles[0].clone();
    sibling.registered_by = registrant.into();
    sibling.sp1_program_vkey = format!("0x{}", "72".repeat(32));
    let policy = sibling.vault_bridge_route_policy_hash.clone();
    let sibling = sibling.with_vault_bridge_route_policy_hash(policy).unwrap();
    let id = sibling.profile_id.clone();
    ledger.nav_proof_profiles.push(sibling);
    id
}

#[test]
fn proof_rotation_cannot_make_a_queued_withdrawal_ambiguous_or_switch_its_verifier() {
    let (genesis, mut ledger, key, _, settlement) = queued_withdrawal(None);
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let sibling = register_sibling(&mut ledger, &issuer);
    let next = ledger.nav_proof_profiles[0]
        .clone()
        .with_vault_bridge_route_policy_hash("df".repeat(48))
        .unwrap();
    let rotate = registration(&genesis, &ledger, &key, &next.profile_id, &issuer);
    ledger.nav_proof_profiles.push(next);
    let switch = registration(&genesis, &ledger, &key, &sibling, &issuer);
    let downgrade = registration(&genesis, &ledger, &key, "legacy-oracle", &issuer);
    let before = ledger.clone();
    let downgrade_receipt = execute_locked(&genesis, &mut ledger, &downgrade, 8);
    assert_eq!(
        downgrade_receipt.code, "vault_bridge_proof_required",
        "{downgrade_receipt:?}"
    );
    assert_eq!(ledger, before);
    for tx in [&rotate, &switch] {
        let receipt = execute_locked(&genesis, &mut ledger, tx, 8);
        assert_eq!(
            receipt.code, "ambiguous_vault_bridge_pinned_profile",
            "{receipt:?}"
        );
        assert_eq!(ledger, before);
    }

    // A pending redemption independently pins the policy, even if queue
    // accounting is empty. Each current balance also pins it on its own.
    let mut pending = ledger.clone();
    pending.vault_bridge_bucket_states[0].counted_value_atoms = 0;
    pending.vault_bridge_bucket_states[0].redemption_queue_atoms = 0;
    assert_eq!(
        execute_locked(&genesis, &mut pending, &rotate, 8).code,
        "ambiguous_vault_bridge_pinned_profile"
    );
    pending.vault_bridge_redemptions.clear();
    for set in [
        (|b: &mut VaultBridgeBucketState| b.counted_value_atoms = 1)
            as fn(&mut VaultBridgeBucketState),
        |b| b.outstanding_vault_bridge_atoms = 1,
        |b| b.nav_subscription_allocations_atoms = 1,
        |b| b.other_allocations_atoms = 1,
        |b| b.redemption_queue_atoms = 1,
    ] {
        let mut live = pending.clone();
        set(&mut live.vault_bridge_bucket_states[0]);
        assert_eq!(
            execute_locked(&genesis, &mut live, &rotate, 8).code,
            "ambiguous_vault_bridge_pinned_profile"
        );
    }
    apply_vault_bridge_redeem_settle(&mut ledger, &settlement, 9).unwrap();
    assert_eq!(
        ledger.vault_bridge_redemptions[0].state,
        VAULT_BRIDGE_REDEMPTION_STATE_SETTLED
    );
    assert_eq!(
        ledger.vault_bridge_bucket_states[0].redemption_queue_atoms,
        0
    );
    assert_eq!(ledger.vault_bridge_bucket_states[0].counted_value_atoms, 0);
    assert!(execute_locked(&genesis, &mut ledger, &rotate, 10).accepted);
}

fn sibling_registration(
    original: &NavProofProfile,
    registrant: &str,
) -> postfiat_types::NavProfileRegisterOperation {
    postfiat_types::NavProfileRegisterOperation {
        sp1_program_vkey: format!("0x{}", "72".repeat(32)),
        ..profile_registration(original, registrant)
    }
}

fn profile_registration(
    original: &NavProofProfile,
    registrant: &str,
) -> postfiat_types::NavProfileRegisterOperation {
    postfiat_types::NavProfileRegisterOperation {
        registrant: registrant.into(),
        verifier_kind: original.verifier_kind.clone(),
        source_class: original.source_class.clone(),
        max_snapshot_age_blocks: original.max_snapshot_age_blocks,
        challenge_window_blocks: original.challenge_window_blocks,
        max_epoch_gap_blocks: original.max_epoch_gap_blocks,
        settle_deadline_blocks: original.settle_deadline_blocks,
        min_challenge_bond: original.min_challenge_bond,
        min_attestations: original.min_attestations,
        tolerance_bp: original.tolerance_bp,
        bridge_observer_min_confirmations: original.bridge_observer_min_confirmations,
        valuation_policy_hash: original.valuation_policy_hash.clone(),
        vault_bridge_route_policy_hash: original.vault_bridge_route_policy_hash.clone(),
        sp1_program_vkey: original.sp1_program_vkey.clone(),
        sp1_proof_encoding: original.sp1_proof_encoding.clone(),
        max_proof_bytes: original.max_proof_bytes,
        max_public_values_bytes: original.max_public_values_bytes,
        public_values_schema: original.public_values_schema.clone(),
        source_manifest_hash: original.source_manifest_hash.clone(),
        valuation_unit_id: original.valuation_unit_id.clone(),
        max_observation_span_blocks: original.max_observation_span_blocks,
        allow_controlled_sources: original.allow_controlled_sources,
    }
}

fn register_profile(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    operation: postfiat_types::NavProfileRegisterOperation,
    height: u64,
    rules: AssetExecutionRules<'_>,
) -> NavProofProfile {
    let profile = operation.to_profile().unwrap();
    let tx = signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        NAV_PROFILE_REGISTER_TRANSACTION_KIND,
        ledger.account(&operation.registrant).unwrap().sequence + 1,
        AssetTransactionOperation::NavProfileRegister(operation),
    );
    let result =
        crate::execute_asset_transaction_with_compatibility(genesis, ledger, &tx, height, rules);
    assert!(result.accepted, "{result:?}");
    profile
}

#[test]
fn unrelated_asset_cannot_reserve_the_issuers_next_route_hash() {
    let (genesis, mut ledger, key, mut next) = fixture();
    let issuer = fixture_address(&key.public_key);
    let other_key = ml_dsa_65_keygen().unwrap();
    let other = fixture_address(&other_key.public_key);
    ledger.accounts.push(fixture_account(
        other.clone(),
        100_000,
        Some(fixture_public(&other_key)),
    ));
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    gov.amendments.push(amendment(LOCK, 10));
    govern(&mut gov, next.clone());
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);
    let bind = registration(
        &genesis,
        &ledger,
        &key,
        &ledger.nav_proof_profiles[0].profile_id,
        &issuer,
    );
    let execute = |ledger: &mut LedgerState, tx: &SignedAssetTransaction| {
        crate::execute_asset_transaction_with_compatibility(&genesis, ledger, tx, 10, rules)
    };
    assert!(execute(&mut ledger, &bind).accepted);
    next.route_epoch += 1;
    next.activation_height = 20;
    let profile = ledger.nav_proof_profiles[0]
        .clone()
        .with_vault_bridge_route_policy_hash(next.profile_hash().unwrap())
        .unwrap();
    let sibling = register_profile(
        &genesis,
        &mut ledger,
        &other_key,
        sibling_registration(&profile, &other),
        10,
        rules,
    );
    ledger
        .asset_definitions
        .push(AssetDefinition::new(&genesis.chain_id, &other, "OTHER", 1, 6).unwrap());
    let bind_other = registration_for_asset(
        &genesis,
        &ledger,
        &other_key,
        &ledger.asset_definitions[1],
        &sibling.profile_id,
        &other,
    );
    assert!(execute(&mut ledger, &bind_other).accepted);

    // A staged hash still needs the issuer or operator's own registration.
    let unauthorized = registration(&genesis, &ledger, &key, &sibling.profile_id, &issuer);
    assert_eq!(
        execute(&mut ledger, &unauthorized).code,
        "vault_bridge_proof_required"
    );
    let real = profile_registration(&profile, &issuer);
    assert_eq!(
        register_profile(&genesis, &mut ledger, &key, real, 10, rules),
        profile
    );
    let stage = registration(&genesis, &ledger, &key, &profile.profile_id, &issuer);
    assert!(execute(&mut ledger, &stage).accepted);
}

#[test]
fn approved_matches_resolve_deterministically_without_accepting_mismatches() {
    let (genesis, mut ledger, key, route, _) = queued_withdrawal(None);
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    gov.amendments.push(amendment(LOCK, 5));
    govern(&mut gov, route.clone());
    let original = ledger.nav_proof_profiles[0].clone();
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);
    let third_party = ml_dsa_65_keygen().unwrap();
    let address = fixture_address(&third_party.public_key);
    ledger.accounts.push(fixture_account(
        address.clone(),
        100_000,
        Some(fixture_public(&third_party)),
    ));
    let mut op = profile_registration(&original, &address);
    op.tolerance_bp += 1;
    let other = register_profile(&genesis, &mut ledger, &third_party, op, 8, rules);
    let bad = register_sibling(&mut ledger, &original.registered_by);
    let next = original
        .clone()
        .with_vault_bridge_route_policy_hash("df".repeat(48))
        .unwrap();
    ledger.nav_proof_profiles.push(next.clone());
    let rotate = registration(
        &genesis,
        &ledger,
        &key,
        &next.profile_id,
        &original.registered_by,
    );
    let result = crate::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &rotate,
        8,
        rules,
    );
    assert!(result.accepted, "{result:?}");
    let resolve = |state: &LedgerState, authority| {
        vault_bridge_profile_for_pinned_policy(
            state,
            &state.nav_assets[0],
            &route.source_domain(),
            &original.vault_bridge_route_policy_hash,
            authority,
        )
        .map(|p| p.profile_id.clone())
    };
    assert_eq!(
        resolve(&ledger, None).unwrap_err().0,
        "ambiguous_vault_bridge_pinned_profile"
    );
    let mut unauthorized = gov.clone();
    unauthorized
        .amendments
        .retain(|a| a.kind == AUTHORITY || a.kind == LOCK);
    assert_eq!(
        resolve(&ledger, Some(&unauthorized)).unwrap_err().0,
        "vault_bridge_route_authority_mismatch"
    );
    let expected = original.profile_id.clone().min(other.profile_id.clone());
    assert_eq!(resolve(&ledger, Some(&gov)).unwrap(), expected);
    ledger.nav_proof_profiles.reverse();
    assert_eq!(resolve(&ledger, Some(&gov)).unwrap(), expected);
    ledger
        .nav_proof_profiles
        .retain(|p| p.profile_id != original.profile_id);
    assert_eq!(resolve(&ledger, Some(&gov)).unwrap(), other.profile_id);
    assert_eq!(resolve(&ledger, None).unwrap(), bad);
    ledger
        .nav_proof_profiles
        .retain(|p| p.profile_id == bad || p.profile_id == next.profile_id);
    assert_eq!(
        resolve(&ledger, Some(&gov)).unwrap_err().0,
        "missing_vault_bridge_pinned_profile"
    );
}

fn mint_one_atom_for_redemption(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    route: &VaultBridgeRouteProfileV1,
    rules: AssetExecutionRules<'_>,
) -> SignedAssetTransaction {
    let issuer = fixture_address(&key.public_key);
    let holder_key = ml_dsa_65_keygen().unwrap();
    let holder = fixture_address(&holder_key.public_key);
    let hash = route.profile_hash().unwrap();
    let mut evidence = arc_real_proof_propose_fixture().2.evidence;
    evidence.route_binding = vault_bridge_route_binding(&hash, route.route_epoch).unwrap();
    evidence.amount_atoms = 1;
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).unwrap();
    let amount = evidence.amount_atoms;
    ledger.accounts.push(fixture_account(
        holder.clone(),
        100_000,
        Some(fixture_public(&holder_key)),
    ));
    // Circulating legacy supply must remain redeemable after the lock.
    let mut deposit = VaultBridgeDepositRecord::new(
        &route.asset_id,
        vault_bridge_deposit_evidence_root(&evidence).unwrap(),
        evidence,
        hash,
        "",
        "",
        "",
        &issuer,
        7,
        200,
    )
    .unwrap();
    deposit.status = VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED.into();
    deposit.finalized_at_height = 9;
    deposit.validate().unwrap();
    ledger.vault_bridge_deposits.push(deposit);
    let (count, mint) = receipt_operations(genesis, ledger, key, &holder);
    apply_vault_bridge_receipt_count(ledger, &count, 9, false, rules).unwrap();
    let bucket_id = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
    let packet = ledger.nav_assets[0].finalized_reserve_packet_hash.clone();
    let result =
        crate::execute_asset_transaction_with_compatibility(genesis, ledger, &mint, 9, rules);
    assert!(result.accepted, "{result:?}");
    assert_eq!(
        ledger.vault_bridge_bucket_states[0].outstanding_vault_bridge_atoms,
        amount
    );
    signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        &holder_key,
        VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND,
        1,
        AssetTransactionOperation::VaultBridgeBurnToRedeem(VaultBridgeBurnToRedeemOperation {
            venue: None,
            owner: holder,
            issuer,
            asset_id: route.asset_id.clone(),
            bucket_id,
            amount_atoms: amount,
            epoch: 1,
            reserve_packet_hash: packet,
            destination_ref: format!("evm-erc20:{}:0x{}", route.source_chain_id, "33".repeat(20)),
        }),
    )
}

#[test]
fn active_sibling_is_gated_but_one_live_atom_redeems_after_operator_replacement() {
    let (genesis, mut ledger, key, route) = fixture();
    let issuer = fixture_address(&key.public_key);
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    gov.amendments.push(amendment(LOCK, 10));
    govern(&mut gov, route.clone());
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);
    let execute = |ledger: &mut LedgerState, tx: &SignedAssetTransaction, height| {
        crate::execute_asset_transaction_with_compatibility(&genesis, ledger, tx, height, rules)
    };

    let operator = ml_dsa_65_keygen().unwrap();
    let address = fixture_address(&operator.public_key);
    ledger.accounts.push(fixture_account(
        address.clone(),
        100_000,
        Some(fixture_public(&operator)),
    ));
    let original = ledger.nav_proof_profiles.pop().unwrap();
    let op = profile_registration(&original, &address);
    let old = register_profile(&genesis, &mut ledger, &operator, op, 5, rules);
    let bind = registration(&genesis, &ledger, &key, &old.profile_id, &old.registered_by);
    assert!(execute(&mut ledger, &bind, 5).accepted);
    let sibling = signed_asset_transaction_with_minimum_fee(
        &genesis,
        &ledger,
        &key,
        NAV_PROFILE_REGISTER_TRANSACTION_KIND,
        2,
        AssetTransactionOperation::NavProfileRegister(sibling_registration(&old, &issuer)),
    );
    let before = ledger.clone();
    let rejected = execute(&mut ledger, &sibling, 10);
    assert_eq!(
        rejected.code, "ambiguous_vault_bridge_pinned_profile",
        "{rejected:?}"
    );
    assert_eq!(ledger, before);
    let mut historical = ledger.clone();
    let expected = crate::execute_asset_transaction(&genesis, &mut historical, &sibling, 9);
    assert!(expected.accepted, "{expected:?}");
    assert_eq!(execute(&mut ledger, &sibling, 9), expected);
    assert_eq!(ledger, historical);
    // Put the wrong verifier first. Resolution cannot depend on registry order.
    ledger.nav_proof_profiles.reverse();
    let burn = mint_one_atom_for_redemption(&genesis, &mut ledger, &key, &route, rules);
    let mut next_route = route.clone();
    next_route.route_epoch += 1;
    next_route.activation_height = 16;
    let mut next = old.clone();
    next.registered_by = issuer.clone();
    let next = next
        .with_vault_bridge_route_policy_hash(next_route.profile_hash().unwrap())
        .unwrap();
    ledger.nav_proof_profiles.push(next.clone());
    // Replace the operator with one atom outstanding, both with and without
    // staging the next route. The old profile remains the only approved match.
    for rotate_first in [false, true] {
        let mut state = ledger.clone();
        let binding = if rotate_first {
            &next.profile_id
        } else {
            &old.profile_id
        };
        let replace = registration(&genesis, &state, &key, binding, &issuer);
        let result = execute(&mut state, &replace, 10);
        assert!(result.accepted, "{result:?}");
        assert_eq!(state.nav_assets[0].reserve_operator, issuer);
        let bucket = &state.vault_bridge_bucket_states[0];
        assert_eq!(bucket.outstanding_vault_bridge_atoms, 1);
        let resolved = vault_bridge_profile_for_pinned_policy(
            &state,
            &state.nav_assets[0],
            &bucket.source_domain,
            &bucket.policy_hash,
            rules.locked_route_authority(10),
        )
        .unwrap();
        assert_eq!(resolved.profile_id, old.profile_id);
        let result = execute(&mut state, &burn, 12);
        assert!(result.accepted, "{result:?}");
        assert_eq!(
            state.vault_bridge_bucket_states[0].redemption_queue_atoms,
            1
        );
        let redemption = &state.vault_bridge_redemptions[0];
        let settle = signed_asset_transaction_with_minimum_fee(
            &genesis,
            &state,
            &key,
            VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND,
            state.account(&issuer).unwrap().sequence + 1,
            AssetTransactionOperation::VaultBridgeRedeemSettle(VaultBridgeRedeemSettleOperation {
                issuer_or_redemption_account: issuer.clone(),
                asset_id: route.asset_id.clone(),
                redemption_id: redemption.redemption_id.clone(),
                settlement_receipt_hash: "ee".repeat(48),
                settled_atoms: redemption.amount_atoms,
                withdrawal_observations: vec![],
            }),
        );
        let result = execute(&mut state, &settle, 14);
        assert!(result.accepted, "{result:?}");
        let bucket = &state.vault_bridge_bucket_states[0];
        assert_eq!(bucket.status, VAULT_BRIDGE_BUCKET_STATUS_ACTIVE);
        assert!(bucket.gross_receipt_atoms > 0);
        assert_eq!(bucket.counted_value_atoms, 0);
        assert_eq!(bucket.allocated_atoms().unwrap(), 0);
        assert_eq!(
            state.vault_bridge_redemptions[0].state,
            VAULT_BRIDGE_REDEMPTION_STATE_SETTLED
        );
        let replace = registration(&genesis, &state, &key, &next.profile_id, &issuer);
        let result = execute(&mut state, &replace, 15);
        assert!(result.accepted, "{result:?}");
        assert_eq!(state.nav_assets[0].reserve_operator, issuer);
        assert_eq!(state.nav_assets[0].proof_profile, next.profile_id);
        let mut rotated = gov.clone();
        govern(&mut rotated, next_route.clone());
        ensure_vault_bridge_ingress_profile(
            &state,
            &route.asset_id,
            rules.with_governance_bindings(&rotated),
            16,
        )
        .unwrap();
    }
}

#[test]
fn post_rotation_sibling_profile_registration_cannot_strand_live_withdrawals() {
    let (genesis, mut ledger, key, _, settlement) = queued_withdrawal(None);
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let original = ledger.nav_proof_profiles[0].clone();
    let next = original
        .clone()
        .with_vault_bridge_route_policy_hash("df".repeat(48))
        .unwrap();
    let rotate = registration(&genesis, &ledger, &key, &next.profile_id, &issuer);
    ledger.nav_proof_profiles.push(next);
    assert!(execute_locked(&genesis, &mut ledger, &rotate, 8).accepted);

    let sibling_op = sibling_registration(&original, &issuer);
    let register_sibling_tx = |state: &LedgerState| {
        signed_asset_transaction_with_minimum_fee(
            &genesis,
            state,
            &key,
            NAV_PROFILE_REGISTER_TRANSACTION_KIND,
            state.account(&issuer).unwrap().sequence + 1,
            AssetTransactionOperation::NavProfileRegister(sibling_op.clone()),
        )
    };
    let before = ledger.clone();
    let tx = register_sibling_tx(&ledger);
    let receipt = execute_locked(&genesis, &mut ledger, &tx, 9);
    assert_eq!(
        receipt.code, "ambiguous_vault_bridge_pinned_profile",
        "{receipt:?}"
    );
    assert_eq!(ledger, before);

    // Pre-cutover replay still permits historical sibling registration.
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(LOCK, 10));
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);
    let replay = execute_asset_transaction_with_replay_compatibility(
        &genesis,
        &mut ledger.clone(),
        &tx,
        9,
        rules,
    );
    assert!(replay.accepted, "{replay:?}");

    apply_vault_bridge_redeem_settle(&mut ledger, &settlement, 10).unwrap();
    assert_eq!(
        ledger.vault_bridge_redemptions[0].state,
        VAULT_BRIDGE_REDEMPTION_STATE_SETTLED
    );
    assert_eq!(ledger.vault_bridge_bucket_states[0].counted_value_atoms, 0);
    let after_tx = register_sibling_tx(&ledger);
    let after_drain = execute_locked(&genesis, &mut ledger, &after_tx, 11);
    assert!(after_drain.accepted, "{after_drain:?}");
}

#[test]
fn governed_verifier_mismatch_takes_precedence_over_pin_ambiguity() {
    let (genesis, mut ledger, key, route, _settlement) = queued_withdrawal(None);
    let issuer = ledger.asset_definitions[0].issuer.clone();
    let bad_sibling = register_sibling(&mut ledger, &issuer);
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(AUTHORITY, 5));
    gov.amendments.push(amendment(LOCK, 5));
    govern(&mut gov, route);
    let rules = AssetExecutionCompatibility::strict().with_governance_bindings(&gov);
    let tx = registration(&genesis, &ledger, &key, &bad_sibling, &issuer);
    let before = ledger.clone();
    let receipt =
        crate::execute_asset_transaction_with_compatibility(&genesis, &mut ledger, &tx, 8, rules);
    assert_eq!(
        receipt.code, "vault_bridge_route_authority_mismatch",
        "{receipt:?}"
    );
    assert_eq!(ledger, before);
}

#[test]
fn unused_operator_sibling_cannot_pin_the_operator() {
    let (genesis, mut ledger, key, _, settlement) = queued_withdrawal(Some("operator"));
    register_sibling(&mut ledger, "operator");
    let proof = ledger.nav_proof_profiles[0].clone();
    let drop_operator = registration(
        &genesis,
        &ledger,
        &key,
        &proof.profile_id,
        &proof.registered_by,
    );
    let receipt = execute_locked(&genesis, &mut ledger, &drop_operator, 8);
    assert!(receipt.accepted, "{receipt:?}");
    let bucket = &ledger.vault_bridge_bucket_states[0];
    let resolved = vault_bridge_profile_for_pinned_policy(
        &ledger,
        &ledger.nav_assets[0],
        &bucket.source_domain,
        &bucket.policy_hash,
        None,
    )
    .unwrap();
    assert_eq!(resolved.profile_id, proof.profile_id);
    apply_vault_bridge_redeem_settle(&mut ledger, &settlement, 9).unwrap();
}

#[test]
fn only_claimable_finalized_deposits_and_fresh_uncounted_receipts_pin_the_operator() {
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
    assert!(execute_locked(&genesis, &mut ledger, &tx, 1).accepted);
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
    let record = &ledger.vault_bridge_deposits[0];
    let snapshot_end = record.submitted_at_height + old.max_snapshot_age_blocks;
    let expiry = record.expires_at_height;
    assert!(snapshot_end < expiry);
    let next = &ledger.nav_proof_profiles[0].profile_id;
    let drop_operator = registration(&genesis, &ledger, &key, next, &issuer);
    let attempt =
        |state: &mut LedgerState, height| execute_locked(&genesis, state, &drop_operator, height);
    let receipt = attempt(&mut ledger.clone(), snapshot_end);
    assert_eq!(receipt.code, "vault_bridge_operator_pinned", "{receipt:?}");
    assert!(attempt(&mut ledger.clone(), snapshot_end + 1).accepted);
    assert!(attempt(&mut ledger.clone(), expiry + 1).accepted);

    let mut short = ledger.clone();
    short.vault_bridge_deposits[0].expires_at_height = 5;
    assert_eq!(attempt(&mut short, 5).code, "vault_bridge_operator_pinned");
    assert!(attempt(&mut short, 6).accepted);

    let mut consumed = ledger.clone();
    let evidence = &record.evidence;
    let mut counted = VaultBridgeReceipt::new(
        &genesis.chain_id,
        &record.asset_id,
        evidence.source_domain(),
        evidence.source_asset_ref(),
        VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
        evidence.amount_atoms,
        evidence.source_tx_or_attestation(),
        evidence.finality_ref(),
        evidence.vault_id(),
        &record.policy_hash,
        record.submitted_at_height,
        expiry,
        Some(evidence.clone()),
    )
    .unwrap();
    // Isolate the receipt from the deposit that produced it.
    let mut receipts = ledger.clone();
    receipts.vault_bridge_deposits.clear();
    receipts.vault_bridge_receipts.push(counted.clone());
    assert_eq!(
        attempt(&mut receipts, snapshot_end).code,
        "vault_bridge_operator_pinned"
    );
    receipts.vault_bridge_receipts[0].status = VAULT_BRIDGE_RECEIPT_STATUS_FINALIZED.into();
    receipts.vault_bridge_receipts[0].finalized_at_height = 3;
    assert_eq!(
        attempt(&mut receipts, snapshot_end).code,
        "vault_bridge_operator_pinned"
    );
    assert!(attempt(&mut receipts, snapshot_end + 1).accepted);

    counted.status = VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.into();
    counted.finalized_at_height = 3;
    counted.counted_at_height = 4;
    counted.counted_value_atoms = evidence.amount_atoms;
    counted.allocated_value_atoms = evidence.amount_atoms;
    // Keep the claim history without an independent live bucket obligation.
    let bucket = VaultBridgeBucketState::new(
        &record.asset_id,
        evidence.source_domain(),
        &record.policy_hash,
        5,
    )
    .unwrap();
    let mut other_asset_claim = ledger.clone();
    other_asset_claim.vault_bridge_allocations.push(
        VaultBridgeAllocation::new(
            &genesis.chain_id,
            &counted.receipt_id,
            "ff".repeat(48),
            &bucket.bucket_id,
            evidence.amount_atoms,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
            format!("vault_bridge_deposit_claim:{}", record.evidence_root),
            4,
        )
        .unwrap(),
    );
    assert_eq!(
        attempt(&mut other_asset_claim, 5).code,
        "vault_bridge_operator_pinned"
    );
    consumed.vault_bridge_allocations.push(
        VaultBridgeAllocation::new(
            &genesis.chain_id,
            &counted.receipt_id,
            &record.asset_id,
            &bucket.bucket_id,
            evidence.amount_atoms,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
            format!("vault_bridge_deposit_claim:{}", record.evidence_root),
            4,
        )
        .unwrap(),
    );
    consumed.vault_bridge_bucket_states.push(bucket);
    consumed.vault_bridge_receipts.push(counted);
    let receipt = attempt(&mut consumed, 5);
    assert!(receipt.accepted, "{receipt:?}");

    ledger.vault_bridge_deposits[0].status =
        postfiat_types::VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED.into();
    assert!(attempt(&mut ledger, 5).accepted);
}

#[test]
fn pending_deposits_follow_challenge_and_arc_exclusion_deadlines() {
    let (_, ledger, proposal) = arc_real_proof_propose_fixture();
    let mut profile = ledger.nav_proof_profiles[0].clone();
    profile.challenge_window_blocks = 10;
    let mut record = VaultBridgeDepositRecord::new(
        proposal.asset_id,
        proposal.evidence_root,
        proposal.evidence,
        proposal.policy_hash,
        "",
        "",
        "",
        proposal.proposer,
        2,
        5,
    )
    .unwrap();
    let live = |record: &VaultBridgeDepositRecord, height| {
        vault_bridge_deposit_needs_pinned_policy(&ledger, record, &profile, height, false)
    };
    assert!(live(&record, 11));
    assert!(!live(&record, 12));
    let mut challenged = record.clone();
    challenged.status = VAULT_BRIDGE_DEPOSIT_STATUS_CHALLENGED.into();
    challenged.challenger = "challenger".into();
    challenged.challenge_hash = "47".repeat(48);
    challenged.validate().unwrap();
    assert!(!live(&challenged, 4));
    let mut verified = record.clone();
    verified.source_proof_kind = proposal.source_proof_kind;
    verified.source_proof_hash = proposal.source_proof_hash;
    verified.source_public_values_hash = proposal.source_public_values_hash;
    verified.expires_at_height = 50;
    verified.validate().unwrap();
    let mut aged_profile = profile.clone();
    aged_profile.max_snapshot_age_blocks = 5;
    assert!(vault_bridge_deposit_needs_pinned_policy(
        &ledger,
        &verified,
        &aged_profile,
        7,
        false
    ));
    assert!(!vault_bridge_deposit_needs_pinned_policy(
        &ledger,
        &verified,
        &aged_profile,
        8,
        false
    ));
    aged_profile.verifier_kind = NAV_PROFILE_VERIFIER_MULTI_FETCH.into();
    assert!(!vault_bridge_deposit_needs_pinned_policy(
        &ledger,
        &verified,
        &aged_profile,
        8,
        false
    ));
    aged_profile.verifier_kind = profile.verifier_kind.clone();
    aged_profile.max_snapshot_age_blocks = 0;
    assert!(!vault_bridge_deposit_needs_pinned_policy(
        &ledger,
        &verified,
        &aged_profile,
        51,
        false
    ));

    record.expires_at_height = 2 + postfiat_types::ARC_EXCLUSION_GRACE_BLOCKS;
    record.status = postfiat_types::ARC_EXCLUSION_REQUESTED.into();
    record.validate().unwrap();
    assert!(live(&record, record.expires_at_height + 1));
    record.status = postfiat_types::ARC_EXCLUDED.into();
    record.finalized_at_height = record.expires_at_height;
    record.validate().unwrap();
    assert!(!live(&record, record.expires_at_height));
}

#[test]
fn bonded_deposit_pins_the_operator_while_exposure_or_a_claim_is_live() {
    use postfiat_types::{
        FastIngressCampaignStateV1, FastIngressMintRecordV1, FAST_INGRESS_CAMPAIGN_SCHEMA_V1,
        FAST_INGRESS_MINT_STATUS_ESCROWED as ESCROWED, FAST_INGRESS_MINT_STATUS_FINAL as FINAL,
        FAST_INGRESS_MINT_STATUS_RELEASED_UNCONFIRMED as RELEASED,
        FAST_INGRESS_MINT_STATUS_REVERTED_ESCROWED as REVERTED_ESCROWED,
        FAST_INGRESS_MINT_STATUS_REVERTED_RELEASED as REVERTED_RELEASED,
    };

    let (genesis, mut ledger, key, route) = fixture();
    let evidence = vault_bridge_evidence(10, "33");
    let policy = "ab".repeat(48);
    let mut old = ledger.nav_proof_profiles[0].clone();
    old.registered_by = "operator".into();
    old.source_class = format!("vault_bridge:{}", evidence.source_domain());
    old.verifier_kind = NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1.into();
    let old = old.with_vault_bridge_route_policy_hash(&policy).unwrap();
    let register = registration(&genesis, &ledger, &key, &old.profile_id, &old.registered_by);
    ledger.nav_proof_profiles.push(old);
    assert!(execute_locked(&genesis, &mut ledger, &register, 1).accepted);
    ledger.vault_bridge_deposits.push(
        VaultBridgeDepositRecord::new(
            &route.asset_id,
            vault_bridge_deposit_evidence_root(&evidence).unwrap(),
            evidence.clone(),
            &policy,
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1,
            "11".repeat(48),
            "22".repeat(48),
            "operator",
            2,
            100,
        )
        .unwrap(),
    );
    let next = &ledger.nav_proof_profiles[0];
    let drop_operator = registration(
        &genesis,
        &ledger,
        &key,
        &next.profile_id,
        &next.registered_by,
    );
    let attempt =
        |state: &mut LedgerState, height| execute_locked(&genesis, state, &drop_operator, height);
    assert_eq!(
        attempt(&mut ledger.clone(), 100).code,
        "vault_bridge_operator_pinned"
    );
    assert!(attempt(&mut ledger.clone(), 101).accepted);

    let mint = FastIngressMintRecordV1 {
        mint_id: "03".repeat(32),
        deposit_key: "04".repeat(32),
        source_chain_id: evidence.source_chain_id,
        vault_address: evidence.vault_address,
        deposit_id: evidence.deposit_id,
        amount_atoms: evidence.amount_atoms,
        recipient: evidence.pftl_recipient,
        route_id: "arbitrum".into(),
        route_epoch: 1,
        source_assertion_id: "05".repeat(32),
        initial_latest_confirmed_assertion_id: "06".repeat(32),
        source_l1_block_hash: "07".repeat(32),
        source_l2_block_hash: "08".repeat(32),
        accepted_height: 2,
        status: ESCROWED.into(),
        claimed: false,
    };
    ledger
        .fast_ingress_campaigns
        .push(FastIngressCampaignStateV1 {
            schema: FAST_INGRESS_CAMPAIGN_SCHEMA_V1.into(),
            route_profile_hash: policy,
            route_epoch: 1,
            manifest_hash: "09".repeat(32),
            asset_id: route.asset_id,
            cap_atoms: 100,
            age_margin_blocks: 64,
            age_release_enabled: true,
            exposure_total_atoms: mint.amount_atoms,
            paused: false,
            mints: vec![mint],
        });
    for (status, claimed, height, pinned) in [
        (ESCROWED, false, 101, true),
        (RELEASED, true, 101, true),
        (FINAL, false, 100, true),
        (FINAL, false, 101, false),
        (FINAL, true, 100, false),
        (FINAL, true, 101, false),
        (REVERTED_ESCROWED, false, 100, false),
        (REVERTED_ESCROWED, false, 101, false),
        (REVERTED_RELEASED, true, 101, false),
    ] {
        let mut state = ledger.clone();
        let campaign = &mut state.fast_ingress_campaigns[0];
        campaign.mints[0].status = status.into();
        campaign.mints[0].claimed = claimed;
        if status == FINAL {
            campaign.exposure_total_atoms = 0;
        }
        campaign.validate().unwrap();
        let receipt = attempt(&mut state, height);
        if pinned {
            assert_eq!(
                receipt.code, "vault_bridge_operator_pinned",
                "{status} at {height}: {receipt:?}"
            );
        } else {
            assert!(receipt.accepted, "{status} at {height}: {receipt:?}");
        }
    }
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
