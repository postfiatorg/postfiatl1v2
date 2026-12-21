// Mempool admission keeps a pending view of the ledger (`mempool_pending_view`)
// instead of executing every pending entry again for each submission, and
// makes its cheap account checks before the executor verifies a signature.
//
// These tests pin three things:
//   (a) how many executor runs one submission costs, on the path as it was
//       (`mempool_admission_legacy`) and on the current path;
//   (b) that the current path admits and refuses exactly what the old one
//       does over a random sequence of submissions, block inclusions,
//       removed entries and restarts, and that the blocks built from the two
//       mempools are the same;
//   (c) that the view is rebuilt after a restart, a commit and a mempool
//       changed behind its back.
// `admission_time_at_0_256_1023_pending` (ignored by default) prints the
// admission time on both paths.
use super::*;
use crate::mempool_admission_legacy::{
    admit_signed_escrow_transaction_to_mempool_legacy, admit_signed_payment_v2_to_mempool_legacy,
    admit_signed_transfer_to_mempool_legacy,
};
use crate::mempool_pending_view::test_support as view_test;

/// What the faucet gives each test account.
const FUNDING: u64 = 50_000_000;

struct Net {
    data_dir: PathBuf,
    store: NodeStore,
    genesis: Genesis,
    #[allow(dead_code)]
    faucet: DevKeyFile,
}

fn open_net(data_dir: PathBuf) -> Net {
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let faucet = read_transfer_key_file(&data_dir, None).expect("faucet key");
    Net {
        data_dir,
        store,
        genesis,
        faucet,
    }
}

fn init_net(prefix: &str) -> Net {
    let data_dir = unique_test_dir(prefix);
    init(InitOptions {
        data_dir: data_dir.clone(),
        chain_id: "postfiat-local".to_string(),
        node_id: "validator-0".to_string(),
        validator_count: 1,
    })
    .expect("init");
    open_net(data_dir)
}

fn key_from_seed(seed: u16) -> DevKeyFile {
    let mut bytes = [7u8; 32];
    bytes[..2].copy_from_slice(&seed.to_le_bytes());
    let key = ml_dsa_65_keygen_from_seed(&bytes);
    DevKeyFile {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        address: address_from_public_key(&key.public_key),
        public_key_hex: bytes_to_hex(&key.public_key),
        private_key_hex: bytes_to_hex(&key.private_key),
    }
}

/// A transfer signed by `key` with the given fields, whether or not the
/// ledger would accept it.
fn sign_transfer(
    net: &Net,
    key: &DevKeyFile,
    to: &str,
    amount: u64,
    fee: u64,
    sequence: u64,
) -> SignedTransfer {
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: net.genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&net.genesis),
        protocol_version: net.genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        from: key.address.clone(),
        to: to.to_string(),
        amount,
        fee,
        sequence,
        orchard_deposit_binding: None,
    };
    let private_key = hex_to_bytes(&key.private_key_hex).expect("private key bytes");
    let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
    SignedTransfer {
        unsigned,
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: bytes_to_hex(&signature),
    }
}

/// The minimum fee of a transfer between two accounts that both exist.
fn transfer_fee(net: &Net, ledger: &LedgerState, key: &DevKeyFile, to: &str) -> u64 {
    build_signed_transfer_for_key(&net.genesis, ledger, key, to.to_owned(), 1, 1)
        .expect("price transfer for pending view")
        .unsigned
        .fee
}

fn sign_payment_v2(
    net: &Net,
    ledger: &LedgerState,
    key: &DevKeyFile,
    to: &str,
    amount: u64,
    sequence: u64,
) -> SignedPaymentV2 {
    let private_key = hex_to_bytes(&key.private_key_hex).expect("private key bytes");
    let mut fee = MIN_TRANSFER_FEE;
    loop {
        let unsigned = UnsignedPaymentV2 {
            everyday_intent: None,
            chain_id: net.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&net.genesis),
            protocol_version: net.genesis.protocol_version,
            address_namespace: postfiat_types::ADDRESS_NAMESPACE.to_string(),
            transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            from: key.address.clone(),
            to: to.to_string(),
            amount,
            fee,
            sequence,
            memos: vec![PaymentMemo {
                memo_type: bytes_to_hex(b"tag"),
                memo_format: bytes_to_hex(b"text/plain"),
                memo_data: bytes_to_hex(b"pending-view"),
            }],
        };
        let signature = ml_dsa_65_sign(&private_key, &unsigned.signing_bytes()).expect("sign");
        let signed = SignedPaymentV2 {
            unsigned,
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: key.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&signature),
        };
        let minimum = postfiat_execution::minimum_payment_v2_fee_for_ledger(ledger, &signed);
        if fee >= minimum {
            return signed;
        }
        fee = minimum;
    }
}

fn sign_escrow_create(
    net: &Net,
    ledger: &LedgerState,
    key: &DevKeyFile,
    recipient: &str,
    amount: u64,
    sequence: u64,
    tag: u64,
) -> SignedEscrowTransaction {
    signed_escrow_transaction_for_test(
        &net.genesis,
        ledger,
        &key.address,
        &key.public_key_hex,
        &key.private_key_hex,
        ESCROW_CREATE_TRANSACTION_KIND,
        sequence,
        EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
            owner: key.address.clone(),
            recipient: recipient.to_string(),
            asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
            amount,
            condition: postfiat_types::escrow_condition_hash(&format!("pending-view-{tag}"))
                .unwrap(),
            finish_after: 0,
            cancel_after: 1_000_000,
        }),
    )
}

fn flip_signature(signature_hex: &mut String) {
    let last = signature_hex.pop().expect("signature");
    signature_hex.push(if last == '0' { '1' } else { '0' });
}

fn submit_transfer(net: &Net, signed: &SignedTransfer) -> io::Result<MempoolEntry> {
    submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
        data_dir: net.data_dir.clone(),
        signed_transfer_json: serde_json::to_string(signed).expect("transfer json"),
    })
}

fn submit_payment_v2(net: &Net, signed: &SignedPaymentV2) -> io::Result<MempoolPaymentV2Entry> {
    submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
        data_dir: net.data_dir.clone(),
        signed_payment_v2_json: serde_json::to_string(signed).expect("payment json"),
    })
}

fn submit_escrow(
    net: &Net,
    signed: &SignedEscrowTransaction,
) -> io::Result<MempoolEscrowTransactionEntry> {
    submit_signed_escrow_transaction_json_to_mempool(SignedEscrowTransactionJsonSubmitOptions {
        data_dir: net.data_dir.clone(),
        signed_escrow_transaction_json: serde_json::to_string(signed).expect("escrow json"),
    })
}

/// Builds a block from at most `max_transactions` pending entries and applies
/// it. Returns the batch and its receipts.
fn include(net: &Net, label: &str, max_transactions: usize) -> (TransactionBatch, Vec<Receipt>) {
    let batch_file = net.data_dir.join(format!("{label}.batch.json"));
    let batch = create_mempool_batch(MempoolBatchOptions {
        data_dir: net.data_dir.clone(),
        batch_file: batch_file.clone(),
        max_transactions,
    })
    .expect("mempool batch");
    let receipts = apply_batch(ApplyBatchOptions {
        data_dir: net.data_dir.clone(),
        batch_file,
        certificate_file: None,
    })
    .expect("apply batch");
    (batch, receipts)
}

/// Funds `keys` from the faucet in one block.
fn fund(net: &Net, keys: &[DevKeyFile], amount: u64) {
    for key in keys {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: net.data_dir.clone(),
            key_file: None,
            to: key.address.clone(),
            amount,
        })
        .expect("funding transfer");
    }
    let (_, receipts) = include(net, "funding", keys.len());
    assert_eq!(receipts.len(), keys.len());
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create copy dir");
    for entry in fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy file");
        }
    }
}

fn error_text<T>(result: &io::Result<T>) -> Option<String> {
    result.as_ref().err().map(ToString::to_string)
}

/// The next sequence `key` can use: its ledger sequence plus its pending
/// entries plus one.
fn next_sequence(net: &Net, key: &DevKeyFile) -> u64 {
    let ledger = net.store.read_ledger().expect("ledger");
    let mempool = net.store.read_mempool().expect("mempool");
    ledger
        .account(&key.address)
        .map_or(0, |account| account.sequence)
        + crate::mempool_proposals::mempool_pending_count_for_sender(&mempool, &key.address)
        + 1
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

// ---------------------------------------------------------------- (a) counts

/// With N pending transfers, the old path runs the executor N+1 times for a
/// refused transfer and 2N+1 times for an admitted one (the pending transfers
/// once before the new one and once more in the atomic-swap pass). The
/// current path runs it once for an admitted transfer, once for a transfer
/// whose only fault is its signature, and not at all for a transfer a cheap
/// check refuses.
#[test]
fn executor_runs_per_transfer_submission_before_and_after() {
    const PENDING: u64 = 24;
    let net = init_net("postfiat-admission-view-counts");
    let sender = key_from_seed(1);
    let other = key_from_seed(2);
    let unfunded = key_from_seed(3);
    fund(&net, &[sender.clone(), other.clone()], FUNDING);
    let ledger = net.store.read_ledger().expect("ledger");
    let fee = transfer_fee(&net, &ledger, &sender, &other.address);

    for sequence in 1..=PENDING {
        submit_transfer(
            &net,
            &sign_transfer(&net, &sender, &other.address, 10, fee, sequence),
        )
        .expect("pending transfer");
    }
    let pending = net.store.read_mempool().expect("mempool");
    assert_eq!(pending.pending.len() as u64, PENDING);

    let good = sign_transfer(&net, &other, &sender.address, 10, fee, 1);
    let mut bad_signature = good.clone();
    flip_signature(&mut bad_signature.signature_hex);
    let missing_sender = sign_transfer(&net, &unfunded, &sender.address, 10, fee, 1);
    let mut missing_sender_bad_signature = missing_sender.clone();
    flip_signature(&mut missing_sender_bad_signature.signature_hex);
    let wrong_sequence = sign_transfer(&net, &other, &sender.address, 10, fee, 9);
    let too_much = sign_transfer(&net, &other, &sender.address, FUNDING * 100, fee, 1);

    // The path as it was.
    view_test::take_executor_runs();
    let legacy_refused =
        admit_signed_transfer_to_mempool_legacy(&net.data_dir, bad_signature.clone());
    assert_eq!(view_test::take_executor_runs(), PENDING + 1);
    let legacy_refused = error_text(&legacy_refused).expect("legacy refuses a bad signature");
    assert!(legacy_refused.contains("bad_signature"), "{legacy_refused}");

    let legacy_missing =
        admit_signed_transfer_to_mempool_legacy(&net.data_dir, missing_sender.clone());
    assert_eq!(view_test::take_executor_runs(), PENDING + 1);
    let legacy_missing = error_text(&legacy_missing).expect("legacy refuses a missing sender");
    assert!(
        legacy_missing.contains("missing_sender"),
        "{legacy_missing}"
    );

    let legacy_admitted = admit_signed_transfer_to_mempool_legacy(&net.data_dir, good.clone())
        .expect("legacy admits");
    assert_eq!(view_test::take_executor_runs(), 2 * PENDING + 1);
    net.store.write_mempool(&pending).expect("restore mempool");

    // The current path. The first call after the mempool file was rewritten
    // above finds its view current: the pending entries are unchanged.
    view_test::take_precheck_refusals();
    let refused = submit_transfer(&net, &missing_sender);
    assert_eq!(view_test::take_executor_runs(), 0, "missing sender");
    assert_eq!(view_test::take_precheck_refusals(), 1);
    assert_eq!(error_text(&refused).expect("refused"), legacy_missing);

    let refused = submit_transfer(&net, &wrong_sequence);
    assert_eq!(view_test::take_executor_runs(), 0, "wrong sequence");
    assert!(error_text(&refused)
        .expect("refused")
        .contains("bad_sequence"));

    let refused = submit_transfer(&net, &too_much);
    assert_eq!(view_test::take_executor_runs(), 0, "amount above balance");
    assert!(error_text(&refused)
        .expect("refused")
        .contains("insufficient_funds"));

    // A missing sender is refused before the signature is looked at, so the
    // refusal names the sender, where the old path named the signature.
    let refused = submit_transfer(&net, &missing_sender_bad_signature);
    assert_eq!(view_test::take_executor_runs(), 0);
    assert!(error_text(&refused)
        .expect("refused")
        .contains("missing_sender"));
    let legacy =
        admit_signed_transfer_to_mempool_legacy(&net.data_dir, missing_sender_bad_signature);
    assert!(error_text(&legacy)
        .expect("refused")
        .contains("bad_signature"));
    view_test::take_executor_runs();
    assert_eq!(view_test::take_precheck_refusals(), 3);

    let refused = submit_transfer(&net, &bad_signature);
    assert_eq!(view_test::take_executor_runs(), 1, "bad signature only");
    assert_eq!(error_text(&refused).expect("refused"), legacy_refused);

    let admitted = submit_transfer(&net, &good).expect("admitted");
    assert_eq!(view_test::take_executor_runs(), 1, "admitted transfer");
    assert_eq!(admitted, legacy_admitted);

    // The admitted transfer is part of the view: the next one costs one run.
    let next = sign_transfer(&net, &other, &sender.address, 10, fee, 2);
    submit_transfer(&net, &next).expect("admitted");
    assert_eq!(
        view_test::take_executor_runs(),
        1,
        "second admitted transfer"
    );

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

/// The same count for the other families that go through the view: with
/// pending transfers, `payment_v2` entries and escrow entries, a new escrow
/// transaction costs one executor run and a refused one none.
#[test]
fn executor_runs_per_payment_v2_and_escrow_submission() {
    let net = init_net("postfiat-admission-view-counts-families");
    let sender = key_from_seed(11);
    let other = key_from_seed(12);
    let third = key_from_seed(13);
    let unfunded = key_from_seed(14);
    fund(
        &net,
        &[sender.clone(), other.clone(), third.clone()],
        FUNDING,
    );
    let ledger = net.store.read_ledger().expect("ledger");
    let fee = transfer_fee(&net, &ledger, &sender, &other.address);
    for sequence in 1..=6 {
        submit_transfer(
            &net,
            &sign_transfer(&net, &sender, &other.address, 10, fee, sequence),
        )
        .expect("pending transfer");
    }
    view_test::take_executor_runs();

    // payment_v2: 6 pending transfers before it.
    let payment = sign_payment_v2(&net, &ledger, &other, &sender.address, 10, 1);
    let legacy = admit_signed_payment_v2_to_mempool_legacy(&net.data_dir, payment.clone())
        .expect("legacy admits payment_v2");
    assert_eq!(view_test::take_executor_runs(), 2 * 6 + 1);
    let mut mempool = net.store.read_mempool().expect("mempool");
    mempool.pending_payment_v2.clear();
    net.store.write_mempool(&mempool).expect("restore mempool");
    let admitted = submit_payment_v2(&net, &payment).expect("admits payment_v2");
    assert_eq!(view_test::take_executor_runs(), 1);
    assert_eq!(admitted, legacy);

    let unknown = sign_payment_v2(&net, &ledger, &unfunded, &sender.address, 10, 1);
    let refused = submit_payment_v2(&net, &unknown);
    assert_eq!(view_test::take_executor_runs(), 0);
    assert!(error_text(&refused)
        .expect("refused")
        .contains("missing_sender"));

    // escrow: 6 pending transfers and 1 payment_v2 before it.
    let escrow = sign_escrow_create(&net, &ledger, &third, &sender.address, 100, 1, 0);
    let before = net.store.read_mempool().expect("mempool");
    let legacy = admit_signed_escrow_transaction_to_mempool_legacy(&net.data_dir, escrow.clone())
        .expect("legacy admits escrow");
    // 7 pending before it, the same 7 again in the atomic-swap pass, itself.
    assert_eq!(view_test::take_executor_runs(), 2 * 7 + 1);
    net.store.write_mempool(&before).expect("restore mempool");
    let admitted = submit_escrow(&net, &escrow).expect("admits escrow");
    assert_eq!(view_test::take_executor_runs(), 1);
    assert_eq!(admitted, legacy);

    let second = sign_escrow_create(&net, &ledger, &third, &sender.address, 100, 2, 1);
    submit_escrow(&net, &second).expect("admits second escrow");
    assert_eq!(view_test::take_executor_runs(), 1);

    let unknown = sign_escrow_create(&net, &ledger, &unfunded, &sender.address, 100, 1, 2);
    let refused = submit_escrow(&net, &unknown);
    assert_eq!(view_test::take_executor_runs(), 0);
    assert!(error_text(&refused)
        .expect("refused")
        .contains("missing_sender"));

    // A transfer now has pending entries of later families behind it. They
    // execute after it in a block, so admission runs them again: itself plus
    // 1 payment_v2 plus 2 escrow entries.
    let transfer = sign_transfer(&net, &sender, &other.address, 10, fee, 7);
    submit_transfer(&net, &transfer).expect("admits transfer");
    assert_eq!(view_test::take_executor_runs(), 1 + 1 + 2);

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

// ----------------------------------------------------------- (b) equivalence

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    BadSignature,
    WrongSequence,
    UnknownSender,
    AboveBalance,
    UnknownSenderBadSignature,
}

fn pick_fault(rng: &mut Lcg) -> Fault {
    match rng.below(12) {
        0 => Fault::BadSignature,
        1 => Fault::WrongSequence,
        2 => Fault::UnknownSender,
        3 => Fault::AboveBalance,
        4 => Fault::UnknownSenderBadSignature,
        _ => Fault::None,
    }
}

/// Removes the pending entry at `index`, counted across the families in
/// execution order. Returns false when the mempool has fewer entries.
fn remove_pending(net: &Net, index: usize) -> bool {
    let mut mempool = net.store.read_mempool().expect("mempool");
    let transfers = mempool.pending.len();
    let payments = mempool.pending_payment_v2.len();
    let escrows = mempool.pending_escrow_transactions.len();
    if index < transfers {
        mempool.pending.remove(index);
    } else if index < transfers + payments {
        mempool.pending_payment_v2.remove(index - transfers);
    } else if index < transfers + payments + escrows {
        mempool
            .pending_escrow_transactions
            .remove(index - transfers - payments);
    } else {
        return false;
    }
    net.store.write_mempool(&mempool).expect("write mempool");
    true
}

/// Runs the same random sequence of submissions, block inclusions, removed
/// pending entries and restarts on two copies of one chain: `current` through
/// the current admission path and `legacy` through the path as it was. After
/// every step the two mempools, and after every block the batches, receipts
/// and ledgers, must be equal.
fn run_equivalence(seed: u64, steps: usize) {
    let current = init_net(&format!("postfiat-admission-view-equivalence-{seed}"));
    let keys: Vec<DevKeyFile> = (0..5).map(|index| key_from_seed(100 + index)).collect();
    let unfunded = key_from_seed(999);
    fund(&current, &keys, FUNDING);
    let legacy_dir = unique_test_dir(&format!("postfiat-admission-view-equivalence-old-{seed}"));
    copy_dir(&current.data_dir, &legacy_dir);
    let legacy = open_net(legacy_dir);
    assert_eq!(current.genesis, legacy.genesis);

    let mut rng = Lcg(seed);
    let mut admitted = 0usize;
    let mut refused = 0usize;
    let mut blocks = 0usize;
    let mut tag = 0u64;
    for step in 0..steps {
        let ledger = current.store.read_ledger().expect("ledger");
        let from_index = rng.below(keys.len() as u64) as usize;
        let to_index = (from_index + 1 + rng.below(keys.len() as u64 - 1) as usize) % keys.len();
        let to = &keys[to_index].address;
        match rng.below(20) {
            0..=13 => {
                let fault = pick_fault(&mut rng);
                let key = match fault {
                    Fault::UnknownSender | Fault::UnknownSenderBadSignature => &unfunded,
                    _ => &keys[from_index],
                };
                let mut sequence = next_sequence(&current, key);
                if fault == Fault::WrongSequence {
                    sequence += 1 + rng.below(3);
                }
                let amount = if fault == Fault::AboveBalance {
                    FUNDING * 1_000
                } else {
                    1 + rng.below(50)
                };
                let bad_signature = matches!(
                    fault,
                    Fault::BadSignature | Fault::UnknownSenderBadSignature
                );
                let (current_error, legacy_error) = match rng.below(4) {
                    0 => {
                        let mut signed =
                            sign_payment_v2(&current, &ledger, key, to, amount, sequence);
                        if bad_signature {
                            flip_signature(&mut signed.signature_hex);
                        }
                        let new = submit_payment_v2(&current, &signed);
                        let old =
                            admit_signed_payment_v2_to_mempool_legacy(&legacy.data_dir, signed);
                        assert_eq!(new.as_ref().ok(), old.as_ref().ok(), "step {step}");
                        (error_text(&new), error_text(&old))
                    }
                    1 => {
                        tag += 1;
                        let mut signed =
                            sign_escrow_create(&current, &ledger, key, to, amount, sequence, tag);
                        if bad_signature {
                            flip_signature(&mut signed.signature_hex);
                        }
                        let new = submit_escrow(&current, &signed);
                        let old = admit_signed_escrow_transaction_to_mempool_legacy(
                            &legacy.data_dir,
                            signed,
                        );
                        assert_eq!(new.as_ref().ok(), old.as_ref().ok(), "step {step}");
                        (error_text(&new), error_text(&old))
                    }
                    _ => {
                        let fee = transfer_fee(&current, &ledger, &keys[from_index], to);
                        let mut signed = sign_transfer(&current, key, to, amount, fee, sequence);
                        if bad_signature {
                            flip_signature(&mut signed.signature_hex);
                        }
                        let new = submit_transfer(&current, &signed);
                        let old = admit_signed_transfer_to_mempool_legacy(&legacy.data_dir, signed);
                        assert_eq!(new.as_ref().ok(), old.as_ref().ok(), "step {step}");
                        (error_text(&new), error_text(&old))
                    }
                };
                assert_eq!(
                    current_error.is_some(),
                    legacy_error.is_some(),
                    "step {step} {fault:?}: {current_error:?} vs {legacy_error:?}"
                );
                if bad_signature && current_error != legacy_error {
                    // The one case where the text differs: the signature is
                    // bad and a cheap check fails as well. The cheap check
                    // answers first, where the old path named the signature.
                    let (current_error, legacy_error) = (
                        current_error.clone().expect("refused"),
                        legacy_error.clone().expect("refused"),
                    );
                    assert!(
                        legacy_error.contains("`bad_signature`")
                            && ["`missing_sender`", "`bad_sequence`", "`insufficient_funds`"]
                                .iter()
                                .any(|code| current_error.contains(code)),
                        "step {step}: {current_error} vs {legacy_error}"
                    );
                } else {
                    assert_eq!(current_error, legacy_error, "step {step} {fault:?}");
                }
                if current_error.is_some() {
                    refused += 1;
                } else {
                    assert_eq!(
                        fault,
                        Fault::None,
                        "step {step}: a faulty entry was admitted"
                    );
                    admitted += 1;
                }
            }
            14..=16 => {
                let max_transactions = 1 + rng.below(6) as usize;
                // A removed entry can leave later ones unexecutable; the
                // proposer drops those before it builds a block.
                let pruned_current =
                    prune_unexecutable_mempool_entries(&current.data_dir).expect("prune");
                let pruned_legacy =
                    prune_unexecutable_mempool_entries(&legacy.data_dir).expect("prune");
                assert_eq!(pruned_current, pruned_legacy, "step {step}");
                if current.store.read_mempool().expect("mempool").is_empty() {
                    continue;
                }
                let label = format!("step-{step}");
                let (current_batch, current_receipts) = include(&current, &label, max_transactions);
                let (legacy_batch, legacy_receipts) = include(&legacy, &label, max_transactions);
                assert_eq!(current_batch, legacy_batch, "step {step}: block contents");
                assert_eq!(current_receipts, legacy_receipts, "step {step}: receipts");
                assert!(
                    current_receipts.iter().all(|receipt| receipt.accepted),
                    "step {step}: {current_receipts:?}"
                );
                blocks += 1;
            }
            17..=18 => {
                let total = current.store.read_mempool().expect("mempool").len();
                if total > 0 {
                    let index = rng.below(total as u64) as usize;
                    assert!(remove_pending(&current, index));
                    assert!(remove_pending(&legacy, index));
                }
            }
            _ => view_test::drop_view(&current.store.read_ledger().expect("ledger")),
        }
        assert_eq!(
            current.store.read_mempool().expect("mempool"),
            legacy.store.read_mempool().expect("mempool"),
            "step {step}: pending sets"
        );
        assert_eq!(
            current.store.read_ledger().expect("ledger"),
            legacy.store.read_ledger().expect("ledger"),
            "step {step}: ledgers"
        );
    }

    // Drain both mempools into blocks and compare what the blocks hold.
    for round in 0..200 {
        prune_unexecutable_mempool_entries(&current.data_dir).expect("prune");
        prune_unexecutable_mempool_entries(&legacy.data_dir).expect("prune");
        let pending = current.store.read_mempool().expect("mempool");
        assert_eq!(pending, legacy.store.read_mempool().expect("mempool"));
        if pending.is_empty() {
            break;
        }
        let label = format!("drain-{round}");
        let (current_batch, current_receipts) = include(&current, &label, 16);
        let (legacy_batch, legacy_receipts) = include(&legacy, &label, 16);
        assert_eq!(current_batch, legacy_batch, "drain {round}: block contents");
        assert_eq!(current_receipts, legacy_receipts, "drain {round}: receipts");
        blocks += 1;
    }
    assert!(current.store.read_mempool().expect("mempool").is_empty());
    assert_eq!(
        current.store.read_ledger().expect("ledger"),
        legacy.store.read_ledger().expect("ledger"),
        "final ledgers"
    );
    assert!(admitted >= steps / 5, "only {admitted} admitted of {steps}");
    assert!(refused >= steps / 20, "only {refused} refused of {steps}");
    assert!(blocks >= 3, "only {blocks} blocks");

    fs::remove_dir_all(&current.data_dir).expect("cleanup");
    fs::remove_dir_all(&legacy.data_dir).expect("cleanup");
}

#[test]
fn random_sequences_admit_and_include_the_same_as_the_old_path() {
    for seed in [1, 2] {
        run_equivalence(seed, 120);
    }
}

// ---------------------------------------------------------- (c) invalidation

/// A restart has no view: the first submission executes the pending entries
/// once to build it and the next one does not. The result is the same.
#[test]
fn view_is_rebuilt_after_a_restart() {
    const PENDING: u64 = 9;
    let net = init_net("postfiat-admission-view-restart");
    let sender = key_from_seed(21);
    let other = key_from_seed(22);
    fund(&net, &[sender.clone(), other.clone()], FUNDING);
    let ledger = net.store.read_ledger().expect("ledger");
    let fee = transfer_fee(&net, &ledger, &sender, &other.address);
    for sequence in 1..=PENDING {
        submit_transfer(
            &net,
            &sign_transfer(&net, &sender, &other.address, 10, fee, sequence),
        )
        .expect("pending transfer");
    }
    view_test::take_executor_runs();

    view_test::drop_view(&net.store.read_ledger().expect("ledger"));
    let refused = submit_transfer(
        &net,
        &sign_transfer(&net, &other, &sender.address, 10, fee, 5),
    );
    assert!(error_text(&refused)
        .expect("refused")
        .contains("bad_sequence"));
    assert_eq!(view_test::take_executor_runs(), PENDING, "view built once");

    view_test::drop_view(&net.store.read_ledger().expect("ledger"));
    submit_transfer(
        &net,
        &sign_transfer(&net, &other, &sender.address, 10, fee, 1),
    )
    .expect("admitted after restart");
    assert_eq!(view_test::take_executor_runs(), PENDING + 1);
    submit_transfer(
        &net,
        &sign_transfer(&net, &other, &sender.address, 10, fee, 2),
    )
    .expect("admitted");
    assert_eq!(view_test::take_executor_runs(), 1);

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

/// A commit changes the base ledger and removes the included entries. The
/// view of the old base is not used: the remaining entries are executed on
/// the new base, and admission sees the committed sequences and balances.
#[test]
fn view_is_rebuilt_after_a_commit() {
    let net = init_net("postfiat-admission-view-commit");
    let sender = key_from_seed(31);
    let other = key_from_seed(32);
    fund(&net, &[sender.clone(), other.clone()], FUNDING);
    let ledger = net.store.read_ledger().expect("ledger");
    let fee = transfer_fee(&net, &ledger, &sender, &other.address);
    for sequence in 1..=8 {
        submit_transfer(
            &net,
            &sign_transfer(&net, &sender, &other.address, 10, fee, sequence),
        )
        .expect("pending transfer");
    }
    let (batch, receipts) = include(&net, "first", 5);
    assert_eq!(batch.transactions.len(), 5);
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );
    assert_eq!(net.store.read_mempool().expect("mempool").pending.len(), 3);
    view_test::take_executor_runs();

    // Sequence 6 to 8 are still pending, so 9 is next. A replay of sequence 5,
    // now committed, is refused on the new base.
    let replay = submit_transfer(
        &net,
        &sign_transfer(&net, &sender, &other.address, 10, fee, 5),
    );
    assert!(error_text(&replay)
        .expect("refused")
        .contains("bad_sequence"));
    assert_eq!(
        view_test::take_executor_runs(),
        3,
        "remaining entries, once"
    );
    submit_transfer(
        &net,
        &sign_transfer(&net, &sender, &other.address, 10, fee, 9),
    )
    .expect("admitted on the new base");
    assert_eq!(view_test::take_executor_runs(), 1);

    let (batch, receipts) = include(&net, "second", 10);
    assert_eq!(batch.transactions.len(), 4);
    assert!(
        receipts.iter().all(|receipt| receipt.accepted),
        "{receipts:?}"
    );
    assert_eq!(
        net.store
            .read_ledger()
            .expect("ledger")
            .account(&sender.address)
            .expect("sender")
            .sequence,
        9
    );

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

/// A pending entry removed outside admission (evicted, expired, pruned, or
/// written by another process) is no longer part of the ledger admission
/// checks against.
#[test]
fn view_follows_a_mempool_changed_outside_admission() {
    let net = init_net("postfiat-admission-view-evict");
    let sender = key_from_seed(41);
    let other = key_from_seed(42);
    fund(&net, &[sender.clone(), other.clone()], FUNDING);
    let ledger = net.store.read_ledger().expect("ledger");
    let fee = transfer_fee(&net, &ledger, &sender, &other.address);
    let transfers: Vec<SignedTransfer> = (1..=4)
        .map(|sequence| sign_transfer(&net, &sender, &other.address, 10, fee, sequence))
        .collect();
    for transfer in &transfers {
        submit_transfer(&net, transfer).expect("pending transfer");
    }

    // Drop sequence 4. The view held it; sequence 4 must be admissible again
    // and sequence 5 must not be.
    let mut mempool = net.store.read_mempool().expect("mempool");
    mempool.pending.pop();
    net.store.write_mempool(&mempool).expect("write mempool");
    view_test::take_executor_runs();
    let early = submit_transfer(
        &net,
        &sign_transfer(&net, &sender, &other.address, 10, fee, 5),
    );
    assert!(error_text(&early)
        .expect("refused")
        .contains("bad_sequence"));
    assert_eq!(
        view_test::take_executor_runs(),
        3,
        "remaining entries, once"
    );
    submit_transfer(&net, &transfers[3]).expect("sequence 4 again");
    assert_eq!(view_test::take_executor_runs(), 1);

    // Drop sequence 2 from the middle. Sequence 3 and 4 no longer execute, and
    // admission says so, as the old path does.
    let mut mempool = net.store.read_mempool().expect("mempool");
    mempool.pending.remove(1);
    net.store.write_mempool(&mempool).expect("write mempool");
    let blocked = submit_transfer(
        &net,
        &sign_transfer(&net, &other, &sender.address, 10, fee, 1),
    );
    let blocked = error_text(&blocked).expect("blocked");
    assert!(blocked.contains("blocked by stale pending"), "{blocked}");
    let legacy = admit_signed_transfer_to_mempool_legacy(
        &net.data_dir,
        sign_transfer(&net, &other, &sender.address, 10, fee, 1),
    );
    assert!(error_text(&legacy)
        .expect("blocked")
        .contains("blocked by stale pending"));
    view_test::take_executor_runs();
    // The refusal is kept with the view: asking again runs nothing.
    let again = submit_transfer(
        &net,
        &sign_transfer(&net, &other, &sender.address, 10, fee, 1),
    );
    assert_eq!(error_text(&again).expect("blocked"), blocked);
    assert_eq!(view_test::take_executor_runs(), 0);

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

// ------------------------------------------------------------------- timing

fn median(mut samples: Vec<std::time::Duration>) -> std::time::Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// Prints the admission time of one transfer with 0, 256 and 1,023 pending
/// transfers (1,024 is the mempool limit, so nothing is admitted there), on
/// the old path and on the current one. Run it in a release build:
///
/// `cargo test --release -p postfiat-node --lib admission_time_at -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run in a release build"]
fn admission_time_at_0_256_1023_pending() {
    const SENDERS: usize = 16;
    let net = init_net("postfiat-admission-view-timing");
    let keys: Vec<DevKeyFile> = (0..SENDERS as u16 + 1)
        .map(|index| key_from_seed(500 + index))
        .collect();
    let unfunded = key_from_seed(998);
    fund(&net, &keys, FUNDING);
    let ledger = net.store.read_ledger().expect("ledger");
    let candidate_key = &keys[SENDERS];
    let fee = transfer_fee(&net, &ledger, &keys[0], &keys[1].address);

    let mut entries = Vec::new();
    for (index, key) in keys[..SENDERS].iter().enumerate() {
        let to = &keys[(index + 1) % SENDERS].address;
        for sequence in 1..=MAX_MEMPOOL_PENDING_PER_SENDER as u64 {
            let signed = sign_transfer(&net, key, to, 1, fee, sequence);
            entries.push(MempoolEntry::new(transfer_tx_id(&signed), signed));
        }
    }
    let good = sign_transfer(&net, candidate_key, &keys[0].address, 1, fee, 1);
    let mut bad_signature = good.clone();
    flip_signature(&mut bad_signature.signature_hex);
    let missing_sender = sign_transfer(&net, &unfunded, &keys[0].address, 1, fee, 1);

    view_test::set_shadow_check(false);
    println!("pending | path    | refused, cheap check | refused, signature | admitted");
    for pending in [0usize, 256, 1023] {
        let mut mempool = MempoolState::empty();
        mempool.pending = entries[..pending].to_vec();
        net.store.write_mempool(&mempool).expect("write mempool");

        let time = |run: &dyn Fn() -> bool| {
            let started = std::time::Instant::now();
            let admitted = run();
            (started.elapsed(), admitted)
        };
        let legacy_missing = median(
            (0..5)
                .map(|_| {
                    time(&|| {
                        admit_signed_transfer_to_mempool_legacy(
                            &net.data_dir,
                            missing_sender.clone(),
                        )
                        .is_ok()
                    })
                    .0
                })
                .collect(),
        );
        let legacy_bad = median(
            (0..5)
                .map(|_| {
                    time(&|| {
                        admit_signed_transfer_to_mempool_legacy(
                            &net.data_dir,
                            bad_signature.clone(),
                        )
                        .is_ok()
                    })
                    .0
                })
                .collect(),
        );
        let mut legacy_good = Vec::new();
        for _ in 0..3 {
            let (elapsed, admitted) = time(&|| {
                admit_signed_transfer_to_mempool_legacy(&net.data_dir, good.clone()).is_ok()
            });
            assert!(admitted);
            legacy_good.push(elapsed);
            net.store.write_mempool(&mempool).expect("restore mempool");
        }
        println!(
            "{pending:>7} | old     | {:>20.3?} | {:>18.3?} | {:>8.3?}",
            legacy_missing,
            legacy_bad,
            median(legacy_good)
        );

        // Build the view once, as the first submission after a commit does.
        view_test::drop_view(&net.store.read_ledger().expect("ledger"));
        let (build, _) = time(&|| submit_transfer(&net, &missing_sender).is_ok());
        let current_missing = median(
            (0..5)
                .map(|_| time(&|| submit_transfer(&net, &missing_sender).is_ok()).0)
                .collect(),
        );
        let current_bad = median(
            (0..5)
                .map(|_| time(&|| submit_transfer(&net, &bad_signature).is_ok()).0)
                .collect(),
        );
        let mut current_good = Vec::new();
        for _ in 0..3 {
            let (elapsed, admitted) = time(&|| submit_transfer(&net, &good).is_ok());
            assert!(admitted);
            current_good.push(elapsed);
            net.store.write_mempool(&mempool).expect("restore mempool");
            // Removing the admitted entry again is a change behind the view;
            // let it rebuild before the next sample.
            assert!(submit_transfer(&net, &missing_sender).is_err());
        }
        let read_file = median(
            (0..5)
                .map(|_| time(&|| net.store.read_mempool().is_ok()).0)
                .collect(),
        );
        println!(
            "{pending:>7} |         | of which reading and parsing the mempool file once: {read_file:.3?}"
        );
        println!(
            "{pending:>7} | current | {:>20.3?} | {:>18.3?} | {:>8.3?}   (first call after a restart or commit: {:.3?})",
            current_missing,
            current_bad,
            median(current_good),
            build
        );
    }
    view_test::set_shadow_check(true);

    fs::remove_dir_all(&net.data_dir).expect("cleanup");
}

#[path = "mempool_admission_reference.rs"]
mod reference;

#[test]
#[ignore = "release timing for successful transfer admission, durable reads and checkpoint rebuilds"]
fn admission_read_and_rebuild_cost() {
    use crate::mempool_proposals::{apply_pending_before_new_transfer, PendingPrefix};
    use std::time::Instant;
    view_test::set_shadow_check(false);
    for size in [0usize, 256, 1023] {
        let net = init_net("admission-read-and-rebuild");
        let keys: Vec<_> = (700..717).map(key_from_seed).collect();
        fund(&net, &keys, FUNDING);
        let ledger = net.store.read_ledger().unwrap();
        let fee = transfer_fee(&net, &ledger, &keys[0], &keys[1].address);
        let mut pool = MempoolState::empty();
        for i in 0..size {
            let sender = i % 16;
            let tx = sign_transfer(
                &net,
                &keys[sender],
                &keys[(sender + 1) % 16].address,
                1,
                fee,
                (i / 16 + 1) as u64,
            );
            pool.pending
                .push(MempoolEntry::new(transfer_tx_id(&tx), tx));
        }
        net.store.write_mempool(&pool).unwrap();
        let read = median(
            (0..5)
                .map(|_| {
                    let start = Instant::now();
                    let saved = net.store.read_mempool().unwrap();
                    let time = start.elapsed();
                    assert_eq!(saved, pool);
                    time
                })
                .collect(),
        );
        println!("N={size} durable_read={read:?}");
        let checkpoint = |event: &str, expected_runs: usize| {
            let mut base = net.store.read_ledger().unwrap();
            let current = net.store.read_mempool().unwrap();
            let height = next_block_height_from_chain_tip(&net.store, &net.genesis).unwrap();
            let bridge_governance = net.store.read_governance().unwrap();
            let compat =
                asset_execution_compatibility_from_store(&net.store, &bridge_governance).unwrap();
            view_test::take_executor_runs();
            let start = Instant::now();
            apply_pending_before_new_transfer(
                &net.genesis,
                &mut base,
                &current,
                height,
                compat,
                PendingPrefix::Transfer,
                "timing",
            )
            .unwrap();
            let elapsed = start.elapsed();
            let runs = view_test::take_executor_runs();
            assert_eq!(runs, expected_runs as u64);
            println!(
                "N={} {event}={elapsed:?} executor_runs={runs}",
                current.len()
            );
        };
        view_test::drop_view(&ledger);
        checkpoint("restart", size);
        let candidate = sign_transfer(&net, &keys[16], &keys[0].address, 1, fee, 1);
        for old in [true, false] {
            let mut samples = Vec::new();
            for _ in 0..3 {
                let start = Instant::now();
                if old {
                    admit_signed_transfer_to_mempool_legacy(&net.data_dir, candidate.clone())
                        .unwrap();
                } else {
                    submit_transfer(&net, &candidate).unwrap();
                }
                samples.push(start.elapsed());
                net.store.write_mempool(&pool).unwrap();
                if !old {
                    checkpoint("restore", size);
                }
            }
            println!(
                "N={size} legacy={old} successful_admission={:?}",
                median(samples)
            );
        }
        if size > 1 {
            let (_, receipts) = include(&net, "one-transfer", 1);
            assert!(receipts[0].accepted);
            checkpoint("commit", size - 1);
            let mut pending = net.store.read_mempool().unwrap();
            pending.pending.pop().unwrap();
            net.store.write_mempool(&pending).unwrap();
            checkpoint("evict", size - 2);
            checkpoint("warm", 0);
        }
        fs::remove_dir_all(net.data_dir).unwrap();
    }
    view_test::set_shadow_check(true);
}

#[test]
fn warm_quote_work_by_pending_count() {
    let net = init_net("postfiat-quote-work");
    let keys: Vec<_> = (0..17).map(|i| key_from_seed(740 + i)).collect();
    fund(&net, &keys, FUNDING);
    let ledger = net.store.read_ledger().unwrap();
    let fee = transfer_fee(&net, &ledger, &keys[0], &keys[1].address);
    let source = keys[16].address.clone();
    let escrow = sign_escrow_create(&net, &ledger, &keys[16], &keys[0].address, 1, 1, 8);
    let mut entries = Vec::new();
    for key in &keys[..16] {
        for sequence in 1..=64 {
            let signed = sign_transfer(&net, key, &source, 1, fee, sequence);
            entries.push(MempoolEntry::new(transfer_tx_id(&signed), signed));
        }
    }
    view_test::set_shadow_check(false);
    let counts = || {
        (
            postfiat_crypto_provider::take_signature_verifications(),
            postfiat_storage::take_mempool_reads(),
        )
    };
    let mut observed = Vec::new();
    for n in [0, 256, 1023] {
        let mut mempool = MempoolState::empty();
        mempool.pending = entries[..n].to_vec();
        net.store.write_mempool(&mempool).unwrap();
        macro_rules! check {
            ($quote:ident, $options:ident, $operation:expr) => {{
                let quote = || {
                    $quote($options {
                        data_dir: net.data_dir.clone(),
                        source: source.clone(),
                        sequence: None,
                        operation_json: serde_json::to_string(&$operation).unwrap(),
                    })
                    .unwrap()
                };
                let first = serde_json::to_value(quote()).unwrap();
                counts();
                let start = std::time::Instant::now();
                let second = quote();
                let cost = counts();
                eprintln!("{} {n}: {:?} {cost:?}", stringify!($quote), start.elapsed());
                assert_eq!(first, serde_json::to_value(second).unwrap());
                if let Some(reference) = std::env::var_os("POSTFIAT_ADMISSION_REFERENCE_NODE") {
                    let output = std::process::Command::new(reference)
                        .args(["rpc", "--method", stringify!($quote), "--data-dir"])
                        .arg(&net.data_dir)
                        .args(["--source", &source, "--operation-json"])
                        .arg(serde_json::to_string(&$operation).unwrap())
                        .output()
                        .unwrap();
                    let response: serde_json::Value =
                        serde_json::from_slice(&output.stdout).unwrap();
                    assert!(output.status.success(), "{response}");
                    assert_eq!(response["result"], first);
                }
                observed.push((stringify!($quote), n, cost));
            }};
        }
        check!(
            escrow_fee_quote,
            EscrowFeeQuoteOptions,
            escrow.unsigned.operation
        );
        check!(
            asset_fee_quote,
            AssetFeeQuoteOptions,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: source.clone(),
                code: "VIEW".into(),
                version: 1,
                precision: 2,
                display_name: "Admission fixture".into(),
                max_supply: Some(1000),
                requires_authorization: false,
                freeze_enabled: false,
                clawback_enabled: false,
            })
        );
        check!(
            nft_fee_quote,
            NftFeeQuoteOptions,
            NftTransactionOperation::NftMint(NftMintOperation {
                issuer: source.clone(),
                collection_id: "NFT-003".into(),
                serial: 1,
                owner: source.clone(),
                metadata_hash: "ab".repeat(32),
                metadata_uri: "ipfs://admission".into(),
                flags: NFT_FLAG_TRANSFERABLE,
                collection_flags: 0,
                issuer_transfer_fee: 0,
            })
        );
        check!(
            offer_fee_quote,
            OfferFeeQuoteOptions,
            OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                owner: source.clone(),
                taker_gets_asset_id: "PFT".into(),
                taker_gets_amount: 60,
                taker_pays_asset_id: "ab".repeat(48),
                taker_pays_amount: 30,
                expiration_height: 100,
            })
        );
    }
    view_test::set_shadow_check(true);
    std::fs::remove_dir_all(net.data_dir).unwrap();
    assert!(
        observed.iter().all(|(_, _, cost)| *cost == (0, 0)),
        "{observed:?}"
    );
}

#[test]
fn admission_snapshot_checks_file_replacement_and_integrity() {
    // The same test executable acts as an independent storage writer.
    const WRITER: &str = "POSTFIAT_TEST_ADMISSION_SNAPSHOT_WRITER";
    if std::env::var_os(WRITER).is_some() {
        let cwd = std::env::current_dir().unwrap();
        assert!(cwd
            .canonicalize()
            .unwrap()
            .starts_with(std::env::temp_dir().canonicalize().unwrap()));
        assert!(cwd
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("admission-snapshot-version"));
        let store = NodeStore::try_new(cwd).unwrap();
        let mut pending = store.read_mempool().unwrap();
        assert!(pending.pending.pop().is_some());
        store.write_mempool(&pending).unwrap();
        return;
    }

    let net = init_net("admission-snapshot-version");
    let mut state = MempoolState::empty();
    let signed = sign_transfer(&net, &net.faucet, &key_from_seed(413).address, 1, 100, 1);
    state
        .pending
        .push(MempoolEntry::new(transfer_tx_id(&signed), signed));
    net.store.write_mempool(&state).unwrap();
    let first = admission_snapshot(&net.store).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &first,
        &admission_snapshot(&net.store).unwrap()
    ));
    let writer = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap()])
        .current_dir(&net.data_dir)
        .env(WRITER, "1")
        .output()
        .unwrap();
    assert!(
        writer.status.success(),
        "{}{}",
        String::from_utf8_lossy(&writer.stdout),
        String::from_utf8_lossy(&writer.stderr)
    );
    assert!(admission_snapshot(&net.store).unwrap().is_empty());
    assert_eq!(first.len(), 1);

    assert!(!std::sync::Arc::ptr_eq(
        &first,
        &admission_snapshot(&net.store).unwrap()
    ));
    let error = first
        .append(&net.store, |_| panic!("stale append"))
        .unwrap_err();
    assert!(postfiat_storage::is_admission_version_conflict(&error));
    let path = net.data_dir.join(postfiat_storage::MEMPOOL_FILE);
    let mut bytes = fs::read(&path).unwrap();
    bytes[0] ^= 1;
    let replacement = path.with_extension("replacement");
    fs::write(&replacement, bytes).unwrap();
    fs::rename(replacement, &path).unwrap();
    assert!(admission_snapshot(&net.store).is_err());
    fs::remove_file(&path).unwrap();
    assert!(admission_snapshot(&net.store).unwrap().is_empty());
    fs::remove_dir_all(net.data_dir).unwrap();
}

#[test]
fn concurrent_prefix_readers_keep_completed_escrow_checkpoint() {
    use crate::mempool_pending_view::{PendingExecution, PendingStage};
    use std::sync::mpsc;
    use std::time::Duration;
    let net = init_net("admission-concurrent-prefix");
    let sender = key_from_seed(403);
    fund(&net, std::slice::from_ref(&sender), FUNDING);
    let base = net.store.read_ledger().unwrap();
    let escrow = sign_escrow_create(&net, &base, &sender, &net.faucet.address, 1, 1, 7);
    submit_escrow(&net, &escrow).unwrap();
    view_test::drop_view(&base);
    let snapshot = admission_snapshot(&net.store).unwrap();
    let bridge_governance = net.store.read_governance().unwrap();
    let execution = PendingExecution {
        genesis: &net.genesis,
        block_height: next_block_height_from_chain_tip(&net.store, &net.genesis).unwrap(),
        compatibility: asset_execution_compatibility_from_store(&net.store, &bridge_governance)
            .unwrap(),
        orchard_balances: &[],
    };
    let read = |stage| snapshot.checkpoint(&base, &execution, stage).unwrap();
    read(PendingStage::Transfers);
    std::thread::scope(|scope| {
        let (started, wait) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let read = &read;
        let rebuild = scope.spawn(move || {
            view_test::set_shadow_check(false);
            view_test::BEFORE_NEXT_EXECUTOR.with(|hook| {
                hook.set(Some(Box::new(move || {
                    started.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(10)).unwrap();
                })))
            });
            read(PendingStage::Escrows)
        });
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        std::thread::scope(|readers| {
            for _ in 0..2 {
                readers.spawn(|| read(PendingStage::Transfers));
            }
        });
        resume.send(()).unwrap();
        let built = rebuild.join().unwrap();
        assert!(std::sync::Arc::ptr_eq(&built, &read(PendingStage::Escrows)));
    });
    let previous = std::sync::Arc::downgrade(&read(PendingStage::Escrows));
    assert!(previous.upgrade().is_some());
    snapshot
        .checkpoint(
            &base,
            &PendingExecution {
                block_height: execution.block_height + 1,
                ..execution
            },
            PendingStage::Transfers,
        )
        .unwrap();
    assert!(previous.upgrade().is_none());
    fs::remove_dir_all(net.data_dir).unwrap();
}

#[test]
fn finality_receipt_checks_follow_legacy_appends_and_transactional_commits() {
    let count = || crate::mempool_proposals::RECEIPT_LOOKUPS.with(|n| n.replace(0));
    let legacy = init_net("admission-receipt-legacy");
    let tx = sign_transfer(&legacy, &legacy.faucet, &legacy.faucet.address, 1, 100, 1);
    let entry = submit_transfer(&legacy, &tx).unwrap();
    count();
    prepare_finality_admission(&legacy.data_dir).unwrap();
    assert_eq!(count(), 1);
    prepare_finality_admission(&legacy.data_dir).unwrap();
    assert_eq!(count(), 0);
    legacy
        .store
        .append_receipt(Receipt::accepted(&entry.tx_id, "applied"))
        .unwrap();
    prepare_finality_admission(&legacy.data_dir).unwrap();
    assert!(count() > 0);
    assert!(legacy.store.read_mempool().unwrap().is_empty());
    fs::remove_dir_all(legacy.data_dir).unwrap();

    let chain = super::rpc_read_summary_commit_tests::SummaryChain::new("admission-receipts");
    let net = open_net(chain.dir.clone());
    let tx = sign_transfer(&net, &net.faucet, &net.faucet.address, 1, 100, 1);
    submit_transfer(&net, &tx).unwrap();
    let pending = admission_snapshot(&net.store).unwrap();
    count();
    prepare_finality_admission(&chain.dir).unwrap();
    assert_eq!(count(), 1);
    prepare_finality_admission(&chain.dir).unwrap();
    assert_eq!(count(), 0);
    chain.commit_block();
    assert!(std::sync::Arc::ptr_eq(
        &pending,
        &admission_snapshot(&net.store).unwrap()
    ));
    prepare_finality_admission(&chain.dir).unwrap();
    assert!(count() > 0);
    assert!(net.store.read_mempool().unwrap().is_empty());
    fs::remove_dir_all(&chain.root).unwrap();
}

#[test]
fn admission_version_returns_storage_busy_on_first_attempt() {
    for (kind, message) in [
        (io::ErrorKind::WouldBlock, "storage_writer_busy"),
        (io::ErrorKind::WouldBlock, "storage_legacy_jsonl_head_busy"),
        (
            io::ErrorKind::WouldBlock,
            "pending file changed during read",
        ),
        (io::ErrorKind::InvalidInput, "invalid admission input"),
    ] {
        let mut attempts = 0;
        let result: io::Result<()> = retry_admission_version(|| {
            attempts += 1;
            Err(io::Error::new(kind, message))
        });
        let error = result.unwrap_err();
        assert_eq!(error.kind(), kind);
        assert_eq!(error.to_string(), message);
        assert_eq!(attempts, 1, "{message}");
    }
}

#[test]
fn admission_version_backoff_has_a_fixed_attempt_budget() {
    let mut attempts = 0;
    let result: io::Result<()> = retry_admission_version(|| {
        attempts += 1;
        Err(postfiat_storage::admission_version_conflict(
            "pending file changed during read",
        ))
    });
    assert!(postfiat_storage::is_admission_version_conflict(
        &result.unwrap_err()
    ));
    assert_eq!(attempts, 3);
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn root_controls_use_the_existing_mempool_and_block_executor() {
    exercise_root_admission(0);
}

#[test]
#[cfg(feature = "new-devnet-accounts")]
fn admission_cost_and_ordering_improvement() {
    exercise_root_admission(5);
}

#[test]
#[cfg(feature = "new-devnet-accounts")]
#[ignore = "multi-account timing run"]
fn admission_cost_and_ordering_improvement_timing() {
    exercise_root_admission(45);
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn full_root_queue_replaces_one_control_and_its_dependent_payment() {
    exercise_root_admission(postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS);
}

#[cfg(feature = "new-devnet-accounts")]
fn exercise_root_admission(member_count: usize) {
    use postfiat_rpc_sdk::root_accounts::{
        sign_control, Domain, EverydayBackup, Operation, RootBackup,
    };
    use postfiat_types::root_accounts::{ChainHash, EVERYDAY};
    let parent = unique_test_dir("root-account-admission");
    fs::create_dir_all(&parent).unwrap();
    let data_dir = parent.join("node");
    let mut genesis = Genesis::new("postfiat-local");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    genesis.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
        members: vec![governor.member("local-governor".into())],
        threshold: 1,
    });
    let (_, members) = super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    let genesis_file = parent.join("genesis.json");
    fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let backup_path = parent.join("fixture-faucet.json");
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: data_dir.clone(),
            node_id: "validator-0".into(),
            genesis_file: genesis_file.clone(),
        },
        GenesisFaucetKeyTarget::WriteOutsideDataDir(backup_path.clone()),
    )
    .unwrap();
    let vote_key_file = data_dir.join(VALIDATOR_KEYS_FILE);
    let validator = &members[0].0;
    write_validator_key_file(
        &vote_key_file,
        &ValidatorKeyFile {
            validators: vec![ValidatorKeyRecord {
                node_id: "validator-0".into(),
                algorithm_id: validator.scheme.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&validator.public_key),
                private_key_hex: bytes_to_hex(&validator.private_key),
            }],
        },
    )
    .unwrap();
    let root: RootBackup = serde_json::from_slice(&fs::read(backup_path).unwrap()).unwrap();
    let public = parent.join("fixture-public.json");
    fs::write(&public, serde_json::to_vec(&serde_json::json!({
        "address":root.address.to_string(), "public_key_hex":bytes_to_hex(&root.public_key(&domain).unwrap())
    })).unwrap()).unwrap();
    let other_dir = parent.join("watch-only");
    init_chain_from_genesis_file(
        InitFromGenesisFileOptions {
            data_dir: other_dir.clone(),
            node_id: "validator-0".into(),
            genesis_file,
        },
        GenesisFaucetKeyTarget::PublicAccountFile(public),
    )
    .unwrap();
    let store = NodeStore::new(&data_dir);
    assert_eq!(
        store.read_ledger().unwrap(),
        NodeStore::new(&other_dir).read_ledger().unwrap()
    );
    let key_a = EverydayBackup::generate().unwrap();
    let everyday = EverydayBackup::generate().unwrap();
    let key_b = everyday.restore().unwrap();
    let apply_certified = |dir: &Path, batch_file: PathBuf, name: &str| {
        let certificate =
            super::genesis_external_lane_tests::release_path::signed_batch_certificate(
                dir,
                &batch_file,
                name,
                BATCH_KIND_TRANSPARENT,
                &vote_key_file,
            );
        apply_batch(ApplyBatchOptions {
            data_dir: dir.to_path_buf(),
            batch_file,
            certificate_file: Some(certificate),
        })
        .unwrap()
    };
    let include_pending = |name: &str, count| {
        let batch_file = parent.join(format!("{name}.json"));
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: count,
        })
        .unwrap();
        let expected_order = (name == "controls-and-transfer").then(|| {
            let batch: TransactionBatch =
                serde_json::from_slice(&fs::read(&batch_file).unwrap()).unwrap();
            let control = |replace| {
                let tx = batch
                    .asset_transactions
                    .iter()
                    .find(|tx| {
                        matches!(
                            tx.unsigned.operation,
                            AssetTransactionOperation::ReplaceEverydayKey(_)
                        ) == replace
                    })
                    .unwrap();
                asset_transaction_tx_id(tx)
            };
            vec![
                control(true),
                control(false),
                transfer_tx_id(&batch.transactions[0]),
            ]
        });
        let receipts = apply_certified(&data_dir, batch_file, name);
        if let Some(expected) = expected_order {
            assert_eq!(
                receipts.iter().map(|r| r.tx_id.clone()).collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(receipts.len(), count);
        assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
    };
    let peer = std::iter::repeat_with(|| RootBackup::generate(&domain).unwrap())
        .find(|r| member_count != 64 || r.address.0[0] % 64 == 23)
        .unwrap();
    let peer_key = EverydayBackup::generate().unwrap();
    let submit_payment = |from: &RootBackup, to: &RootBackup, key: &EverydayBackup, amount| {
        let quote = transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: data_dir.clone(),
            from: from.address.to_string(),
            to: to.address.to_string(),
            amount,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .unwrap();
        let key_file = parent.join(format!("{}-fixture.json", from.address));
        if !key_file.exists() {
            atomic_write_private_key_bytes(
                &key_file,
                &zeroize::Zeroizing::new(serde_json::to_vec(key).unwrap()),
            )
            .unwrap();
        }
        let signed = wallet_sign_transfer_appointed(
            WalletSignTransferOptions {
                key_file,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                to: to.address.to_string(),
                amount,
                fee: quote.minimum_fee,
                sequence: quote.sequence,
            },
            from.address,
            1,
        )
        .unwrap();
        submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_transfer_json: serde_json::to_string(&signed).unwrap(),
        })
        .unwrap();
    };
    let check_control_fee = |tx: &SignedAssetTransaction| {
        let original = store.read_ledger().unwrap();
        let mut ledger = original.clone();
        let rules = postfiat_execution::AssetExecutionCompatibility::strict()
            .with_rejected_tx_fee_activation_height(Some(1));
        for valid in [true, false] {
            let mut signed = tx.clone();
            if !valid {
                signed.signature_hex.replace_range(
                    ..2,
                    if signed.signature_hex.starts_with("00") {
                        "01"
                    } else {
                        "00"
                    },
                );
            }
            let rejected = Receipt::rejected(
                postfiat_execution::asset_transaction_tx_id(&signed),
                "insufficient_funds",
                "control fee fixture",
            );
            let receipt = postfiat_execution::claim_rejected_asset_transaction_fee(
                &genesis,
                &mut ledger,
                &signed,
                rejected.clone(),
                10,
                rules,
            );
            assert_eq!(receipt, rejected);
            assert_eq!(ledger, original);
        }
    };
    for (operation, sequence) in [
        (
            Operation::Appoint(key_a.consent(&domain, root.address, 0).unwrap()),
            1,
        ),
        (
            Operation::Replace(everyday.consent(&domain, root.address, 1).unwrap()),
            2,
        ),
    ] {
        if sequence == 2 && member_count > 0 {
            let mut members: Vec<_> = (0..member_count)
                .map(|_| {
                    (
                        std::iter::repeat_with(|| RootBackup::generate(&domain).unwrap())
                            .find(|r| member_count != 64 || r.address.0[0] % 64 != 23)
                            .unwrap(),
                        EverydayBackup::generate().unwrap(),
                    )
                })
                .collect();
            if member_count == postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS {
                // Start from the empty peer so this seeded tip has no earlier receipt journal.
                let data_dir = other_dir.clone();
                let store = NodeStore::new(&data_dir);
                // Seed a persisted pending snapshot. Only the incoming control goes through admission.
                let mut ledger = store.read_ledger().unwrap();
                let mut pending = MempoolState::empty();
                let control = |member: &RootBackup, key: &EverydayBackup| {
                    let op = Operation::Appoint(key.consent(&domain, member.address, 0).unwrap());
                    serde_json::from_slice::<SignedAssetTransaction>(
                        &sign_control(member, &domain, op, 1, 0, 1500).unwrap(),
                    )
                    .unwrap()
                };
                for (member, key) in &members {
                    let address = member.address.to_string();
                    ledger.ensure_account(&address).balance = 100_000;
                    let tx = control(member, key);
                    pending
                        .pending_asset_transactions
                        .push(MempoolAssetTransactionEntry::new(
                            asset_transaction_tx_id(&tx),
                            tx,
                        ));
                    let transfer = postfiat_rpc_sdk::wallet_sign_transfer_from_fields(
                        postfiat_rpc_sdk::WalletAccount::Appointed {
                            chain_hash: postfiat_types::root_accounts::ChainHash::Sha3_384,
                            backup: key,
                            owner: member.address,
                            epoch: 1,
                            chain_id: &genesis.chain_id,
                            genesis_hash: &genesis_hash(&genesis),
                            protocol_version: genesis.protocol_version,
                        },
                        postfiat_rpc_sdk::WalletSignTransferFields {
                            chain_id: genesis.chain_id.clone(),
                            genesis_hash: genesis_hash(&genesis),
                            protocol_version: genesis.protocol_version,
                            to: root.address.to_string(),
                            amount: 1,
                            fee: 1500,
                            sequence: 1,
                        },
                    )
                    .unwrap();
                    pending
                        .pending
                        .push(MempoolEntry::new(transfer_tx_id(&transfer), transfer));
                }
                let incoming = control(&peer, &peer_key);
                ledger.ensure_account(&peer.address.to_string()).balance = 100_000;
                store.write_ledger(&ledger).unwrap();
                // Choose the scheduling height matching the incoming account's bucket.
                let height = 64 + u64::from(peer.address.0[0] % 64);
                let mut tip = store.read_chain_tip().unwrap();
                tip.height = height - 1;
                // This synthetic non-genesis tip needs a parent block ID for the signed proposal.
                tip.block_hash = "ab".repeat(48);
                store.write_chain_tip(&tip).unwrap();
                store.write_mempool(&pending).unwrap();
                let options = NodeOptions {
                    data_dir: data_dir.clone(),
                };
                assert_eq!(verify_mempool(options.clone()).unwrap().pending_count, 128);
                submit_signed_asset_transaction_json_to_mempool(
                    SignedAssetTransactionJsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_asset_transaction_json: serde_json::to_string(&incoming).unwrap(),
                    },
                )
                .unwrap();
                let updated = store.read_mempool().unwrap();
                assert_eq!(updated.pending_asset_transactions.len(), 64);
                assert_eq!(updated.pending.len(), 63);
                let active: BTreeSet<_> = updated
                    .pending_asset_transactions
                    .iter()
                    .map(|e| e.transaction.unsigned.source.as_str())
                    .collect();
                assert!(active.contains(peer.address.to_string().as_str()));
                let displaced = members
                    .iter()
                    .find(|(m, _)| !active.contains(m.address.to_string().as_str()))
                    .unwrap();
                assert_ne!(displaced.0.address.0[0] % 64, peer.address.0[0] % 64);
                assert!(updated
                    .pending
                    .iter()
                    .all(|e| active.contains(e.transfer.unsigned.from.as_str())));
                assert!(updated.pending_asset_transactions[..4]
                    .iter()
                    .zip(&pending.pending_asset_transactions)
                    .all(|(new, old)| new.tx_id == old.tx_id));
                assert_eq!(verify_mempool(options).unwrap().pending_count, 127);
                let batch = create_mempool_batch(MempoolBatchOptions {
                    data_dir: data_dir.clone(),
                    batch_file: parent.join("priority.json"),
                    max_transactions: 4,
                })
                .unwrap();
                assert_eq!(height, 87);
                let mut expected: Vec<_> = updated
                    .pending_asset_transactions
                    .iter()
                    .map(|e| &e.transaction)
                    .collect();
                expected.sort_by_key(|tx| {
                    let bucket = tx
                        .unsigned
                        .source
                        .parse::<postfiat_types::root_accounts::RootAddress>()
                        .unwrap()
                        .0[0]
                        % 64;
                    (bucket + 64 - 23) % 64
                });
                assert_eq!(
                    batch
                        .asset_transactions
                        .iter()
                        .map(|tx| &tx.unsigned.source)
                        .collect::<Vec<_>>(),
                    expected[..4]
                        .iter()
                        .map(|tx| &tx.unsigned.source)
                        .collect::<Vec<_>>()
                );
                let receipts = apply_certified(&data_dir, parent.join("priority.json"), "priority");
                assert!(receipts.iter().all(|r| r.accepted));
                fs::remove_dir_all(parent).unwrap();
                return;
            }
            for (member, _) in &members {
                submit_payment(&root, member, &key_a, 10_000);
            }
            include_pending("fund-members", member_count);
            let measure = || {
                view_test::set_shadow_check(false);
                let quote = || {
                    transfer_fee_quote(TransferFeeQuoteOptions {
                        data_dir: data_dir.clone(),
                        from: root.address.to_string(),
                        to: peer.address.to_string(),
                        amount: 1,
                        sequence: None,
                        memo_type: None,
                        memo_format: None,
                        memo_data: None,
                    })
                    .unwrap()
                };
                quote();
                view_test::take_executor_runs();
                let start = std::time::Instant::now();
                for _ in 0..10 {
                    quote();
                }
                let count = view_test::take_executor_runs();
                view_test::set_shadow_check(true);
                (count, start.elapsed())
            };
            let service_height = store.read_chain_tip().unwrap().height + 1;
            members.sort_by_key(|(member, _)| {
                (u64::from(member.address.0[0]) + 64 - service_height % 64) % 64
            });
            let (base_runs, base_elapsed) = measure();
            for (member, key) in &members {
                let signed = sign_control(
                    member,
                    &domain,
                    Operation::Appoint(key.consent(&domain, member.address, 0).unwrap()),
                    1,
                    0,
                    1500,
                )
                .unwrap();
                submit_signed_asset_transaction_json_to_mempool(
                    SignedAssetTransactionJsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_asset_transaction_json: String::from_utf8(signed).unwrap(),
                    },
                )
                .unwrap();
            }
            let (pending_runs, pending_elapsed) = measure();
            eprintln!("ten quotes: empty={base_elapsed:?}, pending={pending_elapsed:?}, runs={pending_runs}");
            let (last, key) = members.last().unwrap();
            let (queued, expected_balance) = if member_count == 5 {
                // B can spend 11,000 only after the fifth appointment and its funding transfer.
                let (b, b_key) = &members[0];
                submit_payment(last, b, key, 6_000);
                submit_payment(b, &peer, b_key, 11_000);
                let (c, c_key) = &members[1];
                let c_key = c_key.restore().unwrap();
                let deposit = postfiat_types::OwnedDepositV1 {
                    everyday_intent: None,
                    domain: postfiat_types::FastSwapChainDomainV1 {
                        chain_id: domain.chain_id.clone(),
                        genesis_hash: postfiat_types::FastSwapOpaqueHashV1(domain.genesis),
                        protocol_version: domain.protocol_version,
                    },
                    source_address: c.address.to_string(),
                    source_pubkey: c_key.public_key.clone(),
                    sequence: 1,
                    fee_pft: 1,
                    destination_owner_pubkey: key.restore().unwrap().public_key.clone(),
                    asset: "PFT".into(),
                    amount_atoms: 17,
                    valid_through_height: 100,
                    nonce: [42; 32],
                };
                let signature = postfiat_crypto_provider::signature::sign(
                    EVERYDAY,
                    &c_key.private_key,
                    &postfiat_types::root_accounts::everyday_lane_context(
                        postfiat_types::OWNED_DEPOSIT_CONTEXT_V1,
                        1,
                    ),
                    &deposit.signing_bytes().unwrap(),
                )
                .unwrap();
                admit_fastlane_primary_to_mempool(
                    &data_dir,
                    postfiat_types::FastLanePrimaryTransactionV1 {
                        operation: postfiat_types::FastLanePrimaryOperationV1::OwnedDeposit {
                            signed: postfiat_types::SignedOwnedDepositV1 {
                                deposit,
                                signature,
                                algorithm_id: EVERYDAY.algorithm_id().into(),
                            },
                        },
                    },
                )
                .unwrap();
                (3, 11_000)
            } else {
                submit_payment(last, &peer, key, 100);
                (1, 100)
            };
            assert_eq!(
                verify_mempool(NodeOptions {
                    data_dir: data_dir.clone()
                })
                .unwrap()
                .pending_count,
                member_count + queued
            );
            let mut count = member_count;
            while count > 4 {
                let batch_file = parent.join("round.json");
                create_mempool_batch(MempoolBatchOptions {
                    data_dir: data_dir.clone(),
                    batch_file: batch_file.clone(),
                    max_transactions: member_count + queued,
                })
                .unwrap();
                let receipts = apply_certified(&data_dir, batch_file, "round");
                assert_eq!(receipts.len(), 4);
                assert!(receipts.iter().all(|r| r.accepted));
                count -= 4;
                assert_eq!(store.read_mempool().unwrap().len(), count + queued);
            }
            include_pending("finish", count + queued);
            let ledger = store.read_ledger().unwrap();
            assert_eq!(
                ledger.account(&peer.address.to_string()).unwrap().balance,
                expected_balance
            );
            if member_count == 5 {
                let owner = last.address.to_string();
                assert!(ledger
                    .owned_objects
                    .iter()
                    .any(|o| o.owner_address.as_deref() == Some(owner.as_str()) && o.value == 17));
            }
            assert_eq!(pending_runs, base_runs);
            fs::remove_dir_all(parent).unwrap();
            return;
        }
        if sequence == 2 {
            submit_payment(&root, &peer, &key_a, 10_000);
            include_pending("fund-peer", 1);
            submit_payment(&root, &peer, &key_a, 100);
            let appointment = peer_key.consent(&domain, peer.address, 0).unwrap();
            let quote = asset_fee_quote(AssetFeeQuoteOptions {
                data_dir: data_dir.clone(),
                source: peer.address.to_string(),
                sequence: None,
                operation_json: serde_json::to_string(
                    &AssetTransactionOperation::AppointEverydayKey(appointment.clone()),
                )
                .unwrap(),
            })
            .unwrap();
            let signed = sign_control(
                &peer,
                &domain,
                Operation::Appoint(appointment),
                1,
                0,
                quote.minimum_fee,
            )
            .unwrap();
            submit_signed_asset_transaction_json_to_mempool(
                SignedAssetTransactionJsonSubmitOptions {
                    data_dir: data_dir.clone(),
                    signed_asset_transaction_json: String::from_utf8(signed).unwrap(),
                },
            )
            .unwrap();
        }
        let asset_operation = match &operation {
            Operation::Appoint(op) => AssetTransactionOperation::AppointEverydayKey(op.clone()),
            Operation::Replace(op) => AssetTransactionOperation::ReplaceEverydayKey(op.clone()),
        };
        let quote = asset_fee_quote(AssetFeeQuoteOptions {
            data_dir: data_dir.clone(),
            source: root.address.to_string(),
            operation_json: serde_json::to_string(&asset_operation).unwrap(),
            sequence: None,
        })
        .unwrap();
        let response = postfiat_rpc_sdk::success_response("quote", &quote, vec![]).unwrap();
        postfiat_rpc_sdk::validate_response_kind(
            &response,
            postfiat_rpc_sdk::RpcResponseKind::AssetFeeQuote,
        )
        .unwrap();
        assert_eq!(quote.sequence, sequence);
        assert_eq!(quote.minimum_fee == 0, sequence == 2);
        let json = String::from_utf8(
            sign_control(
                &root,
                &domain,
                operation,
                quote.sequence,
                sequence - 1,
                quote.minimum_fee,
            )
            .unwrap(),
        )
        .unwrap();
        let tx: SignedAssetTransaction = serde_json::from_str(&json).unwrap();
        check_control_fee(&tx);
        let domain = mempool_batch_domain(&genesis);
        let build = |domain, assets| {
            postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
                domain,
                vec![],
                vec![],
                assets,
            )
        };
        let limit = postfiat_types::root_accounts::MAX_ROOT_CONTROLS_PER_BATCH;
        let error = build(&domain, vec![tx.clone(); limit + 1]).unwrap_err();
        assert!(error
            .to_string()
            .contains("control verification budget exceeded"));
        if sequence == 1 && member_count == 0 {
            assert!(quote.base_asset_fee >= 2 * postfiat_types::root_accounts::ROOT_VERIFY_FEE);
            let mut pool = MempoolState::empty();
            for index in 1..=65 {
                let mut member = tx.clone();
                member.unsigned.source =
                    postfiat_types::root_accounts::RootAddress([index; 32]).to_string();
                pool.pending_asset_transactions
                    .push(MempoolAssetTransactionEntry::new(index.to_string(), member));
            }
            assert!(crate::mempool_proposals::enforce_mempool_state_limits(&pool).is_err());
            pool.pending_asset_transactions.pop();
            crate::mempool_proposals::enforce_mempool_state_limits(&pool).unwrap();
            let incoming = postfiat_types::root_accounts::RootAddress([65; 32]).to_string();
            let victim =
                crate::mempool_proposals::root_control_eviction(&pool, &incoming, 1).unwrap();
            assert!(victim >= limit);
            assert_eq!(victim, 63);
            assert!(crate::mempool_proposals::root_control_eviction(&pool, &incoming, 2).is_none());
            assert_eq!(pool.ordinary_count(), 0);
            let mut inactive = domain.clone();
            inactive.root_accounts = false;
            assert!(build(&inactive, vec![tx])
                .unwrap_err()
                .to_string()
                .contains("requires root genesis"));
        }
        let request = serde_json::json!({"id": "control", "method":"mempool_submit_signed_asset_transaction_finality","params":{"signed_asset_transaction_json": &json}});
        assert!(
            serde_json::to_vec(&request).unwrap().len()
                <= postfiat_types::root_accounts::MAX_ROOT_RPC_BYTES
        );
        submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
            data_dir: data_dir.clone(),
            signed_asset_transaction_json: json.clone(),
        })
        .unwrap();
        assert!(
            verify_mempool(NodeOptions {
                data_dir: data_dir.clone()
            })
            .unwrap()
            .verified
        );
        if sequence == 2 {
            let again = submit_signed_asset_transaction_json_to_mempool(
                SignedAssetTransactionJsonSubmitOptions {
                    data_dir: data_dir.clone(),
                    signed_asset_transaction_json: json,
                },
            )
            .unwrap_err();
            assert!(again.to_string().contains("pending root control"));
            let second_quote = asset_fee_quote(AssetFeeQuoteOptions {
                data_dir: data_dir.clone(),
                source: root.address.to_string(),
                sequence: None,
                operation_json: serde_json::to_string(&asset_operation).unwrap(),
            });
            assert!(second_quote
                .unwrap_err()
                .to_string()
                .contains("pending root control"));
            assert!(store.read_mempool().unwrap().pending.is_empty());
            submit_payment(&peer, &root, &peer_key, 100);
            assert_eq!(
                verify_mempool(NodeOptions {
                    data_dir: data_dir.clone()
                })
                .unwrap()
                .pending_count,
                3
            );
            include_pending("controls-and-transfer", 3);
        } else {
            include_pending("control", 1);
        }
    }
    let guard = postfiat_rpc_sdk::root_accounts::sign_spending_guard(
        &root,
        &domain,
        2,
        3,
        true,
        Some(100),
        1000,
    )
    .unwrap();
    check_control_fee(&serde_json::from_slice(&guard).unwrap());
    let sender = root.address.to_string();
    let intent = crate::PftlSwapIntentV1 {
        schema: crate::PFTL_SWAP_INTENT_SCHEMA_V1.into(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        principal: sender.clone(),
        controlled_wallet_id: "fixture-wallet".into(),
        route_id: "fixture-route".into(),
        direction: crate::PftlSwapDirection::Issue,
        output_mode: crate::PftlSwapOutputMode::Private,
        input_reference: "account:sequence:1".into(),
        input_amount_atoms: 1000,
        minimum_output_amount_atoms: 900,
        maximum_fee_atoms: 100,
        quote_id: "01".repeat(48),
        pricing_nav_epoch: 1,
        policy_hash: "02".repeat(48),
        expiry_height: 99,
        idempotency_key: "fixture".into(),
    };
    assert!(
        crate::sign_pftl_swap_intent_with_appointment(&data_dir, &key_a, intent.clone()).is_err()
    );
    let signed_intent =
        crate::sign_pftl_swap_intent_with_appointment(&data_dir, &everyday, intent).unwrap();
    signed_intent.verify_at(&data_dir).unwrap();
    assert!(signed_intent.verify().is_err());
    drop(root);
    let recipient = postfiat_types::root_accounts::RootAddress([7; 32]).to_string();
    let quote = transfer_fee_quote(TransferFeeQuoteOptions {
        data_dir: data_dir.clone(),
        from: sender.clone(),
        to: recipient.clone(),
        amount: FUNDING,
        sequence: None,
        memo_type: None,
        memo_format: None,
        memo_data: None,
    })
    .unwrap();
    let response = postfiat_rpc_sdk::success_response("quote", &quote, vec![]).unwrap();
    postfiat_rpc_sdk::validate_response_kind(
        &response,
        postfiat_rpc_sdk::RpcResponseKind::TransferFeeQuote,
    )
    .unwrap();
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: postfiat_types::ADDRESS_NAMESPACE.into(),
        transaction_kind: postfiat_types::TRANSFER_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: sender.clone(),
        to: recipient.clone(),
        amount: FUNDING,
        fee: quote.minimum_fee,
        sequence: quote.sequence,
        orchard_deposit_binding: None,
    };
    let tx = SignedTransfer {
        signature_hex: bytes_to_hex(&everyday.sign(2, &unsigned.signing_bytes()).unwrap()),
        unsigned,
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&key_b.public_key),
    };
    submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
        data_dir: data_dir.clone(),
        signed_transfer_json: serde_json::to_string(&tx).unwrap(),
    })
    .unwrap();
    include_pending("transfer", 1);
    let state = store.read_ledger().unwrap();
    let account = state.account(&sender).unwrap();
    assert_eq!(
        account.public_key_hex.as_deref(),
        Some(bytes_to_hex(&key_b.public_key).as_str())
    );
    assert_eq!(account.root_authority.as_ref().unwrap().epoch, 2);
    assert_eq!(account.sequence, 2);
    assert_eq!(state.account(&recipient).unwrap().balance, FUNDING);
    let inventory = owned_objects(OwnedObjectsOptions {
        data_dir: data_dir.clone(),
        owner_public_key_hex: bytes_to_hex(&key_b.public_key),
        asset: None,
        limit: None,
        cursor: None,
        omit_owner_keys: false,
        include_inventory_revision: false,
        max_page_bytes: None,
    })
    .unwrap();
    assert_eq!(inventory.object_count, 0);
    assert!(verify_blocks(NodeOptions { data_dir }).unwrap().verified);
    fs::remove_dir_all(parent).unwrap();
}

/// Recheck the same signed request at the independent rejected-fee entry point.
#[cfg(feature = "new-devnet-accounts")]
fn fixture_fee_claim(
    kind: &str,
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &serde_json::Value,
    height: u64,
    compatibility: postfiat_execution::AssetExecutionRules<'_>,
    code: &str,
) -> Receipt {
    let receipt = Receipt::rejected("fee-fixture", code, "local fee eligibility fixture");
    macro_rules! claim {
        ($entry:ident) => {
            postfiat_execution::$entry(
                genesis,
                ledger,
                &serde_json::from_value(transaction.clone()).unwrap(),
                receipt,
                height,
                compatibility,
            )
        };
    }
    match kind {
        "transparent_transfer" => claim!(claim_rejected_transfer_fee),
        "payment_v2" => claim!(claim_rejected_payment_v2_fee),
        "atomic_swap" => claim!(claim_rejected_atomic_swap_fee),
        "escrow_create" | "escrow_finish" | "escrow_cancel" => {
            claim!(claim_rejected_escrow_transaction_fee)
        }
        "nft_mint" | "nft_transfer" | "nft_burn" => claim!(claim_rejected_nft_transaction_fee),
        "offer_create" | "offer_cancel" | "offer_prune_ineligible" => {
            claim!(claim_rejected_offer_transaction_fee)
        }
        _ => claim!(claim_rejected_asset_transaction_fee),
    }
}

/// Runs the signed pairs from the execution inventory through the node's JSON entry point.
#[cfg(feature = "new-devnet-accounts")]
#[test]
#[ignore = "requires signed fixtures from scripts/test-appointed-account-kinds"]
fn guarded_asset_fixture_admission() {
    type Pair = (
        Genesis,
        LedgerState,
        u64,
        serde_json::Value,
        serde_json::Value,
    );
    let directory = std::env::var_os("PFT_TEST_AUTHORITY_FIXTURES").unwrap();
    let mut paths: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let mut failures = Vec::new();
    for path in paths {
        let mut frame: Vec<serde_json::Value> =
            serde_json::from_reader(fs::File::open(&path).unwrap()).unwrap();
        let route_governance: Option<GovernanceState> = if frame.len() == 6 {
            Some(serde_json::from_value(frame.pop().unwrap()).unwrap())
        } else {
            None
        };
        let (genesis, mut ledger, height, day, dual): Pair =
            serde_json::from_value(serde_json::Value::Array(frame)).unwrap();
        let label = path.file_stem().unwrap().to_str().unwrap();
        let kind = label.split_once('.').map_or(label, |(kind, _)| kind);
        // Execution examples start partway through the route. Supply in those
        // snapshots includes tokens already in circulation at the finalized epoch.
        if matches!(
            kind,
            "atomic_swap"
                | "pftl_uniswap_destination_consume"
                | "pftl_uniswap_order_release"
                | "pftl_uniswap_return_import"
                | "vault_bridge_bucket_impair"
                | "vault_bridge_redeem_settle"
        ) {
            for i in 0..ledger.nav_assets.len() {
                let nav = &ledger.nav_assets[i];
                if nav.finalized_epoch > 0 && nav.circulating_supply == 0 {
                    let supply = crate::global_issued_asset_supply(
                        &ledger,
                        &ShieldedState::empty(),
                        &nav.asset_id,
                    )
                    .unwrap();
                    ledger.nav_assets[i].circulating_supply = supply;
                }
            }
        }
        let data_dir = unique_test_dir("account-admission-pair");
        let store = NodeStore::new(&data_dir);
        store
            .init(&genesis, &NodeState::initialized("fixture"))
            .unwrap();
        let mut governance = route_governance.unwrap_or_else(|| store.read_governance().unwrap());
        let features: &[&str] = match kind {
            "account_set" | "issued_payment_v2" => {
                &[postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT]
            }
            "bridge_hold_claim" | "bridge_hold_return" | "offer_prune_ineligible" => {
                &[postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT]
            }
            "external_lane_export_v1" => {
                &[postfiat_types::GOVERNANCE_KIND_EXTERNAL_LANE_EXPORT_ROOT_ACTIVATION_HEIGHT]
            }
            "yolo_target_register_v1" | "yolo_target_submit_v1" => {
                &[postfiat_types::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT]
            }
            "atomic_swap" => &[postfiat_types::GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT],
            _ => &[],
        };
        for feature in features {
            let mut row = super::vault_bridge_governed_route::amendment(feature, 1, 0);
            row.chain_id.clone_from(&genesis.chain_id);
            row.genesis_hash = genesis_hash(&genesis);
            row.protocol_version = genesis.protocol_version;
            governance.apply(row);
        }
        store.write_governance(&governance).unwrap();
        let tip = store
            .write_ledger(&ledger)
            .and_then(|()| reconstruct_chain_tip_for_genesis(&store, &genesis));
        let mut tip = match tip {
            Ok(tip) => tip,
            Err(error) => {
                eprintln!("PROFILE_ADMISSION\t{label}\tfalse\tfixture state\t{error}");
                failures.push(kind.to_owned());
                fs::remove_dir_all(data_dir).unwrap();
                continue;
            }
        };
        tip.height = height - 1;
        store.write_chain_tip(&tip).unwrap();
        let submit = |tx: &serde_json::Value| {
            let json = serde_json::to_string(tx).unwrap();
            match kind {
                "transparent_transfer" => {
                    submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_transfer_json: json,
                    })
                    .map(|_| ())
                }
                "payment_v2" => {
                    submit_signed_payment_v2_json_to_mempool(SignedPaymentV2JsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_payment_v2_json: json,
                    })
                    .map(|_| ())
                }
                "atomic_swap" => submit_signed_atomic_swap_transaction_json_to_mempool(
                    SignedAtomicSwapTransactionJsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_atomic_swap_transaction_json: json,
                    },
                )
                .map(|_| ()),
                "escrow_create" | "escrow_cancel" | "escrow_finish" => {
                    submit_signed_escrow_transaction_json_to_mempool(
                        SignedEscrowTransactionJsonSubmitOptions {
                            data_dir: data_dir.clone(),
                            signed_escrow_transaction_json: json,
                        },
                    )
                    .map(|_| ())
                }
                "offer_create" | "offer_cancel" | "offer_prune_ineligible" => {
                    submit_signed_offer_transaction_json_to_mempool(
                        SignedOfferTransactionJsonSubmitOptions {
                            data_dir: data_dir.clone(),
                            signed_offer_transaction_json: json,
                        },
                    )
                    .map(|_| ())
                }
                "nft_mint" | "nft_transfer" | "nft_burn" => {
                    submit_signed_nft_transaction_json_to_mempool(
                        SignedNftTransactionJsonSubmitOptions {
                            data_dir: data_dir.clone(),
                            signed_nft_transaction_json: json,
                        },
                    )
                    .map(|_| ())
                }
                _ => submit_signed_asset_transaction_json_to_mempool(
                    SignedAssetTransactionJsonSubmitOptions {
                        data_dir: data_dir.clone(),
                        signed_asset_transaction_json: json,
                    },
                )
                .map(|_| ()),
            }
        };
        if kind == "solana_bridge_proof_v1"
            || label.ends_with(".relay")
            || label.ends_with(".expired")
            || matches!(
                kind,
                "external_lane_release_v1"
                    | "bridge_hold_claim"
                    | "escrow_finish"
                    | "offer_prune_ineligible"
                    | "pftl_uniswap_destination_consume"
                    | "pftl_uniswap_refund_source"
                    | "pftl_uniswap_return_import"
            )
        {
            let sender = day["unsigned"]["source"].as_str().unwrap();
            let initial_queue = store.read_mempool().unwrap();
            let mut scratch = ledger.clone();
            scratch
                .account_mut(sender)
                .unwrap()
                .root_authority
                .as_mut()
                .unwrap()
                .spending
                .limit = Some(u64::MAX);
            store.write_ledger(&scratch).unwrap();
            let admitted = submit(&day);
            if let Err(reason) = admitted {
                eprintln!("PROFILE_FUNDED_GUARD\t{label}\tfalse\t{reason}");
                failures.push(kind.to_owned());
            } else {
                eprintln!("PROFILE_FUNDED_GUARD\t{label}\ttrue");
            }
            store.write_mempool(&initial_queue).unwrap();
            store.write_ledger(&ledger).unwrap();
        }
        if kind == "asset_create" {
            if let Ok(builders) = std::env::var("PFT_TEST_UNASSIGNED_BUILDERS") {
                let pending = store.read_mempool().unwrap();
                for name in builders
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .chain(["unassigned_account_fee_debit"])
                {
                    for signed in [&day, &dual] {
                        let mut request = signed.clone();
                        request["unsigned"]["transaction_kind"] = name.into();
                        request["unsigned"]["operation"] = name.into();
                        let reason = format!("unknown asset operation `{name}`");
                        assert!(submit(&request).unwrap_err().to_string().contains(&reason));
                        let mut batch =
                            serde_json::to_value(TransactionBatch::new("unknown", vec![])).unwrap();
                        batch["asset_transactions"] = serde_json::json!([request]);
                        assert!(serde_json::from_value::<TransactionBatch>(batch)
                            .unwrap_err()
                            .to_string()
                            .contains(&reason));
                    }
                    eprintln!("PROFILE_UNASSIGNED\t{name}\tboth account modes refused by admission and the block decoder");
                }
                assert_eq!(pending, store.read_mempool().unwrap());
                assert_eq!(ledger, store.read_ledger().unwrap());
            }
        }
        let day_error = submit(&day)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        if matches!(kind, "transparent_transfer" | "payment_v2") {
            let sender = day["unsigned"]["from"].as_str().unwrap();
            let spending = &mut ledger
                .account_mut(sender)
                .unwrap()
                .root_authority
                .as_mut()
                .unwrap()
                .spending;
            spending.limit = Some(spending.limit.unwrap().checked_add(1).unwrap());
            store.write_ledger(&ledger).unwrap();
        }
        let initial_queue = store.read_mempool().unwrap();
        let dual_error = submit(&dual).err().map(|error| error.to_string());
        let nested = label.ends_with(".nested");
        let refused = if nested {
            day_error.contains("invalid_observer_grant")
        } else {
            day_error.contains("guard_requires_root") || day_error.contains("guard_limit_exceeded")
        };
        let ok = if kind == "vault_bridge_fast_ingress_lifecycle" && dual_error.is_some() {
            assert_eq!(store.read_mempool().unwrap(), initial_queue);
            assert_eq!(store.read_ledger().unwrap(), ledger);
            refused
                && dual_error.as_deref().is_some_and(|e| {
                    e.contains("pfusdc_fast_ingress_lifecycle_public_values_invalid")
                })
        } else {
            refused && dual_error.is_none()
        };
        eprintln!(
            "PROFILE_ADMISSION\t{label}\t{ok}\t{day_error}\t{}",
            dual_error.as_deref().unwrap_or("accepted")
        );
        let rules =
            crate::execution_actions::asset_execution_compatibility_for_genesis_and_governance(
                &genesis,
                &governance,
            )
            .with_rejected_tx_fee_activation_height(Some(1));
        let mut unchanged = ledger.clone();
        let mut damaged = dual.clone();
        let signature = if kind == "atomic_swap" {
            &mut damaged["authorization_1"]["signature_hex"]
        } else {
            &mut damaged["signature_hex"]
        };
        let mut bytes = signature.as_str().unwrap().as_bytes().to_vec();
        bytes[0] = if bytes[0] == b'0' { b'1' } else { b'0' };
        *signature = serde_json::Value::String(String::from_utf8(bytes).unwrap());
        let invalid = fixture_fee_claim(
            kind,
            &genesis,
            &mut unchanged,
            &damaged,
            height,
            rules,
            "business_failure",
        );
        let refusal = if nested {
            "business_failure"
        } else {
            "guard_requires_root"
        };
        let guard = fixture_fee_claim(kind, &genesis, &mut unchanged, &day, height, rules, refusal);
        let mut charged = ledger.clone();
        let positive = fixture_fee_claim(
            kind,
            &genesis,
            &mut charged,
            &dual,
            height,
            rules,
            "business_failure",
        );
        let terms = &dual["unsigned"];
        let payers = if kind == "atomic_swap" {
            ["leg_0", "leg_1"]
                .iter()
                .map(|leg| (&terms[*leg]["owner"], &terms[*leg]["fee"]))
                .collect::<Vec<_>>()
        } else {
            vec![(terms.get("source").unwrap_or(&terms["from"]), &terms["fee"])]
        };
        let mut expected = ledger.clone();
        let mut total = 0;
        let debit_ok = payers.iter().all(|(payer, fee)| {
            let address = payer.as_str().unwrap();
            let fee = fee.as_u64().unwrap();
            total += fee;
            let initial = ledger.account(address).unwrap();
            let after = charged.account(address).unwrap();
            let before_root = initial.root_authority.as_ref().unwrap().root_sequence();
            let after_root = after.root_authority.as_ref().unwrap().root_sequence();
            let has_counter = (
                after_root.checked_sub(before_root),
                after.sequence.checked_sub(initial.sequence),
            );
            *expected.account_mut(address).unwrap() = after.clone();
            initial.balance.checked_sub(fee) == Some(after.balance)
                && matches!(has_counter, (Some(1), Some(0)) | (Some(0), Some(1)))
        });
        let fees_ok = invalid.fee_burned == 0
            && guard.fee_burned == 0
            && unchanged == ledger
            && debit_ok
            && charged == expected
            && total > 0
            && positive.fee_burned == total
            && positive.fee_charged == total;
        eprintln!(
            "PROFILE_FEE_PAIR\t{label}\t{fees_ok}\tcharged={}\trefused={}\t{}",
            positive.fee_charged, invalid.fee_charged, positive.code
        );
        if !fees_ok {
            failures.push(format!("{label}: fee eligibility"));
        }
        if !ok {
            failures.push(kind.to_owned());
        }
        fs::remove_dir_all(data_dir).unwrap();
    }
    assert!(
        failures.is_empty(),
        "unqualified admission fixtures: {failures:?}"
    );
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn debug_note_relay_preserves_an_appointed_accounts_balance_and_counters() {
    use postfiat_types::root_accounts::{
        ChainHash, EverydayEpoch, KeyAppointment, SpendingMeter, EVERYDAY,
    };
    use postfiat_types::{RootAuthority, ShieldMigrateAction, ShieldMintAction, ShieldSpendAction};
    let mut genesis = Genesis::new("postfiat-local");
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    genesis.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
        threshold: 1,
        members: vec![governor.member("relay-test".into())],
    });
    genesis.validate().unwrap();
    let root = postfiat_crypto_provider::signature::root_key_from_seeds(&[37; 96]);
    let recipient = postfiat_types::root_accounts::RootAddress::derive(
        ChainHash::Sha3_384,
        root.public_key.as_slice().try_into().unwrap(),
    )
    .to_string();
    let mut ledger = LedgerState::new(vec![postfiat_types::Account::new(&recipient, 500, None)]);
    let day = postfiat_crypto_provider::signature::keygen_from_seed(EVERYDAY, &[9; 32]).unwrap();
    let account = ledger.account_mut(&recipient).unwrap();
    account.public_key_hex = Some(bytes_to_hex(&day.public_key));
    account.root_authority = Some(RootAuthority {
        root_public_key_hex: bytes_to_hex(&root.public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
        root_sequence: None,
        spending: SpendingMeter {
            limit: Some(0),
            ..Default::default()
        },
        free_edit: false,
        protection_fees: 0,
        epochs: vec![EverydayEpoch {
            rotated_root: None,
            epoch: 1,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&day.public_key),
            guard: true,
            active_from_height: 1,
            superseded_at_height: None,
        }],
    });
    ledger.everyday_key_owners = Some(
        [(
            postfiat_types::root_accounts::everyday_key_fingerprint(&day.public_key),
            KeyAppointment {
                owner: recipient.clone(),
                epoch: 1,
            },
        )]
        .into_iter()
        .collect(),
    );
    let initial = ledger.clone();
    let mut pool = ShieldedState::empty();
    let mut apply = |pool: &mut ShieldedState, action, archive, allowed: bool| {
        let batch = build_shielded_action_batch(&genesis, vec![action]).unwrap();
        verify_shielded_action_batch_id(&genesis, &batch).unwrap();
        let live =
            crate::consensus_artifacts::reject_live_legacy_cleartext_shielded_actions(&batch);
        assert_eq!(
            live.is_ok(),
            matches!(batch.actions[0], ShieldedAction::Migrate(_))
        );
        let before = pool.clone();
        let receipts = execute_shielded_batch(
            &genesis,
            &mut ledger,
            pool,
            &batch,
            2,
            AssetExecutionCompatibility::strict().with_account_profile(&genesis),
            false,
            None,
            &GovernanceState::new(1),
            archive,
        );
        let receipt = &receipts[0];
        assert_eq!(receipt.accepted, allowed, "{}", receipt.message);
        assert_eq!(receipt.fee_charged, 0);
        assert_eq!(ledger, initial);
        if !allowed {
            assert_eq!(*pool, before);
        }
        receipt.tx_id.clone()
    };
    let mint = ShieldedAction::Mint(ShieldMintAction {
        owner: recipient.clone(),
        asset_id: "PFT".into(),
        amount: 20,
        memo: "initial".into(),
    });
    apply(&mut pool, mint.clone(), false, false);
    let id = apply(&mut pool, mint, true, true);
    let spend = ShieldedAction::Spend(ShieldSpendAction {
        note_id: id.clone(),
        to: recipient,
        amount: 10,
        memo: "payment".into(),
    });
    apply(&mut pool, spend.clone(), false, false);
    let mut spent = pool.clone();
    apply(&mut spent, spend.clone(), true, true);
    apply(&mut spent, spend, true, false);
    let migrate = ShieldedAction::Migrate(ShieldMigrateAction {
        note_id: id,
        target_pool: "orchard".into(),
        memo: "move".into(),
    });
    apply(&mut pool, migrate.clone(), false, true);
    apply(&mut pool, migrate, false, false);
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
#[ignore = "requires signed issuer controls from the guarded account inventory"]
fn guarded_fastlane_issuer_admission() {
    use postfiat_types::FastLanePrimaryTransactionV1 as Primary;
    let fixtures = PathBuf::from(std::env::var_os("PFT_TEST_FASTLANE_FIXTURES").unwrap());
    for label in ["deposit", "owned-deposit", "redeem"] {
        let input = fs::File::open(fixtures.join(format!("{label}.json"))).unwrap();
        let (genesis, parent, height, approved, refused): (
            Genesis,
            LedgerState,
            u64,
            Primary,
            Primary,
        ) = serde_json::from_reader(input).unwrap();
        let dir = unique_test_dir(label);
        let store = NodeStore::new(&dir);
        store
            .init(&genesis, &NodeState::initialized("fixture"))
            .unwrap();
        store.write_ledger(&parent).unwrap();
        let mut tip = reconstruct_chain_tip_for_genesis(&store, &genesis).unwrap();
        tip.height = height - 1;
        store.write_chain_tip(&tip).unwrap();
        assert!(admit_fastlane_primary_to_mempool(&dir, refused).is_err());
        assert!(store
            .read_mempool()
            .unwrap()
            .pending_fastlane_primary
            .is_empty());
        let accepted = admit_fastlane_primary_to_mempool(&dir, approved.clone()).unwrap();
        assert_eq!(accepted.transaction, approved);
        assert_eq!(store.read_ledger().unwrap(), parent);
        fs::remove_dir_all(dir).unwrap();
    }
    for height in [4, 5, 10] {
        let input = fs::File::open(fixtures.join(format!("issuer-{height}.json"))).unwrap();
        let (genesis, ledger, signed_height, approved, everyday, bare): (
            Genesis,
            LedgerState,
            u64,
            Primary,
            Primary,
            Primary,
        ) = serde_json::from_reader(input).unwrap();
        assert_eq!(height, signed_height);
        let dir = unique_test_dir("guarded-issuer-admission");
        let store = NodeStore::new(&dir);
        store
            .init(&genesis, &NodeState::initialized("fixture"))
            .unwrap();
        let mut governance = store.read_governance().unwrap();
        let mut gate = super::vault_bridge_governed_route::amendment(
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            1,
            0,
        );
        gate.chain_id.clone_from(&genesis.chain_id);
        gate.genesis_hash = genesis_hash(&genesis);
        gate.protocol_version = genesis.protocol_version;
        governance.apply(gate);
        store.write_governance(&governance).unwrap();
        store.write_ledger(&ledger).unwrap();
        let mut tip = reconstruct_chain_tip_for_genesis(&store, &genesis).unwrap();
        tip.height = height - 1;
        store.write_chain_tip(&tip).unwrap();
        let bridge_governance = store.read_governance().unwrap();
        let rules = asset_execution_compatibility_from_store(&store, &bridge_governance).unwrap();
        for (candidate, expected) in [(bare, false), (everyday, false), (approved, true)] {
            let mut overlay = ledger.clone();
            let receipt =
                crate::execution_actions::execute_fastlane_primary_for_chain_with_compatibility(
                    &genesis,
                    &mut overlay,
                    &candidate,
                    height,
                    rules,
                );
            assert_eq!(
                receipt.accepted, expected,
                "issuer at {height}: {receipt:?}"
            );
            assert_eq!((receipt.fee_charged, receipt.fee_burned), (0, 0));
            if expected {
                assert_eq!(overlay.accounts, ledger.accounts);
            } else {
                assert_eq!(overlay, ledger);
            }
            let admitted = admit_fastlane_primary_to_mempool(&dir, candidate);
            assert_eq!(
                admitted.is_ok(),
                expected,
                "issuer at {height}: {admitted:?}"
            );
            assert_eq!(
                store.read_mempool().unwrap().pending_fastlane_primary.len(),
                usize::from(expected)
            );
            assert_eq!(store.read_ledger().unwrap(), ledger);
        }
        eprintln!("PROFILE_FASTLANE_ISSUER\theight={height}\taccepted=1\trefused=2\tfee=0");
        fs::remove_dir_all(dir).unwrap();
    }
}
