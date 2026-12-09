    // `orchard_deposit_binding_v1`: a signed funding transfer or ingress burn
    // names the one shielded output it pays for, so an observer cannot re-pair
    // it with their own note. Both tests run on a legacy genesis (no height
    // set) and activate the rule through governance.

    const ORCHARD_DEPOSIT_BINDING_TEST_HEIGHT: u64 = 500;

    fn orchard_deposit_binding_legacy_genesis() -> Genesis {
        let genesis = Genesis::try_new_with_validator_count("postfiat-local", 1).expect("genesis");
        assert_eq!(genesis.orchard_deposit_binding_v1_activation_height, None);
        assert_eq!(genesis.root_account_hash, None);
        genesis
    }

    fn orchard_deposit_binding_governance() -> GovernanceState {
        let mut governance = GovernanceState::new(1);
        governance.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
            ORCHARD_DEPOSIT_BINDING_TEST_HEIGHT as u32,
        ));
        governance
    }

    /// Executes one shielded action against copies of the given state.
    fn execute_orchard_deposit_binding_case(
        genesis: &Genesis,
        ledger: &LedgerState,
        shielded: &ShieldedState,
        action: ShieldedAction,
        block_height: u64,
        governance: &GovernanceState,
    ) -> Receipt {
        let batch = build_shielded_action_batch(genesis, vec![action]).expect("build batch");
        let receipts = execute_shielded_batch(
            genesis,
            &mut ledger.clone(),
            &mut shielded.clone(),
            &batch,
            block_height,
            asset_execution_compatibility_for_genesis_and_governance(genesis, governance),
            false,
            None,
            governance,
            false,
        );
        assert_eq!(receipts.len(), 1, "{receipts:?}");
        receipts.into_iter().next().expect("receipt")
    }

    fn assert_orchard_deposit_binding_outcome(label: &str, receipt: &Receipt, refusal: Option<&str>) {
        match refusal {
            None => assert!(receipt.accepted, "{label}: {receipt:?}"),
            Some(code) => {
                assert!(!receipt.accepted, "{label}: {receipt:?}");
                assert!(
                    receipt.code == code || receipt.message.contains(code),
                    "{label}: expected `{code}`, got {receipt:?}"
                );
            }
        }
    }

    #[test]
    fn orchard_deposit_binding_v1_rejects_front_run_native_deposit_and_keeps_legacy_replay() {
        let data_dir = unique_test_dir("postfiat-orchard-deposit-binding-native");
        let genesis = orchard_deposit_binding_legacy_genesis();
        lifecycle_queries::init_with_genesis(
            data_dir.clone(),
            "validator-0".to_string(),
            genesis.clone(),
        )
        .expect("init legacy node");
        let store = NodeStore::new(&data_dir);
        let ledger = store.read_ledger().expect("ledger");
        let shielded = store.read_shielded().expect("shielded");

        let victim_address =
            orchard_default_address_from_spending_key([21u8; 32]).expect("victim address");
        let attacker_address =
            orchard_default_address_from_spending_key([22u8; 32]).expect("attacker address");
        let domain = orchard_authorizing_domain(&genesis, ORCHARD_DEFAULT_POOL_ID).expect("domain");

        // The victim's deposit as their wallet builds it under the store's rules.
        let victim_deposit = |name: &str| -> OrchardDepositActionFile {
            let deposit_file = data_dir.join(name);
            create_orchard_deposit_action(OrchardDepositActionOptions {
                data_dir: data_dir.clone(),
                key_file: None,
                recipient_address_raw_hex: Some(victim_address.clone()),
                recipient_key_file: None,
                recipient_view_key_file: None,
                memo_hex: None,
                amount: 25,
                fee: 0,
                policy_id: None,
                disclosure_hash: None,
                deposit_file: deposit_file.clone(),
                overwrite: false,
            })
            .expect("create victim deposit");
            read_orchard_deposit_action_file(&deposit_file).expect("read victim deposit")
        };
        let payload = |file: &OrchardDepositActionFile, action: &OrchardShieldedAction| {
            ShieldedAction::OrchardDepositV1(OrchardDepositActionPayload {
                action_json: serde_json::to_string(action).expect("action json"),
                funding_transfer: file.funding_transfer.clone(),
                amount: file.amount,
                fee: file.fee,
                policy_id: file.policy_id.clone(),
                disclosure_hash: file.disclosure_hash.clone(),
            })
        };
        // The attacker keeps the victim's signed funding transfer and every public
        // payload value, and swaps in an Orchard output that pays their own note.
        let front_run = |file: &OrchardDepositActionFile| {
            let action = orchard_build_output_action_with_external_binding(
                &domain,
                ORCHARD_DEFAULT_POOL_ID,
                0,
                file.action.anchor.clone(),
                &attacker_address,
                file.amount,
                [0u8; ORCHARD_MEMO_BYTES],
                Some(&file.external_binding_hash),
            )
            .expect("build attacker action");
            assert_ne!(action.output_commitments, file.action.output_commitments);
            payload(file, &action)
        };

        let unset = GovernanceState::new(1);
        let governed = orchard_deposit_binding_governance();
        let active = ORCHARD_DEPOSIT_BINDING_TEST_HEIGHT;

        let legacy = victim_deposit("legacy-deposit.json");
        assert_eq!(legacy.funding_transfer.unsigned.orchard_deposit_binding, None);
        let legacy_front_run = front_run(&legacy);

        store.write_governance(&governed).expect("write governance");
        let bound = victim_deposit("bound-deposit.json");
        assert_eq!(
            bound.funding_transfer.unsigned.orchard_deposit_binding,
            Some(
                orchard_deposit_funding_binding_for_action(&domain, &bound.action)
                    .expect("funding binding")
            )
        );
        let bound_front_run = front_run(&bound);

        for (label, action, governance, height, refusal) in [
            // Legacy replay: no height is set, so historical deposits apply as before.
            ("legacy deposit, unset", payload(&legacy, &legacy.action), &unset, 3, None),
            ("legacy front-run, unset", legacy_front_run.clone(), &unset, 3, None),
            ("legacy deposit, scheduled", payload(&legacy, &legacy.action), &governed, active - 1, None),
            // Activated: an unbound funding transfer no longer funds any action.
            (
                "legacy deposit, active",
                payload(&legacy, &legacy.action),
                &governed,
                active,
                Some("orchard_deposit_binding_missing"),
            ),
            (
                "legacy front-run, active",
                legacy_front_run,
                &governed,
                active,
                Some("orchard_deposit_binding_missing"),
            ),
            // Activated: the bound transfer funds only the action it signed.
            ("bound deposit, scheduled", payload(&bound, &bound.action), &governed, active - 1, None),
            ("bound deposit, active", payload(&bound, &bound.action), &governed, active, None),
            (
                "bound front-run, scheduled",
                bound_front_run.clone(),
                &governed,
                active - 1,
                Some("orchard_deposit_binding_mismatch"),
            ),
            (
                "bound front-run, active",
                bound_front_run,
                &governed,
                active,
                Some("orchard_deposit_binding_mismatch"),
            ),
            // The new signed field is refused while no height is set.
            (
                "bound deposit, unset",
                payload(&bound, &bound.action),
                &unset,
                3,
                Some("orchard_deposit_binding_not_active"),
            ),
        ] {
            let receipt = execute_orchard_deposit_binding_case(
                &genesis, &ledger, &shielded, action, height, governance,
            );
            assert_orchard_deposit_binding_outcome(label, &receipt, refusal);
        }

        fs::remove_dir_all(data_dir).expect("cleanup native deposit binding test");
    }

    #[test]
    fn orchard_deposit_binding_v1_rejects_front_run_asset_ingress_burn_and_keeps_legacy_replay() {
        let (data_dir, genesis, holder_key_file, _holder_key, asset_id, _asset_b) =
            setup_two_asset_ingress_fixture_on_genesis(
                "postfiat-orchard-deposit-binding-asset",
                Some(orchard_deposit_binding_legacy_genesis()),
            );
        let store = NodeStore::new(&data_dir);
        let ledger = store.read_ledger().expect("ledger");
        let shielded = store.read_shielded().expect("shielded");

        // Each seed opens a different note; the holder's burn is the same spend.
        let ingress = |name: &str, seed: u8| -> AssetOrchardIngressV2ActionPayload {
            let ingress_file = data_dir.join(format!("{name}-ingress.json"));
            create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
                data_dir: data_dir.clone(),
                key_file: holder_key_file.clone(),
                asset_id: asset_id.clone(),
                amount: 10,
                fee: 0,
                note_seed_hex: Some(bytes_to_hex(&[seed; 32])),
                encrypted_output_hex: None,
                ingress_file: ingress_file.clone(),
                note_file: data_dir.join(format!("{name}-note.json")),
                overwrite: false,
            })
            .expect("create ingress");
            read_json_file::<AssetOrchardIngressFile>(&ingress_file, "ingress")
                .expect("read ingress")
                .payload
        };
        let signed_delivery = |payload: &AssetOrchardIngressV2ActionPayload| match &payload
            .burn_transaction
            .unsigned
            .operation
        {
            AssetTransactionOperation::AssetBurn(burn) => burn.orchard_delivery.clone(),
            other => panic!("expected AssetBurn, got {other:?}"),
        };
        // The attacker keeps the victim's signed burn and swaps in their own note.
        let front_run = |victim: &AssetOrchardIngressV2ActionPayload,
                         attacker: &AssetOrchardIngressV2ActionPayload| {
            assert_ne!(attacker.output_commitment, victim.output_commitment);
            AssetOrchardIngressV2ActionPayload {
                burn_transaction: victim.burn_transaction.clone(),
                ..attacker.clone()
            }
        };

        let unset = GovernanceState::new(1);
        let governed = orchard_deposit_binding_governance();
        let active = ORCHARD_DEPOSIT_BINDING_TEST_HEIGHT;

        let legacy = ingress("legacy-victim", 0xb1);
        assert_eq!(signed_delivery(&legacy), None);
        let legacy_front_run = front_run(&legacy, &ingress("legacy-attacker", 0xb2));

        store.write_governance(&governed).expect("write governance");
        let bound = ingress("bound-victim", 0xb3);
        assert!(signed_delivery(&bound).is_some());
        let bound_front_run = front_run(&bound, &ingress("bound-attacker", 0xb4));

        for (label, payload, governance, height, refusal) in [
            // Legacy replay: no height is set, so a plain AssetBurn funds an ingress.
            ("legacy ingress, unset", &legacy, &unset, 3, None),
            ("legacy front-run, unset", &legacy_front_run, &unset, 3, None),
            ("legacy ingress, scheduled", &legacy, &governed, active - 1, None),
            // Activated: a burn with no signed delivery no longer funds any note.
            ("legacy ingress, active", &legacy, &governed, active, Some("orchard_delivery_mismatch")),
            (
                "legacy front-run, active",
                &legacy_front_run,
                &governed,
                active,
                Some("orchard_delivery_mismatch"),
            ),
            // Activated: the burn funds only the note whose delivery it signed.
            ("bound ingress, scheduled", &bound, &governed, active - 1, None),
            ("bound ingress, active", &bound, &governed, active, None),
            (
                "bound front-run, scheduled",
                &bound_front_run,
                &governed,
                active - 1,
                Some("orchard_delivery_mismatch"),
            ),
            (
                "bound front-run, active",
                &bound_front_run,
                &governed,
                active,
                Some("orchard_delivery_mismatch"),
            ),
            // The signed delivery is refused while no height is set.
            ("bound ingress, unset", &bound, &unset, 3, Some("orchard_delivery_mismatch")),
        ] {
            let receipt = execute_orchard_deposit_binding_case(
                &genesis,
                &ledger,
                &shielded,
                ShieldedAction::AssetOrchardIngressV2(payload.clone()),
                height,
                governance,
            );
            assert_orchard_deposit_binding_outcome(label, &receipt, refusal);
        }

        fs::remove_dir_all(data_dir).expect("cleanup asset ingress binding test");
    }
