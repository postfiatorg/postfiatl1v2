// FastPay recovery v2 regression tests (PR #366). Included inside
// `owned_transfer_recovery_tests`. Every scenario runs through
// `execute_fastlane_primary_transaction_with_compatibility`, the function
// block execution, replay and the mempool dry run call: once before
// activation (historical rules) and once after it (v2 rules).

mod recovery_v2 {
    use super::*;
    use crate::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility;
    use postfiat_crypto_provider::{bytes_to_hex, ml_dsa_65_keygen_from_seed, MlDsa65KeyPair};

    include!("fastpay_pruning_tests.rs");
    include!("empirical_fastpay_tests.rs");
    include!("fastpay_recovery_receipt_pin_tests.rs");

    const OBJECT: &str = "recovery-v2-object";

    fn pre() -> crate::AssetExecutionCompatibility {
        crate::AssetExecutionCompatibility::strict()
    }

    fn post() -> crate::AssetExecutionCompatibility {
        crate::AssetExecutionCompatibility::strict()
            .with_fastpay_recovery_v2_activation_height(Some(1))
    }

    fn party(seed: u8) -> (MlDsa65KeyPair, String) {
        let keypair = ml_dsa_65_keygen_from_seed(&[seed; 32]);
        let public_key_hex = bytes_to_hex(&keypair.public_key);
        (keypair, public_key_hex)
    }

    /// A chain with the recovery policy and one committee of `n` validators
    /// (epoch 7, admitting orders at 90..=110) installed by governance, and
    /// Alice owning `OBJECT` v1 worth 100.
    struct Net {
        keys: Vec<(String, MlDsa65KeyPair)>,
        committee: postfiat_types::FastPayRecoveryCommitteeV1,
        ledger: LedgerState,
        alice: (MlDsa65KeyPair, String),
        bob: String,
    }

    fn committee_from(
        keys: &[(String, MlDsa65KeyPair)],
        epoch: u64,
        from: u64,
        through: u64,
    ) -> postfiat_types::FastPayRecoveryCommitteeV1 {
        postfiat_types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-v3-execution".to_string(),
            "11".repeat(48),
            3,
            epoch,
            from,
            through,
            keys.iter()
                .map(|(id, keypair)| (id.clone(), bytes_to_hex(&keypair.public_key)))
                .collect(),
        )
        .expect("recovery committee")
    }

    fn net(validators: usize) -> Net {
        let keys = (0..validators)
            .map(|index| {
                (
                    format!("validator-{index}"),
                    ml_dsa_65_keygen_from_seed(&[50 + index as u8; 32]),
                )
            })
            .collect::<Vec<_>>();
        let committee = committee_from(&keys, 7, 90, 110);
        let mut ledger = LedgerState::empty();
        execute_fastpay_recovery_governance_update_v1(
            &mut ledger,
            &recovery_governance_update(policy(), committee.clone()),
            80,
        )
        .expect("bootstrap recovery");
        let alice = party(11);
        ledger.owned_objects.push(postfiat_types::OwnedObject {
            owner_address: None,
            id: OBJECT.to_string(),
            version: 1,
            owner_pubkey_hex: alice.1.clone(),
            value: 100,
            asset: "PFT".to_string(),
        });
        Net {
            keys,
            committee,
            ledger,
            alice,
            bob: party(12).1,
        }
    }

    impl Net {
        /// Alice's order spending `OBJECT` v1, paying 99 to `to`.
        fn order(
            &self,
            to: &str,
            nonce: u64,
            valid_from: u64,
            expires: u64,
            closes: u64,
        ) -> postfiat_types::OwnedTransferOrderV3 {
            let mut order = postfiat_types::OwnedTransferOrderV3 {
                domain: self.committee.certificate_domain(),
                recovery: postfiat_types::FastPayOrderRecoveryV1 {
                    owner_key_epoch: None,
                    schema: postfiat_types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.to_string(),
                    committee_epoch: self.committee.committee_epoch,
                    lock_id: "00".repeat(48),
                    valid_from_height: valid_from,
                    expires_at_height: expires,
                    recovery_closes_at_height: closes,
                },
                inputs: vec![postfiat_types::OwnedObjectRef {
                    id: OBJECT.to_string(),
                    version: 1,
                }],
                outputs: vec![postfiat_types::OwnedOutputSpec {
                    owner_pubkey_hex: to.to_string(),
                    value: 99,
                    asset: "PFT".to_string(),
                }],
                fee: 1,
                nonce,
                memos: Vec::new(),
            };
            order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
            order
        }

        fn signed(
            &self,
            order: &postfiat_types::OwnedTransferOrderV3,
            signer: &MlDsa65KeyPair,
        ) -> postfiat_types::SignedOwnedTransferOrderV3 {
            postfiat_types::SignedOwnedTransferOrderV3 {
                order: order.clone(),
                owner_pubkey_hex: bytes_to_hex(&signer.public_key),
                owner_signature_hex: sign(
                    signer,
                    &owned_transfer_v3_signing_bytes(order),
                    OWNED_TRANSFER_CONTEXT_V3,
                ),
            }
        }

        fn certificate(
            &self,
            order: &postfiat_types::OwnedTransferOrderV3,
            voters: std::ops::Range<usize>,
        ) -> postfiat_types::OwnedTransferCertificateV3 {
            let signed = self.signed(order, &self.alice.0);
            let bytes = owned_transfer_v3_signing_bytes(order);
            postfiat_types::OwnedTransferCertificateV3 {
                order: order.clone(),
                owner_pubkey_hex: signed.owner_pubkey_hex,
                owner_signature_hex: signed.owner_signature_hex,
                votes: self.keys[voters]
                    .iter()
                    .map(|(id, keypair)| postfiat_types::OwnedTransferVote {
                        validator_id: id.clone(),
                        signature_hex: sign(keypair, &bytes, OWNED_TRANSFER_CONTEXT_V3),
                    })
                    .collect(),
            }
        }

        /// What `owned_cancel_attest_v3` returns from validator `index`.
        fn attest(
            &self,
            committee: &postfiat_types::FastPayRecoveryCommitteeV1,
            index: usize,
            order: &postfiat_types::OwnedTransferOrderV3,
        ) -> postfiat_types::FastPayCancelAttestationV1 {
            let mut attestation = postfiat_types::FastPayCancelAttestationV1 {
                schema: postfiat_types::FASTPAY_CANCEL_ATTESTATION_SCHEMA_V1.to_string(),
                domain: committee.certificate_domain(),
                committee_epoch: committee.committee_epoch,
                lock_id: order.recovery.lock_id.clone(),
                inputs: order.inputs.clone(),
                validator_id: self.keys[index].0.clone(),
                signature_hex: String::new(),
            };
            attestation.signature_hex = sign(
                &self.keys[index].1,
                &attestation.signing_bytes().expect("attestation bytes"),
                postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
            );
            attestation
        }

        fn owner_of_output(&self, ledger: &LedgerState, owner: &str) -> u64 {
            ledger
                .owned_objects
                .iter()
                .filter(|object| object.owner_pubkey_hex == owner && object.id != OBJECT)
                .map(|object| object.value)
                .sum()
        }
    }

    fn sign(keypair: &MlDsa65KeyPair, bytes: &[u8], context: &[u8]) -> String {
        bytes_to_hex(
            &postfiat_crypto_provider::ml_dsa_65_sign_with_context(
                &keypair.private_key,
                bytes,
                context,
            )
            .expect("sign"),
        )
    }

    fn reveal_tx(
        certificate: &postfiat_types::OwnedTransferCertificateV3,
    ) -> postfiat_types::FastLanePrimaryTransactionV1 {
        postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryReveal {
                certificate: postfiat_types::FastPayCertificateV1::Transfer(certificate.clone()),
            },
        }
    }

    fn decision_tx(
        signed: &postfiat_types::SignedOwnedTransferOrderV3,
        height: u64,
        cancel_attestations: Vec<postfiat_types::FastPayCancelAttestationV1>,
    ) -> postfiat_types::FastLanePrimaryTransactionV1 {
        postfiat_types::FastLanePrimaryTransactionV1 {
            operation: postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision {
                request: postfiat_types::FastPayRecoveryDecisionRequestV1 {
                    schema: postfiat_types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.to_string(),
                    submitted_at_height: height,
                    signed_order: postfiat_types::FastPaySignedOrderV1::Transfer(signed.clone()),
                    cancel_attestations,
                },
            },
        }
    }

    fn run(
        ledger: &mut LedgerState,
        transaction: &postfiat_types::FastLanePrimaryTransactionV1,
        height: u64,
        compatibility: crate::AssetExecutionCompatibility,
    ) -> postfiat_types::Receipt {
        execute_fastlane_primary_transaction_with_compatibility(
            ledger,
            transaction,
            height,
            compatibility,
        )
    }

    /// A refusal must leave the ledger untouched.
    fn refused(
        ledger: &mut LedgerState,
        transaction: &postfiat_types::FastLanePrimaryTransactionV1,
        height: u64,
        compatibility: crate::AssetExecutionCompatibility,
    ) -> String {
        let before = ledger.clone();
        let receipt = run(ledger, transaction, height, compatibility);
        assert!(!receipt.accepted, "expected a refusal: {receipt:?}");
        assert_eq!(*ledger, before, "a refused transaction changed the ledger");
        receipt.message
    }

    fn object_version(ledger: &LedgerState) -> Option<u64> {
        ledger
            .owned_objects
            .iter()
            .find(|object| object.id == OBJECT)
            .map(|object| object.version)
    }

    // ---- Bug 1: cross-lock cancellation ------------------------------------

    /// The reviewer's timing attack. Order A pays Bob (valid 100..=110,
    /// certified by all four validators). Alice signs shadow order B on the
    /// same object (valid 100..=101, recovery closes at 102) and never sends
    /// it to validators. At 102 the decision on B cancels it and bumps the
    /// object; Bob's reveal of A at 111 is then fenced for good. After
    /// activation B cannot be cancelled: every validator voted for A and so
    /// holds A's lock, and the at most f = 1 faulty one cannot reach the
    /// quorum of 3. Bob's payment is then revealed and applied.
    #[test]
    fn timing_attack_shadow_cancel_is_refused_after_activation() {
        let net = net(4);
        let order_a = net.order(&net.bob, 1, 100, 110, 120);
        let certificate_a = net.certificate(&order_a, 0..4);
        let order_b = net.order(&net.alice.1, 2, 100, 101, 102);
        let signed_b = net.signed(&order_b, &net.alice.0);

        // Before activation (historical rules): the theft succeeds.
        let mut ledger = net.ledger.clone();
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed_b, 102, Vec::new()),
            102,
            pre(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
        let message = refused(&mut ledger, &reveal_tx(&certificate_a), 111, pre());
        assert!(message.contains("VersionFenced"), "{message}");
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 0);
        assert_eq!(object_version(&ledger), Some(2));

        // After activation: no attestations, or only the faulty validator's.
        let mut ledger = net.ledger.clone();
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, 102, Vec::new()),
            102,
            post(),
        );
        assert!(
            message.contains("InsufficientQuorum { have: 0, need: 3 }"),
            "{message}"
        );
        let faulty = vec![net.attest(&net.committee, 3, &order_b)];
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, 102, faulty),
            102,
            post(),
        );
        assert!(
            message.contains("InsufficientQuorum { have: 1, need: 3 }"),
            "{message}"
        );
        // Bob reveals A in its window and the payment applies.
        let receipt = run(&mut ledger, &reveal_tx(&certificate_a), 111, post());
        assert!(receipt.accepted, "{receipt:?}");
        let signed_a = net.signed(&order_a, &net.alice.0);
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed_a, 120, Vec::new()),
            120,
            post(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_confirmed");
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
        assert_eq!(object_version(&ledger), None);
    }

    /// An honest cancellation of an order nobody voted for still works after
    /// activation, with attestations from a quorum. Every malformed
    /// attestation set is refused without touching the ledger.
    #[test]
    fn honest_cancel_of_unvoted_order_succeeds_with_attestations() {
        let net = net(4);
        let order_b = net.order(&net.alice.1, 2, 100, 101, 102);
        let signed_b = net.signed(&order_b, &net.alice.0);
        let quorum = (0..3)
            .map(|index| net.attest(&net.committee, index, &order_b))
            .collect::<Vec<_>>();

        // Before activation a request carrying attestations is refused.
        let mut ledger = net.ledger.clone();
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, 102, quorum.clone()),
            102,
            pre(),
        );
        assert!(message.contains("not active"), "{message}");

        let other = net.order(&net.alice.1, 3, 100, 101, 102);
        let mut bad_sets = Vec::new();
        bad_sets.push(quorum[..2].to_vec());
        bad_sets.push(vec![
            quorum[0].clone(),
            quorum[1].clone(),
            quorum[1].clone(),
        ]);
        let mut wrong_lock = quorum.clone();
        wrong_lock[2] = net.attest(&net.committee, 2, &other);
        bad_sets.push(wrong_lock);
        let mut wrong_inputs = quorum.clone();
        wrong_inputs[2].inputs[0].version = 2;
        wrong_inputs[2].signature_hex = sign(
            &net.keys[2].1,
            &wrong_inputs[2].signing_bytes().unwrap(),
            postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
        );
        bad_sets.push(wrong_inputs);
        let mut bad_signature = quorum.clone();
        bad_signature[2].signature_hex = quorum[1].signature_hex.clone();
        bad_sets.push(bad_signature);
        let mut wrong_context = quorum.clone();
        wrong_context[2].signature_hex = sign(
            &net.keys[2].1,
            &wrong_context[2].signing_bytes().unwrap(),
            OWNED_TRANSFER_CONTEXT_V3,
        );
        bad_sets.push(wrong_context);
        let mut non_member = quorum.clone();
        non_member[2].validator_id = "validator-9".to_string();
        bad_sets.push(non_member);
        let mut wrong_epoch = quorum.clone();
        wrong_epoch[2].committee_epoch = 8;
        bad_sets.push(wrong_epoch);
        for attestations in bad_sets {
            let mut scratch = net.ledger.clone();
            refused(
                &mut scratch,
                &decision_tx(&signed_b, 102, attestations),
                102,
                post(),
            );
        }

        let mut ledger = net.ledger.clone();
        let decision = decision_tx(&signed_b, 102, quorum);
        let receipt = run(&mut ledger, &decision, 102, post());
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
        assert_eq!(object_version(&ledger), Some(2));
        let cancelled = ledger.clone();
        // The owner's replay is idempotent; another key's replay is refused.
        let receipt = run(&mut ledger, &decision, 102, post());
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger, cancelled);
        let mallory = party(13);
        let forged = net.signed(&order_b, &mallory.0);
        let message = refused(
            &mut ledger,
            &decision_tx(&forged, 102, Vec::new()),
            102,
            post(),
        );
        assert!(message.contains("OwnerAuthFailed"), "{message}");
    }

    /// The original cross-lock case: A is revealed, then Alice tries to cancel
    /// shadow order B. Before activation the cancel succeeds and fences Bob's
    /// revealed payment. After activation it is refused even with a full
    /// attestation quorum (which honest validators would not give).
    #[test]
    fn revealed_certificate_blocks_cross_lock_cancel() {
        let net = net(4);
        let order_a = net.order(&net.bob, 1, 100, 110, 120);
        let certificate_a = net.certificate(&order_a, 0..3);
        let order_b = net.order(&net.alice.1, 2, 100, 110, 120);
        let signed_b = net.signed(&order_b, &net.alice.0);
        let quorum = (0..3)
            .map(|index| net.attest(&net.committee, index, &order_b))
            .collect::<Vec<_>>();

        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&certificate_a), 111, pre()).accepted);
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed_b, 120, Vec::new()),
            120,
            pre(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");

        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&certificate_a), 111, post()).accepted);
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, 120, quorum),
            120,
            post(),
        );
        assert!(message.contains("InvalidRecovery"), "{message}");
        let signed_a = net.signed(&order_a, &net.alice.0);
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed_a, 120, Vec::new()),
            120,
            post(),
        );
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
    }

    /// Just after a rotation two committees can still certify orders on the
    /// object, and a cancellation waits. Once the old committee's last reveal
    /// window has closed, the new committee's attestations are required.
    #[test]
    fn cancel_waits_while_two_committees_can_certify_the_inputs() {
        let mut net = net(4);
        let second = committee_from(&net.keys, 8, 111, 140);
        execute_fastpay_recovery_governance_update_v1(
            &mut net.ledger,
            &recovery_governance_update(policy(), second.clone()),
            100,
        )
        .expect("rotate");
        let order_b = net.order(&net.alice.1, 2, 100, 101, 102);
        let signed_b = net.signed(&order_b, &net.alice.0);
        let horizon = policy().max_validity_blocks + policy().max_recovery_blocks;
        let relevant = |height| {
            fastpay_cancel_relevant_committees(&net.ledger, &policy(), height)
                .into_iter()
                .map(|committee| committee.committee_epoch)
                .collect::<Vec<_>>()
        };
        assert_eq!(relevant(102), vec![7]);
        assert_eq!(relevant(111), vec![7, 8]);
        assert_eq!(relevant(110 + horizon), vec![7, 8]);
        assert_eq!(relevant(111 + horizon), vec![8]);

        let first_quorum = (0..3)
            .map(|index| net.attest(&net.committee, index, &order_b))
            .collect::<Vec<_>>();
        let second_quorum = (0..3)
            .map(|index| net.attest(&second, index, &order_b))
            .collect::<Vec<_>>();
        let mut ledger = net.ledger.clone();
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, 120, first_quorum.clone()),
            120,
            post(),
        );
        assert!(message.contains("NotYetValid"), "{message}");
        let late = 111 + horizon;
        let message = refused(
            &mut ledger,
            &decision_tx(&signed_b, late, first_quorum),
            late,
            post(),
        );
        assert!(message.contains("InvalidRecovery"), "{message}");
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed_b, late, second_quorum),
            late,
            post(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, "fastpay_recovery_cancelled");
    }

    // ---- Bug 2: two quorum subsets of one order ----------------------------

    /// Six validators, quorum 5; the committee and every vote use the same
    /// six keys. Before activation two subsets of one certificate are stored
    /// as two reveals and the decision refuses forever (the deadlock). After
    /// activation the second subset is the same reveal and the payment applies.
    #[test]
    fn two_quorum_subsets_deadlock_before_activation_and_confirm_after() {
        let net = net(6);
        assert_eq!(net.committee.quorum, 5);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let first = net.certificate(&order, 0..5);
        let second = net.certificate(&order, 1..6);
        assert_ne!(
            fastpay_transfer_certificate_digest_v3(&first).unwrap(),
            fastpay_transfer_certificate_digest_v3(&second).unwrap()
        );
        let signed = net.signed(&order, &net.alice.0);

        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&first), 111, pre()).accepted);
        assert!(run(&mut ledger, &reveal_tx(&second), 112, pre()).accepted);
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 2);
        for height in [120, 500] {
            let message = refused(
                &mut ledger,
                &decision_tx(&signed, height, Vec::new()),
                height,
                pre(),
            );
            assert!(message.contains("InvalidRecovery"), "{message}");
        }
        assert_eq!(object_version(&ledger), Some(1), "payment stuck");

        let mut ledger = net.ledger.clone();
        let revealed = run(&mut ledger, &reveal_tx(&first), 111, post());
        assert!(revealed.accepted);
        let after_first = ledger.clone();
        let again = run(&mut ledger, &reveal_tx(&second), 112, post());
        assert!(again.accepted, "{again:?}");
        assert_eq!(ledger, after_first, "second subset must be the same reveal");
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed, 120, Vec::new()),
            120,
            post(),
        );
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
    }

    /// The reveal table is full (4096). The table is filled by pushing copies
    /// of a real reveal (4095 real certificates would need ~16k ML-DSA
    /// signatures); every operation under test is a real transaction.
    #[test]
    fn duplicate_reveal_at_full_table() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let certificate = net.certificate(&order, 0..4);
        let subset = net.certificate(&order, 0..3);
        let mut full = net.ledger.clone();
        assert!(run(&mut full, &reveal_tx(&certificate), 111, post()).accepted);
        let mut filler = full.fastpay_recovery_reveals[0].clone();
        if let postfiat_types::FastPayCertificateV1::Transfer(value) = &mut filler.certificate {
            value.votes.truncate(1);
            value.order.inputs[0].id = "filler".to_string();
        }
        while full.fastpay_recovery_reveals.len() < postfiat_types::MAX_FASTPAY_RECOVERY_REVEALS {
            let index = full.fastpay_recovery_reveals.len();
            let mut next = filler.clone();
            next.lock_id = format!("{index:096x}");
            next.order_digest = format!("{index:096x}");
            next.certificate_digest = format!("{index:096x}");
            full.fastpay_recovery_reveals.push(next);
        }

        // Before activation: a duplicate is refused for capacity.
        let mut ledger = full.clone();
        for duplicate in [&certificate, &subset] {
            let message = refused(&mut ledger, &reveal_tx(duplicate), 112, pre());
            assert!(message.contains("ResourceLimitExceeded"), "{message}");
        }

        // After activation: both are the existing reveal; a new order is
        // refused for capacity before any signature check, so even a
        // certificate with a garbage owner signature gets that answer.
        let mut ledger = full.clone();
        for duplicate in [&certificate, &subset] {
            let receipt = run(&mut ledger, &reveal_tx(duplicate), 112, post());
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(ledger, full);
        }
        let mut garbage = net.certificate(&net.order(&net.bob, 9, 100, 110, 120), 0..4);
        garbage.owner_signature_hex = "00".repeat(16);
        let message = refused(&mut ledger, &reveal_tx(&garbage), 112, post());
        assert!(message.contains("ResourceLimitExceeded"), "{message}");
        // A duplicate is still verified: a bad signature is never accepted.
        let mut forged = certificate.clone();
        forged.owner_signature_hex = "00".repeat(16);
        let message = refused(&mut ledger, &reveal_tx(&forged), 112, post());
        assert!(message.contains("OwnerAuthFailed"), "{message}");
    }

    // ---- Finding 3: replay authentication ----------------------------------

    /// Before activation a decision request's own signature is never checked
    /// on the confirm path and an idempotent replay returns the fence to
    /// anyone. After activation the request must be signed by the owner, and
    /// a replay is answered only for the key that owns the fence.
    #[test]
    fn decision_requests_and_replays_are_bound_to_the_owner_after_activation() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let certificate = net.certificate(&order, 0..3);
        let signed = net.signed(&order, &net.alice.0);
        let mut zero_signature = signed.clone();
        zero_signature.owner_signature_hex = "00".repeat(signed.owner_signature_hex.len() / 2);
        let mallory = party(13);
        let mallory_signed = net.signed(&order, &mallory.0);

        // Before activation: a zero signature confirms, and Mallory's replay
        // (her own key, a valid signature over Alice's order) is answered.
        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&certificate), 111, pre()).accepted);
        let receipt = run(
            &mut ledger,
            &decision_tx(&zero_signature, 120, Vec::new()),
            120,
            pre(),
        );
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
        let confirmed = ledger.clone();
        for replay in [&zero_signature, &mallory_signed] {
            let receipt = run(
                &mut ledger,
                &decision_tx(replay, 120, Vec::new()),
                120,
                pre(),
            );
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(ledger, confirmed);
        }

        // Before activation Mallory's own valid signature also confirms.
        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&certificate), 111, pre()).accepted);
        let receipt = run(
            &mut ledger,
            &decision_tx(&mallory_signed, 120, Vec::new()),
            120,
            pre(),
        );
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");

        // After activation: a zero signature, or Mallory's valid signature
        // with her own key, cannot confirm Alice's certificate.
        let mut ledger = net.ledger.clone();
        assert!(run(&mut ledger, &reveal_tx(&certificate), 111, post()).accepted);
        for request in [&zero_signature, &mallory_signed] {
            let message = refused(
                &mut ledger,
                &decision_tx(request, 120, Vec::new()),
                120,
                post(),
            );
            assert!(message.contains("OwnerAuthFailed"), "{message}");
        }
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed, 120, Vec::new()),
            120,
            post(),
        );
        assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
        let confirmed = ledger.clone();
        for replay in [&zero_signature, &mallory_signed] {
            let message = refused(
                &mut ledger,
                &decision_tx(replay, 120, Vec::new()),
                120,
                post(),
            );
            assert!(message.contains("OwnerAuthFailed"), "{message}");
        }
        let receipt = run(
            &mut ledger,
            &decision_tx(&signed, 120, Vec::new()),
            120,
            post(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger, confirmed);
    }

    /// A request without attestations keeps its historical JSON and bytes,
    /// so its transaction id is unchanged.
    #[test]
    fn requests_without_attestations_keep_their_encoding() {
        let net = net(4);
        let order = net.order(&net.alice.1, 2, 100, 101, 102);
        let signed = net.signed(&order, &net.alice.0);
        let transaction = decision_tx(&signed, 102, Vec::new());
        let postfiat_types::FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } =
            &transaction.operation
        else {
            unreachable!()
        };
        let json = serde_json::to_value(request).unwrap();
        assert!(json.get("cancel_attestations").is_none());
        let mut expected = b"postfiat.fastpay.recovery-decision-request.v1\0".to_vec();
        expected.extend_from_slice(&(request.schema.len() as u64).to_be_bytes());
        expected.extend_from_slice(request.schema.as_bytes());
        expected.extend_from_slice(&request.submitted_at_height.to_be_bytes());
        let order_bytes = request.signed_order.canonical_bytes().unwrap();
        expected.extend_from_slice(&(order_bytes.len() as u64).to_be_bytes());
        expected.extend_from_slice(&order_bytes);
        assert_eq!(request.canonical_bytes().unwrap(), expected);
        let parsed: postfiat_types::FastPayRecoveryDecisionRequestV1 =
            serde_json::from_value(json).unwrap();
        assert_eq!(&parsed, request);
    }

    /// The attestation's ML-DSA context and signed-bytes tag collide with no
    /// other FastPay message, so no vote, acknowledgement or fence status can
    /// be replayed as an attestation, or the reverse.
    #[test]
    fn cancel_attestation_context_and_tag_are_distinct() {
        use postfiat_types::{
            FASTLANE_CHECKPOINT_CONTEXT_V1, FASTLANE_DEPOSIT_CONTEXT_V1, FASTLANE_EXIT_CONTEXT_V1,
            FASTLANE_EXIT_VOTE_CONTEXT_V1, FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
            FASTPAY_CANCEL_ATTESTATION_SIGNING_TAG_V1, FASTPAY_FENCE_STATUS_CONTEXT_V2,
            FASTPAY_FENCE_STATUS_SIGNING_TAG_V2, FASTSWAP_INTENT_CONTEXT_V1,
            FASTSWAP_VOTE_CONTEXT_V1, OWNED_DEPOSIT_CONTEXT_V1,
        };
        let contexts: [&[u8]; 14] = [
            b"postfiat-l1-v2/owned-transfer/v1",
            OWNED_TRANSFER_CONTEXT,
            OWNED_UNWRAP_CONTEXT,
            OWNED_TRANSFER_CONTEXT_V3,
            OWNED_UNWRAP_CONTEXT_V3,
            FASTPAY_APPLY_ACK_CONTEXT_V1,
            OWNED_DEPOSIT_CONTEXT_V1,
            FASTSWAP_INTENT_CONTEXT_V1,
            FASTSWAP_VOTE_CONTEXT_V1,
            FASTLANE_DEPOSIT_CONTEXT_V1,
            FASTLANE_CHECKPOINT_CONTEXT_V1,
            FASTLANE_EXIT_CONTEXT_V1,
            FASTLANE_EXIT_VOTE_CONTEXT_V1,
            FASTPAY_FENCE_STATUS_CONTEXT_V2,
        ];
        for context in contexts {
            assert!(!context.starts_with(FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1));
            assert!(!FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1.starts_with(context));
        }
        for tag in [
            b"postfiat.owned-transfer.v3\0".as_slice(),
            b"postfiat.owned-unwrap.v3\0",
            b"postfiat.fastpay.apply-ack.v1\0",
            FASTPAY_FENCE_STATUS_SIGNING_TAG_V2,
        ] {
            assert!(!tag.starts_with(FASTPAY_CANCEL_ATTESTATION_SIGNING_TAG_V1));
            assert!(!FASTPAY_CANCEL_ATTESTATION_SIGNING_TAG_V1.starts_with(tag));
        }
    }
}
