use super::*;
use postfiat_types::{
    NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1, NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1,
};

pub(super) fn dummy_block_record(height: u64) -> BlockRecord {
    BlockRecord {
        header: BlockHeader {
            height,
            view: 0,
            parent_hash: format!("parent-{height}"),
            proposer: "validator-0".to_string(),
            batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
            batch_id: format!("batch-{height}"),
            state_root: format!("state-root-{height}"),
            bridge_exit_root: None,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 0,
            certificate_id: format!("certificate-{height}"),
            certificate: BlockCertificate {
                validators: vec!["validator-0".to_string()],
                quorum: 1,
                registry_root: String::new(),
                votes: Vec::new().into(),
            },
            consensus_v2_commit: None,
            block_hash: format!("block-{height}"),
        },
        receipt_ids: Vec::new(),
        fastpay_pre_state_effects: Vec::new(),
    }
}

#[test]
fn payment_finality_requires_pinned_history_and_replayed_receipt() {
    let data_dir = unique_test_dir("postfiat-independent-payment-finality");
    let chain = "postfiat-local";
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: chain.into(),
        node_id: "validator-0".into(),
        validator_count: 4,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let genesis_id = genesis_hash(&genesis);
    let registry = read_validator_registry_replay_base(&store).expect("genesis registry");
    let validators = active_validator_ids(&GovernanceState::new(genesis.validator_count)).unwrap();
    let root = validator_registry_root(&registry, &validators).unwrap();
    let verify =
        |id: &str| verify_payment_finality(&data_dir, chain, &genesis_id, &root, id.into());
    assert_eq!(
        verify(&"00".repeat(48)).unwrap().confirmation,
        PaymentConfirmation::Pending
    );

    let payee = "pfrecipient000000000000000000000000000001";
    let batch_file = data_dir.join("batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: payee.into(),
        amount: 25,
        batch_file: batch_file.clone(),
    })
    .expect("make signed payment");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply payment");
    let id = &receipts[0].tx_id;
    let evidence = verify(id).expect("verify native payment");
    assert_eq!(
        evidence.confirmation,
        PaymentConfirmation::IndependentlyVerified
    );
    assert_eq!(evidence.genesis_registry_root, root);
    let report = evidence.report.expect("retain replay evidence");
    assert!(report.block_log_verified);
    assert_eq!(report.receipt, receipts[0]);
    assert_eq!(report.transaction_rows[0].to_address, payee);
    assert_eq!(report.transaction_rows[0].amount, 25);
    assert!(
        verify_payment_finality(&data_dir, "different-chain", &genesis_id, &root, id.clone())
            .is_err()
    );
    assert!(
        verify_payment_finality(&data_dir, chain, &"00".repeat(48), &root, id.clone()).is_err()
    );
    assert!(
        verify_payment_finality(&data_dir, chain, &genesis_id, &"00".repeat(48), id.clone())
            .is_err()
    );

    let mut changed = receipts.clone();
    changed[0].code = "other".into();
    store.write_receipts(&changed).unwrap();
    assert!(verify(id).is_err(), "receipt contents must match execution");
    store.write_receipts(&receipts).unwrap();
    let original_blocks = store.read_blocks().unwrap();
    let mut blocks = original_blocks.clone();
    blocks.blocks[0]
        .header
        .certificate
        .votes
        .legacy_mut()
        .unwrap()
        .clear();
    store.write_blocks(&blocks).unwrap();
    assert!(verify(id).is_err(), "missing quorum evidence");
    store.write_blocks(&original_blocks).unwrap();

    let batch_file = data_dir.join("insufficient-funds.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: payee.into(),
        amount: u64::MAX,
        batch_file: batch_file.clone(),
    })
    .expect("make payment exceeding funds");
    let rejected = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("commit rejected payment");
    let rejection = verify(&rejected[0].tx_id).unwrap();
    assert_eq!(rejection.confirmation, PaymentConfirmation::Rejected);
    assert_eq!(rejection.report.unwrap().receipt, rejected[0]);

    let handoff_file = data_dir.join("archive-handoff.json");
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: data_dir.clone(),
        from_height: 1,
        to_height: 1,
        archive_uri: Some("archive://unit/pinned-finality".into()),
        output_file: handoff_file.clone(),
        overwrite: false,
    })
    .unwrap();
    let mut options = HistoryOptions::with_defaults(data_dir.clone());
    options.prune_up_to_height = Some(1);
    options.retain_recent_blocks = 0;
    options.minimum_replay_window_blocks = 0;
    options.archive_handoff_file = Some(handoff_file);
    assert!(history_prune(options).unwrap().pruned);
    assert!(
        verify(&rejected[0].tx_id)
            .unwrap_err()
            .to_string()
            .contains("complete history")
    );
    fs::remove_dir_all(data_dir).unwrap();
}

#[test]
fn tx_finality_hot_path_rejects_duplicate_receipts_and_block_links() {
    let data_dir = unique_test_dir("postfiat-finality-duplicates");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    }).expect("init");
    let batch_file = data_dir.join("batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(), key_file: None,
        to: "pfrecipient000000000000000000000000000001".to_string(),
        amount: 25, batch_file: batch_file.clone(),
    }).expect("batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(), batch_file, certificate_file: None,
    }).expect("apply");
    let options = TxFinalityQueryOptions {
        data_dir: data_dir.clone(), tx_id: receipts[0].tx_id.clone(), audit_block_log: false,
    };
    assert!(tx_finality(options.clone()).expect("unique finality").confirmed);
    let store = NodeStore::new(&data_dir);
    store.write_receipts(&[receipts[0].clone(), receipts[0].clone()]).expect("duplicate receipts");
    let error = tx_finality(options.clone()).expect_err("duplicate receipts");
    assert!(error.to_string().contains("multiple receipts"), "{error}");
    store.write_receipts(&receipts).expect("restore receipts");
    let original = store.read_blocks().expect("blocks");
    let mut duplicated = original.clone();
    duplicated.blocks.push(original.blocks[0].clone());
    store.write_blocks(&duplicated).expect("duplicate block");
    let error = tx_finality(options.clone()).expect_err("duplicate block links");
    assert!(error.to_string().contains("multiple blocks"), "{error}");
    let mut duplicated = original;
    duplicated.blocks[0].receipt_ids.push(receipts[0].tx_id.clone());
    store.write_blocks(&duplicated).expect("duplicate link in one block");
    let error = tx_finality(options).expect_err("duplicate links");
    assert!(error.to_string().contains("multiple blocks"), "{error}");
    fs::remove_dir_all(data_dir).expect("cleanup");
}

fn historical_wan_genesis() -> Genesis {
    serde_json::from_str(include_str!(
        "../../testdata/wan-devnet-height-2-seed/genesis.json"
    ))
    .unwrap()
}

#[test]
fn wan_devnet_legacy_replay_requires_the_historical_genesis() {
    let historical = historical_wan_genesis();
    let mut other = historical.clone();
    other.validator_count = 1;
    let mut block = dummy_block_record(119);
    assert!(archived_wan_devnet_legacy_nav_profile_id_allowed(
        &historical,
        &block
    ));
    assert!(!archived_wan_devnet_legacy_nav_profile_id_allowed(
        &other, &block
    ));
    block.header.height = 120;
    assert!(!archived_wan_devnet_legacy_nav_profile_id_allowed(
        &historical,
        &block
    ));
}

#[test]
fn archived_transparent_replay_accepts_wan_devnet_legacy_batch_id_only() {
    let genesis = historical_wan_genesis();
    let mut block = dummy_block_record(9);
    block.header.batch_id = "ff".repeat(48);
    block.header.receipt_count = 0;
    let legacy_batch = TransactionBatch::new(block.header.batch_id.clone(), Vec::new());
    let payload_json = serde_json::to_string(&legacy_batch).expect("legacy payload");
    let archive_entry = BatchArchiveEntry {
        batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
        batch_id: block.header.batch_id.clone(),
        payload_hash: batch_archive_payload_hash(
            &genesis,
            BATCH_KIND_TRANSPARENT,
            &block.header.batch_id,
            &payload_json,
        )
        .expect("legacy payload hash"),
        payload_json,
    };
    verify_archived_payload(&genesis, &block, &archive_entry)
        .expect("WAN devnet legacy transparent self-id verifies");

    let mut other = genesis.clone();
    other.validator_count = 2;
    verify_archived_payload(&other, &block, &archive_entry)
        .expect_err("a chain name alone must not enable legacy transparent ids");

    let non_wan_genesis =
        Genesis::try_new_with_validator_count("postfiat-local".to_string(), 1)
            .expect("local genesis");
    let non_wan_error =
        verify_archived_payload(&non_wan_genesis, &block, &archive_entry)
            .expect_err("legacy transparent id is not accepted outside WAN devnet window");
    assert!(
        non_wan_error
            .to_string()
            .contains("archived transparent payload invalid"),
        "{non_wan_error}"
    );

    let mut block_after_legacy_window = block.clone();
    block_after_legacy_window.header.height = 10;
    let height_error =
        verify_archived_payload(&genesis, &block_after_legacy_window, &archive_entry)
            .expect_err("legacy transparent id is not accepted after WAN devnet window");
    assert!(
        height_error
            .to_string()
            .contains("archived transparent payload invalid"),
        "{height_error}"
    );

    let tampered_batch = TransactionBatch::new("aa".repeat(48), Vec::new());
    let tampered_payload_json =
        serde_json::to_string(&tampered_batch).expect("tampered payload");
    let tampered_archive_entry = BatchArchiveEntry {
        batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
        batch_id: block.header.batch_id.clone(),
        payload_hash: batch_archive_payload_hash(
            &genesis,
            BATCH_KIND_TRANSPARENT,
            &block.header.batch_id,
            &tampered_payload_json,
        )
        .expect("tampered payload hash"),
        payload_json: tampered_payload_json,
    };
    let tampered_error =
        verify_archived_payload(&genesis, &block, &tampered_archive_entry)
            .expect_err("payload self-id must still match block id");
    assert!(
        tampered_error
            .to_string()
            .contains("archived payload batch id mismatch"),
        "{tampered_error}"
    );
}

#[test]
fn wan_devnet_legacy_nav_profile_id_replays_optional_field_schema() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/wan-devnet-catchup-block-3/batch.json");
    let batch_json = fs::read_to_string(&fixture).unwrap_or_else(|error| {
        panic!("read WAN block-3 fixture at {}: {error}", fixture.display())
    });
    let batch: TransactionBatch =
        serde_json::from_str(&batch_json).expect("parse WAN block-3 profile batch");
    let transaction = batch
        .asset_transactions
        .first()
        .expect("fixture has profile registration");
    let AssetTransactionOperation::NavProfileRegister(operation) =
        &transaction.unsigned.operation
    else {
        panic!("fixture transaction is not nav_profile_register");
    };
    let mut successor_transaction = transaction.clone();
    let AssetTransactionOperation::NavProfileRegister(successor_operation) =
        &mut successor_transaction.unsigned.operation
    else {
        unreachable!();
    };
    successor_operation.verifier_kind =
        NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1.to_string();
    successor_operation.public_values_schema =
        NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1.to_string();
    successor_operation.source_manifest_hash = "12".repeat(48);
    successor_operation.valuation_unit_id = "13".repeat(48);
    successor_operation.max_observation_span_blocks = 8;
    assert!(legacy_nav_profile_register_signing_byte_candidates(&successor_transaction).is_empty());

    let current_profile = NavProofProfile::new(
        operation.registrant.clone(),
        operation.verifier_kind.clone(),
        operation.effective_source_class(),
        operation.max_snapshot_age_blocks,
        operation.challenge_window_blocks,
        operation.max_epoch_gap_blocks,
        operation.settle_deadline_blocks,
        operation.min_challenge_bond,
        operation.min_attestations,
        operation.tolerance_bp,
        operation.valuation_policy_hash.clone(),
        operation.sp1_program_vkey.clone(),
        operation.sp1_proof_encoding.clone(),
        operation.max_proof_bytes,
        operation.max_public_values_bytes,
    )
    .expect("current profile");
    assert_ne!(
        current_profile.profile_id,
        "75c10ab4aaa8ed3b2fb6400e4d525a1ae443d1762e779d938dc743e478bbe3d83168f7825b1cb290803d07125f6d3b22"
    );
    assert_eq!(
        legacy_nav_profile_id_without_empty_sp1_fields(operation),
        "75c10ab4aaa8ed3b2fb6400e4d525a1ae443d1762e779d938dc743e478bbe3d83168f7825b1cb290803d07125f6d3b22"
    );

    let genesis = historical_wan_genesis();
    let mut block = dummy_block_record(3);
    let mut ledger = LedgerState::new(Vec::new());
    ledger.nav_proof_profiles.push(current_profile.clone());
    replay_legacy_wan_devnet_nav_profile_ids(&genesis, &block, &mut ledger, &batch)
        .expect("legacy profile id replay");
    assert_eq!(
        ledger.nav_proof_profiles[0].profile_id,
        "75c10ab4aaa8ed3b2fb6400e4d525a1ae443d1762e779d938dc743e478bbe3d83168f7825b1cb290803d07125f6d3b22"
    );

    block.header.height = WAN_DEVNET_LEGACY_NAV_PROFILE_ID_SCHEMA_MAX_HEIGHT + 1;
    let mut ledger_after_window = LedgerState::new(Vec::new());
    ledger_after_window
        .nav_proof_profiles
        .push(current_profile.clone());
    replay_legacy_wan_devnet_nav_profile_ids(
        &genesis,
        &block,
        &mut ledger_after_window,
        &batch,
    )
    .expect("profile id replay outside window is no-op");
    assert_eq!(
        ledger_after_window.nav_proof_profiles[0].profile_id,
        current_profile.profile_id
    );
}

#[test]
fn wan_devnet_legacy_receipt_replay_accepts_tx_id_drift_only() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "testdata/wan-devnet-legacy-round-6-reserve-submit/asset.batch.json",
    );
    let batch_json = fs::read_to_string(&fixture).unwrap_or_else(|error| {
        panic!("read WAN round-6 fixture at {}: {error}", fixture.display())
    });
    let batch: TransactionBatch =
        serde_json::from_str(&batch_json).expect("parse WAN round-6 reserve batch");
    let transaction = batch
        .asset_transactions
        .first()
        .expect("fixture has reserve submit");
    let legacy_signing_bytes =
        legacy_nav_reserve_submit_signing_bytes_without_sp1_evidence_fields(transaction)
            .expect("fixture uses the legacy reserve-submit preimage");
    let public_key = hex_to_bytes(&transaction.public_key_hex).expect("public key hex");
    let signature = hex_to_bytes(&transaction.signature_hex).expect("signature hex");
    assert!(
        ml_dsa_65_verify(&public_key, &legacy_signing_bytes, &signature),
        "historical WAN reserve-submit signature must verify under the legacy replay preimage"
    );
    assert!(
        !ml_dsa_65_verify(&public_key, &transaction.unsigned.signing_bytes(), &signature),
        "historical WAN reserve-submit fixture should not verify under the current preimage"
    );

    let genesis = historical_wan_genesis();
    let block = dummy_block_record(6);
    let replayed = Receipt::accepted(
        asset_transaction_tx_id(transaction),
        "asset transaction applied; fee burned",
    )
    .with_fee_policy_and_state_expansion(33, 33, 23, 10, 10);
    let mut persisted = replayed.clone();
    persisted.tx_id =
        "ee510658a25a14e1cb9d4f25df2142e90522e5d7d9787d0d642937c1515f6553396d3a640fecffbe630761ea697d6773"
            .to_string();
    assert!(replayed_receipt_matches_persisted(
        &genesis, &block, &replayed, &persisted
    ));

    let mut semantically_different = persisted.clone();
    semantically_different.fee_burned += 1;
    assert!(!replayed_receipt_matches_persisted(
        &genesis,
        &block,
        &replayed,
        &semantically_different
    ));

    let non_wan_genesis =
        Genesis::try_new_with_validator_count("postfiat-local".to_string(), 1)
            .expect("non-wan genesis");
    assert!(!replayed_receipt_matches_persisted(
        &non_wan_genesis,
        &block,
        &replayed,
        &persisted
    ));
}

#[test]
fn wan_devnet2_receipt_id_drift_is_exactly_allowlisted() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let mut block = dummy_block_record(17);
    block.header.batch_id =
        "ace64594dd02afedcab12a380d16a4b3e754ec14463f0daf971b9962c0bd9093c9b73f74bd81f4c735b328fee4d9c620"
            .to_string();
    assert!(archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis, &block
    ));
    assert!(archived_pre_pricing_swap_execution_allowed(
        true,
        &genesis,
        block.header.height,
        &block.header.batch_id,
    ));
    assert!(!archived_pre_pricing_swap_execution_allowed(
        false,
        &genesis,
        block.header.height,
        &block.header.batch_id,
    ));

    let mut archived_egress = dummy_block_record(82);
    archived_egress.header.batch_id =
        "95cfdfc8d5d8f523709431209de3722be2daaa826180068d2eac5974e58355a21216e490a216bf681652bc6a77dacd07"
            .to_string();
    assert!(archived_wan_devnet2_pre_repin_private_egress_allowed(
        &genesis,
        archived_egress.header.height,
        &archived_egress.header.batch_id,
    ));
    assert!(archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &archived_egress,
    ));
    assert!(archived_pre_repin_private_egress_execution_allowed(
        true,
        &genesis,
        archived_egress.header.height,
        &archived_egress.header.batch_id,
    ));
    assert!(!archived_pre_repin_private_egress_execution_allowed(
        false,
        &genesis,
        archived_egress.header.height,
        &archived_egress.header.batch_id,
    ));

    let mut wrong_egress_height = archived_egress.clone();
    wrong_egress_height.header.height += 1;
    assert!(!archived_wan_devnet2_pre_repin_private_egress_allowed(
        &genesis,
        wrong_egress_height.header.height,
        &wrong_egress_height.header.batch_id,
    ));

    let mut wrong_height = block.clone();
    wrong_height.header.height = 18;
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &wrong_height
    ));

    let mut wrong_batch = block.clone();
    wrong_batch.header.batch_id = "00".repeat(48);
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &wrong_batch
    ));

    let other_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("other genesis");
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &other_chain,
        &block
    ));
}

#[test]
fn wan_devnet2_rejected_private_primary_replay_drift_is_exactly_allowlisted() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let mut block = dummy_block_record(377);
    block.header.batch_kind = BATCH_KIND_SHIELDED.to_string();
    block.header.batch_id =
        "aed030cd9716c15217cd371820c74bc88d589dc0dadf5e4cd4145d83ffe99197d613da52a72966bf0db5de6159f7d570"
            .to_string();

    let replayed = Receipt::rejected(
        "588d078c219ad6bebfa48669ee980d31ae27936981ba8335a2bfd8da246497f9598057413601b73eef9b63438c924bfb",
        "asset_orchard_private_primary_issue_apply_error",
        "issued asset supply exceeds finalized NAV circulating supply for `02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b`: global supply 105520010 exceeds finalized supply 105005010",
    );
    let persisted = Receipt::rejected(
        "4af10a87b60ce1343054b770d4b265e08ee2ca4a1cc0ee28894377de8c2c3d9f01e293adb39c0021407e3cf556daba9a",
        "bad_pftl_uniswap_receipt",
        "unsupported pftl_uniswap receipt transition",
    );

    assert!(archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis, &block
    ));
    assert!(replayed_receipt_matches_persisted(
        &genesis, &block, &replayed, &persisted
    ));

    let mut accepted_replay = replayed.clone();
    accepted_replay.accepted = true;
    assert!(!replayed_receipt_matches_persisted(
        &genesis,
        &block,
        &accepted_replay,
        &persisted,
    ));

    let mut charged_persisted = persisted.clone();
    charged_persisted.fee_charged = 1;
    assert!(!replayed_receipt_matches_persisted(
        &genesis,
        &block,
        &replayed,
        &charged_persisted,
    ));

    let mut wrong_height = block.clone();
    wrong_height.header.height += 1;
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &wrong_height,
    ));
    assert!(!replayed_receipt_matches_persisted(
        &genesis,
        &wrong_height,
        &replayed,
        &persisted,
    ));

    let mut wrong_batch = block.clone();
    wrong_batch.header.batch_id = "00".repeat(48);
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &wrong_batch,
    ));

    let other_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("other genesis");
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &other_chain,
        &block,
    ));
}

#[test]
fn wan_devnet2_accepted_private_primary_replay_is_exactly_allowlisted() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let issue_height = 378;
    let issue_batch =
        "1d971584eb5cf2752aed24b7128f0412517a12844549998a66879634d3c70fe73d6ae209317052f2fd696f17f08a8b11";
    let redeem_height = 407;
    let redeem_batch =
        "7a494fc0cfa8f99b681fe8501ec2425e0307be771dfe4fcc26634586bbeb4675b77862d009d518ff1650e724a19fce01";

    assert!(archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        issue_height,
        issue_batch,
        false,
    ));
    assert!(archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        redeem_height,
        redeem_batch,
        true,
    ));

    let mut issue_block = dummy_block_record(issue_height);
    issue_block.header.batch_kind = BATCH_KIND_SHIELDED.to_string();
    issue_block.header.batch_id = issue_batch.to_string();
    assert!(archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &issue_block,
    ));
    issue_block.header.batch_kind = BATCH_KIND_TRANSPARENT.to_string();
    assert!(!archived_wan_devnet2_legacy_receipt_id_drift_allowed(
        &genesis,
        &issue_block,
    ));

    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        issue_height,
        issue_batch,
        true,
    ));
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        redeem_height,
        redeem_batch,
        false,
    ));
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        issue_height + 1,
        issue_batch,
        false,
    ));
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        issue_height,
        &"00".repeat(48),
        false,
    ));

    let other_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("other genesis");
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &other_chain,
        issue_height,
        issue_batch,
        false,
    ));

    let atomic_issue_height = 483;
    let atomic_issue_batch =
        "ae642f1cce0e11116a6ae5965ec7704846f55ae40113a2650fada8604aee5ccec2c28f2b4bb067db7c803441eadae2de";
    let final_redeem_height = 527;
    let final_redeem_batch =
        "37989cf924c9feff9eb669f78ad5cbcdb86b4861bd6c2ef80cb02c181717f07359b24e034cff5aa208aad2e20db1c8fd";
    assert!(archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        atomic_issue_height,
        atomic_issue_batch,
        false,
    ));
    assert!(archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        final_redeem_height,
        final_redeem_batch,
        true,
    ));
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        atomic_issue_height,
        atomic_issue_batch,
        true,
    ));
    assert!(!archived_wan_devnet2_private_primary_execution_allowed(
        &genesis,
        final_redeem_height,
        final_redeem_batch,
        false,
    ));
}

#[test]
fn wan_devnet2_deduplicated_governance_receipt_is_exactly_allowlisted() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let (height, batch_id, receipt_id) = WAN_DEVNET2_DEDUPLICATED_GOVERNANCE_RECEIPT;
    let mut block = dummy_block_record(height);
    block.header.batch_kind = BATCH_KIND_GOVERNANCE.to_string();
    block.header.batch_id = batch_id.to_string();
    assert!(archived_wan_devnet2_deduplicated_governance_receipt_allowed(
        &genesis, &block, receipt_id
    ));

    let mut wrong_height = block.clone();
    wrong_height.header.height += 1;
    assert!(!archived_wan_devnet2_deduplicated_governance_receipt_allowed(
        &genesis,
        &wrong_height,
        receipt_id
    ));
    let mut wrong_batch = block.clone();
    wrong_batch.header.batch_id = "00".repeat(48);
    assert!(!archived_wan_devnet2_deduplicated_governance_receipt_allowed(
        &genesis,
        &wrong_batch,
        receipt_id
    ));
    assert!(!archived_wan_devnet2_deduplicated_governance_receipt_allowed(
        &genesis,
        &block,
        &"00".repeat(48)
    ));
    let other_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("other genesis");
    assert!(!archived_wan_devnet2_deduplicated_governance_receipt_allowed(
        &other_chain,
        &block,
        receipt_id
    ));

    let mut first_attempt = dummy_block_record(64);
    first_attempt.header.batch_kind = BATCH_KIND_GOVERNANCE.to_string();
    first_attempt.header.batch_id =
        "b9dfc8ddbaefa6fa9ae458b1326c88c4f414b2c92987390732a7bee27ff2eeab2b741b2cc2b3b8c7d8d58e3949e57913"
            .to_string();
    let replayed = Receipt::rejected(
        receipt_id,
        "vault_bridge_route_profile_rejected",
        "vault bridge route asset is missing from the NAV registry",
    );
    let persisted = Receipt::accepted(receipt_id, "vault bridge route profile activated");
    assert!(replayed_receipt_matches_persisted(
        &genesis,
        &first_attempt,
        &replayed,
        &persisted
    ));
    let mut tampered = replayed.clone();
    tampered.message.push_str(" (tampered)");
    assert!(!replayed_receipt_matches_persisted(
        &genesis,
        &first_attempt,
        &tampered,
        &persisted
    ));
}

#[test]
fn wan_devnet2_pre_age_release_state_roots_are_exactly_allowlisted() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    for (height, batch_id) in [
        (
            66,
            "2657b1fcc26ec48d0c55e26d75abab784e287f5022d03f1c77eb54028538d4487dc472239346288cfd65a857b473e8b8",
        ),
        (
            67,
            "a4b2c426004698c46fd99a1dfe26fa6d41cd3c557cb13f0e4a2dea385e02e0b4a2a341e71cb7c4774d0a2b403ab82a01",
        ),
        (
            68,
            "3441a3554f92100dcce900e641129d540972fd0689f2935a37408f11d340e503a7fac9dad1518a3fdcd456938372f0b7",
        ),
    ] {
        let mut block = dummy_block_record(height);
        block.header.batch_id = batch_id.to_string();
        assert!(archived_wan_devnet2_pre_age_release_state_root_allowed(
            &genesis, &block
        ));
        block.header.batch_id = "00".repeat(48);
        assert!(!archived_wan_devnet2_pre_age_release_state_root_allowed(
            &genesis, &block
        ));
    }
    let mut wrong_height = dummy_block_record(69);
    wrong_height.header.batch_id =
        "3441a3554f92100dcce900e641129d540972fd0689f2935a37408f11d340e503a7fac9dad1518a3fdcd456938372f0b7"
            .to_string();
    assert!(!archived_wan_devnet2_pre_age_release_state_root_allowed(
        &genesis,
        &wrong_height
    ));
    let other_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("other genesis");
    wrong_height.header.height = 68;
    assert!(!archived_wan_devnet2_pre_age_release_state_root_allowed(
        &other_chain,
        &wrong_height
    ));
}

#[test]
fn wan_devnet2_incremental_age_release_is_exactly_allowlisted() {
    const BATCH_ID: &str =
        "e0bd2eca7b23294afd24dae19b535fbcc8ef26159b5718dac02b30918d5f7d36418fd53114b072c48e39d816c8ad243c";
    const TX_ID: &str =
        "6a93f92d067fe32acac2a04afcddfa017324102d2c3ccb73c4f0d1e0e13710c97ab2922e114a5dadf28ad0f8d4cb4f49";
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let mut block = dummy_block_record(170);
    block.header.batch_id = BATCH_ID.to_string();
    block.receipt_ids = vec![TX_ID.to_string()];
    assert!(
        archived_wan_devnet2_incremental_age_release_identity_allowed(
            &genesis, &block, TX_ID, true
        )
    );
    assert!(
        !archived_wan_devnet2_incremental_age_release_identity_allowed(
            &genesis,
            &block,
            &"00".repeat(48),
            true
        )
    );
    assert!(
        !archived_wan_devnet2_incremental_age_release_identity_allowed(
            &genesis, &block, TX_ID, false
        )
    );
    block.header.height += 1;
    assert!(
        !archived_wan_devnet2_incremental_age_release_identity_allowed(
            &genesis, &block, TX_ID, true
        )
    );
}

#[test]
fn wan_devnet2_legacy_non_nav_spread_supply_window_is_chain_and_boundary_bound() {
    const FIRST_BLOCK_HASH: &str =
        "312f80de94d1d10b2049bb78d02351fe9aa00dfac7a18821e873d580eee77a86069b8165f9727d6c835ec9da0a937cb4";
    const FIRST_BATCH_ID: &str =
        "ff1b6e01ca8f103dd4c53b4e3e065d6b12a2cd2b47cbd242ab29a67e0d9cc4d6be92cd1f19771bec893ccfa68704cc5a";
    const LAST_BLOCK_HASH: &str =
        "2333396826284869daaf47d93de5f14641e6fe8b0ebbe74fc3f5b910b5df66d4d81ed35ff3f7d7b2b776dce39d596450";
    const LAST_BATCH_ID: &str =
        "62b0426750964de44b813982b5ef91c7484c533a42273d5cbf591e736e54e9b9b30bd1a8a21c645ee90cddb73b92a35c";
    let mut genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    genesis.consensus_v2_activation_height = Some(1);

    let mut first = dummy_block_record(360);
    first.header.block_hash = FIRST_BLOCK_HASH.to_string();
    first.header.batch_id = FIRST_BATCH_ID.to_string();
    first.header.state_root =
        "7550f3d1d6107eda17870d3dc328fcbc50072223c9be622e3fea875a5b63f65a301f9a872db6f5456f8fc8f1c72cc664"
            .to_string();
    first.receipt_ids = vec![
        "489ad9aa1f0390e17e3c42ab0abe1814e2c06f168ac1bab953b99d2a539ab4ff97cb38bb4a67bcc0c94f5d094a8d2608"
            .to_string(),
        "3e9681402faecb913bc055bfea45f0d077e2ea645c70dde587e3c5a98d0dd1e1392553012f5edde301792359eb566e97"
            .to_string(),
    ];
    assert!(
        archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(&genesis, &first)
    );

    let middle = dummy_block_record(500);
    assert!(
        archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(&genesis, &middle)
    );
    assert!(archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
        &genesis, &middle,
    ));
    assert!(archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
        &genesis,
        &dummy_block_record(905),
    ));
    assert!(
        !archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
            &genesis,
            &dummy_block_record(906),
        )
    );
    let mut activation_block = dummy_block_record(906);
    activation_block.header.block_hash =
        "c3956e2d6d7285de4222632144f2d5038c5a7e83beb899b6234f8afc44255674cbb495f00ebc9559f4d78334bb41cbfd"
            .to_string();
    activation_block.header.batch_id =
        "e57bd766ba843e9e30a908451874a50e3e9fd1e13e23830844808a105b54442a4cd50722a7ae29cdeb539ba42c1b0a94"
            .to_string();
    activation_block.header.state_root =
        "d62ec7003ed36a90c767cbf6cf306184258104b5b0d2a72fe2bdb78f90e7f0c018042398cbfd319824ddb40d724d2cce"
            .to_string();
    activation_block.receipt_ids = vec![
        "60b6a5dc308b5665408336ff16d2b4f042112556e587394c517c59290cc871d93d29cb8429e617aa8c3e904eaeafa031"
            .to_string(),
    ];
    assert!(archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
        &genesis,
        &activation_block,
    ));
    activation_block.header.height += 1;
    assert!(
        !archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
            &genesis,
            &activation_block,
        )
    );

    let archived_orchard_aware_claims = [
        (
            779,
            "7f503168661e3a74a21d11f28a0c9a3b53504ca5f64ab5e438dd65db59b82ee0b2fd7f0c9480e16625581344679303ec",
            "866bdb4b0f71b57b8922a7f8fa265e64be7c1b5726b9386c7f0a0e10b948cd0883043055666502be22ee7d4dfea072e1",
            "2a2a9bf6a7aca98b45e9daadd9b233045ffc225a26eda380233964a56c6e894ce598a198279a24bc52386fc597777b71",
            "46dde341b0a5eb6dc9359e40bfbf0cc7f7dd489b9fc2bb915c17a8948f675917e635cf05557a5a53944039c7771b9afd",
        ),
        (
            798,
            "22c040bd695e69bc9e3c3529d4e2ce9fd8823c60229b95eb0d911f259a84a2328fdbdc2f1f2f25cda0e33aa3cb03b7f6",
            "e5a40de9636c7916f320095ec810f460e67d70e2ad539476837a1f54a5e9cd1aaef37b510816f0c61b3f0bfc52e606f7",
            "d5a1c417fd38a1d0d2d756f6ad2db26f9d91cce750785e184dd0e248e152a2261d024ee845d4209d418313ffee5b44f9",
            "860e0f119d63723728526797c37f95ba40823d077939004d8467a618e5c657d3e2cee507dfc5e7a1f12657c47af9f3ca",
        ),
        (
            803,
            "a99df42c93f7f4ce439635abc770ae69675c46141f96c64497505b2c889f9b8bfcdc3a9f7eed3866bbb8d6a54c21ef41",
            "df0c69990676a088f496d56df75b4d0913d21f940a4073797022212986103ac96963adabeab3ddac2116e293ea266229",
            "af2ae716a63bb30cb4da41091a5fa99c1afb80cf625222e6dc7eda3cdd14eabe49292477dcf95578425dd8364822d3f4",
            "debc3100cb7fd6ccea6fe7191ad1e69804d6630efc3f858868545f836e8b4b2e4c7d395e70aca6907a57a032391dd038",
        ),
        (
            814,
            "8258fc310d30031aed66381b5baf6170212c728bdbcb48bc358e94e6abc56597f2bf1bce303fd9be93f9fb6019ac9e54",
            "ffe93862ab226c735a2ee205aa6baf7cae23ae8ced437e115f1d67108ff615e92a9883c64b7df1d45b40c5270f4f84ee",
            "8ecdb30af9d58aedfe5638f8e5e016928226702a2dc78464ee83d7a1cea7c39095430de4dcbd61821042bed5e269697b",
            "e31c2856843d31f2391020d4fa08cffaded5013553f06b8edca2ca87f5707c95332b5e279708ac7b69e590f4e383afc8",
        ),
        (
            825,
            "3d1e8f94749159ecf376da3e2ff2150c9a69742299b1100ff8f820ead8d5df6e565dc9b40e6bcf2f5a5c6952e3f3f731",
            "4eb58508409980205adfa60eb846883c74f0045c751e560e799800d6137757c88dd969606936c8eef88e301afa88b96e",
            "402ddf1ba58c83938c74d927d9e0d3988a80850bd81a70ea71f62257801003e6251d4c6d77e1fb5ce76bdc9377452080",
            "42fea35a210f45a5d7109578284521a0b432734f6c8e64a08a1edcd61282ce36cd6657fa02f4e13c02195752a280278c",
        ),
        (
            836,
            "50dbb7c94c70252b2a0b032c9dedc7ecfc219f2ff489c7ab07cc1bb8c87e43df299764c6d1ea54d044a85dcdded8853e",
            "229d4a401bb58c5dd9c823a6e45ac812eed0203cc00125886497fe209f6e8012bcf7fff2a2eed6cc12d8329268aba4f6",
            "bd34512c026330c760e7c8700ab1cf0dcdfe4ac0892be99b6bc97e1ee9e74e23b84767c6b7f314970a28e7d521e4ab20",
            "1ededdbc8e51e35f2c89c5774f55d593233a9f00354d3a11760f7402ed5e4f5d17465a00fa8e4b9199c963068d5a09df",
        ),
        (
            847,
            "190f50796f81fc1144ac037e2a2a99051b0af8c4b3a49704a9edc3c2268b19f68d57e577fda6661ba291841281128a5f",
            "dbcb5d2995e5944ca340794b8afb443c8dcff5a95dd387dd055b18ee8161d1c3fa8061861aed898a03a6f40bef169829",
            "cbc0185650ecfc3498ef3c7b59dd05b650e918b2ee7679a9bdacb477ca8b9cd963e91710802983e282e946eca922a177",
            "c234668a61434b5e5fd4ecbf9983e3e5eda078a14f94c75d001a341b4beb43ac8b9a10522b30404af73b5c849a17a9e3",
        ),
        (
            858,
            "de6dcd069dac6b6f884ed0d22028791cb624aba71227e48f93e780680eaa9e2ac6b80b8925d7ed1c193a3659ceff6065",
            "8573e09b5fef8319183217e2e90fdecb64e89014eea6eb320f3a89a1d5fb43b3d427fd817d9fa047925d1d9cf9b5fe41",
            "6ac9bb1e0478585c440541ab9da16b0f4c288b2edf4d0c133eb6c14967b9098f218e3e98e91bbb5334ebed35f7ddabe0",
            "a74474afc815f3cdd5fbfba80405932dec67e41b9a17c608127eb26b23ba17a302e3b4ae6ca193167501bf646472680c",
        ),
        (
            878,
            "7e3293c9f599ccff3ae077da193aa9de7d632539dc96e5a17b1298fc6cc4d3a6511bfa03d59df5620c7ae2f94d6415b2",
            "3916cfe0fcba390c4c9705e5fade7f7fe495128c2af6df7c8ad863fa6c5598cd3a51c3e8a6e5a5587daf886be6a623fc",
            "41bb05ac4259a00b79fce2ef13f36115060b58bd528a051e5aeb22878d822fc6a6958d274913493eee6a33600aeb264f",
            "3e87d9ec1464dadd7d3c78673417bbf22b84f1c55e435761105b3dbd96ed839a12f352754194cae55630a2639a0877ee",
        ),
        (
            906,
            "c3956e2d6d7285de4222632144f2d5038c5a7e83beb899b6234f8afc44255674cbb495f00ebc9559f4d78334bb41cbfd",
            "e57bd766ba843e9e30a908451874a50e3e9fd1e13e23830844808a105b54442a4cd50722a7ae29cdeb539ba42c1b0a94",
            "d62ec7003ed36a90c767cbf6cf306184258104b5b0d2a72fe2bdb78f90e7f0c018042398cbfd319824ddb40d724d2cce",
            "60b6a5dc308b5665408336ff16d2b4f042112556e587394c517c59290cc871d93d29cb8429e617aa8c3e904eaeafa031",
        ),
    ];
    for (height, block_hash, batch_id, state_root, receipt_id) in
        archived_orchard_aware_claims
    {
        let mut orchard_aware_claim = dummy_block_record(height);
        orchard_aware_claim.header.block_hash = block_hash.to_string();
        orchard_aware_claim.header.batch_id = batch_id.to_string();
        orchard_aware_claim.header.state_root = state_root.to_string();
        orchard_aware_claim.receipt_ids = vec![receipt_id.to_string()];
        assert!(archived_wan_devnet2_orchard_aware_bridge_claim_identity_allowed(
            &genesis,
            &orchard_aware_claim,
            true,
        ));
        assert!(!archived_wan_devnet2_orchard_aware_bridge_claim_identity_allowed(
            &genesis,
            &orchard_aware_claim,
            false,
        ));
        orchard_aware_claim.header.block_hash = "00".repeat(48);
        assert!(!archived_wan_devnet2_orchard_aware_bridge_claim_identity_allowed(
            &genesis,
            &orchard_aware_claim,
            true,
        ));
    }

    let mut last = dummy_block_record(915);
    last.header.block_hash = LAST_BLOCK_HASH.to_string();
    last.header.batch_id = LAST_BATCH_ID.to_string();
    last.header.state_root =
        "b8a0aef3f17b50c422e7cccf270c809a722587fd6af0cbff17fdcba7dd5c72edf2ba36b6ee00d20467c6a9e29d2bbe5a"
            .to_string();
    last.receipt_ids = vec![
        "dfa29877ab0dbdd616fdfc7ad38a69b474b1f621ae62fe1f40b062f15963b6a9a63853169eb231a05d21c8c69d753731"
            .to_string(),
    ];
    assert!(
        archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(&genesis, &last)
    );

    first.header.block_hash = "00".repeat(48);
    assert!(
        !archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(&genesis, &first)
    );
    assert!(
        !archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(
            &genesis,
            &dummy_block_record(359),
        )
    );
    assert!(
        !archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(
            &genesis,
            &dummy_block_record(916),
        )
    );
    let wrong_chain =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet".to_string(), 6)
            .expect("wrong chain genesis");
    assert!(
        !archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(
            &wrong_chain,
            &middle,
        )
    );
    let wrong_genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 5)
            .expect("wrong devnet-2 genesis");
    assert!(
        !archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(
            &wrong_genesis,
            &middle,
        )
    );
}

#[test]
fn wan_devnet2_disabled_live_value_route_replay_is_exactly_allowlisted() {
    const BATCH_ID: &str =
        "5bafceed094b192308fee657bbf0cb643f9d1f434a19b8efd9492177bccc21b0676147e0aeae2234a3abb2f806021ff6";
    const TX_ID: &str =
        "325a75211f6927fd23baebc9185363de27adf17c57693758c2405286cb2d275b4f5a24d12a6ee641d4f406bd91f2ab3c";
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-wan-devnet-2".to_string(), 6)
            .expect("devnet-2 genesis");
    let mut block = dummy_block_record(304);
    block.header.batch_id = BATCH_ID.to_string();
    block.receipt_ids = vec![TX_ID.to_string()];
    assert!(
        archived_wan_devnet2_disabled_live_value_route_identity_allowed(
            &genesis,
            &block,
            TX_ID,
            "primary_subscribe"
        )
    );
    assert!(
        !archived_wan_devnet2_disabled_live_value_route_identity_allowed(
            &genesis,
            &block,
            TX_ID,
            "export_debit"
        )
    );
    block.header.batch_id = "00".repeat(48);
    assert!(
        !archived_wan_devnet2_disabled_live_value_route_identity_allowed(
            &genesis,
            &block,
            TX_ID,
            "primary_subscribe"
        )
    );
}

#[cfg(unix)]
#[test]
fn private_material_reads_reject_group_readable_files() {
    use std::os::unix::fs::PermissionsExt;

    fn make_group_readable(path: &Path) {
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o644);
        fs::set_permissions(path, permissions).expect("set broad permissions");
    }

    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-private-material-permissions-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(&data_dir).expect("create test dir");

    let key_file = data_dir.join("wallet.key.json");
    let backup_file = data_dir.join("wallet.backup.json");
    wallet_keygen(WalletKeygenOptions {
        chain_id: "postfiat-local".to_string(),
        master_seed_hex:
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
                .to_string(),
        account_index: 0,
        key_file: key_file.clone(),
        backup_file: backup_file.clone(),
        overwrite: false,
    })
    .expect("wallet keygen");

    make_group_readable(&key_file);
    assert_eq!(
        read_key_file(&key_file).expect_err("broad wallet key mode must fail").kind(),
        io::ErrorKind::PermissionDenied
    );

    make_group_readable(&backup_file);
    assert_eq!(
        read_wallet_backup_file(&backup_file)
            .expect_err("broad backup mode must fail")
            .kind(),
        io::ErrorKind::PermissionDenied
    );

    let validator_key_file = data_dir.join("validator_keys.json");
    write_validator_key_file(
        &validator_key_file,
        &ValidatorKeyFile {
            validators: vec![
                create_validator_key_record("validator-0".to_string())
                    .expect("validator key record"),
            ],
        },
    )
    .expect("write validator key");
    make_group_readable(&validator_key_file);
    assert_eq!(
        read_validator_key_file(&validator_key_file)
            .expect_err("broad validator key mode must fail")
            .kind(),
        io::ErrorKind::PermissionDenied
    );

    let orchard_key_file = data_dir.join("orchard.key.json");
    write_orchard_wallet_key_file(
        &orchard_key_file,
        &OrchardWalletKeyFile {
            schema: ORCHARD_WALLET_FILE_SCHEMA.to_string(),
            kdf: ORCHARD_WALLET_DERIVATION_KDF.to_string(),
            derivation_domain: ORCHARD_WALLET_DERIVATION_DOMAIN.to_string(),
            account_index: 0,
            spending_key_hex: bytes_to_hex(&[7u8; 32]),
            address_raw_hex: orchard_default_address_from_spending_key([7u8; 32])
                .expect("orchard address"),
        },
    )
    .expect("write Orchard key");
    make_group_readable(&orchard_key_file);
    assert_eq!(
        read_orchard_wallet_key_file(&orchard_key_file)
            .expect_err("broad Orchard key mode must fail")
            .kind(),
        io::ErrorKind::PermissionDenied
    );
}

fn dummy_mempool_entry(from: &str, sequence: u64) -> MempoolEntry {
    let transfer = SignedTransfer {
        unsigned: UnsignedTransfer {
            everyday_intent: None,
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "a".repeat(96),
            protocol_version: 1,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: from.to_string(),
            to: format!("pfrecipient{sequence:030}"),
            amount: ACCOUNT_RESERVE,
            fee: 1,
            sequence,
            orchard_deposit_binding: None,
        },
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: "00".to_string(),
        signature_hex: "11".to_string(),
    };
    MempoolEntry::new(format!("tx-{from}-{sequence}"), transfer)
}

#[test]
fn mempool_limits_reject_global_and_sender_overflow() {
    let full_mempool = MempoolState {
        pending: (0..MAX_MEMPOOL_PENDING_TRANSACTIONS)
            .map(|index| dummy_mempool_entry(&format!("pfsender{index:030}"), 1))
            .collect(),
        pending_payment_v2: Vec::new(),
        pending_asset_transactions: Vec::new(),
        pending_atomic_swaps: Vec::new(),
        pending_fastlane_primary: Vec::new(),
        pending_escrow_transactions: Vec::new(),
        pending_nft_transactions: Vec::new(),
        pending_offer_transactions: Vec::new(),
    };
    enforce_mempool_state_limits(&full_mempool).expect("full mempool at limit is valid");
    assert!(enforce_mempool_admission_limits(&full_mempool, "pfnewsender").is_err());

    let mut global_overflow = full_mempool;
    global_overflow
        .pending
        .push(dummy_mempool_entry("pfglobaloverflow", 1));
    assert!(enforce_mempool_state_limits(&global_overflow).is_err());

    let sender = "pfsenderlimit000000000000000000000";
    let sender_limited_mempool = MempoolState {
        pending: (1..=MAX_MEMPOOL_PENDING_PER_SENDER as u64)
            .map(|sequence| dummy_mempool_entry(sender, sequence))
            .collect(),
        pending_payment_v2: Vec::new(),
        pending_asset_transactions: Vec::new(),
        pending_atomic_swaps: Vec::new(),
        pending_fastlane_primary: Vec::new(),
        pending_escrow_transactions: Vec::new(),
        pending_nft_transactions: Vec::new(),
        pending_offer_transactions: Vec::new(),
    };
    enforce_mempool_state_limits(&sender_limited_mempool)
        .expect("sender at pending limit is valid");
    assert!(enforce_mempool_admission_limits(&sender_limited_mempool, sender).is_err());

    let mut sender_overflow = sender_limited_mempool;
    sender_overflow.pending.push(dummy_mempool_entry(
        sender,
        MAX_MEMPOOL_PENDING_PER_SENDER as u64 + 1,
    ));
    assert!(enforce_mempool_state_limits(&sender_overflow).is_err());
}

#[test]
fn split_block_votes_reconstruct_certificate() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-split-block-vote-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init");
    let batch_file = data_dir.join("batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfrecipient000000000000000000000000000010".to_string(),
        amount: 25,
        batch_file: batch_file.clone(),
    })
    .expect("create batch");
    let proposal_file = data_dir.join("block_proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: None,
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose batch");
    assert_eq!(proposal.schema, BLOCK_PROPOSAL_FILE_SCHEMA);
    assert_eq!(proposal.block_height, 1);
    assert_eq!(proposal.view, 0);
    assert_eq!(proposal.proposer, "validator-1");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let validator_registry =
        read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))
            .expect("validator registry");
    let expected_registry_root = validator_registry_root(
        &validator_registry,
        &local_validator_ids(2).expect("validator ids"),
    )
    .expect("validator registry root");
    let vote_paths = validator_keys
        .validators
        .iter()
        .map(|record| {
            let split_key_path =
                data_dir.join(format!("{}.validator_keys.json", record.node_id));
            write_validator_key_file(
                &split_key_path,
                &ValidatorKeyFile {
                    validators: vec![record.clone()],
                },
            )
            .expect("write split validator key");
            let vote_file = data_dir.join(format!("{}.block_vote.json", record.node_id));
            let vote = create_block_vote(BlockVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path,
                validator_id: None,
                batch_file: Some(batch_file.clone()),
                proposal_file: Some(proposal_file.clone()),
                timeout_certificate_file: None,
                block_height: Some(proposal.block_height),
                vote_file: vote_file.clone(),
            })
            .expect("create proposal split block vote");
            assert_eq!(vote.vote.validator, record.node_id);
            assert_eq!(vote.view, proposal.view);
            assert!(vote.block_hash.is_none());
            assert!(vote.proposal_hash.is_some());
            assert_eq!(vote.vote.registry_root, expected_registry_root);
            assert!(vote.vote.public_key_hex.is_empty());
            vote_file
        })
        .collect::<Vec<_>>();
    let proposal_certificate_file = data_dir.join("proposal_block_certificate.json");
    let proposal_certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files: vote_paths.clone(),
        certificate_file: proposal_certificate_file.clone(),
    })
    .expect("aggregate proposal split block certificate");
    assert!(proposal_certificate.block_hash.is_none());
    assert!(proposal_certificate.proposal_hash.is_some());
    assert_eq!(proposal_certificate.view, proposal.view);
    assert_eq!(proposal_certificate.proposer, proposal.proposer);
    assert_eq!(
        proposal_certificate.certificate.registry_root,
        expected_registry_root
    );
    assert!(proposal_certificate
        .certificate
        .votes
        .legacy()
        .unwrap()
        .iter()
        .all(|vote| {
            vote.registry_root == expected_registry_root && vote.public_key_hex.is_empty()
        }));
    let prevalidated_certificate = aggregate_prevalidated_verified_block_certificate(
        BlockCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            batch_file: Some(batch_file.clone()),
            proposal_file: Some(proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_files: vote_paths.clone(),
            certificate_file: data_dir.join("prevalidated-proposal-certificate.json"),
        },
        &proposal,
        &proposal,
    )
    .expect("aggregate certificate from locally prevalidated proposal");
    assert_eq!(
        prevalidated_certificate
            .as_block_certificate_file()
            .certificate_id,
        proposal_certificate.certificate_id
    );
    let mut mismatched_prevalidated_proposal = proposal.clone();
    mismatched_prevalidated_proposal.state_root = "ff".repeat(48);
    let mismatch_error = aggregate_prevalidated_verified_block_certificate(
        BlockCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: false,
            batch_file: Some(batch_file.clone()),
            proposal_file: Some(proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(proposal.block_height),
            vote_files: vote_paths.clone(),
            certificate_file: data_dir.join("mismatched-prevalidated-certificate.json"),
        },
        &proposal,
        &mismatched_prevalidated_proposal,
    )
    .expect_err("mismatched prevalidated proposal must fail closed");
    assert!(
        mismatch_error
            .to_string()
            .contains("differs from the locally prevalidated proposal"),
        "{mismatch_error}"
    );
    let proposal_certificate_json =
        serde_json::to_string(&proposal_certificate).expect("proposal certificate json");
    assert!(!proposal_certificate_json.contains("public_key_hex"));
    assert_eq!(
        status(NodeOptions {
            data_dir: data_dir.clone()
        })
        .expect("status after proposal")
        .block_height,
        0
    );
    let missing_registry_root_file = data_dir.join("missing-root.block_certificate.json");
    let mut missing_registry_root = proposal_certificate.clone();
    missing_registry_root.certificate.registry_root.clear();
    write_block_certificate_file(&missing_registry_root_file, &missing_registry_root)
        .expect("write missing-root certificate");
    let missing_root_error = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        certificate_file: Some(missing_registry_root_file),
    })
    .expect_err("live external certificate without registry root must fail closed");
    assert!(
        missing_root_error
            .to_string()
            .contains("external block certificate registry root is required"),
        "{missing_root_error}"
    );
    assert_eq!(
        status(NodeOptions {
            data_dir: data_dir.clone()
        })
        .expect("status after missing-root rejection")
        .block_height,
        0
    );
    std::fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("remove combined validator keys");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        certificate_file: Some(proposal_certificate_file),
    })
    .expect("apply batch with external certificate");

    let block_log = blocks(BlockQueryOptions {
        data_dir: data_dir.clone(),
        from_height: None,
        limit: None,
    })
    .expect("blocks");
    let block = block_log.first().expect("committed block");
    assert_eq!(block.header.certificate.validators.len(), 2);
    assert_eq!(proposal.block_height, block.header.height);
    assert_eq!(proposal.view, block.header.view);
    assert_eq!(proposal.parent_hash, block.header.parent_hash);
    assert_eq!(proposal.proposer, block.header.proposer);
    assert_eq!(proposal.batch_kind, block.header.batch_kind);
    assert_eq!(proposal.batch_id, block.header.batch_id);
    assert_eq!(proposal.state_root, block.header.state_root);
    assert_eq!(proposal.receipt_count, block.header.receipt_count);
    assert_eq!(proposal.receipt_ids, block.receipt_ids);
    assert_eq!(
        proposal_certificate.certificate_id,
        block.header.certificate_id
    );
    assert_eq!(proposal_certificate.certificate, block.header.certificate);
    let store = NodeStore::new(&data_dir);
    let blocks_before_proposer_tamper = store.read_blocks().expect("blocks before tamper");
    let mut blocks_with_proposer_tamper = blocks_before_proposer_tamper.clone();
    blocks_with_proposer_tamper.blocks[0].header.proposer = "validator-0".to_string();
    store
        .write_blocks(&blocks_with_proposer_tamper)
        .expect("write proposer tamper");
    let proposer_error = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect_err("tampered block proposer should fail verification");
    assert!(
        proposer_error.to_string().contains("proposer mismatch"),
        "{proposer_error}"
    );
    store
        .write_blocks(&blocks_before_proposer_tamper)
        .expect("restore proposer tamper");
    let committed_vote_paths = validator_keys
        .validators
        .iter()
        .map(|record| {
            let split_key_path =
                data_dir.join(format!("{}.validator_keys.json", record.node_id));
            let vote_file =
                data_dir.join(format!("{}.committed_block_vote.json", record.node_id));
            let vote = create_block_vote(BlockVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path,
                validator_id: None,
                batch_file: None,
                proposal_file: None,
                timeout_certificate_file: None,
                block_height: Some(block.header.height),
                vote_file: vote_file.clone(),
            })
            .expect("create committed split block vote");
            assert_eq!(vote.vote.validator, record.node_id);
            assert_eq!(
                vote.block_hash.as_deref(),
                Some(block.header.block_hash.as_str())
            );
            assert!(vote.proposal_hash.is_none());
            assert_eq!(vote.vote.registry_root, expected_registry_root);
            assert!(vote.vote.public_key_hex.is_empty());
            vote_file
        })
        .collect::<Vec<_>>();

    let certificate_file = data_dir.join("block_certificate.json");
    let certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: None,
        proposal_file: None,
        timeout_certificate_file: None,
        block_height: Some(block.header.height),
        vote_files: committed_vote_paths.clone(),
        certificate_file,
    })
    .expect("aggregate split block certificate");
    assert_eq!(certificate.certificate_id, block.header.certificate_id);
    assert_eq!(certificate.certificate, block.header.certificate);

    let duplicate_error = aggregate_block_certificate(BlockCertificateOptions {
        data_dir,
        verify_block_log: true,
        batch_file: None,
        proposal_file: None,
        timeout_certificate_file: None,
        block_height: Some(block.header.height),
        vote_files: vec![
            committed_vote_paths[0].clone(),
            committed_vote_paths[0].clone(),
        ],
        certificate_file: std::env::temp_dir().join("duplicate-block-certificate.json"),
    })
    .expect_err("duplicate split vote must fail");
    assert!(
        duplicate_error.to_string().contains("duplicate block vote"),
        "{duplicate_error}"
    );
}

#[test]
fn signed_block_proposals_verify_before_votes() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-signed-block-proposal-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init signed proposal test");
    let batch_file = data_dir.join("signed-proposal-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfsignedproposal0000000000000000000000".to_string(),
        amount: 37,
        batch_file: batch_file.clone(),
    })
    .expect("create signed proposal batch");

    let wrong_signer_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: data_dir.join("wrong-signer.block_proposal.json"),
        view: None,
        timeout_certificate_file: None,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-0".to_string()),
    })
    .expect_err("wrong proposer signer must fail");
    assert!(
        wrong_signer_error
            .to_string()
            .contains("does not match proposer"),
        "{wrong_signer_error}"
    );

    let proposal_file = data_dir.join("signed.block_proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: None,
    })
    .expect("propose signed batch with inferred proposer key");
    let signature = proposal.signature.as_ref().expect("proposal signature");
    assert_eq!(signature.signer, proposal.proposer);
    assert_eq!(signature.algorithm_id, ML_DSA_65_ALGORITHM);

    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let validator_0_key = split_key_paths
        .iter()
        .find_map(|(node_id, path)| (node_id == "validator-0").then_some(path.clone()))
        .expect("validator-0 split key");
    let vote_file = data_dir.join("signed-proposal.validator-0.block_vote.json");
    create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key.clone(),
        validator_id: None,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_file,
    })
    .expect("vote for signed proposal");

    let mut tampered = proposal;
    tampered.signature.as_mut().expect("signature").signer = "validator-0".to_string();
    let tampered_proposal_file = data_dir.join("tampered-signed.block_proposal.json");
    write_block_proposal_file(&tampered_proposal_file, &tampered)
        .expect("write tampered signed proposal");
    let tampered_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key,
        validator_id: None,
        batch_file: Some(batch_file),
        proposal_file: Some(tampered_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(tampered.block_height),
        vote_file: data_dir.join("tampered-signed-proposal.block_vote.json"),
    })
    .expect_err("tampered proposal signature must reject votes");
    assert!(
        tampered_error
            .to_string()
            .contains("signature signer does not match proposer"),
        "{tampered_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup signed proposal data");
}

#[test]
fn verified_prepare_vote_reuse_rejects_missing_stale_and_tampered_votes() {
    let data_dir = unique_test_dir("postfiat-verified-prepare-vote-reuse");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init verified prepare vote reuse test");

    let first_batch_file = data_dir.join("first.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfpreparevoteexact000000000000000000000".to_string(),
        amount: 25,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first batch");
    let first_proposal_file = data_dir.join("first.proposal.json");
    let first_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: None,
        batch_file: first_batch_file.clone(),
        proposal_file: first_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create first proposal");

    let missing_vote_file = data_dir.join("missing.block_vote.json");
    let missing_error =
        read_block_vote_for_verified_proposal(&data_dir, &first_proposal, &missing_vote_file)
            .expect_err("missing durable prepare vote must fail");
    assert_eq!(missing_error.kind(), io::ErrorKind::NotFound);

    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let validator_0_key = split_key_paths
        .iter()
        .find_map(|(node_id, path)| (node_id == "validator-0").then_some(path.clone()))
        .expect("validator-0 split key");
    let vote_file = data_dir.join("validator-0.block_vote.json");
    let vote = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key,
        validator_id: Some("validator-0".to_string()),
        batch_file: Some(first_batch_file),
        proposal_file: Some(first_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(first_proposal.block_height),
        vote_file: vote_file.clone(),
    })
    .expect("create durable prepare vote");
    assert_eq!(
        read_block_vote_for_verified_proposal(&data_dir, &first_proposal, &vote_file)
            .expect("exact proposal-bound prepare vote"),
        vote
    );

    let second_batch_file = data_dir.join("second.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfpreparevotestale000000000000000000000".to_string(),
        amount: 26,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second batch");
    let second_proposal_file = data_dir.join("second.proposal.json");
    let second_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: None,
        batch_file: second_batch_file,
        proposal_file: second_proposal_file,
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create second proposal");
    let stale_error =
        read_block_vote_for_verified_proposal(&data_dir, &second_proposal, &vote_file)
            .expect_err("prepare vote for a different proposal must fail");
    assert!(
        stale_error.to_string().contains("mismatch"),
        "{stale_error}"
    );

    let mut tampered_vote = vote;
    let replacement = if tampered_vote.vote.signature_hex.starts_with('0') {
        "1"
    } else {
        "0"
    };
    tampered_vote.vote.signature_hex.replace_range(0..1, replacement);
    write_block_vote_file(&vote_file, &tampered_vote).expect("write tampered prepare vote");
    let tampered_error =
        read_block_vote_for_verified_proposal(&data_dir, &first_proposal, &vote_file)
            .expect_err("tampered prepare vote signature must fail");
    assert!(
        tampered_error.to_string().contains("signature"),
        "{tampered_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup verified prepare vote reuse data");
}

#[test]
fn block_proposer_reports_deterministic_local_status() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-block-proposer-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-1".to_string(),
        validator_count: 4,
    })
    .expect("init block proposer test");

    let height_1 = block_proposer(BlockProposerOptions {
        data_dir: data_dir.clone(),
        block_height: 1,
        view: 0,
    })
    .expect("height 1 proposer");
    assert_eq!(height_1.proposer, "validator-1");
    assert!(height_1.local_is_proposer);

    let height_2_view_1 = block_proposer(BlockProposerOptions {
        data_dir: data_dir.clone(),
        block_height: 2,
        view: 1,
    })
    .expect("height 2 view 1 proposer");
    assert_eq!(height_2_view_1.proposer, "validator-3");
    assert!(!height_2_view_1.local_is_proposer);

    let zero_height_error = block_proposer(BlockProposerOptions {
        data_dir: data_dir.clone(),
        block_height: 0,
        view: 0,
    })
    .expect_err("zero height rejected");
    assert!(
        zero_height_error.to_string().contains("must be positive"),
        "{zero_height_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup block proposer data");
}

#[test]
fn chains_of_more_than_ten_validators_start_in_one_validator_order() {
    let root = std::env::temp_dir().join(format!(
        "postfiat-more-than-ten-validators-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let counts = [6_u32, 11, 12, 16, 25];
    let mut failures = Vec::new();
    for count in counts {
        if let Err(error) = init(InitOptions {
            data_dir: root.join(format!("legacy-{count}")),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: count,
        }) {
            failures.push(format!("init --validators {count}: {error}"));
        }
        if let Err(error) = init_consensus_v2(InitConsensusV2Options {
            data_dir: root.join(format!("v2-{count}")),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: count,
            activation_height: 2,
            storage_activation_height: None,
        }) {
            failures.push(format!("init-consensus-v2 --validators {count}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");

    for count in counts {
        let mut text_order = (0..count)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        text_order.sort();
        let legacy_dir = root.join(format!("legacy-{count}"));
        let data_dir = root.join(format!("v2-{count}"));
        for dir in [&legacy_dir, &data_dir] {
            let active = active_validator_ids_for_node(NodeOptions {
                data_dir: dir.clone(),
            })
            .expect("active validators");
            assert_eq!(active, text_order, "{count} validators");
            let registry = read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_FILE))
                .expect("registry");
            let registered = registry
                .validators
                .iter()
                .map(|record| record.node_id.clone())
                .collect::<Vec<_>>();
            assert_eq!(registered, text_order, "{count} registry");
        }
        // Proposers take turns over the text-ordered set: every validator once per N heights.
        let proposers = (1..=u64::from(count))
            .map(|height| {
                block_proposer(BlockProposerOptions {
                    data_dir: data_dir.clone(),
                    block_height: height,
                    view: 0,
                })
                .expect("proposer")
                .proposer
            })
            .collect::<Vec<_>>();
        let mut expected = text_order[1..].to_vec();
        expected.push(text_order[0].clone());
        assert_eq!(proposers, expected, "{count} proposers");

        let topology = write_consensus_v2_topology(TopologyConsensusV2Options {
            chain_id: "postfiat-local".to_string(),
            validators: count,
            base_port: 40_000,
            rpc_base_port: Some(41_000),
            hosts: None,
            output_file: root.join(format!("topology-{count}.json")),
            activation_height: 2,
            storage_activation_height: None,
        })
        .expect("topology");
        let peers = topology
            .peers
            .iter()
            .map(|peer| peer.node_id.clone())
            .collect::<Vec<_>>();
        assert_eq!(peers, text_order, "{count} topology");
        let last = topology
            .peer(&format!("validator-{}", count - 1))
            .expect("last validator");
        assert_eq!(last.p2p_port, 40_000 + 2 * (count as u16 - 1));
        assert_eq!(last.rpc_port, last.p2p_port + 1);

        let snapshot_dir = root.join(format!("snapshot-{count}"));
        export_snapshot(SnapshotExportOptions {
            data_dir: data_dir.clone(),
            snapshot_dir: snapshot_dir.clone(),
        })
        .expect("snapshot export");
        let last_id = format!("validator-{}", count - 1);
        let imported_dir = root.join(format!("imported-{count}"));
        import_snapshot(SnapshotImportOptions {
            data_dir: imported_dir.clone(),
            snapshot_dir,
            node_id: Some(last_id.clone()),
        })
        .unwrap_or_else(|error| panic!("snapshot-import {last_id}: {error}"));
        let imported = status(NodeOptions {
            data_dir: imported_dir.clone(),
        })
        .expect("imported status");
        assert_eq!(imported.node_id, last_id);
        assert!(verify_state(NodeOptions { data_dir: imported_dir })
            .expect("verify imported state")
            .verified);
    }
    std::fs::remove_dir_all(root).expect("cleanup more-than-ten validator data");
}

pub(super) fn write_split_validator_key_files(
    data_dir: &Path,
    validator_keys: &ValidatorKeyFile,
) -> Vec<(String, PathBuf)> {
    validator_keys
        .validators
        .iter()
        .map(|record| {
            let split_key_path =
                data_dir.join(format!("{}.validator_keys.json", record.node_id));
            write_validator_key_file(
                &split_key_path,
                &ValidatorKeyFile {
                    validators: vec![record.clone()],
                },
            )
            .expect("write split validator key");
            (record.node_id.clone(), split_key_path)
        })
        .collect()
}

pub(super) fn copy_test_dir_recursive(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create cloned test dir");
    for entry in fs::read_dir(from).expect("read source test dir") {
        let entry = entry.expect("read source test entry");
        let source_path = entry.path();
        let target_path = to.join(entry.file_name());
        if entry.file_type().expect("source entry type").is_dir() {
            copy_test_dir_recursive(&source_path, &target_path);
        } else {
            fs::copy(&source_path, &target_path).expect("copy test file");
        }
    }
}

#[test]
fn timeout_votes_reconstruct_hotstuff_timeout_certificate() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-timeout-certificate-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init timeout certificate test");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let validator_registry =
        read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))
            .expect("validator registry");
    let expected_registry_root = validator_registry_root(
        &validator_registry,
        &local_validator_ids(4).expect("validator ids"),
    )
    .expect("validator registry root");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let vote_paths = split_key_paths
        .iter()
        .take(3)
        .map(|(node_id, split_key_path)| {
            let vote_file = data_dir.join(format!("timeout.{node_id}.json"));
            let vote = create_block_timeout_vote(BlockTimeoutVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path.clone(),
                validator_id: None,
                block_height: 1,
                view: 2,
                high_qc_id: "qc-shared".to_string(),
                vote_file: vote_file.clone(),
            })
            .expect("create timeout vote");
            assert_eq!(&vote.vote.validator, node_id);
            assert_eq!(vote.block_height, 1);
            assert_eq!(vote.view, 2);
            assert_eq!(vote.vote.registry_root, expected_registry_root);
            assert!(vote.vote.public_key_hex.is_empty());
            vote_file
        })
        .collect::<Vec<_>>();

    let certificate_file = data_dir.join("timeout-certificate.json");
    let certificate = aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        block_height: 1,
        view: 2,
        vote_files: vote_paths.clone(),
        certificate_file: certificate_file.clone(),
    })
    .expect("aggregate timeout certificate");
    assert_eq!(certificate.schema, BLOCK_TIMEOUT_CERTIFICATE_FILE_SCHEMA);
    assert_eq!(certificate.block_height, 1);
    assert_eq!(certificate.view, 2);
    assert_eq!(certificate.certificate.validators.len(), 4);
    assert_eq!(certificate.certificate.quorum, 3);
    assert_eq!(certificate.certificate.votes.len(), 3);
    assert_eq!(certificate.certificate.high_qc_id, "qc-shared");
    assert_eq!(
        certificate.certificate.registry_root,
        expected_registry_root
    );
    assert!(certificate.certificate.votes.iter().all(|vote| {
        vote.registry_root == expected_registry_root && vote.public_key_hex.is_empty()
    }));
    let timeout_certificate_json =
        serde_json::to_string(&certificate).expect("timeout certificate json");
    assert!(!timeout_certificate_json.contains("public_key_hex"));
    assert!(!certificate.hotstuff_certificate_id.is_empty());
    assert!(!certificate.certificate_id.is_empty());
    let verified =
        verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            certificate_file: certificate_file.clone(),
        })
        .expect("verify timeout certificate file");
    assert_eq!(verified, certificate);

    let mut tampered_high_qc = certificate.clone();
    tampered_high_qc.certificate.high_qc_id = "qc-other".to_string();
    let tampered_file = data_dir.join("tampered-timeout-certificate.json");
    write_block_timeout_certificate_file(&tampered_file, &tampered_high_qc)
        .expect("write tampered timeout certificate");
    let tampered_error =
        verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            certificate_file: tampered_file,
        })
        .expect_err("tampered timeout certificate must fail verification");
    assert!(
        tampered_error.to_string().contains("high_qc mismatch"),
        "{tampered_error}"
    );

    let duplicate_error = aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        block_height: 1,
        view: 2,
        vote_files: vec![
            vote_paths[0].clone(),
            vote_paths[0].clone(),
            vote_paths[1].clone(),
            vote_paths[2].clone(),
        ],
        certificate_file: data_dir.join("duplicate-timeout-certificate.json"),
    })
    .expect_err("duplicate timeout vote must fail");
    assert!(
        duplicate_error
            .to_string()
            .contains("duplicate block timeout vote"),
        "{duplicate_error}"
    );

    let wrong_view_error =
        aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            block_height: 1,
            view: 1,
            vote_files: vote_paths,
            certificate_file: data_dir.join("wrong-view-timeout-certificate.json"),
        })
        .expect_err("wrong timeout view must fail");
    assert!(
        wrong_view_error
            .to_string()
            .contains("block timeout vote view 2 does not match view 1"),
        "{wrong_view_error}"
    );
    std::fs::remove_dir_all(data_dir).expect("cleanup timeout certificate data");
}

#[test]
fn certify_batch_round_uses_split_keys_without_combined_file() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-certify-batch-round-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init certify batch round test");
    let batch_file = data_dir.join("transparent-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfcertifybatchround00000000000000000000".to_string(),
        amount: 31,
        batch_file: batch_file.clone(),
    })
    .expect("create transparent batch");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    write_split_validator_key_files(&data_dir, &validator_keys);
    std::fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("remove combined validator keys");

    let proposal_file = data_dir.join("round.block_proposal.json");
    let vote_dir = data_dir.join("round-votes");
    let certificate_file = data_dir.join("round.block_certificate.json");
    let report = certify_batch_round(BatchCertificateRoundOptions {
        data_dir: data_dir.clone(),
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        validator_key_dir: data_dir.clone(),
        vote_dir: vote_dir.clone(),
        proposal_file: proposal_file.clone(),
        certificate_file: certificate_file.clone(),
        block_height: Some(1),
        view: None,
        timeout_certificate_file: None,
        skip_block_log_verify: false,
    })
    .expect("certify transparent batch from split keys");
    assert_eq!(report.schema, "postfiat.batch_certificate_round.v1");
    assert!(report.round_ok);
    assert_eq!(report.vote_count, 2);
    assert_eq!(
        report.validators,
        vec!["validator-0".to_string(), "validator-1".to_string()]
    );
    assert_eq!(report.vote_files.len(), 2);
    assert!(proposal_file.exists());
    assert!(certificate_file.exists());
    assert!(vote_dir.join("validator-0.block_vote.json").exists());
    let signed_proposal =
        read_block_proposal_file(&proposal_file, false).expect("read signed certified proposal");
    assert_eq!(
        signed_proposal
            .signature
            .as_ref()
            .expect("certified proposal signature")
            .signer,
        signed_proposal.proposer
    );
    let report_json = serde_json::to_string(&report).expect("serialize report");
    assert!(!report_json.contains("private_key_hex"));
    assert!(!report_json.contains("public_key_hex"));

    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: Some(certificate_file),
    })
    .expect("apply certified batch");
    let block_log = blocks(BlockQueryOptions {
        data_dir: data_dir.clone(),
        from_height: None,
        limit: None,
    })
    .expect("blocks after certified round");
    let block = block_log.first().expect("committed block");
    assert_eq!(block.header.certificate_id, report.certificate_id);
    assert_eq!(block.header.certificate.votes.len(), 2);

    std::fs::remove_dir_all(data_dir).expect("cleanup certify batch round data");
}

#[test]
fn proposal_certificate_accepts_three_of_four_bft_quorum() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-three-of-four-block-certificate-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init three-of-four certificate test");
    let batch_file = data_dir.join("transparent-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfthreeoffourquorum00000000000000000000".to_string(),
        amount: 41,
        batch_file: batch_file.clone(),
    })
    .expect("create transparent batch");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let timeout_vote_paths = split_key_paths
        .iter()
        .take(3)
        .map(|(node_id, split_key_path)| {
            let vote_file = data_dir.join(format!("quorum.{node_id}.block_timeout_vote.json"));
            let vote = create_block_timeout_vote(BlockTimeoutVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path.clone(),
                validator_id: None,
                block_height: 1,
                view: 1,
                high_qc_id: "qc-shared".to_string(),
                vote_file: vote_file.clone(),
            })
            .expect("create quorum timeout vote");
            assert_eq!(&vote.vote.validator, node_id);
            assert_eq!(vote.block_height, 1);
            assert_eq!(vote.view, 1);
            vote_file
        })
        .collect::<Vec<_>>();
    let timeout_certificate_file = data_dir.join("quorum.block_timeout_certificate.json");
    let timeout_certificate =
        aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            block_height: 1,
            view: 1,
            vote_files: timeout_vote_paths,
            certificate_file: timeout_certificate_file.clone(),
        })
        .expect("aggregate quorum timeout certificate");
    assert_eq!(timeout_certificate.block_height, 1);
    assert_eq!(timeout_certificate.view, 1);
    assert_eq!(timeout_certificate.certificate.quorum, 3);
    let missing_timeout_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: data_dir.join("missing-timeout.block_proposal.json"),
        view: Some(2),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect_err("nonzero-view proposal must fail closed");
    assert!(
        missing_timeout_error
            .to_string()
            .contains("nonzero-view block proposals require activated consensus v2"),
        "{missing_timeout_error}"
    );
    let unsupported_timeout_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: data_dir.join("unsupported-timeout.block_proposal.json"),
        view: Some(2),
        timeout_certificate_file: Some(timeout_certificate_file.clone()),
        key_file: None,
        validator_id: None,
    })
    .expect_err("timeout certificate must not enable unsupported view changes");
    assert!(
        unsupported_timeout_error
            .to_string()
            .contains("nonzero-view block proposals require activated consensus v2"),
        "{unsupported_timeout_error}"
    );
    let view_zero_timeout_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: data_dir.join("view-zero-timeout.block_proposal.json"),
        view: None,
        timeout_certificate_file: Some(timeout_certificate_file.clone()),
        key_file: None,
        validator_id: None,
    })
    .expect_err("view-zero proposal must reject timeout certificate");
    assert!(
        view_zero_timeout_error
            .to_string()
            .contains("view 0 proposal must not include timeout certificate evidence"),
        "{view_zero_timeout_error}"
    );
    let proposal_file = data_dir.join("quorum.block_proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose quorum batch");
    assert_eq!(proposal.block_height, 1);
    assert_eq!(proposal.view, 0);
    assert_eq!(proposal.proposer, "validator-1");

    std::fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("remove combined validator keys");
    let vote_paths = split_key_paths
        .iter()
        .take(3)
        .map(|(node_id, split_key_path)| {
            let vote_file = data_dir.join(format!("quorum.{node_id}.block_vote.json"));
            let vote = create_block_vote(BlockVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path.clone(),
                validator_id: None,
                batch_file: Some(batch_file.clone()),
                proposal_file: Some(proposal_file.clone()),
                timeout_certificate_file: None,
                block_height: Some(proposal.block_height),
                vote_file: vote_file.clone(),
            })
            .expect("create quorum proposal vote");
            assert_eq!(&vote.vote.validator, node_id);
            assert_eq!(vote.view, proposal.view);
            assert!(vote.block_hash.is_none());
            assert!(vote.proposal_hash.is_some());
            vote_file
        })
        .collect::<Vec<_>>();

    let certificate_file = data_dir.join("quorum.block_certificate.json");
    let certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files: vote_paths,
        certificate_file: certificate_file.clone(),
    })
    .expect("aggregate three-of-four block certificate");
    assert_eq!(certificate.certificate.validators.len(), 4);
    assert_eq!(certificate.certificate.quorum, 3);
    assert_eq!(certificate.certificate.votes.len(), 3);

    let mut noncanonical_certificate = certificate.clone();
    noncanonical_certificate
        .certificate
        .votes
        .legacy_mut()
        .unwrap()
        .swap(0, 1);
    let noncanonical_certificate_file = data_dir.join("noncanonical.block_certificate.json");
    write_block_certificate_file(&noncanonical_certificate_file, &noncanonical_certificate)
        .expect("write noncanonical block certificate");
    let noncanonical_error = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        certificate_file: Some(noncanonical_certificate_file),
    })
    .expect_err("noncanonical vote order must fail");
    assert!(
        noncanonical_error
            .to_string()
            .contains("vote validator order mismatch"),
        "{noncanonical_error}"
    );

    let mut tampered_proposal_hash = certificate.clone();
    tampered_proposal_hash.proposal_hash = Some("tampered-proposal-hash".to_string());
    let tampered_proposal_hash_file =
        data_dir.join("tampered-proposal-hash.block_certificate.json");
    write_block_certificate_file(&tampered_proposal_hash_file, &tampered_proposal_hash)
        .expect("write proposal-hash tampered block certificate");
    let tampered_hash_error = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: batch_file.clone(),
        certificate_file: Some(tampered_proposal_hash_file),
    })
    .expect_err("tampered proposal hash must fail");
    assert!(
        tampered_hash_error
            .to_string()
            .contains("proposal hash mismatch"),
        "{tampered_hash_error}"
    );

    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: Some(certificate_file),
    })
    .expect("apply batch with three-of-four certificate");

    let block_log = blocks(BlockQueryOptions {
        data_dir: data_dir.clone(),
        from_height: None,
        limit: None,
    })
    .expect("blocks");
    let block = block_log.first().expect("committed block");
    assert_eq!(block.header.certificate.validators.len(), 4);
    assert_eq!(block.header.certificate.quorum, 3);
    assert_eq!(block.header.certificate.votes.len(), 3);
    assert_eq!(block.header.certificate, certificate.certificate);

    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify three-of-four certificate block");
    std::fs::remove_dir_all(data_dir).expect("cleanup three-of-four certificate data");
}

#[test]
fn block_vote_equivocation_evidence_detects_conflicting_signed_votes() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-block-vote-equivocation-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 6,
    })
    .expect("init block vote equivocation test");
    let first_batch_file = data_dir.join("first-transparent-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfequivocationfirst0000000000000000000".to_string(),
        amount: 43,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first transparent batch");
    let second_batch_file = data_dir.join("second-transparent-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfequivocationsecond000000000000000000".to_string(),
        amount: 44,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second transparent batch");
    let first_proposal_file = data_dir.join("first.block_proposal.json");
    let first_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: first_batch_file.clone(),
        proposal_file: first_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose first batch");
    let second_proposal_file = data_dir.join("second.block_proposal.json");
    let second_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: second_batch_file.clone(),
        proposal_file: second_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose second batch");
    assert_eq!(first_proposal.block_height, second_proposal.block_height);
    assert_eq!(first_proposal.view, second_proposal.view);
    assert_ne!(first_proposal.batch_id, second_proposal.batch_id);

    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let validator_0_key = split_key_paths
        .iter()
        .find_map(|(node_id, path)| (node_id == "validator-0").then_some(path.clone()))
        .expect("validator-0 split key");
    let isolated_data_dir = unique_test_dir("postfiat-block-vote-equivocation-isolated");
    copy_test_dir_recursive(&data_dir, &isolated_data_dir);
    let first_vote_file = data_dir.join("first.validator-0.block_vote.json");
    let first_vote = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key.clone(),
        validator_id: None,
        batch_file: Some(first_batch_file.clone()),
        proposal_file: Some(first_proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(first_proposal.block_height),
        vote_file: first_vote_file.clone(),
    })
    .expect("create first proposal vote");
    let second_vote_file = data_dir.join("second.validator-0.block_vote.json");
    let same_node_conflict = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key,
        validator_id: None,
        batch_file: Some(second_batch_file.clone()),
        proposal_file: Some(second_proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(second_proposal.block_height),
        vote_file: second_vote_file.clone(),
    })
    .expect_err("same node must not sign a conflicting proposal vote");
    assert!(
        same_node_conflict
            .to_string()
            .contains("conflicting block proposal vote already recorded"),
        "{same_node_conflict}"
    );
    let isolated_validator_0_key =
        isolated_data_dir.join("validator-0.validator_keys.json");
    let second_vote = create_block_vote(BlockVoteOptions {
        data_dir: isolated_data_dir.clone(),
        verify_block_log: true,
        key_file: isolated_validator_0_key,
        validator_id: None,
        batch_file: Some(isolated_data_dir.join("second-transparent-batch.json")),
        proposal_file: Some(isolated_data_dir.join("second.block_proposal.json")),
        timeout_certificate_file: None,
        block_height: Some(second_proposal.block_height),
        vote_file: second_vote_file.clone(),
    })
    .expect("create isolated conflicting proposal vote for evidence verification");
    assert_eq!(first_vote.vote.validator, second_vote.vote.validator);
    assert_ne!(first_vote.vote.vote_id, second_vote.vote.vote_id);

    let evidence_file = data_dir.join("validator-0.block_equivocation_evidence.json");
    let evidence = detect_block_vote_equivocation(BlockVoteEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: second_proposal_file.clone(),
        first_vote_file: first_vote_file.clone(),
        second_vote_file: second_vote_file.clone(),
        evidence_file: evidence_file.clone(),
    })
    .expect("detect signed block vote equivocation");
    assert_eq!(evidence.schema, BLOCK_EQUIVOCATION_EVIDENCE_FILE_SCHEMA);
    assert_eq!(evidence.kind, "block_vote");
    assert_eq!(evidence.block_height, 1);
    assert_eq!(evidence.view, 0);
    assert_eq!(evidence.validator, "validator-0");
    assert_eq!(evidence.first_evidence_kind, "block_vote");
    assert_eq!(evidence.second_evidence_kind, "block_vote");
    assert_ne!(evidence.first_evidence_id, evidence.second_evidence_id);
    assert_eq!(evidence.first_target_kind, "proposal");
    assert_eq!(evidence.second_target_kind, "proposal");
    assert_ne!(evidence.first_target_hash, evidence.second_target_hash);
    assert_eq!(
        read_block_equivocation_evidence_file(&evidence_file)
            .expect("read equivocation evidence"),
        evidence
    );
    let verified = verify_block_vote_equivocation(BlockVoteEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: second_proposal_file.clone(),
        first_vote_file: first_vote_file.clone(),
        second_vote_file: second_vote_file.clone(),
        evidence_file: evidence_file.clone(),
    })
    .expect("verify block vote equivocation evidence");
    assert_eq!(verified, evidence);

    // A signed vote for a different target cannot count toward this certificate.
    let honest = &split_key_paths[1..];
    let (_, certificate_file, certificate) = aggregate_proposal_certificate_from_split_keys(
        &data_dir,
        honest,
        BATCH_KIND_TRANSPARENT,
        &first_batch_file,
        "honest",
    );
    let mut mixed: Vec<_> = honest[..3]
        .iter()
        .map(|(id, _)| data_dir.join(format!("honest.{id}.block_vote.json")))
        .collect();
    mixed.extend([first_vote_file.clone(), second_vote_file]);
    let refused = data_dir.join("mixed.json");
    let error = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: Some(first_batch_file.clone()),
        proposal_file: Some(first_proposal_file.clone()),
        timeout_certificate_file: None,
        block_height: Some(1),
        vote_files: mixed,
        certificate_file: refused.clone(),
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "block vote proposal hash mismatch");
    assert!(!refused.exists());
    assert_eq!(certificate.certificate.quorum, 5);
    assert_eq!(certificate.certificate.votes.len(), 5);
    assert!(certificate
        .certificate
        .votes
        .legacy()
        .unwrap()
        .iter()
        .all(|v| v.validator != evidence.validator));
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: Some(certificate_file),
    })
    .unwrap();
    let committed = blocks(BlockQueryOptions {
        data_dir: data_dir.clone(),
        from_height: None,
        limit: None,
    })
    .unwrap();
    assert_eq!(committed.len(), 1);
    assert_eq!(committed[0].header.batch_id, first_proposal.batch_id);
    assert_eq!(committed[0].header.certificate, certificate.certificate);

    let nonconflicting_error = detect_block_vote_equivocation(BlockVoteEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: first_proposal_file,
        first_vote_file: first_vote_file.clone(),
        second_vote_file: first_vote_file,
        evidence_file: data_dir.join("nonconflicting.block_equivocation_evidence.json"),
    })
    .expect_err("same proposal target is not equivocation");
    assert!(
        nonconflicting_error
            .to_string()
            .contains("conflicting proposal targets"),
        "{nonconflicting_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup block vote equivocation data");
    std::fs::remove_dir_all(isolated_data_dir)
        .expect("cleanup isolated block vote equivocation data");
}

#[test]
fn cross_view_vote_and_legacy_lock_migration_fail_closed() {
    let data_dir = unique_test_dir("postfiat-cross-view-vote-lock-exploit");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init cross-view exploit test");

    let first_batch_file = data_dir.join("first-cross-view-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfcrossviewfirst000000000000000000000".to_string(),
        amount: 45,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first cross-view batch");
    let second_batch_file = data_dir.join("second-cross-view-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfcrossviewsecond00000000000000000000".to_string(),
        amount: 46,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second cross-view batch");

    let first_proposal_file = data_dir.join("first-cross-view.block_proposal.json");
    let first_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: first_batch_file.clone(),
        proposal_file: first_proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose first cross-view batch");

    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let validator_0_key = split_key_paths
        .iter()
        .find_map(|(node_id, path)| (node_id == "validator-0").then_some(path.clone()))
        .expect("validator-0 split key");
    let first_vote = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key.clone(),
        validator_id: None,
        batch_file: Some(first_batch_file),
        proposal_file: Some(first_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(first_proposal.block_height),
        vote_file: data_dir.join("first-cross-view.validator-0.block_vote.json"),
    })
    .expect("first proposal vote");

    let timeout_vote_files = split_key_paths
        .iter()
        .take(3)
        .map(|(node_id, key_path)| {
            let vote_file = data_dir.join(format!("cross-view.{node_id}.timeout_vote.json"));
            create_block_timeout_vote(BlockTimeoutVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: key_path.clone(),
                validator_id: None,
                block_height: first_proposal.block_height,
                view: 1,
                high_qc_id: "fabricated-unresolved-qc".to_string(),
                vote_file: vote_file.clone(),
            })
            .expect("create timeout vote with unresolved high QC");
            vote_file
        })
        .collect::<Vec<_>>();
    let timeout_certificate_file = data_dir.join("cross-view.timeout_certificate.json");
    aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        block_height: first_proposal.block_height,
        view: 1,
        vote_files: timeout_vote_files,
        certificate_file: timeout_certificate_file.clone(),
    })
    .expect("aggregate timeout certificate with unresolved high QC");

    let disabled_proposal_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: second_batch_file.clone(),
        proposal_file: data_dir.join("disabled-cross-view.block_proposal.json"),
        view: Some(2),
        timeout_certificate_file: Some(timeout_certificate_file.clone()),
        key_file: None,
        validator_id: None,
    })
    .expect_err("unresolved high-QC evidence must not authorize a nonzero-view proposal");
    assert!(
        disabled_proposal_error
            .to_string()
            .contains("nonzero-view block proposals require activated consensus v2"),
        "{disabled_proposal_error}"
    );

    let lock_dir = data_dir.join("block_proposal_vote_locks");
    let current_lock_path = fs::read_dir(&lock_dir)
        .expect("read current vote-lock directory")
        .map(|entry| entry.expect("read vote-lock entry").path())
        .find(|path| path.extension().and_then(|value| value.to_str()) == Some("json"))
        .expect("current height-wide vote lock");
    let mut legacy_lock: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&current_lock_path).expect("read current vote lock"),
    )
    .expect("parse current vote lock");
    legacy_lock["schema"] = serde_json::Value::String(
        "postfiat.block_proposal_vote_lock.v1".to_string(),
    );
    let legacy_lock_path = lock_dir.join("1.0.legacy-v1.json");
    fs::write(
        &legacy_lock_path,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&legacy_lock).expect("serialize legacy vote lock")
        ),
    )
    .expect("write legacy vote lock");
    fs::remove_file(current_lock_path).expect("remove v2 lock to exercise migration scan");
    fs::remove_file(lock_dir.join(".vote_lock_index_state.v1"))
        .expect("remove current index marker to model a pre-index legacy checkout");

    let second_proposal_file = data_dir.join("second-view-zero.block_proposal.json");
    let second_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: second_batch_file.clone(),
        proposal_file: second_proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("build conflicting view-zero proposal for legacy-lock migration test");
    assert_eq!(first_proposal.block_height, second_proposal.block_height);
    assert_ne!(first_proposal.batch_id, second_proposal.batch_id);

    let legacy_lock_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: validator_0_key,
        validator_id: None,
        batch_file: Some(second_batch_file),
        proposal_file: Some(second_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(second_proposal.block_height),
        vote_file: data_dir.join("second-cross-view.validator-0.block_vote.json"),
    })
    .expect_err("legacy view-scoped vote lock must remain binding after upgrade");

    assert_eq!(first_vote.vote.validator, "validator-0");
    assert!(
        legacy_lock_error
            .to_string()
            .contains("conflicting block proposal vote already recorded"),
        "{legacy_lock_error}"
    );
    std::fs::remove_dir_all(data_dir).expect("cleanup cross-view exploit test");
}

#[test]
fn block_proposal_equivocation_evidence_requires_signed_conflicts() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-block-proposal-equivocation-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init block proposal equivocation test");
    let first_batch_file = data_dir.join("first-signed-proposal-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfproposalfirst0000000000000000000000".to_string(),
        amount: 45,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first proposal batch");
    let second_batch_file = data_dir.join("second-signed-proposal-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfproposalsecond000000000000000000000".to_string(),
        amount: 46,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second proposal batch");

    let first_proposal_file = data_dir.join("first-signed.block_proposal.json");
    let first_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: first_batch_file,
        proposal_file: first_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
        validator_id: Some("validator-1".to_string()),
    })
    .expect("create first signed proposal");
    let second_proposal_file = data_dir.join("second-signed.block_proposal.json");
    let mut second_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: second_batch_file,
        proposal_file: second_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create second unsigned proposal");
    // An equivocation fixture must carry a valid externally produced signature;
    // the public signer now durably rejects a second proposal at the same round.
    let keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("keys");
    let key = validator_key_record(&keys, "validator-1").expect("proposer key");
    let message = block_proposal_signature_message(&second_proposal).expect("signing bytes");
    let seed = block_proposal_signature_seed(&message).expect("signature seed");
    let private_key = Zeroizing::new(hex_to_bytes(&key.private_key_hex).expect("private key"));
    let signature = ml_dsa_65_sign_with_context_seed(
        &private_key,
        &message,
        BLOCK_PROPOSAL_SIGNATURE_CONTEXT,
        &seed,
    )
    .expect("external equivocation signature");
    second_proposal.signature = Some(BlockProposalSignature {
        signer: key.node_id.clone(),
        algorithm_id: key.algorithm_id.clone(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    });
    write_block_proposal_file(&second_proposal_file, &second_proposal)
        .expect("write externally signed equivocation fixture");
    assert_eq!(first_proposal.block_height, second_proposal.block_height);
    assert_eq!(first_proposal.view, second_proposal.view);
    assert_eq!(first_proposal.proposer, second_proposal.proposer);
    assert!(first_proposal.signature.is_some());
    assert!(second_proposal.signature.is_some());

    let evidence_file = data_dir.join("validator-1.block_proposal_equivocation.json");
    let evidence = detect_block_proposal_equivocation(BlockProposalEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: second_proposal_file.clone(),
        evidence_file: evidence_file.clone(),
    })
    .expect("detect signed block proposal equivocation");
    assert_eq!(evidence.schema, BLOCK_EQUIVOCATION_EVIDENCE_FILE_SCHEMA);
    assert_eq!(evidence.kind, "block_proposal");
    assert_eq!(evidence.block_height, 1);
    assert_eq!(evidence.view, 0);
    assert_eq!(evidence.validator, "validator-1");
    assert_eq!(evidence.first_evidence_kind, "block_proposal");
    assert_eq!(evidence.second_evidence_kind, "block_proposal");
    assert_ne!(evidence.first_evidence_id, evidence.second_evidence_id);
    assert_eq!(evidence.first_target_kind, "proposal");
    assert_eq!(evidence.second_target_kind, "proposal");
    assert_ne!(evidence.first_target_hash, evidence.second_target_hash);
    assert_eq!(
        read_block_equivocation_evidence_file(&evidence_file)
            .expect("read proposal equivocation evidence"),
        evidence
    );
    let verified = verify_block_proposal_equivocation(BlockProposalEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: second_proposal_file.clone(),
        evidence_file: evidence_file.clone(),
    })
    .expect("verify block proposal equivocation evidence");
    assert_eq!(verified, evidence);
    let mut tampered_evidence = evidence.clone();
    tampered_evidence.evidence_id = "tampered-proposal-equivocation".to_string();
    let tampered_evidence_file = data_dir.join("tampered.block_proposal_equivocation.json");
    write_block_equivocation_evidence_file(&tampered_evidence_file, &tampered_evidence)
        .expect("write tampered proposal equivocation evidence");
    let tampered_error = verify_block_proposal_equivocation(BlockProposalEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: second_proposal_file.clone(),
        evidence_file: tampered_evidence_file,
    })
    .expect_err("tampered proposal equivocation evidence must fail verification");
    assert!(
        tampered_error.to_string().contains("evidence mismatch"),
        "{tampered_error}"
    );

    let unsigned_proposal_file = data_dir.join("unsigned.block_proposal.json");
    let unsigned_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: data_dir.join("second-signed-proposal-batch.json"),
        proposal_file: unsigned_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create unsigned proposal");
    assert!(unsigned_proposal.signature.is_none());
    let unsigned_error = detect_block_proposal_equivocation(BlockProposalEquivocationOptions {
        data_dir: data_dir.clone(),
        first_proposal_file: first_proposal_file.clone(),
        second_proposal_file: unsigned_proposal_file,
        evidence_file: data_dir.join("unsigned.block_proposal_equivocation.json"),
    })
    .expect_err("unsigned proposal must not prove proposal equivocation");
    assert!(
        unsigned_error
            .to_string()
            .contains("requires signed proposals"),
        "{unsigned_error}"
    );

    let nonconflicting_error =
        detect_block_proposal_equivocation(BlockProposalEquivocationOptions {
            data_dir: data_dir.clone(),
            first_proposal_file: first_proposal_file.clone(),
            second_proposal_file: first_proposal_file,
            evidence_file: data_dir.join("nonconflicting.block_proposal_equivocation.json"),
        })
        .expect_err("same signed proposal is not proposal equivocation");
    assert!(
        nonconflicting_error
            .to_string()
            .contains("conflicting proposal targets"),
        "{nonconflicting_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup block proposal equivocation data");
}

pub(super) fn aggregate_proposal_certificate_from_split_keys(
    data_dir: &Path,
    split_key_paths: &[(String, PathBuf)],
    batch_kind: &str,
    batch_file: &Path,
    label: &str,
) -> (BlockProposalFile, PathBuf, BlockCertificateFile) {
    let proposal_file = data_dir.join(format!("{label}.block_proposal.json"));
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.to_path_buf(),
        verify_block_log: true,
        batch_kind: Some(batch_kind.to_string()),
        batch_file: batch_file.to_path_buf(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose ordered batch");
    assert_eq!(proposal.batch_kind, batch_kind);

    let vote_paths = split_key_paths
        .iter()
        .map(|(node_id, split_key_path)| {
            let vote_file = data_dir.join(format!("{label}.{node_id}.block_vote.json"));
            let vote = create_block_vote(BlockVoteOptions {
                data_dir: data_dir.to_path_buf(),
                verify_block_log: true,
                key_file: split_key_path.clone(),
                validator_id: None,
                batch_file: Some(batch_file.to_path_buf()),
                proposal_file: Some(proposal_file.clone()),
                timeout_certificate_file: None,
                block_height: Some(proposal.block_height),
                vote_file: vote_file.clone(),
            })
            .expect("create split proposal vote");
            assert_eq!(&vote.vote.validator, node_id);
            assert!(vote.block_hash.is_none());
            assert!(vote.proposal_hash.is_some());
            vote_file
        })
        .collect::<Vec<_>>();

    let certificate_file = data_dir.join(format!("{label}.block_certificate.json"));
    let certificate = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.to_path_buf(),
        verify_block_log: true,
        batch_file: Some(batch_file.to_path_buf()),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files: vote_paths,
        certificate_file: certificate_file.clone(),
    })
    .expect("aggregate proposal certificate");
    assert!(certificate.block_hash.is_none());
    assert!(certificate.proposal_hash.is_some());
    (proposal, certificate_file, certificate)
}

#[test]
fn unsigned_governance_support_cannot_enter_live_block_proposal() {
    let data_dir = unique_test_dir("postfiat-unsigned-governance-live-admission-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-unsigned-governance-live-admission".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init unsigned governance admission test");

    let validators = local_validator_ids(4).expect("validator ids");
    let amendment_file = data_dir.join("forged-name-support.amendment.json");
    ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators,
        kind: postfiat_types::GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: amendment_file.clone(),
    })
    .expect("the legacy artifact builder demonstrates no private key is required");
    let batch_file = data_dir.join("forged-name-support.batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: Some(amendment_file),
        registry_update_file: None,
        batch_file: batch_file.clone(),
    })
    .expect("construct unsigned governance artifact");

    let error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_GOVERNANCE.to_string()),
        batch_file,
        proposal_file: data_dir.join("forged-name-support.block_proposal.json"),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect_err("unsigned governance evidence must be historical-replay-only");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert!(
        error.to_string().contains("signed governance authorization"),
        "{error}"
    );
    let direct_apply_error = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: data_dir.join("forged-name-support.batch.json"),
        certificate_file: None,
    })
    .expect_err("direct unsigned governance apply must also be disabled");
    assert_eq!(direct_apply_error.kind(), io::ErrorKind::PermissionDenied);
    assert!(
        NodeStore::new(&data_dir)
            .read_blocks()
            .expect("blocks")
            .blocks
            .is_empty()
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup unsigned governance admission test");
}

#[test]
fn signed_governance_authorizations_from_isolated_validator_keys_enter_live_proposal() {
    let data_dir = unique_test_dir("postfiat-signed-governance-live-admission-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-signed-governance-live-admission".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init signed governance admission test");
    let validators = local_validator_ids(4).expect("validator ids");
    let unsigned_amendment_file = data_dir.join("crypto-policy-2.unsigned.json");
    ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators,
        kind: postfiat_types::GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: unsigned_amendment_file.clone(),
    })
    .expect("create governance proposal");
    let validator_keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("validator keys");
    let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);
    let authorization_files = split_key_files
        .iter()
        .map(|(validator, key_file)| {
            let authorization_file =
                data_dir.join(format!("{validator}.governance-authorization.json"));
            sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                data_dir: data_dir.clone(),
                amendment_file: unsigned_amendment_file.clone(),
                validator: validator.clone(),
                validator_key_file: key_file.clone(),
                proposal_slot: 1,
                expires_at_height: 8,
                authorization_file: authorization_file.clone(),
            })
            .expect("sign governance authorization");
            authorization_file
        })
        .collect::<Vec<_>>();
    let signed_amendment_file = data_dir.join("crypto-policy-2.signed.json");
    let amendment = assemble_signed_governance_amendment(
        GovernanceAmendmentAssembleOptions {
            data_dir: data_dir.clone(),
            amendment_file: unsigned_amendment_file,
            authorization_files,
            proposal_slot: 1,
            output_file: signed_amendment_file.clone(),
        },
    )
    .expect("assemble signed governance amendment");
    assert_eq!(amendment.signed_authorizations.len(), 4);

    let batch_file = data_dir.join("crypto-policy-2.batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: Some(signed_amendment_file),
        registry_update_file: None,
        batch_file: batch_file.clone(),
    })
    .expect("create signed governance batch");
    let signed_batch = read_governance_action_batch_file(&batch_file).expect("signed batch");
    let store = NodeStore::new(&data_dir);
    let governance_before = store.read_governance().expect("governance before tamper cases");
    let registry = read_validator_registry_file(&data_dir.join(VALIDATOR_REGISTRY_FILE))
        .expect("registry before tamper cases");
    let assert_rejected = |batch: &GovernanceActionBatch, label: &str| {
        let result = verify_live_signed_governance_batch(
            &store.read_genesis().expect("genesis"),
            &governance_before,
            &registry,
            batch,
            1,
        );
        let error = match result {
            Ok(()) => panic!("{label} must reject"),
            Err(error) => error,
        };
        assert!(!error.to_string().is_empty());
        assert_eq!(
            store.read_governance().expect("governance after rejection"),
            governance_before,
            "{label} must not mutate governance"
        );
    };
    let mut missing = signed_batch.clone();
    missing.amendments[0].signed_authorizations.pop();
    assert_rejected(&missing, "missing authorization");
    let mut duplicate = signed_batch.clone();
    duplicate.amendments[0].signed_authorizations[1] =
        duplicate.amendments[0].signed_authorizations[0].clone();
    assert_rejected(&duplicate, "duplicate validator authorization");
    let mut wrong_registry = signed_batch.clone();
    wrong_registry.amendments[0].signed_authorizations[0].old_registry_root = "00".repeat(48);
    assert_rejected(&wrong_registry, "wrong registry root");
    let mut wrong_epoch = signed_batch.clone();
    wrong_epoch.amendments[0].signed_authorizations[0].committee_epoch = 2;
    assert_rejected(&wrong_epoch, "wrong committee epoch");
    let mut wrong_slot = signed_batch.clone();
    wrong_slot.amendments[0].signed_authorizations[0].proposal_slot = 2;
    assert_rejected(&wrong_slot, "wrong proposal slot");
    let mut expired = signed_batch.clone();
    expired.amendments[0].signed_authorizations[0].expires_at_height = 0;
    assert_rejected(&expired, "expired authorization");
    let mut stale_key = signed_batch.clone();
    stale_key.amendments[0].signed_authorizations[0].signature_hex =
        stale_key.amendments[0].signed_authorizations[1]
            .signature_hex
            .clone();
    assert_rejected(&stale_key, "stale or wrong validator key");
    let mut altered_payload = signed_batch.clone();
    altered_payload.amendments[0].value = 3;
    assert_rejected(&altered_payload, "altered proposal payload");
    let mut wrong_chain_genesis = store.read_genesis().expect("wrong-chain genesis base");
    wrong_chain_genesis.chain_id = "postfiat-wrong-chain".to_string();
    let wrong_chain_error = verify_live_signed_governance_batch(
        &wrong_chain_genesis,
        &governance_before,
        &registry,
        &signed_batch,
        1,
    )
    .expect_err("authorization must not cross chain domains");
    assert!(!wrong_chain_error.to_string().is_empty());
    assert_eq!(
        store
            .read_governance()
            .expect("governance after wrong-chain rejection"),
        governance_before,
        "wrong chain must not mutate governance"
    );
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_GOVERNANCE.to_string()),
        batch_file,
        proposal_file: data_dir.join("crypto-policy-2.block-proposal.json"),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("signed governance proposal admitted");
    assert_eq!(proposal.block_height, 1);
    assert_eq!(proposal.batch_kind, BATCH_KIND_GOVERNANCE);
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: data_dir.join("crypto-policy-2.batch.json"),
        certificate_file: None,
    })
    .expect("apply signed governance batch");
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(
        NodeStore::new(&data_dir)
            .read_governance()
            .expect("governance after signed apply")
            .crypto_policy_version,
        2
    );
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("signed governance block replay verifies");
    std::fs::remove_dir_all(data_dir).expect("cleanup signed governance admission test");
}

#[test]
fn every_live_governance_amendment_kind_uses_the_signed_authorization_boundary() {
    let data_dir = unique_test_dir("postfiat-signed-governance-kind-matrix-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-signed-governance-kind-matrix".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init signed governance kind matrix");
    let validators = local_validator_ids(4).expect("validator ids");
    let validator_keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("validator keys");
    let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);
    let cases = [
        (GOVERNANCE_KIND_CRYPTO_POLICY, 2),
        (GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH, 2),
        (GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, 1),
        (GOVERNANCE_KIND_ORCHARD_POOL_PAUSE, 0),
        (GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE, 1),
        (GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE, 0),
        (GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT, 1000),
        (
            GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT,
            1004,
        ),
        (GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT, 1001),
        (GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT, 1005),
        (GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT, 1006),
        (GOVERNANCE_KIND_REPLICATED_STATE_V2_ACTIVATION_HEIGHT, 1002),
        (GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT, 1003),
        (GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT, 1005),
        (GOVERNANCE_KIND_CRYPTO_POLICY, 3),
        (GOVERNANCE_KIND_CRYPTO_POLICY, 2),
    ];
    for (index, (kind, value)) in cases.iter().enumerate() {
        let proposal_slot = (index as u64) + 1;
        let is_explicit_rollback = index + 1 == cases.len();
        let unsigned_amendment_file =
            data_dir.join(format!("{proposal_slot}-{kind}.unsigned.json"));
        ratify_governance(RatifyGovernanceOptions {
            data_dir: data_dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            kind: (*kind).to_string(),
            value: *value,
            activation_height: if is_explicit_rollback {
                proposal_slot
            } else {
                0
            },
            veto_until_height: if is_explicit_rollback {
                proposal_slot - 1
            } else {
                0
            },
            paused: false,
            amendment_file: unsigned_amendment_file.clone(),
        })
        .expect("create governance kind proposal");
        let authorization_files = split_key_files
            .iter()
            .map(|(validator, key_file)| {
                let authorization_file = data_dir.join(format!(
                    "{proposal_slot}-{kind}-{validator}.authorization.json"
                ));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    amendment_file: unsigned_amendment_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot,
                    expires_at_height: proposal_slot + 8,
                    authorization_file: authorization_file.clone(),
                })
                .expect("sign governance kind authorization");
                authorization_file
            })
            .collect::<Vec<_>>();
        let signed_amendment_file =
            data_dir.join(format!("{proposal_slot}-{kind}.signed.json"));
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: data_dir.clone(),
            amendment_file: unsigned_amendment_file,
            authorization_files,
            proposal_slot,
            output_file: signed_amendment_file.clone(),
        })
        .expect("assemble signed governance kind amendment");
        let batch_file = data_dir.join(format!("{proposal_slot}-{kind}.batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: data_dir.clone(),
            amendment_file: Some(signed_amendment_file),
            registry_update_file: None,
            batch_file: batch_file.clone(),
        })
        .expect("create signed governance kind batch");
        let receipts = apply_governance_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply signed governance kind batch");
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{kind}: {receipts:?}");
    }
    let governance = NodeStore::new(&data_dir)
        .read_governance()
        .expect("governance after signed kind matrix");
    assert_eq!(governance.crypto_policy_version, 2);
    assert_eq!(governance.bridge_witness_epoch, 2);
    assert_eq!(governance.authority_mode, 0);
    assert!(!governance.orchard_pool_paused);
    assert!(!governance.atomic_swap_paused);
    assert_eq!(governance.bridge_verification_activation_height(), Some(1000));
    assert_eq!(
        governance.orchard_aware_bridge_claim_activation_height(),
        Some(1004)
    );
    assert_eq!(governance.atomic_swap_activation_height(), Some(1001));
    assert_eq!(governance.rejected_tx_fee_activation_height(), Some(1005));
    assert_eq!(governance.require_memo_activation_height(), Some(1006));
    assert_eq!(governance.replicated_state_v2_activation_height(), Some(1002));
    assert_eq!(governance.recipient_format_activation_height(), Some(1005));
    assert_eq!(governance.amendment_rollback_records.len(), 1);
    assert_eq!(governance.amendment_rollback_records[0].previous_value, 3);
    assert_eq!(governance.amendment_rollback_records[0].restored_value, 2);
    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify signed governance kind matrix replay");
    assert_eq!(verified.block_count, cases.len());
    assert!(verified.verified);
    std::fs::remove_dir_all(data_dir).expect("cleanup signed governance kind matrix");
}

#[test]
fn concurrent_signed_governance_amendments_cannot_cross_slots_after_restart() {
    let data_dir = unique_test_dir("postfiat-concurrent-signed-governance-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-concurrent-signed-governance".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init concurrent signed governance test");
    let validators = local_validator_ids(4).expect("validator ids");
    let validator_keys = read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("validator keys");
    let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);
    let build_batch = |label: &str, value: u32| {
        let unsigned_file = data_dir.join(format!("{label}.unsigned.json"));
        ratify_governance(RatifyGovernanceOptions {
            data_dir: data_dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            kind: GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            amendment_file: unsigned_file.clone(),
        })
        .expect("create concurrent amendment");
        let authorization_files = split_key_files
            .iter()
            .map(|(validator, key_file)| {
                let authorization_file =
                    data_dir.join(format!("{label}-{validator}.authorization.json"));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    amendment_file: unsigned_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: 1,
                    expires_at_height: 8,
                    authorization_file: authorization_file.clone(),
                })
                .expect("sign concurrent amendment");
                authorization_file
            })
            .collect::<Vec<_>>();
        let signed_file = data_dir.join(format!("{label}.signed.json"));
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: data_dir.clone(),
            amendment_file: unsigned_file,
            authorization_files,
            proposal_slot: 1,
            output_file: signed_file.clone(),
        })
        .expect("assemble concurrent amendment");
        let batch_file = data_dir.join(format!("{label}.batch.json"));
        create_governance_batch(GovernanceBatchOptions {
            data_dir: data_dir.clone(),
            amendment_file: Some(signed_file),
            registry_update_file: None,
            batch_file: batch_file.clone(),
        })
        .expect("create concurrent governance batch");
        batch_file
    };
    let chosen_batch = build_batch("chosen-policy-2", 2);
    let conflicting_batch = build_batch("conflicting-policy-3", 3);
    let chosen_receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: chosen_batch,
        certificate_file: None,
    })
    .expect("apply chosen concurrent amendment");
    assert!(chosen_receipts[0].accepted, "{chosen_receipts:?}");
    let governance_after_chosen = NodeStore::new(&data_dir)
        .read_governance()
        .expect("governance after chosen amendment");
    assert_eq!(governance_after_chosen.crypto_policy_version, 2);

    // Simulate a process restart by discarding all in-memory handles and
    // re-entering through the persisted apply/replay APIs.
    let conflict_error = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: conflicting_batch,
        certificate_file: None,
    })
    .expect_err("same-slot competing amendment must be stale after restart");
    assert!(
        conflict_error
            .to_string()
            .contains("signed authorization binding mismatch"),
        "{conflict_error}"
    );
    assert_eq!(
        NodeStore::new(&data_dir)
            .read_governance()
            .expect("governance after conflicting amendment"),
        governance_after_chosen
    );
    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify chosen amendment after restart/conflict");
    assert_eq!(verified.block_count, 1);
    assert!(verified.verified);
    std::fs::remove_dir_all(data_dir).expect("cleanup concurrent signed governance test");
}

#[test]
fn conflicting_certified_proposal_cannot_apply_after_height_committed() {
    let data_dir = unique_test_dir("postfiat-conflicting-certified-proposal-test");

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init conflicting certified proposal test");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let isolated_data_dir = unique_test_dir("postfiat-conflicting-certified-isolated");

    let first_batch_file = data_dir.join("first-conflict.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pffinalityconflictfirst00000000000000".to_string(),
        amount: 51,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first conflicting batch");
    let second_batch_file = data_dir.join("second-conflict.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pffinalityconflictsecond0000000000000".to_string(),
        amount: 52,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second conflicting batch");
    copy_test_dir_recursive(&data_dir, &isolated_data_dir);
    let isolated_split_key_paths = split_key_paths
        .iter()
        .map(|(node_id, path)| {
            (
                node_id.clone(),
                isolated_data_dir.join(path.file_name().expect("split key file name")),
            )
        })
        .collect::<Vec<_>>();

    let (first_proposal, first_certificate_file, first_certificate) =
        aggregate_proposal_certificate_from_split_keys(
            &data_dir,
            &split_key_paths,
            BATCH_KIND_TRANSPARENT,
            &first_batch_file,
            "first-conflict",
        );
    let (second_proposal, second_certificate_file, second_certificate) =
        aggregate_proposal_certificate_from_split_keys(
            &isolated_data_dir,
            &isolated_split_key_paths,
            BATCH_KIND_TRANSPARENT,
            &isolated_data_dir.join("second-conflict.batch.json"),
            "second-conflict",
        );
    assert_eq!(first_proposal.block_height, second_proposal.block_height);
    assert_eq!(first_proposal.view, second_proposal.view);
    assert_ne!(first_certificate.proposal_hash, second_certificate.proposal_hash);

    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: Some(first_certificate_file),
    })
    .expect("apply first certified proposal");
    let second_error = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: second_batch_file,
        certificate_file: Some(second_certificate_file),
    })
    .expect_err("stale conflicting certificate must not apply at the next height");
    assert!(
        second_error
            .to_string()
            .contains("external block certificate height 1 does not match block 2"),
        "{second_error}"
    );
    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify after rejecting conflicting certificate");

    std::fs::remove_dir_all(data_dir).expect("cleanup conflicting certified proposal test");
    std::fs::remove_dir_all(isolated_data_dir)
        .expect("cleanup isolated conflicting certified proposal test");
}

#[test]
fn stale_proposal_vote_cannot_be_reused_for_next_height_certificate() {
    let data_dir = unique_test_dir("postfiat-stale-proposal-vote-test");

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init stale vote test");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);

    let first_batch_file = data_dir.join("first-stale-vote.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfstalevotefirst0000000000000000000".to_string(),
        amount: 61,
        batch_file: first_batch_file.clone(),
    })
    .expect("create first stale-vote batch");
    let (first_proposal, first_certificate_file, _) =
        aggregate_proposal_certificate_from_split_keys(
            &data_dir,
            &split_key_paths,
            BATCH_KIND_TRANSPARENT,
            &first_batch_file,
            "first-stale-vote",
        );
    let stale_vote_file = data_dir.join("stale.validator-0.block_vote.json");
    create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: data_dir.join("validator-0.validator_keys.json"),
        validator_id: None,
        batch_file: Some(first_batch_file.clone()),
        proposal_file: Some(data_dir.join("first-stale-vote.block_proposal.json")),
        timeout_certificate_file: None,
        block_height: Some(first_proposal.block_height),
        vote_file: stale_vote_file.clone(),
    })
    .expect("create stale proposal vote");

    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: Some(first_certificate_file),
    })
    .expect("apply first stale-vote batch");

    let second_batch_file = data_dir.join("second-stale-vote.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfstalevotesecond000000000000000000".to_string(),
        amount: 62,
        batch_file: second_batch_file.clone(),
    })
    .expect("create second stale-vote batch");
    let second_proposal_file = data_dir.join("second-stale-vote.block_proposal.json");
    let second_proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: second_batch_file.clone(),
        proposal_file: second_proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("propose second stale-vote batch");
    assert_eq!(second_proposal.block_height, 2);

    let mut second_vote_files = vec![stale_vote_file];
    for (node_id, split_key_path) in split_key_paths.iter().skip(1) {
        let vote_file = data_dir.join(format!("second-stale-vote.{node_id}.block_vote.json"));
        create_block_vote(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            key_file: split_key_path.clone(),
            validator_id: None,
            batch_file: Some(second_batch_file.clone()),
            proposal_file: Some(second_proposal_file.clone()),
            timeout_certificate_file: None,
            block_height: Some(second_proposal.block_height),
            vote_file: vote_file.clone(),
        })
        .expect("create second proposal vote");
        second_vote_files.push(vote_file);
    }
    let stale_error = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: Some(second_batch_file),
        proposal_file: Some(second_proposal_file),
        timeout_certificate_file: None,
        block_height: Some(second_proposal.block_height),
        vote_files: second_vote_files,
        certificate_file: data_dir.join("second-stale-vote.block_certificate.json"),
    })
    .expect_err("stale height-1 vote must not certify height 2");
    assert!(
        stale_error
            .to_string()
            .contains("block vote height 1 does not match block 2"),
        "{stale_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup stale vote test");
}

#[test]
fn tampered_parent_or_state_root_proposal_rejects_votes() {
    let data_dir = unique_test_dir("postfiat-tampered-proposal-vote-test");

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 4,
    })
    .expect("init tampered proposal vote test");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    write_split_validator_key_files(&data_dir, &validator_keys);
    let batch_file = data_dir.join("tampered-proposal.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pftamperedproposal000000000000000000".to_string(),
        amount: 71,
        batch_file: batch_file.clone(),
    })
    .expect("create tampered proposal batch");
    let proposal_file = data_dir.join("tampered-proposal.block_proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create base proposal");

    let mut wrong_parent = proposal.clone();
    wrong_parent.parent_hash = "wrong-parent".to_string();
    let wrong_parent_file = data_dir.join("wrong-parent.block_proposal.json");
    write_block_proposal_file(&wrong_parent_file, &wrong_parent)
        .expect("write wrong-parent proposal");
    let wrong_parent_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: data_dir.join("validator-0.validator_keys.json"),
        validator_id: None,
        batch_file: Some(batch_file.clone()),
        proposal_file: Some(wrong_parent_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_file: data_dir.join("wrong-parent.block_vote.json"),
    })
    .expect_err("wrong parent proposal must reject vote");
    assert!(
        wrong_parent_error
            .to_string()
            .contains("block proposal does not match local batch and state"),
        "{wrong_parent_error}"
    );

    let mut wrong_state_root = proposal;
    wrong_state_root.state_root = "wrong-state-root".to_string();
    let wrong_state_root_file = data_dir.join("wrong-state-root.block_proposal.json");
    write_block_proposal_file(&wrong_state_root_file, &wrong_state_root)
        .expect("write wrong-state-root proposal");
    let wrong_state_root_error = create_block_vote(BlockVoteOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        key_file: data_dir.join("validator-0.validator_keys.json"),
        validator_id: None,
        batch_file: Some(batch_file),
        proposal_file: Some(wrong_state_root_file),
        timeout_certificate_file: None,
        block_height: Some(wrong_state_root.block_height),
        vote_file: data_dir.join("wrong-state-root.block_vote.json"),
    })
    .expect_err("wrong state-root proposal must reject vote");
    assert!(
        wrong_state_root_error
            .to_string()
            .contains("block proposal does not match local batch and state"),
        "{wrong_state_root_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup tampered proposal vote test");
}

#[test]
fn under_quorum_partition_votes_cannot_form_certificate() {
    let data_dir = unique_test_dir("postfiat-under-quorum-partition-test");

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 6,
    })
    .expect("init under-quorum partition test");
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    let batch_file = data_dir.join("under-quorum.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfunderquorumpartition00000000000000".to_string(),
        amount: 81,
        batch_file: batch_file.clone(),
    })
    .expect("create under-quorum batch");
    let proposal_file = data_dir.join("under-quorum.block_proposal.json");
    let proposal = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_kind: Some(BATCH_KIND_TRANSPARENT.to_string()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect("create under-quorum proposal");
    let vote_files = split_key_paths
        .iter()
        .take(4)
        .map(|(node_id, split_key_path)| {
            let vote_file = data_dir.join(format!("under-quorum.{node_id}.block_vote.json"));
            create_block_vote(BlockVoteOptions {
                data_dir: data_dir.clone(),
                verify_block_log: true,
                key_file: split_key_path.clone(),
                validator_id: None,
                batch_file: Some(batch_file.clone()),
                proposal_file: Some(proposal_file.clone()),
                timeout_certificate_file: None,
                block_height: Some(proposal.block_height),
                vote_file: vote_file.clone(),
            })
            .expect("create under-quorum vote");
            vote_file
        })
        .collect::<Vec<_>>();
    let partition_error = aggregate_block_certificate(BlockCertificateOptions {
        data_dir: data_dir.clone(),
        verify_block_log: true,
        batch_file: Some(batch_file),
        proposal_file: Some(proposal_file),
        timeout_certificate_file: None,
        block_height: Some(proposal.block_height),
        vote_files,
        certificate_file: data_dir.join("under-quorum.block_certificate.json"),
    })
    .expect_err("four of six partition must not certify");
    assert!(
        partition_error
            .to_string()
            .contains("insufficient block votes: got 4, need 5"),
        "{partition_error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup under-quorum partition test");
}

#[test]
fn verify_blocks_replays_historical_registry_after_live_key_rotation() {
    verify_registry_rotation();
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn live_and_replay_execution_parity_at_registry_activation() -> io::Result<()> {
    use super::fastpay_account_epoch::{certify, init_engine_profile_with_keys};
    use postfiat_crypto_provider::signature::{keygen, sign};
    use postfiat_types::validator_profile::*;

    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let mut genesis = Genesis::new_with_validator_count("registry-execution-parity", 2);
    let (council, members) = init_engine_profile_with_keys(dir, &mut genesis)?;
    let store = NodeStore::new(dir);
    let registry_path = dir.join(VALIDATOR_REGISTRY_FILE);
    let initial = read_validator_registry_file(&registry_path)?;
    let key_path = dir.join(VALIDATOR_KEYS_FILE);
    let mut keys = read_validator_key_file(&key_path)?;
    let chain = genesis_hash(&genesis);
    let commit = || -> io::Result<String> {
        let batch = super::replicated_state_activation::engine_transfer_batch(
            &store,
            &genesis,
            &store.read_ledger()?,
        );
        let batch_file = dir.join("payment.json");
        write_batch_file(&batch_file, &batch)?;
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: dir.into(),
            certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_TRANSPARENT)),
            batch_file,
        })?;
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        Ok(receipts[0].tx_id.clone())
    };
    commit()?; // Appoint the faucet's everyday key.
    let profile = genesis.validator_profile.as_ref().unwrap();
    let epoch = profile.epoch_at(&[], 2).unwrap();
    let next = keygen(ACTIVE).unwrap();
    let mut change = ValidatorChange {
        nonce: 1,
        first_effective: 3,
        previous_roster: bytes_to_hex(&epoch.digest(genesis.root_account_hash.unwrap()).unwrap()),
        change: Change::Rotate {
            validator_id: "validator-1".into(),
            new_vote_key: bytes_to_hex(&next.public_key),
        },
        replacement_proof: None,
        fallback_approval: None,
        governance: vec![],
    };
    let body = change.signing_body(&chain).unwrap();
    let proof = |key: &postfiat_crypto_provider::signature::SignatureKeyPair, slot| {
        bytes_to_hex(
            &sign(
                key.scheme,
                &key.private_key,
                REGISTRATION_CONTEXT,
                &[body.as_slice(), &[slot]].concat(),
            )
            .unwrap(),
        )
    };
    change.replacement_proof = Some(proof(&next, 0));
    change.fallback_approval = Some(proof(&members[1].1, 2));
    change.governance.push(Approval {
        position: 0,
        signature: bytes_to_hex(
            &sign(
                council.scheme,
                &council.private_key,
                GOVERNANCE_CONTEXT,
                &change.approval_message(&chain, "council-0").unwrap(),
            )
            .unwrap(),
        ),
    });
    let mut batch = GovernanceActionBatch::new("", vec![]);
    batch.validator_change = Some(change);
    batch.batch_id = consensus_artifacts::validator_change_batch_id(&genesis, &batch)?;
    let batch_file = dir.join("rotation.json");
    atomic_write(&batch_file, serde_json::to_vec(&batch)?)?;
    let receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: dir.into(),
        certificate_file: Some(certify(dir, &batch_file, BATCH_KIND_GOVERNANCE)),
        batch_file,
    })?;
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
    let mut rotated = initial.clone();
    rotated.validators[1].public_key_hex = bytes_to_hex(&next.public_key);
    let check_epochs = || -> io::Result<()> {
        let governance = store.read_governance()?;
        for (height, expected) in [(2, &initial), (3, &rotated)] {
            let (_, registry) =
                consensus_artifacts::vote_registry_at(&genesis, &governance, &initial, height)?;
            assert_eq!(&registry, expected);
        }
        Ok(())
    };
    check_epochs()?;
    keys.validators[1].public_key_hex = bytes_to_hex(&next.public_key);
    keys.validators[1].private_key_hex = bytes_to_hex(&next.private_key);
    write_validator_key_file(&key_path, &keys)?;
    let validators = local_validator_ids(genesis.validator_count)?;
    let original_pin = validator_registry_root(&initial, &validators)?;
    let rotated_root = validator_registry_root(&rotated, &validators)?;
    assert_ne!(original_pin, rotated_root);
    for height in 3..=4 {
        let tx_id = commit()?;
        let live = store.read_chain_tip()?;
        let replay = verify_blocks(NodeOptions {
            data_dir: dir.into(),
        })?;
        assert!(replay.verified);
        assert_eq!(replay.block_count, height);
        assert_eq!(replay.state_root, live.state_root);
        let evidence =
            verify_payment_finality(dir, &genesis.chain_id, &chain, &original_pin, tx_id)?;
        assert_eq!(
            evidence.confirmation,
            PaymentConfirmation::IndependentlyVerified
        );
        assert_eq!(
            evidence
                .report
                .unwrap()
                .block
                .header
                .certificate
                .registry_root,
            rotated_root
        );
    }
    assert_rotation_block_receipt_count(dir, true);
    assert_eq!(
        read_validator_registry_file(&dir.join(VALIDATOR_REGISTRY_GENESIS_FILE))?,
        initial
    );
    crate::keyed_ledger::forget_test_parent(dir)?;
    // Simulate a crash after the engine committed the rotation but before
    // the registry file was refreshed. Startup must repair the stale file.
    write_validator_registry_file(&registry_path, &initial)?;
    assert_eq!(read_validator_registry_file(&registry_path)?, initial);
    crate::keyed_ledger::recover_before_service(dir)?;
    check_epochs()?;
    assert_eq!(read_validator_registry_file(&registry_path)?, rotated);
    Ok(())
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn storage_commitment_governance_receipt_count_on_root_key_engine_chain() {
    use super::fastpay_account_epoch::{approve_profile_batch, certify, init_engine_profile};
    let data_dir = unique_test_dir("postfiat-engine-storage-gov");
    let mut genesis = Genesis::new_with_validator_count("engine-storage-gov", 2);
    let council = init_engine_profile(&data_dir, &mut genesis).unwrap();

    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let genesis_id = genesis_hash(&genesis);
    let validators = vec!["validator-0".to_string(), "validator-1".to_string()];
    let amendment = |tag: &str, kind: String, value: u32| {
        let amendment_file = data_dir.join(format!("{tag}.amendment.json"));
        ratify_governance(RatifyGovernanceOptions {
            data_dir: data_dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            kind,
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            amendment_file: amendment_file.clone(),
        })
        .unwrap()
    };

    // One authorization amendment and one cancellation yield one receipt.
    let mut cancellation = postfiat_types::StorageCommitmentCancellationRecordV1 {
        schema: postfiat_types::STORAGE_COMMITMENT_CANCELLATION_SCHEMA_V1.to_string(),
        cancellation_id: String::new(),
        activation_id: "ab".repeat(48),
        authorization_amendment_id: "0".repeat(96),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_id.clone(),
        protocol_version: genesis.protocol_version,
        cancellation_height: 1,
        reason: "cancel test activation".to_string(),
    };
    cancellation.cancellation_id = cancellation.expected_cancellation_id().unwrap();
    let cancel_amendment = amendment("storage-cancel", cancellation.authorization_kind(), 1);
    cancellation.authorization_amendment_id = cancel_amendment.amendment_id.clone();
    let mut cancel_batch =
        build_storage_commitment_cancellation_batch(&genesis, cancel_amendment, cancellation)
            .unwrap();
    approve_profile_batch(&genesis, &council, &mut cancel_batch, 1, 1);
    let cancel_batch_file = data_dir.join("storage-cancel.batch.json");
    atomic_write(
        &cancel_batch_file,
        serde_json::to_vec(&cancel_batch).unwrap(),
    )
    .unwrap();
    let cancel_receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        certificate_file: Some(certify(
            &data_dir,
            &cancel_batch_file,
            BATCH_KIND_GOVERNANCE,
        )),
        batch_file: cancel_batch_file,
    })
    .expect("apply storage commitment cancellation governance batch");
    assert_eq!(cancel_receipts.len(), 1);
    assert_eq!(
        cancel_receipts[0].code,
        "storage_commitment_cancellation_rejected"
    );

    // Archived cancellation block verifies with receipt_count=1 and refuses double-counted 2.
    let blocks = store.read_blocks().expect("blocks");
    let archive = store.read_batch_archive().expect("batch archive");
    assert_eq!(blocks.blocks.len(), 1);
    let block = &blocks.blocks[0];
    assert_eq!(block.header.batch_kind, BATCH_KIND_GOVERNANCE);
    assert_eq!(block.header.receipt_count, 1);
    let entry = archive
        .find(&block.header.batch_kind, &block.header.batch_id)
        .expect("archived governance batch");
    verify_archived_payload(&genesis, block, entry)
        .expect("storage-commitment cancellation governance block verifies");
    let mut tampered = block.clone();
    tampered.header.receipt_count = 2;
    let error = verify_archived_payload(&genesis, &tampered, entry)
        .expect_err("double-counted receipt_count=2 must be refused");
    assert!(
        error.to_string().contains("does not match receipt count"),
        "{error}"
    );

    // Full block replay succeeds across the storage-commitment governance block.
    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify_blocks on root-key engine chain");
    assert!(verified.verified);
    assert_eq!(verified.block_count, 1);

    // Genesis already sets ordered history v2 at height 1. Replay must reject
    // another activation even when the binding and receipt count are correct.
    let mut activation = postfiat_types::StorageCommitmentActivationRecordV1 {
        schema: postfiat_types::STORAGE_COMMITMENT_ACTIVATION_SCHEMA_V1.to_string(),
        feature_id: postfiat_types::STORAGE_COMMITMENT_FEATURE_ID_V1.to_string(),
        activation_id: String::new(),
        authorization_amendment_id: "0".repeat(96),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_id,
        protocol_version: genesis.protocol_version,
        scheduling_block_height: 2,
        activation_height: 5,
        legacy_commitment_version: postfiat_types::STORAGE_COMMITMENT_LEGACY_VERSION_V1.to_string(),
        new_commitment_version: postfiat_types::STORAGE_COMMITMENT_NEW_VERSION_V1.to_string(),
        pre_activation_finalized_height: 1,
        pre_activation_block_hash: "11".repeat(48),
        pre_activation_state_root: "22".repeat(48),
        pre_activation_ordered_count: 1,
        pre_activation_ordered_accumulator: "33".repeat(48),
        migration_packet_root: "44".repeat(48),
        required_verifier_version: postfiat_types::STORAGE_COMMITMENT_VERIFIER_VERSION_V2
            .to_string(),
    };
    activation.activation_id = activation.expected_activation_id().unwrap();
    let act_amendment = amendment("storage-act", activation.authorization_kind(), 5);
    activation.authorization_amendment_id = act_amendment.amendment_id.clone();
    let mut act_batch = GovernanceActionBatch::with_storage_commitment_activation(
        String::new(),
        act_amendment,
        activation,
    );
    act_batch.batch_id =
        consensus_artifacts::storage_commitment_action_batch_id(&genesis, &act_batch).unwrap();
    for result in [
        verify_governance_action_batch_id(&genesis, &act_batch),
        verify_archived_governance_action_batch_id(&genesis, &act_batch),
    ] {
        let error = result.expect_err("activation conflicts with genesis");
        assert!(
            error
                .to_string()
                .contains("storage_activation_genesis_conflict"),
            "{error}"
        );
    }
    let act_payload_json = serde_json::to_string(&act_batch).unwrap();
    let act_entry = BatchArchiveEntry {
        batch_kind: BATCH_KIND_GOVERNANCE.to_string(),
        batch_id: act_batch.batch_id.clone(),
        payload_hash: batch_archive_payload_hash(
            &genesis,
            BATCH_KIND_GOVERNANCE,
            &act_batch.batch_id,
            &act_payload_json,
        )
        .unwrap(),
        payload_json: act_payload_json,
    };
    let mut act_block = dummy_block_record(2);
    act_block.header.batch_kind = BATCH_KIND_GOVERNANCE.to_string();
    act_block.header.batch_id = act_batch.batch_id.clone();
    act_block.header.receipt_count = 1;
    let error = verify_archived_payload(&genesis, &act_block, &act_entry)
        .expect_err("archive must enforce the genesis activation");
    assert!(
        error
            .to_string()
            .contains("storage_activation_genesis_conflict"),
        "{error}"
    );

    let _ = std::fs::remove_dir_all(&data_dir);
}

fn assert_rotation_block_receipt_count(data_dir: &Path, engine: bool) {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis().expect("genesis");
    assert_eq!(genesis.root_account_hash.is_some(), engine);
    assert_eq!(genesis.validator_profile.is_some(), engine);
    assert_eq!(genesis.ledger_engine_activation_height, engine.then_some(1));
    assert_eq!(genesis.ledger_engine_row_version, engine.then_some(1));
    if engine {
        assert_eq!(genesis.replicated_state_v2_activation_height, Some(0));
        assert_eq!(genesis.ordered_history_v2_activation_height, Some(1));
    }
    let blocks = store.read_blocks().expect("blocks");
    let block = blocks
        .blocks
        .iter()
        .find(|block| block.header.batch_kind == BATCH_KIND_GOVERNANCE)
        .expect("rotation governance block");
    assert_eq!(block.header.batch_kind, "governance");
    assert_eq!(block.header.receipt_count, 1);
    assert_eq!(block.receipt_ids.len(), 1);
    let archive = store.read_batch_archive().expect("batch archive");
    let entry = archive
        .find(&block.header.batch_kind, &block.header.batch_id)
        .expect("archived rotation batch");
    verify_archived_payload(&genesis, block, entry).expect("stored governance block verifies");
    for delta in [1i64, -1] {
        let mut tampered = block.clone();
        tampered.header.receipt_count = tampered
            .header
            .receipt_count
            .checked_add_signed(delta)
            .unwrap();
        let error = verify_archived_payload(&genesis, &tampered, entry)
            .expect_err("changed receipt count is refused");
        assert!(
            error.to_string().contains("does not match receipt count"),
            "{error}"
        );
    }
}

fn verify_registry_rotation() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-registry-history-replay-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init registry replay test");

    let batch_file = data_dir.join("pre-rotation-transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfregistryhistory0000000000000000000001".to_string(),
        amount: 25,
        batch_file: batch_file.clone(),
    })
    .expect("create pre-rotation transfer batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply pre-rotation transfer batch");

    let validators = vec!["validator-0".to_string(), "validator-1".to_string()];
    let registry_path = data_dir.join(VALIDATOR_REGISTRY_FILE);
    let genesis_registry_path = data_dir.join(VALIDATOR_REGISTRY_GENESIS_FILE);
    let previous_registry =
        read_validator_registry_file(&registry_path).expect("previous registry");
    let genesis_registry =
        read_validator_registry_file(&genesis_registry_path).expect("genesis registry");
    assert_eq!(genesis_registry, previous_registry);
    let previous_root =
        validator_registry_root(&previous_registry, &validators).expect("previous root");
    let previous_record = previous_registry
        .validators
        .iter()
        .find(|record| record.node_id == "validator-1")
        .expect("validator-1 previous record");
    let previous_entry = ValidatorRegistryEntry {
        node_id: previous_record.node_id.clone(),
        algorithm_id: previous_record.algorithm_id.clone(),
        public_key_hex: previous_record.public_key_hex.clone(),
        active: true,
    };

    let new_key = create_validator_key_record("validator-1".to_string()).expect("new key");
    let new_entry = ValidatorRegistryEntry {
        node_id: new_key.node_id.clone(),
        algorithm_id: new_key.algorithm_id.clone(),
        public_key_hex: new_key.public_key_hex.clone(),
        active: true,
    };
    let mut new_registry = previous_registry.clone();
    let rotation_index = new_registry
        .validators
        .iter()
        .position(|record| record.node_id == "validator-1")
        .expect("validator-1 index");
    new_registry.validators[rotation_index] = ValidatorRegistryRecord {
        node_id: new_key.node_id.clone(),
        algorithm_id: new_key.algorithm_id.clone(),
        public_key_hex: new_key.public_key_hex.clone(),
    };
    let new_root = validator_registry_root(&new_registry, &validators).expect("new root");
    assert_ne!(previous_root, new_root);

    let previous_record_file = data_dir.join("validator-1.previous-record.json");
    let new_record_file = data_dir.join("validator-1.new-record.json");
    atomic_write(
        &previous_record_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&previous_entry).expect("previous entry json")
        ),
    )
    .expect("write previous record");
    atomic_write(
        &new_record_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&new_entry).expect("new entry json")
        ),
    )
    .expect("write new record");

    let update_file = data_dir.join("validator-1-rotate-key.update.json");
    create_validator_registry_update(ValidatorRegistryUpdateOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        activation_height: 3,
        previous_registry_root: previous_root.clone(),
        new_registry_root: new_root.clone(),
        previous_validators: validators.clone(),
        new_validators: validators.clone(),
        operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
        subject_node_id: "validator-1".to_string(),
        previous_record_file: Some(previous_record_file),
        new_record_file: Some(new_record_file),
        update_file: update_file.clone(),
    })
    .expect("create registry update");

    let old_validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("old validator keys");
    let split_old_key_files = write_split_validator_key_files(&data_dir, &old_validator_keys);
    let authorization_files = split_old_key_files
        .iter()
        .map(|(validator, key_file)| {
            let authorization_file =
                data_dir.join(format!("{validator}.registry-rotation-authorization.json"));
            sign_validator_registry_update_authorization(
                ValidatorRegistryAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    update_file: update_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: 2,
                    expires_at_height: 8,
                    authorization_file: authorization_file.clone(),
                },
            )
            .expect("old validator signs registry rotation");
            authorization_file
        })
        .collect::<Vec<_>>();
    let signed_update_file = data_dir.join("validator-1-rotate-key.signed.update.json");
    let signed_update = assemble_signed_validator_registry_update(
        ValidatorRegistryUpdateAssembleOptions {
            data_dir: data_dir.clone(),
            update_file,
            authorization_files,
            proposal_slot: 2,
            output_file: signed_update_file.clone(),
        },
    )
    .expect("assemble old-rule-authorized registry rotation");
    assert_eq!(signed_update.signed_authorizations.len(), validators.len());

    let governance_batch_file = data_dir.join("validator-1-rotate-key.governance.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: None,
        registry_update_file: Some(signed_update_file),
        batch_file: governance_batch_file.clone(),
    })
    .expect("create registry update governance batch");
    let rotation_receipts = apply_governance_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: governance_batch_file,
        certificate_file: None,
    })
    .expect("apply signed registry update governance batch");
    assert_eq!(rotation_receipts.len(), 1);
    assert!(rotation_receipts[0].accepted, "{rotation_receipts:?}");

    let live_registry_before_activation =
        read_validator_registry_file(&registry_path).expect("live registry before activation");
    let live_root_before_activation =
        validator_registry_root(&live_registry_before_activation, &validators)
            .expect("live root before activation");
    assert_eq!(live_root_before_activation, previous_root);

    let activation_batch_file = data_dir.join("activation-height-transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfregistryhistory0000000000000000000002".to_string(),
        amount: 13,
        batch_file: activation_batch_file.clone(),
    })
    .expect("create activation-height transfer batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: activation_batch_file,
        certificate_file: None,
    })
    .expect("apply activation-height transfer batch");

    let live_registry = read_validator_registry_file(&registry_path).expect("live registry");
    let live_root = validator_registry_root(&live_registry, &validators).expect("live root");
    assert_eq!(live_root, new_root);
    let preserved_genesis_registry = read_validator_registry_file(&genesis_registry_path)
        .expect("preserved genesis registry");
    assert_eq!(preserved_genesis_registry, previous_registry);

    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify blocks after live key rotation");
    assert_eq!(verified.block_count, 3);
    assert!(verified.verified);
    assert_rotation_block_receipt_count(&data_dir, false);
    // The activation block installs the new registry. Its successor uses
    // the rotated signer, while the custodian retains its original pin.
    let mut rotated_keys = old_validator_keys;
    let signer = rotated_keys
        .validators
        .iter_mut()
        .find(|key| key.node_id == new_key.node_id)
        .unwrap();
    *signer = new_key;
    write_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE), &rotated_keys).unwrap();
    let batch_file = data_dir.join("post-rotation-payment.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfregistryhistory0000000000000000000002".into(),
        amount: 25,
        batch_file: batch_file.clone(),
    })
    .unwrap();
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .unwrap();
    let genesis = NodeStore::new(&data_dir).read_genesis().expect("genesis");
    let evidence = verify_payment_finality(
        &data_dir,
        &genesis.chain_id,
        &genesis_hash(&genesis),
        &previous_root,
        receipts[0].tx_id.clone(),
    )
    .expect("verify post-rotation payment using original committee pin");
    assert_eq!(
        evidence.confirmation,
        PaymentConfirmation::IndependentlyVerified
    );
    assert_eq!(
        evidence
            .report
            .unwrap()
            .block
            .header
            .certificate
            .registry_root,
        new_root
    );

    // The certificate cannot use its registry-root field to select the
    // outgoing committee for a payment after the ordered rotation. Reject
    // the root itself, before verification considers any signature.
    let store = NodeStore::new(&data_dir);
    let mut blocks = store.read_blocks().unwrap();
    let payment = blocks.blocks.last_mut().unwrap();
    assert_eq!(payment.header.height, 4);
    payment.header.certificate.registry_root = previous_root.clone();
    store.write_blocks(&blocks).unwrap();
    let error = verify_payment_finality(
        &data_dir,
        &genesis.chain_id,
        &genesis_hash(&genesis),
        &previous_root,
        receipts[0].tx_id.clone(),
    )
    .expect_err("obsolete committee root after the activation boundary");
    assert!(
        error
            .to_string()
            .contains("block 4 certificate registry root mismatch"),
        "{error}"
    );

    std::fs::remove_dir_all(data_dir).expect("cleanup registry replay test");

}

#[test]
fn governance_contiguous_admission_live_applies_for_next_block() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-registry-contiguous-admission-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 2,
    })
    .expect("init contiguous admission test");

    let validators = vec!["validator-0".to_string(), "validator-1".to_string()];
    let admitted_validators = vec![
        "validator-0".to_string(),
        "validator-1".to_string(),
        "validator-2".to_string(),
    ];
    let registry_path = data_dir.join(VALIDATOR_REGISTRY_FILE);
    let previous_registry =
        read_validator_registry_file(&registry_path).expect("previous registry");
    let previous_root =
        validator_registry_root(&previous_registry, &validators).expect("previous root");

    let admitted_key =
        create_validator_key_record("validator-2".to_string()).expect("admitted key");
    let admitted_key_source_file = data_dir.join("validator-2.admit-key-source.json");
    write_validator_key_file(
        &admitted_key_source_file,
        &ValidatorKeyFile {
            validators: vec![admitted_key.clone()],
        },
    )
    .expect("write admitted key source");
    let admitted_entry = ValidatorRegistryEntry {
        node_id: admitted_key.node_id.clone(),
        algorithm_id: admitted_key.algorithm_id.clone(),
        public_key_hex: admitted_key.public_key_hex.clone(),
        active: true,
    };
    let mut admitted_registry = previous_registry.clone();
    admitted_registry.validators.push(ValidatorRegistryRecord {
        node_id: admitted_key.node_id.clone(),
        algorithm_id: admitted_key.algorithm_id.clone(),
        public_key_hex: admitted_key.public_key_hex.clone(),
    });
    sort_validator_registry_records(&mut admitted_registry.validators);
    let admitted_root =
        validator_registry_root(&admitted_registry, &admitted_validators).expect("new root");
    assert_ne!(previous_root, admitted_root);

    let admitted_record_file = data_dir.join("validator-2.admit-record.json");
    atomic_write(
        &admitted_record_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&admitted_entry).expect("admitted entry json")
        ),
    )
    .expect("write admitted record");

    let registry_update_file = data_dir.join("validator-2-admit.update.json");
    create_validator_registry_update(ValidatorRegistryUpdateOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        activation_height: 1,
        previous_registry_root: previous_root.clone(),
        new_registry_root: admitted_root.clone(),
        previous_validators: validators.clone(),
        new_validators: admitted_validators.clone(),
        operation: VALIDATOR_REGISTRY_OP_ADMIT.to_string(),
        subject_node_id: "validator-2".to_string(),
        previous_record_file: None,
        new_record_file: Some(admitted_record_file),
        update_file: registry_update_file.clone(),
    })
    .expect("create admission registry update");

    let amendment_file = data_dir.join("validator-count-3.amendment.json");
    ratify_validator_set(RatifyValidatorSetOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        validator_count: 3,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: amendment_file.clone(),
    })
    .expect("ratify validator count 3");

    let governance_batch_file = data_dir.join("validator-2-admit.governance.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: Some(amendment_file),
        registry_update_file: Some(registry_update_file),
        batch_file: governance_batch_file.clone(),
    })
    .expect("create admission governance batch");
    let early_stage_error = stage_validator_key(ValidatorKeyStageOptions {
        data_dir: data_dir.clone(),
        source_key_file: admitted_key_source_file.clone(),
        validator_id: "validator-2".to_string(),
        source_validator_id: None,
        replace: false,
    })
    .expect_err("early key staging must fail before live registry admission");
    assert!(
        early_stage_error
            .to_string()
            .contains("missing validator registry key `validator-2`"),
        "{early_stage_error}"
    );
    let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: governance_batch_file,
        certificate_file: None,
    })
    .expect("apply admission governance batch");
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );

    let store = NodeStore::new(&data_dir);
    let governance = store.read_governance().expect("governance");
    assert_eq!(governance.active_validator_count, 3);
    let live_registry = read_validator_registry_file(&registry_path).expect("live registry");
    let live_root =
        validator_registry_root(&live_registry, &admitted_validators).expect("live root");
    assert_eq!(live_root, admitted_root);

    let stage_report = stage_validator_key(ValidatorKeyStageOptions {
        data_dir: data_dir.clone(),
        source_key_file: admitted_key_source_file,
        validator_id: "validator-2".to_string(),
        source_validator_id: None,
        replace: false,
    })
    .expect("stage admitted validator key");
    assert_eq!(stage_report.action, "added");
    assert!(stage_report.registry_public_key_matched);

    let batch_file = data_dir.join("post-admission-transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfregistryadmission00000000000000000001".to_string(),
        amount: 19,
        batch_file: batch_file.clone(),
    })
    .expect("create post-admission transfer batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply post-admission transfer batch");

    let blocks = store.read_blocks().expect("blocks");
    let latest = blocks.blocks.last().expect("latest block");
    assert_eq!(latest.header.certificate.validators, admitted_validators);
    assert_eq!(latest.header.certificate.registry_root, admitted_root);
    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify blocks after contiguous admission");
    assert_eq!(verified.block_count, 2);
    assert!(verified.verified);

    std::fs::remove_dir_all(data_dir).expect("cleanup contiguous admission test");
}

#[test]
fn governance_suspend_activates_non_contiguous_validator_list_for_next_block() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-registry-non-contiguous-suspend-test-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 3,
    })
    .expect("init non-contiguous suspend test");

    let previous_validators = vec![
        "validator-0".to_string(),
        "validator-1".to_string(),
        "validator-2".to_string(),
    ];
    let new_validators = vec!["validator-0".to_string(), "validator-2".to_string()];
    let registry_path = data_dir.join(VALIDATOR_REGISTRY_FILE);
    let previous_registry =
        read_validator_registry_file(&registry_path).expect("previous registry");
    let previous_root = validator_registry_root(&previous_registry, &previous_validators)
        .expect("previous root");
    let previous_record = previous_registry
        .validators
        .iter()
        .find(|record| record.node_id == "validator-1")
        .expect("validator-1 record");
    let previous_entry = ValidatorRegistryEntry {
        node_id: previous_record.node_id.clone(),
        algorithm_id: previous_record.algorithm_id.clone(),
        public_key_hex: previous_record.public_key_hex.clone(),
        active: true,
    };
    let suspended_entry = ValidatorRegistryEntry {
        node_id: previous_record.node_id.clone(),
        algorithm_id: previous_record.algorithm_id.clone(),
        public_key_hex: previous_record.public_key_hex.clone(),
        active: false,
    };
    let mut suspended_registry = previous_registry.clone();
    suspended_registry
        .validators
        .retain(|record| record.node_id != "validator-1");
    let new_root =
        validator_registry_root(&suspended_registry, &new_validators).expect("new root");
    assert_ne!(previous_root, new_root);

    let previous_record_file = data_dir.join("validator-1.suspend-previous.json");
    let suspended_record_file = data_dir.join("validator-1.suspend-new.json");
    atomic_write(
        &previous_record_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&previous_entry).expect("previous entry json")
        ),
    )
    .expect("write previous record");
    atomic_write(
        &suspended_record_file,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&suspended_entry).expect("suspend entry json")
        ),
    )
    .expect("write suspended record");

    let update_file = data_dir.join("validator-1-suspend.update.json");
    create_validator_registry_update(ValidatorRegistryUpdateOptions {
        data_dir: data_dir.clone(),
        validators: previous_validators.clone(),
        support: previous_validators.clone(),
        activation_height: 1,
        previous_registry_root: previous_root.clone(),
        new_registry_root: new_root.clone(),
        previous_validators: previous_validators.clone(),
        new_validators: new_validators.clone(),
        operation: VALIDATOR_REGISTRY_OP_SUSPEND.to_string(),
        subject_node_id: "validator-1".to_string(),
        previous_record_file: Some(previous_record_file),
        new_record_file: Some(suspended_record_file),
        update_file: update_file.clone(),
    })
    .expect("create suspend registry update");

    let governance_batch_file = data_dir.join("validator-1-suspend.governance.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: None,
        registry_update_file: Some(update_file),
        batch_file: governance_batch_file.clone(),
    })
    .expect("create suspend governance batch");
    let receipts = apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: governance_batch_file,
        certificate_file: None,
    })
    .expect("apply suspend governance batch");
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );

    let live_registry = read_validator_registry_file(&registry_path)
        .expect("live registry after suspend activation block");
    let live_root =
        validator_registry_root(&live_registry, &new_validators).expect("live root");
    assert_eq!(live_root, new_root);

    let batch_file = data_dir.join("post-suspend-transfer.batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfregistrysuspend00000000000000000001".to_string(),
        amount: 21,
        batch_file: batch_file.clone(),
    })
    .expect("create post-suspend transfer batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply post-suspend transfer batch");

    let store = NodeStore::new(&data_dir);
    let governance = store.read_governance().expect("governance");
    assert_eq!(governance.active_validator_count, 2);
    assert_eq!(governance.active_validators, new_validators);
    let blocks = store.read_blocks().expect("blocks");
    let transition = &blocks.blocks[0].header;
    assert_eq!(transition.height, 1);
    assert_eq!(transition.certificate.validators, previous_validators);
    assert_eq!(transition.certificate.registry_root, previous_root);
    assert_eq!(blocks.blocks[1].header.height, 2);
    let latest = blocks.blocks.last().expect("latest block");
    assert_eq!(latest.header.certificate.validators, new_validators);
    assert_eq!(latest.header.certificate.registry_root, new_root);
    let verified = verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify blocks after non-contiguous suspend");
    assert_eq!(verified.block_count, 2);
    assert!(verified.verified);

    std::fs::remove_dir_all(data_dir).expect("cleanup non-contiguous suspend test");
}

#[test]
fn external_proposal_certificates_apply_non_transparent_batches() {
    // The first certified batch is a historical cleartext migration.
    let (data_dir, _) = pre_cutover_shielded_store("postfiat-external-certificate-apply-test", 2);
    let validator_keys =
        read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
    let split_key_paths = write_split_validator_key_files(&data_dir, &validator_keys);
    std::fs::remove_file(data_dir.join(VALIDATOR_KEYS_FILE))
        .expect("remove combined validator keys");

    let validators = vec!["validator-0".to_string(), "validator-1".to_string()];
    let amendment_file = data_dir.join("crypto-policy-v2.json");
    ratify_governance(RatifyGovernanceOptions {
        data_dir: data_dir.clone(),
        validators: validators.clone(),
        support: validators.clone(),
        kind: postfiat_types::GOVERNANCE_KIND_CRYPTO_POLICY.to_string(),
        value: 2,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        amendment_file: amendment_file.clone(),
    })
    .expect("ratify crypto policy");
    let governance_batch_file = data_dir.join("crypto-policy-v2.batch.json");
    create_governance_batch(GovernanceBatchOptions {
        data_dir: data_dir.clone(),
        amendment_file: Some(amendment_file),
        registry_update_file: None,
        batch_file: governance_batch_file.clone(),
    })
    .expect("create governance batch");
    let governance_error = propose_batch(BatchProposalOptions {
        data_dir: data_dir.clone(),
        batch_file: governance_batch_file,
        batch_kind: Some(BATCH_KIND_GOVERNANCE.to_string()),
        proposal_file: data_dir.join("governance.block_proposal.json"),
        verify_block_log: true,
        view: None,
        timeout_certificate_file: None,
        key_file: None,
        validator_id: None,
    })
    .expect_err("unsigned governance cannot enter the external-certificate path");
    assert_eq!(governance_error.kind(), io::ErrorKind::PermissionDenied);

    let shielded_batch_file = data_dir.join("shielded-migrate.batch.json");
    create_shielded_migrate_batch(ShieldMigrateBatchOptions {
        data_dir: data_dir.clone(),
        note_id: "historical-note-not-present".to_string(),
        target_pool: "asset-orchard-migration".to_string(),
        memo: "external certificate legacy retirement".to_string(),
        batch_file: shielded_batch_file.clone(),
    })
    .expect("create explicit shielded migration batch");
    let (shielded_proposal, shielded_certificate_file, shielded_certificate) =
        aggregate_proposal_certificate_from_split_keys(
            &data_dir,
            &split_key_paths,
            BATCH_KIND_SHIELDED,
            &shielded_batch_file,
            "shielded",
        );
    let shielded_receipts = apply_shielded_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: shielded_batch_file,
        certificate_file: Some(shielded_certificate_file),
    })
    .expect("apply shielded with external certificate");
    assert!(!shielded_receipts[0].accepted, "{shielded_receipts:?}");

    let bridge_batch_file = data_dir.join("bridge-domain.batch.json");
    create_bridge_domain_batch(BridgeDomainBatchOptions {
        data_dir: data_dir.clone(),
        domain_id: "xrpl-mainnet".to_string(),
        name: "XRPL Mainnet".to_string(),
        source_chain: "xrpl".to_string(),
        target_chain: "postfiat-local".to_string(),
        bridge_id: "bridge-xrpl".to_string(),
        door_account: "rDoor".to_string(),
        inbound_cap: 1_000,
        outbound_cap: 500,
        batch_file: bridge_batch_file.clone(),
    })
    .expect("create bridge batch");
    let (bridge_proposal, bridge_certificate_file, bridge_certificate) =
        aggregate_proposal_certificate_from_split_keys(
            &data_dir,
            &split_key_paths,
            BATCH_KIND_BRIDGE,
            &bridge_batch_file,
            "bridge",
        );
    let bridge_receipts = apply_bridge_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: bridge_batch_file,
        certificate_file: Some(bridge_certificate_file),
    })
    .expect("apply bridge with external certificate");
    assert!(bridge_receipts[0].accepted, "{bridge_receipts:?}");

    let block_log = blocks(BlockQueryOptions {
        data_dir: data_dir.clone(),
        from_height: None,
        limit: None,
    })
    .expect("blocks");
    assert_eq!(block_log.len(), 2);
    let expected = [
        (BATCH_KIND_SHIELDED, shielded_proposal, shielded_certificate),
        (BATCH_KIND_BRIDGE, bridge_proposal, bridge_certificate),
    ];
    for (block, (batch_kind, proposal, certificate)) in block_log.iter().zip(expected.iter()) {
        assert_eq!(block.header.batch_kind, *batch_kind);
        assert_eq!(block.header.height, proposal.block_height);
        assert_eq!(block.header.parent_hash, proposal.parent_hash);
        assert_eq!(block.header.batch_id, proposal.batch_id);
        assert_eq!(block.header.state_root, proposal.state_root);
        assert_eq!(block.header.receipt_count, proposal.receipt_count);
        assert_eq!(block.receipt_ids, proposal.receipt_ids);
        assert_eq!(block.header.certificate_id, certificate.certificate_id);
        assert_eq!(block.header.certificate, certificate.certificate);

        let archive = batch_archive(BatchArchiveQueryOptions {
            data_dir: data_dir.clone(),
            batch_kind: Some((*batch_kind).to_string()),
            batch_id: Some(block.header.batch_id.clone()),
            limit: Some(1),
        })
        .expect("batch archive lookup");
        assert_eq!(archive.len(), 1);
        let block_file = data_dir.join(format!("{batch_kind}.block_record.json"));
        let payload_file = data_dir.join(format!("{batch_kind}.archive_payload.json"));
        let reconstructed_certificate_file =
            data_dir.join(format!("{batch_kind}.reconstructed.block_certificate.json"));
        fs::write(
            &block_file,
            serde_json::to_string_pretty(block).expect("serialize block record"),
        )
        .expect("write block record");
        fs::write(&payload_file, archive[0].payload_json.as_bytes())
            .expect("write archived payload");
        let reconstructed =
            reconstruct_block_certificate_from_archive(BlockCertificateFromArchiveOptions {
                data_dir: data_dir.clone(),
                block_file: block_file.clone(),
                batch_file: payload_file,
                certificate_file: reconstructed_certificate_file.clone(),
            })
            .expect("reconstruct certificate from archived block and payload");
        let expected_proposal_hash = block_proposal_hash(proposal).expect("proposal hash");
        assert_eq!(reconstructed.certificate_id, certificate.certificate_id);
        assert_eq!(reconstructed.certificate, certificate.certificate);
        assert_eq!(
            reconstructed.block_hash,
            Some(block.header.block_hash.clone())
        );
        assert_eq!(reconstructed.proposal_hash, Some(expected_proposal_hash));
        assert_eq!(reconstructed.proposal_hash, certificate.proposal_hash);
        assert_eq!(
            read_block_certificate_file(&reconstructed_certificate_file)
                .expect("read reconstructed certificate"),
            reconstructed
        );
    }

    verify_blocks(NodeOptions { data_dir }).expect("verify external certificate blocks");
}

#[test]
fn status_recovers_pending_ordered_commit_journal() {
    let data_dir = unique_test_dir("postfiat-ordered-commit-journal-recover-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().expect("ledger");
    ledger.accounts[0].balance = ledger.accounts[0].balance.saturating_sub(1);
    let journal = OrderedCommitJournal {
        schema: "postfiat-ordered-commit-journal-v1".to_string(),
        height: 1,
        ledger: Some(ledger.clone()),
        governance: None,
        shielded: None,
        bridge: None,
        receipts: store.read_receipts().expect("receipts"),
        ordered_batches: store.read_ordered_batches().expect("ordered batches"),
        archive: store.read_batch_archive().expect("batch archive"),
        blocks: store.read_blocks().expect("blocks"),
        validator_registry: None,
    };
    store
        .write_ordered_commit_journal(&journal)
        .expect("write journal");

    status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status recovers journal");

    assert_eq!(store.read_ledger().expect("recovered ledger"), ledger);
    assert!(store
        .read_ordered_commit_journal::<OrderedCommitJournal>()
        .expect("journal read")
        .is_none());
}

#[test]
fn status_recovers_pending_ordered_commit_delta_journal() {
    let data_dir = unique_test_dir("postfiat-ordered-commit-delta-journal-recover-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().expect("ledger");
    ledger.accounts[0].balance = ledger.accounts[0].balance.saturating_sub(7);
    let redemption: NavRedemption = serde_json::from_str(include_str!(
        "fixtures/height_795_nav_redemption_with_u128_unit_scale.json"
    ))
    .expect("parse preserved height-795 NAV redemption");
    ledger.nav_redemptions.push(redemption);
    let archive_entry = BatchArchiveEntry {
        batch_kind: "transparent".to_string(),
        batch_id: "delta-batch-1".to_string(),
        payload_hash: "delta-payload-hash".to_string(),
        payload_json: "{}".to_string(),
    };
    let block = BlockRecord {
        header: BlockHeader {
            height: 1,
            view: 0,
            parent_hash: "genesis".to_string(),
            proposer: "validator-0".to_string(),
            batch_kind: archive_entry.batch_kind.clone(),
            batch_id: archive_entry.batch_id.clone(),
            state_root: "delta-state-root".to_string(),
            bridge_exit_root: None,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 0,
            certificate_id: "delta-certificate-id".to_string(),
            certificate: BlockCertificate {
                validators: Vec::new(),
                quorum: 0,
                registry_root: String::new(),
                votes: Vec::new().into(),
            },
            consensus_v2_commit: None,
            block_hash: "delta-block-hash".to_string(),
        },
        receipt_ids: Vec::new(),
        fastpay_pre_state_effects: Vec::new(),
    };
    let journal = OrderedCommitDeltaJournal {
        schema: "postfiat-ordered-commit-delta-journal-v1".to_string(),
        height: 1,
        ledger: Some(ledger.clone()),
        governance: None,
        shielded: None,
        bridge: None,
        receipt_delta: Vec::new(),
        ordered_batch_id: archive_entry.batch_id.clone(),
        archive_entry: archive_entry.clone(),
        block: block.clone(),
        validator_registry: None,
    };
    store
        .write_ordered_commit_journal(&journal)
        .expect("write delta journal");

    status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status recovers delta journal");

    assert_eq!(store.read_ledger().expect("recovered ledger"), ledger);
    assert_eq!(
        store.read_ordered_batches().expect("ordered batches"),
        vec![archive_entry.batch_id.clone()]
    );
    assert_eq!(
        store.read_batch_archive().expect("batch archive"),
        BatchArchive {
            batches: vec![archive_entry]
        }
    );
    assert_eq!(
        store.read_blocks().expect("blocks"),
        BlockLog {
            blocks: vec![block]
        }
    );
    assert!(store
        .read_ordered_commit_journal::<OrderedCommitDeltaJournal>()
        .expect("delta journal read")
        .is_none());
}

#[test]
fn account_tx_index_explicit_build_catches_up_after_archive_prune() {
    let data_dir = unique_test_dir("postfiat-account-tx-index-explicit-build-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    run_once(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("run once");
    let key_file = faucet_key(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("faucet key");
    let first_batch_file = data_dir.join("first-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfrecipient000000000000000000000000000011".to_string(),
        amount: 11,
        batch_file: first_batch_file.clone(),
    })
    .expect("first batch");
    let first_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: None,
    })
    .expect("apply first batch");
    assert_eq!(first_receipts.len(), 1);

    let first_stale_status = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("first account_tx index status before explicit build");
    assert!(!first_stale_status.index_present);
    assert!(!first_stale_status.index_usable);
    assert!(!first_stale_status.disk_index_present);
    assert!(!first_stale_status.disk_index_usable);
    assert_eq!(first_stale_status.indexed_block_count, 0);
    assert_eq!(first_stale_status.indexed_row_count, 0);

    let first_scan_history = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: key_file.address.clone(),
        from_height: Some(1),
        to_height: Some(1),
        limit: Some(10),
    })
    .expect("scan faucet account history before explicit index build");
    assert!(!first_scan_history.index_used);
    assert_eq!(first_scan_history.scanned_block_count, 1);
    assert_eq!(first_scan_history.archive_lookup_count, 1);
    assert_eq!(first_scan_history.row_count, 1);
    assert_eq!(first_scan_history.rows[0].tx_id, first_receipts[0].tx_id);

    let first_index_build = rebuild_account_tx_index(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("explicit first account_tx index build");
    assert!(first_index_build.index_usable);
    assert!(first_index_build.disk_index_usable);
    assert_eq!(first_index_build.indexed_block_count, 1);
    assert_eq!(first_index_build.indexed_row_count, 1);
    let first_index = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("first account_tx index");
    assert!(first_index.index_usable);
    assert!(first_index.disk_index_usable);
    assert_eq!(first_index.indexed_block_count, 1);
    assert_eq!(first_index.indexed_row_count, 1);
    let index_path = account_tx_index_path(&data_dir);
    let first_index_file =
        read_account_tx_index_file(&index_path).expect("read first account_tx index file");

    let second_batch_file = data_dir.join("second-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfrecipient000000000000000000000000000012".to_string(),
        amount: 12,
        batch_file: second_batch_file.clone(),
    })
    .expect("second batch");
    let second_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: second_batch_file,
        certificate_file: None,
    })
    .expect("apply second batch");
    assert_eq!(second_receipts.len(), 1);
    let second_stale_index = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("second account_tx index status before explicit catch-up");
    // The commit extended both the aggregate and the disk index.
    assert!(second_stale_index.index_present);
    assert!(second_stale_index.index_usable);
    assert_eq!(second_stale_index.reason, None);
    assert_eq!(second_stale_index.index_lag_blocks, Some(0));
    assert!(second_stale_index.disk_index_present);
    assert!(second_stale_index.disk_index_usable);
    assert_eq!(second_stale_index.disk_index_reason, None);
    assert_eq!(second_stale_index.disk_index_lag_blocks, Some(0));
    let second_history = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: key_file.address.clone(),
        from_height: Some(1),
        to_height: Some(2),
        limit: Some(10),
    })
    .expect("faucet account history from the followed disk index");
    assert!(second_history.index_used);
    assert_eq!(second_history.scanned_block_count, 0);
    assert_eq!(second_history.archive_lookup_count, 0);
    assert_eq!(second_history.row_count, 2);
    assert_eq!(second_history.rows[0].tx_id, first_receipts[0].tx_id);
    assert_eq!(second_history.rows[1].tx_id, second_receipts[0].tx_id);

    let store = NodeStore::new(&data_dir);
    let mut archive = store.read_batch_archive().expect("batch archive");
    assert_eq!(archive.batches.len(), 2);
    archive.batches.remove(0);
    store
        .write_batch_archive(&archive)
        .expect("prune historical archive payload");
    let second_index_build = rebuild_account_tx_index(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("explicit catch-up should extend stale index after archive prune");
    assert!(second_index_build.index_usable);
    assert!(second_index_build.disk_index_usable);
    assert_eq!(second_index_build.indexed_block_count, 2);
    assert_eq!(second_index_build.indexed_row_count, 2);
    write_account_tx_index_file(&index_path, &first_index_file)
        .expect("restore stale first-block account_tx index");

    let third_batch_file = data_dir.join("third-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfrecipient000000000000000000000000000013".to_string(),
        amount: 13,
        batch_file: third_batch_file.clone(),
    })
    .expect("third batch");
    let third_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: third_batch_file,
        certificate_file: None,
    })
    .expect("apply third batch");
    assert_eq!(third_receipts.len(), 1);

    let third_stale_index = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("third account_tx index status before explicit catch-up");
    assert!(third_stale_index.index_present);
    assert!(!third_stale_index.index_usable);
    assert_eq!(
        third_stale_index.reason.as_deref(),
        Some("account_tx index tip hash is stale")
    );

    let incremental_index_build = rebuild_account_tx_index(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("explicit third account_tx index catch-up");
    assert!(incremental_index_build.index_usable);
    assert!(incremental_index_build.disk_index_usable);
    assert_eq!(incremental_index_build.indexed_block_count, 3);
    assert_eq!(incremental_index_build.indexed_row_count, 3);

    let incremental_index = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("incremental account_tx index");
    assert!(incremental_index.index_usable);
    assert!(incremental_index.disk_index_present);
    assert!(incremental_index.disk_index_usable);
    assert_eq!(
        incremental_index.disk_index_path,
        "account_tx_index_meta.json"
    );
    assert!(incremental_index.disk_account_shard_count >= 4);
    assert_eq!(incremental_index.indexed_block_count, 3);
    assert_eq!(incremental_index.indexed_row_count, 3);
    assert_ne!(incremental_index.tip_hash, first_index.tip_hash);

    fs::remove_file(account_tx_index_path(&data_dir)).expect("remove aggregate account_tx index");
    let disk_only_index = account_tx_index_status(AccountTxIndexOptions {
        data_dir: data_dir.clone(),
    })
    .expect("disk-only account_tx index status");
    assert!(!disk_only_index.index_present);
    assert!(!disk_only_index.index_usable);
    assert!(disk_only_index.disk_index_present);
    assert!(disk_only_index.disk_index_usable);
    assert!(disk_only_index.disk_account_shard_count >= 4);

    let faucet_history = account_tx(AccountTxQueryOptions {
        data_dir,
        address: key_file.address,
        from_height: Some(1),
        to_height: Some(3),
        limit: Some(10),
    })
    .expect("indexed faucet account history");
    assert!(faucet_history.index_used);
    assert_eq!(faucet_history.archive_lookup_count, 0);
    assert_eq!(faucet_history.row_count, 3);
    assert_eq!(faucet_history.rows[0].tx_id, first_receipts[0].tx_id);
    assert_eq!(faucet_history.rows[1].tx_id, second_receipts[0].tx_id);
    assert_eq!(faucet_history.rows[2].tx_id, third_receipts[0].tx_id);
}

#[test]
fn missing_chain_tip_reconstructs_on_next_commit() {
    let data_dir = unique_test_dir("postfiat-chain-tip-reconstruct-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");

    let first_batch_file = data_dir.join("first-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfchaintiprecipient000000000000000001".to_string(),
        amount: 11,
        batch_file: first_batch_file.clone(),
    })
    .expect("first batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: None,
    })
    .expect("apply first batch");

    let store = NodeStore::new(&data_dir);
    let first_tip = store.read_chain_tip().expect("first chain tip");
    assert_eq!(first_tip.height, 1);
    fs::remove_file(data_dir.join("chain_tip.json")).expect("remove chain tip");

    let second_batch_file = data_dir.join("second-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfchaintiprecipient000000000000000002".to_string(),
        amount: 12,
        batch_file: second_batch_file.clone(),
    })
    .expect("second batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: second_batch_file,
        certificate_file: None,
    })
    .expect("apply second batch after tip reconstruction");

    let status_report = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    let reconstructed_tip = store.read_chain_tip().expect("reconstructed chain tip");
    assert_eq!(reconstructed_tip.height, 2);
    assert_eq!(reconstructed_tip.block_hash, status_report.block_tip_hash);
    assert_eq!(reconstructed_tip.state_root, status_report.state_root);
}

#[test]
fn corrupt_chain_tip_fails_closed_for_commit() {
    let data_dir = unique_test_dir("postfiat-chain-tip-corrupt-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");

    let first_batch_file = data_dir.join("first-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfchaintiprecipient000000000000000011".to_string(),
        amount: 21,
        batch_file: first_batch_file.clone(),
    })
    .expect("first batch");
    apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: first_batch_file,
        certificate_file: None,
    })
    .expect("apply first batch");

    // Fee quoting reads the tip. Corrupt it only after building a valid batch
    // so this exercises the commit path.
    let second_batch_file = data_dir.join("second-batch.json");
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.clone(),
        key_file: None,
        to: "pfchaintiprecipient000000000000000012".to_string(),
        amount: 22,
        batch_file: second_batch_file.clone(),
    })
    .expect("second batch");

    let store = NodeStore::new(&data_dir);
    let mut corrupt_tip = store.read_chain_tip().expect("chain tip");
    corrupt_tip.schema = "postfiat-chain-tip-corrupt-test".to_string();
    store
        .write_chain_tip(&corrupt_tip)
        .expect("write corrupt chain tip");
    let error = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: second_batch_file,
        certificate_file: None,
    })
    .expect_err("corrupt chain tip must fail closed");
    assert!(
        error.to_string().contains("unsupported chain tip schema"),
        "{error}"
    );

    let block_log = NodeStore::new(&data_dir)
        .read_blocks()
        .expect("block log after corrupt tip rejection");
    assert_eq!(block_log.len(), 1);
}

#[test]
fn status_reports_complete_active_nav_profile_configuration() {
    let data_dir = unique_test_dir("postfiat-status-active-nav-profile-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let mut ledger = store.read_ledger().expect("ledger");
    let profile = NavProofProfile::new_with_bridge_observer_min_confirmations(
        "issuer",
        "multi-fetch-quorum",
        "vault_bridge:42161",
        100,
        5,
        120,
        30,
        7,
        2,
        10,
        6,
        "42".repeat(48),
        "",
        "",
        0,
        0,
    )
    .expect("profile");
    let mut asset = NavTrackedAsset::new(
        "34".repeat(48),
        "issuer",
        "reserve-operator",
        profile.profile_id.clone(),
        "USDC",
        "redemption-account",
    )
    .expect("NAV asset");
    asset.finalized_epoch = 9;
    asset.nav_per_unit = 8_201_021;
    asset.finalized_reserve_packet_hash = "55".repeat(48);
    ledger.nav_proof_profiles.push(profile.clone());
    ledger.nav_assets.push(asset.clone());
    store.write_ledger(&ledger).expect("write ledger");

    let report = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("status");
    assert_eq!(report.active_nav_profiles.len(), 1);
    let active = &report.active_nav_profiles[0];
    assert_eq!(active.asset_id, asset.asset_id);
    assert_eq!(active.profile_id, profile.profile_id);
    assert_eq!(active.bridge_observer_min_confirmations, 6);
    assert_eq!(active.min_attestations, 2);
    assert_eq!(active.max_snapshot_age_blocks, 100);
    assert_eq!(active.finalized_epoch, 9);
    assert_eq!(active.nav_per_unit, 8_201_021);
    assert_eq!(active.finalized_reserve_packet_hash, "55".repeat(48));
    fs::remove_dir_all(data_dir).expect("cleanup");
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn profile_timeout_file_round_trips_committee_sized_qcs() {
    use postfiat_types::compact_vote::{CompactVote, CompactVoteSet, CompactVoteSetKind};
    use postfiat_types::{
        validator_profile, CertificateVotes, ConsensusV2Domain, ConsensusV2Phase,
        ConsensusV2QuorumCertificate, ConsensusV2Round, ConsensusV2TimeoutCertificate,
        TimeoutVotes,
    };
    let dir = unique_test_dir("profile-timeout-wire");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("timeout.json");
    for n in [16u16, 35] {
        let names = local_validator_ids(n.into()).unwrap();
        let quorum = usize::from(n) * 2 / 3 + 1;
        for k in [quorum, usize::from(n)] {
            for scheme in [validator_profile::ACTIVE, validator_profile::EMERGENCY] {
                let domain = ConsensusV2Domain {
                    schema: "test".into(),
                    chain_id: "test".into(),
                    genesis_hash: "01".repeat(48),
                    protocol_version: 1,
                    committee_epoch: 0,
                    committee_root: "00".repeat(48),
                };
                let set = |kind| CompactVoteSet {
                    kind,
                    committee_root: [0; 48],
                    committee_size: n,
                    votes: (0..k as u16)
                        .map(|signer_position| CompactVote {
                            signer_position,
                            scheme,
                            signature: vec![0; scheme.signature_len()],
                        })
                        .collect(),
                };
                let round = ConsensusV2Round {
                    height: 1,
                    view: u64::from(n),
                };
                let timeout = ConsensusV2TimeoutCertificate {
                    schema: "test".into(),
                    domain: domain.clone(),
                    round,
                    phase: ConsensusV2Phase::Precommit,
                    high_qc: None,
                    validators: names.clone(),
                    quorum,
                    votes: TimeoutVotes::Compact {
                        vote_set: set(CompactVoteSetKind::TimeoutCertificate),
                        vote_high_qcs: vec![None; k],
                    },
                    certificate_id: "02".repeat(48),
                };
                // This is a serialization fixture. Consensus signature checks run in the local network.
                let qc = ConsensusV2QuorumCertificate {
                    schema: "test".into(),
                    domain,
                    round,
                    phase: ConsensusV2Phase::Prepare,
                    block: None,
                    validators: names.clone(),
                    quorum,
                    votes: CertificateVotes::Compact {
                        vote_set: set(CompactVoteSetKind::Prepare),
                    },
                    certificate_id: "03".repeat(48),
                };
                let qcs = (0..k)
                    .map(|i| {
                        let mut prior = qc.clone();
                        prior.round.view = i as u64;
                        prior.certificate_id = format!("{i:096x}");
                        prior
                    })
                    .collect();
                let file = BlockTimeoutCertificateFile::from_profile_timeout(timeout, qcs);
                assert!(serde_json::to_value(&file.certificate)
                    .unwrap()
                    .get("votes")
                    .is_none());
                write_block_timeout_certificate_file(&path, &file).unwrap();
                assert_eq!(read_block_timeout_certificate_file(&path).unwrap(), file);
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn finalized_checkpoint_binds_profile_header_roots() {
    use postfiat_types::{ConsensusV2BlockRef, LateBlockVote};
    let mut h = dummy_block_record(1).header;
    h.block_time_ms = Some(1200);
    let reference = ConsensusV2BlockRef {
        height: h.height,
        block_id: h.block_hash.clone(),
        parent_block_id: h.parent_hash.clone(),
        payload_hash: String::new(),
        state_root: h.state_root.clone(),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: optional_time_and_late_votes_root(h.block_time_ms, &h.late_votes),
    };
    let matches = |header: &BlockHeader| {
        crate::batch_snapshot::checkpoint_header_roots_match(true, &reference, header)
    };
    assert!(matches(&h));
    let mut receipt = h.clone();
    receipt.pftl_uniswap_receipt_root = Some("a".repeat(96));
    let mut exports = h.clone();
    exports.external_lane_export_root = Some("b".repeat(96));
    let mut later = h.clone();
    later.block_time_ms = Some(1201);
    let mut attendance = h.clone();
    attendance.late_votes.push(LateBlockVote {
        block_height: 1,
        block_id: "c".repeat(96),
        validator: "validator-1".into(),
        algorithm_id: postfiat_types::validator_profile::ACTIVE
            .algorithm_id()
            .into(),
        signature_hex: String::new(),
    });
    let mut pre_clock = attendance.clone();
    pre_clock.block_time_ms = None;
    for (which, header) in [
        ("receipt", receipt),
        ("exports", exports),
        ("clock", later),
        ("attendance", attendance),
    ] {
        assert!(
            !matches(&header),
            "checkpoint accepted a different {which} commitment"
        );
    }
    let before = ConsensusV2BlockRef {
        time_and_late_votes_root: None,
        ..reference
    };
    assert!(!crate::batch_snapshot::checkpoint_header_roots_match(
        true, &before, &pre_clock
    ));
}

/// With a history checkpoint at the tip and an empty retained block log, the
/// FastPay height (no recorded chain tip) and the tip-effect replay height are
/// the checkpoint height and the one after it, not 0 and 1.
#[test]
fn fastpay_height_after_full_prune_is_the_checkpoint_height() {
    let data_dir = unique_test_dir("postfiat-fastpay-logical-tip");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    for amount in [25, 26] {
        let batch_file = data_dir.join(format!("batch-{amount}.json"));
        create_transfer_batch(BatchTransferOptions {
            data_dir: data_dir.clone(),
            key_file: None,
            to: "pfrecipient000000000000000000000000000001".into(),
            amount,
            batch_file: batch_file.clone(),
        })
        .unwrap();
        apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .unwrap();
    }
    let store = NodeStore::new(&data_dir);
    assert_eq!(store.read_chain_tip().unwrap().height, 2);
    let handoff_file = data_dir.join("archive-handoff.json");
    create_history_archive_handoff(HistoryArchiveHandoffCreateOptions {
        data_dir: data_dir.clone(),
        from_height: 1,
        to_height: 2,
        archive_uri: Some("archive://unit/logical-tip".into()),
        output_file: handoff_file.clone(),
        overwrite: false,
    })
    .unwrap();
    let mut options = HistoryOptions::with_defaults(data_dir.clone());
    options.prune_up_to_height = Some(2);
    options.retain_recent_blocks = 0;
    options.minimum_replay_window_blocks = 0;
    options.archive_handoff_file = Some(handoff_file);
    assert!(history_prune(options).unwrap().pruned);
    let blocks = store.read_blocks().unwrap();
    assert!(blocks.blocks.is_empty());
    assert_eq!(crate::lifecycle_queries::logical_next_height(&store, &blocks).unwrap(), 3);
    fs::remove_file(data_dir.join("chain_tip.json")).unwrap();
    assert_eq!(crate::fastpay_recovery_node::fastpay_height(&store).unwrap(), 2);
    fs::remove_dir_all(data_dir).unwrap();
}
