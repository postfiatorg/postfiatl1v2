    fn setup_two_asset_ingress_fixture(
        prefix: &str,
    ) -> (
        PathBuf,
        Genesis,
        PathBuf,
        DevKeyFile,
        String,
        String,
    ) {
        let data_dir = unique_test_dir(prefix);
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-local".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");

        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let faucet_key = read_transfer_key_file(&data_dir, None).expect("faucet key");
        let holder_key_file = data_dir.join("asset-holder.key.json");
        let holder_key = write_test_master_key(&holder_key_file, [73u8; 32]);

        let ledger = store.read_ledger().expect("ledger");
        let funding = build_signed_transfer_for_key(
            &genesis,
            &ledger,
            &faucet_key,
            holder_key.address.clone(),
            ACCOUNT_RESERVE + 5_000,
            1,
        )
        .expect("fund holder transfer");
        let funding_batch = build_transaction_batch(&mempool_batch_domain(&genesis), vec![funding])
            .expect("funding batch")
            .batch;
        let funding_batch_file = data_dir.join("fund-holder-batch.json");
        write_batch_file(&funding_batch_file, &funding_batch).expect("write funding batch");
        let funding_receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: funding_batch_file,
            certificate_file: None,
        })
        .expect("apply funding batch");
        assert!(funding_receipts[0].accepted, "{funding_receipts:?}");

        let ledger = store.read_ledger().expect("funded ledger");
        let create_a = signed_asset_transaction_for_test(
            &genesis,
            &ledger,
            &faucet_key.address,
            &faucet_key.public_key_hex,
            &faucet_key.private_key_hex,
            ASSET_CREATE_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: faucet_key.address.clone(),
                code: "A671".to_string(),
                version: 1,
                precision: 6,
                display_name: "Ingress Binding Asset A".to_string(),
                max_supply: Some(1_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        let mut dry = ledger.clone();
        assert!(execute_asset_transaction(&genesis, &mut dry, &create_a, 1).accepted);
        let asset_a = dry.asset_definitions[0].asset_id.clone();

        let create_b = signed_asset_transaction_for_test(
            &genesis,
            &dry,
            &faucet_key.address,
            &faucet_key.public_key_hex,
            &faucet_key.private_key_hex,
            ASSET_CREATE_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: faucet_key.address.clone(),
                code: "A672".to_string(),
                version: 1,
                precision: 6,
                display_name: "Ingress Binding Asset B".to_string(),
                max_supply: Some(1_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut dry, &create_b, 1).accepted);
        let asset_b = dry.asset_definitions[1].asset_id.clone();

        let trust_a = signed_asset_transaction_for_test(
            &genesis,
            &dry,
            &holder_key.address,
            &holder_key.public_key_hex,
            &holder_key.private_key_hex,
            TRUST_SET_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::TrustSet(TrustSetOperation {
                account: holder_key.address.clone(),
                issuer: faucet_key.address.clone(),
                asset_id: asset_a.clone(),
                limit: 100_000,
                authorized: false,
                frozen: false,
                reserve_paid: postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut dry, &trust_a, 1).accepted);

        let trust_b = signed_asset_transaction_for_test(
            &genesis,
            &dry,
            &holder_key.address,
            &holder_key.public_key_hex,
            &holder_key.private_key_hex,
            TRUST_SET_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::TrustSet(TrustSetOperation {
                account: holder_key.address.clone(),
                issuer: faucet_key.address.clone(),
                asset_id: asset_b.clone(),
                limit: 100_000,
                authorized: false,
                frozen: false,
                reserve_paid: postfiat_execution::TRUSTLINE_STATE_EXPANSION_FEE,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut dry, &trust_b, 1).accepted);

        let issue_a = signed_asset_transaction_for_test(
            &genesis,
            &dry,
            &faucet_key.address,
            &faucet_key.public_key_hex,
            &faucet_key.private_key_hex,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            4,
            AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
                from: faucet_key.address.clone(),
                to: holder_key.address.clone(),
                issuer: faucet_key.address.clone(),
                asset_id: asset_a.clone(),
                amount: 10_000,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut dry, &issue_a, 1).accepted);

        let issue_b = signed_asset_transaction_for_test(
            &genesis,
            &dry,
            &faucet_key.address,
            &faucet_key.public_key_hex,
            &faucet_key.private_key_hex,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            5,
            AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
                from: faucet_key.address.clone(),
                to: holder_key.address.clone(),
                issuer: faucet_key.address.clone(),
                asset_id: asset_b.clone(),
                amount: 10_000,
            }),
        );

        let setup_batch = postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
            &mempool_batch_domain(&genesis),
            Vec::new(),
            Vec::new(),
            vec![create_a, create_b, trust_a, trust_b, issue_a, issue_b],
        )
        .expect("asset setup batch")
        .batch;
        let setup_batch_file = data_dir.join("asset-setup-batch.json");
        write_batch_file(&setup_batch_file, &setup_batch).expect("write asset setup batch");
        let setup_receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: setup_batch_file,
            certificate_file: None,
        })
        .expect("apply asset setup batch");
        assert!(
            setup_receipts.iter().all(|receipt| receipt.accepted),
            "{setup_receipts:?}"
        );

        (data_dir, genesis, holder_key_file, holder_key, asset_a, asset_b)
    }

    fn execute_single_ingress_v2(
        genesis: &Genesis,
        ledger: &LedgerState,
        shielded: &ShieldedState,
        payload: &AssetOrchardIngressV2ActionPayload,
        block_height: u64,
        governance: &GovernanceState,
    ) -> (Receipt, LedgerState, ShieldedState) {
        let batch = build_shielded_action_batch(
            genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(payload.clone())],
        )
        .expect("build ingress v2 batch");
        let compatibility =
            asset_execution_compatibility_for_genesis_and_governance(genesis, governance);
        let mut next_ledger = ledger.clone();
        let mut next_shielded = shielded.clone();
        let receipts = execute_shielded_batch(
            genesis,
            &mut next_ledger,
            &mut next_shielded,
            &batch,
            block_height,
            compatibility,
            false,
            None,
            governance,
            false,
        );
        assert_eq!(receipts.len(), 1);
        (receipts.into_iter().next().expect("receipt"), next_ledger, next_shielded)
    }

    #[test]
    fn asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before() {
        let (data_dir, genesis, holder_key_file, holder_key, asset_a, asset_b) =
            setup_two_asset_ingress_fixture("postfiat-orchard-ingress-binding");
        let store = NodeStore::new(&data_dir);
        let ledger = store.read_ledger().expect("ledger");
        let shielded = store.read_shielded().expect("shielded");

        let ingress_file = data_dir.join("honest-ingress.json");
        let note_file = data_dir.join("honest-note.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file,
            asset_id: asset_a.clone(),
            amount: 10,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[81u8; 32]),
            encrypted_output_hex: None,
            ingress_file: ingress_file.clone(),
            note_file: note_file.clone(),
            overwrite: false,
        })
        .expect("create honest ingress v2");
        let honest_file: AssetOrchardIngressFile =
            read_json_file(&ingress_file, "honest ingress").expect("read honest ingress");
        let honest = honest_file.payload;
        assert!(
            honest.commitment_opening.is_some(),
            "honest builder must attach commitment_opening"
        );

        let genesis_hash_32 =
            asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).expect("genesis hash 32");

        // Variant 1: commitment opens to a larger amount (1,500) than the 10-atom burn.
        let inflated_note = build_asset_orchard_wallet_note(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
            &asset_a,
            1_500,
            &bytes_to_hex(&[82u8; 32]),
        )
        .expect("build inflated note");
        let inflated_ciphertext = bytes_to_hex(
            &encrypt_asset_orchard_wallet_note(
                &genesis.chain_id,
                genesis_hash_32,
                genesis.protocol_version,
                &inflated_note,
            )
            .expect("encrypt inflated note")
            .to_bytes()
            .expect("inflated ciphertext bytes"),
        );
        let mut wrong_amount = honest.clone();
        wrong_amount.output_commitment = inflated_note.output_commitment.as_hex().to_string();
        wrong_amount.encrypted_output = inflated_ciphertext;
        wrong_amount.commitment_opening = Some(AssetOrchardIngressCommitmentOpening {
            g_d: inflated_note.note.g_d.as_hex().to_string(),
            pk_d: inflated_note.note.pk_d.as_hex().to_string(),
            rho: inflated_note.note.rho.as_hex().to_string(),
            psi: inflated_note.note.psi.as_hex().to_string(),
            rcm: inflated_note.note.rcm.expose_secret().clone(),
        });

        // Variant 2: commitment opens to a different asset (asset_b) than the asset_a burn.
        let other_asset_note = build_asset_orchard_wallet_note(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
            &asset_b,
            10,
            &bytes_to_hex(&[83u8; 32]),
        )
        .expect("build other-asset note");
        let other_asset_ciphertext = bytes_to_hex(
            &encrypt_asset_orchard_wallet_note(
                &genesis.chain_id,
                genesis_hash_32,
                genesis.protocol_version,
                &other_asset_note,
            )
            .expect("encrypt other-asset note")
            .to_bytes()
            .expect("other-asset ciphertext bytes"),
        );
        let mut wrong_asset = honest.clone();
        wrong_asset.output_commitment = other_asset_note.output_commitment.as_hex().to_string();
        wrong_asset.encrypted_output = other_asset_ciphertext;
        wrong_asset.commitment_opening = Some(AssetOrchardIngressCommitmentOpening {
            g_d: other_asset_note.note.g_d.as_hex().to_string(),
            pk_d: other_asset_note.note.pk_d.as_hex().to_string(),
            rho: other_asset_note.note.rho.as_hex().to_string(),
            psi: other_asset_note.note.psi.as_hex().to_string(),
            rcm: other_asset_note.note.rcm.expose_secret().clone(),
        });

        // Variant 3: missing opening (legacy v2 wire shape without commitment_opening).
        let mut missing_opening = honest.clone();
        missing_opening.commitment_opening = None;

        // Variant 4: malformed openings (bad hex, identity point, non-canonical field, zero scalar).
        let mut malformed_hex = honest.clone();
        malformed_hex.commitment_opening.as_mut().expect("opening").g_d = "zz".repeat(32);

        let mut malformed_identity_point = honest.clone();
        malformed_identity_point
            .commitment_opening
            .as_mut()
            .expect("opening")
            .pk_d = "00".repeat(32);

        let mut malformed_noncanonical_field = honest.clone();
        malformed_noncanonical_field
            .commitment_opening
            .as_mut()
            .expect("opening")
            .rho = "ff".repeat(32);

        let mut malformed_zero_rcm = honest.clone();
        malformed_zero_rcm
            .commitment_opening
            .as_mut()
            .expect("opening")
            .rcm = "00".repeat(32);

        const ACTIVATION_HEIGHT: u64 = 500;
        let unset_gov = GovernanceState::new(1);
        let mut active_gov = GovernanceState::new(1);
        active_gov.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            ACTIVATION_HEIGHT as u32,
        ));

        let invalid_cases: [(&str, &AssetOrchardIngressV2ActionPayload, &str); 7] = [
            (
                "different_amount",
                &wrong_amount,
                "asset_orchard_ingress_v2_commitment_mismatch",
            ),
            (
                "different_asset",
                &wrong_asset,
                "asset_orchard_ingress_v2_commitment_mismatch",
            ),
            (
                "missing_opening",
                &missing_opening,
                "asset_orchard_ingress_v2_missing_commitment_opening",
            ),
            (
                "malformed_hex",
                &malformed_hex,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_identity_point",
                &malformed_identity_point,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_noncanonical_field",
                &malformed_noncanonical_field,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_zero_rcm",
                &malformed_zero_rcm,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
        ];

        // Before the activation height (and when unset): honest and all legacy/mismatched
        // inputs are still accepted identically (replay safety).
        for (label, payload) in std::iter::once(("honest", &honest)).chain(
            invalid_cases
                .iter()
                .map(|(label, payload, _)| (*label, *payload)),
        ) {
            let (unset_receipt, unset_ledger, unset_shielded) = execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                payload,
                ACTIVATION_HEIGHT - 1,
                &unset_gov,
            );
            let (before_receipt, before_ledger, before_shielded) = execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                payload,
                ACTIVATION_HEIGHT - 1,
                &active_gov,
            );
            assert!(
                before_receipt.accepted,
                "{label} must be accepted before activation height: {before_receipt:?}"
            );
            assert_eq!(
                serde_json::to_vec(&before_receipt).expect("before receipt json"),
                serde_json::to_vec(&unset_receipt).expect("unset receipt json"),
                "{label} pre-activation receipt must match unset governance byte-for-byte"
            );
            assert_eq!(before_ledger, unset_ledger);
            assert_eq!(before_shielded, unset_shielded);
        }

        // At and after the activation height: honest deposit is accepted.
        for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
            let (honest_receipt, next_ledger, next_shielded) = execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                &honest,
                height,
                &active_gov,
            );
            assert!(
                honest_receipt.accepted,
                "honest deposit must be accepted at height {height}: {honest_receipt:?}"
            );
            assert_eq!(
                next_ledger
                    .trustline_for_account_asset(&holder_key.address, &asset_a)
                    .expect("holder trustline")
                    .balance,
                9_990
            );
            let pool = next_shielded.orchard.as_ref().expect("orchard pool");
            assert_eq!(pool.output_commitments, vec![honest.output_commitment.clone()]);
            assert_eq!(
                pool.asset_orchard_balances,
                vec![AssetOrchardAssetBalance {
                    asset_id: asset_a.clone(),
                    ingress_total: 10,
                    egress_total: 0,
                    live_total: 10,
                }]
            );
        }

        // At and after the activation height: every invalid case is refused with its named
        // error code and causes zero ledger or shielded state mutation.
        for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
            for (label, payload, expected_code) in &invalid_cases {
                let (receipt, next_ledger, next_shielded) = execute_single_ingress_v2(
                    &genesis,
                    &ledger,
                    &shielded,
                    payload,
                    height,
                    &active_gov,
                );
                assert!(
                    !receipt.accepted,
                    "{label} must be refused at height {height}: {receipt:?}"
                );
                assert_eq!(
                    receipt.code, *expected_code,
                    "{label} at height {height}: {receipt:?}"
                );
                assert_eq!(
                    next_ledger, ledger,
                    "{label} refusal at height {height} must not mutate ledger"
                );
                assert_eq!(
                    next_shielded, shielded,
                    "{label} refusal at height {height} must not mutate shielded state"
                );
            }
        }

        fs::remove_dir_all(&data_dir).expect("cleanup");
    }

    #[test]
    fn asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation() {
        let (data_dir, genesis, holder_key_file, holder_key, asset_a, asset_b) =
            setup_two_asset_ingress_fixture("postfiat-orchard-disclosed-egress-g14");
        let store = NodeStore::new(&data_dir);

        // Deposit one note of asset_a and one note of asset_b into the pool.
        let ingress_a_file = data_dir.join("ingress-a.json");
        let note_a_file = data_dir.join("note-a.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 25,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[91u8; 32]),
            encrypted_output_hex: None,
            ingress_file: ingress_a_file.clone(),
            note_file: note_a_file.clone(),
            overwrite: false,
        })
        .expect("create asset_a ingress");
        let ingress_a_batch_file = data_dir.join("ingress-a.batch.json");
        create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: ingress_a_file,
            batch_file: ingress_a_batch_file.clone(),
        })
        .expect("create asset_a ingress batch");
        let receipts_a = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: ingress_a_batch_file,
            certificate_file: None,
        })
        .expect("apply asset_a ingress");
        assert!(receipts_a[0].accepted, "{receipts_a:?}");

        let ingress_b_file = data_dir.join("ingress-b.json");
        let note_b_file = data_dir.join("note-b.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file,
            asset_id: asset_b.clone(),
            amount: 30,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[92u8; 32]),
            encrypted_output_hex: None,
            ingress_file: ingress_b_file.clone(),
            note_file: note_b_file.clone(),
            overwrite: false,
        })
        .expect("create asset_b ingress");
        let ingress_b_batch_file = data_dir.join("ingress-b.batch.json");
        create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: ingress_b_file,
            batch_file: ingress_b_batch_file.clone(),
        })
        .expect("create asset_b ingress batch");
        let receipts_b = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: ingress_b_batch_file,
            certificate_file: None,
        })
        .expect("apply asset_b ingress");
        assert!(receipts_b[0].accepted, "{receipts_b:?}");

        // Build valid disclosed egress batches for both notes.
        let egress_a_file = data_dir.join("egress-a.json");
        create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
            data_dir: data_dir.clone(),
            note_file: note_a_file,
            to: holder_key.address.clone(),
            amount: Some(25),
            egress_file: egress_a_file.clone(),
            overwrite: false,
        })
        .expect("create asset_a disclosed egress");
        let egress_a_batch = create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
            data_dir: data_dir.clone(),
            egress_file: egress_a_file,
            batch_file: data_dir.join("egress-a.batch.json"),
        })
        .expect("create asset_a egress batch");

        let egress_b_file = data_dir.join("egress-b.json");
        create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
            data_dir: data_dir.clone(),
            note_file: note_b_file,
            to: holder_key.address.clone(),
            amount: Some(30),
            egress_file: egress_b_file.clone(),
            overwrite: false,
        })
        .expect("create asset_b disclosed egress");
        let egress_b_batch = create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
            data_dir: data_dir.clone(),
            egress_file: egress_b_file,
            batch_file: data_dir.join("egress-b.batch.json"),
        })
        .expect("create asset_b egress batch");

        let ledger = store.read_ledger().expect("ledger");
        let shielded = store.read_shielded().expect("shielded");

        let schema_hash =
            hash_hex("postfiat.test.disclosed_egress_schema", b"disclosed-egress-g14");
        let record_a = postfiat_types::AssetOrchardEgressPolicyRecordV1::new(
            &asset_a,
            "a671.private-egress.v1",
            schema_hash,
            400,
        )
        .expect("egress policy record");

        const ACTIVATION_HEIGHT: u64 = 500;
        let mut governed = GovernanceState::new(1);
        governed.apply(pricing_enforcement_amendment(&record_a.governance_kind(), 400));
        governed.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
            450,
        ));
        governed.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            ACTIVATION_HEIGHT as u32,
        ));

        let mut active_without_egress_policy = GovernanceState::new(1);
        active_without_egress_policy.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            ACTIVATION_HEIGHT as u32,
        ));

        let run = |batch: &ShieldedActionBatch, height: u64, gov: &GovernanceState| {
            let mut next_ledger = ledger.clone();
            let mut next_shielded = shielded.clone();
            let compat = asset_execution_compatibility_for_genesis_and_governance(&genesis, gov);
            let receipts = execute_shielded_batch(
                &genesis,
                &mut next_ledger,
                &mut next_shielded,
                batch,
                height,
                compat,
                false,
                None,
                gov,
                false,
            );
            (receipts[0].clone(), next_ledger, next_shielded)
        };

        // Before orchard_ingress_binding_v1 activation: historical replay still accepts
        // disclosed egress for both assets even with active egress policies.
        let (before_a, _, _) = run(&egress_a_batch, ACTIVATION_HEIGHT - 1, &governed);
        assert!(before_a.accepted, "pre-activation disclosed egress A: {before_a:?}");
        let (before_b, _, _) = run(&egress_b_batch, ACTIVATION_HEIGHT - 1, &governed);
        assert!(before_b.accepted, "pre-activation disclosed egress B: {before_b:?}");

        // At activation when no egress policy record or global activation exists: still accepted.
        let (ungoverned_a, _, _) =
            run(&egress_a_batch, ACTIVATION_HEIGHT, &active_without_egress_policy);
        assert!(
            ungoverned_a.accepted,
            "ungoverned disclosed egress A at activation: {ungoverned_a:?}"
        );

        // At and after activation with governed egress policies:
        // - asset_a (governed record effective) -> asset_orchard_egress_policy_mismatch
        // - asset_b (no record, global activation effective) -> asset_orchard_egress_policy_not_governed
        for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
            let (refused_a, ledger_a, shielded_a) = run(&egress_a_batch, height, &governed);
            assert!(!refused_a.accepted);
            assert_eq!(refused_a.code, "asset_orchard_egress_policy_mismatch");
            assert_eq!(ledger_a, ledger);
            assert_eq!(shielded_a, shielded);

            let (refused_b, ledger_b, shielded_b) = run(&egress_b_batch, height, &governed);
            assert!(!refused_b.accepted);
            assert_eq!(refused_b.code, "asset_orchard_egress_policy_not_governed");
            assert_eq!(ledger_b, ledger);
            assert_eq!(shielded_b, shielded);
        }

        fs::remove_dir_all(&data_dir).expect("cleanup");
    }

    #[test]
    fn orchard_ingress_binding_v1_governance_ratifies_strictly_future_and_one_way() {
        let data_dir = unique_test_dir("postfiat-orchard-ingress-binding-gov");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-orchard-ingress-binding-gov".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 3,
        })
        .expect("init node");
        let validators = local_validator_ids(3).expect("validators");
        let apply_height = |name: &str, height: u32| {
            let amendment_file = data_dir.join(format!("{name}.amendment.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: data_dir.clone(),
                validators: validators.clone(),
                support: validators.clone(),
                kind: postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT
                    .to_string(),
                value: height,
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                amendment_file: amendment_file.clone(),
            })?;
            let batch_file = data_dir.join(format!("{name}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: data_dir.clone(),
                amendment_file: Some(amendment_file),
                registry_update_file: None,
                batch_file: batch_file.clone(),
            })?;
            apply_unsigned_governance_fixture_for_test(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file,
                certificate_file: None,
            })
        };

        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .orchard_ingress_binding_v1_activation_height(),
            None
        );

        // Height 1 is not strictly after block 1 -> refused.
        let too_early = apply_height("early", 1);
        let rejected = match &too_early {
            Err(_) => true,
            Ok(receipts) => !receipts[0].accepted,
        };
        assert!(
            rejected,
            "non-future activation height must be refused: {too_early:?}"
        );

        let first = apply_height("first", 200).expect("apply height 200");
        assert!(first[0].accepted, "{first:?}");
        let later = apply_height("later", 500).expect("apply height 500");
        assert!(later[0].accepted, "{later:?}");

        let governance = store.read_governance().expect("governance");
        assert_eq!(
            governance.orchard_ingress_binding_v1_activation_height(),
            Some(200),
            "earliest committed height must win (one-way)"
        );
        let compat =
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
        assert!(!compat.orchard_ingress_binding_v1_active(199));
        assert!(compat.orchard_ingress_binding_v1_active(200));
        assert!(compat.orchard_ingress_binding_v1_active(201));

        fs::remove_dir_all(&data_dir).expect("cleanup");
    }

    #[test]
    fn debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow() {
        let asset_a = "aa".repeat(48);
        let asset_b = "bb".repeat(48);
        let mut pool = OrchardPoolState::empty(ASSET_ORCHARD_POOL_ID_V1);

        // Missing asset underflows without mutating pool.
        let err = debit_asset_orchard_balance(&mut pool, &asset_a, 1)
            .expect_err("debit of absent asset must fail");
        assert_eq!(err.0, "asset_orchard_accounting_underflow");
        assert!(pool.asset_orchard_balances.is_empty());

        // Zero amount and malformed asset id are rejected.
        let zero_err = debit_asset_orchard_balance(&mut pool, &asset_a, 0)
            .expect_err("zero debit must fail");
        assert_eq!(zero_err.0, "zero_asset_orchard_accounting_value");
        let bad_id_err = debit_asset_orchard_balance(&mut pool, "   ", 1)
            .expect_err("malformed asset id must fail");
        assert_eq!(bad_id_err.0, "asset_orchard_accounting_bad_asset_id");

        // Credit two distinct assets and verify exact per-asset accounting.
        credit_asset_orchard_balance(&mut pool, &asset_b, 500).expect("credit B");
        credit_asset_orchard_balance(&mut pool, &asset_a, 1_000).expect("credit A");
        assert_eq!(
            pool.asset_orchard_balances,
            vec![
                AssetOrchardAssetBalance {
                    asset_id: asset_a.clone(),
                    ingress_total: 1_000,
                    egress_total: 0,
                    live_total: 1_000,
                },
                AssetOrchardAssetBalance {
                    asset_id: asset_b.clone(),
                    ingress_total: 500,
                    egress_total: 0,
                    live_total: 500,
                },
            ]
        );

        // Partial debit updates only the debited asset.
        debit_asset_orchard_balance(&mut pool, &asset_a, 400).expect("partial debit A");
        assert_eq!(
            pool.asset_orchard_balances[0],
            AssetOrchardAssetBalance {
                asset_id: asset_a.clone(),
                ingress_total: 1_000,
                egress_total: 400,
                live_total: 600,
            }
        );
        assert_eq!(pool.asset_orchard_balances[1].live_total, 500);

        // Debit exceeding asset_a's live_total (even though combined live_total is 1,100)
        // must fail with asset_orchard_accounting_underflow and leave balances untouched.
        let snapshot = pool.asset_orchard_balances.clone();
        let over_err = debit_asset_orchard_balance(&mut pool, &asset_a, 601)
            .expect_err("over-debit must fail");
        assert_eq!(over_err.0, "asset_orchard_accounting_underflow");
        assert_eq!(pool.asset_orchard_balances, snapshot);

        // Exact remaining live balance drains to zero cleanly.
        debit_asset_orchard_balance(&mut pool, &asset_a, 600).expect("exact drain A");
        assert_eq!(
            pool.asset_orchard_balances[0],
            AssetOrchardAssetBalance {
                asset_id: asset_a.clone(),
                ingress_total: 1_000,
                egress_total: 1_000,
                live_total: 0,
            }
        );

        // Further debit at zero live_total fails with underflow.
        let empty_err = debit_asset_orchard_balance(&mut pool, &asset_a, 1)
            .expect_err("debit at zero live_total must fail");
        assert_eq!(empty_err.0, "asset_orchard_accounting_underflow");

        // Egress total overflow fails closed without mutating balances.
        pool.asset_orchard_balances[0].egress_total = u64::MAX;
        pool.asset_orchard_balances[0].live_total = 10;
        let overflow_snapshot = pool.asset_orchard_balances.clone();
        let overflow_err = debit_asset_orchard_balance(&mut pool, &asset_a, 1)
            .expect_err("egress_total overflow must fail");
        assert_eq!(overflow_err.0, "asset_orchard_accounting_overflow");
        assert_eq!(pool.asset_orchard_balances, overflow_snapshot);

        // End-to-end R20 backstop: if a pre-activation forged deposit burned 1 atom while
        // committing a 1,500-atom note, attempting to egress that 1,500-atom note is refused
        // with asset_orchard_accounting_underflow when live_total < 1,500.
        let (data_dir, genesis, holder_key_file, holder_key, live_asset, _) =
            setup_two_asset_ingress_fixture("postfiat-orchard-r20-underflow-backstop");
        let store = NodeStore::new(&data_dir);
        let mut ledger = store.read_ledger().expect("ledger");
        let mut shielded = store.read_shielded().expect("shielded");

        let ingress_file = data_dir.join("seed-ingress.json");
        let note_file = data_dir.join("seed-note.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file,
            asset_id: live_asset.clone(),
            amount: 1,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[95u8; 32]),
            encrypted_output_hex: None,
            ingress_file: ingress_file.clone(),
            note_file: note_file.clone(),
            overwrite: false,
        })
        .expect("create 1-atom burn");
        let mut forged: AssetOrchardIngressV2ActionPayload =
            read_json_file::<AssetOrchardIngressFile>(&ingress_file, "seed ingress")
                .expect("read seed ingress")
                .payload;
        let genesis_hash_32 =
            asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).expect("genesis hash 32");
        let inflated_note = build_asset_orchard_wallet_note(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
            &live_asset,
            1_500,
            &bytes_to_hex(&[96u8; 32]),
        )
        .expect("build inflated note");
        forged.output_commitment = inflated_note.output_commitment.as_hex().to_string();
        forged.commitment_opening = None;

        // Pre-activation (unset governance): forged 1-atom burn / 1,500-atom commitment enters pool.
        let unset_gov = GovernanceState::new(1);
        let (ingress_receipt, ledger_after_ingress, shielded_after_ingress) =
            execute_single_ingress_v2(&genesis, &ledger, &shielded, &forged, 10, &unset_gov);
        assert!(ingress_receipt.accepted, "{ingress_receipt:?}");
        ledger = ledger_after_ingress;
        shielded = shielded_after_ingress;
        assert_eq!(
            shielded.orchard.as_ref().expect("pool").asset_orchard_balances[0].live_total,
            1
        );

        let inflated_note_file = data_dir.join("inflated-note.json");
        write_asset_orchard_wallet_note_file(&inflated_note_file, &inflated_note)
            .expect("write inflated note");
        let inflated_egress_file = data_dir.join("inflated-egress.json");
        create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
            data_dir: data_dir.clone(),
            note_file: inflated_note_file,
            to: holder_key.address,
            amount: Some(1_500),
            egress_file: inflated_egress_file.clone(),
            overwrite: false,
        })
        .expect("create disclosed egress for inflated note");
        let inflated_egress_batch =
            create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
                data_dir: data_dir.clone(),
                egress_file: inflated_egress_file,
                batch_file: data_dir.join("inflated-egress.batch.json"),
            })
            .expect("create inflated egress batch");

        let (ledger_before_egress, shielded_before_egress) = (ledger.clone(), shielded.clone());
        let egress_receipts = execute_shielded_batch(
            &genesis,
            &mut ledger,
            &mut shielded,
            &inflated_egress_batch,
            11,
            AssetExecutionCompatibility::strict(),
            false,
            None,
            &unset_gov,
            false,
        );
        assert!(!egress_receipts[0].accepted);
        assert_eq!(
            egress_receipts[0].code,
            "asset_orchard_accounting_underflow"
        );
        assert_eq!(ledger, ledger_before_egress);
        assert_eq!(shielded, shielded_before_egress);

        fs::remove_dir_all(&data_dir).expect("cleanup");
    }
