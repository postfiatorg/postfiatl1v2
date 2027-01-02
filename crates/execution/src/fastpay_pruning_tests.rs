mod fastpay_pruning {
    use super::*;
    use postfiat_types::{
        fastpay_pruning_v1_activation_height, Genesis, GovernanceAmendment, OwnedObjectRef,
        GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT, MAX_FASTPAY_RECOVERY_REVEALS,
        MAX_FASTPAY_VERSION_FENCES,
    };

    #[test]
    fn governed_activation_preserves_legacy_bytes_until_the_scheduled_block() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let mut ledger = net.ledger.clone();
        let reveal = reveal_tx(&net.certificate(&order, 0..3));
        assert!(run(&mut ledger, &reveal, 111, pre()).accepted);
        let decision = decision_tx(&net.signed(&order, &net.alice.0), 120, Vec::new());
        assert!(run(&mut ledger, &decision, 120, pre()).accepted);
        assert_eq!(ledger.fastpay_version_fences.len(), 1);
        assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
        let legacy_bytes = serde_json::to_vec(&ledger).unwrap();
        assert!(!std::str::from_utf8(&legacy_bytes)
            .unwrap()
            .contains("fastpay_mint_version"));

        let genesis: Genesis = serde_json::from_str(include_str!(
            "../../node/testdata/wan-devnet-height-2-seed/genesis.json"
        ))
        .unwrap();
        // Recorded in the archived WAN devnet chain tip.
        let legacy_hash = "231b1cfb63439c23bdcc3f7ea2f7f3ce7a53f9abffef8f720f47421b575f16e7f2d9ad5e61298207be2e9ce08743f870";
        let mut governance = genesis.initial_governance();
        let unset = fastpay_pruning_v1_activation_height(&genesis, &governance);
        assert_eq!(unset, None);
        begin_fastpay_pruning_block(&mut ledger, unset, 122, &[]);
        prune_finalized_fastpay_records(&mut ledger, unset, 122, &[]);
        assert_eq!(serde_json::to_vec(&ledger).unwrap(), legacy_bytes);

        governance.amendments.push(GovernanceAmendment {
            kind: GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT.into(),
            value: 122,
            chain_id: genesis.chain_id.clone(),
            genesis_hash: legacy_hash.into(),
            protocol_version: genesis.protocol_version,
            ..recovery_governance_update(policy(), net.committee.clone()).amendment
        });
        let governed = fastpay_pruning_v1_activation_height(&genesis, &governance);
        assert_eq!(crate::genesis_hash(&genesis), legacy_hash);
        assert_eq!(governed, Some(122));
        begin_fastpay_pruning_block(&mut ledger, governed, 121, &[]);
        prune_finalized_fastpay_records(&mut ledger, governed, 121, &[]);
        assert_eq!(serde_json::to_vec(&ledger).unwrap(), legacy_bytes);

        let mut replay: LedgerState = serde_json::from_slice(&legacy_bytes).unwrap();
        for state in [&mut ledger, &mut replay] {
            prune_finalized_fastpay_records(state, governed, 122, &[]);
            assert!(state.fastpay_version_fences.is_empty());
            assert!(state.fastpay_recovery_reveals.is_empty());
            assert_eq!(state.fastpay_mint_version, Some(2));
            assert_eq!(net.owner_of_output(state, &net.bob), 99);
        }
        assert_eq!(
            serde_json::to_vec(&ledger).unwrap(),
            serde_json::to_vec(&replay).unwrap()
        );
        let message = refused(&mut replay, &reveal, 123, pre());
        assert!(message.contains("UnknownInput"), "{message}");
    }

    #[test]
    fn pruned_direct_certificate_and_reveal_cannot_spend_a_reused_object_id() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let cert = net.certificate(&order, 0..3);
        let keys = net.committee.validator_public_keys();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &order.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: net.committee.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let mut ledger = net.ledger.clone();
        apply_owned_transfer_certificate_v3(&mut ledger, &cert, context, 101).unwrap();
        let effects = ledger.fastpay_version_fences.clone();
        let activation = Some(102);
        assert_eq!(fastpay_object_mint_version(&ledger, OBJECT), Ok(1));
        begin_fastpay_pruning_block(&mut ledger, activation, 102, &effects);
        assert_eq!(fastpay_object_mint_version(&ledger, OBJECT), Ok(2));
        assert_eq!(fastpay_object_mint_version(&ledger, "fresh"), Ok(1));
        prune_finalized_fastpay_records(&mut ledger, activation, 102, &effects);
        assert_eq!(ledger.fastpay_version_fences, effects);
        prune_finalized_fastpay_records(&mut ledger, activation, 103, &[]);
        assert!(ledger.fastpay_version_fences.is_empty());

        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &cert, context, 104),
            Err(OwnedTransferError::UnknownInput)
        );
        assert_eq!(ledger, before);
        // Fund an independent wrap with the same owner, value and object ID.
        ledger.accounts.push(postfiat_types::Account {
            root_authority: None,
            address: "alice".into(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
        });
        let minted = crate::wrap_to_owned(
            &mut ledger,
            "alice",
            net.alice.1.clone(),
            100,
            "PFT".into(),
            OBJECT.into(),
        )
        .unwrap();
        assert_eq!(minted.version, 2);
        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &cert, context, 105),
            Err(OwnedTransferError::VersionMismatch)
        );
        assert_eq!(ledger, before);
        for compatibility in [pre(), post()] {
            let message = refused(&mut ledger, &reveal_tx(&cert), 111, compatibility);
            assert!(message.contains("VersionMismatch"), "{message}");
        }
        assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
    }

    #[test]
    fn legacy_remint_advances_past_a_live_fence_before_pruning() {
        let net = net(4);
        let mut ledger = net.ledger.clone();
        assert!(ledger.everyday_key_owners.is_none());
        let activation = Some(101);
        begin_fastpay_pruning_block(&mut ledger, activation, 101, &[]);

        // Alice owns both the original legacy output and independent funding
        // for a second transfer with the same owner, nonce, index and spec.
        let remint = net.order(&net.alice.1, 7, 100, 110, 120);
        let original =
            crate::owned_transfer_output_objects(&net.alice.1, remint.nonce, &remint.outputs)
                .pop()
                .unwrap();
        let fenced_input = OwnedObjectRef {
            id: original.id.clone(),
            version: original.version,
        };
        ledger.owned_objects.push(original);
        let mut spend = net.order(&net.bob, 8, 100, 110, 120);
        spend.inputs = vec![fenced_input.clone()];
        spend.outputs[0].value = remint.outputs[0].value - spend.fee;
        spend.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&spend);
        let cert_a = net.certificate(&spend, 0..3);
        let cert_b = net.certificate(&remint, 0..3);
        let keys = net.committee.validator_public_keys();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &remint.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: net.committee.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };

        apply_owned_transfer_certificate_v3(&mut ledger, &cert_a, context, 101).unwrap();
        assert!(ledger.fastpay_input_fenced(&fenced_input));
        let outcome =
            apply_owned_transfer_certificate_v3(&mut ledger, &cert_b, context, 101).unwrap();
        assert_eq!(outcome.created[0].id, fenced_input.id);
        assert_eq!(outcome.created[0].version, fenced_input.version + 1);
        let effects = ledger.fastpay_version_fences.to_vec();
        prune_finalized_fastpay_records(&mut ledger, activation, 101, &effects);
        assert!(ledger.fastpay_input_fenced(&fenced_input));

        begin_fastpay_pruning_block(&mut ledger, activation, 102, &[]);
        assert!(ledger.fastpay_version_fences.is_empty());
        assert_eq!(
            ledger.owned_object(&fenced_input.id),
            Some(&outcome.created[0])
        );
        let before = ledger.clone();
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &cert_a, context, 102),
            Err(OwnedTransferError::VersionMismatch)
        );
        assert_eq!(ledger, before);
    }

    #[test]
    fn both_full_tables_release_capacity_for_successive_recoveries() {
        let net = net(4);
        let mut ledger = net.ledger.clone();
        // Seed historical occupancy at the real limits without signing 65,536 orders.
        let order = net.order(&net.bob, 0, 90, 91, 93);
        let mut history = net.ledger.clone();
        assert!(
            run(
                &mut history,
                &reveal_tx(&net.certificate(&order, 0..3)),
                92,
                pre()
            )
            .accepted
        );
        let mut reveal = history.fastpay_recovery_reveals.pop().unwrap();
        let cancel = decision_tx(&net.signed(&order, &net.alice.0), 93, Vec::new());
        assert!(run(&mut history, &cancel, 93, pre()).accepted);
        let mut fence = history.fastpay_version_fences.pop().unwrap();
        // A cancelled version can still have a live successor with the same ID.
        ledger.owned_objects[0].version = history.owned_objects[0].version;
        assert_eq!(ledger.owned_objects[0].version, 2);
        for index in 0..MAX_FASTPAY_VERSION_FENCES {
            fence.lock_id = format!("{index:096x}");
            if index > 0 {
                fence.inputs[0].id = format!("spent-{index}");
                fence.next_versions[0].id.clone_from(&fence.inputs[0].id);
            }
            ledger.fastpay_version_fences.push(fence.clone());
            if index < MAX_FASTPAY_RECOVERY_REVEALS {
                reveal.lock_id.clone_from(&fence.lock_id);
                ledger.fastpay_recovery_reveals.push(reveal.clone());
            }
        }
        assert_eq!(
            ensure_fastpay_new_lock_capacity(&ledger),
            Err(OwnedTransferError::ResourceLimitExceeded)
        );
        assert_eq!(
            ledger.fastpay_recovery_reveals.len(),
            MAX_FASTPAY_RECOVERY_REVEALS
        );

        for start in [100, 104, 108] {
            prune_finalized_fastpay_records(&mut ledger, Some(100), start, &[]);
            assert!(ledger.fastpay_version_fences.is_empty());
            assert!(ledger.fastpay_recovery_reveals.is_empty());
            assert_eq!(ensure_fastpay_new_lock_capacity(&ledger), Ok(()));
            let input = &ledger.owned_objects[0];
            let mut order = net.order(&net.alice.1, start, start, start + 1, start + 3);
            order.inputs = vec![OwnedObjectRef {
                id: input.id.clone(),
                version: input.version,
            }];
            order.outputs[0].value = input.value - 1;
            order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
            let reveal = reveal_tx(&net.certificate(&order, 0..3));
            assert!(run(&mut ledger, &reveal, start + 2, post()).accepted);
            prune_finalized_fastpay_records(&mut ledger, Some(100), start + 2, &[]);
            assert_eq!(ledger.fastpay_recovery_reveals.len(), 1);
            let decision = decision_tx(&net.signed(&order, &net.alice.0), start + 3, Vec::new());
            let receipt = run(&mut ledger, &decision, start + 3, post());
            assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
            prune_finalized_fastpay_records(&mut ledger, Some(100), start + 3, &[]);
            assert_eq!(ledger.fastpay_version_fences.len(), 1);
            assert!(ledger.fastpay_recovery_reveals.is_empty());
        }
        prune_finalized_fastpay_records(&mut ledger, Some(100), 112, &[]);
        assert!(ledger.fastpay_version_fences.is_empty());
        assert_eq!(ledger.owned_objects.len(), 1);
        assert_eq!(ledger.owned_objects[0].value, 97);
    }

    #[test]
    #[ignore = "local release timing"]
    fn wave_c_permanent_redemption() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let tx = reveal_tx(&net.certificate(&order, 0..3));
        let rules = post().with_fastpay_redemption_v1_activation_height(Some(121));
        let height = 1_000_000;
        let mut total = std::time::Duration::ZERO;
        for i in 0..=100 {
            let mut ledger = net.ledger.clone();
            begin_fastpay_pruning_block_with_redemption(&mut ledger, Some(120), height, &[], true);
            let start = std::time::Instant::now();
            let receipt = run(&mut ledger, &tx, height, rules);
            let elapsed = start.elapsed();
            assert_eq!(receipt.code, "fastpay_recovery_confirmed");
            assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
            assert_eq!(ledger.fastpay_version_fences.len(), 1);
            if i > 0 {
                total += elapsed;
            }
        }
        eprintln!("permanent_redemption n=100 total_ns={}", total.as_nanos());
    }

    #[test]
    fn permanent_redemption_switches_at_height_and_rejects_replays_even_after_pruning() {
        let net = net(4);
        let order = net.order(&net.bob, 1, 100, 110, 120);
        let cert = net.certificate(&order, 0..3);
        let tx = reveal_tx(&cert);
        let signed = net.signed(&order, &net.alice.0);
        for legacy in [pre(), post()] {
            let scheduled = legacy.with_fastpay_redemption_v1_activation_height(Some(121));
            for h in [110, 111, 119, 120] {
                let mut a = net.ledger.clone();
                let mut b = a.clone();
                let receipt = run(&mut a, &tx, h, legacy);
                assert_eq!(receipt.accepted, (111..120).contains(&h));
                assert_eq!(receipt, run(&mut b, &tx, h, scheduled));
                assert_eq!(
                    serde_json::to_vec(&a).unwrap(),
                    serde_json::to_vec(&b).unwrap()
                );
            }
            for h in [120, 121, 1_000_000] {
                let rules = legacy.with_fastpay_redemption_v1_activation_height(Some(h.min(121)));
                let mut ledger = net.ledger.clone();
                begin_fastpay_pruning_block_with_redemption(&mut ledger, Some(120), h, &[], true);
                let receipt = run(&mut ledger, &tx, h, rules);
                assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
                assert_eq!(net.owner_of_output(&ledger, &net.bob), 99);
                assert!(ledger.fastpay_recovery_reveals.is_empty());
                assert_eq!(ledger.fastpay_version_fences.len(), 1);
                assert_eq!(ledger.fastpay_version_fences[0].decided_at_height, h);
                refused(&mut ledger, &tx, h, rules);
                refused(&mut ledger, &decision_tx(&signed, h, vec![]), h, rules);
                prune_finalized_fastpay_records(&mut ledger, Some(120), h + 1, &[]);
                assert!(ledger.fastpay_version_fences.is_empty());
                assert_eq!(ledger.fastpay_mint_version, Some(2));
                refused(&mut ledger, &tx, h + 1, rules);
                let mut replacement = net.ledger.owned_objects[0].clone();
                replacement.version = fastpay_object_mint_version(&ledger, OBJECT).unwrap();
                ledger.owned_objects.push(replacement);
                assert!(refused(&mut ledger, &tx, h + 2, rules).contains("VersionMismatch"));
            }
        }
    }

    /// Redemption v1 leaves an old certificate payable, so a quorum that signs
    /// a second order for its input after the close voids one of the two. A
    /// validator's own vote record is what prevents that second quorum.
    #[test]
    fn a_second_certificate_after_the_close_voids_a_payable_first_one() {
        let net = net(4);
        let first = net.order(&net.bob, 1, 92, 94, 96);
        let second = net.order(&net.alice.1, 2, 100, 110, 120);
        assert_eq!(first.inputs, second.inputs);
        let first = reveal_tx(&net.certificate(&first, 0..3));
        let second = reveal_tx(&net.certificate(&second, 0..3));
        let rules = post().with_fastpay_redemption_v1_activation_height(Some(96));
        for height in [120, 1_000_000] {
            for (winner, loser) in [(&first, &second), (&second, &first)] {
                let mut ledger = net.ledger.clone();
                begin_fastpay_pruning_block_with_redemption(
                    &mut ledger,
                    Some(120),
                    height,
                    &[],
                    true,
                );
                let receipt = run(&mut ledger, winner, height, rules);
                assert_eq!(receipt.code, "fastpay_recovery_confirmed", "{receipt:?}");
                refused(&mut ledger, loser, height, rules);
                refused(&mut ledger, loser, height + 1_000, rules);
            }
        }
    }

    #[test]
    fn permanent_redemption_requires_authentic_quorum_and_never_extends_signing() {
        let net = net(4);
        let order = net.order(&net.bob, 2, 100, 110, 120);
        let cert = net.certificate(&order, 0..3);
        let mut ledger = net.ledger.clone();
        let rules = post().with_fastpay_redemption_v1_activation_height(Some(100));
        for votes in [0, 1, 2] {
            let mut partial = cert.clone();
            partial.votes.truncate(votes);
            refused(&mut ledger, &reveal_tx(&partial), 1000, rules);
        }
        let mut duplicate = cert.clone();
        duplicate.votes[2] = duplicate.votes[1].clone();
        refused(&mut ledger, &reveal_tx(&duplicate), 1000, rules);
        let mut forged = cert.clone();
        forged.owner_signature_hex = "00".repeat(forged.owner_signature_hex.len() / 2);
        refused(&mut ledger, &reveal_tx(&forged), 1000, rules);
        let mut tampered = cert.clone();
        tampered.order.recovery.recovery_closes_at_height += 1;
        refused(&mut ledger, &reveal_tx(&tampered), 1000, rules);
        let signed = net.signed(&order, &net.alice.0);
        assert_eq!(
            validate_owned_transfer_v3_admission(
                &ledger,
                &signed,
                &order.domain,
                7,
                &policy(),
                111,
            ),
            Err(OwnedTransferError::Expired)
        );
        let keys = net.committee.validator_public_keys();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &order.domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: net.committee.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        assert_eq!(
            apply_owned_transfer_certificate_v3(&mut ledger, &cert, context, 121),
            Err(OwnedTransferError::Expired)
        );
        assert_eq!(ledger, net.ledger);
        let tx = reveal_tx(&cert);
        refused(
            &mut ledger,
            &tx,
            1000,
            rules.with_fastpay_fee_v1_activation_height(Some(100)),
        );
        assert!(
            run(
                &mut ledger,
                &tx,
                1000,
                rules.with_fastpay_fee_v1_activation_height(Some(101))
            )
            .accepted
        );
    }

    #[test]
    fn permanent_redemption_excludes_old_cancel_evidence_and_allows_exclusive_cancellation() {
        let net = net(4);
        let order = net.order(&net.bob, 3, 100, 110, 120);
        let signed = net.signed(&order, &net.alice.0);
        let rules = post().with_fastpay_redemption_v1_activation_height(Some(120));
        let mut ledger = net.ledger.clone();
        let mut votes: Vec<_> = (0..3)
            .map(|i| net.attest(&net.committee, i, &order))
            .collect();
        refused(
            &mut ledger,
            &decision_tx(&signed, 120, votes.clone()),
            120,
            rules,
        );
        // Even after all historical admission and recovery horizons.
        refused(
            &mut ledger,
            &decision_tx(&signed, 100_000, vec![]),
            100_000,
            rules,
        );
        for (i, vote) in votes.iter_mut().enumerate() {
            vote.lock_id = fastpay_cancel_reservation_id(&order.recovery.lock_id);
            vote.signature_hex = sign(
                &net.keys[i].1,
                &vote.signing_bytes().unwrap(),
                postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
            );
            vote.lock_id.clone_from(&order.recovery.lock_id);
        }
        let tx = decision_tx(&signed, 100_000, votes);
        let mut rotated = ledger.clone();
        rotated
            .fastpay_recovery_committees
            .push(committee_from(&net.keys[..3], 8, 111, 200));
        refused(&mut rotated, &tx, 100_000, rules);
        let receipt = run(&mut ledger, &tx, 100_000, rules);
        assert_eq!(receipt.code, "fastpay_recovery_cancelled", "{receipt:?}");
        assert_eq!(object_version(&ledger), Some(2));
        refused(
            &mut ledger,
            &reveal_tx(&net.certificate(&order, 0..3)),
            100_001,
            rules,
        );
    }

    #[test]
    fn continuous_direct_effects_release_prior_fences_and_decided_reveals_before_execution() {
        let net = net(4);
        let mut ledger = net.ledger.clone();
        let keys = net.committee.validator_public_keys();
        let domain = net.committee.certificate_domain();
        let context = FastPayRecoveryVerificationContext {
            validator_public_keys: &keys,
            expected_domain: &domain,
            committee_epoch: 7,
            policy: &policy(),
            quorum: net.committee.quorum,
            strict_votes: false,
            profile_rules: postfiat_types::FastPayProfileRules::LEGACY,
        };
        let rules = post().with_fastpay_redemption_v1_activation_height(Some(94));
        let mut replay = ledger.clone();
        let mut previous = None;
        for height in 94..110 {
            // One real direct payment per height, plus a separate payment
            // revealed now and confirmed in the next busy block.
            let make_order = |nonce, start| {
                let mut order = net.order(&net.bob, nonce, start, start + 1, start + 3);
                order.inputs[0].id = format!("input-{nonce}");
                order.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order);
                order
            };
            let direct = make_order(2 * height, height);
            let delayed = make_order(2 * height + 1, height - 2);
            let cert = net.certificate(&direct, 0..3);
            let reveal = reveal_tx(&net.certificate(&delayed, 0..3));
            for state in [&mut ledger, &mut replay] {
                for order in [&direct, &delayed] {
                    let mut input = net.ledger.owned_objects[0].clone();
                    input.id.clone_from(&order.inputs[0].id);
                    state.owned_objects.push(input);
                }
                apply_owned_transfer_certificate_v3(state, &cert, context, height).unwrap();
                let effects = [state.fastpay_version_fences.last().unwrap().clone()];
                let mut legacy = state.clone();
                begin_fastpay_pruning_block(&mut legacy, Some(94), height, &effects);
                assert_eq!(legacy.fastpay_version_fences, state.fastpay_version_fences);
                begin_fastpay_pruning_block_with_redemption(
                    state,
                    Some(94),
                    height,
                    &effects,
                    true,
                );
                assert_eq!(state.fastpay_version_fences.as_slice(), &effects);
                if let Some(decision) = &previous {
                    assert_eq!(state.fastpay_recovery_reveals.len(), 1);
                    assert_eq!(
                        run(state, decision, height, rules).code,
                        "fastpay_recovery_confirmed"
                    );
                }
                assert!(run(state, &reveal, height, rules).accepted);
                prune_finalized_fastpay_records(state, Some(94), height, &effects);
                assert_eq!(
                    state.fastpay_version_fences.len(),
                    1 + usize::from(previous.is_some())
                );
                assert_eq!(state.fastpay_recovery_reveals.len(), 1);
                assert_eq!(
                    state.fastpay_recovery_reveals[0].lock_id,
                    delayed.recovery.lock_id
                );
            }
            previous = Some(decision_tx(
                &net.signed(&delayed, &net.alice.0),
                height + 1,
                vec![],
            ));
            let bytes = serde_json::to_vec(&ledger).unwrap();
            assert_eq!(bytes, serde_json::to_vec(&replay).unwrap());
            replay = serde_json::from_slice(&bytes).unwrap();
        }
    }
}
