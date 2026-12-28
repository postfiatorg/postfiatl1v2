    // Operator rule for a stuck private action record (`private-action-resolve`).

    /// A reserved record left `unknown` by a crash between dispatch and the
    /// certified send.
    fn stuck_private_action(
        fixture: &PrivateActionFixture,
        amount: u64,
        tag: u8,
    ) -> (PrivateActionSubmitRequest, PrivateActionRecord) {
        let request = private_submit_request(fixture, &private_ingress_action_json(fixture, amount, tag));
        private_action_submit(&fixture.data_dir, &request).expect("reserve");
        let mut store = PrivateActionAdmissionStore::open(&fixture.data_dir).unwrap();
        let mut record = store.get(&request.intent_id).unwrap().clone();
        record.state = PrivateActionState::Unknown;
        record.dispatch_count = 1;
        store.write(record.clone()).unwrap();
        (request, record)
    }

    #[test]
    fn private_action_resolve_settles_from_the_chain_or_changes_nothing() {
        let fixture = private_action_fixture("postfiat-private-action-resolve-settle");
        let (landed, landed_record) = stuck_private_action(&fixture, 3, 71);
        let (lost, _) = stuck_private_action(&fixture, 4, 72);
        apply_reserved_batch(&fixture.data_dir, &landed_record);

        let settled = private_action_resolve(&fixture.data_dir, &landed.intent_id, None, 1_000)
            .expect("settle");
        assert_eq!(settled.action, "settled");
        assert_eq!(settled.record.state, PrivateActionState::Accepted);
        assert!(settled.record.outcome.as_ref().unwrap().inclusion.is_some());

        // Absent from the chain: the record is printed and nothing changes.
        let before = PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .history(&lost.intent_id)
            .unwrap();
        let unchanged = private_action_resolve(&fixture.data_dir, &lost.intent_id, None, 1_000)
            .expect("no-op");
        assert_eq!(unchanged.action, "unchanged");
        assert_eq!(unchanged.record.state, PrivateActionState::Unknown);
        assert_eq!(unchanged.history, before);

        assert_refused(
            private_action_resolve(&fixture.data_dir, &"ab".repeat(48), None, 1_000).unwrap_err(),
            "private_action_unknown_intent",
        );
        fs::remove_dir_all(fixture.data_dir).ok();
    }

    #[test]
    fn private_action_abandon_is_refused_on_chain_in_flight_or_final() {
        let fixture = private_action_fixture("postfiat-private-action-resolve-refuse");
        let (landed, landed_record) = stuck_private_action(&fixture, 3, 73);
        apply_reserved_batch(&fixture.data_dir, &landed_record);
        assert_refused(
            private_action_resolve(&fixture.data_dir, &landed.intent_id, Some("lost"), 1_000)
                .unwrap_err(),
            "private_action_on_chain",
        );
        let store = PrivateActionAdmissionStore::open(&fixture.data_dir).unwrap();
        assert_eq!(
            store.get(&landed.intent_id).unwrap().state,
            PrivateActionState::Unknown
        );
        drop(store);

        let (dispatched, mut record) = stuck_private_action(&fixture, 4, 74);
        record.state = PrivateActionState::Dispatched;
        PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .write(record)
            .unwrap();
        assert_refused(
            private_action_resolve(&fixture.data_dir, &dispatched.intent_id, Some("lost"), 1_000)
                .unwrap_err(),
            "private_action_round_in_flight",
        );
        let (blank, _) = stuck_private_action(&fixture, 5, 75);
        assert_refused(
            private_action_resolve(&fixture.data_dir, &blank.intent_id, Some("  "), 1_000)
                .unwrap_err(),
            "private_action_request_invalid",
        );
        private_action_resolve(&fixture.data_dir, &blank.intent_id, Some("lost"), 1_000)
            .expect("abandon");
        assert_refused(
            private_action_resolve(&fixture.data_dir, &blank.intent_id, Some("again"), 1_001)
                .unwrap_err(),
            "private_action_final",
        );
        fs::remove_dir_all(fixture.data_dir).ok();
    }

    #[test]
    fn private_action_abandon_then_resubmit_keeps_the_audit_trail() {
        let fixture = private_action_fixture("postfiat-private-action-resolve-resubmit");
        let (request, record) = stuck_private_action(&fixture, 6, 76);
        let abandoned = private_action_resolve(
            &fixture.data_dir,
            &request.intent_id,
            Some("lost after a crash before the certified send"),
            1_700_000_000,
        )
        .expect("abandon");
        assert_eq!(abandoned.action, "abandoned");
        assert_eq!(abandoned.record.state, PrivateActionState::Abandoned);
        let outcome = abandoned.record.outcome.as_ref().unwrap();
        assert_eq!(outcome.code, "private_action_abandoned");
        assert_eq!(outcome.state_effects, "none");
        assert!(outcome.message.contains("1700000000"), "{}", outcome.message);
        assert!(outcome.message.contains("lost after a crash"), "{}", outcome.message);

        // The round service never dispatches an abandoned record.
        let steps = private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("an abandoned record is never dispatched")
        })
        .expect("idle step");
        assert!(steps.is_empty());
        let receipt = private_action_receipt(&fixture.data_dir, &request.intent_id).unwrap();
        assert_eq!(receipt.state, "abandoned");
        let contract = receipt.contract_receipt.unwrap();
        assert_eq!(contract.state, postfiat_types::PrivateAdmissionState::Abandoned);
        assert_eq!(contract.code.as_deref(), Some("private_action_abandoned"));
        assert_eq!((contract.accepted, contract.fee), (None, None));
        let reason = contract.abandon_reason.expect("abandon reason");
        assert!(reason.contains("1700000000") && reason.contains("lost after a crash"), "{reason}");

        // The wallet resubmits the same bytes: a fresh `queued` record supersedes
        // the abandoned one under the same intent, action hash and batch id.
        let resubmitted = private_action_submit(&fixture.data_dir, &request).expect("resubmit");
        assert!(!resubmitted.existing);
        assert_eq!(resubmitted.record.state, PrivateActionState::Queued);
        assert_eq!(resubmitted.record.dispatch_count, 0);
        assert_eq!(resubmitted.record.outcome, None);
        assert_eq!(resubmitted.record.batch_id, record.batch_id);
        assert_eq!(resubmitted.record.batch_json, record.batch_json);
        let again = private_action_submit(&fixture.data_dir, &request).expect("duplicate");
        assert!(again.existing);
        assert_eq!(again.record, resubmitted.record);

        let store = PrivateActionAdmissionStore::open(&fixture.data_dir).unwrap();
        assert_eq!(
            store.intent_for_action_hash(&record.action_hash),
            Some(request.intent_id.as_str())
        );
        assert_eq!(
            store.intent_for_batch_id(&record.batch_id),
            Some(request.intent_id.as_str())
        );
        let states = store
            .history(&request.intent_id)
            .unwrap()
            .into_iter()
            .map(|record| record.state)
            .collect::<Vec<_>>();
        assert_eq!(
            states,
            vec![
                PrivateActionState::Queued,
                PrivateActionState::Unknown,
                PrivateActionState::Abandoned,
                PrivateActionState::Queued,
            ]
        );
        drop(store);

        // The superseding record follows the chain like any other.
        let current = PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .get(&request.intent_id)
            .unwrap()
            .clone();
        apply_reserved_batch(&fixture.data_dir, &current);
        let settled = private_action_resolve(&fixture.data_dir, &request.intent_id, None, 1_700_000_100)
            .expect("settle superseding record");
        assert_eq!(settled.record.state, PrivateActionState::Accepted);
        assert_eq!(settled.history.len(), 5);
        fs::remove_dir_all(fixture.data_dir).ok();
    }

    #[test]
    fn private_pool_receipts_list_an_abandoned_record_as_itself() {
        let fixture = pricing_read_fixture(700, |_, _| {});
        let swap = serde_json::json!({ "kind": "shielded_swap_v1", "swap_json": "{}" });
        let mut record = receipt_test_record("abandoned", None, None, 690, "session-a", swap);
        record.state = PrivateActionState::Abandoned;
        record.outcome = Some(PrivateActionOutcome {
            accepted: false,
            code: "private_action_abandoned".to_string(),
            message: "abandoned by the operator at unix 1700000000: lost".to_string(),
            fee_charged: 0,
            state_effects: "none".to_string(),
            inclusion: None,
        });
        PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .write(record.clone())
            .unwrap();
        let token = private_pool_snapshot_for(&fixture.data_dir).snapshot_token;
        let report = private_pool_receipts(PrivatePoolReceiptsOptions {
            data_dir: fixture.data_dir.clone(),
            snapshot_token: token,
            cursor: None,
            limit: None,
            address: None,
            session_scope: None,
        })
        .expect("receipts");
        let rows = report.items.expect("rows");
        let row = rows
            .iter()
            .find(|row| row.intent_id == record.intent_id)
            .expect("abandoned row");
        assert_eq!(row.state, "abandoned");
        assert_eq!(row.code, "private_action_abandoned");
        assert_eq!((row.fee_charged, row.inclusion_height), (0, None));
        assert_eq!(
            row.abandon_reason.as_deref(),
            Some("abandoned by the operator at unix 1700000000: lost")
        );
        // Every other row keeps its bytes: the field is omitted when absent.
        let mut accepted = row.clone();
        accepted.abandon_reason = None;
        assert!(!serde_json::to_string(&accepted).unwrap().contains("abandon_reason"));
        let receipt = private_action_receipt(&fixture.data_dir, &record.intent_id).unwrap();
        assert_eq!(
            receipt.contract_receipt.unwrap().state,
            postfiat_types::PrivateAdmissionState::Abandoned
        );
        fs::remove_dir_all(&fixture.data_dir).ok();
    }

    #[test]
    fn unknown_non_pq_private_action_releases_when_payer_sequence_passes() {
        let fixture = private_action_fixture("postfiat-private-action-unknown-seq-release");
        let (stuck, _) = stuck_private_action(&fixture, 4, 81);
        let (other, other_record) = stuck_private_action(&fixture, 5, 82);

        // Before sequence advancement or 64-block expiry, both stay Unknown.
        assert!(private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("unknown records must never be redispatched")
        })
        .unwrap()
        .is_empty());

        // Applying `other` consumes the shared payer sequence on chain.
        apply_reserved_batch(&fixture.data_dir, &other_record);
        let steps = private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("unknown records must never be redispatched")
        })
        .unwrap();
        let other_step = steps
            .iter()
            .find(|s| s.intent_id == other.intent_id)
            .expect("included batch settles");
        assert_eq!(other_step.to, PrivateActionState::Accepted);
        let stuck_step = steps
            .iter()
            .find(|s| s.intent_id == stuck.intent_id)
            .expect("unincluded action with consumed sequence releases");
        assert_eq!(stuck_step.to, PrivateActionState::Abandoned);
        assert_eq!(stuck_step.code, "private_action_sequence_consumed");

        // The payer's next action at the advanced sequence is immediately admissible.
        let next = private_submit_request(&fixture, &private_ingress_action_json(&fixture, 2, 83));
        let submitted = private_action_submit(&fixture.data_dir, &next).expect("next action");
        assert_eq!(submitted.record.state, PrivateActionState::Queued);
        fs::remove_dir_all(&fixture.data_dir).ok();
    }

    #[test]
    fn unknown_relayed_private_action_expires_at_64_blocks_and_unblocks_payer() {
        let fixture = pricing_read_fixture(700, |_, _| {});
        let payer = "pf1111111111111111111111111111111111111111";
        let relayer_seq = 1u64;
        let egress = ShieldedAction::AssetOrchardPrivateEgressV1(
            postfiat_types::AssetOrchardPrivateEgressActionPayload {
                relayer: Some(postfiat_types::OrchardRelayerFeeV1 {
                    fee_payer: payer.to_string(),
                    sequence: relayer_seq,
                    relayer_fee_pft: 85_000,
                    algorithm_id: "ML-DSA-65".to_string(),
                    public_key_hex: "aa".to_string(),
                    signature_hex: "bb".to_string(),
                }),
                association: None,
                version: 1,
                schema: "postfiat.asset_orchard.private_egress.v1".to_string(),
                pool_id: PRIVATE_ACTION_POOL_ID.to_string(),
                to: payer.to_string(),
                asset_id: fixture.base_asset_id.clone(),
                amount: 10,
                fee: 0,
                policy_id: "default".to_string(),
                disclosure_hash: "00".repeat(48),
                proof_system_id: "halo2".to_string(),
                circuit_id: "asset_orchard.private_egress.v1".to_string(),
                pool_domain: "domain".to_string(),
                anchor: "00".repeat(32),
                nullifier: "11".repeat(32),
                randomized_verification_key: "22".repeat(32),
                asset_tag_lo: 1,
                asset_tag_hi: 2,
                exit_binding_hash: "33".repeat(48),
                proof: "44".to_string(),
                spend_authorization_signature: "55".repeat(64),
            },
        );
        let mut record = receipt_test_record(
            "relayed-stuck",
            None,
            None,
            700 - 63,
            "native:test-install",
            serde_json::to_value(&egress).unwrap(),
        );
        record.state = PrivateActionState::Unknown;
        record.dispatch_count = 1;
        PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .write(record.clone())
            .unwrap();

        // At 63 blocks elapsed, the Unknown reservation stays active and blocks the payer.
        assert_refused(
            check_pending_relayer(&fixture.data_dir, payer, relayer_seq).unwrap_err(),
            "bad_sequence",
        );
        assert!(private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("must not redispatch Unknown")
        })
        .unwrap()
        .is_empty());
        assert_refused(
            check_pending_relayer(&fixture.data_dir, payer, relayer_seq).unwrap_err(),
            "bad_sequence",
        );

        // At exactly 64 blocks past received_height, the reservation releases and unblocks the payer.
        record.received_height = 700 - 64;
        PrivateActionAdmissionStore::open(&fixture.data_dir)
            .unwrap()
            .write(record.clone())
            .unwrap();
        let steps = private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("expired Unknown must release without dispatch")
        })
        .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].intent_id, record.intent_id);
        assert_eq!(steps[0].to, PrivateActionState::Abandoned);
        assert_eq!(steps[0].code, "private_action_queue_expired");
        check_pending_relayer(&fixture.data_dir, payer, relayer_seq)
            .expect("released Unknown action no longer blocks payer");
        fs::remove_dir_all(&fixture.data_dir).ok();
    }

    #[test]
    fn unknown_non_pq_inclusion_wins_over_64_block_expiry() {
        let fixture = private_action_fixture("postfiat-private-action-unknown-inclusion-wins");
        let (landed, landed_record) = stuck_private_action(&fixture, 3, 84);
        apply_reserved_batch(&fixture.data_dir, &landed_record);
        let faucet = read_transfer_key_file(&fixture.data_dir, None).unwrap();
        let batch_file = fixture.data_dir.join("advance.batch.json");
        for _ in 0..64 {
            create_transfer_batch(BatchTransferOptions {
                data_dir: fixture.data_dir.clone(),
                key_file: None,
                to: faucet.address.clone(),
                amount: 1,
                batch_file: batch_file.clone(),
            })
            .unwrap();
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: fixture.data_dir.clone(),
                batch_file: batch_file.clone(),
                certificate_file: None,
            })
            .unwrap();
            assert!(receipts.iter().all(|r| r.accepted), "{receipts:?}");
        }
        let disk = NodeStore::new(&fixture.data_dir);
        let tip = read_chain_tip_or_reconstruct_for_genesis(&disk, &fixture.genesis).unwrap();
        assert!(
            tip.height.saturating_sub(landed_record.received_height) >= 64,
            "tip {} did not reach 64 blocks past received_height {}",
            tip.height,
            landed_record.received_height
        );

        let steps = private_action_service_step(&fixture.data_dir, |_| Ok(true), |_, _| {
            panic!("included batch settles without dispatch")
        })
        .unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].intent_id, landed.intent_id);
        assert_eq!(steps[0].to, PrivateActionState::Accepted);
        fs::remove_dir_all(&fixture.data_dir).ok();
    }
