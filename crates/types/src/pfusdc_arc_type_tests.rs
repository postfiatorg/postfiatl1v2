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
    assert!(
        state.verify_and_advance(&values).is_err(),
        "replay is stale"
    );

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
    state
        .verify_and_admit(&first)
        .expect("a newer block advances finality");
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
    state
        .verify_and_admit(&same_block)
        .expect("same-block deposit is admitted");
    assert_eq!(
        state, pinned,
        "a settled block does not move the pinned state"
    );

    // An older deposit that arrives after the newer block.
    let mut older = first.clone();
    older.deposit_id = "b1".repeat(32);
    older.deposit_nonce = "b2".repeat(32);
    older.arc_block_height -= 7;
    older.arc_block_hash = "b3".repeat(32);
    assert!(state.clone().verify_and_advance(&older).is_err());
    state
        .verify_and_admit(&older)
        .expect("older deposit under the pinned validator set");
    assert_eq!(state, pinned, "the pinned height never decreases");

    // A newer block still advances, and the height only grows.
    let mut newer = first.clone();
    newer.arc_block_height += 3;
    newer.arc_block_hash = "c1".repeat(32);
    state.verify_and_admit(&newer).expect("newer block");
    assert_eq!(state.latest_block_height, first.arc_block_height + 3);
    assert_eq!(state.latest_block_hash, newer.arc_block_hash);
    state
        .verify_and_admit(&first)
        .expect("the earlier block is now a settled one");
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
    assert_eq!(
        state, pinned,
        "a refused proof never changes the pinned state"
    );

    // After a rotation the old set no longer signs admissible blocks.
    let mut rotation = first.clone();
    rotation.arc_block_height += 1;
    rotation.arc_block_hash = "d6".repeat(32);
    rotation.validator_set_commitment_out = "d7".repeat(32);
    state
        .verify_and_admit(&rotation)
        .expect("a newer block may rotate the set");
    assert_eq!(state.validator_set_commitment, "d7".repeat(32));
    assert!(
        state.verify_and_admit(&first).is_err(),
        "a block signed by the previous validator set is outside the active epoch"
    );
}

#[test]
fn arc_finality_admits_every_deposit_of_a_block_that_rotates_the_validator_set() {
    let bootstrap = corrected_arc_bootstrap();
    let set_a = bootstrap.validator_set_commitment.clone();
    let set_b = "f1".repeat(32);
    assert_ne!(set_a, set_b);

    // Deposit #1 of block N rotates the validator set A -> B.
    let mut first = corrected_arc_public_values();
    assert_eq!(first.validator_set_commitment_in, set_a);
    first.validator_set_commitment_out = set_b.clone();
    let mut state = bootstrap.clone();
    state
        .verify_and_admit(&first)
        .expect("deposit #1 advances and rotates");
    assert_eq!(state.validator_set_commitment, set_b);
    assert_eq!(
        state.latest_block_validator_set_commitment_in.as_deref(),
        Some(set_a.as_str())
    );
    let pinned = state.clone();

    // Deposit #2 of the same block carries the same A -> B transition.
    let mut second = first.clone();
    second.deposit_id = "f2".repeat(32);
    second.deposit_nonce = "f3".repeat(32);
    assert!(state.clone().verify_and_advance(&second).is_err());
    state
        .verify_and_admit(&second)
        .expect("deposit #2 of the rotating block");
    assert_eq!(state, pinned, "the pinned state does not move");

    // Only the pinned block's exact transition is admitted at its height.
    let mut claims_new_set = second.clone();
    claims_new_set.validator_set_commitment_in = set_b.clone();
    assert!(state.verify_and_admit(&claims_new_set).is_err());
    let mut foreign_set = second.clone();
    foreign_set.validator_set_commitment_in = "f4".repeat(32);
    assert!(state.verify_and_admit(&foreign_set).is_err());
    let mut other_output = second.clone();
    other_output.validator_set_commitment_out = set_a.clone();
    assert!(state.verify_and_admit(&other_output).is_err());
    let mut other_block = second.clone();
    other_block.arc_block_hash = "f5".repeat(32);
    assert!(state.verify_and_admit(&other_block).is_err());
    // An older block signed by the replaced set stays outside the epoch.
    let mut older = second.clone();
    older.arc_block_height -= 1;
    older.arc_block_hash = "f6".repeat(32);
    assert!(state.verify_and_admit(&older).is_err());
    assert_eq!(state, pinned);

    // The next block is signed by B and advances the pinned head, while the
    // recorded rotation keeps delayed deposits from the A -> B block admissible.
    let mut next = second.clone();
    next.arc_block_height += 1;
    next.arc_block_hash = "f7".repeat(32);
    next.validator_set_commitment_in = set_b.clone();
    next.validator_set_commitment_out = set_b.clone();
    state
        .verify_and_admit(&next)
        .expect("next block under the new set");
    assert_eq!(
        state.latest_block_validator_set_commitment_in.as_deref(),
        Some(set_b.as_str())
    );
    let after_next = state.clone();
    state
        .verify_and_admit(&second)
        .expect("delayed deposit from the recorded A -> B rotating block stays admissible");
    assert_eq!(state, after_next);
    let mut wrong_hash_at_rotation = second.clone();
    wrong_hash_at_rotation.arc_block_hash = "f8".repeat(32);
    assert!(state.verify_and_admit(&wrong_hash_at_rotation).is_err());
    assert!(state.verify_and_admit(&older).is_err());
}

#[test]
fn arc_finality_input_set_record_leaves_historical_states_unchanged() {
    let bootstrap = corrected_arc_bootstrap();
    assert_eq!(bootstrap.latest_block_validator_set_commitment_in, None);
    let json = serde_json::to_string(&bootstrap).expect("encode");
    assert!(!json.contains("latest_block_validator_set_commitment_in"));
    assert!(!json.contains("deposit_refunds_enabled"));

    // The historical rule never records the input set.
    let values = corrected_arc_public_values();
    let mut historical = bootstrap.clone();
    historical.verify_and_advance(&values).expect("advance");
    assert_eq!(historical.latest_block_validator_set_commitment_in, None);

    let mut admitted = bootstrap.clone();
    admitted.verify_and_admit(&values).expect("advance");
    assert!(admitted.latest_block_validator_set_commitment_in.is_some());
    assert_ne!(
        admitted.state_commitment_bytes().expect("commitment"),
        historical.state_commitment_bytes().expect("commitment"),
        "the recorded input set is part of the state commitment"
    );
    let decoded: PfUsdcArcFinalityStateV1 =
        serde_json::from_str(&serde_json::to_string(&admitted).expect("encode")).expect("decode");
    assert_eq!(decoded, admitted);
    let mut malformed = admitted.clone();
    malformed.latest_block_validator_set_commitment_in = Some("zz".to_string());
    assert!(malformed.validate().is_err());
}

#[test]
fn arc_finality_rechecks_only_the_route_of_a_previously_admitted_deposit() {
    let first = corrected_arc_public_values();
    let mut state = corrected_arc_bootstrap();
    state
        .verify_and_admit(&first)
        .expect("admitted under set A");

    // A later block rotates the validator set A -> B.
    let mut rotation = first.clone();
    rotation.deposit_id = "a3".repeat(32);
    rotation.arc_block_height += 9;
    rotation.arc_block_hash = "a4".repeat(32);
    rotation.validator_set_commitment_out = "a5".repeat(32);
    state.verify_and_admit(&rotation).expect("rotation");
    let pinned = state.clone();

    assert!(
        state.clone().verify_and_admit(&first).is_err(),
        "as a new deposit the proof is outside the active validator set"
    );
    state
        .verify_previously_admitted(&first)
        .expect("the admitted deposit keeps its route binding");
    let mut wrong_route = first.clone();
    wrong_route.route_id = "00".repeat(32);
    assert!(state.verify_previously_admitted(&wrong_route).is_err());
    let mut wrong_vault = first.clone();
    wrong_vault.vault_address = format!("0x{}", "11".repeat(20));
    assert!(state.verify_previously_admitted(&wrong_vault).is_err());
    assert_eq!(state, pinned);
}

#[test]
fn vault_bridge_deposit_liveness_gate_is_one_way_and_earliest_wins() {
    let kind = GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT;
    let mut governance = GovernanceState::new(1);
    assert_eq!(
        governance.vault_bridge_deposit_liveness_v1_activation_height(),
        None
    );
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
    for field in [
        "validator_set_commitment",
        "latest_block_hash",
        "latest_block_height",
    ] {
        let mut changed = activation.clone();
        let state = changed.arc_finality_bootstrap.as_mut().unwrap();
        match field {
            "validator_set_commitment" => state.validator_set_commitment = "ab".repeat(32),
            "latest_block_hash" => state.latest_block_hash = "cd".repeat(32),
            _ => state.latest_block_height += 1,
        }
        state
            .validate()
            .expect("changed trust state is structurally valid");
        assert_eq!(activation.profile, changed.profile);
        assert_eq!(activation.amendment, changed.amendment);
        assert!(changed.validate().is_err(), "{field}");
        assert!(changed.validate_for_replay().is_err(), "v2 replay: {field}");
        changed.amendment.kind = vault_bridge_arc_route_amendment_kind_v2(
            &changed.profile,
            changed.arc_finality_bootstrap.as_ref().unwrap(),
        )
        .unwrap();
        changed
            .validate()
            .expect("new trust state needs a new signed amendment kind");
    }

    let record =
        VaultBridgeRouteProfileRecordV1::new(&activation, activation.profile.activation_height)
            .expect("v2 record");
    assert_eq!(record.amendment_kind().unwrap(), activation.amendment.kind);
    let mut governance = GovernanceState::new(1);
    governance.amendments.push(activation.amendment.clone());
    governance.vault_bridge_route_profiles.push(record);
    governance
        .authorized_vault_bridge_route_profile(
            &activation.profile.asset_id,
            &activation.profile.profile_hash().unwrap(),
        )
        .expect("new route stays resolvable after installation");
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
    activation
        .validate_for_replay()
        .expect("historical v1 validation");
    let record = VaultBridgeRouteProfileRecordV1::new_for_replay(
        &activation,
        activation.profile.activation_height,
    )
    .unwrap();
    assert_eq!(record.amendment_kind().unwrap(), activation.amendment.kind);
    assert!(serde_json::to_value(&record)
        .unwrap()
        .get("arc_bootstrap_hash")
        .is_none());
}

#[test]
fn arc_deposit_free_sync_advances_pin_and_retains_rotation_for_late_deposits() {
    let mut state = corrected_arc_bootstrap();
    let mut deposit = corrected_arc_public_values();
    let old = state.validator_set_commitment.clone();
    state.validator_set_commitment = "ab".repeat(32);
    let rotation = ArcHeaderSyncV1 {
        chain_id: state.arc_chain_id,
        height: state.latest_block_height + 1,
        hash: "cd".repeat(32),
        validators_in: state.validator_set_commitment.clone(),
        validators_out: old,
    };
    state.sync_header(&rotation, true).unwrap();
    let pinned = state.clone();
    assert!(state.sync_header(&rotation, true).is_err());
    assert_eq!(pinned, state);
    assert_eq!(state.authenticated_rotations.len(), 1);
    deposit.arc_block_height = rotation.height + 1;
    state.verify_and_admit(&deposit).unwrap();
    deposit.arc_block_height = rotation.height;
    deposit.arc_block_hash = rotation.hash;
    deposit.validator_set_commitment_in = rotation.validators_in;
    state.verify_and_admit(&deposit).unwrap();
}

#[test]
fn arc_rotation_history_evicts_only_the_oldest_of_65_rotations() {
    let mut state = corrected_arc_bootstrap();
    let mut deposits = Vec::new();
    for index in 1..=65 {
        let mut deposit = corrected_arc_public_values();
        deposit.arc_block_height = state.latest_block_height + 1;
        deposit.arc_block_hash = format!("{index:064x}");
        deposit.validator_set_commitment_in = state.validator_set_commitment.clone();
        deposit.validator_set_commitment_out = format!("{:064x}", index + 100);
        state
            .sync_header(
                &ArcHeaderSyncV1 {
                    chain_id: state.arc_chain_id,
                    height: deposit.arc_block_height,
                    hash: deposit.arc_block_hash.clone(),
                    validators_in: deposit.validator_set_commitment_in.clone(),
                    validators_out: deposit.validator_set_commitment_out.clone(),
                },
                true,
            )
            .unwrap();
        deposits.push(deposit);
        if index == 64 {
            assert_eq!(state.authenticated_rotations.len(), 64);
            state.verify_and_admit(&deposits[0]).unwrap();
        }
    }

    assert_eq!(state.authenticated_rotations.len(), 64);
    let pinned = state.clone();
    assert!(state.verify_and_admit(&deposits[0]).is_err());
    for retained in &deposits[1..] {
        state.verify_and_admit(retained).unwrap();
    }
    assert_eq!(state, pinned);
}

#[test]
fn arc_validator_eras_reject_wrong_ranges_and_disconnected_history() {
    let mut state = corrected_arc_bootstrap();
    let floor = state.latest_block_height;
    let legacy = state.state_commitment_bytes().unwrap();
    state.validator_era_floor = Some(floor);
    assert_ne!(state.state_commitment_bytes().unwrap(), legacy);
    let mut deposit = corrected_arc_public_values();
    let a = state.validator_set_commitment.clone();
    let b = "ab".repeat(32);
    let c = "cd".repeat(32);
    for (end, next) in [(10, &b), (20, &c), (30, &a)] {
        for offset in [end - 9, end - 1] {
            state
                .sync_header(
                    &ArcHeaderSyncV1 {
                        chain_id: state.arc_chain_id,
                        height: floor + offset,
                        hash: deposit.arc_block_hash.clone(),
                        validators_in: state.validator_set_commitment.clone(),
                        validators_out: state.validator_set_commitment.clone(),
                    },
                    true,
                )
                .unwrap();
        }
        let transition = ArcHeaderSyncV1 {
            chain_id: state.arc_chain_id,
            height: floor + end,
            hash: format!("{end:064x}"),
            validators_in: state.validator_set_commitment.clone(),
            validators_out: next.clone(),
        };
        state.sync_header(&transition, true).unwrap();
        assert!(state.sync_header(&transition, true).is_err());
    }
    let pinned = state.clone();
    for (offset, expected) in [(1, &a), (9, &a), (11, &b), (19, &b), (21, &c), (29, &c)] {
        deposit.arc_block_height = floor + offset;
        for signer in [&a, &b, &c] {
            deposit.validator_set_commitment_in = signer.clone();
            deposit.validator_set_commitment_out = signer.clone();
            assert_eq!(state.verify_and_admit(&deposit).is_ok(), signer == expected);
        }
    }
    deposit.validator_set_commitment_in = a.clone();
    deposit.validator_set_commitment_out = a;
    for offset in [0, 10, 20, 30] {
        deposit.arc_block_height = floor + offset;
        assert!(state.verify_and_admit(&deposit).is_err());
    }
    deposit.arc_block_height = floor + 10;
    deposit.validator_set_commitment_out = b;
    assert!(state.verify_and_admit(&deposit).is_err());
    deposit.arc_block_hash = format!("{:064x}", 10);
    state.verify_and_admit(&deposit).unwrap();
    assert_eq!(state, pinned);

    let mut overlap = pinned.clone();
    overlap.authenticated_rotations[1].block_height = floor + 10;
    assert!(overlap.validate().is_err());
    let mut disconnected = pinned.clone();
    disconnected.authenticated_rotations[1].validator_set_commitment_in = "ee".repeat(32);
    assert!(disconnected.validate().is_err());
    state.latest_block_hash = "ee".repeat(32);
    assert!(state.validate().is_err());
}

#[test]
fn arc_era_eviction_discards_the_whole_interval_even_if_the_set_returns() {
    let mut state = corrected_arc_bootstrap();
    let mut deposit = corrected_arc_public_values();
    let floor = state.latest_block_height;
    state.validator_era_floor = Some(floor);
    for index in 1..=65 {
        let next = if index == 65 {
            deposit.validator_set_commitment_in.clone()
        } else {
            format!("{index:064x}")
        };
        state
            .sync_header(
                &ArcHeaderSyncV1 {
                    chain_id: state.arc_chain_id,
                    height: floor + 2 * index - 1,
                    hash: deposit.arc_block_hash.clone(),
                    validators_in: state.validator_set_commitment.clone(),
                    validators_out: state.validator_set_commitment.clone(),
                },
                true,
            )
            .unwrap();
        state
            .sync_header(
                &ArcHeaderSyncV1 {
                    chain_id: state.arc_chain_id,
                    height: floor + 2 * index,
                    hash: format!("{index:064x}"),
                    validators_in: state.validator_set_commitment.clone(),
                    validators_out: next,
                },
                true,
            )
            .unwrap();
        if index == 64 {
            state.verify_and_admit(&deposit).unwrap();
        }
    }
    assert_eq!(state.authenticated_rotations.len(), 64);
    assert_eq!(state.validator_era_floor, Some(floor + 2));
    assert!(state.verify_and_admit(&deposit).is_err());
    deposit.arc_block_height = floor + 3;
    deposit.validator_set_commitment_in = format!("{:064x}", 1);
    deposit.validator_set_commitment_out = deposit.validator_set_commitment_in.clone();
    state.verify_and_admit(&deposit).unwrap();
}

#[test]
fn arc_retired_header_requires_exact_precommit_and_expires() {
    let mut s = corrected_arc_bootstrap();
    s.validator_era_floor = Some(s.latest_block_height);
    let mut d = corrected_arc_public_values();
    s.verify_and_admit(&d).unwrap();
    let h = d.arc_block_height;
    let mut sync = ArcHeaderSyncV1 {
        chain_id: s.arc_chain_id,
        height: h + MAX_RETIRED_ERA_AGE,
        hash: "aa".repeat(32),
        validators_in: s.validator_set_commitment.clone(),
        validators_out: "bb".repeat(32),
    };
    s.sync_header(&sync, true).unwrap();
    s.verify_and_admit(&d).unwrap();
    let hash = d.arc_block_hash.clone();
    d.arc_block_hash = "ff".repeat(32);
    assert!(s.verify_and_admit(&d).is_err());
    d.arc_block_hash = hash;
    sync.height += 1;
    sync.validators_in = sync.validators_out.clone();
    s.sync_header(&sync, true).unwrap();
    assert!(s.verify_and_admit(&d).is_err());
    assert!(!s.authenticated_headers.contains_key(&h));
}
