// A block can be visible before its payments leave the pending list (#811).
// `escrow_fee_quote`, `nft_fee_quote`, `offer_fee_quote` and `asset_fee_quote`
// run the pending list too, so while a committed payment is still listed they
// must keep working, for any account, as `transfer_fee_quote` does (#825).
use super::*;

const OTHER: &str = "pf0000000000000000000000000000000000000002";
const SINK: &str = "pf0000000000000000000000000000000000000003";

struct Fixture {
    data_dir: PathBuf,
    faucet: String,
    payments: Vec<MempoolEntry>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.data_dir);
    }
}

impl Fixture {
    fn store(&self) -> NodeStore {
        NodeStore::new(&self.data_dir)
    }

    fn apply_pending(&self, max_transactions: usize) {
        let batch_file = self.data_dir.join("pending.batch.json");
        create_mempool_batch(MempoolBatchOptions {
            data_dir: self.data_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions,
        })
        .expect("mempool batch");
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: self.data_dir.clone(),
            batch_file,
            certificate_file: None,
        })
        .expect("apply batch");
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    }

    /// Apply the first `committed` listed payments as a block does, and put
    /// them back on the pending list: cleanup has not run yet.
    fn commit_first(&self, committed: usize) {
        let listed = self.store().read_mempool().unwrap();
        self.apply_pending(committed);
        self.store().write_mempool(&listed).unwrap();
    }

    fn list(&self, entries: &[&MempoolEntry]) {
        let mut mempool = MempoolState::empty();
        mempool.pending = entries.iter().map(|e| (*e).clone()).collect();
        self.store().write_mempool(&mempool).unwrap();
    }

    fn escrow(&self, source: &str) -> io::Result<EscrowFeeQuoteReport> {
        let to = if source == OTHER { &self.faucet } else { OTHER };
        escrow_fee_quote(EscrowFeeQuoteOptions {
            data_dir: self.data_dir.clone(),
            source: source.to_string(),
            operation_json: serde_json::to_string(&EscrowTransactionOperation::EscrowCreate(
                EscrowCreateOperation {
                    owner: source.to_string(),
                    recipient: to.to_string(),
                    asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                    amount: 1,
                    condition: "committed-listed".to_string(),
                    finish_after: 0,
                    cancel_after: 50,
                },
            ))
            .unwrap(),
            sequence: None,
        })
    }

    fn nft(&self, source: &str) -> io::Result<NftFeeQuoteReport> {
        nft_fee_quote(NftFeeQuoteOptions {
            data_dir: self.data_dir.clone(),
            source: source.to_string(),
            operation_json: serde_json::json!({
                "operation": "nft_mint",
                "issuer": source,
                "collection_id": "committed-listed",
                "serial": 1,
                "owner": source,
                "metadata_hash": "ab".repeat(32)
            })
            .to_string(),
            sequence: None,
        })
    }

    fn offer(&self, source: &str) -> io::Result<OfferFeeQuoteReport> {
        offer_fee_quote(OfferFeeQuoteOptions {
            data_dir: self.data_dir.clone(),
            source: source.to_string(),
            operation_json: serde_json::to_string(&OfferTransactionOperation::OfferCreate(
                OfferCreateOperation {
                    owner: source.to_string(),
                    taker_gets_asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
                        .to_string(),
                    taker_gets_amount: 1,
                    taker_pays_asset_id: "cd".repeat(48),
                    taker_pays_amount: 1,
                    expiration_height: 0,
                },
            ))
            .unwrap(),
            sequence: None,
        })
    }

    fn asset(&self, source: &str) -> io::Result<AssetFeeQuoteReport> {
        asset_fee_quote(AssetFeeQuoteOptions {
            data_dir: self.data_dir.clone(),
            source: source.to_string(),
            operation_json: serde_json::to_string(&AssetTransactionOperation::AssetCreate(
                AssetCreateOperation {
                    issuer: source.to_string(),
                    code: "CML".to_string(),
                    version: 1,
                    precision: 0,
                    display_name: "committed listed".to_string(),
                    max_supply: Some(10),
                    requires_authorization: false,
                    freeze_enabled: false,
                    clawback_enabled: false,
                },
            ))
            .unwrap(),
            sequence: None,
        })
    }
}

/// A devnet where OTHER is funded and the faucet has `payments` pending
/// payments to SINK, none committed yet.
fn setup(prefix: &str, payments: usize) -> Fixture {
    let data_dir = unique_test_dir(prefix);
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    let faucet = read_transfer_key_file(&data_dir, None)
        .expect("faucet key")
        .address;
    let mut f = Fixture {
        data_dir,
        faucet,
        payments: Vec::new(),
    };
    let pay = |to: &str, amount| {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: f.data_dir.clone(),
            key_file: None,
            to: to.to_string(),
            amount,
        })
        .expect("payment admitted")
    };
    pay(OTHER, 1_000_000);
    f.apply_pending(1);
    f.payments = (0..payments).map(|_| pay(SINK, 1_000)).collect();
    f
}

#[test]
fn escrow_fee_quote_works_while_a_committed_payment_is_still_listed() {
    let f = setup("escrow-quote-committed-payment", 1);
    let pending = f.escrow(OTHER).expect("quote with the payment pending");
    f.commit_first(1);
    let during = f
        .escrow(OTHER)
        .expect("quote while the committed payment is still listed");
    assert_eq!(during.minimum_fee, pending.minimum_fee);
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(during, f.escrow(OTHER).expect("quote after cleanup"));
}

#[test]
fn the_sender_escrow_quote_beside_a_committed_and_a_live_payment_matches_cleanup() {
    let f = setup("escrow-quote-committed-and-live", 2);
    // Payment 1 is in the block; payment 2 is still live.
    f.commit_first(1);
    assert_eq!(f.store().read_mempool().unwrap().len(), 2);
    let own = f
        .escrow(&f.faucet)
        .expect("own quote with a committed payment listed");
    assert_eq!(own.mempool_pending_for_sender, 1);
    assert_eq!(own.sequence, f.payments[1].transfer.unsigned.sequence + 1);
    let other = f
        .escrow(OTHER)
        .expect("other quote with a committed payment listed");
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(own, f.escrow(&f.faucet).expect("own quote after cleanup"));
    assert_eq!(other, f.escrow(OTHER).expect("other quote after cleanup"));
}

#[test]
fn a_sequence_gap_behind_a_committed_payment_still_fails_the_escrow_quote() {
    let f = setup("escrow-quote-committed-gap", 3);
    f.commit_first(1);
    // Payment 1 is committed and listed; payment 3 skips payment 2.
    f.list(&[&f.payments[0], &f.payments[2]]);
    let during = f
        .escrow(OTHER)
        .expect_err("sequence 3 is a gap")
        .to_string();
    // The error is the one the gap alone gives today.
    f.list(&[&f.payments[2]]);
    let alone = f
        .escrow(OTHER)
        .expect_err("sequence 3 alone is a gap")
        .to_string();
    assert_eq!(during, alone);
    assert!(
        during.starts_with(&format!(
            "mempool dry-run blocked by stale pending `{}`: bad_sequence: ",
            f.payments[2].tx_id
        )),
        "{during}"
    );
}

#[test]
fn escrow_fee_quote_works_while_a_committed_memo_payment_is_still_listed() {
    let f = setup("escrow-quote-committed-memo-payment", 0);
    let genesis = f.store().read_genesis().unwrap();
    let key = read_transfer_key_file(&f.data_dir, None).unwrap();
    let quote = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: f.data_dir.clone(),
        from: f.faucet.clone(),
        to: SINK.to_string(),
        amount: 1_000,
        sequence: None,
        memo_type: Some("74616700".to_string()),
        memo_format: Some(String::new()),
        memo_data: Some("2a".to_string()),
    })
    .unwrap();
    let unsigned = UnsignedPaymentV2 {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: f.faucet.clone(),
        to: SINK.to_string(),
        amount: 1_000,
        fee: quote.minimum_fee,
        sequence: quote.sequence,
        memos: vec![PaymentMemo {
            memo_type: "74616700".to_string(),
            memo_format: String::new(),
            memo_data: "2a".to_string(),
        }],
    };
    let private_key = hex_to_bytes(&key.private_key_hex).unwrap();
    let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).unwrap();
    let payment = SignedPaymentV2 {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    };
    submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
        data_dir: f.data_dir.clone(),
        signed_payment_v2_json: serde_json::to_string(&payment).unwrap(),
    })
    .expect("memo payment admitted");
    f.commit_first(1);
    assert_eq!(f.store().read_mempool().unwrap().pending_payment_v2.len(), 1);
    let own = f
        .escrow(&f.faucet)
        .expect("own quote while the committed memo payment is still listed");
    assert_eq!(own.mempool_pending_for_sender, 0);
    let other = f
        .escrow(OTHER)
        .expect("other quote while the committed memo payment is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(own, f.escrow(&f.faucet).expect("own quote after cleanup"));
    assert_eq!(other, f.escrow(OTHER).expect("other quote after cleanup"));
}

#[test]
fn nft_fee_quote_works_while_a_committed_payment_is_still_listed() {
    let f = setup("nft-quote-committed-payment", 1);
    f.commit_first(1);
    let during = f
        .nft(OTHER)
        .expect("quote while the committed payment is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(during, f.nft(OTHER).expect("quote after cleanup"));
}

#[test]
fn offer_fee_quote_works_while_a_committed_payment_is_still_listed() {
    let f = setup("offer-quote-committed-payment", 1);
    f.commit_first(1);
    let during = f
        .offer(OTHER)
        .expect("quote while the committed payment is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(during, f.offer(OTHER).expect("quote after cleanup"));
}

#[test]
fn asset_fee_quote_works_while_a_committed_payment_is_still_listed() {
    let f = setup("asset-quote-committed-payment", 1);
    f.commit_first(1);
    let during = f
        .asset(OTHER)
        .expect("quote while the committed payment is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(&f.data_dir).unwrap(), 1);
    assert_eq!(during, f.asset(OTHER).expect("quote after cleanup"));
}
