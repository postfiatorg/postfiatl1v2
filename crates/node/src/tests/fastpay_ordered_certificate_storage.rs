use super::fastpay_payment_safety::{active_fastpay_fixture, active_fastpay_transfer};
use super::*;
use postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility as execute;
use postfiat_storage::{CommitFinalizedBlock, CurrentStateUpdate, OrderedHistoryCommitment};
use postfiat_types::{
    FastLanePrimaryOperationV1 as Operation, FastLanePrimaryTransactionV1 as Action,
    FastPayCertificateV1, FastPayRecoveryDecisionRequestV1, FastPaySignedOrderV1,
    SignedOwnedTransferOrderV3,
};

#[test]
fn fastpay_ordered_v1_and_v2_persist_the_selected_proof() {
    let (root, dirs, owner) = active_fastpay_fixture();
    let node = NodeStore::new(&dirs[0]);
    let mut cert = active_fastpay_transfer(&dirs, &owner);
    cert.votes.reverse(); // Historical bodies retain arrival order.
    let signed = SignedOwnedTransferOrderV3 {
        order: cert.order.clone(),
        owner_pubkey_hex: cert.owner_pubkey_hex.clone(),
        owner_signature_hex: cert.owner_signature_hex.clone(),
    };
    let (unwrap, signed_unwrap) = signed_unwrap(&node, &owner, &cert);
    for (label, certificate, signed) in [
        (
            "transfer",
            FastPayCertificateV1::Transfer(cert),
            FastPaySignedOrderV1::Transfer(signed),
        ),
        (
            "unwrap",
            FastPayCertificateV1::Unwrap(unwrap),
            FastPaySignedOrderV1::Unwrap(signed_unwrap),
        ),
    ] {
        check_decision(&node, &root.join(label), certificate, signed);
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn signed_unwrap(
    node: &NodeStore,
    owner: &postfiat_crypto_provider::MlDsa65KeyPair,
    transfer: &postfiat_types::OwnedTransferCertificateV3,
) -> (
    postfiat_types::OwnedUnwrapCertificateV3,
    postfiat_types::SignedOwnedUnwrapOrderV3,
) {
    let mut order = postfiat_types::OwnedUnwrapOrderV3 {
        domain: transfer.order.domain.clone(),
        recovery: transfer.order.recovery.clone(),
        inputs: transfer.order.inputs.clone(),
        to_address: "pfactiveunwraprecipient00000000000000001".into(),
        amount: 99,
        asset: "PFT".into(),
        fee: 1,
        nonce: 43,
        memos: vec![],
    };
    order.recovery.lock_id = postfiat_types::fastpay_unwrap_lock_id_v1(&order);
    let bytes = postfiat_execution::owned_unwrap_v3_signing_bytes(&order);
    let sign = |key: &[u8]| {
        bytes_to_hex(
            &ml_dsa_65_sign_with_context(key, &bytes, postfiat_execution::OWNED_UNWRAP_CONTEXT_V3)
                .unwrap(),
        )
    };
    let signed = postfiat_types::SignedOwnedUnwrapOrderV3 {
        order: order.clone(),
        owner_pubkey_hex: bytes_to_hex(&owner.public_key),
        owner_signature_hex: sign(&owner.private_key),
    };
    let keys = read_validator_key_file(&node.data_dir().join(VALIDATOR_KEYS_FILE)).unwrap();
    let votes = keys.validators[..5]
        .iter()
        .rev()
        .map(|key| postfiat_types::OwnedUnwrapVote {
            validator_id: key.node_id.clone(),
            signature_hex: sign(&hex_to_bytes(&key.private_key_hex).unwrap()),
        })
        .collect();
    let cert = postfiat_types::OwnedUnwrapCertificateV3 {
        order,
        owner_pubkey_hex: signed.owner_pubkey_hex.clone(),
        owner_signature_hex: signed.owner_signature_hex.clone(),
        votes,
    };
    (cert, signed)
}

fn check_decision(
    node: &NodeStore,
    root: &Path,
    certificate: FastPayCertificateV1,
    signed: FastPaySignedOrderV1,
) {
    let lock = certificate.recovery().lock_id.clone();
    let reveal = Action {
        operation: Operation::FastPayRecoveryReveal {
            certificate: certificate.clone(),
        },
    };
    let decision = Action {
        operation: Operation::FastPayRecoveryDecision {
            request: FastPayRecoveryDecisionRequestV1 {
                schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                submitted_at_height: 20,
                signed_order: signed,
                cancel_attestations: vec![],
            },
        },
    };
    let primary = postfiat_types::TransactionBatch::new_with_fastlane_primary_transactions(
        "ordered-decision",
        vec![decision.clone()],
    );
    let archive = BatchArchiveEntry {
        batch_kind: "payments".into(),
        batch_id: primary.batch_id.clone(),
        payload_hash: "payload".into(),
        payload_json: serde_json::to_string(&primary).unwrap(),
    };
    for recovery_v2 in [false, true] {
        let rules = postfiat_execution::AssetExecutionCompatibility::strict()
            .with_fastpay_recovery_v2_activation_height(recovery_v2.then_some(1));
        let mut ledger = node.read_ledger().unwrap();
        assert!(execute(&mut ledger, &reveal, 11, rules).accepted);
        // Start a disposable storage fixture at the cut after the reveal.
        // Its suffix carries just the ordered decision and no direct effects.
        let storage = node
            .open_transactional_store_at(root.join(format!("ordered-{recovery_v2}")))
            .unwrap();
        let mut parent = node.read_chain_tip().unwrap();
        parent.height = 19;
        parent.history_base_height = 19;
        parent.receipt_count = 0;
        parent.ordered_batch_count = 0;
        let prefix = OrderedHistoryCommitment::genesis(
            &parent.chain_id,
            &parent.genesis_hash,
            parent.protocol_version,
        )
        .unwrap();
        storage
            .initialize_from_retained_checkpoint(
                &parent,
                &prefix,
                &[],
                CurrentStateUpdate {
                    ledger: Some(&ledger),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(storage
            .read_snapshot()
            .unwrap()
            .fastpay_certificate(&lock)
            .unwrap()
            .is_none());
        let receipt = execute(&mut ledger, &decision, 20, rules);
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
        let mut block = node.read_blocks().unwrap().blocks.pop().unwrap();
        block.header.height = 20;
        block.header.parent_hash = parent.block_hash.clone();
        block.header.block_hash = "decision-block".into();
        block.header.state_root = "decision-state".into();
        block.header.batch_id = archive.batch_id.clone();
        block.header.batch_kind = archive.batch_kind.clone();
        block.header.receipt_count = 1;
        block.receipt_ids = vec![receipt.tx_id.clone()];
        assert!(block.fastpay_pre_state_effects.is_empty());
        let tip = ChainTipState {
            height: 20,
            block_hash: block.header.block_hash.clone(),
            state_root: block.header.state_root.clone(),
            ordered_batch_count: 1,
            receipt_count: 1,
            ..parent.clone()
        };
        storage
            .commit_finalized_block(CommitFinalizedBlock {
                expected_tip: &parent,
                new_tip: &tip,
                block: &block,
                receipts: &[receipt],
                archive_entry: &archive,
                batch_id: &primary.batch_id,
                ordered_history: &prefix.append(&primary.batch_id).unwrap(),
                current_state: CurrentStateUpdate {
                    ledger: Some(&ledger),
                    ..Default::default()
                },
                scheduled_activation_height: None,
                allow_legacy_receipt_id_mismatch: false,
            })
            .unwrap();
        let snapshot = storage.read_snapshot().unwrap();
        assert_eq!(
            snapshot
                .ledger_with_verified_fastpay_certificates()
                .unwrap(),
            ledger
        );
        assert_eq!(
            snapshot.fastpay_certificate(&lock).unwrap().as_ref(),
            Some(&certificate)
        );
    }
}
