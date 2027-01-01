use super::*;
use postfiat_rpc_sdk::root_accounts::{
    sign_control, sign_fastpay_guard, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::{
    root_accounts::{ChainHash, EVERYDAY, ROOT_VERIFY_FEE},
    *,
};

const APPOINT_WORK: u64 = 2 * (ROOT_VERIFY_FEE + 1);

struct Chain {
    dir: PathBuf,
    domain: Domain,
    root: RootBackup,
    day: EverydayBackup,
    recipient: String,
}

impl Chain {
    fn new(room: u64, seats: u32) -> Self {
        let mut genesis = Genesis::new_with_validator_count("fit", seats);
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        if seats == 6 {
            genesis.atomic_swap_activation_height = Some(1);
        }
        genesis.account_verification_units =
            std::num::NonZeroU32::new((8 * ROOT_VERIFY_FEE + room) as u32);
        Self::with_genesis(genesis)
    }

    fn with_genesis(mut genesis: Genesis) -> Self {
        let dir = unique_test_dir("fit");
        fs::create_dir_all(&dir).unwrap();
        let (_, members) =
            super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
        let domain = Domain {
            chain_hash: ChainHash::Sha3_384,
            chain_id: genesis.chain_id.clone(),
            genesis: hex_to_bytes(&genesis_hash(&genesis))
                .unwrap()
                .try_into()
                .unwrap(),
            protocol_version: genesis.protocol_version,
        };
        let root = RootBackup::from_entropy(&domain, &[7; 32]).unwrap();
        let recipient = RootBackup::from_entropy(&domain, &[8; 32])
            .unwrap()
            .address
            .to_string();
        let public = dir.join("public.json");
        fs::write(&public,serde_json::to_vec(&serde_json::json!({
            "address":root.address.to_string(), "public_key_hex":bytes_to_hex(&root.public_key(&domain).unwrap())
        })).unwrap()).unwrap();
        init_with_genesis_and_faucet(
            dir.clone(),
            "validator-0".into(),
            genesis,
            GenesisFaucetKeyTarget::PublicAccountFile(public),
        )
        .unwrap();
        write_validator_key_file(
            &dir.join(VALIDATOR_KEYS_FILE),
            &ValidatorKeyFile {
                validators: members
                    .iter()
                    .enumerate()
                    .map(|(i, (key, _, _))| ValidatorKeyRecord {
                        node_id: format!("validator-{i}"),
                        algorithm_id: key.scheme.algorithm_id().into(),
                        public_key_hex: bytes_to_hex(&key.public_key),
                        private_key_hex: bytes_to_hex(&key.private_key),
                    })
                    .collect(),
            },
        )
        .unwrap();
        if members.len() == 6 {
            write_validator_key_file(
                &dir.join("validator_link_keys.json"),
                &ValidatorKeyFile {
                    validators: members
                        .iter()
                        .enumerate()
                        .map(|(i, (_, _, key))| ValidatorKeyRecord {
                            node_id: format!("validator-{i}"),
                            algorithm_id: key.scheme.algorithm_id().into(),
                            public_key_hex: bytes_to_hex(&key.public_key),
                            private_key_hex: bytes_to_hex(&key.private_key),
                        })
                        .collect(),
                },
            )
            .unwrap();
        }
        Self {
            dir,
            domain,
            root,
            day: EverydayBackup::from_seed(&[9; 32]).unwrap(),
            recipient,
        }
    }

    fn appointment(&self) -> SignedAssetTransaction {
        let op = Operation::Appoint(
            self.day
                .consent(&self.domain, self.root.address, 0)
                .unwrap(),
        );
        serde_json::from_slice(&sign_control(&self.root, &self.domain, op, 1, 0, 5000).unwrap())
            .unwrap()
    }

    fn asset(&self, tx: &SignedAssetTransaction) -> io::Result<MempoolAssetTransactionEntry> {
        submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
            data_dir: self.dir.clone(),
            signed_asset_transaction_json: serde_json::to_string(tx).unwrap(),
        })
    }

    fn transfer(&self, sequence: u64) -> SignedTransfer {
        let digest = bytes_to_hex(&self.domain.genesis);
        postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
            postfiat_rpc_sdk::WalletAccount::Appointed {
                chain_hash: self.domain.chain_hash,
                backup: &self.day,
                owner: self.root.address,
                epoch: 1,
                chain_id: &self.domain.chain_id,
                genesis_hash: &digest,
                protocol_version: self.domain.protocol_version,
            },
            postfiat_rpc_sdk::WalletSignTransferFields {
                chain_id: self.domain.chain_id.clone(),
                genesis_hash: digest.clone(),
                protocol_version: self.domain.protocol_version,
                to: self.recipient.clone(),
                amount: 100,
                fee: 1500,
                sequence,
            },
        )
        .unwrap()
    }

    fn options(&self, count: usize) -> MempoolBatchOptions {
        MempoolBatchOptions {
            data_dir: self.dir.clone(),
            batch_file: self.dir.join("fit.json"),
            max_transactions: count,
        }
    }

    fn commit(&self, count: usize) -> TransactionBatch {
        let opts = self.options(count);
        let batch = create_mempool_batch(opts.clone()).unwrap();
        let certificate =
            super::genesis_external_lane_tests::release_path::signed_batch_certificate(
                &self.dir,
                &opts.batch_file,
                "fit",
                BATCH_KIND_TRANSPARENT,
                &self.dir.join(VALIDATOR_KEYS_FILE),
            );
        let written = fs::read_to_string(&opts.batch_file).unwrap();
        let wire_count =
            crate::consensus_artifacts::written_batch_bytes(&batch, MAX_VALIDATOR_LOOP_BLOCK_BYTES)
                .unwrap();
        assert_eq!(wire_count, serde_json::to_vec(&written).unwrap().len());
        assert!(wire_count <= MAX_VALIDATOR_LOOP_BLOCK_BYTES);
        if let Some(binary) = std::env::var_os("FIT_TRANSPORT_TEST") {
            assert!(std::process::Command::new(binary)
                .args(["--ignored", "fits_block_proposal_size", "--nocapture"])
                .env("FIT_BATCH_DIR", &self.dir)
                .env("FIT_COUNT", wire_count.to_string())
                .status()
                .unwrap()
                .success());
        }
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: self.dir.clone(),
            batch_file: opts.batch_file,
            certificate_file: Some(certificate),
        })
        .unwrap();
        assert_eq!(receipts.len(), count);
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        batch
    }

    fn seed(&self) -> MempoolState {
        // Start from an appointed, funded sender on a chain with a small ordinary budget.
        let store = NodeStore::new(&self.dir);
        let mut ledger = store.read_ledger().unwrap();
        let genesis = store.read_genesis().unwrap();
        let governance = store.read_governance().unwrap();
        let compatibility =
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
        let receipt = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut ledger,
            &self.appointment(),
            1,
            compatibility,
            &[],
        );
        assert!(receipt.accepted, "{receipt:?}");
        let other = RootBackup::from_entropy(&self.domain, &[11; 32]).unwrap();
        ledger.ensure_account(&other.address.to_string()).balance = 100_000;
        store.write_ledger(&ledger).unwrap();
        let key = EverydayBackup::from_seed(&[12; 32]).unwrap();
        let op = Operation::Appoint(key.consent(&self.domain, other.address, 0).unwrap());
        let tx: SignedAssetTransaction =
            serde_json::from_slice(&sign_control(&other, &self.domain, op, 1, 0, 5000).unwrap())
                .unwrap();
        let trial = execute_asset_transaction_with_compatibility_and_orchard(
            &genesis,
            &mut ledger,
            &tx,
            1,
            compatibility,
            &[],
        );
        assert!(trial.accepted, "{trial:?}");
        let mut pool = MempoolState::empty();
        pool.pending_asset_transactions
            .push(MempoolAssetTransactionEntry::new(
                asset_transaction_tx_id(&tx),
                tx,
            ));
        for sequence in 1..=10 {
            let tx = self.transfer(sequence);
            pool.pending
                .push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }
        store.write_mempool(&pool).unwrap();
        pool
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        if !std::thread::panicking() && std::env::var_os("FIT_KEEP").is_none() {
            fs::remove_dir_all(&self.dir).unwrap();
        }
    }
}

#[test]
fn too_large_is_refused() {
    for room in [APPOINT_WORK - 1, APPOINT_WORK, APPOINT_WORK + 1] {
        let chain = Chain::new(room, 1);
        let tx = chain.appointment();
        let result = chain.asset(&tx);
        if room < APPOINT_WORK {
            assert_eq!(result.unwrap_err().to_string(), "exceeds_block_limits");
            assert!(NodeStore::new(&chain.dir)
                .read_mempool()
                .unwrap()
                .is_empty());
        } else {
            result.unwrap();
            assert_eq!(chain.commit(1).asset_transactions, [tx]);
        }
    }
}

#[test]
fn key_changes_keep_their_place() {
    if check_removal_log(0) {
        return;
    }
    use postfiat_rpc_sdk::root_accounts::sign_spending_guard;
    let chain = Chain::new(1, 1);
    chain.seed();
    let store = NodeStore::new(&chain.dir);
    store.write_mempool(&MempoolState::empty()).unwrap();
    for (epoch, limit, fee) in [(1, 1000, 5000), (2, 500, 0)] {
        let raw = sign_spending_guard(
            &chain.root,
            &chain.domain,
            epoch,
            epoch + 1,
            true,
            Some(limit),
            fee,
        )
        .unwrap();
        let tx = serde_json::from_slice(&raw).unwrap();
        chain.asset(&tx).unwrap();
        let pending = store.read_mempool().unwrap();
        assert_eq!(chain.commit(1).asset_transactions, [tx]);
        // The committed edit no longer qualifies in the resulting ledger.
        store.write_mempool(&pending).unwrap();
        assert_eq!(reconcile_terminal_mempool_entries(&chain.dir).unwrap(), 1);
        store.write_mempool(&pending).unwrap();
        assert_eq!(prune_unexecutable_mempool_entries(&chain.dir).unwrap(), 1);
    }
    for (enabled, limit) in [(true, Some(900)), (false, None)] {
        let raw =
            sign_spending_guard(&chain.root, &chain.domain, 3, 4, enabled, limit, 5000).unwrap();
        let tx = serde_json::from_slice(&raw).unwrap();
        assert_eq!(
            chain.asset(&tx).unwrap_err().to_string(),
            "exceeds_block_limits"
        );
    }
    let key = EverydayBackup::from_seed(&[44; 32]).unwrap();
    let mut op = key.consent(&chain.domain, chain.root.address, 3).unwrap();
    let pk: [u8; 64] = chain
        .root
        .public_key(&chain.domain)
        .unwrap()
        .try_into()
        .unwrap();
    RootBackup::from_entropy(&chain.domain, &[48; 32])
        .unwrap()
        .accept_rotation(&chain.domain, &pk, &pk, &mut op)
        .unwrap();
    let raw = sign_control(
        &chain.root,
        &chain.domain,
        Operation::Replace(op),
        4,
        3,
        5000,
    )
    .unwrap();
    let tx = serde_json::from_slice(&raw).unwrap();
    chain.asset(&tx).unwrap();
    assert_eq!(chain.commit(1).asset_transactions, [tx]);

    for (guard, paid_first) in [(false, false), (true, false), (true, true)] {
        let chain = Chain::new(1, 1);
        chain.seed();
        NodeStore::new(&chain.dir)
            .write_mempool(&MempoolState::empty())
            .unwrap();
        for (epoch, fee) in [
            (1, if paid_first { 5000 } else { 0 }),
            (2, if paid_first { 0 } else { 5000 }),
        ] {
            let raw = if guard && epoch == 1 {
                sign_fastpay_guard(&chain.root, &chain.domain, epoch, true, fee).unwrap()
            } else {
                let new = EverydayBackup::from_seed(&[epoch as u8; 32]).unwrap();
                sign_control(
                    &chain.root,
                    &chain.domain,
                    Operation::Replace(
                        new.consent(&chain.domain, chain.root.address, epoch)
                            .unwrap(),
                    ),
                    epoch + 1,
                    epoch,
                    fee,
                )
                .unwrap()
            };
            let tx = serde_json::from_slice(&raw).unwrap();
            chain.asset(&tx).unwrap();
            assert_eq!(chain.commit(1).asset_transactions, [tx]);
        }
    }
}

#[test]
fn size_before_signature() {
    let chain = Chain::new(APPOINT_WORK, 1);
    let inactive = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::FastPayCompactRecoveryReveal {
            compact: vec![0; 800_000],
        },
    };
    let expected = check_fastlane_primary_filing_form(&chain.dir, &inactive).unwrap_err();
    assert_eq!(
        admit_fastlane_primary_to_mempool(&chain.dir, inactive)
            .unwrap_err()
            .to_string(),
        expected.to_string()
    );
    let mut tx = chain.appointment();
    tx.signature_hex = "0".repeat(postfiat_mempool_dag::MAX_BATCH_PAYLOAD_BYTES);
    let store = NodeStore::new(&chain.dir);
    fs::rename(
        chain.dir.join(postfiat_storage::LEDGER_FILE),
        chain.dir.join("unavailable"),
    )
    .unwrap();
    assert!(store.read_ledger().is_err());
    postfiat_crypto_provider::take_signature_verifications();
    crate::mempool_pending_view::test_support::take_executor_runs();
    assert_eq!(
        chain.asset(&tx).unwrap_err().to_string(),
        "exceeds_block_limits"
    );
    assert_eq!(postfiat_crypto_provider::take_signature_verifications(), 0);
    assert_eq!(
        crate::mempool_pending_view::test_support::take_executor_runs(),
        0
    );
}

// Run the same fixture in a fresh process to verify actual stderr.
fn check_removal_log(expected: usize) -> bool {
    if std::env::var_os("FIT_LOG_CHILD").is_some() {
        return false;
    }
    let name = std::thread::current().name().unwrap().to_owned();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env("FIT_LOG_CHILD", "1")
        .output()
        .unwrap();
    let log = String::from_utf8(out.stderr).unwrap();
    eprintln!("{log}");
    assert!(out.status.success());
    let ids: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once(" expected ").map(|(_, id)| id))
        .collect();
    assert_eq!(ids.len(), expected);
    assert_eq!(log.matches("mempool removed ").count(), expected);
    for id in ids {
        assert!(log.contains(&format!("mempool removed {id}: exceeds_block_limits")));
    }
    true
}

#[test]
fn old_list_is_cleaned() {
    if check_removal_log(1) {
        return;
    }
    let chain = Chain::new(APPOINT_WORK - 1, 1);
    let pool = chain.seed();
    eprintln!(
        "startup expected {}",
        pool.pending_asset_transactions[0].tx_id
    );
    assert_eq!(reconcile_terminal_mempool_entries(&chain.dir).unwrap(), 1);
    assert_eq!(NodeStore::new(&chain.dir).read_mempool().unwrap().len(), 10);
    chain.commit(10);
}

#[test]
fn removed_while_running() {
    if check_removal_log(2) {
        return;
    }
    for prune in [false, true] {
        let chain = Chain::new(2 * ROOT_VERIFY_FEE - 1, 1);
        let pool = chain.seed();
        let store = NodeStore::new(&chain.dir);
        eprintln!(
            "runtime expected {}",
            pool.pending_asset_transactions[0].tx_id
        );
        if prune {
            assert_eq!(prune_unexecutable_mempool_entries(&chain.dir).unwrap(), 1);
        }
        assert_eq!(chain.commit(10).transactions.len(), 10);
        assert!(store.read_mempool().unwrap().is_empty());
    }
}

#[test]
fn unreadable_is_no_reason() {
    let chain = Chain::new(APPOINT_WORK - 1, 1);
    let pool = chain.seed();
    fs::rename(
        chain.dir.join(postfiat_storage::LEDGER_FILE),
        chain.dir.join("unavailable"),
    )
    .unwrap();
    assert!(reconcile_terminal_mempool_entries(&chain.dir).is_err());
    assert!(prune_unexecutable_mempool_entries(&chain.dir).is_err());
    assert!(create_mempool_batch(chain.options(1)).is_err());
    assert_eq!(NodeStore::new(&chain.dir).read_mempool().unwrap(), pool);
}

#[test]
#[ignore = "alternating admission measurement"]
fn payment_median() {
    let chain = Chain::new(APPOINT_WORK, 1);
    chain.asset(&chain.appointment()).unwrap();
    chain.commit(1);
    let store = NodeStore::new(&chain.dir);
    let mut json = serde_json::to_string(&chain.transfer(1)).unwrap();
    assert!(json.len() <= 15 * 1024, "size {}", json.len());
    json.push_str(&" ".repeat(15 * 1024 - json.len()));
    let mut samples = vec![];
    for n in 0..1020 {
        let options = SignedTransferJsonSubmitOptions {
            data_dir: chain.dir.clone(),
            signed_transfer_json: json.clone(),
        };
        let start = std::time::Instant::now();
        submit_signed_transfer_json_to_mempool(options).unwrap();
        let ns = start.elapsed().as_nanos();
        if n >= 20 {
            samples.push(ns);
        }
        store.write_mempool(&MempoolState::empty()).unwrap();
    }
    eprintln!("raw_ns={samples:?}");
    samples.sort_unstable();
    eprintln!(
        "bytes={} n={} median_ns={}",
        json.len(),
        samples.len(),
        (samples[499] + samples[500]) / 2
    );
}

#[test]
#[ignore = "alternating admission measurement"]
fn refusal_median() {
    let chain = Chain::new(3072, 1);
    let mut tx = chain.appointment();
    let limit = postfiat_rpc_sdk::MAX_PROFILE_COMMITTEE_FRAME_BYTES;
    tx.signature_hex.clear();
    tx.signature_hex = "0".repeat(limit - serde_json::to_vec(&tx).unwrap().len());
    let json = serde_json::to_string(&tx).unwrap();
    assert_eq!(json.len(), limit);
    let mut times = Vec::new();
    for n in 0..1020 {
        let opts = SignedAssetTransactionJsonSubmitOptions {
            data_dir: chain.dir.clone(),
            signed_asset_transaction_json: json.clone(),
        };
        let start = std::time::Instant::now();
        let err = submit_signed_asset_transaction_json_to_mempool(opts).unwrap_err();
        let ns = start.elapsed().as_nanos();
        if n == 0 {
            eprintln!("reason={err}");
        }
        if n >= 20 {
            times.push(ns);
        }
    }
    eprintln!("raw_ns={times:?}");
    times.sort_unstable();
    eprintln!(
        "bytes={limit} n=1000 median_ns={}",
        (times[499] + times[500]) / 2
    );
}

impl Chain {
    fn samples(&self) -> TransactionBatch {
        let mut batch = TransactionBatch::new("0".repeat(96), vec![self.transfer(1)]);
        let source = self.root.address.to_string();
        let sign = |kind, data: Vec<u8>| {
            postfiat_rpc_sdk::root_accounts::sign_everyday_transaction_for_hash(
                &self.day,
                1,
                kind,
                &data,
                self.domain.chain_hash,
            )
            .unwrap()
        };
        let payment = UnsignedPaymentV2 {
            everyday_intent: None,
            chain_id: self.domain.chain_id.clone(),
            genesis_hash: bytes_to_hex(&self.domain.genesis),
            protocol_version: self.domain.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.into(),
            transaction_kind: PAYMENT_V2_TRANSACTION_KIND.into(),
            signature_algorithm_id: EVERYDAY.algorithm_id().into(),
            from: source.clone(),
            to: self.recipient.clone(),
            amount: 50,
            fee: 5000,
            sequence: 2,
            memos: vec![PaymentMemo {
                memo_type: String::new(),
                memo_format: String::new(),
                memo_data: "01".into(),
            }],
        };
        batch.payments_v2.push(
            serde_json::from_slice(&sign("payment", serde_json::to_vec(&payment).unwrap()))
                .unwrap(),
        );
        batch.asset_transactions.push(self.appointment());
        macro_rules! business {
            ($field:ident, $family:literal, $unsigned:ident, $kind:ident, $op:expr, $seq:literal) => {{
                let tx = $unsigned {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: self.domain.chain_id.clone(),
                    genesis_hash: bytes_to_hex(&self.domain.genesis),
                    protocol_version: self.domain.protocol_version,
                    address_namespace: ADDRESS_NAMESPACE.into(),
                    transaction_kind: $kind.into(),
                    signature_algorithm_id: EVERYDAY.algorithm_id().into(),
                    source: source.clone(),
                    fee: 5000,
                    sequence: $seq,
                    operation: $op,
                };
                batch.$field.push(
                    serde_json::from_slice(&sign($family, serde_json::to_vec(&tx).unwrap()))
                        .unwrap(),
                );
            }};
        }
        business!(
            escrow_transactions,
            "escrow",
            UnsignedEscrowTransaction,
            ESCROW_CREATE_TRANSACTION_KIND,
            EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
                owner: source.clone(),
                recipient: self.recipient.clone(),
                asset_id: "PFT".into(),
                amount: 10,
                condition: escrow_condition_hash("fit").unwrap(),
                finish_after: 0,
                cancel_after: 1000,
            }),
            4
        );
        business!(
            nft_transactions,
            "nft",
            UnsignedNftTransaction,
            NFT_MINT_TRANSACTION_KIND,
            NftTransactionOperation::NftMint(NftMintOperation {
                issuer: source.clone(),
                collection_id: "FIT".into(),
                serial: 1,
                owner: source.clone(),
                metadata_hash: "ab".repeat(32),
                metadata_uri: String::new(),
                flags: NFT_FLAG_TRANSFERABLE,
                collection_flags: 0,
                issuer_transfer_fee: 0,
            }),
            5
        );
        business!(
            offer_transactions,
            "offer",
            UnsignedOfferTransaction,
            OFFER_CANCEL_TRANSACTION_KIND,
            OfferTransactionOperation::OfferCancel(OfferCancelOperation {
                owner: source.clone(),
                offer_id: "aa".repeat(48)
            }),
            6
        );
        let key = self.day.restore().unwrap();
        let deposit = OwnedDepositV1 {
            everyday_intent: None,
            domain: FastSwapChainDomainV1 {
                chain_id: self.domain.chain_id.clone(),
                genesis_hash: FastSwapOpaqueHashV1(self.domain.genesis),
                protocol_version: self.domain.protocol_version,
            },
            source_address: source.clone(),
            source_pubkey: key.public_key.clone(),
            sequence: 3,
            fee_pft: 1,
            destination_owner_pubkey: key.public_key,
            asset: "PFT".into(),
            amount_atoms: 17,
            valid_through_height: 100,
            nonce: [42; 32],
        };
        batch.fastlane_primary_transactions.push(
            serde_json::from_slice(&sign(
                "owned-deposit",
                serde_json::to_vec(&deposit).unwrap(),
            ))
            .unwrap(),
        );
        let leg = |owner: String, recipient: String, asset_id: String| AtomicSwapLeg {
            everyday_intent: Some(root_accounts::EverydayIntent {
                chain_hash: self.domain.chain_hash,
                epoch: 1,
            }),
            root_authority: None,
            owner,
            recipient,
            issuer: root_accounts::RootAddress([15; 32]).to_string(),
            asset_id,
            amount: 50,
            sequence: 1,
            fee: 1000,
        };
        let unsigned = UnsignedAtomicSwapTransaction {
            chain_id: self.domain.chain_id.clone(),
            genesis_hash: bytes_to_hex(&self.domain.genesis),
            protocol_version: self.domain.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.into(),
            signature_algorithm_id: EVERYDAY.algorithm_id().into(),
            rfq_hash: "11".repeat(48),
            market_envelope_hash: "44".repeat(48),
            nav_epoch: 59,
            expires_at_height: 100,
            swap_nonce: "22".repeat(48),
            leg_0: leg(source.clone(), self.recipient.clone(), "11".repeat(48)),
            leg_1: leg(self.recipient.clone(), source, "22".repeat(48)),
        };
        let bytes = serde_json::to_vec(&unsigned).unwrap();
        batch
            .atomic_swap_transactions
            .push(SignedAtomicSwapTransaction {
                authorization_0: serde_json::from_slice(&sign("swap-leg-0", bytes.clone()))
                    .unwrap(),
                authorization_1: serde_json::from_slice(&sign("swap-leg-1", bytes)).unwrap(),
                unsigned,
            });
        batch
    }
}

#[test]
fn same_answer_as_the_block() {
    use postfiat_mempool_dag::{
        check_account_budget_with_external_work, check_pre_execution_budget,
    };
    let mut seed = 413u64;
    let mut refused = 0;
    for room in [1, 2, 3, 4, APPOINT_WORK] {
        let chain = Chain::new(room, 1);
        let samples = chain.samples();
        let genesis = NodeStore::new(&chain.dir).read_genesis().unwrap();
        let domain = mempool_batch_domain(&genesis);
        for n in 0..200 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let mut batch = TransactionBatch::new("0".repeat(96), vec![]);
            macro_rules! submit {
                ($field:ident,$call:ident,$options:ident,$json:ident,$part:ident) => {{
                    let mut tx = samples.$field[0].clone();
                    tx.unsigned.$part = 1 + (seed >> 32);
                    batch.$field.push(tx.clone());
                    $call($options {
                        data_dir: chain.dir.clone(),
                        $json: serde_json::to_string(&tx).unwrap(),
                    })
                    .map(|_| ())
                }};
            }
            let result = match n % 8 {
                0 => submit!(
                    transactions,
                    submit_signed_transfer_json_to_mempool,
                    SignedTransferJsonSubmitOptions,
                    signed_transfer_json,
                    sequence
                ),
                1 => submit!(
                    payments_v2,
                    submit_signed_payment_v2_json_to_mempool,
                    SignedPaymentV2JsonSubmitOptions,
                    signed_payment_v2_json,
                    sequence
                ),
                2 => submit!(
                    asset_transactions,
                    submit_signed_asset_transaction_json_to_mempool,
                    SignedAssetTransactionJsonSubmitOptions,
                    signed_asset_transaction_json,
                    sequence
                ),
                3 => submit!(
                    atomic_swap_transactions,
                    submit_signed_atomic_swap_transaction_json_to_mempool,
                    SignedAtomicSwapTransactionJsonSubmitOptions,
                    signed_atomic_swap_transaction_json,
                    nav_epoch
                ),
                4 => submit!(
                    escrow_transactions,
                    submit_signed_escrow_transaction_json_to_mempool,
                    SignedEscrowTransactionJsonSubmitOptions,
                    signed_escrow_transaction_json,
                    sequence
                ),
                5 => submit!(
                    nft_transactions,
                    submit_signed_nft_transaction_json_to_mempool,
                    SignedNftTransactionJsonSubmitOptions,
                    signed_nft_transaction_json,
                    sequence
                ),
                6 => submit!(
                    offer_transactions,
                    submit_signed_offer_transaction_json_to_mempool,
                    SignedOfferTransactionJsonSubmitOptions,
                    signed_offer_transaction_json,
                    sequence
                ),
                _ => {
                    let mut tx = samples.fastlane_primary_transactions[0].clone();
                    let FastLanePrimaryOperationV1::OwnedDeposit { signed } = &mut tx.operation
                    else {
                        unreachable!()
                    };
                    signed.deposit.sequence = 1 + (seed >> 32);
                    batch.fastlane_primary_transactions.push(tx.clone());
                    admit_fastlane_primary_to_mempool(&chain.dir, tx).map(|_| ())
                }
            };
            let fits = serde_json::to_vec(&format!(
                "{}\n",
                serde_json::to_string_pretty(&batch).unwrap()
            ))
            .unwrap()
            .len()
                <= MAX_VALIDATOR_LOOP_BLOCK_BYTES
                && check_pre_execution_budget(&batch).is_ok()
                && check_account_budget_with_external_work(&domain, &batch, |_| false, 0).is_ok();
            let block_refusal = result
                .as_ref()
                .is_err_and(|e| e.to_string() == "exceeds_block_limits");
            assert_eq!(
                !block_refusal,
                fits,
                "family {} room {room}: {result:?}",
                n % 8
            );
            refused += usize::from(block_refusal);
        }
    }
    assert!(refused > 0 && refused < 1000);
    eprintln!("1000 singleton decisions, {refused} over budget");
}

struct Programs(Vec<std::process::Child>);
impl Drop for Programs {
    fn drop(&mut self) {
        for p in &mut self.0 {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}

fn start_program(
    dir: &Path,
    binary: &std::ffi::OsStr,
    topology: &Path,
    wallet: bool,
) -> std::process::Child {
    let mut cmd = std::process::Command::new(binary);
    cmd.env("POSTFIAT_PREWARM_SHIELDED_VERIFIER", "1")
        .env("POSTFIAT_VALIDATOR_SESSION_HELLO", "v2");
    let log = fs::File::create(dir.join(if wallet {
        "wallet.log"
    } else {
        "validator.log"
    }))
    .unwrap();
    if wallet {
        cmd.args([
            "rpc-serve",
            "--port",
            "0",
            "--allow-mempool-submit",
            "--spool-dir",
        ])
        .arg(dir.join("spool"))
        .arg("--ready-file")
        .arg(dir.join("ready"));
    } else {
        cmd.args(["transport-validator-node", "--topology"])
            .arg(topology)
            .arg("--key-file")
            .arg(dir.join(VALIDATOR_KEYS_FILE))
            .arg("--vote-dir")
            .arg(dir.join("votes"))
            .args([
                "--poll-ms",
                "15",
                "--heartbeat-ms",
                "60000",
                "--view-timeout-ms",
                "15000",
                "--max-block-transactions",
                "1",
            ]);
    }
    cmd.args([
        "--unsafe-devnet-file-signer",
        "--unsafe-devnet-json-storage",
        "--bind-host",
        "127.0.0.1",
        "--data-dir",
    ])
    .arg(dir)
    .stdout(log.try_clone().unwrap())
    .stderr(log)
    .spawn()
    .unwrap()
}

fn topology(chain: &Chain, seats: usize) -> PathBuf {
    let path = chain.dir.join("topology.json");
    let listeners: Vec<_> = (0..seats)
        .map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap())
        .collect();
    let peers: Vec<_> = listeners
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let addr = l.local_addr().unwrap();
            postfiat_network::PeerInfo {
                node_id: format!("validator-{i}"),
                host: "127.0.0.1".into(),
                p2p_port: addr.port(),
                rpc_port: addr.port() + 1,
                p2p_address: addr.to_string(),
            }
        })
        .collect();
    let topology = postfiat_network::NetworkTopology {
        topology_id: "fit".into(),
        chain_id: chain.domain.chain_id.clone(),
        genesis_hash: bytes_to_hex(&chain.domain.genesis),
        protocol_version: chain.domain.protocol_version,
        peers,
    };
    fs::write(&path, serde_json::to_vec(&topology).unwrap()).unwrap();
    path
}

fn wait_for(programs: &mut Programs, mut ready: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !ready() {
        for p in &mut programs.0 {
            assert!(
                p.try_wait().unwrap().is_none(),
                "validator or wallet exited"
            );
        }
        assert!(start.elapsed().as_secs() < 90, "no progress");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
#[ignore = "needs FIT_NEW and a local network lane"]
fn old_list_is_cleaned_both_starts() {
    let binary = std::env::var_os("FIT_NEW").unwrap();
    for wallet in [true, false] {
        let seats = if wallet { 1 } else { 2 };
        let chain = Chain::new(APPOINT_WORK - 1, seats);
        let pool = chain.seed();
        let expected = format!(
            "mempool removed {}: exceeds_block_limits",
            pool.pending_asset_transactions[0].tx_id
        );
        let file = chain.dir.join(if wallet {
            "wallet.log"
        } else {
            "validator.log"
        });
        let mut programs = Programs(vec![start_program(
            &chain.dir,
            &binary,
            &topology(&chain, seats as usize),
            wallet,
        )]);
        let store = NodeStore::new(&chain.dir);
        wait_for(&mut programs, || {
            fs::read_to_string(&file).unwrap().contains(&expected)
        });
        wait_for(&mut programs, || store.read_mempool().unwrap().len() == 10);
        drop(programs);
        if wallet {
            chain.commit(10);
            let receipts = store.read_receipts().unwrap();
            assert_eq!(receipts.len(), 10);
            assert!(receipts.iter().all(|r| r.accepted));
        }
        assert_eq!(
            fs::read_to_string(file).unwrap().matches(&expected).count(),
            1
        );
    }
}

#[test]
#[ignore = "set FIT_OLD and FIT_NEW to the two node binaries"]
fn old_and_new_together() {
    use super::fastpay_payment_safety::{copy_fastpay_node_dir, rewrite_fastpay_node_id};
    let old = std::env::var_os("FIT_OLD").unwrap();
    let new = std::env::var_os("FIT_NEW").unwrap();
    let chain = Chain::new(3072, 6);
    let topology = topology(&chain, 6);
    let samples = chain.samples();
    let store = NodeStore::new(&chain.dir);
    // Swaps and offers need assets of this chain. They are compared in the tests of one process.
    let dirs: Vec<_> = (0..6)
        .map(|i| {
            if i == 0 {
                return chain.dir.clone();
            }
            let peer = chain.dir.with_extension(format!("v{i}"));
            copy_fastpay_node_dir(&chain.dir, &peer);
            rewrite_fastpay_node_id(&peer, &format!("validator-{i}"));
            peer
        })
        .collect();
    let mut programs = Programs(Vec::new());
    for (i, dir) in dirs.iter().enumerate() {
        for name in [VALIDATOR_KEYS_FILE, "validator_link_keys.json"] {
            let path = dir.join(name);
            let mut file: ValidatorKeyFile =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            file.validators
                .retain(|k| k.node_id == format!("validator-{i}"));
            write_validator_key_file(&path, &file).unwrap();
        }
        programs.0.push(start_program(
            dir,
            if i % 2 == 0 { &old } else { &new },
            &topology,
            false,
        ));
    }
    wait_for(&mut programs, || {
        dirs.iter()
            .all(|d| d.join("validator-loop/heartbeat.json").exists())
    });
    for height in 1..=100u64 {
        let proposer = block_proposer(BlockProposerOptions {
            data_dir: chain.dir.clone(),
            block_height: height,
            view: 0,
        })
        .unwrap()
        .proposer;
        let index = (proposer
            .strip_prefix("validator-")
            .unwrap()
            .parse::<usize>()
            .unwrap()
            + 1)
            % 6;
        let data_dir = dirs[index].clone();
        // As the programs do: between the save of a block and the clearing of the list, ask again.
        macro_rules! submit {
            ($call:ident,$opts:ident,$field:ident,$tx:expr) => {{
                let start = std::time::Instant::now();
                loop {
                    match $call($opts {
                        data_dir: data_dir.clone(),
                        $field: serde_json::to_string(&$tx).unwrap(),
                    }) {
                        Err(e)
                            if e.to_string().contains("blocked by stale pending")
                                && start.elapsed().as_secs() < 10 =>
                        {
                            std::thread::sleep(std::time::Duration::from_millis(20))
                        }
                        result => {
                            result.unwrap();
                            break;
                        }
                    }
                }
            }};
        }
        match height {
            1 => submit!(
                submit_signed_asset_transaction_json_to_mempool,
                SignedAssetTransactionJsonSubmitOptions,
                signed_asset_transaction_json,
                samples.asset_transactions[0]
            ),
            3 => submit!(
                submit_signed_payment_v2_json_to_mempool,
                SignedPaymentV2JsonSubmitOptions,
                signed_payment_v2_json,
                samples.payments_v2[0]
            ),
            4 => {
                admit_fastlane_primary_to_mempool(
                    &data_dir,
                    samples.fastlane_primary_transactions[0].clone(),
                )
                .unwrap();
            }
            5 => submit!(
                submit_signed_escrow_transaction_json_to_mempool,
                SignedEscrowTransactionJsonSubmitOptions,
                signed_escrow_transaction_json,
                samples.escrow_transactions[0]
            ),
            6 => submit!(
                submit_signed_nft_transaction_json_to_mempool,
                SignedNftTransactionJsonSubmitOptions,
                signed_nft_transaction_json,
                samples.nft_transactions[0]
            ),
            _ => submit!(
                submit_signed_transfer_json_to_mempool,
                SignedTransferJsonSubmitOptions,
                signed_transfer_json,
                chain.transfer(height - 1)
            ),
        }
        wait_for(&mut programs, || {
            dirs.iter().all(|d| {
                NodeStore::new(d)
                    .read_chain_tip()
                    .is_ok_and(|tip| tip.height >= height)
            })
        });
        let tip = store.read_chain_tip().unwrap();
        let hash = |d: &Path| {
            hash_hex(
                "fit-ledger",
                &serde_json::to_vec(&NodeStore::new(d).read_ledger().unwrap()).unwrap(),
            )
        };
        let ledger = hash(&chain.dir);
        for dir in &dirs {
            let peer = NodeStore::new(dir);
            assert_eq!(peer.read_chain_tip().unwrap().block_hash, tip.block_hash);
            assert_eq!(hash(dir), ledger);
            let receipts = peer.read_receipts().unwrap();
            assert_eq!(receipts.len(), height as usize);
            assert!(receipts.last().unwrap().accepted);
        }
        eprintln!(
            "{height} from={index} proposer={proposer} {} {ledger}",
            tip.block_hash
        );
    }
    drop(programs);
    let blocks = store.read_blocks().unwrap();
    assert_eq!(blocks.len(), 100);
    assert_eq!(
        blocks
            .blocks
            .iter()
            .map(|b| &b.header.proposer)
            .collect::<BTreeSet<_>>()
            .len(),
        6
    );
    for dir in &dirs {
        assert_eq!(NodeStore::new(dir).read_blocks().unwrap(), blocks);
        assert!(fs::read_to_string(dir.join("validator-loop/events.jsonl"))
            .unwrap()
            .contains("tx_shared"));
    }
}

mod asset_bytes {
    use super::super::genesis_external_lane_tests::{
        lane_genesis, release_path::lock_proof_with_extra_log,
    };
    use super::*;
    use postfiat_crypto_provider::signature::{keygen, sign};
    use postfiat_types::validator_profile::ACTIVE;

    // Vary a second event in a genuine receipt and sign each resulting checkpoint.
    #[test]
    fn removed_while_running() {
        if check_removal_log(1) {
            return;
        }
        check_release(true);
    }

    #[test]
    fn too_large_is_refused() {
        check_release(false);
    }

    fn check_release(stale: bool) {
        let mut genesis = lane_genesis("fit-release", 1);
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        let n = 10;
        let keys: Vec<_> = (0..n).map(|_| keygen(ACTIVE).unwrap()).collect();
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1([0; 48]),
                    protocol_version: genesis.protocol_version,
                },
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: n as u16,
                quorum: (2 * n / 3 + 1) as u16,
            },
            validators: keys
                .iter()
                .enumerate()
                .map(|(i, k)| FastSwapValidatorV1 {
                    validator_id: format!("validator-{i:02}"),
                    public_key: k.public_key.clone(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().unwrap();
        let lane = &mut genesis.external_lanes.as_mut().unwrap()[0];
        lane.policy.committee_epoch = 1;
        lane.policy.committee_root =
            format!("0x{}", bytes_to_hex(&committee.domain.committee_root.0));
        use super::super::genesis_external_lane_tests::release_path::l1;
        let recipient = root_accounts::RootAddress([32; 32]).to_string();
        let lengths = (41_000..=50_000).step_by(500);
        let roots = lengths
            .clone()
            .map(|len| {
                let proof =
                    lock_proof_with_extra_log(&genesis, &recipient, &committee, 1, 100_000, len);
                l1::seal(
                    8453,
                    1001,
                    proof.checkpoint_certificate.checkpoint.receipts_root,
                    604800,
                )
                .l1_receipts_root
            })
            .collect();
        genesis.external_lanes.as_mut().unwrap()[0]
            .policy
            .settlement = Some(l1::config(roots));
        let chain = Chain::with_genesis(genesis);
        let store = NodeStore::new(&chain.dir);
        let genesis = store.read_genesis().unwrap();
        committee.domain.chain.genesis_hash = FastSwapOpaqueHashV1(chain.domain.genesis);
        let mut ledger = store.read_ledger().unwrap();
        ledger.fastswap_committees.push(committee.clone());
        store.write_ledger(&ledger).unwrap();
        chain.asset(&chain.appointment()).unwrap();
        chain.commit(1);
        let owner = chain.root.address.to_string();
        let make = |extra| {
            let mut proof =
                lock_proof_with_extra_log(&genesis, &recipient, &committee, 1, 100_000, extra);
            let cert = &mut proof.checkpoint_certificate;
            for (member, key) in committee.validators.iter().zip(&keys) {
                let mut vote = EthereumCheckpointVoteV1 {
                    validator_id: member.validator_id.clone(),
                    signature: vec![],
                };
                vote.signature = sign(
                    ACTIVE,
                    &key.private_key,
                    ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1,
                    &vote.signing_bytes(&cert.checkpoint).unwrap(),
                )
                .unwrap();
                cert.votes.push(vote);
            }
            let operation =
                AssetTransactionOperation::ExternalLaneReleaseV1(ExternalLaneReleaseOperationV1 {
                    finality: Some(l1::seal(8453, 1001, cert.checkpoint.receipts_root, 604800)),
                    submitter: owner.clone(),
                    lane_id: "base-erc20".into(),
                    source_chain_id: 8453,
                    lock_contract_address: genesis.external_lanes()[0]
                        .policy
                        .lock_contract_address
                        .clone(),
                    lock_nonce: 1,
                    amount_atoms: 100_000,
                    recipient: recipient.clone(),
                    proof,
                });
            let unsigned = UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.into(),
                transaction_kind: operation.transaction_kind().into(),
                signature_algorithm_id: ACTIVE.algorithm_id().into(),
                source: owner.clone(),
                fee: 1_000_000,
                sequence: 1,
                operation,
            };
            let signed = postfiat_rpc_sdk::root_accounts::sign_everyday_transaction(
                &chain.day,
                1,
                "asset",
                &serde_json::to_vec(&unsigned).unwrap(),
            )
            .unwrap();
            let tx: SignedAssetTransaction = serde_json::from_slice(&signed).unwrap();
            let mut block = TransactionBatch::new("0".repeat(96), vec![]);
            block.asset_transactions.push(tx.clone());
            let bytes = measure("bridge", &block);
            (tx, bytes)
        };
        let limit = MAX_VALIDATOR_LOOP_BLOCK_BYTES;
        let mut points = lengths.map(make);
        let mut low = points.next().unwrap();
        let high = loop {
            let point = points.next().expect("upper byte boundary");
            if point.1 > limit {
                break point;
            }
            low = point;
        };
        let (large, above) = high;
        let (small, below) = low;
        eprintln!("signed singleton bytes {below} < {limit} < {above}");
        assert!(below < limit && limit < above);
        assert_eq!(
            chain.asset(&large).unwrap_err().to_string(),
            "exceeds_block_limits"
        );
        assert!(store.read_mempool().unwrap().is_empty());
        chain.asset(&small).unwrap();
        if stale {
            let mut pool = store.read_mempool().unwrap();
            let id = asset_transaction_tx_id(&large);
            eprintln!("release expected {id}");
            pool.pending_asset_transactions
                .insert(0, MempoolAssetTransactionEntry::new(id, large));
            store.write_mempool(&pool).unwrap();
        }
        assert_eq!(chain.commit(1).asset_transactions, [small]);
        assert!(store.read_mempool().unwrap().is_empty());
        assert_eq!(
            store.read_ledger().unwrap().external_lanes[0].released_atoms,
            100_000
        );
    }
}

fn measure(label: &str, batch: &TransactionBatch) -> usize {
    let compact = serde_json::to_vec(batch).unwrap().len();
    let written = serde_json::to_vec(&format!(
        "{}\n",
        serde_json::to_string_pretty(batch).unwrap()
    ))
    .unwrap()
    .len();
    let counted =
        crate::consensus_artifacts::written_batch_bytes(batch, MAX_VALIDATOR_LOOP_BLOCK_BYTES)
            .unwrap();
    // Counting stops inside the character that passes the limit, one or two bytes beyond it.
    if written <= MAX_VALIDATOR_LOOP_BLOCK_BYTES {
        assert_eq!(counted, written);
    } else {
        assert!((1..=2).contains(&(counted - MAX_VALIDATOR_LOOP_BLOCK_BYTES)));
    }
    eprintln!(
        "factor {label} compact={compact} written={written} work={}",
        postfiat_mempool_dag::account_verification_units(batch)
    );
    written
}

#[test]
fn same_answer_as_the_block_boundaries() {
    use postfiat_mempool_dag as dag;
    let chain = Chain::new(3072, 1);
    let genesis = NodeStore::new(&chain.dir).read_genesis().unwrap();
    let domain = mempool_batch_domain(&genesis);
    let mut batch = TransactionBatch::new("0".repeat(96), vec![]);
    let mut tx = chain.appointment();
    let owner = tx.unsigned.source.clone();
    let mut market = super::atomic_swap_consensus::atomic_node_market_ops_operation(
        &owner,
        &"11".repeat(48),
        &"aa".repeat(48),
        1,
    );
    let policy = &mut market.policy_inputs;
    policy.discount_observations.resize(
        MAX_MARKET_OPS_OBSERVATIONS,
        policy.discount_observations[0].clone(),
    );
    policy.premium_observations.resize(
        MAX_MARKET_OPS_OBSERVATIONS,
        policy.premium_observations[0].clone(),
    );
    policy
        .cost_to_restore_14d_usd_e8
        .resize(MAX_MARKET_OPS_COST_SAMPLES, 1);
    policy
        .cost_to_restore_90d_usd_e8
        .resize(MAX_MARKET_OPS_COST_SAMPLES, 1);
    tx.unsigned.operation = AssetTransactionOperation::MarketOpsFinalize(market);
    tx.unsigned.transaction_kind = tx.unsigned.operation.transaction_kind().into();
    batch.asset_transactions.push(tx);
    let cap = dag::MAX_BATCH_PAYLOAD_BYTES - 2 * root_accounts::MAX_ROOT_RPC_BYTES;
    let compare = |block: &TransactionBatch, label: &str| {
        let written = measure(label, block);
        let fits = dag::check_pre_execution_budget(block).is_ok()
            && dag::check_account_budget_with_external_work(&domain, block, |_| false, 0).is_ok()
            && written <= MAX_VALIDATOR_LOOP_BLOCK_BYTES;
        let result = chain.asset(&block.asset_transactions[0]);
        assert_eq!(
            result.is_err_and(|e| e.to_string() == "exceeds_block_limits"),
            !fits
        );
    };
    let target = cap - 1;
    let start = serde_json::to_vec(&batch).unwrap().len();
    eprintln!("market full lists initial {start}");
    let AssetTransactionOperation::MarketOpsFinalize(op) =
        &mut batch.asset_transactions[0].unsigned.operation
    else {
        unreachable!()
    };
    let p = &mut op.policy_inputs;
    if start > target {
        for obs in p
            .discount_observations
            .iter_mut()
            .chain(&mut p.premium_observations)
        {
            obs.price_usd_e8 = 1;
            obs.volume_usd_e8 = 1;
        }
    }
    let base = serde_json::to_vec(&batch).unwrap().len();
    let AssetTransactionOperation::MarketOpsFinalize(op) =
        &mut batch.asset_transactions[0].unsigned.operation
    else {
        unreachable!()
    };
    let p = &mut op.policy_inputs;
    let mut delta = target.checked_sub(base).unwrap();
    for val in p
        .cost_to_restore_14d_usd_e8
        .iter_mut()
        .skip(3)
        .chain(p.cost_to_restore_90d_usd_e8.iter_mut().skip(3))
    {
        let n = delta.min(37);
        *val = 10u128.pow(n as u32);
        delta -= n;
    }
    assert_eq!(serde_json::to_vec(&batch).unwrap().len(), target);
    compare(&batch, "market-full");
    for k in 0..16 {
        batch.asset_transactions[0].signature_hex.push('a');
        compare(&batch, &format!("market-{k}"));
    }
    let observation = VaultBridgeWithdrawalExecutionObservation {
        tx_exists: true,
        receipt_status: 1,
        source_chain_id: 8453,
        vault_address: "11".repeat(20),
        token_address: "22".repeat(20),
        recipient: "33".repeat(20),
        amount_atoms: 1,
        withdrawal_id: "44".repeat(32),
        withdrawal_packet_hash: "55".repeat(32),
        block_hash: "66".repeat(32),
        tx_hash: "77".repeat(32),
        log_index: 1,
        confirmation_depth: 12,
    };
    let observer = VaultBridgeWithdrawalExecutionAttestation {
        observer_scheme: Some(root_accounts::ROOT.algorithm_id().into()),
        account_grant: None,
        attestor: owner.clone(),
        observation_root: "ab".repeat(48),
        signature_hex: "01".repeat(root_accounts::ROOT.signature_len()),
        observation,
    };
    for n in 4..=13 {
        let op = VaultBridgeRedeemSettleOperation {
            issuer_or_redemption_account: owner.clone(),
            asset_id: "11".repeat(48),
            redemption_id: "22".repeat(48),
            settlement_receipt_hash: "33".repeat(48),
            settled_atoms: 1,
            withdrawal_observations: vec![observer.clone(); n],
        };
        let tx = &mut batch.asset_transactions[0];
        tx.unsigned.operation = AssetTransactionOperation::VaultBridgeRedeemSettle(op);
        tx.unsigned.transaction_kind = tx.unsigned.operation.transaction_kind().into();
        compare(&batch, &format!("redeem-{n}"));
    }
}

#[test]
fn too_large_is_refused_fastlane() {
    use postfiat_crypto_provider::signature::{keygen, sign};
    use postfiat_types::validator_profile::ACTIVE;
    let chain = Chain::new(3072, 1);
    let store = NodeStore::new(&chain.dir);
    let mut ledger = store.read_ledger().unwrap();
    let keys: Vec<_> = (0..25).map(|_| keygen(ACTIVE).unwrap()).collect();
    let make_committee = |epoch, n: usize| {
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: chain.domain.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1(chain.domain.genesis),
                    protocol_version: chain.domain.protocol_version,
                },
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
                committee_epoch: epoch,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: n as u16,
                quorum: (2 * n / 3 + 1) as u16,
            },
            validators: keys
                .iter()
                .take(n)
                .enumerate()
                .map(|(i, k)| FastSwapValidatorV1 {
                    validator_id: format!("validator-{i:02}"),
                    public_key: k.public_key.clone(),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().unwrap();

        committee
    };
    let current = make_committee(1, 12);
    ledger.fastswap_committees.push(current.clone());
    store.write_ledger(&ledger).unwrap();
    let mut last = None;
    let mut refused = false;
    let state = postfiat_types::FastLaneStateV1 {
        schema_version: 1,
        committee: current.domain.clone(),
        objects: Default::default(),
        reservations: Default::default(),
        swaps: Default::default(),
        imported_deposits: Default::default(),
        exit_claims: Default::default(),
        terminal_tombstones: Default::default(),
        asset_rules: Default::default(),
        holder_permits: Default::default(),
        revoked_holder_permits: Default::default(),
        policy_snapshots: Default::default(),
        prepare_fences: Default::default(),
        pending_fee_burns: Default::default(),
        anchored_checkpoints: Default::default(),
    };
    let checkpoint = postfiat_execution::fastswap_checkpoint::build_fastlane_checkpoint(
        &state, &ledger, None, 1,
    )
    .expect("final checkpoint");
    assert!(checkpoint.drain_ready, "{checkpoint:?}");
    let quorum = usize::from(current.domain.quorum);
    let final_checkpoint = postfiat_types::FastLaneCheckpointCertificateV1 {
        votes: keys
            .iter()
            .enumerate()
            .take(quorum)
            .map(|(index, key)| {
                let mut vote = postfiat_types::FastLaneCheckpointVoteV1 {
                    checkpoint: checkpoint.clone(),
                    validator_id: format!("validator-{index:02}"),
                    signature: Vec::new(),
                };
                vote.signature = sign(
                    ACTIVE,
                    &key.private_key,
                    postfiat_types::FASTLANE_CHECKPOINT_CONTEXT_V1,
                    &vote.signing_bytes().expect("vote bytes"),
                )
                .expect("checkpoint vote");
                vote
            })
            .collect(),
    };

    let anchor = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::AnchorCheckpoint {
            submission_fee: None,
            certificate: final_checkpoint.clone(),
        },
    };
    admit_fastlane_primary_to_mempool(&chain.dir, anchor).unwrap();
    chain.commit(1);
    for size in [10, 12, 13, 14, 15, 16, 18, 20, 25] {
        let next = make_committee(2, size);
        let action = postfiat_types::FastLaneControlActionV1::ActivateCommittee {
            committee: next.clone(),
            final_checkpoint: final_checkpoint.clone(),
        };
        let digest = action.digest().expect("action digest");
        let votes = keys
            .iter()
            .enumerate()
            .take(quorum)
            .map(|(index, key)| {
                let mut vote = postfiat_types::FastLaneControlVoteV1 {
                    committee: current.domain.clone(),
                    action_digest: digest,
                    validator_id: format!("validator-{index:02}"),
                    signature: Vec::new(),
                };
                vote.signature = sign(
                    ACTIVE,
                    &key.private_key,
                    postfiat_types::FASTLANE_CONTROL_CONTEXT_V1,
                    &vote.signing_bytes().expect("vote bytes"),
                )
                .expect("control vote");
                vote
            })
            .collect();

        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::Control {
                submission_fee: None,
                certificate: FastLaneControlCertificateV1 { action, votes },
            },
        };
        let mut block = TransactionBatch::new("0".repeat(96), vec![]);
        block.fastlane_primary_transactions.push(tx.clone());
        let written = measure(&format!("committee-12-{size}"), &block);
        if written > MAX_VALIDATOR_LOOP_BLOCK_BYTES {
            assert_eq!(
                admit_fastlane_primary_to_mempool(&chain.dir, tx)
                    .unwrap_err()
                    .to_string(),
                "exceeds_block_limits"
            );
            refused = true;
        } else {
            last = Some(tx);
        }
    }
    assert!(refused);
    let tx = last.unwrap();
    let FastLanePrimaryOperationV1::Control { certificate, .. } = &tx.operation else {
        unreachable!()
    };
    let mut ledger = store.read_ledger().unwrap();
    ledger.scheduled_lane_control = Some(root_accounts::ScheduledLaneControl {
        governance_nonce: 1,
        effective_height: 2,
        committee: current.domain.clone(),
        action_digest: certificate.action.digest().unwrap(),
    });
    store.write_ledger(&ledger).unwrap();
    admit_fastlane_primary_to_mempool(&chain.dir, tx.clone()).unwrap();
    assert_eq!(chain.commit(1).fastlane_primary_transactions, [tx]);
}
