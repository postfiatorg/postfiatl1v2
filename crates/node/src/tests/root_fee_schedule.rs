use super::*;
use postfiat_rpc_sdk::root_accounts::{
    approve_business, sign_control, sign_everyday_transaction, sign_root_unsigned, Domain,
    EverydayBackup, Operation, RootBackup,
};
use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};

struct Fixture {
    dir: tempfile::TempDir,
    genesis: Genesis,
    domain: Domain,
    root: RootBackup,
    day: EverydayBackup,
}

fn setup() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut genesis = Genesis::new("postfiat-local");
    genesis.fee_schedule_v1_activation_height = Some(1);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    crate::tests::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    genesis.validate().unwrap();
    let domain = Domain {
        chain_id: genesis.chain_id.clone(),
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let day = EverydayBackup::generate().unwrap();
    let store = NodeStore::new(dir.path());
    crate::lifecycle_queries::init_with_genesis(
        dir.path().into(),
        "validator-0".into(),
        genesis.clone(),
    )
    .unwrap();
    let mut governance = store.read_governance().unwrap();
    let mut amendment = super::vault_bridge_governed_route::amendment(
        postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT,
        1,
        0,
    );
    amendment.genesis_hash = genesis_hash(&genesis);
    governance.apply(amendment);
    store.write_governance(&governance).unwrap();
    let root: RootBackup =
        serde_json::from_slice(&std::fs::read(dir.path().join(FAUCET_KEY_FILE)).unwrap()).unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let consent = day.consent(&domain, root.address, 0).unwrap();
    let signed: SignedAssetTransaction = serde_json::from_slice(
        &sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 1500).unwrap(),
    )
    .unwrap();
    let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
        &genesis,
        &mut ledger,
        &signed,
        1,
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
    );
    assert!(receipt.accepted, "appointment: {}", receipt.code);
    store.write_ledger(&ledger).unwrap();
    let mut tip = reconstruct_chain_tip_for_genesis(&store, &genesis).unwrap();
    tip.height = 3;
    store.write_chain_tip(&tip).unwrap();
    Fixture {
        dir,
        genesis,
        domain,
        root,
        day,
    }
}

fn admit(dir: &Path, signed: Vec<u8>) -> io::Result<()> {
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: dir.into(),
        signed_asset_transaction_json: String::from_utf8(signed).unwrap(),
    })
    .map(|_| ())
}

#[test]
fn root_and_everyday_sp1_share_the_block_budget() {
    let f = setup();
    let dir = f.dir.path();
    let store = NodeStore::new(dir);
    let mut ledger = store.read_ledger().unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../execution/testdata/yolo-target-v1-synthetic-proof.json"
    ))
    .unwrap();
    let public = hex_to_bytes(fixture["publicValuesHex"].as_str().unwrap()).unwrap();
    let values = postfiat_types::YoloTargetPublicValuesV1::decode(&public).unwrap();
    let source = f.root.address.to_string();
    let mut submissions = Vec::new();
    for index in 0..5_u8 {
        let registration = postfiat_types::YoloTargetRegisterOperationV1 {
            registrant: RootAddress::derive(f.domain.chain_hash, &[index + 1; 64]).to_string(),
            submitter: source.clone(),
            program_sha256: values.program_sha256.clone(),
            sp1_program_vkey: fixture["program"]["programVkey"].as_str().unwrap().into(),
            methodology_sha256: values.methodology_sha256.clone(),
            parameter_manifest_sha256: values.parameter_manifest_sha256.clone(),
            collection_manifest_sha256: values.collection_manifest_sha256.clone(),
            series_id_sha256: values.series_id_sha256.clone(),
            underlier_id_sha256: values.underlier_id_sha256.clone(),
            epoch_sha256: values.epoch_sha256.clone(),
            prior_state_sha256: values.prior_state_sha256.clone(),
            replay_id_sha256: "ab".repeat(32),
            activation_height: 4,
        };
        let submission = postfiat_types::YoloTargetSubmitOperationV1 {
            submitter: source.clone(),
            registration_id: registration.registration_id(),
            replay_id_sha256: registration.replay_id_sha256.clone(),
            values: values.clone(),
            sp1_public_values: public.clone(),
            sp1_proof_bytes: hex_to_bytes(fixture["proofCalldataHex"].as_str().unwrap()).unwrap(),
        };
        ledger
            .yolo_target_registrations
            .push(postfiat_types::YoloTargetRegistrationV1 {
                registration_id: registration.registration_id(),
                registered_height: 2,
                operation: registration,
            });
        let op = AssetTransactionOperation::YoloTargetSubmitV1(submission);
        let sequence = if index == 0 { 2 } else { u64::from(index) };
        let mut tx = crate::storage_commit::quote_asset_for_scheme(
            &f.genesis,
            EVERYDAY,
            source.clone(),
            40_000,
            sequence,
            op,
        )
        .unwrap()
        .unsigned;
        let signed = if index == 0 {
            approve_business(&f.day, &mut tx, 1).unwrap();
            sign_root_unsigned(&f.root, &f.domain, tx).unwrap()
        } else {
            sign_everyday_transaction(&f.day, 1, "asset", &serde_json::to_vec(&tx).unwrap())
                .unwrap()
        };
        submissions.push(signed);
    }
    store.write_ledger(&ledger).unwrap();
    for (i, tx) in submissions.into_iter().enumerate() {
        admit(dir, tx).unwrap_or_else(|e| panic!("admission {i}: {e}"));
    }
    let path = dir.join("proof-batch.json");
    let build = || {
        create_mempool_batch_with_max_bytes_retaining_pending(
            MempoolBatchOptions {
                data_dir: dir.into(),
                batch_file: path.clone(),
                max_transactions: 10,
            },
            None,
        )
        .unwrap()
    };
    let first = build();
    assert_eq!(first.asset_transactions.len(), 4);
    assert!(first.asset_transactions[0].unsigned.uses_root_authority());
    crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
        &store,
        BATCH_KIND_TRANSPARENT,
        &path,
        None,
        None,
    )
    .expect("one root proof and three everyday proofs fit");
    assert_eq!(build().batch_id, first.batch_id);
}

#[test]
fn prepaid_replacement_uses_its_zero_quote_once() {
    let f = setup();
    let dir = f.dir.path();
    let store = NodeStore::new(dir);
    let next = EverydayBackup::generate()
        .unwrap()
        .consent(&f.domain, f.root.address, 1)
        .unwrap();
    let quote = asset_fee_quote(AssetFeeQuoteOptions {
        data_dir: dir.into(),
        source: f.root.address.to_string(),
        operation_json: serde_json::to_string(&AssetTransactionOperation::ReplaceEverydayKey(
            next.clone(),
        ))
        .unwrap(),
        sequence: None,
    })
    .unwrap();
    assert_eq!(
        (
            quote.sequence,
            quote.effective_minimum_fee,
            quote.base_asset_fee
        ),
        (2, 0, 0)
    );
    let sign = |fee| {
        sign_control(
            &f.root,
            &f.domain,
            Operation::Replace(next.clone()),
            quote.sequence,
            1,
            fee,
        )
        .unwrap()
    };
    assert!(admit(dir, sign(1))
        .unwrap_err()
        .to_string()
        .contains("fee_too_low"));
    let signed = sign(quote.effective_minimum_fee);
    admit(dir, signed.clone()).expect("admit prepaid replacement");
    let mut ledger = store.read_ledger().unwrap();
    let governance = store.read_governance().unwrap();
    let rules = asset_execution_compatibility_for_genesis_and_governance(&f.genesis, &governance);
    let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
        &f.genesis,
        &mut ledger,
        &serde_json::from_slice(&signed).unwrap(),
        4,
        rules,
    );
    assert!(receipt.accepted, "{}", receipt.code);
    assert_eq!(
        (receipt.minimum_fee, receipt.fee_charged, receipt.fee_burned),
        (0, 0, 0)
    );
    let account = ledger.account(&f.root.address.to_string()).unwrap();
    assert!(!account.root_authority.as_ref().unwrap().free_edit);
    let later = EverydayBackup::generate()
        .unwrap()
        .consent(&f.domain, f.root.address, 2)
        .unwrap();
    let unpaid = sign_control(&f.root, &f.domain, Operation::Replace(later), 3, 2, 0).unwrap();
    let refused = postfiat_execution::execute_asset_transaction_with_compatibility(
        &f.genesis,
        &mut ledger,
        &serde_json::from_slice(&unpaid).unwrap(),
        5,
        rules,
    );
    assert_eq!(refused.code, "fee_too_low");
}

#[test]
fn everyday_payment_quote_matches_signed_bytes() {
    let f = setup();
    let dir = f.dir.path();
    let source = f.root.address.to_string();
    let destination = RootAddress::derive(f.domain.chain_hash, &[8; 64]).to_string();
    // The intent crosses a byte quantum at this memo length.
    for memo_bytes in [0, 142] {
        let options = TransferFeeQuoteOptions {
            data_dir: dir.into(),
            from: source.clone(),
            to: destination.clone(),
            amount: 10_000,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: (memo_bytes > 0).then(|| "ab".repeat(memo_bytes)),
        };
        let quote = transfer_fee_quote(options.clone()).unwrap();
        let (family, unsigned) = if memo_bytes == 0 {
            let tx = crate::storage_commit::quote_signed_transfer(
                &f.genesis,
                EVERYDAY,
                source.clone(),
                destination.clone(),
                options.amount,
                quote.minimum_fee,
                quote.sequence,
            )
            .unwrap();
            ("transfer", serde_json::to_vec(&tx.unsigned).unwrap())
        } else {
            let tx = crate::storage_commit::quote_signed_payment_v2(
                &f.genesis,
                EVERYDAY,
                source.clone(),
                destination.clone(),
                options.amount,
                quote.minimum_fee,
                quote.sequence,
                crate::storage_commit::payment_v2_quote_memos(&options).unwrap(),
            )
            .unwrap();
            ("payment", serde_json::to_vec(&tx.unsigned).unwrap())
        };
        let signed = sign_everyday_transaction(&f.day, 1, family, &unsigned).unwrap();
        assert_eq!(quote.transfer_weight_bytes, signed.len() as u64);
        if memo_bytes > 0 {
            submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
                data_dir: dir.into(),
                signed_payment_v2_json: String::from_utf8(signed).unwrap(),
            })
            .expect("admit the signed payment at the quoted fee");
        }
    }
}
