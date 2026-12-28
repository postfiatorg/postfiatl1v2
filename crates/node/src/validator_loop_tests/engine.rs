// Exercise the validator's public submission, proposal and commit paths in both test targets.
fn commit_engine_mempool_transfers(
    dir: &std::path::Path,
    genesis: &postfiat_types::Genesis,
    certificate: impl Fn(&std::path::Path, &std::path::Path) -> std::path::PathBuf,
    check_tip: impl Fn(u64),
) -> Vec<u8> {
    use postfiat_rpc_sdk::root_accounts::{
        sign_control, Domain, EverydayBackup, Operation, RootBackup,
    };
    use postfiat_storage::NodeStore;
    use std::fs;
    let genesis_hash = postfiat_execution::genesis_hash(genesis);
    let domain = Domain {
        chain_hash: genesis.root_account_hash.unwrap(),
        chain_id: genesis.chain_id.clone(),
        genesis: postfiat_crypto_provider::hex_to_bytes(&genesis_hash)
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let root: RootBackup =
        serde_json::from_slice(&fs::read(dir.join("faucet_key.json")).unwrap()).unwrap();
    let key = EverydayBackup::generate().unwrap();
    let recipient = RootBackup::generate(&domain).unwrap().address.to_string();
    let consent = key.consent(&domain, root.address, 0).unwrap();
    let appointment =
        sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 1500).unwrap();
    node::submit_signed_asset_transaction_json_to_mempool(
        node::SignedAssetTransactionJsonSubmitOptions {
            data_dir: dir.into(),
            signed_asset_transaction_json: String::from_utf8(appointment).unwrap(),
        },
    )
    .unwrap();
    let commit = |height| {
        let batch_file = dir.join(format!("mempool-{height}.json"));
        node::create_mempool_batch(node::MempoolBatchOptions {
            data_dir: dir.into(),
            batch_file: batch_file.clone(),
            max_transactions: 1,
        })
        .unwrap();
        let receipts = node::apply_batch(node::ApplyBatchOptions {
            data_dir: dir.into(),
            certificate_file: Some(certificate(dir, &batch_file)),
            batch_file,
        })
        .unwrap();
        assert_eq!(receipts.len(), 1);
        assert!(receipts[0].accepted, "{receipts:?}");
        assert_eq!(
            node::read_transactional_tip_sidecar(dir).map(|(h, _)| h),
            Some(height)
        );
        check_tip(height);
    };
    commit(1);
    let mut prior = Vec::new();
    for sequence in 1..=2 {
        let signed = postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
            postfiat_rpc_sdk::WalletAccount::Appointed {
                chain_hash: domain.chain_hash,
                backup: &key,
                owner: root.address,
                epoch: 1,
                chain_id: &genesis.chain_id,
                genesis_hash: &genesis_hash,
                protocol_version: domain.protocol_version,
            },
            postfiat_rpc_sdk::WalletSignTransferFields {
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash.clone(),
                protocol_version: domain.protocol_version,
                to: recipient.clone(),
                amount: 100,
                fee: 100,
                sequence,
            },
        )
        .unwrap();
        node::submit_signed_transfer_json_to_mempool(node::SignedTransferJsonSubmitOptions {
            data_dir: dir.into(),
            signed_transfer_json: serde_json::to_string(&signed).unwrap(),
        })
        .unwrap();
        prior = fs::read(dir.join("chain_tip_generation.v1")).unwrap();
        commit(sequence + 1);
        let ledger = NodeStore::new(dir).read_ledger().unwrap();
        assert_eq!(ledger.account(&recipient).unwrap().balance, sequence * 100);
    }
    prior
}
