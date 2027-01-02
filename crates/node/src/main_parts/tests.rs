include!("tests/transport_batch_payload_tests.rs");
include!("tests/rpc_serve_request_tests.rs");
include!("tests/validator_signer_socket_tests.rs");
include!("tests/rpc_child_exe_tests.rs");
include!("tests/private_action_six_validator_tests.rs");
include!("tests/pq_payment_local_chain_tests.rs");
include!("tests/pq_payment_rehearsal_tests.rs");
#[cfg(test)]
#[path = "tests/pq_rehearsal_inventory.rs"]
mod pq_rehearsal_inventory;
#[cfg(test)]
#[path = "tests/pq_rehearsal_issue.rs"]
mod pq_rehearsal_issue;
include!("tests/private_action_proof_six_validator_tests.rs");
include!("tests/private_action_pricing_six_validator_tests.rs");
include!("tests/validator_set_change_tests.rs");
include!("tests/pftl_uniswap_export_rotation_tests.rs");
include!("tests/pftl_uniswap_export_receipt_tests.rs");
include!("tests/quorum_delivery_six_validator_tests.rs");

#[test]
fn fastpay_recovery_governance_commands_reach_their_cli_handler() {
    let bootstrap = run_cli(vec![
        "fastpay-recovery-governance-bootstrap".to_string(),
    ])
    .expect_err("missing bootstrap flags must fail");
    assert_eq!(bootstrap, "missing --validators");

    let assemble = run_cli(vec![
        "fastpay-recovery-governance-bootstrap-assemble".to_string(),
    ])
    .expect_err("missing assembly flags must fail");
    assert_eq!(assemble, "missing --payload-file");

    let prepare = run_cli(vec![
        "fastpay-committee-prepare".to_string(),
        "--valid-from".to_string(),
        "soon".to_string(),
    ])
    .expect_err("a non-numeric height must fail");
    assert_eq!(prepare, "--valid-from must be a u64");

    let slot = run_cli(vec![
        "fastpay-committee-prepare".to_string(),
        "--verify-batch".to_string(),
        "batch.json".to_string(),
        "--proposal-slot".to_string(),
        "next".to_string(),
    ])
    .expect_err("a non-numeric proposal slot must fail");
    assert_eq!(slot, "--proposal-slot must be a u64");

    let empty = std::env::temp_dir().join(format!(
        "postfiat-fastpay-committee-check-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&empty).unwrap();
    let check = run_cli(vec![
        "fastpay-committee-check".to_string(),
        "--data-dir".to_string(),
        empty.display().to_string(),
    ])
    .expect_err("a data directory without a chain must fail");
    let _ = std::fs::remove_dir_all(&empty);
    assert!(
        check.starts_with("fastpay-committee-check failed:"),
        "{check}"
    );

    let control = run_cli(vec![
        "fastswap-control-prepare".to_string(),
        "--control-file".to_string(),
        "unused.json".to_string(),
        "--kind".to_string(),
        "activate-committee".to_string(),
        "--epoch".to_string(),
        "two".to_string(),
    ])
    .expect_err("a non-numeric epoch must fail");
    assert_eq!(control, "--epoch must be a u64");
    for (command, missing) in [
        ("fastswap-control-vote-sign", "missing --control-file"),
        ("fastlane-submission-fee-sign", "missing --fastlane-primary-file"),
        ("fastswap-control-assemble", "missing --control-file"),
    ] {
        assert_eq!(run_cli(vec![command.to_string()]).unwrap_err(), missing);
    }
}

#[test]
fn fastswap_store_migrate_reaches_its_offline_handler() {
    let args = |extra: &[&str]| {
        std::iter::once("fastswap-store-migrate")
            .chain(extra.iter().copied())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(run_cli(args(&[])).unwrap_err(), "missing --data-dir");
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-fastswap-store-migrate-cli-{}",
        std::process::id()
    ));
    let data = data_dir.to_str().expect("utf-8 path");
    let missing = run_cli(args(&["--data-dir", data, "--dry-run"])).unwrap_err();
    assert!(missing.starts_with("fastswap-store-migrate refused:"), "{missing}");
    std::fs::create_dir_all(data_dir.join("fastswap-v1")).expect("store dir");
    run_cli(args(&["--data-dir", data, "--dry-run"])).expect("dry run of an empty store");
    run_cli(args(&["--data-dir", data])).expect("nothing to convert");
    std::fs::remove_dir_all(&data_dir).expect("cleanup");
}

#[test]
fn fastswap_committee_migrate_reaches_its_offline_handler() {
    let args = |extra: &[&str]| {
        std::iter::once("fastswap-committee-migrate")
            .chain(extra.iter().copied())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(run_cli(args(&[])).unwrap_err(), "missing --data-dir");
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-fastswap-committee-migrate-cli-{}",
        std::process::id()
    ));
    let data = data_dir.to_str().expect("utf-8 path");
    assert_eq!(
        run_cli(args(&["--data-dir", data])).unwrap_err(),
        "missing --committee-file"
    );
    let missing = run_cli(args(&[
        "--data-dir",
        data,
        "--committee-file",
        "c.json",
        "--anchor-file",
        "a.json",
        "--dry-run",
    ]))
    .unwrap_err();
    assert!(
        missing.starts_with("fastswap-committee-migrate refused: FastSwap store")
            && missing.ends_with("does not exist"),
        "{missing}"
    );
}

#[test]
fn storage_activation_and_cancellation_commands_reach_their_cli_handlers() {
    let activation_template = run_cli(vec!["storage-activation-template".to_string()])
        .expect_err("missing activation height must fail in the command handler");
    assert_eq!(activation_template, "missing --activation-height");

    let activation_authorize = run_cli(vec!["storage-activation-ratify".to_string()])
        .expect_err("missing activation record must fail in the command handler");
    assert_eq!(activation_authorize, "missing --record-file");

    let activation_batch = run_cli(vec!["storage-activation-batch".to_string()])
        .expect_err("missing activation record must fail in the command handler");
    assert_eq!(activation_batch, "missing --record-file");

    let cancellation_template = run_cli(vec!["storage-cancellation-template".to_string()])
        .expect_err("missing activation ID must fail in the command handler");
    assert_eq!(cancellation_template, "missing --activation-id");

    let cancellation_authorize =
        run_cli(vec!["storage-cancellation-ratify".to_string()])
            .expect_err("missing cancellation record must fail in the command handler");
    assert_eq!(cancellation_authorize, "missing --record-file");

    let cancellation_batch = run_cli(vec!["storage-cancellation-batch".to_string()])
        .expect_err("missing cancellation record must fail in the command handler");
    assert_eq!(cancellation_batch, "missing --record-file");
}

#[test]
fn storage_backend_configuration_requires_offline_and_comparison_acknowledgements() {
    let offline = run_cli(vec!["storage-backend-configure".to_string()])
        .expect_err("backend selection without an offline confirmation must fail");
    assert_eq!(
        offline,
        "storage-backend-configure requires --offline-confirmed after every process using the data directory has been stopped"
    );

    let unsafe_ack = run_cli(vec![
        "storage-backend-configure".to_string(),
        "--offline-confirmed".to_string(),
        "--mode".to_string(),
        "legacy-jsonl".to_string(),
    ])
    .expect_err("comparison selection without unsafe acknowledgement must fail");
    assert_eq!(
        unsafe_ack,
        "legacy-jsonl and bounded-jsonl require --unsafe-comparison-mode and are permitted only on disposable offline qualification clones"
    );
}

#[test]
fn tx_latency_corpus_command_reaches_its_cli_handler() {
    let error = run_cli(vec!["tx-latency-corpus-create".to_string()])
        .expect_err("missing corpus flags must fail in its command handler");
    assert_eq!(error, "missing --data-dir");
}

#[test]
fn tx_latency_signed_transfer_corpus_is_bounded_and_exactly_indexed() {
    let data_dir = std::env::temp_dir().join(format!(
        "postfiat-tx-latency-corpus-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-tx-latency-corpus".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize corpus fixture");
    let faucet = faucet_key(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("read corpus faucet");
    let quote = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: faucet.address.clone(),
        to: faucet.address.clone(),
        amount: 10,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .expect("quote corpus transfer");
    let signed = wallet_sign_transfer(WalletSignTransferOptions {
        key_file: data_dir.join(postfiat_node::FAUCET_KEY_FILE),
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        to: quote.to,
        amount: quote.amount,
        fee: quote.minimum_fee,
        sequence: quote.sequence,
    })
    .expect("sign corpus transfer");
    let corpus_path = data_dir.join("signed-transfer-corpus.json");
    let corpus = TxLatencySignedTransferCorpusV1 {
        schema: TX_LATENCY_SIGNED_TRANSFER_CORPUS_SCHEMA.to_string(),
        transfers: vec![signed.clone()],
    };
    let bytes = serde_json::to_vec_pretty(&corpus).expect("serialize corpus");
    std::fs::write(&corpus_path, &bytes).expect("write corpus");

    let (loaded, sha256) = tx_latency_read_signed_transfer_corpus(
        &corpus_path,
        0,
        1,
        &faucet.address,
        &faucet.address,
        10,
    )
    .expect("read exact corpus");
    assert_eq!(loaded, vec![signed]);
    assert_eq!(sha256, tx_latency_sha256_hex(&bytes));
    let error = tx_latency_read_signed_transfer_corpus(
        &corpus_path,
        1,
        1,
        &faucet.address,
        &faucet.address,
        10,
    )
    .expect_err("out-of-range corpus slice must fail");
    assert!(error.contains("range 1..2 exceeds 1"), "{error}");

    std::fs::remove_dir_all(data_dir).expect("remove corpus fixture");
}

#[test]
fn ordered_history_index_rebuild_requires_explicit_offline_confirmation() {
    let error = run_cli(vec!["ordered-history-index-rebuild".to_string()])
        .expect_err("rebuild without an offline confirmation must fail");
    assert_eq!(
        error,
        "ordered-history-index-rebuild requires --offline-confirmed after every process using the data directory has been stopped"
    );
}

#[test]
fn storage_integrity_migration_requires_explicit_offline_confirmation() {
    let error = run_cli(vec!["storage-integrity-migrate-legacy".to_string()])
        .expect_err("migration without an offline confirmation must fail");
    assert_eq!(
        error,
        "storage-integrity-migrate-legacy requires --offline-confirmed after every process using the data directory has been stopped"
    );
}

#[test]
fn transactional_storage_rebuild_requires_explicit_offline_confirmation() {
    let error = run_cli(vec!["storage-rebuild-transactional".to_string()])
        .expect_err("rebuild without an offline confirmation must fail");
    assert_eq!(
        error,
        "storage-rebuild-transactional requires --offline-confirmed after every process using the data directory has been stopped"
    );
}

/// `ratify-consensus-v2-timeout-qc-merge-activation-height` builds the
/// governed amendment that switches on the merged timeout-QC rule.
#[test]
fn consensus_v2_timeout_qc_merge_activation_cli_builds_the_governed_amendment() {
    let root = std::env::temp_dir().join(format!(
        "postfiat-timeout-qc-merge-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos()
    ));
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-timeout-qc-merge-cli".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize timeout-QC merge CLI fixture");
    for (flag, value) in [
        ("--height", "7"),
        ("--consensus-v2-timeout-qc-merge-activation-height", "9"),
    ] {
        let amendment_file = root.join(format!("timeout-qc-merge-{value}.json"));
        run_cli(vec![
            "ratify-consensus-v2-timeout-qc-merge-activation-height".to_string(),
            "--data-dir".to_string(),
            data_dir.display().to_string(),
            "--validators".to_string(),
            "validator-0".to_string(),
            flag.to_string(),
            value.to_string(),
            "--amendment-file".to_string(),
            amendment_file.display().to_string(),
        ])
        .expect("build timeout-QC merge activation amendment through CLI");
        let amendment: postfiat_types::GovernanceAmendment = serde_json::from_slice(
            &std::fs::read(&amendment_file).expect("read timeout-QC merge amendment"),
        )
        .expect("parse timeout-QC merge amendment");
        assert_eq!(
            amendment.kind,
            postfiat_types::GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT
        );
        assert_eq!(amendment.value.to_string(), value);
    }
    let _ = std::fs::remove_dir_all(root);
}

/// `ratify-external-lane-export-root-activation-height` builds the governed
/// export-root amendment under either height flag; the governed round itself
/// is `external_lane_export_root_ratify_command_activates_the_root_at_its_height`.
#[test]
fn external_lane_export_root_activation_cli_builds_the_governed_amendment() {
    let root = std::env::temp_dir().join(format!(
        "postfiat-export-root-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos()
    ));
    let data_dir = root.join("node");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-export-root-cli".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize export-root CLI fixture");
    for (flag, value) in [
        ("--height", "7"),
        ("--external-lane-export-root-activation-height", "9"),
    ] {
        let amendment_file = root.join(format!("export-root-{value}.json"));
        run_cli(vec![
            "ratify-external-lane-export-root-activation-height".to_string(),
            "--data-dir".to_string(),
            data_dir.display().to_string(),
            "--validators".to_string(),
            "validator-0".to_string(),
            flag.to_string(),
            value.to_string(),
            "--amendment-file".to_string(),
            amendment_file.display().to_string(),
        ])
        .expect("build export-root activation amendment through CLI");
        let amendment: postfiat_types::GovernanceAmendment = serde_json::from_slice(
            &std::fs::read(&amendment_file).expect("read export-root amendment"),
        )
        .expect("parse export-root amendment");
        assert_eq!(
            amendment.kind,
            postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT
        );
        assert_eq!(amendment.value.to_string(), value);
        assert_eq!(amendment.support, ["validator-0"]);
    }
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(test)]
mod replicated_state_activation_cli_tests {
    include!("tests/replicated_state_activation_cli_tests.rs");
}

#[cfg(test)]
mod market_ops_replay_cli_tests {
}

#[test]
fn operator_attestation_commands_reach_their_cli_handler() {
    let root = std::env::temp_dir().join(format!(
        "postfiat-operator-attestation-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("create fixture root");
    let path = |name: &str| root.join(name).to_str().expect("utf-8 path").to_string();
    let fingerprint = "ab".repeat(32);
    let args = |items: &[&str]| {
        items
            .iter()
            .map(|item| item.to_string())
            .collect::<Vec<_>>()
    };
    run_cli(args(&[
        "operator-onboarding-keygen",
        "--validator-id",
        "validator-0",
        "--master-key-file",
        &path("master.json"),
        "--validator-key-file",
        &path("validator.json"),
    ]))
    .expect("generate onboarding keys");
    run_cli(args(&[
        "operator-attestation-create",
        "--master-key-file",
        &path("master.json"),
        "--validator-id",
        "validator-0",
        "--onboarding-challenge-id",
        &fingerprint,
        "--operator",
        "test-operator",
        "--observed-at",
        "2026-10-17T00:00:00Z",
        "--kind",
        "host",
        "--host-fingerprint",
        &fingerprint,
        "--host-admin-fingerprint",
        &fingerprint,
        "--output",
        &path("host.json"),
    ]))
    .expect("create the host-control attestation");
    run_cli(args(&[
        "operator-attestation-verify",
        "--attestation-file",
        &path("host.json"),
    ]))
    .expect("verify the host-control attestation");
    std::fs::remove_dir_all(root).expect("remove fixture root");
}

#[cfg(test)]
fn certified_asset_ops_fixture(label: &str) -> (PathBuf, Vec<String>) {
    let root = std::env::temp_dir().join(format!(
        "postfiat-certified-asset-ops-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    let data_dir = root.join("data");
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-certified-asset-ops".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("initialize certified asset ops fixture");
    let faucet = faucet_key(NodeOptions {
        data_dir: data_dir.clone(),
    })
    .expect("read fixture faucet");
    let key_file = data_dir.join(postfiat_node::FAUCET_KEY_FILE);
    let operations = ["AAA", "BBB"]
        .iter()
        .enumerate()
        .map(|(index, code)| {
            serde_json::json!({
                "label": format!("op{index}"),
                "source": faucet.address,
                "key_file": key_file,
                "operation": {
                    "operation": "asset_create",
                    "issuer": faucet.address,
                    "code": code,
                    "version": 1,
                    "precision": 6,
                },
            })
        })
        .collect::<Vec<_>>();
    let ops_file = root.join("ops.json");
    std::fs::write(
        &ops_file,
        serde_json::to_vec(&serde_json::json!({ "operations": operations })).expect("ops json"),
    )
    .expect("write ops file");
    let args = [
        "pftl-submit-certified-asset-ops",
        "--data-dir",
        data_dir.to_str().expect("utf-8 path"),
        "--topology",
        root.join("topology.json").to_str().expect("utf-8 path"),
        "--key-file",
        data_dir
            .join(VALIDATOR_KEYS_FILE)
            .to_str()
            .expect("utf-8 path"),
        "--ops-file",
        ops_file.to_str().expect("utf-8 path"),
        "--artifact-dir",
        root.join("artifacts").to_str().expect("utf-8 path"),
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    (root, args)
}

#[test]
fn certified_asset_ops_refuses_a_short_max_transactions_before_submitting() {
    let (root, mut args) = certified_asset_ops_fixture("max-transactions");
    args.extend(["--max-transactions".to_string(), "1".to_string()]);
    let error = run_cli(args).expect_err("one transaction cannot carry two operations");
    assert_eq!(
        error,
        "--max-transactions 1 is smaller than operation count 2"
    );
    let after = status(NodeOptions {
        data_dir: root.join("data"),
    })
    .expect("fixture status");
    assert_eq!(after.mempool_pending, 0, "a refused run must not submit");
    assert!(!root.join("artifacts").join("op0").exists());
    std::fs::remove_dir_all(root).expect("remove fixture");
}

#[test]
fn certified_asset_ops_refuses_prepare_only_with_batch_only_before_overwriting() {
    let (root, mut args) = certified_asset_ops_fixture("mode-conflict");
    let artifact_dir = root.join("artifacts");
    std::fs::create_dir_all(&artifact_dir).expect("create artifact dir");
    std::fs::write(artifact_dir.join("earlier-run.json"), b"{}").expect("write earlier run");
    args.extend(
        ["--overwrite", "--prepare-only", "--batch-only"]
            .into_iter()
            .map(str::to_string),
    );
    let error = run_cli(args).expect_err("the two modes conflict");
    assert_eq!(
        error,
        "--prepare-only and --batch-only cannot be used together"
    );
    assert!(
        artifact_dir.join("earlier-run.json").is_file(),
        "a refused run must not clear the artifact dir"
    );
    std::fs::remove_dir_all(root).expect("remove fixture");
}

#[test]
fn cli_init_and_faucet_release_gate_behave_as_specified() {
    let root = std::env::temp_dir().join(format!(
        "postfiat-cli-init-faucet-gate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos()
    ));
    let data_dir = root.join("validator-0");
    let data_dir_str = data_dir.to_str().expect("utf-8 data_dir");
    let conflict = run_cli(vec![
        "init".to_string(),
        "--data-dir".to_string(),
        data_dir_str.to_string(),
        "--faucet-key-output".to_string(),
        root.join("k.json").to_str().expect("utf-8").to_string(),
        "--faucet-account-file".to_string(),
        root.join("a.json").to_str().expect("utf-8").to_string(),
    ])
    .expect_err("mutually exclusive faucet flags must fail");
    assert!(conflict.contains("--faucet-key-output") && conflict.contains("--faucet-account-file"));
    assert!(!data_dir.exists());

    let plain_init = run_cli(vec![
        "init".to_string(),
        "--data-dir".to_string(),
        data_dir_str.to_string(),
        "--chain-id".to_string(),
        "postfiat-cli-e2".to_string(),
        "--node-id".to_string(),
        "validator-0".to_string(),
        "--validators".to_string(),
        "1".to_string(),
    ])
    .expect_err("plain cli init without faucet flags must fail");
    assert!(
        plain_init.contains("--faucet-key-output") && plain_init.contains("--faucet-account-file")
    );
    assert!(!data_dir.exists());

    let plain_cv2 = run_cli(vec![
        "init-consensus-v2".to_string(),
        "--data-dir".to_string(),
        data_dir_str.to_string(),
        "--chain-id".to_string(),
        "postfiat-cli-e2".to_string(),
        "--node-id".to_string(),
        "validator-0".to_string(),
        "--validators".to_string(),
        "1".to_string(),
        "--activation-height".to_string(),
        "1".to_string(),
    ])
    .expect_err("plain cli init-consensus-v2 without faucet flags must fail");
    assert!(
        plain_cv2.contains("--faucet-key-output") && plain_cv2.contains("--faucet-account-file")
    );
    assert!(!data_dir.exists());

    let outside_key = root.join("faucet_key.json");
    let outside_key_str = outside_key.to_str().expect("utf-8 outside_key");
    run_cli(vec![
        "init".to_string(),
        "--data-dir".to_string(),
        data_dir_str.to_string(),
        "--chain-id".to_string(),
        "postfiat-cli-e2".to_string(),
        "--node-id".to_string(),
        "validator-0".to_string(),
        "--validators".to_string(),
        "1".to_string(),
        "--faucet-key-output".to_string(),
        outside_key_str.to_string(),
    ])
    .expect("cli init with --faucet-key-output outside data_dir");
    assert!(data_dir.join("faucet_account.json").is_file());
    assert!(outside_key.is_file());
    assert!(std::fs::symlink_metadata(data_dir.join("faucet_key.json")).is_err());

    #[cfg(not(debug_assertions))]
    {
        let cli_err = run_cli(vec![
            "faucet".to_string(),
            "--data-dir".to_string(),
            data_dir_str.to_string(),
        ])
        .expect_err("release cli must exclude faucet");
        assert_eq!(cli_err, "unknown command `faucet`");

        let rpc_err = run_rpc(&[
            "--method".to_string(),
            "faucet".to_string(),
            "--data-dir".to_string(),
            data_dir_str.to_string(),
        ])
        .expect_err("release rpc must exclude faucet");
        assert_eq!(rpc_err, "unknown rpc method `faucet`");

        assert!(FAUCET_USAGE_LINE.is_empty());
        assert!(!TRANSFER_USAGE_LINES.contains("[--key-file PATH]"));

        // Plant a stray key inside data_dir to verify release commands never
        // fall back to it and reject --key-file paths inside data_dir.
        let stray_key = data_dir.join("faucet_key.json");
        std::fs::copy(&outside_key, &stray_key).expect("copy stray faucet key");
        let recipient = "pf0000000000000000000000000000000000000001";
        let batch_file = root.join("release-check.batch.json");
        let batch_file_str = batch_file.to_str().expect("utf-8 batch_file");

        for cmd in ["transfer", "batch-transfer", "mempool-submit-transfer"] {
            let missing_err = parse_transfer_key_file(&[], cmd, &data_dir)
                .expect_err("release transfer parser must require --key-file");
            assert!(missing_err.contains("--key-file"));

            let inside_err = parse_transfer_key_file(
                &[
                    "--key-file".to_string(),
                    stray_key.to_str().expect("utf-8 stray_key").to_string(),
                ],
                cmd,
                &data_dir,
            )
            .expect_err("release transfer parser must reject key inside data_dir");
            assert!(inside_err.contains("outside validator data directory"));
        }

        let batch_err = run_cli(vec![
            "batch-transfer".to_string(),
            "--data-dir".to_string(),
            data_dir_str.to_string(),
            "--to".to_string(),
            recipient.to_string(),
            "--amount".to_string(),
            "1000".to_string(),
            "--batch-file".to_string(),
            batch_file_str.to_string(),
        ])
        .expect_err("release batch-transfer without --key-file must fail");
        assert!(batch_err.contains("--key-file"));

        let mempool_err = run_cli(vec![
            "mempool-submit-transfer".to_string(),
            "--data-dir".to_string(),
            data_dir_str.to_string(),
            "--to".to_string(),
            recipient.to_string(),
            "--amount".to_string(),
            "1000".to_string(),
        ])
        .expect_err("release mempool-submit-transfer without --key-file must fail");
        assert!(mempool_err.contains("--key-file"));

        let lib_transfer_err = transfer(TransferOptions {
            data_dir: data_dir.clone(),
            key_file: None,
            to: recipient.to_string(),
            amount: 1000,
        })
        .expect_err("release library transfer without key_file must fail");
        assert_eq!(lib_transfer_err.kind(), std::io::ErrorKind::InvalidInput);

        run_cli(vec![
            "batch-transfer".to_string(),
            "--data-dir".to_string(),
            data_dir_str.to_string(),
            "--key-file".to_string(),
            outside_key_str.to_string(),
            "--to".to_string(),
            recipient.to_string(),
            "--amount".to_string(),
            "1000".to_string(),
            "--batch-file".to_string(),
            batch_file_str.to_string(),
        ])
        .expect("release batch-transfer with outside --key-file must succeed");
        assert!(batch_file.is_file());
    }

    #[cfg(debug_assertions)]
    {
        assert!(FAUCET_USAGE_LINE.contains("postfiat-node faucet"));
        assert!(TRANSFER_USAGE_LINES.contains("[--key-file PATH]"));
        let missing_val = parse_transfer_key_file(
            &["--key-file".to_string()],
            "batch-transfer",
            &data_dir,
        )
        .expect_err("--key-file without value must fail in debug builds");
        assert!(missing_val.contains("missing value for --key-file"));
    }

    let _ = std::fs::remove_dir_all(root);
}
