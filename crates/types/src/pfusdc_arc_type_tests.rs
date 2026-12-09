fn corrected_arc_public_values() -> PfUsdcArcIngressPublicValuesV1 {
    PfUsdcArcIngressPublicValuesV1::from_canonical_bytes(include_bytes!(
        "../../../docs/evidence/arc-mvp-20260828/arc-ingress-execute/public-values.bin"
    ))
    .expect("checked-in corrected Arc public values")
}

fn corrected_arc_profile() -> VaultBridgeRouteProfileV1 {
    serde_json::from_str(include_str!(
        "../../../docs/evidence/arc-mvp-20260828/route-profile.corrected.json"
    ))
    .expect("checked-in corrected Arc route profile")
}

fn corrected_arc_bootstrap() -> PfUsdcArcFinalityStateV1 {
    serde_json::from_str(include_str!(
        "../../../docs/evidence/arc-mvp-20260828/arc-finality-bootstrap.json"
    ))
    .expect("checked-in corrected Arc finality bootstrap")
}

fn arc_route_amendment(profile: &VaultBridgeRouteProfileV1) -> GovernanceAmendment {
    GovernanceAmendment {
        amendment_id: "pfusdc-arc-epoch8".to_string(),
        chain_id: "postfiat-wan-devnet-2".to_string(),
        genesis_hash: "ce".repeat(48),
        protocol_version: 1,
        instance_id: "arc-mvp-20260828".to_string(),
        proposal_id: "pfusdc-arc-route".to_string(),
        certificate_id: "pfusdc-arc-route-certificate".to_string(),
        proposer: "operator".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: vault_bridge_arc_route_amendment_kind_v2(profile, &corrected_arc_bootstrap())
            .expect("bootstrap-bound route amendment kind"),
        value: profile.route_epoch,
        activation_height: profile.activation_height,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    }
}

#[test]
fn arc_ingress_public_values_decode_the_live_corrected_deposit() {
    let values = corrected_arc_public_values();
    assert_eq!(
        values.route_id,
        "7e85699a3d915d61597d4e060cb0eabf5a375452e07462794176c1852ad8cbb9"
    );
    assert_eq!(values.arc_chain_id, 5_042_002);
    assert_eq!(
        values.vault_address,
        "0xee05b21b920b9367728422eea95c8426154e0de8"
    );
    assert_eq!(
        values.token_address,
        "0x3600000000000000000000000000000000000000"
    );
    assert_eq!(
        values.deposit_id,
        "b54fd8fb1e684d7f6d74c64cd4b81a35fc25845c6dc9323fbda06ed7af89edf7"
    );
    assert_eq!(values.amount_atoms, 1_000_000);
    assert_eq!(
        values.arc_block_hash,
        "f3f7627371d1a58ffd78073e00dcda4ad3241e4cdeb1b6b8c9b474991736e7ce"
    );
    assert_eq!(values.arc_block_height, 59_335_780);
    assert_eq!(
        values.validator_set_commitment_in,
        "75d2bed78b313f681ad0976e67a486032cc83582b414e04d51ff04d51cc0a2fa"
    );
    assert_eq!(
        values.validator_set_commitment_out,
        values.validator_set_commitment_in
    );

    let mut trailing = include_bytes!(
        "../../../docs/evidence/arc-mvp-20260828/arc-ingress-execute/public-values.bin"
    )
    .to_vec();
    trailing.push(0);
    assert!(PfUsdcArcIngressPublicValuesV1::from_canonical_bytes(&trailing).is_err());
}

#[test]
fn arc_finality_state_advances_once_and_rejects_replay_or_wrong_route() {
    let values = corrected_arc_public_values();
    let mut state = corrected_arc_bootstrap();
    state.validate().expect("valid Arc bootstrap");
    state
        .verify_and_advance(&values)
        .expect("live corrected proof advances the bootstrap");
    assert_eq!(state.latest_block_height, 59_335_780);
    assert_eq!(state.latest_block_hash, values.arc_block_hash);
    assert!(state.verify_and_advance(&values).is_err(), "replay is stale");

    let mut wrong_route = corrected_arc_public_values();
    wrong_route.route_id = "00".repeat(32);
    assert!(corrected_arc_bootstrap()
        .verify_and_advance(&wrong_route)
        .is_err());
}

#[test]
fn arc_finality_admits_same_block_and_older_deposits_without_moving_backwards() {
    let first = corrected_arc_public_values();
    let mut state = corrected_arc_bootstrap();
    state.verify_and_admit(&first).expect("a newer block advances finality");
    assert_eq!(state.latest_block_height, first.arc_block_height);
    assert_eq!(state.latest_block_hash, first.arc_block_hash);
    let pinned = state.clone();

    // A second, distinct deposit of the same Arc block.
    let mut same_block = first.clone();
    same_block.deposit_id = "a1".repeat(32);
    same_block.deposit_nonce = "a2".repeat(32);
    assert!(
        state.clone().verify_and_advance(&same_block).is_err(),
        "the historical rule still refuses the pinned block"
    );
    state.verify_and_admit(&same_block).expect("same-block deposit is admitted");
    assert_eq!(state, pinned, "a settled block does not move the pinned state");

    // An older deposit that arrives after the newer block.
    let mut older = first.clone();
    older.deposit_id = "b1".repeat(32);
    older.deposit_nonce = "b2".repeat(32);
    older.arc_block_height -= 7;
    older.arc_block_hash = "b3".repeat(32);
    assert!(state.clone().verify_and_advance(&older).is_err());
    state.verify_and_admit(&older).expect("older deposit under the pinned validator set");
    assert_eq!(state, pinned, "the pinned height never decreases");

    // A newer block still advances, and the height only grows.
    let mut newer = first.clone();
    newer.arc_block_height += 3;
    newer.arc_block_hash = "c1".repeat(32);
    state.verify_and_admit(&newer).expect("newer block");
    assert_eq!(state.latest_block_height, first.arc_block_height + 3);
    assert_eq!(state.latest_block_hash, newer.arc_block_hash);
    state.verify_and_admit(&first).expect("the earlier block is now a settled one");
    assert_eq!(state.latest_block_height, first.arc_block_height + 3);
}

#[test]
fn arc_finality_refuses_settled_blocks_outside_the_pinned_validator_set() {
    let first = corrected_arc_public_values();
    let mut state = corrected_arc_bootstrap();
    state.verify_and_admit(&first).expect("advance");
    let pinned = state.clone();

    // Signed by a validator set that is not the pinned one.
    let mut foreign_set = first.clone();
    foreign_set.arc_block_height -= 1;
    foreign_set.arc_block_hash = "d1".repeat(32);
    foreign_set.validator_set_commitment_in = "d2".repeat(32);
    foreign_set.validator_set_commitment_out = "d2".repeat(32);
    assert!(state.verify_and_admit(&foreign_set).is_err());

    // A settled block must not rotate the validator set.
    let mut rotating = first.clone();
    rotating.arc_block_height -= 1;
    rotating.arc_block_hash = "d3".repeat(32);
    rotating.validator_set_commitment_out = "d4".repeat(32);
    assert!(state.verify_and_admit(&rotating).is_err());
    let mut rotating_same_height = first.clone();
    rotating_same_height.validator_set_commitment_out = "d4".repeat(32);
    assert!(state.verify_and_admit(&rotating_same_height).is_err());

    // A different block at the pinned height conflicts with the pinned hash.
    let mut conflicting = first.clone();
    conflicting.arc_block_hash = "d5".repeat(32);
    assert!(state.verify_and_admit(&conflicting).is_err());

    // The wrong route is refused at any height.
    let mut wrong_route = first.clone();
    wrong_route.route_id = "00".repeat(32);
    assert!(state.verify_and_admit(&wrong_route).is_err());
    assert_eq!(state, pinned, "a refused proof never changes the pinned state");

    // After a rotation the old set no longer signs admissible blocks.
    let mut rotation = first.clone();
    rotation.arc_block_height += 1;
    rotation.arc_block_hash = "d6".repeat(32);
    rotation.validator_set_commitment_out = "d7".repeat(32);
    state.verify_and_admit(&rotation).expect("a newer block may rotate the set");
    assert_eq!(state.validator_set_commitment, "d7".repeat(32));
    assert!(
        state.verify_and_admit(&first).is_err(),
        "a block signed by the previous validator set is outside the active epoch"
    );
}

#[test]
fn vault_bridge_deposit_liveness_gate_is_one_way_and_earliest_wins() {
    let kind = GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT;
    let mut governance = GovernanceState::new(1);
    assert_eq!(governance.vault_bridge_deposit_liveness_v1_activation_height(), None);
    for (id, value) in [("first", 900_u32), ("later", 1_200), ("zero", 0)] {
        let mut amendment = arc_route_amendment(&corrected_arc_profile());
        amendment.amendment_id = id.to_string();
        amendment.kind = kind.to_string();
        amendment.value = value;
        governance.amendments.push(amendment);
        assert_eq!(
            governance.vault_bridge_deposit_liveness_v1_activation_height(),
            Some(900)
        );
    }
}

#[test]
fn arc_route_activation_binds_profile_bootstrap_and_runtime_code() {
    let profile = corrected_arc_profile();
    let bootstrap = corrected_arc_bootstrap();
    let activation = VaultBridgeRouteProfileActivationV1 {
        beacon_finality_bootstrap: None,
        schema: VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2.to_string(),
        amendment: arc_route_amendment(&profile),
        profile: profile.clone(),
        tier4_finality_bootstrap: None,
        arc_finality_bootstrap: Some(bootstrap.clone()),
    };
    activation.validate().expect("corrected Arc activation");

    let mut wrong_code = activation.clone();
    wrong_code
        .arc_finality_bootstrap
        .as_mut()
        .expect("bootstrap")
        .vault_runtime_code_hash = format!("0x{}", "00".repeat(32));
    assert!(wrong_code.validate().is_err());

    let mut wrong_route = activation;
    wrong_route
        .arc_finality_bootstrap
        .as_mut()
        .expect("bootstrap")
        .route_binding = "00".repeat(32);
    assert!(wrong_route.validate().is_err());
}

#[test]
fn arc_route_activation_rejects_each_unsigned_bootstrap_trust_change() {
    let profile = corrected_arc_profile();
    let activation = VaultBridgeRouteProfileActivationV1 {
        beacon_finality_bootstrap: None,
        schema: VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V2.to_string(),
        amendment: arc_route_amendment(&profile),
        profile,
        tier4_finality_bootstrap: None,
        arc_finality_bootstrap: Some(corrected_arc_bootstrap()),
    };
    activation.validate().expect("authorized bootstrap");
    for field in ["validator_set_commitment", "latest_block_hash", "latest_block_height"] {
        let mut changed = activation.clone();
        let state = changed.arc_finality_bootstrap.as_mut().unwrap();
        match field {
            "validator_set_commitment" => state.validator_set_commitment = "ab".repeat(32),
            "latest_block_hash" => state.latest_block_hash = "cd".repeat(32),
            _ => state.latest_block_height += 1,
        }
        state.validate().expect("changed trust state is structurally valid");
        assert_eq!(activation.profile, changed.profile);
        assert_eq!(activation.amendment, changed.amendment);
        assert!(changed.validate().is_err(), "{field}");
        assert!(changed.validate_for_replay().is_err(), "v2 replay: {field}");
        changed.amendment.kind = vault_bridge_arc_route_amendment_kind_v2(
            &changed.profile, changed.arc_finality_bootstrap.as_ref().unwrap(),
        ).unwrap();
        changed.validate().expect("new trust state needs a new signed amendment kind");
    }

    let record = VaultBridgeRouteProfileRecordV1::new(&activation, activation.profile.activation_height)
        .expect("v2 record");
    assert_eq!(record.amendment_kind().unwrap(), activation.amendment.kind);
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(activation.amendment.clone());
    governance.vault_bridge_route_profiles.push(record);
    governance.authorized_vault_bridge_route_profile(
        &activation.profile.asset_id, &activation.profile.profile_hash().unwrap(),
    ).expect("new route stays resolvable after installation");
}

#[test]
fn arc_route_v1_authorization_is_replay_only_and_keeps_historical_record_bytes() {
    let profile = corrected_arc_profile();
    let mut amendment = arc_route_amendment(&profile);
    amendment.kind = vault_bridge_route_amendment_kind(&profile).unwrap();
    let activation = VaultBridgeRouteProfileActivationV1 {
        beacon_finality_bootstrap: None,
        schema: VAULT_BRIDGE_ROUTE_PROFILE_ACTIVATION_SCHEMA_V1.to_string(),
        amendment,
        profile,
        tier4_finality_bootstrap: None,
        arc_finality_bootstrap: Some(corrected_arc_bootstrap()),
    };
    assert!(activation.validate().is_err());
    activation.validate_for_replay().expect("historical v1 validation");
    let record = VaultBridgeRouteProfileRecordV1::new_for_replay(
        &activation, activation.profile.activation_height,
    ).unwrap();
    assert_eq!(record.amendment_kind().unwrap(), activation.amendment.kind);
    assert!(serde_json::to_value(&record).unwrap().get("arc_bootstrap_hash").is_none());
}
