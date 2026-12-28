//! Local certificate, admission and recovery regressions. No validator services.
use super::a666_recovery_regression_tests::{stage_certified_catch_up_artifacts, status_tuple};
use super::consensus_history::{
    aggregate_proposal_certificate_from_split_keys, copy_test_dir_recursive,
};
use super::*;

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn council_nonce_and_signature_failures_leave_governance_and_ledger_unchanged() {
    use postfiat_types::validator_profile::{
        Approval, GovernanceBatchApproval, GOVERNANCE_CONTEXT,
    };

    let mut genesis = Genesis::new_with_validator_count("council-test", 1);
    genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
    let (council, _) = super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    let validators = local_validator_ids(1).unwrap();
    let amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
        &cobalt_domain(&genesis),
        &EssentialSubsetConfig {
            validators: validators.clone(),
            quorum: 1,
        },
        postfiat_types::GOVERNANCE_KIND_CRYPTO_POLICY,
        2,
        validators,
        GovernanceAmendmentLifecycle {
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
        },
    )
    .unwrap();
    let mut batch = build_governance_action_batch(&genesis, vec![amendment], vec![]).unwrap();
    let mut approval = GovernanceBatchApproval {
        nonce: 1,
        inclusion_height: 1,
        signatures: vec![],
    };
    let message = approval
        .signing_message(&genesis, &genesis_hash(&genesis), &batch, "council-0")
        .unwrap();
    let mut signature = postfiat_crypto_provider::signature::sign(
        council.scheme,
        &council.private_key,
        GOVERNANCE_CONTEXT,
        &message,
    )
    .unwrap();
    approval.signatures.push(Approval {
        position: 0,
        signature: bytes_to_hex(&signature),
    });
    batch.profile_approval = Some(approval);
    let mut state = GovernanceState::new(1);
    let mut ledger = LedgerState::new(vec![]);
    let execute =
        |state: &mut GovernanceState, ledger: &mut LedgerState, batch: &GovernanceActionBatch| {
            crate::execution_actions::execute_governance_batch_with_replay(
                state,
                Some(ledger),
                Some(&genesis),
                batch,
                1,
                false,
                &[],
                None,
            )
        };
    let valid = execute(&mut state.clone(), &mut ledger.clone(), &batch);
    assert_eq!(valid.len(), 1);
    assert!(valid[0].accepted, "{valid:?}");

    // Keep the valid signature and inclusion height for the stale nonce case.
    for (nonce, reason) in [
        (1, "governance batch nonce or inclusion height mismatch"),
        (0, "invalid governance approval"),
    ] {
        state.profile_governance_nonce = nonce;
        if nonce == 0 {
            signature[0] ^= 1;
            batch.profile_approval.as_mut().unwrap().signatures[0].signature =
                bytes_to_hex(&signature);
        }
        let before = (state.clone(), ledger.clone());
        let receipts = execute(&mut state, &mut ledger, &batch);
        assert_eq!(receipts.len(), 1);
        assert!(!receipts[0].accepted);
        assert_eq!(receipts[0].code, "governance_approval_refused");
        assert_eq!(receipts[0].message, reason);
        assert_eq!((&state, &ledger), (&before.0, &before.1));
    }
}

fn initialize(dir: &Path) {
    init(InitOptions {
        data_dir: dir.into(),
        chain_id: "postfiat-local".into(),
        node_id: "validator-0".into(),
        validator_count: 6,
    })
    .unwrap();
}

fn transfer(dir: &Path, height: u64) -> PathBuf {
    let batch = dir.join(format!("transfer-{height}.json"));
    create_transfer_batch(BatchTransferOptions {
        data_dir: dir.into(),
        key_file: None,
        to: format!("pf{:0<38}", "recovery"),
        amount: 40 + height,
        batch_file: batch.clone(),
    })
    .unwrap();
    batch
}

#[test]
fn offline_validator_replays_three_certified_blocks_then_votes_at_tip() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let returning = root.path().join("returning");
    initialize(&source);
    let keys = read_validator_key_file(&source.join(VALIDATOR_KEYS_FILE)).unwrap();
    let mut online = write_split_validator_key_files(&source, &keys);
    let (offline_id, offline_key) = online.pop().unwrap();
    copy_test_dir_recursive(&source, &returning);
    super::fastpay_payment_safety::rewrite_fastpay_node_id(&returning, &offline_id);
    // No combined key file or offline key is available to the five signers.
    fs::remove_file(source.join(VALIDATOR_KEYS_FILE)).unwrap();
    fs::remove_file(&offline_key).unwrap();
    let mut tips = vec![status_tuple(&source)];
    for height in 1..=3 {
        let batch = transfer(&source, height);
        let (proposal, certificate_file, cert) = aggregate_proposal_certificate_from_split_keys(
            &source,
            &online,
            BATCH_KIND_TRANSPARENT,
            &batch,
            &format!("height-{height}"),
        );
        assert_eq!(proposal.block_height, height);
        assert_ne!(proposal.proposer, offline_id);
        assert_eq!(cert.certificate.quorum, 5);
        assert_eq!(cert.certificate.votes.len(), 5);
        assert!(cert
            .certificate
            .votes
            .legacy()
            .unwrap()
            .iter()
            .all(|v| v.validator != offline_id));
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: source.clone(),
            batch_file: batch,
            certificate_file: Some(certificate_file),
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        tips.push(status_tuple(&source));
    }
    // Reopen the genesis store. Recover using only archived payloads and certificates.
    assert_eq!(status_tuple(&returning), tips[0]);
    let history = blocks(BlockQueryOptions {
        data_dir: source.clone(),
        from_height: None,
        limit: None,
    })
    .unwrap();
    assert_eq!(history.len(), 3);
    for block in &history {
        let height = block.header.height;
        let (record, batch_file, certificate_file) =
            stage_certified_catch_up_artifacts(&source, &returning, root.path(), height, block);
        apply_batch_with_replay(
            ApplyBatchOptions {
                data_dir: returning.clone(),
                batch_file,
                certificate_file: Some(certificate_file),
            },
            Some(record),
        )
        .unwrap();
        assert_eq!(status_tuple(&returning), tips[height as usize]);
    }
    assert_eq!(status_tuple(&returning), status_tuple(&source));

    let batch = transfer(&source, 4);
    let proposal = source.join("four.json");
    propose_batch(BatchProposalOptions {
        data_dir: source.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
        batch_file: batch.clone(),
        proposal_file: proposal.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .unwrap();
    let vote = create_block_vote(BlockVoteOptions {
        data_dir: returning.clone(),
        verify_block_log: true,
        key_file: returning.join(offline_key.file_name().unwrap()),
        validator_id: None,
        batch_file: Some(batch),
        proposal_file: Some(proposal),
        timeout_certificate_file: None,
        block_height: Some(4),
        vote_file: returning.join("rejoined.json"),
    })
    .unwrap();
    assert_eq!(vote.vote.validator, offline_id);
    assert_eq!(vote.block_height, 4);
}

#[test]
fn malformed_or_inconsistent_batches_do_not_produce_proposals() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    initialize(dir);
    let before = status_tuple(dir);
    let batch_file = transfer(dir, 1);
    let mut batch = read_batch_file(&batch_file).unwrap();
    batch.batch_id = "00".repeat(48);
    let proposal_file = dir.join("proposal.json");
    for (bytes, reason) in [
        (b"{".to_vec(), "failed to parse transaction batch"),
        (serde_json::to_vec(&batch).unwrap(), "batch id mismatch"),
    ] {
        fs::write(&batch_file, bytes).unwrap();
        let error = propose_batch(BatchProposalOptions {
            data_dir: dir.into(),
            verify_block_log: true,
            batch_kind: Some(BATCH_KIND_TRANSPARENT.into()),
            batch_file: batch_file.clone(),
            proposal_file: proposal_file.clone(),
            view: Some(0),
            timeout_certificate_file: None,
            key_file: None,
            validator_id: None,
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains(reason), "{error}");
        assert!(!proposal_file.exists());
        assert_eq!(status_tuple(dir), before);
    }
}

#[test]
fn orchard_meters_the_entire_block_before_decoding_action_json() {
    let g = Genesis::for_new_chain("postfiat-local", 6);
    let action = ShieldedAction::OrchardV1(postfiat_types::OrchardActionPayload {
        action_json: "{".into(),
    });
    // Sixteen maximum-width native bundles consume the 128-unit budget.
    let at_limit = build_shielded_action_batch(&g, vec![action.clone(); 16]).unwrap();
    consensus_artifacts::check_orchard_block_budget(&g, &at_limit).unwrap();
    let over = build_shielded_action_batch(&g, vec![action; 17]).unwrap();
    let error = verify_shielded_action_batch_id(&g, &over).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        error.to_string(),
        "orchard_block_verification_budget_exceeded"
    );
}

#[test]
fn bridge_witness_and_unknown_route_rejections_preserve_bridge_state() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    initialize(dir);
    let store = NodeStore::new(dir);
    let genesis = store.read_genesis().unwrap();
    let registry = read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_FILE)).unwrap();
    let epoch = store.read_governance().unwrap().bridge_witness_epoch;
    let mut bridge = store.read_bridge().unwrap();
    let domain = create_bridge_domain_batch(BridgeDomainBatchOptions {
        data_dir: dir.into(),
        domain_id: "local-route".into(),
        name: "Local route".into(),
        source_chain: "source-chain".into(),
        target_chain: genesis.chain_id.clone(),
        bridge_id: "local-route".into(),
        door_account: "door:local-route".into(),
        inbound_cap: 30,
        outbound_cap: 30,
        batch_file: dir.join("route.json"),
    })
    .unwrap();
    let execute = |state: &mut BridgeState, batch: &BridgeActionBatch| {
        crate::execution_actions::execute_bridge_batch(&genesis, state, batch, epoch, &registry)
    };
    assert!(execute(&mut bridge, &domain)[0].accepted);
    store.write_bridge(&bridge).unwrap();
    let transfer = create_bridge_transfer_batch(BridgeTransferBatchOptions {
        data_dir: dir.into(),
        domain_id: "local-route".into(),
        direction: "inbound".into(),
        from: "external:local".into(),
        to: "pflocal".into(),
        asset_id: "POSTFIAT".into(),
        amount: 10,
        witness_id: "witness-1".into(),
        witness_epoch: None,
        witness_signer: DEFAULT_BRIDGE_WITNESS_SIGNER.into(),
        batch_file: dir.join("inbound.json"),
    })
    .unwrap();
    let before = bridge.clone();
    for code in ["bad_witness_signature", "unknown_domain"] {
        let mut actions = transfer.actions.clone();
        let BridgeAction::Transfer(action) = &mut actions[0] else {
            unreachable!()
        };
        if code == "unknown_domain" {
            action.domain_id = "unregistered".into();
        } else {
            let signature = &mut action.witness_attestation.as_mut().unwrap().signature_hex;
            let mut bytes = hex_to_bytes(signature).unwrap();
            bytes[0] ^= 1;
            *signature = bytes_to_hex(&bytes);
        }
        let batch = build_bridge_action_batch(&genesis, actions).unwrap();
        verify_bridge_action_batch_id(&genesis, &batch).unwrap();
        let receipts = execute(&mut bridge, &batch);
        assert_eq!(receipts.len(), 1);
        assert!(!receipts[0].accepted);
        assert_eq!(receipts[0].code, code, "{receipts:?}");
        assert_eq!(bridge, before);
    }
    assert!(execute(&mut bridge, &transfer)[0].accepted);
    assert_ne!(bridge, before);
}

#[test]
fn native_orchard_builders_reject_underpayment_before_proof_checks() {
    use postfiat_privacy_orchard::{
        OrchardBindingSignature, OrchardCircuitId, OrchardFlags, OrchardProofBytes,
        OrchardProofSystemId, OrchardShieldedAction,
    };

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    initialize(&dir);
    let action_file = dir.join("action.json");
    let batch_file = dir.join("batch.json");
    let minimum = ORCHARD_FEE_BURN_MIN_FEE;
    let fee = minimum - 1;
    // The proof cannot verify. A fee error establishes which check ran first.
    let action = OrchardShieldedAction {
        pool_id: ORCHARD_DEFAULT_POOL_ID.into(),
        proof_system_id: OrchardProofSystemId::production_v2(),
        circuit_id: OrchardCircuitId::action_v2(),
        flags: OrchardFlags::enabled(),
        anchor: OrchardAnchor::from_bytes(&[1; 32]).unwrap(),
        nullifiers: vec![OrchardNullifier::parse_hex("01".repeat(32)).unwrap()],
        randomized_verification_keys: vec![],
        value_commitments: vec![],
        output_commitments: vec![],
        encrypted_outputs: vec![],
        value_balance: fee.try_into().unwrap(),
        external_binding_hash: None,
        fee,
        proof: OrchardProofBytes::from_bytes(&[1; 128]).unwrap(),
        spend_authorization_signatures: vec![],
        binding_signature: OrchardBindingSignature::parse_hex("01".repeat(64)).unwrap(),
    };
    fs::write(&action_file, serde_json::to_vec(&action).unwrap()).unwrap();
    let refused = |error: io::Error, kind: &str| {
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            error.to_string(),
            format!("minimum Orchard {kind} fee is {minimum}")
        );
        assert!(!batch_file.exists());
    };
    refused(
        create_orchard_action_batch(OrchardActionBatchOptions {
            data_dir: dir.clone(),
            action_file: action_file.clone(),
            batch_file: batch_file.clone(),
        })
        .unwrap_err(),
        "action",
    );
    refused(
        create_orchard_withdraw_action_batch(OrchardWithdrawActionBatchOptions {
            data_dir: dir.clone(),
            action_file,
            batch_file: batch_file.clone(),
            to: "pfrecipient".into(),
            amount: 1,
            fee,
            policy_id: None,
            disclosure_hash: None,
        })
        .unwrap_err(),
        "withdraw",
    );
    let store = NodeStore::new(&dir);
    let genesis = store.read_genesis().unwrap();
    let governance = store.read_governance().unwrap();
    let native = |fee: u64| {
        let mut item = action.clone();
        item.value_balance = fee.try_into().unwrap();
        item.fee = fee;
        ShieldedAction::OrchardV1(postfiat_types::OrchardActionPayload {
            action_json: serde_json::to_string(&item).unwrap(),
        })
    };
    let assemble =
        |actions| assemble_shielded_atomic_batch_for_height(&genesis, &governance, 1, actions);

    // Price the complete envelope, including the decimal fee and balance.
    // A synthetic proof can pass preflight but cannot pass verification.
    let quote = |fee| orchard_wire_floor(&native(fee), action.nullifiers.len(), 0).unwrap();
    let floor = quote(postfiat_types::FEE_V1_ORCHARD_BUNDLE_PROOF_MIN_FEE_ATOMS);
    assert_eq!(quote(floor), floor);
    assemble(vec![native(floor)]).unwrap();
    for paid in [0, floor - 1] {
        let error = assemble(vec![native(floor), native(paid)]).unwrap_err();
        assert_eq!(error.to_string(), "rejectedFeeTooLow");
        assert!(!batch_file.exists());
    }

    let deposit_file = dir.join("deposit.json");
    let deposit = OrchardDepositActionFile {
        schema: ORCHARD_DEPOSIT_ACTION_FILE_SCHEMA.into(),
        action: OrchardShieldedAction {
            value_balance: -1,
            fee: 0,
            ..action
        },
        funding_transfer: read_batch_file(&transfer(&dir, 1))
            .unwrap()
            .transactions
            .remove(0),
        amount: 1,
        fee,
        policy_id: ORCHARD_DEPOSIT_POLICY_ID.into(),
        disclosure_hash: String::new(),
        external_binding_hash: String::new(),
    };
    fs::write(&deposit_file, serde_json::to_vec(&deposit).unwrap()).unwrap();
    refused(
        create_orchard_deposit_action_batch(OrchardDepositActionBatchOptions {
            data_dir: dir,
            deposit_file,
            batch_file: batch_file.clone(),
        })
        .unwrap_err(),
        "deposit",
    );
}
