#[test]
fn asset_transactions_apply_from_batch_replay_and_account_tx() {
    let data_dir = unique_test_dir("postfiat-asset-batch-test");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let faucet_key = read_transfer_key_file(&data_dir, None).expect("faucet key");
    let holder_key = ml_dsa_65_keygen().expect("holder keygen");
    let holder = address_from_public_key(&holder_key.public_key);
    let holder_public_key_hex = bytes_to_hex(&holder_key.public_key);
    let holder_private_key_hex = bytes_to_hex(&holder_key.private_key);

    let ledger = store.read_ledger().expect("ledger");
    let funding = build_signed_transfer_for_key(
        &genesis,
        &ledger,
        &faucet_key,
        holder.clone(),
        ACCOUNT_RESERVE + 500,
        1,
    )
    .expect("fund holder transfer");
    let funding_batch = build_transaction_batch(&mempool_batch_domain(&genesis), vec![funding])
        .expect("funding batch")
        .batch;
    let funding_batch_file = data_dir.join("fund-holder-batch.json");
    write_batch_file(&funding_batch_file, &funding_batch).expect("write funding batch");
    let funding_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: funding_batch_file,
        certificate_file: None,
    })
    .expect("apply funding batch");
    assert!(funding_receipts[0].accepted, "{funding_receipts:?}");
    let ledger = store.read_ledger().expect("funded ledger");

    let create = signed_asset_transaction_for_test(
        &genesis,
        &ledger,
        &faucet_key.address,
        &faucet_key.public_key_hex,
        &faucet_key.private_key_hex,
        ASSET_CREATE_TRANSACTION_KIND,
        2,
        AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: faucet_key.address.clone(),
            code: "USD".to_string(),
            version: 1,
            precision: 6,
            display_name: "US Dollar".to_string(),
            max_supply: Some(1_000),
            requires_authorization: false,
            freeze_enabled: true,
            clawback_enabled: false,
        }),
    );
    let mut dry_run_ledger = ledger.clone();
    assert!(execute_asset_transaction(&genesis, &mut dry_run_ledger, &create, 1).accepted);
    let asset_id = dry_run_ledger.asset_definitions[0].asset_id.clone();

    let trust_set = signed_asset_transaction_for_test(
        &genesis,
        &dry_run_ledger,
        &holder,
        &holder_public_key_hex,
        &holder_private_key_hex,
        TRUST_SET_TRANSACTION_KIND,
        1,
        AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: holder.clone(),
            issuer: faucet_key.address.clone(),
            asset_id: asset_id.clone(),
            limit: 100,
            authorized: false,
            frozen: false,
            reserve_paid: postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
        }),
    );
    assert!(execute_asset_transaction(&genesis, &mut dry_run_ledger, &trust_set, 1).accepted);

    let issue = signed_asset_transaction_for_test(
        &genesis,
        &dry_run_ledger,
        &faucet_key.address,
        &faucet_key.public_key_hex,
        &faucet_key.private_key_hex,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        3,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: faucet_key.address.clone(),
            to: holder.clone(),
            issuer: faucet_key.address.clone(),
            asset_id: asset_id.clone(),
            amount: 40,
        }),
    );

    let batch_domain = mempool_batch_domain(&genesis);
    let batch = postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
        &batch_domain,
        Vec::new(),
        Vec::new(),
        vec![create.clone(), trust_set.clone(), issue.clone()],
    )
    .expect("asset batch")
    .batch;
    let batch_file = data_dir.join("asset-batch.json");
    write_batch_file(&batch_file, &batch).expect("write asset batch");

    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply asset batch");
    assert_eq!(receipts.len(), 3);
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );
    assert_eq!(receipts[0].tx_id, asset_transaction_tx_id(&create));
    assert_eq!(receipts[1].tx_id, asset_transaction_tx_id(&trust_set));
    assert_eq!(receipts[2].tx_id, asset_transaction_tx_id(&issue));

    let ledger = store.read_ledger().expect("ledger after assets");
    assert_eq!(ledger.asset_definitions.len(), 1);
    assert_eq!(
        ledger
            .trustline_for_account_asset(&holder, &asset_id)
            .expect("holder trustline")
            .balance,
        40
    );

    let info = asset_info(AssetInfoOptions {
        data_dir: data_dir.clone(),
        asset_id: asset_id.clone(),
    })
    .expect("asset_info");
    assert_eq!(info.schema, "postfiat-asset-info-v1");
    assert!(info.found);
    let asset = info.asset.expect("asset info row");
    assert_eq!(asset.asset_id, asset_id);
    assert_eq!(asset.issuer, faucet_key.address);
    assert_eq!(asset.code, "USD");
    assert_eq!(asset.outstanding_supply, 40);
    assert_eq!(asset.trustline_count, 1);
    assert_eq!(asset.holder_count, 1);

    let missing_info = asset_info(AssetInfoOptions {
        data_dir: data_dir.clone(),
        asset_id: "0".repeat(postfiat_types::ISSUED_ASSET_ID_HEX_LEN),
    })
    .expect("missing asset_info");
    assert!(!missing_info.found);
    assert!(missing_info.asset.is_none());

    let lines = account_lines(AccountLinesOptions {
        data_dir: data_dir.clone(),
        account: holder.clone(),
        issuer: Some(faucet_key.address.clone()),
        asset_id: Some(asset_id.clone()),
        limit: Some(10),
    })
    .expect("account_lines");
    assert_eq!(lines.schema, "postfiat-account-lines-v1");
    assert_eq!(lines.line_count, 1);
    assert_eq!(lines.lines[0].asset_id, asset_id);
    assert_eq!(lines.lines[0].balance, 40);
    assert_eq!(lines.lines[0].limit, 100);

    let account_assets_report = account_assets(AccountAssetsOptions {
        data_dir: data_dir.clone(),
        account: holder.clone(),
        asset_id: None,
        limit: Some(10),
    })
    .expect("account_assets");
    assert_eq!(account_assets_report.schema, "postfiat-account-assets-v1");
    assert_eq!(account_assets_report.asset_count, 1);
    assert_eq!(account_assets_report.assets[0].balance, 40);

    let issuer_assets_report = issuer_assets(IssuerAssetsOptions {
        data_dir: data_dir.clone(),
        issuer: faucet_key.address.clone(),
        limit: Some(10),
    })
    .expect("issuer_assets");
    assert_eq!(issuer_assets_report.schema, "postfiat-issuer-assets-v1");
    assert_eq!(issuer_assets_report.asset_count, 1);
    assert_eq!(issuer_assets_report.assets[0].asset_id, asset_id);
    assert_eq!(issuer_assets_report.assets[0].outstanding_supply, 40);

    verify_blocks(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("asset batch replay verification");
    let finality = tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.clone(),
        tx_id: receipts[2].tx_id.clone(),
        audit_block_log: true,
    })
    .expect("asset tx finality");
    assert!(finality.confirmed);
    assert_eq!(finality.receipt_count, 3);

    let holder_history = account_tx(AccountTxQueryOptions {
        data_dir: data_dir.clone(),
        address: holder.clone(),
        from_height: Some(2),
        to_height: Some(2),
        limit: Some(10),
    })
    .expect("holder account_tx");
    assert_eq!(holder_history.row_count, 2);
    assert_eq!(
        holder_history.rows[0].transaction_kind,
        TRUST_SET_TRANSACTION_KIND
    );
    assert_eq!(
        holder_history.rows[1].transaction_kind,
        ISSUED_PAYMENT_TRANSACTION_KIND
    );
    assert_eq!(
        holder_history.rows[1].asset_id.as_deref(),
        Some(asset_id.as_str())
    );
    assert_eq!(
        holder_history.rows[1].issuer.as_deref(),
        Some(faucet_key.address.as_str())
    );
    assert_eq!(holder_history.rows[1].amount, 40);
    assert_eq!(holder_history.rows[1].accepted, Some(true));

    fs::remove_dir_all(data_dir).expect("cleanup asset batch test");
}

#[test]
fn asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset() {
    let data_dir = unique_test_dir("postfiat-asset-orchard-ingress-test");
    lifecycle_queries::init_with_genesis(
        data_dir.clone(),
        "validator-0".to_string(),
        pre_cutover_orchard_genesis("postfiat-local", 1),
    )
    .expect("init node");

    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let faucet_key = read_transfer_key_file(&data_dir, None).expect("faucet key");
    let holder_key_file = data_dir.join("asset-holder.key.json");
    let holder_key = write_test_master_key(&holder_key_file, [17u8; 32]);

    let ledger = store.read_ledger().expect("ledger");
    let funding = build_signed_transfer_for_key(
        &genesis,
        &ledger,
        &faucet_key,
        holder_key.address.clone(),
        ACCOUNT_RESERVE + 1_000,
        1,
    )
    .expect("fund holder transfer");
    let funding_batch = build_transaction_batch(&mempool_batch_domain(&genesis), vec![funding])
        .expect("funding batch")
        .batch;
    let funding_batch_file = data_dir.join("fund-holder-batch.json");
    write_batch_file(&funding_batch_file, &funding_batch).expect("write funding batch");
    let funding_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: funding_batch_file,
        certificate_file: None,
    })
    .expect("apply funding batch");
    assert!(funding_receipts[0].accepted, "{funding_receipts:?}");

    let ledger = store.read_ledger().expect("funded ledger");
    let create = signed_asset_transaction_for_test(
        &genesis,
        &ledger,
        &faucet_key.address,
        &faucet_key.public_key_hex,
        &faucet_key.private_key_hex,
        ASSET_CREATE_TRANSACTION_KIND,
        2,
        AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: faucet_key.address.clone(),
            code: "A651".to_string(),
            version: 1,
            precision: 6,
            display_name: "NAVCoin a651".to_string(),
            max_supply: Some(1_000),
            requires_authorization: false,
            freeze_enabled: true,
            clawback_enabled: false,
        }),
    );
    let mut dry_run_ledger = ledger.clone();
    assert!(execute_asset_transaction(&genesis, &mut dry_run_ledger, &create, 1).accepted);
    let asset_id = dry_run_ledger.asset_definitions[0].asset_id.clone();
    let trust_set = signed_asset_transaction_for_test(
        &genesis,
        &dry_run_ledger,
        &holder_key.address,
        &holder_key.public_key_hex,
        &holder_key.private_key_hex,
        TRUST_SET_TRANSACTION_KIND,
        1,
        AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: holder_key.address.clone(),
            issuer: faucet_key.address.clone(),
            asset_id: asset_id.clone(),
            limit: 100,
            authorized: false,
            frozen: false,
            reserve_paid: postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
        }),
    );
    assert!(execute_asset_transaction(&genesis, &mut dry_run_ledger, &trust_set, 1).accepted);
    let issue = signed_asset_transaction_for_test(
        &genesis,
        &dry_run_ledger,
        &faucet_key.address,
        &faucet_key.public_key_hex,
        &faucet_key.private_key_hex,
        ISSUED_PAYMENT_TRANSACTION_KIND,
        3,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: faucet_key.address.clone(),
            to: holder_key.address.clone(),
            issuer: faucet_key.address.clone(),
            asset_id: asset_id.clone(),
            amount: 40,
        }),
    );

    let setup_batch = postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
        &mempool_batch_domain(&genesis),
        Vec::new(),
        Vec::new(),
        vec![create.clone(), trust_set.clone(), issue.clone()],
    )
    .expect("asset setup batch")
    .batch;
    let setup_batch_file = data_dir.join("asset-setup-batch.json");
    write_batch_file(&setup_batch_file, &setup_batch).expect("write asset setup batch");
    let setup_receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file: setup_batch_file,
        certificate_file: None,
    })
    .expect("apply asset setup batch");
    assert!(
        setup_receipts.iter().all(|receipt| receipt.accepted),
        "{setup_receipts:?}"
    );
    let ledger_before_ingress = store.read_ledger().expect("ledger before ingress");
    assert_eq!(
        ledger_before_ingress
            .trustline_for_account_asset(&holder_key.address, &asset_id)
            .expect("holder trustline before ingress")
            .balance,
        40
    );
    assert_eq!(
        global_issued_asset_supply(
            &ledger_before_ingress,
            &store.read_shielded().expect("shielded before ingress"),
            &asset_id,
        )
        .expect("issued supply before ingress"),
        40
    );

    let ingress_file = data_dir.join("asset-orchard-ingress.json");
    let note_file = data_dir.join("asset-orchard-note.json");
    let ingress_report = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
        data_dir: data_dir.clone(),
        key_file: holder_key_file,
        asset_id: asset_id.clone(),
        amount: 17,
        fee: 0,
        note_seed_hex: Some(bytes_to_hex(&[23u8; 32])),
        encrypted_output_hex: None,
        ingress_file: ingress_file.clone(),
        note_file: note_file.clone(),
        overwrite: false,
    })
    .expect("create AssetOrchard ingress");
    assert_eq!(ingress_report.schema, ASSET_ORCHARD_INGRESS_REPORT_SCHEMA);
    assert_eq!(ingress_report.pool_id, ASSET_ORCHARD_POOL_ID_V1);
    assert_eq!(ingress_report.asset_id, asset_id);
    assert_eq!(ingress_report.amount, 17);
    assert!(ingress_report.burn_fee >= ingress_report.minimum_burn_fee);
    #[cfg(unix)]
    assert_private_asset_orchard_note_modes(&note_file);
    let reloaded_note: AssetOrchardWalletNote =
        read_json_file(&note_file, "AssetOrchard wallet note reload")
            .expect("reload AssetOrchard wallet note");
    assert_eq!(
        reloaded_note.output_commitment.as_hex(),
        ingress_report.output_commitment
    );

    let batch_file = data_dir.join("asset-orchard-ingress-batch.json");
    let batch = create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
        data_dir: data_dir.clone(),
        ingress_file,
        batch_file: batch_file.clone(),
    })
    .expect("create AssetOrchard ingress batch");
    let serialized_batch = serde_json::to_string(&batch).expect("serialize ingress batch");
    for forbidden in [
        "\"note\"",
        "\"commitment_opening\"",
        "\"diversifier\"",
        "\"g_d\"",
        "\"pk_d\"",
        "\"rho\"",
        "\"psi\"",
        "\"rcm\"",
        "\"nk\"",
        "\"rivk\"",
        "\"spend_auth_signing_key\"",
        "\"rseed\"",
        "\"value\"",
    ] {
        assert!(
            !serialized_batch.contains(forbidden),
            "pre-activation AssetOrchard ingress leaked field {forbidden}: {serialized_batch}"
        );
    }
    let Some(ShieldedAction::AssetOrchardIngressV2(ingress_payload)) = batch.actions.first() else {
        panic!("expected AssetOrchardIngressV2 batch action");
    };
    assert!(
            ingress_payload.commitment_opening.is_none(),
            "builder must omit commitment_opening while orchard_ingress_binding_v1_activation_height is unset"
        );

    let receipts = apply_shielded_batch(ApplyBatchOptions {
        data_dir: data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply AssetOrchard ingress batch");
    assert_eq!(receipts.len(), 1);
    assert!(receipts[0].accepted, "{receipts:?}");
    assert_eq!(receipts[0].code, "accepted");
    assert_eq!(receipts[0].fee_charged, ingress_report.burn_fee);

    let ledger_after_ingress = store.read_ledger().expect("ledger after ingress");
    assert_eq!(
        ledger_after_ingress
            .trustline_for_account_asset(&holder_key.address, &asset_id)
            .expect("holder trustline after ingress")
            .balance,
        23
    );
    let shielded_after = store.read_shielded().expect("shielded after ingress");
    let pool = shielded_after
        .orchard
        .as_ref()
        .filter(|pool| pool.pool_id == ASSET_ORCHARD_POOL_ID_V1)
        .expect("asset orchard pool");
    assert_eq!(pool.output_commitments.len(), 1);
    assert_eq!(pool.output_commitments[0], ingress_report.output_commitment);
    assert_eq!(pool.asset_orchard_outputs.len(), 1);
    assert_eq!(
        pool.asset_orchard_outputs[0].output_commitment,
        ingress_report.output_commitment
    );
    assert_eq!(pool.asset_orchard_balances.len(), 1);
    assert_eq!(pool.asset_orchard_balances[0].asset_id, asset_id);
    assert_eq!(pool.asset_orchard_balances[0].ingress_total, 17);
    assert_eq!(pool.asset_orchard_balances[0].egress_total, 0);
    assert_eq!(pool.asset_orchard_balances[0].live_total, 17);
    assert_eq!(
        global_issued_asset_supply(&ledger_after_ingress, &shielded_after, &asset_id)
            .expect("issued supply after ingress"),
        40,
        "private ingress must move custody without changing issued supply"
    );
    assert_eq!(pool.root_history.len(), 2);
    verify_shielded(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify shielded state after ingress");

    let egress_file = data_dir.join("asset-orchard-egress.json");
    let egress_report = create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
        data_dir: data_dir.clone(),
        note_file: note_file.clone(),
        to: holder_key.address.clone(),
        amount: Some(17),
        egress_file: egress_file.clone(),
        overwrite: false,
    })
    .expect("create AssetOrchard disclosed egress");
    assert_eq!(egress_report.schema, ASSET_ORCHARD_EGRESS_REPORT_SCHEMA);
    assert_eq!(egress_report.pool_id, ASSET_ORCHARD_POOL_ID_V1);
    assert_eq!(egress_report.to, holder_key.address);
    assert_eq!(egress_report.asset_id, asset_id);
    assert_eq!(egress_report.amount, 17);
    assert_eq!(
        egress_report.output_commitment,
        ingress_report.output_commitment
    );
    assert!(egress_report.verified);
    assert_eq!(
        egress_report.privacy,
        "disclosed_note_opening_whole_note_egress"
    );

    let egress_batch_file = data_dir.join("asset-orchard-egress-batch.json");
    let egress_batch = create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
        data_dir: data_dir.clone(),
        egress_file: egress_file.clone(),
        batch_file: egress_batch_file.clone(),
    })
    .expect("create AssetOrchard disclosed egress batch");
    let egress_payload = match egress_batch.actions.first() {
        Some(ShieldedAction::AssetOrchardEgressV1(payload)) => payload.clone(),
        other => panic!("expected AssetOrchard egress action, got {other:?}"),
    };

    let worker_count = 8;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(worker_count));
    let workers = (0..worker_count)
        .map(|_| {
            let barrier = barrier.clone();
            let data_dir = data_dir.clone();
            let egress_batch_file = egress_batch_file.clone();
            std::thread::spawn(move || {
                barrier.wait();
                apply_shielded_batch(ApplyBatchOptions {
                    data_dir,
                    batch_file: egress_batch_file,
                    certificate_file: None,
                })
            })
        })
        .collect::<Vec<_>>();
    let concurrent_results = workers
        .into_iter()
        .map(|worker| {
            worker
                .join()
                .expect("concurrent AssetOrchard egress worker")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        concurrent_results
            .iter()
            .filter_map(|result| result.as_ref().ok())
            .flatten()
            .filter(|receipt| receipt.accepted && receipt.code == "accepted")
            .count(),
        1,
        "exactly one concurrent egress may consume the note: {concurrent_results:?}"
    );
    assert!(
        concurrent_results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .all(|error| error.kind() == std::io::ErrorKind::AlreadyExists),
        "losing concurrent egresses must fail at ordered-batch idempotency: {concurrent_results:?}"
    );
    assert_eq!(
        concurrent_results
            .iter()
            .filter(|result| result.is_err())
            .count(),
        worker_count - 1,
        "every losing concurrent egress must reject: {concurrent_results:?}"
    );

    let ledger_after_egress = store.read_ledger().expect("ledger after egress");
    assert_eq!(
        ledger_after_egress
            .trustline_for_account_asset(&holder_key.address, &asset_id)
            .expect("holder trustline after egress")
            .balance,
        40
    );
    let shielded_after_egress = store.read_shielded().expect("shielded after egress");
    let pool_after_egress = shielded_after_egress
        .orchard
        .as_ref()
        .filter(|pool| pool.pool_id == ASSET_ORCHARD_POOL_ID_V1)
        .expect("asset orchard pool after egress");
    assert!(
        pool_after_egress.is_nullified(&egress_report.nullifier),
        "egress nullifier was not recorded"
    );
    assert_eq!(pool_after_egress.asset_orchard_balances.len(), 1);
    assert_eq!(
        pool_after_egress.asset_orchard_balances[0].asset_id,
        asset_id
    );
    assert_eq!(
        pool_after_egress.asset_orchard_balances[0].ingress_total,
        17
    );
    assert_eq!(pool_after_egress.asset_orchard_balances[0].egress_total, 17);
    assert_eq!(pool_after_egress.asset_orchard_balances[0].live_total, 0);
    assert_eq!(
        global_issued_asset_supply(&ledger_after_egress, &shielded_after_egress, &asset_id,)
            .expect("issued supply after egress"),
        40,
        "private egress must move custody without changing issued supply"
    );
    verify_shielded(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("verify shielded state after egress");

    let mut duplicate_ledger = ledger_after_egress.clone();
    let mut duplicate_shielded = shielded_after_egress.clone();
    let duplicate_receipt = apply_asset_orchard_egress_action_to_state(
        &genesis,
        &mut duplicate_ledger,
        &mut duplicate_shielded,
        &egress_payload,
        1,
        AssetExecutionCompatibility::strict(),
    )
    .expect("duplicate egress apply");
    assert!(!duplicate_receipt.accepted);
    assert_eq!(duplicate_receipt.code, "duplicate_nullifier");

    let snapshot_dir = data_dir.with_extension("issued-snapshot");
    let restored_dir = data_dir.with_extension("issued-restored");
    let source_status = status(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("issued source status before snapshot");
    let snapshot = export_snapshot(SnapshotExportOptions {
        data_dir: data_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
    })
    .expect("export issued-custody snapshot");
    assert_eq!(snapshot.state_root, source_status.state_root);
    let restored = import_snapshot(SnapshotImportOptions {
        data_dir: restored_dir.clone(),
        snapshot_dir: snapshot_dir.clone(),
        node_id: Some("issued-snapshot-restored".to_string()),
    })
    .expect("restore issued-custody snapshot");
    assert_eq!(restored.state_root, source_status.state_root);
    let restored_store = NodeStore::new(&restored_dir);
    assert_eq!(
        global_issued_asset_supply(
            &restored_store
                .read_ledger()
                .expect("restored issued ledger"),
            &restored_store
                .read_shielded()
                .expect("restored issued shielded state"),
            &asset_id,
        )
        .expect("restored issued supply"),
        40,
        "snapshot restore must preserve issued supply across public and private custody"
    );
    verify_blocks(NodeOptions {
        data_dir: restored_dir.clone(),
    })
    .expect("restored issued snapshot must replay exactly");

    fs::remove_dir_all(data_dir).expect("cleanup asset orchard ingress test");
    fs::remove_dir_all(snapshot_dir).expect("cleanup issued snapshot");
    fs::remove_dir_all(restored_dir).expect("cleanup restored issued snapshot");
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn guarded_historical_issued_ingress_requires_its_signed_delivery() {
    use postfiat_rpc_sdk::root_accounts::{
        approve_business, sign_control, sign_root_unsigned, Domain, EverydayBackup, Operation,
        RootBackup,
    };
    use postfiat_types::root_accounts::{ChainHash, EVERYDAY};

    let hash = ChainHash::Sha3_384;
    let mut genesis = Genesis::new_with_validator_count("postfiat-historical-asset-ingress", 1);
    genesis.root_account_hash = Some(hash);
    let digest = genesis_hash(&genesis);
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        protocol_version: genesis.protocol_version,
        genesis: hex_to_bytes(&digest).unwrap().try_into().unwrap(),
        chain_hash: hash,
    };
    let root = RootBackup::generate(&domain).unwrap();
    let day = EverydayBackup::generate().unwrap();
    let owner = root.address.to_string();
    let issuer = RootBackup::generate(&domain).unwrap().address.to_string();
    let mut ledger = LedgerState::new(vec![Account::new(owner.clone(), 100_000, None)]);
    ledger.everyday_key_owners = Some(Default::default());
    let mut consent = day.consent(&domain, root.address, 0).unwrap();
    consent.initial_limit = Some(0);
    let signed = sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 2000).unwrap();
    let receipt = execute_asset_transaction(
        &genesis,
        &mut ledger,
        &serde_json::from_slice(&signed).unwrap(),
        1,
    );
    assert!(receipt.accepted, "{receipt:?}");
    let definition = AssetDefinition::new(&domain.chain_id, issuer.clone(), "ARCH", 1, 6).unwrap();
    let asset = definition.asset_id.clone();
    ledger.asset_definitions.push(definition);
    let mut line = postfiat_types::TrustLine::new(
        &owner,
        &issuer,
        &asset,
        100,
        postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
    )
    .unwrap();
    line.balance = 20;
    ledger.trustlines.push(line);

    let chain = asset_orchard_domain_genesis_hash(&digest).unwrap();
    let wallet_note = build_asset_orchard_wallet_note(
        &domain.chain_id,
        chain,
        domain.protocol_version,
        &asset,
        20,
        &bytes_to_hex(&[39; 32]),
    )
    .unwrap();
    let encrypted_output = bytes_to_hex(
        &encrypt_asset_orchard_wallet_note(
            &domain.chain_id,
            chain,
            domain.protocol_version,
            &wallet_note,
        )
        .unwrap()
        .to_bytes()
        .unwrap(),
    );
    let output_commitment = wallet_note.output_commitment.as_hex().to_string();
    let note = asset_orchard_ingress_note_from_public(&wallet_note.note);
    let pool = ASSET_ORCHARD_POOL_ID_V1;
    let delivery = postfiat_types::historical_asset_orchard_delivery(
        hash,
        pool,
        &asset,
        20,
        &output_commitment,
        &encrypted_output,
        &note,
    );
    let burn = AssetTransactionOperation::AssetBurn(AssetBurnOperation {
        orchard_delivery: Some(delivery),
        owner: owner.clone(),
        issuer,
        asset_id: asset.clone(),
        amount: 20,
    });
    let mut tx = crate::storage_commit::quote_asset_for_scheme(
        &genesis,
        EVERYDAY,
        owner.clone(),
        2000,
        2,
        burn,
    )
    .unwrap()
    .unsigned;
    approve_business(&day, &mut tx, 1).unwrap();
    let burn_transaction =
        serde_json::from_slice(&sign_root_unsigned(&root, &domain, tx).unwrap()).unwrap();
    let payload = AssetOrchardIngressActionPayload {
        burn_transaction,
        pool_id: pool.into(),
        asset_id: asset,
        amount: 20,
        output_commitment,
        encrypted_output,
        note,
    };
    let apply = |payload, archive| {
        let batch = build_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV1(payload)],
        )
        .unwrap();
        assert!(reject_live_legacy_cleartext_shielded_actions(&batch).is_err());
        let mut trial = ledger.clone();
        let mut pool = ShieldedState::empty();
        let receipts = execute_shielded_batch(
            &genesis,
            &mut trial,
            &mut pool,
            &batch,
            2,
            AssetExecutionCompatibility::strict(),
            false,
            None,
            &GovernanceState::new(1),
            archive,
        );
        (receipts.into_iter().next().unwrap(), trial, pool)
    };
    let (live, trial, pool) = apply(payload.clone(), false);
    assert_eq!(live.code, "asset_orchard_ingress_v1_privacy_disabled");
    assert_eq!(trial, ledger);
    assert_eq!(pool, ShieldedState::empty());
    let mut changed = payload.clone();
    changed.encrypted_output.replace_range(
        ..2,
        if changed.encrypted_output.starts_with("00") {
            "01"
        } else {
            "00"
        },
    );
    let (refusal, trial, pool) = apply(changed, true);
    assert!(!refusal.accepted && refusal.fee_charged == 0, "{refusal:?}");
    assert_eq!(trial, ledger);
    assert_eq!(pool, ShieldedState::empty());
    let (receipt, trial, pool) = apply(payload, true);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        trial.account(&owner).unwrap().balance,
        ledger.account(&owner).unwrap().balance - 2000
    );
    assert_eq!(pool.asset_orchard_balances()[0].live_total, 20);
    assert_eq!(
        trial
            .account(&owner)
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap()
            .spending
            .used,
        0
    );
}
