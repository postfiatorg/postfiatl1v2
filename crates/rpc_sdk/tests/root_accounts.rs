#![cfg(feature = "new-devnet-accounts")]
use postfiat_execution::{execute_asset_transaction, genesis_hash};
use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};
use postfiat_types::{Account, Genesis, LedgerState, SignedAssetTransaction};
#[test]
fn spec_address_vectors_and_strict_text() {
    let pk = std::array::from_fn(|i| i as u8);
    for (hash, display) in [
        (
            ChainHash::Sha3_384,
            "pff54F911E2b54A71D9B15DFB45D82BEDEBad415dC727c3A9905C7bB36982E75D8",
        ),
        (
            ChainHash::Sha384,
            "pf3a0038e4445346Bc99542119ceA6F02958d59B39B139a444C6F361CC71CEDADC",
        ),
    ] {
        let id = RootAddress::derive(hash, &pk);
        assert_eq!(id.checksummed(), display);
        for valid in [display.to_string(), display.to_lowercase()] {
            assert_eq!(valid.parse(), Ok(id))
        }
        for bad in [
            display.to_uppercase(),
            format!(" {display}"),
            format!("{display}0"),
            display.replacen('F', "f", 1),
        ] {
            assert!(bad.parse::<RootAddress>().is_err())
        }
    }
}

#[test]
fn offline_cli_emits_verifiable_controls_and_restores_public_key() {
    use std::process::Command;
    let files = tempfile::tempdir().unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_postfiat-root-account"))
            .args(args)
            .current_dir(files.path())
            .output()
            .unwrap()
    };
    let mut chain = Genesis::new("pftl-test-1");
    chain.protocol_version = 2;
    chain.root_account_hash = Some(ChainHash::Sha3_384);
    let genesis = genesis_hash(&chain);
    let root = cli(&["create", "pftl-test-1", &genesis, "2", "root.json"]);
    assert!(root.status.success());
    let id: RootAddress = std::str::from_utf8(&root.stdout)
        .unwrap()
        .trim_end()
        .parse()
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            files
                .path()
                .join("root.json")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    assert!(!cli(&["create", "pftl-test-1", &genesis, "2", "root.json"])
        .status
        .success());
    for pair in [["online-a", "public-a"], ["online-b", "public-b"]] {
        assert!(cli(&["everyday", pair[0], pair[1]]).status.success());
    }
    assert!(cli(&["export-public", "online-a", "restored"])
        .status
        .success());
    let read = |path: &str| std::fs::read(files.path().join(path)).unwrap();
    assert!(cli(&[
        "export-root-public",
        "pftl-test-1",
        &genesis,
        "2",
        "root.json",
        "faucet-account.json"
    ])
    .status
    .success());
    let public_account: serde_json::Value =
        serde_json::from_slice(&read("faucet-account.json")).unwrap();
    assert_eq!(public_account["address"], id.to_string());
    assert_eq!(public_account.as_object().unwrap().len(), 2);
    assert_eq!(read("restored"), read("public-a"));
    for (epoch, key, out) in [
        ("0", "online-a", "consent-a"),
        ("1", "online-b", "consent-b"),
    ] {
        assert!(cli(&[
            "consent",
            "pftl-test-1",
            &genesis,
            "2",
            &id.to_string(),
            epoch,
            key,
            out
        ])
        .status
        .success());
    }
    let consent: postfiat_types::EverydayKeyAppointment =
        serde_json::from_slice(&read("consent-a")).unwrap();
    let mut foreign = consent.clone();
    foreign.account = RootAddress([7; 32]).to_string();
    assert!(foreign.verify_consent("pftl-test-1", &genesis, 2).is_err());
    let appointment = [
        "appoint",
        "pftl-test-1",
        &genesis,
        "2",
        "root.json",
        "consent-a",
        "400",
        "first.bin",
    ];
    assert!(cli(&appointment).status.success());
    let mut wrong = appointment;
    wrong[1] = "other-domain";
    wrong[7] = "wrong.bin";
    assert!(!cli(&wrong).status.success());
    assert!(!files.path().join("wrong.bin").exists());
    assert!(cli(&[
        "replace",
        "pftl-test-1",
        &genesis,
        "2",
        "root.json",
        "consent-b",
        "2",
        "1",
        "0",
        "second.bin"
    ])
    .status
    .success());
    let mut ledger = LedgerState::new(vec![Account::new(id.to_string(), 20_000, None)]);
    ledger.everyday_key_owners = Some(Default::default());
    for (file, public, epoch) in [("first.bin", "public-a", 1), ("second.bin", "public-b", 2)] {
        let tx: SignedAssetTransaction = serde_json::from_slice(&read(file)).unwrap();
        if epoch == 2 {
            // An exhausted spend counter, reserve-only balance and memo flag
            // must not make the prepaid replacement unusable.
            let account = ledger.account_mut(&id.to_string()).unwrap();
            account.sequence = u64::MAX;
            account.balance = postfiat_execution::ACCOUNT_RESERVE;
            account.flags = postfiat_types::ACCOUNT_FLAG_REQUIRE_MEMO;
        }
        let sequence_before = ledger.account(&id.to_string()).unwrap().sequence;
        let receipt = execute_asset_transaction(&chain, &mut ledger, &tx, 1);
        assert!(receipt.accepted, "{receipt:?}");
        let account = ledger.account(&id.to_string()).unwrap();
        assert_eq!(
            account.public_key_hex,
            Some(postfiat_crypto_provider::bytes_to_hex(&read(public)))
        );
        let authority = account.root_authority.as_ref().unwrap();
        assert_eq!(authority.epoch, epoch);
        assert_eq!(
            account.sequence, sequence_before,
            "root edit consumed ordinary sequence"
        );
        assert_eq!(authority.everyday_scheme, EVERYDAY.algorithm_id());
        let snapshot = ledger.clone();
        assert!(!execute_asset_transaction(&chain, &mut ledger, &tx, 1).accepted);
        assert_eq!(ledger, snapshot);
    }
    let account = ledger.account_mut(&id.to_string()).unwrap();
    account.sequence = 0;
    account.balance = 10_000;
    let daily: postfiat_rpc_sdk::root_accounts::EverydayBackup =
        serde_json::from_slice(&read("online-b")).unwrap();
    let previous: postfiat_rpc_sdk::root_accounts::EverydayBackup =
        serde_json::from_slice(&read("online-a")).unwrap();
    let unsigned = postfiat_types::UnsignedTransfer {
        everyday_intent: None,
        chain_id: chain.chain_id.clone(),
        genesis_hash: genesis,
        protocol_version: chain.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.into(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: id.to_string(),
        to: format!("pf{}", "03".repeat(32)),
        amount: 10,
        fee: 100,
        sequence: 1,
    };
    let sign = |backup: &postfiat_rpc_sdk::root_accounts::EverydayBackup, epoch| {
        postfiat_types::SignedTransfer {
            unsigned: unsigned.clone(),
            algorithm_id: EVERYDAY.algorithm_id().into(),
            public_key_hex: postfiat_crypto_provider::bytes_to_hex(
                &backup.restore().unwrap().public_key,
            ),
            signature_hex: postfiat_crypto_provider::bytes_to_hex(
                &backup.sign(epoch, &unsigned.signing_bytes()).unwrap(),
            ),
        }
    };
    let root_control: SignedAssetTransaction = serde_json::from_slice(&read("first.bin")).unwrap();
    let mut root_spend = sign(&daily, 2);
    root_spend.algorithm_id = root_control.algorithm_id.clone();
    root_spend.unsigned.signature_algorithm_id = root_control.algorithm_id;
    root_spend.public_key_hex = root_control.public_key_hex;
    root_spend.signature_hex = root_control.signature_hex;
    let before = ledger.clone();
    assert!(!postfiat_execution::execute_transfer(&chain, &mut ledger, &root_spend).accepted);
    assert_eq!(ledger, before);
    let snapshot = ledger.clone();
    for tx in [sign(&daily, 1), sign(&previous, 2)] {
        assert!(!postfiat_execution::execute_transfer(&chain, &mut ledger, &tx).accepted);
        assert_eq!(ledger, snapshot);
    }
    std::fs::write(
        files.path().join("unsigned.json"),
        serde_json::to_vec(&unsigned).unwrap(),
    )
    .unwrap();
    let signed = cli(&[
        "sign-transfer",
        "online-b",
        "2",
        "unsigned.json",
        "signed.json",
    ]);
    assert!(
        signed.status.success(),
        "{}",
        String::from_utf8_lossy(&signed.stderr)
    );
    let tx = serde_json::from_slice(&read("signed.json")).unwrap();
    assert!(postfiat_execution::execute_transfer(&chain, &mut ledger, &tx).accepted);
    // The flagged account pays itself. Its spend counter and meter must survive both
    // a memo-bearing root payment and a fee-only failure on the same starting ledger.
    let address = id.to_string();
    let display = id.checksummed();
    let rules = postfiat_execution::AssetExecutionCompatibility::strict()
        .with_require_memo_activation_height(Some(1))
        .with_rejected_tx_fee_activation_height(Some(1));
    std::fs::write(files.path().join("memos"), br#"[{"memo_data":"ab"}]"#).unwrap();
    for (name, memo_file, expected) in [
        ("with-memo", Some("memos"), "accepted"),
        ("without-memo", None, "tec_destination_memo_required"),
    ] {
        let approval = format!("{name}.approval");
        let mut args = vec![
            "approve-payment",
            "pftl-test-1",
            &unsigned.genesis_hash,
            "2",
            "online-b",
            &display,
            "2",
            "3",
            &display,
            "25",
            "1000",
            &approval,
        ];
        args.extend(memo_file);
        assert!(cli(&args).status.success());
        assert!(cli(&[
            "cosign-payment",
            "pftl-test-1",
            &unsigned.genesis_hash,
            "2",
            "root.json",
            &approval,
            name
        ])
        .status
        .success());
        let tx: SignedAssetTransaction = serde_json::from_slice(&read(name)).unwrap();
        let mut trial = ledger.clone();
        let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
            &chain, &mut trial, &tx, 3, rules,
        );
        let receipt = postfiat_execution::claim_rejected_asset_transaction_fee(
            &chain, &mut trial, &tx, receipt, 3, rules,
        );
        assert_eq!(receipt.code, expected);
        let payer = trial.account(&address).unwrap();
        let before = ledger.account(&address).unwrap();
        assert_eq!(payer.balance, before.balance - 1000);
        assert_eq!(payer.sequence, before.sequence);
        let authority = payer.root_authority.as_ref().unwrap();
        assert_eq!(authority.root_sequence(), 3);
        assert_eq!(
            authority.spending,
            before.root_authority.as_ref().unwrap().spending
        );
    }
}
