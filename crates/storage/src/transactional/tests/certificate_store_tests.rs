use super::*;

#[test]
fn ordered_certificate_commits_with_its_fence_and_survives_retry() {
    let dir = TestDir::new("ordered-certificate");
    let store = TransactionalStore::open(&dir.0).unwrap();
    let old = genesis_tip();
    let genesis =
        OrderedHistoryCommitment::genesis(&old.chain_id, &old.genesis_hash, old.protocol_version)
            .unwrap();
    store
        .initialize(&old, &genesis, CurrentStateUpdate::default())
        .unwrap();
    let before = store.read_snapshot().unwrap();
    let mut fence = confirmed_consensusless_fastpay_effect();
    fence.origin = postfiat_types::FastPayFenceOriginV1::OrderedRecovery;
    let mut ledger = LedgerState::empty();
    ledger
        .fastpay_recovery_reveals
        .push(postfiat_types::FastPayRecoveryRevealV1 {
            schema: postfiat_types::FASTPAY_RECOVERY_REVEAL_SCHEMA_V1.into(),
            lock_id: fence.lock_id.clone(),
            order_digest: "33".repeat(48),
            certificate_digest: "44".repeat(48),
            revealed_at_height: 1,
            certificate: fence.certificate.clone().unwrap(),
        });
    let mut alternate = ledger.fastpay_recovery_reveals[0].clone();
    alternate.certificate_digest = "55".repeat(48);
    if let postfiat_types::FastPayCertificateV1::Unwrap(body) = &mut alternate.certificate {
        body.owner_signature_hex = "different proof".into();
    }
    ledger.fastpay_recovery_reveals.insert(0, alternate);
    ledger.fastpay_version_fences.push(fence.clone());
    let postfiat_types::FastPayCertificateV1::Unwrap(body) = fence.certificate.as_ref().unwrap()
    else {
        unreachable!()
    };
    let action = postfiat_types::FastLanePrimaryTransactionV1 {
        operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision {
            request: postfiat_types::FastPayRecoveryDecisionRequestV1 {
                schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: 1,
                cancel_attestations: vec![],
                signed_order: postfiat_types::FastPaySignedOrderV1::Unwrap(
                    postfiat_types::SignedOwnedUnwrapOrderV3 {
                        order: body.order.clone(),
                        owner_pubkey_hex: body.owner_pubkey_hex.clone(),
                        owner_signature_hex: body.owner_signature_hex.clone(),
                    },
                ),
            },
        },
    };
    let id = crate::integrity::to_hex(&action.tx_id().unwrap().0);
    let mut batch = archive();
    batch.payload_json = serde_json::to_string(
        &postfiat_types::TransactionBatch::new_with_fastlane_primary_transactions(
            "batch-1",
            vec![action],
        ),
    )
    .unwrap();
    let receipts = [receipt(&id, true).with_code("fastpay_recovery_confirmed")];
    let block = block(vec![id]);
    let tip = next_tip(1);
    let ordered = genesis.append("batch-1").unwrap();
    let commit = CommitFinalizedBlock {
        expected_tip: &old,
        new_tip: &tip,
        block: &block,
        receipts: &receipts,
        archive_entry: &batch,
        batch_id: "batch-1",
        ordered_history: &ordered,
        current_state: CurrentStateUpdate {
            ledger: Some(&ledger),
            ..Default::default()
        },
        scheduled_activation_height: None,
        allow_legacy_receipt_id_mismatch: false,
    };
    // The store takes its bytes from the selected reveal. Comparing that
    // write against the fence catches a wrong body before publishing the tip.
    let mut inconsistent = ledger.clone();
    inconsistent.fastpay_version_fences[0].certificate =
        Some(inconsistent.fastpay_recovery_reveals[0].certificate.clone());
    let wrong = CommitFinalizedBlock {
        current_state: CurrentStateUpdate {
            ledger: Some(&inconsistent),
            ..Default::default()
        },
        ..commit
    };
    assert!(store.commit_finalized_block(wrong).is_err());
    assert_eq!(store.meta().unwrap().finalized_height, 0);
    assert!(store
        .commit_finalized_block_with_precommit_hook(commit, || Err(database_error("interrupted")))
        .is_err());
    assert_eq!(
        store
            .read_snapshot()
            .unwrap()
            .fastpay_certificate(&fence.lock_id)
            .unwrap(),
        None
    );
    assert_eq!(
        store.commit_finalized_block(commit).unwrap(),
        CommitOutcome::Committed
    );
    assert_eq!(before.fastpay_certificate(&fence.lock_id).unwrap(), None);
    assert_eq!(
        store
            .read_snapshot()
            .unwrap()
            .fastpay_certificate(&fence.lock_id)
            .unwrap(),
        fence.certificate
    );
    assert_eq!(
        store.commit_finalized_block(commit).unwrap(),
        CommitOutcome::AlreadyCommitted
    );

    // A retry must report a missing durable row even with both the original
    // reveal and embedded certificate available. It cannot repair the row.
    let tx = store.begin_durable_write().unwrap();
    tx.open_table(fastpay_certificates::TABLE)
        .unwrap()
        .remove(
            [b"fastpay_certificate/".as_slice(), &[0x22; 48]]
                .concat()
                .as_slice(),
        )
        .unwrap();
    tx.commit().unwrap();
    assert!(store.commit_finalized_block(commit).is_err());
    assert_eq!(
        store
            .commit_finalized_block_logging_shadow_faults(commit)
            .unwrap(),
        CommitOutcome::AlreadyCommitted
    );
    assert!(store
        .read_snapshot()
        .unwrap()
        .ledger_with_verified_fastpay_certificates()
        .is_err());
    assert_eq!(
        store
            .read_snapshot()
            .unwrap()
            .fastpay_certificate(&fence.lock_id)
            .unwrap(),
        None
    );
    // A later rejected recovery may see a fence in the verified archive tip.
    // Its historical confirmation must be independent of the shadow row.
    let later = ChainTipState {
        height: 2,
        ..tip.clone()
    };
    let rejected =
        [receipt(&receipts[0].tx_id, false).with_code("fastpay_recovery_decision_rejected")];
    let rejected_commit = CommitFinalizedBlock {
        new_tip: &later,
        receipts: &rejected,
        ..commit
    };
    let tx = store.begin_durable_write().unwrap();
    assert!(store
        .stage_fastpay_certificates(&tx, &rejected_commit, ShadowCheck::Archive(&ledger), false)
        .is_err());
    let mut future = ledger.clone();
    future.fastpay_version_fences[0].decided_at_height = 3;
    store
        .stage_fastpay_certificates(&tx, &rejected_commit, ShadowCheck::Archive(&future), false)
        .unwrap();
    let mut direct = ledger.clone();
    direct.fastpay_version_fences[0].origin = postfiat_types::FastPayFenceOriginV1::Consensusless;
    store
        .stage_fastpay_certificates(&tx, &rejected_commit, ShadowCheck::Archive(&direct), false)
        .unwrap();
    let mut anchor_block = block.clone();
    anchor_block.fastpay_pre_state_effects = direct.fastpay_version_fences.clone();
    fastpay_index::write_block_anchors(&tx, &anchor_block, &store.integrity_key, &store.counters)
        .unwrap();
    assert!(store
        .stage_fastpay_certificates(&tx, &rejected_commit, ShadowCheck::Archive(&direct), false)
        .is_err());
    drop(tx);
    // Simulate a database last written by a pre-shadow binary. Only the
    // migration rebuild may recover this record from the certified ledger.
    let tx = store.begin_durable_write().unwrap();
    tx.open_table(LOCAL_MIGRATIONS)
        .unwrap()
        .insert(fastpay_certificates::MARKER, b"older-tip".as_slice())
        .unwrap();
    tx.commit().unwrap();
    drop(before);
    drop(store);
    let reopened = TransactionalStore::open(&dir.0).unwrap();
    assert_eq!(
        reopened
            .read_snapshot()
            .unwrap()
            .ledger_with_verified_fastpay_certificates()
            .unwrap(),
        ledger
    );
    assert_eq!(
        reopened
            .read_snapshot()
            .unwrap()
            .fastpay_certificate(&fence.lock_id)
            .unwrap(),
        fence.certificate
    );

    check_two_prunes_and_restore(&reopened, &ledger, tip, ordered);
}

fn check_two_prunes_and_restore(
    store: &TransactionalStore,
    ledger: &LedgerState,
    mut tip: ChainTipState,
    commitment: OrderedHistoryCommitment,
) {
    let checkpoint = |height: u64| {
        serde_json::to_vec(&serde_json::json!({
            "schema":"postfiat-history-checkpoint-v2", "pruned_up_to_height":height, "ledger":ledger
        }))
        .unwrap()
    };
    store
        .prune_retained_history(PruneRetainedHistory {
            expected_tip: &tip,
            new_history_base_height: 1,
            retained_checkpoint: &checkpoint(1),
        })
        .unwrap();
    assert!(store.block(1).unwrap().is_none());
    tip = store.meta().unwrap().chain_tip(&tip.schema);
    let mut next = tip.clone();
    next.height = 2;
    next.block_hash = "block-2".into();
    next.state_root = "state-2".into();
    next.ordered_batch_count = 2;
    let mut suffix = block(vec![]);
    suffix.header.height = 2;
    suffix.header.parent_hash = tip.block_hash.clone();
    suffix.header.block_hash = next.block_hash.clone();
    suffix.header.state_root = next.state_root.clone();
    suffix.header.batch_id = "batch-2".into();
    let mut batch = archive();
    batch.batch_id = suffix.header.batch_id.clone();
    let ordered = commitment.append(&batch.batch_id).unwrap();
    store
        .commit_finalized_block(CommitFinalizedBlock {
            expected_tip: &tip,
            new_tip: &next,
            block: &suffix,
            receipts: &[],
            archive_entry: &batch,
            batch_id: &batch.batch_id,
            ordered_history: &ordered,
            current_state: CurrentStateUpdate::default(),
            scheduled_activation_height: None,
            allow_legacy_receipt_id_mismatch: false,
        })
        .unwrap();
    store
        .prune_retained_history(PruneRetainedHistory {
            expected_tip: &next,
            new_history_base_height: 2,
            retained_checkpoint: &checkpoint(2),
        })
        .unwrap();
    let snap = store.read_snapshot().unwrap();
    assert_eq!(
        snap.ledger_with_verified_fastpay_certificates().unwrap(),
        *ledger
    );
    assert!(snap.block(2).unwrap().is_none());
    let raw = snap
        .current_state_raw("retained_history_checkpoint")
        .unwrap()
        .unwrap();
    let saved: RetainedCheckpointBindingV2 = decode_json(&raw).unwrap();
    let destination = TestDir::new("restore-without-prefix");
    let restored = TransactionalStore::open(&destination.0).unwrap();
    restored
        .initialize_from_retained_checkpoint(
            &snap.chain_tip(),
            &ordered,
            &["batch-1".into(), "batch-2".into()],
            CurrentStateUpdate {
                ledger: saved.ledger.as_ref(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        restored
            .read_snapshot()
            .unwrap()
            .ledger_with_verified_fastpay_certificates()
            .unwrap(),
        *ledger
    );
}

/// Pre-activation conformance vector. The fence value comes from the actual
/// historical encoder. Only this test builds the proposed three-leaf subtree.
#[test]
fn historical_cancellation_matches_the_storage_spec_vector() {
    use sha3::{Digest, Sha3_384};
    fn hash(tag: u8, parts: &[&[u8]]) -> [u8; 48] {
        let mut h = Sha3_384::new();
        h.update([tag]);
        for part in parts {
            h.update(part);
        }
        h.finalize().into()
    }
    fn leaf(key: &[u8], value: &[u8]) -> [u8; 48] {
        hash(0, &[&hash(3, &[key]), &hash(2, &[value])])
    }
    let fence = FastPayVersionFenceV1 {
        schema: postfiat_types::FASTPAY_VERSION_FENCE_SCHEMA_V1.into(),
        operation: postfiat_types::FastPayOperationKindV1::Transfer,
        origin: postfiat_types::FastPayFenceOriginV1::OrderedRecovery,
        committee_epoch: 1,
        registry_root: "22".repeat(48),
        lock_id: "11".repeat(48),
        inputs: vec![postfiat_types::OwnedObjectRef {
            id: "coin".into(),
            version: 7,
        }],
        decision: postfiat_types::FastPayRecoveryDecisionV1::Cancelled,
        decided_at_height: 100,
        next_versions: vec![postfiat_types::OwnedObjectRef {
            id: "coin".into(),
            version: 8,
        }],
        certificate: None,
    };
    let value = fence.state_commitment_bytes().unwrap();
    let lock = [0x11; 48];
    let fence_key = [b"fastpay_fence/".as_slice(), &lock].concat();
    let spent_key = [
        b"fastpay_spent/".as_slice(),
        &4u64.to_be_bytes(),
        b"coin",
        &7u64.to_be_bytes(),
    ]
    .concat();
    let rows = [
        (&fence_key[..], value.as_slice()),
        (&spent_key, lock.as_slice()),
        (b"fastpay_count", &1u64.to_be_bytes()[..]),
    ];
    assert_eq!(value.len(), 364);
    assert_eq!(
        rows.iter()
            .map(|(k, v)| 16 + k.len() + v.len())
            .sum::<usize>(),
        577
    );
    let [decision, spent, count] = rows.map(|(k, v)| leaf(k, v));
    assert_eq!(crate::integrity::to_hex(&decision), "0388e36afbef8d09f8c7be64b40ff7fae4df7d1c114a1f3d65d078ac05c459cd8d2e1bfe9271c28c8fb9e7733771151c");
    let inner = hash(1, &[&spent, &count]);
    let zero = [0; 48];
    let root = hash(
        1,
        &[&decision, &hash(1, &[&zero, &hash(1, &[&zero, &inner])])],
    );
    assert_eq!(crate::integrity::to_hex(&root), "c32bc7220317d21cb5974d306e2ca7fc8f5d7fa2f59bb2ea769492995659471e0ceb201f6419b9e200acd74d058f630a");
}
