// Issue #376: real signed orders through the ordered transaction entry point.
mod reveal_retention {
    use super::*;

    fn enabled() -> crate::AssetExecutionCompatibility {
        post().with_fastpay_reveal_pruning_v1_activation_height(Some(1))
    }

    fn another_order(
        net: &mut Net,
        id: &str,
        version: u64,
        nonce: u64,
    ) -> postfiat_types::OwnedTransferOrderV3 {
        net.ledger.owned_objects.push(postfiat_types::OwnedObject {
            id: id.to_string(),
            version,
            owner_pubkey_hex: net.alice.1.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        let mut order = net.order(&net.bob, nonce, 100, 110, 120);
        order.inputs[0] = postfiat_types::OwnedObjectRef {
            id: id.to_string(),
            version,
        };
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        order
    }

    fn later_order(net: &mut Net, id: &str, nonce: u64) -> postfiat_types::OwnedTransferOrderV3 {
        let mut order = another_order(net, id, 1, nonce);
        order.recovery.valid_from_height = 110;
        order.recovery.expires_at_height = 120;
        order.recovery.recovery_closes_at_height = 130;
        order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
        order
    }

    fn reveal(net: &Net, ledger: &mut LedgerState, order: &postfiat_types::OwnedTransferOrderV3) {
        let receipt = run(
            ledger,
            &reveal_tx(&net.certificate(order, 0..4)),
            111,
            post(),
        );
        assert!(receipt.accepted, "{receipt:?}");
    }

    #[test]
    fn confirmation_prunes_same_lock_and_cross_lock_inputs_but_keeps_other_reveals() {
        let mut net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        // Deliberately conflicting but individually valid certificates; this
        // is a synthetic Byzantine-vote fixture, not a live-network claim.
        let b = net.order(&net.bob, 2, 100, 110, 120);
        let c = another_order(&mut net, "independent", 1, 3);
        let mut ledger = net.ledger.clone();
        for order in [&a, &b, &c] {
            reveal(&net, &mut ledger, order);
        }
        let kept = ledger.fastpay_recovery_reveals[2].clone();
        let receipt = run(
            &mut ledger,
            &decision_tx(&net.signed(&a, &net.alice.0), 120, vec![]),
            120,
            enabled(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_confirmed");
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        assert_eq!(ledger.fastpay_recovery_reveals, vec![kept]);
        assert_eq!(ledger.fastpay_version_fences.len(), 1);
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
    }

    #[test]
    fn finalized_fences_free_full_table_for_a_new_valid_reveal() {
        let mut net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        let b = later_order(&mut net, "fresh-input", 2);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &a);
        let old = ledger.fastpay_recovery_reveals[0].clone();
        let confirmed = run(
            &mut ledger,
            &decision_tx(&net.signed(&a, &net.alice.0), 120, vec![]),
            120,
            post(),
        );
        assert!(confirmed.accepted, "{confirmed:?}");
        // Capacity fixture: duplicate an already validated historical row.
        // This exercises the exact cap, not 4096 independently signed orders.
        ledger.fastpay_recovery_reveals = vec![old; postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS];
        let before = ledger.clone();
        let tx = reveal_tx(&net.certificate(&b, 0..4));
        let legacy = refused(&mut ledger, &tx, 121, post());
        assert!(legacy.contains("ResourceLimitExceeded"), "{legacy}");
        assert_eq!(ledger, before);
        let receipt = run(&mut ledger, &tx, 121, enabled());
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        assert_eq!(
            ledger.fastpay_recovery_reveals[0].lock_id,
            b.recovery.lock_id
        );
    }

    #[test]
    fn live_reveals_at_full_capacity_are_preserved_and_refusal_is_atomic() {
        let mut net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        let b = another_order(&mut net, "fresh-input", 1, 2);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &a);
        let live = ledger.fastpay_recovery_reveals[0].clone();
        ledger.fastpay_recovery_reveals = vec![live; postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS];
        let message = refused(
            &mut ledger,
            &reveal_tx(&net.certificate(&b, 0..4)),
            111,
            enabled(),
        );
        assert!(message.contains("ResourceLimitExceeded"), "{message}");
    }

    #[test]
    fn failed_reveal_does_not_commit_cleanup() {
        let mut net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        let b = later_order(&mut net, "fresh-input", 2);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &a);
        assert!(
            run(
                &mut ledger,
                &decision_tx(&net.signed(&a, &net.alice.0), 120, vec![]),
                120,
                post()
            )
            .accepted
        );
        let mut certificate = net.certificate(&b, 0..4);
        certificate.owner_signature_hex = "00".repeat(certificate.owner_signature_hex.len() / 2);
        refused(&mut ledger, &reveal_tx(&certificate), 121, enabled());
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
    }

    #[test]
    fn cleanup_preserves_live_cross_lock_cancel_protection() {
        let net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        let b = net.order(&net.alice.1, 2, 100, 101, 112);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &a);
        let attestations = (0..3).map(|i| net.attest(&net.committee, i, &b)).collect();
        refused(
            &mut ledger,
            &decision_tx(&net.signed(&b, &net.alice.0), 112, attestations),
            112,
            enabled(),
        );
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        assert!(
            run(
                &mut ledger,
                &decision_tx(&net.signed(&a, &net.alice.0), 120, vec![]),
                120,
                enabled()
            )
            .accepted
        );
        assert!(ledger.fastpay_recovery_reveals.is_empty());
    }
    #[test]
    fn dedicated_height_preserves_full_ledger_bytes_before_activation_in_both_modes() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let mut before = net.ledger.clone();
        reveal(&net, &mut before, &order);
        let decision = decision_tx(&net.signed(&order, &net.alice.0), 120, vec![]);
        for rules in [pre(), post()] {
            let mut legacy = before.clone();
            let expected_receipt = run(&mut legacy, &decision, 120, rules);
            assert!(expected_receipt.accepted);
            let legacy_bytes = serde_json::to_vec(&legacy).unwrap();
            for activation in [None, Some(0), Some(121)] {
                let mut ledger = before.clone();
                let receipt = run(
                    &mut ledger,
                    &decision,
                    120,
                    rules.with_fastpay_reveal_pruning_v1_activation_height(activation),
                );
                assert_eq!(
                    serde_json::to_vec(&receipt).unwrap(),
                    serde_json::to_vec(&expected_receipt).unwrap()
                );
                assert_eq!(serde_json::to_vec(&ledger).unwrap(), legacy_bytes);
            }
            let mut active = before.clone();
            let compat = rules.with_fastpay_reveal_pruning_v1_activation_height(Some(120));
            let receipt = run(&mut active, &decision, 120, compat);
            assert_eq!(
                serde_json::to_vec(&receipt).unwrap(),
                serde_json::to_vec(&expected_receipt).unwrap()
            );
            assert!(active.fastpay_recovery_reveals.is_empty());
            legacy.fastpay_recovery_reveals.clear();
            assert_eq!(
                serde_json::to_vec(&active).unwrap(),
                serde_json::to_vec(&legacy).unwrap()
            );
            let committed = active.clone();
            assert!(run(&mut active, &decision, 120, compat).accepted);
            assert_eq!(active, committed, "decision replay is idempotent");
        }
    }

    #[test]
    fn cancellation_prunes_only_inputs_actually_fenced_and_preserves_later_versions() {
        let net = net(4);
        let original = net.order(&net.bob, 1, 100, 110, 120);
        let shadow = net.order(&net.alice.1, 2, 100, 101, 112);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &original);
        // Historical cancellation semantics are deliberately unchanged. The
        // independent pruning gate only removes rows AFTER the final fence.
        let compat = pre().with_fastpay_reveal_pruning_v1_activation_height(Some(112));
        let receipt = run(
            &mut ledger,
            &decision_tx(&net.signed(&shadow, &net.alice.0), 112, vec![]),
            112,
            compat,
        );
        assert!(receipt.accepted);
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
        assert!(ledger.fastpay_recovery_reveals.is_empty());
        assert_eq!(object_version(&ledger), Some(2));

        let mut next = original.clone();
        next.inputs[0].version = 2;
        next.recovery.valid_from_height = 110;
        next.recovery.expires_at_height = 120;
        next.recovery.recovery_closes_at_height = 130;
        next.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&next);
        let receipt = run(
            &mut ledger,
            &reveal_tx(&net.certificate(&next, 0..4)),
            121,
            enabled(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        let retained = ledger.fastpay_recovery_reveals.clone();
        crate::prune_fastpay_recovery_reveals_v1(&mut ledger);
        assert_eq!(
            ledger.fastpay_recovery_reveals, retained,
            "old version fence cannot prune new version"
        );
    }

    #[test]
    fn expired_unfenced_reveals_are_not_pruned_and_failed_decisions_are_atomic() {
        let mut net = net(4);
        let a = net.order(&net.bob, 1, 100, 110, 120);
        let b = another_order(&mut net, "independent", 1, 2);
        let mut ledger = net.ledger.clone();
        reveal(&net, &mut ledger, &a);
        reveal(&net, &mut ledger, &b);
        assert!(
            run(
                &mut ledger,
                &decision_tx(&net.signed(&a, &net.alice.0), 120, vec![]),
                120,
                post()
            )
            .accepted
        );
        let outsider = party(13);
        refused(
            &mut ledger,
            &decision_tx(&net.signed(&b, &outsider.0), 130, vec![]),
            130,
            enabled(),
        );
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 2);
        // A successful authenticated replay commits cleanup of old A, while
        // expired but undecided B remains available for its eventual confirm.
        assert!(
            run(
                &mut ledger,
                &decision_tx(&net.signed(&a, &net.alice.0), 130, vec![]),
                130,
                enabled()
            )
            .accepted
        );
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        assert_eq!(
            ledger.fastpay_recovery_reveals[0].lock_id,
            b.recovery.lock_id
        );
        assert!(
            run(
                &mut ledger,
                &decision_tx(&net.signed(&b, &net.alice.0), 130, vec![]),
                130,
                enabled()
            )
            .accepted
        );
        assert!(ledger.fastpay_recovery_reveals.is_empty());
    }

    #[test]
    fn unwrap_confirmation_prunes_reveal_and_keeps_fence_and_account_effect() {
        use postfiat_types::*;
        let net = net(4);
        let transfer = net.order(&net.bob, 1, 100, 110, 120);
        let mut order = OwnedUnwrapOrderV3 {
            domain: transfer.domain,
            recovery: transfer.recovery,
            inputs: transfer.inputs,
            to_address: "recipient".into(),
            amount: 99,
            asset: "PFT".into(),
            fee: 1,
            nonce: 1,
            memos: vec![],
        };
        order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
        let bytes = owned_unwrap_v3_signing_bytes(&order);
        let signature = sign(&net.alice.0, &bytes, OWNED_UNWRAP_CONTEXT_V3);
        let certificate = OwnedUnwrapCertificateV3 {
            order: order.clone(),
            owner_pubkey_hex: net.alice.1.clone(),
            owner_signature_hex: signature.clone(),
            votes: net
                .keys
                .iter()
                .map(|(id, key)| OwnedUnwrapVote {
                    validator_id: id.clone(),
                    signature_hex: sign(key, &bytes, OWNED_UNWRAP_CONTEXT_V3),
                })
                .collect(),
        };
        let reveal = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: FastPayCertificateV1::Unwrap(certificate),
            },
        };
        let decision = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: FastPayRecoveryDecisionRequestV1 {
                    schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                    submitted_at_height: 120,
                    signed_order: FastPaySignedOrderV1::Unwrap(SignedOwnedUnwrapOrderV3 {
                        order,
                        owner_pubkey_hex: net.alice.1.clone(),
                        owner_signature_hex: signature,
                    }),
                    cancel_attestations: vec![],
                },
            },
        };
        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal, 111, enabled()).accepted);
        let mut legacy = ledger.clone();
        assert!(run(&mut legacy, &decision, 120, post()).accepted);
        assert!(run(&mut ledger, &decision, 120, enabled()).accepted);
        assert_eq!(ledger.fastpay_version_fences.len(), 1);
        assert!(ledger.fastpay_recovery_reveals.is_empty());
        legacy.fastpay_recovery_reveals.clear();
        assert_eq!(ledger, legacy, "only reveal retention changes");
    }
}
