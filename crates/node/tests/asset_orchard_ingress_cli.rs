use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use postfiat_crypto_provider::{
    address_from_public_key, bytes_to_hex, hex_to_bytes, ml_dsa_65_keygen, ml_dsa_65_sign,
    ML_DSA_65_ALGORITHM,
};
use postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE;
use postfiat_node::{
    apply_batch, asset_fee_quote, create_mempool_batch, create_transfer_batch, init,
    submit_signed_asset_transaction_json_to_mempool, ApplyBatchOptions, AssetFeeQuoteOptions,
    AssetOrchardIngressReport, BatchTransferOptions, DevKeyFile, InitOptions, MempoolBatchOptions,
    SignedAssetTransactionJsonSubmitOptions, FAUCET_KEY_FILE,
};
use postfiat_privacy_orchard::AssetOrchardWalletNote;
use postfiat_storage::NodeStore;
use postfiat_types::{
    AssetCreateOperation, AssetTransactionOperation, IssuedPaymentOperation,
    SignedAssetTransaction, TrustSetOperation, UnsignedAssetTransaction, ADDRESS_NAMESPACE,
};

struct TempFixture {
    root: PathBuf,
    data_dir: PathBuf,
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.data_dir, fs::Permissions::from_mode(0o755));
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn dev_key() -> DevKeyFile {
    let key_pair = ml_dsa_65_keygen().expect("ML-DSA-65 key pair");
    DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: address_from_public_key(&key_pair.public_key),
        public_key_hex: bytes_to_hex(&key_pair.public_key),
        private_key_hex: bytes_to_hex(&key_pair.private_key),
    }
}

fn write_private(path: &Path, contents: String) {
    fs::write(path, contents).expect("write private file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    }
}

fn apply(data_dir: &Path, batch: &Path, label: &str) {
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file: batch.to_path_buf(),
        certificate_file: None,
    })
    .unwrap_or_else(|error| panic!("apply {label}: {error}"));
    assert!(
        !receipts.is_empty() && receipts.iter().all(|receipt| receipt.accepted),
        "{label} rejected: {receipts:?}"
    );
}

fn fund(data_dir: &Path, address: &str, label: &str) {
    let batch = data_dir.join(format!("{label}.batch.json"));
    create_transfer_batch(BatchTransferOptions {
        data_dir: data_dir.to_path_buf(),
        key_file: Some(data_dir.join(FAUCET_KEY_FILE)),
        to: address.to_string(),
        amount: 1_000_000,
        batch_file: batch.clone(),
    })
    .unwrap_or_else(|error| panic!("fund {label}: {error}"));
    apply(data_dir, &batch, label);
}

fn asset_operation(
    data_dir: &Path,
    signer: &DevKeyFile,
    operation: AssetTransactionOperation,
    label: &str,
) {
    let quote = asset_fee_quote(AssetFeeQuoteOptions {
        data_dir: data_dir.to_path_buf(),
        source: signer.address.clone(),
        operation_json: serde_json::to_string(&operation).expect("operation json"),
        sequence: None,
    })
    .unwrap_or_else(|error| panic!("quote {label}: {error}"));
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: quote.chain_id,
        genesis_hash: quote.genesis_hash,
        protocol_version: quote.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: quote.transaction_kind,
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        source: quote.source,
        fee: quote.minimum_fee,
        sequence: quote.sequence,
        operation,
    };
    let private_key = hex_to_bytes(&signer.private_key_hex).expect("signer key");
    let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
    let signed = SignedAssetTransaction {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: signer.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    };
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: data_dir.to_path_buf(),
        signed_asset_transaction_json: serde_json::to_string(&signed).expect("signed json"),
    })
    .unwrap_or_else(|error| panic!("submit {label}: {error}"));
    let batch = data_dir.join(format!("{label}.batch.json"));
    create_mempool_batch(MempoolBatchOptions {
        data_dir: data_dir.to_path_buf(),
        batch_file: batch.clone(),
        max_transactions: 1,
    })
    .unwrap_or_else(|error| panic!("batch {label}: {error}"));
    apply(data_dir, &batch, label);
}

fn sorted_dir_entries(dir: &Path) -> Vec<String> {
    let mut entries: Vec<String> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    entries.sort();
    entries
}

#[test]
fn asset_orchard_ingress_create_cli_defaults_to_random_seed_warns_on_explicit_and_writes_nothing_to_data_dir(
) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "postfiat-asset-orchard-ingress-cli-{}-{nanos}",
        std::process::id()
    ));
    let data_dir = root.join("data");
    let out_dir = root.join("out");
    fs::create_dir_all(&out_dir).expect("create out dir");
    let _fixture = TempFixture {
        root: root.clone(),
        data_dir: data_dir.clone(),
    };

    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init node");

    let issuer = dev_key();
    let holder = dev_key();
    let holder_key_file = root.join("holder.key.json");
    write_private(
        &holder_key_file,
        serde_json::to_string_pretty(&holder).expect("holder key json"),
    );
    fund(&data_dir, &issuer.address, "fund-issuer");
    fund(&data_dir, &holder.address, "fund-holder");
    asset_operation(
        &data_dir,
        &issuer,
        AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: issuer.address.clone(),
            code: "A666".to_string(),
            version: 1,
            precision: 6,
            display_name: "CLI Ingress Asset".to_string(),
            max_supply: Some(1_000),
            requires_authorization: false,
            freeze_enabled: true,
            clawback_enabled: false,
        }),
        "asset-create",
    );
    let asset_id = NodeStore::new(&data_dir)
        .read_ledger()
        .expect("ledger")
        .asset_definitions[0]
        .asset_id
        .clone();
    asset_operation(
        &data_dir,
        &holder,
        AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: holder.address.clone(),
            issuer: issuer.address.clone(),
            asset_id: asset_id.clone(),
            limit: 100,
            authorized: false,
            frozen: false,
            reserve_paid: TRUSTLINE_STATE_EXPANSION_FEE,
        }),
        "trust-set",
    );
    asset_operation(
        &data_dir,
        &issuer,
        AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: issuer.address.clone(),
            to: holder.address.clone(),
            issuer: issuer.address.clone(),
            asset_id: asset_id.clone(),
            amount: 50,
        }),
        "issue",
    );

    let entries_before = sorted_dir_entries(&data_dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&data_dir, fs::Permissions::from_mode(0o555))
            .expect("make data_dir read-only");
    }

    let run_cli = |ingress_file: &Path, note_file: &Path, explicit_seed: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_postfiat-node"));
        cmd.args([
            "asset-orchard-ingress-create",
            "--data-dir",
            data_dir.to_str().expect("data_dir utf-8"),
            "--key-file",
            holder_key_file.to_str().expect("key_file utf-8"),
            "--asset-id",
            &asset_id,
            "--amount",
            "10",
            "--ingress-file",
            ingress_file.to_str().expect("ingress_file utf-8"),
            "--note-file",
            note_file.to_str().expect("note_file utf-8"),
        ]);
        if let Some(seed) = explicit_seed {
            cmd.args(["--note-seed-hex", seed]);
        }
        cmd.output().expect("run postfiat-node cli")
    };

    // 1. Omitting --note-seed-hex generates a fresh random seed each time with zero stderr warning.
    let ingress_a = out_dir.join("default-a-ingress.json");
    let note_a = out_dir.join("default-a-note.json");
    let output_a = run_cli(&ingress_a, &note_a, None);
    assert!(
        output_a.status.success(),
        "default random cli run a failed: {}",
        String::from_utf8_lossy(&output_a.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output_a.stderr).trim().is_empty(),
        "default random cli run must not emit stderr warning: {}",
        String::from_utf8_lossy(&output_a.stderr)
    );
    let report_a: AssetOrchardIngressReport =
        serde_json::from_slice(&output_a.stdout).expect("parse report a");

    let ingress_b = out_dir.join("default-b-ingress.json");
    let note_b = out_dir.join("default-b-note.json");
    let output_b = run_cli(&ingress_b, &note_b, None);
    assert!(
        output_b.status.success(),
        "default random cli run b failed: {}",
        String::from_utf8_lossy(&output_b.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output_b.stderr).trim().is_empty(),
        "default random cli run b must not emit stderr warning: {}",
        String::from_utf8_lossy(&output_b.stderr)
    );
    let report_b: AssetOrchardIngressReport =
        serde_json::from_slice(&output_b.stdout).expect("parse report b");
    assert_ne!(report_a.output_commitment, report_b.output_commitment);
    let wallet_note_a: AssetOrchardWalletNote =
        serde_json::from_slice(&fs::read(&note_a).expect("read note a")).expect("parse note a");
    let wallet_note_b: AssetOrchardWalletNote =
        serde_json::from_slice(&fs::read(&note_b).expect("read note b")).expect("parse note b");
    assert_ne!(
        wallet_note_a.note.g_d.as_hex(),
        wallet_note_b.note.g_d.as_hex()
    );
    assert_ne!(
        wallet_note_a.note.pk_d.as_hex(),
        wallet_note_b.note.pk_d.as_hex()
    );

    // 2. Explicit --note-seed-hex still works and prints exactly one warning line to stderr.
    let explicit_seed = bytes_to_hex(&[0xcd; 32]);
    let ingress_c = out_dir.join("explicit-ingress.json");
    let note_c = out_dir.join("explicit-note.json");
    let output_c = run_cli(&ingress_c, &note_c, Some(&explicit_seed));
    assert!(
        output_c.status.success(),
        "explicit seed cli run failed: {}",
        String::from_utf8_lossy(&output_c.stderr)
    );
    let report_c: AssetOrchardIngressReport =
        serde_json::from_slice(&output_c.stdout).expect("parse report c");
    assert!(report_c.verified);
    let stderr_c = String::from_utf8_lossy(&output_c.stderr);
    let stderr_lines: Vec<&str> = stderr_c.lines().collect();
    assert_eq!(
        stderr_lines.len(),
        1,
        "explicit --note-seed-hex must print exactly one warning line to stderr, got: {stderr_c:?}"
    );
    assert!(
        stderr_lines[0].contains("must never be reused"),
        "stderr warning must state a note seed must never be reused, got: {}",
        stderr_lines[0]
    );

    // 3. Zero new files were created inside data_dir across all invocations.
    let entries_after = sorted_dir_entries(&data_dir);
    assert_eq!(
        entries_before, entries_after,
        "asset-orchard-ingress-create must write nothing inside data_dir"
    );
}
