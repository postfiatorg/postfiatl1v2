// Run the same signed lists against a separate test build of public main.
use super::*;
use postfiat_rpc_sdk::root_accounts::{
    sign_control, sign_everyday_transaction_for_hash, Domain, EverydayBackup, Operation, RootBackup,
};
use postfiat_types::{
    root_accounts::{ChainHash, EVERYDAY},
    *,
};
use std::cell::Cell;

type ExtraWitness = Box<dyn FnOnce(&mut TransactionBatch)>;
thread_local! {
    static WITNESS: Cell<Option<ExtraWitness>> = const { Cell::new(None) };
    static CAP: Cell<Option<usize>> = const { Cell::new(None) };
    static PADDING: Cell<usize> = const { Cell::new(0) };
    static REFUSE_SECOND: Cell<Option<Refusal>> = const { Cell::new(None) };
    static ATTEMPT: Cell<Option<usize>> = const { Cell::new(None) };
}

#[derive(Clone, Copy, PartialEq)]
enum Refusal {
    Budget,
    Growth,
    NoGain,
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        REFUSE_SECOND.set(None);
        ATTEMPT.set(None);
        CAP.set(None);
        PADDING.set(0);
        WITNESS.set(None);
    }
}

// Adjust only the input to the budget check, after the dry run. The
// proposer always reselects from the original queue on the next attempt.
pub(crate) fn with_extra_bytes(mut batch: TransactionBatch) -> TransactionBatch {
    if let Some(insert) = WITNESS.take() {
        let count = batch.transaction_count();
        batch.transactions.pop().unwrap();
        insert(&mut batch);
        assert_eq!(batch.transaction_count(), count);
        let size = serde_json::to_vec(&batch).unwrap().len();
        assert!((786_433..=1_048_576).contains(&size));
    }
    batch.batch_id.push_str(&"0".repeat(PADDING.get()));
    if REFUSE_SECOND.get() == Some(Refusal::NoGain) {
        batch.batch_id.push_str(&"0".repeat(270_000));
    }
    batch
}

pub(crate) fn growth_refusal() -> Option<String> {
    (REFUSE_SECOND.get() == Some(Refusal::Growth) && ATTEMPT.get() == Some(2))
        .then(|| "test ledger growth refusal".into())
}

pub(crate) fn work(actual: u64) -> u64 {
    let Some(previous) = ATTEMPT.get() else {
        return actual;
    };
    let attempt = previous + 1;
    ATTEMPT.set(Some(attempt));
    if matches!(REFUSE_SECOND.get(), Some(Refusal::Budget | Refusal::NoGain)) && attempt == 2 {
        u64::MAX
    } else {
        actual
    }
}

fn fixture(n: usize, edit: bool) -> (tempfile::TempDir, MempoolState) {
    chain(n, edit.then_some(Control::Replace), 0, None).0
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Control {
    Appoint,
    Replace,
    Guard,
    Payment,
    Business,
    Recovery,
}

type Sender = (String, EverydayBackup, RootBackup);

fn chain(
    n: usize,
    control: Option<Control>,
    extra: usize,
    limit: Option<u32>,
) -> ((tempfile::TempDir, MempoolState), Vec<Sender>) {
    let mut senders = Vec::new();
    let dir = tempfile::tempdir().unwrap();
    let mut genesis = Genesis::new("postfiat-local");
    genesis.account_verification_units = limit.and_then(std::num::NonZeroU32::new);
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    super::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    crate::lifecycle_queries::init_with_genesis(
        dir.path().into(),
        "validator-0".into(),
        genesis.clone(),
    )
    .unwrap();
    let store = NodeStore::new(dir.path());
    let mut ledger = store.read_ledger().unwrap();
    let governance = store.read_governance().unwrap();
    let hash = genesis_hash(&genesis);
    let domain = Domain {
        chain_hash: ChainHash::Sha3_384,
        chain_id: genesis.chain_id.clone(),
        genesis: hex_to_bytes(&hash).unwrap().try_into().unwrap(),
        protocol_version: genesis.protocol_version,
    };
    let faucet: RootBackup =
        serde_json::from_slice(&fs::read(dir.path().join(FAUCET_KEY_FILE)).unwrap()).unwrap();
    let recipient = faucet.address.to_string();
    let mut pool = MempoolState::empty();
    for i in 0..(n.div_ceil(64) + usize::from(control.is_some()) + extra) {
        let root = RootBackup::generate(&domain).unwrap();
        let successor = control == Some(Control::Recovery) && i > 0;
        let scheme = if successor {
            root_accounts::SUCCESSOR
        } else {
            EVERYDAY
        };
        let key = EverydayBackup::generate_for(scheme.algorithm_id()).unwrap();
        let from = root.address.to_string();
        ledger.ensure_account(&from).balance = 10_000_000;
        let consent = key.consent(&domain, root.address, 0).unwrap();
        let signed: SignedAssetTransaction = serde_json::from_slice(
            &sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 2000).unwrap(),
        )
        .unwrap();
        let kind = control.filter(|_| i == 0);
        if kind != Some(Control::Appoint) {
            let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
                &genesis,
                &mut ledger,
                &signed,
                if successor { 4 } else { 1 },
                asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
            );
            assert!(receipt.accepted, "{}", receipt.code);
        }
        if let Some(kind) = kind {
            use postfiat_rpc_sdk::root_accounts::{
                approve_business, approve_payment, sign_fastpay_guard, sign_owned_recovery,
                sign_root_payment, sign_root_unsigned,
            };
            let wire = match kind {
                Control::Appoint => serde_json::to_vec(&signed).unwrap(),
                Control::Replace => {
                    let consent = EverydayBackup::generate()
                        .unwrap()
                        .consent(&domain, root.address, 1)
                        .unwrap();
                    sign_control(&root, &domain, Operation::Replace(consent), 2, 1, 2000).unwrap()
                }
                Control::Guard => sign_fastpay_guard(&root, &domain, 1, true, 2000).unwrap(),
                Control::Payment => {
                    let mut op = RootPayment {
                        account: from.clone(),
                        epoch: 1,
                        recipient: recipient.clone(),
                        amount: 10,
                        memos: vec![],
                        everyday_approval: None,
                    };
                    approve_payment(&key, &domain, &mut op, 2, 5000).unwrap();
                    sign_root_payment(&root, &domain, op, 2, 5000).unwrap()
                }
                Control::Business => {
                    let op = AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                        issuer: from.clone(),
                        code: "FILL".into(),
                        version: 1,
                        precision: 2,
                        display_name: "Full blocks".into(),
                        max_supply: Some(1000),
                        requires_authorization: false,
                        freeze_enabled: false,
                        clawback_enabled: false,
                    });
                    let mut tx = crate::storage_commit::quote_asset_for_scheme(
                        &genesis, EVERYDAY, from, 10000, 2, op,
                    )
                    .unwrap()
                    .unsigned;
                    approve_business(&key, &mut tx, 1).unwrap();
                    sign_root_unsigned(&root, &domain, tx).unwrap()
                }
                Control::Recovery => {
                    ledger.everyday_retirement_height = Some(4);
                    ledger.account_parameters = Some(root_accounts::ScheduledAccountParameters {
                        nonce: 1,
                        successor: root_accounts::EverydaySuccessor {
                            scheme: root_accounts::SUCCESSOR.algorithm_id().into(),
                            effective_height: 4,
                        },
                    });
                    let id = "ac".repeat(32);
                    ledger.owned_objects.push(OwnedObject {
                        id: id.clone(),
                        version: 1,
                        owner_address: Some(from.clone()),
                        owner_pubkey_hex: postfiat_crypto_provider::bytes_to_hex(
                            &key.restore().unwrap().public_key,
                        ),
                        value: 100,
                        asset: "PFT".into(),
                    });
                    let op = RecoverOwnedObject {
                        account: from,
                        epoch: 1,
                        input: OwnedObjectRef { id, version: 1 },
                        asset: "PFT".into(),
                        amount: 100,
                        rebind_descriptor: None,
                    };
                    sign_owned_recovery(&root, &domain, op, 2, 2000).unwrap()
                }
            };
            let tx = serde_json::from_slice(&wire).unwrap();
            pool.pending_asset_transactions
                .push(MempoolAssetTransactionEntry::new(
                    postfiat_execution::asset_transaction_tx_id(&tx),
                    tx,
                ));
            continue;
        }
        if senders.len() < extra {
            senders.push((from, key, root));
            continue;
        }
        for sequence in 1..=64.min(n - pool.pending.len()) {
            let u = UnsignedTransfer {
                everyday_intent: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: hash.clone(),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.into(),
                transaction_kind: TRANSFER_TRANSACTION_KIND.into(),
                signature_algorithm_id: scheme.algorithm_id().into(),
                from: from.clone(),
                to: recipient.clone(),
                amount: 10,
                fee: if successor { 2000 } else { 100 },
                sequence: sequence as u64,
                orchard_deposit_binding: None,
            };
            let tx = serde_json::from_slice(
                &sign_everyday_transaction_for_hash(
                    &key,
                    1,
                    "transfer",
                    &serde_json::to_vec(&u).unwrap(),
                    domain.chain_hash,
                )
                .unwrap(),
            )
            .unwrap();
            pool.pending.push(MempoolEntry::new(
                postfiat_execution::transfer_tx_id(&tx),
                tx,
            ));
        }
    }
    store.write_ledger(&ledger).unwrap();
    let mut tip = reconstruct_chain_tip_for_genesis(&store, &genesis).unwrap();
    tip.height = 3;
    store.write_chain_tip(&tip).unwrap();
    ((dir, pool), senders)
}

// Synthetic pending vote records exercise the actual anchored-work input on
// both builds. The proposer counts votes here and does not authenticate them.
fn set_work(dir: &Path, outside: u64) {
    let store = NodeStore::new(dir);
    let mut ledger = store.read_ledger().unwrap();
    if outside == 0 && ledger.fastpay_version_fences.is_empty() {
        return;
    }
    ledger.fastpay_version_fences.clear();
    if outside > 0 {
        let genesis = store.read_genesis().unwrap();
        let lock_id = "ef".repeat(48);
        let order = OwnedUnwrapOrderV3 {
            domain: OwnedCertificateDomain {
                schema: "test".into(),
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(&genesis),
                protocol_version: genesis.protocol_version,
                registry_id: "ab".repeat(48),
            },
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                owner_key_epoch: Some(1),
                committee_epoch: 1,
                valid_from_height: 1,
                expires_at_height: 3,
                recovery_closes_at_height: 5,
                lock_id: lock_id.clone(),
            },
            inputs: vec![OwnedObjectRef {
                id: "aa".repeat(32),
                version: 1,
            }],
            to_address: "test".into(),
            amount: 1,
            asset: "PFT".into(),
            fee: 1,
            nonce: 1,
            memos: vec![],
        };
        let cert = FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
            order,
            owner_pubkey_hex: String::new(),
            owner_signature_hex: String::new(),
            votes: (1..outside)
                .map(|i| OwnedUnwrapVote {
                    validator_id: i.to_string(),
                    signature_hex: String::new(),
                })
                .collect(),
        });
        ledger.fastpay_version_fences.push(FastPayVersionFenceV1 {
            schema: FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
            operation: cert.operation(),
            origin: FastPayFenceOriginV1::Consensusless,
            committee_epoch: 1,
            registry_root: cert.domain().registry_id.clone(),
            lock_id,
            inputs: cert.inputs().to_vec(),
            decision: FastPayRecoveryDecisionV1::Confirmed {
                order_digest: "cd".repeat(48),
                certificate_digest: "dc".repeat(48),
            },
            certificate: Some(cert),
            decided_at_height: 1,
            next_versions: vec![],
        });
        assert_eq!(
            crate::account_block_budget::anchored_work(&ledger.fastpay_version_fences).unwrap(),
            outside
        );
    }
    store.write_ledger(&ledger).unwrap();
}

fn choose(
    dir: &Path,
    pool: &MempoolState,
    outside: u64,
    refusal: Option<Refusal>,
) -> io::Result<TransactionBatch> {
    let _reset = Reset;
    NodeStore::new(dir).write_mempool(pool).unwrap();
    ATTEMPT.set(Some(0));
    set_work(dir, outside);
    REFUSE_SECOND.set(refusal);
    let opts = MempoolBatchOptions {
        data_dir: dir.into(),
        batch_file: dir.join("choice.json"),
        max_transactions: CAP.get().unwrap_or(1024),
    };
    let batch = create_mempool_batch_with_max_bytes_retaining_pending(opts, Some(2_000_000))?;
    if refusal.is_some() {
        assert_eq!(ATTEMPT.get(), Some(3));
    }
    Ok(batch)
}

fn domain(dir: &Path) -> postfiat_mempool_dag::MempoolBatchDomain {
    mempool_batch_domain(&NodeStore::new(dir).read_genesis().unwrap())
}

#[test]
fn block_is_full_to_the_last_payment() {
    let (tmp, mut list) = fixture(1000, false);
    let dir = tmp.path();
    for n in [1000, 69, 53] {
        list.pending.truncate(n);
        let mut b = choose(dir, &list, 0, None).unwrap();
        assert_eq!(b.transaction_count(), 52);
        assert_eq!(ATTEMPT.get(), None);
        b.transactions.push(list.pending[52].transfer.clone());
        assert!(
            postfiat_mempool_dag::check_account_budget_with_external_work(
                &domain(dir),
                &b,
                |_| false,
                0
            )
            .is_err()
        );
    }
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn second_refusal_takes_half() {
    let (tmp, list) = fixture(69, false);
    let expected: TransactionBatch = old(tmp.path(), &list, "plain");
    assert_eq!(expected.transaction_count(), 34);
    // Either the search finds no gain, or work forces the first half.
    // With 2,992 outside units 69 fails work and 34 passes work but still
    // fails bytes. Searching again would give 26 instead of 17.
    for outside in [0, 2992] {
        PADDING.set(380_000);
        let small = choose(tmp.path(), &list, outside, None).unwrap();
        assert_eq!(small.transactions, expected.transactions[..17]);
    }
    // No gain above 34. A further refusal at 34 must take 17, never retry 34.
    assert_eq!(
        choose(tmp.path(), &list, 0, Some(Refusal::NoGain))
            .unwrap()
            .transaction_count(),
        17
    );
    for reason in [Refusal::Budget, Refusal::Growth] {
        assert_eq!(
            choose(tmp.path(), &list, 0, Some(reason)).unwrap(),
            expected
        );
        assert!(REFUSE_SECOND.get().is_none());
    }
}

#[test]
fn reserve_is_kept() {
    let (tmp, mut list) = fixture(69, true);
    let edits = std::mem::take(&mut list.pending_asset_transactions);
    let full = choose(tmp.path(), &list, 0, None).unwrap();
    assert_eq!(full.transaction_count(), 52);
    list.pending.truncate(full.transaction_count());
    list.pending_asset_transactions = edits;
    let with_edit = choose(tmp.path(), &list, 0, None).unwrap();
    assert_eq!(with_edit.asset_transactions.len(), 1);
    assert_eq!(with_edit.transactions, full.transactions);
    execute(tmp.path(), &with_edit);
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn only_bytes_start_the_search() {
    use Control::*;
    for kind in [Appoint, Replace, Guard, Payment, Business] {
        eprintln!("root {kind:?}");
        let n = 69;
        let ((tmp, list), _) = chain(n, Some(kind), 0, None);
        let b = choose(tmp.path(), &list, 0, None).unwrap();
        assert_eq!(b.asset_transactions.len(), 1);
        assert!(b.transactions.len() < 40);
        let expected: TransactionBatch = old(tmp.path(), &list, "plain");
        assert_eq!(b, expected);
    }
    for limit in [2048, 8192, 4096] {
        let ((tmp, list), _) = chain(69, None, 0, Some(limit));
        let b = choose(tmp.path(), &list, 0, None).unwrap();
        if limit == 4096 {
            assert_eq!(b.transaction_count(), 52);
        } else {
            let expected: TransactionBatch = old(tmp.path(), &list, "plain");
            assert_eq!(b, expected);
        }
    }
    let (tmp, list) = fixture(50, false);
    let expected: TransactionBatch = old(tmp.path(), &list, "work");
    assert_eq!(expected.transaction_count(), 25);
    assert_eq!(choose(tmp.path(), &list, 2992, None).unwrap(), expected);
    let (tmp, list) = fixture(53, false);
    let expected: TransactionBatch = old(tmp.path(), &list, "edge");
    assert_eq!(expected.transaction_count(), 26);
    let b = choose(tmp.path(), &list, 2966, None).unwrap();
    assert_eq!(b.transaction_count(), 52);
    assert!(
        postfiat_mempool_dag::check_account_budget_with_external_work(
            &domain(tmp.path()),
            &b,
            |_| false,
            2972
        )
        .is_err()
    );
    assert!(
        postfiat_mempool_dag::check_account_budget_with_external_work(
            &domain(tmp.path()),
            &expected,
            |_| false,
            2972
        )
        .is_ok()
    );
}

#[path = "full_blocks_kinds.rs"]
mod kinds;

fn execute(dir: &Path, batch: &TransactionBatch) -> LedgerState {
    let store = NodeStore::new(dir);
    let genesis = store.read_genesis().unwrap();
    let governance = store.read_governance().unwrap();
    let reference = postfiat_mempool_dag::reference_for_batch(&domain(dir), batch).unwrap();
    postfiat_mempool_dag::verify_batch_payload(&domain(dir), batch, &reference).unwrap();
    let mut ledger = store.read_ledger().unwrap();
    let receipts = crate::execution_actions::execute_transparent_batch_with_limits(
        &genesis,
        &governance,
        &mut ledger,
        batch,
        4,
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance),
        &store.read_shielded().unwrap(),
        &[],
    )
    .unwrap();
    assert_eq!(receipts.len(), batch.transaction_count());
    assert!(receipts.iter().all(|r| r.accepted));
    ledger
}

fn invalid(list: &MempoolState, oversized: bool) -> MempoolEntry {
    let mut tx = list
        .pending
        .iter()
        .find(|e| e.transfer.unsigned.sequence == 1)
        .unwrap()
        .transfer
        .clone();
    tx.unsigned.from = tx.unsigned.to.clone();
    tx.unsigned.sequence = 1;
    if oversized {
        tx.signature_hex.push_str(&"0".repeat(1_050_000));
    }
    MempoolEntry::new(postfiat_execution::transfer_tx_id(&tx), tx)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Observation {
    transfers: Vec<String>,
    controls: Vec<String>,
    retained: Vec<String>,
}

fn mixed(dir: &Path, seed: &MempoolState, i: usize) -> Observation {
    let mut list = MempoolState::empty();
    // Four base-six digits give distinct sender prefixes even after sorting.
    // 300 distinct long lists cross the ordinary byte limit.
    let lengths = if i < 300 {
        [46 + i % 6, 1 + i / 6 % 5, 1 + i / 30 % 5, 5 + i / 150]
    } else {
        [1, 6, 36, 216].map(|place| 1 + (i / place) % 6)
    };
    for (sender, n) in lengths.into_iter().enumerate() {
        let start = 64 * sender;
        list.pending
            .extend_from_slice(&seed.pending[start..start + n]);
    }
    let n = list.pending.len();
    if i >= 300 && i % 3 == 1 {
        list.pending_asset_transactions
            .clone_from(&seed.pending_asset_transactions);
    }
    let outside = if i < 300 {
        6 * (i % 5) as u64
    } else if i % 3 == 1 {
        0
    } else if i % 50 == 2 {
        3060
    } else {
        6
    };
    list.pending.rotate_left(i % n);
    if i < 300 || i % 4 == 1 {
        let bad = invalid(seed, i >= 300 && i % 100 == 1);
        list.pending.insert(if i < 300 { 40 } else { 0 }, bad);
    }
    let b = choose(dir, &list, outside, None).unwrap();
    let mut retained = NodeStore::new(dir).read_mempool().unwrap();
    let ids = retained
        .pending
        .drain(..)
        .map(|t| t.tx_id)
        .chain(
            retained
                .pending_asset_transactions
                .drain(..)
                .map(|t| t.tx_id),
        )
        .collect();
    Observation {
        transfers: b
            .transactions
            .iter()
            .map(postfiat_execution::transfer_tx_id)
            .collect(),
        controls: b
            .asset_transactions
            .iter()
            .map(postfiat_execution::asset_transaction_tx_id)
            .collect(),
        retained: ids,
    }
}

fn write(dir: &Path, name: &str, obj: &impl serde::Serialize) {
    fs::write(dir.join(name), serde_json::to_vec(obj).unwrap()).unwrap();
}
fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> T {
    serde_json::from_slice(&fs::read(dir.join(name)).unwrap()).unwrap()
}

// The reference executable receives only this temporary test chain.
fn old<T: serde::de::DeserializeOwned>(dir: &Path, list: &MempoolState, case: &str) -> T {
    write(dir, "seed.json", list);
    let bin = std::env::var_os("PF_FILL_OLD_TEST").expect("build the public main peer first");
    if dir.join("reference.json").exists() {
        fs::remove_file(dir.join("reference.json")).unwrap();
    }
    let result = std::process::Command::new(bin)
        .args([
            "--ignored",
            "--exact",
            "tests::full_blocks::historical_proposer",
        ])
        .env("PF_FILL_DIR", dir)
        .env("PF_FILL_CASE", case)
        .status()
        .unwrap();
    assert!(result.success());
    read(dir, "reference.json")
}

#[test]
#[ignore = "called by the signed cross-version tests on public main"]
fn historical_proposer() {
    assert_eq!(option_env!("PF_FILL_PEER"), Some("reference"));
    let path = std::env::var_os("PF_FILL_DIR").unwrap();
    let dir = Path::new(&path);
    let mut list: MempoolState = read(dir, "seed.json");
    match std::env::var("PF_FILL_CASE").unwrap().as_str() {
        "wire" => {
            execute(dir, &read(dir, "full.json"));
            list.pending.truncate(52);
            write(dir, "reference.json", &choose(dir, &list, 0, None).unwrap());
        }
        "mixed" => {
            let cases: Vec<_> = (0..1000).map(|i| mixed(dir, &list, i)).collect();
            // Independently check the invalid entry that only longer retries reach.
            let bad = invalid(&list, false);
            list.pending.truncate(1);
            list.pending.insert(0, bad.clone());
            choose(dir, &list, 0, None).unwrap();
            assert!(!NodeStore::new(dir)
                .read_mempool()
                .unwrap()
                .pending
                .contains(&bad));
            write(dir, "reference.json", &cases);
        }
        case @ ("work" | "plain" | "edge") => {
            let outside = match case {
                "work" => 2992,
                "edge" => 2966,
                _ => 0,
            };
            write(
                dir,
                "reference.json",
                &choose(dir, &list, outside, None).unwrap(),
            );
        }
        case @ ("recovery" | "recovery_half") => {
            CAP.set(Some(if case == "recovery" { 11 } else { 5 }));
            write(dir, "reference.json", &choose(dir, &list, 0, None).unwrap());
        }
        "alone" => write(dir, "reference.json", &alone(dir, &list)),
        "growth" => write(dir, "reference.json", &growth(dir, &list)),
        "oversized" => {
            let b = choose(dir, &list, 0, None).unwrap();
            write(
                dir,
                "reference.json",
                &(b, NodeStore::new(dir).read_mempool().unwrap()),
            );
        }
        _ => unreachable!(),
    }
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn never_worse_than_before() {
    let (tmp, list) = fixture(256, true);
    let before: Vec<Observation> = old(tmp.path(), &list, "mixed");
    assert_eq!(before.len(), 1000);
    let mut gains = 0;
    for (i, a) in before.into_iter().enumerate() {
        let b = mixed(tmp.path(), &list, i);
        assert!(b.transfers.starts_with(&a.transfers), "case {i}");
        assert_eq!(b.controls, a.controls, "case {i}");
        assert!(b.retained.iter().all(|id| a.retained.contains(id)));
        for id in a.retained.iter().filter(|id| !b.retained.contains(id)) {
            assert!(b.transfers.len() > a.transfers.len() && i < 300);
            assert_eq!(*id, invalid(&list, false).tx_id);
        }
        gains += usize::from(b.transfers.len() > a.transfers.len());
    }
    eprintln!("longer choices in {gains} of 1000 cases");
    assert!(gains >= 300);
}

fn alone(dir: &Path, list: &MempoolState) -> (String, MempoolState) {
    // One work unit free, two needed even for the first signed transfer.
    // A one-byte wire cap leaves only the first-entry exception.
    NodeStore::new(dir).write_mempool(list).unwrap();
    set_work(dir, 3071);
    let opts = MempoolBatchOptions {
        data_dir: dir.into(),
        batch_file: dir.join("alone.json"),
        max_transactions: 1024,
    };
    let err = create_mempool_batch_with_max_bytes_retaining_pending(opts, Some(1)).unwrap_err();
    (err.to_string(), NodeStore::new(dir).read_mempool().unwrap())
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn valid_head_exceeds_remaining_work() {
    let (tmp, list) = fixture(3, false);
    let dir = tmp.path();
    execute(dir, &choose(dir, &list, 0, None).unwrap());
    // Only the head is eligible for this proposal. Its successors stay queued.
    let expected: (String, MempoolState) = old(dir, &list, "alone");
    assert!(expected.0.contains("payment work fills this batch"));
    assert_eq!(expected.1, list);
    assert_eq!(alone(dir, &list), expected);
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn one_that_never_fits_blocks_nobody_new() {
    let (tmp, mut list) = fixture(3, false);
    list.pending.insert(0, invalid(&list, true));
    let (expected, remaining): (TransactionBatch, MempoolState) =
        old(tmp.path(), &list, "oversized");
    assert_eq!(expected.transaction_count(), 3);
    assert_eq!(choose(tmp.path(), &list, 0, None).unwrap(), expected);
    assert_eq!(
        NodeStore::new(tmp.path()).read_mempool().unwrap(),
        remaining
    );
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn failed_round_is_as_before() {
    let (tmp, list) = fixture(300, false);
    let dir = tmp.path();
    NodeStore::new(dir).write_mempool(&list).unwrap();
    let run = |name| {
        let status = std::process::Command::new(
            std::env::var_os(name).expect("build both validator test binaries"),
        )
        .args([
            "--ignored",
            "--exact",
            "validator_loop::tests::full_blocks_propose",
        ])
        .env("PF_FILL_DIR", dir)
        .env("PF_FILL_BUILD", name)
        .status()
        .unwrap();
        assert!(status.success());
        read::<Vec<TransactionBatch>>(dir, name)
    };
    let before = run("PF_FILL_OLD_PROPOSE");
    let after = run("PF_FILL_PROPOSE");
    assert_eq!(before.len(), 10);
    assert_eq!(before[0].transaction_count(), 34);
    assert_eq!(after[0].transaction_count(), 52);
    assert!(after[0].transactions.starts_with(&before[0].transactions));
    assert_eq!(before[1].transaction_count(), 32);
    assert_eq!(after[1..], before[1..]);
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn old_and_new_accept_each_other() {
    let (tmp, list) = fixture(69, false);
    let b = choose(tmp.path(), &list, 0, None).unwrap();
    assert_eq!(b.transaction_count(), 52);
    write(tmp.path(), "full.json", &b);
    let other: TransactionBatch = old(tmp.path(), &list, "wire");
    assert_eq!(other.transaction_count(), 52);
    execute(tmp.path(), &other);
}

// Both binaries use the existing per-thread state-file ceiling. Only the
// threshold changes. The selector must measure and refuse the actual ledger.
fn growth(dir: &Path, list: &MempoolState) -> TransactionBatch {
    use crate::block_state_work::STATE_FILE_LIMIT;
    struct Restore(u64);
    impl Drop for Restore {
        fn drop(&mut self) {
            STATE_FILE_LIMIT.set(self.0);
        }
    }
    let limit: u64 = read(dir, "limit.json");
    let _restore = Restore(STATE_FILE_LIMIT.replace(limit));
    choose(dir, list, 0, None).unwrap()
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn first_ledger_growth_refusal_halves() {
    let ((tmp, mut list), senders) = chain(1, None, 1, None);
    let dir = tmp.path();
    let mut tx = list.pending.pop().unwrap().transfer.unsigned;
    tx.from.clone_from(&senders[0].0);
    tx.amount = 10_000;
    tx.fee = 1000;
    for sequence in 1..=50 {
        tx.sequence = sequence;
        tx.to = root_accounts::RootAddress::derive(ChainHash::Sha3_384, &[sequence as u8; 64])
            .to_string();
        let transfer = kinds::signed(&senders[0].1, "transfer", &tx);
        list.pending.push(MempoolEntry::new(
            postfiat_execution::transfer_tx_id(&transfer),
            transfer,
        ));
    }
    let mut short = list.clone();
    short.pending.truncate(25);
    let size = |pool: &MempoolState| {
        let batch = choose(dir, pool, 0, None).unwrap();
        assert_eq!(batch.transaction_count(), pool.pending.len());
        postfiat_storage::ledger_state_file_bytes(&execute(dir, &batch)).unwrap()
    };
    let half = size(&short);
    let full = size(&list);
    assert!(half < full - 1);
    write(dir, "limit.json", &(full - 1));
    let expected: TransactionBatch = old(dir, &list, "growth");
    assert_eq!(expected.transaction_count(), 25);
    assert_eq!(growth(dir, &list), expected);
    // Growth retry must also keep halving if the half still exceeds bytes.
    PADDING.set(470_000);
    assert_eq!(growth(dir, &list).transaction_count(), 12);
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn recovery_with_payments_keeps_half() {
    // After retirement payments need the successor. Twelve such witnesses
    // exhaust ordinary work before ordinary bytes. Keep eleven entries and
    // use the byte-heavy envelope to isolate the byte refusal.
    let ((tmp, list), _) = chain(69, Some(Control::Recovery), 0, None);
    assert_eq!(list.pending.len(), 69);
    let dir = tmp.path();
    let natural: TransactionBatch = old(dir, &list, "plain");
    assert_eq!(choose(dir, &list, 0, None).unwrap(), natural);
    let expected: TransactionBatch = old(dir, &list, "recovery_half");
    let first: TransactionBatch = old(dir, &list, "recovery");
    assert_eq!(first.transaction_count(), 11);
    assert_eq!(first.asset_transactions.len(), 1);
    execute(dir, &first);
    CAP.set(Some(11));
    PADDING.set(170_000);
    let result = choose(dir, &list, 0, None).unwrap();
    assert_eq!(result.transaction_count(), 5);
    assert_eq!(result, expected);
}
