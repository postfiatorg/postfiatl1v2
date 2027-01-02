// A block can be visible before its entries leave the pending list (#811). On
// a root-account chain the first entry of a new wallet is its everyday-key
// appointment, a root control, and pending root controls run first for every
// stage. So while a committed control is still listed, `escrow_fee_quote` must
// keep working for every account (#825).
use super::*;
use postfiat_rpc_sdk::root_accounts::{
    approve_payment, sign_control, sign_everyday_transaction, sign_root_payment, Domain,
    EverydayBackup, Operation, RootBackup,
};
use postfiat_types::root_accounts::{ChainHash, RootAddress, EVERYDAY};

struct Fixture {
    dir: tempfile::TempDir,
    genesis: Genesis,
    domain: Domain,
    root: RootBackup,
    day: EverydayBackup,
    other: String,
    appointment: SignedAssetTransaction,
}

impl Fixture {
    fn store(&self) -> NodeStore {
        NodeStore::new(self.dir.path())
    }

    fn escrow(&self, source: &str) -> io::Result<EscrowFeeQuoteReport> {
        let to = if source == self.other {
            self.root.address.to_string()
        } else {
            self.other.clone()
        };
        escrow_fee_quote(EscrowFeeQuoteOptions {
            data_dir: self.dir.path().into(),
            source: source.to_string(),
            operation_json: serde_json::to_string(&EscrowTransactionOperation::EscrowCreate(
                EscrowCreateOperation {
                    owner: source.to_string(),
                    recipient: to,
                    asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.to_string(),
                    amount: 35,
                    condition: "committed-listed".to_string(),
                    finish_after: 30,
                    cancel_after: 60,
                },
            ))
            .unwrap(),
            sequence: None,
        })
    }

    /// Apply a listed control to the ledger, as the block that carries it does.
    fn commit_control(&self, signed: &SignedAssetTransaction) {
        let store = self.store();
        let governance = store.read_governance().unwrap();
        let mut ledger = store.read_ledger().unwrap();
        let receipt = postfiat_execution::execute_asset_transaction_with_compatibility(
            &self.genesis,
            &mut ledger,
            signed,
            4,
            asset_execution_compatibility_for_genesis_and_governance(&self.genesis, &governance),
        );
        assert!(receipt.accepted, "control: {}", receipt.code);
        store.write_ledger(&ledger).unwrap();
    }

    /// Write a control straight onto the pending list, after the listed ones.
    fn list_control(&self, signed: Vec<u8>) -> String {
        let signed: SignedAssetTransaction = serde_json::from_slice(&signed).unwrap();
        let tx_id = postfiat_execution::asset_transaction_tx_id(&signed);
        let store = self.store();
        let mut mempool = store.read_mempool().unwrap();
        mempool
            .pending_asset_transactions
            .push(MempoolAssetTransactionEntry::new(tx_id.clone(), signed));
        store.write_mempool(&mempool).unwrap();
        tx_id
    }

    /// The escrow quote error with only the control `tx_id` listed.
    fn error_with_only(&self, tx_id: &str) -> String {
        let store = self.store();
        let mut mempool = store.read_mempool().unwrap();
        mempool
            .pending_asset_transactions
            .retain(|e| e.tx_id == tx_id);
        assert_eq!(mempool.len(), 1);
        store.write_mempool(&mempool).unwrap();
        self.escrow(&self.other)
            .expect_err("the listed control alone fails")
            .to_string()
    }

    /// Admit an everyday payment of the appointed account to the pending list.
    fn list_payment(&self) -> SignedTransfer {
        let root = self.root.address.to_string();
        let quote = transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: self.dir.path().into(),
            from: root.clone(),
            to: self.other.clone(),
            amount: 1_000,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .expect("payment quote");
        let unsigned = crate::storage_commit::quote_signed_transfer(
            &self.genesis,
            EVERYDAY,
            root,
            self.other.clone(),
            1_000,
            quote.minimum_fee,
            quote.sequence,
        )
        .unwrap()
        .unsigned;
        let signed = sign_everyday_transaction(
            &self.day,
            1,
            "transfer",
            &serde_json::to_vec(&unsigned).unwrap(),
        )
        .unwrap();
        submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: self.dir.path().into(),
            signed_transfer_json: String::from_utf8(signed.clone()).unwrap(),
        })
        .expect("payment admitted");
        serde_json::from_slice(&signed).unwrap()
    }

    /// One block carries `payment`; the next one carries a prepaid replacement
    /// of the account's everyday key that this node never listed.
    fn commit_payment_then_replacement(&self, payment: &SignedTransfer) {
        let store = self.store();
        let governance = store.read_governance().unwrap();
        let rules =
            asset_execution_compatibility_for_genesis_and_governance(&self.genesis, &governance);
        let mut ledger = store.read_ledger().unwrap();
        let receipt =
            execute_transfer_with_compatibility(&self.genesis, &mut ledger, payment, 4, rules);
        assert!(receipt.accepted, "payment: {}", receipt.code);
        store.write_ledger(&ledger).unwrap();
        let next = EverydayBackup::generate()
            .unwrap()
            .consent(&self.domain, self.root.address, 1)
            .unwrap();
        let signed =
            sign_control(&self.root, &self.domain, Operation::Replace(next), 2, 1, 0).unwrap();
        self.commit_control(&serde_json::from_slice(&signed).unwrap());
    }
}

/// A root-account chain whose root account has appointed its everyday key:
/// the appointment is admitted to the pending list, but not yet committed.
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
    crate::lifecycle_queries::init_with_genesis(
        dir.path().into(),
        "validator-0".into(),
        genesis.clone(),
    )
    .unwrap();
    let store = NodeStore::new(dir.path());
    let root: RootBackup =
        serde_json::from_slice(&std::fs::read(dir.path().join(FAUCET_KEY_FILE)).unwrap()).unwrap();
    // A second, already funded account that has nothing to do with the appointment.
    let other = RootAddress::derive(domain.chain_hash, &[7; 64]).to_string();
    let mut ledger = store.read_ledger().unwrap();
    ledger.ensure_account(&other).balance = 1_000_000;
    store.write_ledger(&ledger).unwrap();
    let mut tip = reconstruct_chain_tip_for_genesis(&store, &genesis).unwrap();
    tip.height = 3;
    store.write_chain_tip(&tip).unwrap();

    // The root account appoints its everyday key: a new wallet's first step.
    let day = EverydayBackup::generate().unwrap();
    let consent = day.consent(&domain, root.address, 0).unwrap();
    let signed = sign_control(&root, &domain, Operation::Appoint(consent), 1, 0, 1500).unwrap();
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: dir.path().into(),
        signed_asset_transaction_json: String::from_utf8(signed.clone()).unwrap(),
    })
    .expect("appointment admitted");
    Fixture {
        dir,
        genesis,
        domain,
        root,
        day,
        other,
        appointment: serde_json::from_slice(&signed).unwrap(),
    }
}

#[test]
fn escrow_fee_quote_works_while_a_committed_appointment_is_still_listed() {
    let f = setup();
    let pending = f.escrow(&f.other).expect("quote with the appointment pending");

    // The block that carries the appointment is applied; cleanup trails it.
    f.commit_control(&f.appointment);
    assert_eq!(f.store().read_mempool().unwrap().len(), 1);
    let during = f
        .escrow(&f.other)
        .expect("quote while the committed appointment is still listed");
    assert_eq!(during.minimum_fee, pending.minimum_fee);

    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    assert_eq!(during, f.escrow(&f.other).expect("quote after cleanup"));
}

#[test]
fn a_committed_appointment_and_payment_beside_a_live_payment_escrow_quote_as_after_cleanup() {
    let f = setup();
    let root = f.root.address.to_string();
    // Two everyday payments from the appointing account, behind its appointment.
    let mut transfers = Vec::new();
    for _ in 0..2 {
        let quote = transfer_fee_quote(TransferFeeQuoteOptions {
            data_dir: f.dir.path().into(),
            from: root.clone(),
            to: f.other.clone(),
            amount: 1_000,
            sequence: None,
            memo_type: None,
            memo_format: None,
            memo_data: None,
        })
        .expect("quote behind the pending appointment");
        let unsigned = crate::storage_commit::quote_signed_transfer(
            &f.genesis,
            EVERYDAY,
            root.clone(),
            f.other.clone(),
            1_000,
            quote.minimum_fee,
            quote.sequence,
        )
        .unwrap()
        .unsigned;
        let signed = sign_everyday_transaction(
            &f.day,
            1,
            "transfer",
            &serde_json::to_vec(&unsigned).unwrap(),
        )
        .unwrap();
        submit_signed_transfer_json_to_mempool(SignedTransferJsonSubmitOptions {
            data_dir: f.dir.path().into(),
            signed_transfer_json: String::from_utf8(signed.clone()).unwrap(),
        })
        .expect("payment admitted");
        transfers.push(serde_json::from_slice::<SignedTransfer>(&signed).unwrap());
    }

    // One block carries the appointment and payment 1; payment 2 is still live.
    f.commit_control(&f.appointment);
    let store = f.store();
    let governance = store.read_governance().unwrap();
    let rules = asset_execution_compatibility_for_genesis_and_governance(&f.genesis, &governance);
    let mut ledger = store.read_ledger().unwrap();
    let receipt =
        execute_transfer_with_compatibility(&f.genesis, &mut ledger, &transfers[0], 4, rules);
    assert!(receipt.accepted, "payment 1: {}", receipt.code);
    store.write_ledger(&ledger).unwrap();
    assert_eq!(store.read_mempool().unwrap().len(), 3);

    let own = f
        .escrow(&root)
        .expect("own quote with two committed entries listed");
    assert_eq!(own.mempool_pending_for_sender, 1);
    assert_eq!(own.sequence, transfers[1].unsigned.sequence + 1);
    let other = f
        .escrow(&f.other)
        .expect("other quote with two committed entries listed");
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 2);
    assert_eq!(own, f.escrow(&root).expect("own quote after cleanup"));
    assert_eq!(other, f.escrow(&f.other).expect("other quote after cleanup"));
}

#[test]
fn a_committed_root_payment_still_listed_is_not_counted_in_the_escrow_quote() {
    let f = setup();
    f.commit_control(&f.appointment);
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    let root = f.root.address.to_string();

    // A payment signed with the root key is a root control that the sender's
    // pending count includes, unlike a key edit.
    let mut payment = postfiat_types::RootPayment {
        account: root.clone(),
        epoch: 1,
        recipient: f.other.clone(),
        amount: 5_000,
        memos: vec![],
        everyday_approval: None,
    };
    let fee = 1500;
    approve_payment(&f.day, &f.domain, &mut payment, 2, fee).unwrap();
    let signed = sign_root_payment(&f.root, &f.domain, payment, 2, fee).unwrap();
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: f.dir.path().into(),
        signed_asset_transaction_json: String::from_utf8(signed.clone()).unwrap(),
    })
    .expect("root payment admitted");
    assert_eq!(f.escrow(&root).unwrap().mempool_pending_for_sender, 1);

    f.commit_control(&serde_json::from_slice(&signed).unwrap());
    let during = f
        .escrow(&root)
        .expect("own quote while the committed root payment is still listed");
    assert_eq!(during.mempool_pending_for_sender, 0);
    let other = f
        .escrow(&f.other)
        .expect("other quote while the committed root payment is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    assert_eq!(during, f.escrow(&root).expect("own quote after cleanup"));
    assert_eq!(other, f.escrow(&f.other).expect("other quote after cleanup"));
}

#[test]
fn a_committed_prepaid_key_replacement_still_listed_does_not_block_escrow_quotes() {
    let f = setup();
    f.commit_control(&f.appointment);
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    // The paid appointment leaves one free key edit: the replacement is quoted at 0.
    let next = EverydayBackup::generate()
        .unwrap()
        .consent(&f.domain, f.root.address, 1)
        .unwrap();
    let signed = sign_control(&f.root, &f.domain, Operation::Replace(next), 2, 1, 0).unwrap();
    submit_signed_asset_transaction_json_to_mempool(SignedAssetTransactionJsonSubmitOptions {
        data_dir: f.dir.path().into(),
        signed_asset_transaction_json: String::from_utf8(signed.clone()).unwrap(),
    })
    .expect("prepaid replacement admitted");

    // Once committed, the free edit is spent, so a rerun is refused for its fee.
    f.commit_control(&serde_json::from_slice(&signed).unwrap());
    let root = f.root.address.to_string();
    let own = f
        .escrow(&root)
        .expect("own quote while the committed replacement is still listed");
    assert_eq!(own.mempool_pending_for_sender, 0);
    let other = f
        .escrow(&f.other)
        .expect("other quote while the committed replacement is still listed");
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    assert_eq!(own, f.escrow(&root).expect("own quote after cleanup"));
    assert_eq!(other, f.escrow(&f.other).expect("other quote after cleanup"));
}

#[test]
fn a_root_sequence_gap_behind_a_committed_appointment_still_fails_the_escrow_quote() {
    let f = setup();
    f.commit_control(&f.appointment);
    // Root sequence 1 is used; 3 skips 2, so it may only run after 2 exists.
    let consent = EverydayBackup::generate()
        .unwrap()
        .consent(&f.domain, f.root.address, 1)
        .unwrap();
    let gap = f.list_control(
        sign_control(&f.root, &f.domain, Operation::Replace(consent), 3, 1, 1500).unwrap(),
    );
    let refused = f
        .escrow(&f.other)
        .expect_err("root sequence 3 is a gap")
        .to_string();
    // The error is the one the gap alone gives today.
    assert_eq!(refused, f.error_with_only(&gap));
    assert!(
        refused.starts_with(&format!(
            "mempool dry-run blocked by stale pending `{gap}`: bad_key_epoch: "
        )),
        "{refused}"
    );
}

#[test]
fn a_root_control_for_another_epoch_behind_a_committed_appointment_still_fails_the_escrow_quote(
) {
    let f = setup();
    f.commit_control(&f.appointment);
    // Root sequence 2 is the next one, but the account is at epoch 1, not 2.
    let payment = postfiat_types::RootPayment {
        account: f.root.address.to_string(),
        epoch: 2,
        recipient: f.other.clone(),
        amount: 5_000,
        memos: vec![],
        everyday_approval: None,
    };
    let conflict =
        f.list_control(sign_root_payment(&f.root, &f.domain, payment, 2, 1500).unwrap());
    let refused = f
        .escrow(&f.other)
        .expect_err("a control for epoch 2 cannot run at epoch 1")
        .to_string();
    assert_eq!(refused, f.error_with_only(&conflict));
    assert!(
        refused.starts_with(&format!(
            "mempool dry-run blocked by stale pending `{conflict}`: "
        )),
        "{refused}"
    );
}

#[test]
fn a_committed_payment_listed_past_a_key_replacement_does_not_block_escrow_quotes() {
    let f = setup();
    f.commit_control(&f.appointment);
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    let payment = f.list_payment();
    // The payment names key epoch 1 and the account is now at epoch 2, so a
    // rerun is refused as `sender_mismatch` before its sequence is checked.
    f.commit_payment_then_replacement(&payment);
    assert_eq!(f.store().read_mempool().unwrap().len(), 1);

    let other = f
        .escrow(&f.other)
        .expect("other quote while the committed payment is still listed");
    let root = f.root.address.to_string();
    let own = f
        .escrow(&root)
        .expect("own quote while the committed payment is still listed");
    assert_eq!(own.mempool_pending_for_sender, 0);
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    assert_eq!(other, f.escrow(&f.other).expect("other quote after cleanup"));
    assert_eq!(own, f.escrow(&root).expect("own quote after cleanup"));
}

#[test]
fn a_live_payment_for_a_replaced_key_still_fails_the_escrow_quote() {
    let f = setup();
    f.commit_control(&f.appointment);
    assert_eq!(prune_unexecutable_mempool_entries(f.dir.path()).unwrap(), 1);
    let committed = f.list_payment();
    let live = f.list_payment();
    f.commit_payment_then_replacement(&committed);

    // Only the committed payment is skipped: the live one still blocks.
    let live = transfer_tx_id(&live);
    let expected = format!(
        "mempool dry-run blocked by stale pending `{live}`: sender_mismatch: \
         account intent differs from the current appointment"
    );
    let refused = f.escrow(&f.other).expect_err("live payment for the old key");
    assert_eq!(refused.to_string(), expected);

    // With no committed entry to skip, the first error is returned as it is.
    let store = f.store();
    let mut mempool = store.read_mempool().unwrap();
    mempool.pending.retain(|e| e.tx_id == live);
    assert_eq!(mempool.len(), 1);
    store.write_mempool(&mempool).unwrap();
    let refused = f.escrow(&f.other).expect_err("live payment alone");
    assert_eq!(refused.to_string(), expected);
}
