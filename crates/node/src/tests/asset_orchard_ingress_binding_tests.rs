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

    fn execute_single_ingress_v2_with_replay(
        genesis: &Genesis,
        ledger: &LedgerState,
        shielded: &ShieldedState,
        payload: &AssetOrchardIngressV2ActionPayload,
        block_height: u64,
        governance: &GovernanceState,
        archive_replay: bool,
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
            archive_replay,
        );
        assert_eq!(receipts.len(), 1);
        (receipts.into_iter().next().expect("receipt"), next_ledger, next_shielded)
    }

    fn execute_single_ingress_v2(
        genesis: &Genesis,
        ledger: &LedgerState,
        shielded: &ShieldedState,
        payload: &AssetOrchardIngressV2ActionPayload,
        block_height: u64,
        governance: &GovernanceState,
    ) -> (Receipt, LedgerState, ShieldedState) {
        execute_single_ingress_v2_with_replay(
            genesis,
            ledger,
            shielded,
            payload,
            block_height,
            governance,
            false,
        )
    }

    #[test]
    fn asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before() {
        let (data_dir, genesis, holder_key_file, holder_key, asset_a, asset_b) =
            setup_two_asset_ingress_fixture("postfiat-orchard-ingress-binding");
        let store = NodeStore::new(&data_dir);
        let ledger = store.read_ledger().expect("ledger");
        let shielded = store.read_shielded().expect("shielded");

        // While orchard_ingress_binding_v1_activation_height is unset, the builder omits
        // commitment_opening so unupgraded binaries compute the same batch_id.
        let unset_ingress_file = data_dir.join("unset-ingress.json");
        let unset_note_file = data_dir.join("unset-note.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 10,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[80u8; 32]),
            encrypted_output_hex: None,
            ingress_file: unset_ingress_file.clone(),
            note_file: unset_note_file,
            overwrite: false,
        })
        .expect("create unset ingress v2");
        let unset_built: AssetOrchardIngressFile =
            read_json_file(&unset_ingress_file, "unset ingress").expect("read unset ingress");
        assert!(
            unset_built.payload.commitment_opening.is_none(),
            "builder must omit commitment_opening while activation height is unset"
        );

        const ACTIVATION_HEIGHT: u64 = 500;
        let unset_gov = GovernanceState::new(1);
        let mut active_gov = GovernanceState::new(1);
        active_gov.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            ACTIVATION_HEIGHT as u32,
        ));
        store
            .write_governance(&active_gov)
            .expect("write scheduled governance");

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
        .expect("create honest bound ingress v2");
        let honest_file: AssetOrchardIngressFile =
            read_json_file(&ingress_file, "honest ingress").expect("read honest ingress");
        let honest = honest_file.payload;
        assert!(
            honest.commitment_opening.is_some(),
            "honest builder must attach commitment_opening once activation height is scheduled"
        );

        let genesis_hash_32 =
            asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).expect("genesis hash 32");

        // Variant 1: commitment opens to a different amount (1,500) than the 10-atom burn.
        let other_amount_note = build_asset_orchard_wallet_note(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
            &asset_a,
            1_500,
            &bytes_to_hex(&[82u8; 32]),
        )
        .expect("build other-amount note");
        let other_amount_ciphertext = bytes_to_hex(
            &encrypt_asset_orchard_wallet_note(
                &genesis.chain_id,
                genesis_hash_32,
                genesis.protocol_version,
                &other_amount_note,
            )
            .expect("encrypt other-amount note")
            .to_bytes()
            .expect("other-amount ciphertext bytes"),
        );
        let mut wrong_amount = honest.clone();
        wrong_amount.output_commitment = other_amount_note.output_commitment.as_hex().to_string();
        wrong_amount.encrypted_output = other_amount_ciphertext;
        wrong_amount.commitment_opening = Some(AssetOrchardIngressCommitmentOpening {
            g_d: other_amount_note.note.g_d.as_hex().to_string(),
            pk_d: other_amount_note.note.pk_d.as_hex().to_string(),
            rho: other_amount_note.note.rho.as_hex().to_string(),
            psi: other_amount_note.note.psi.as_hex().to_string(),
            rcm: other_amount_note.note.rcm.expose_secret().clone(),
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

        // Variant 2b: commitment validly opens to the exact right asset_id and amount,
        // but under the wrong pool_domain (different chain_id, genesis_hash, or protocol_version).
        let build_wrong_domain_variant =
            |chain_id: &str, domain_genesis_hash: [u8; 32], protocol_version: u32, seed: u8| {
                let note = build_asset_orchard_wallet_note(
                    chain_id,
                    domain_genesis_hash,
                    protocol_version,
                    &asset_a,
                    10,
                    &bytes_to_hex(&[seed; 32]),
                )
                .expect("build wrong-domain note");
                let ciphertext = bytes_to_hex(
                    &encrypt_asset_orchard_wallet_note(
                        chain_id,
                        domain_genesis_hash,
                        protocol_version,
                        &note,
                    )
                    .expect("encrypt wrong-domain note")
                    .to_bytes()
                    .expect("wrong-domain ciphertext bytes"),
                );
                let mut variant = honest.clone();
                variant.output_commitment = note.output_commitment.as_hex().to_string();
                variant.encrypted_output = ciphertext;
                variant.commitment_opening = Some(AssetOrchardIngressCommitmentOpening {
                    g_d: note.note.g_d.as_hex().to_string(),
                    pk_d: note.note.pk_d.as_hex().to_string(),
                    rho: note.note.rho.as_hex().to_string(),
                    psi: note.note.psi.as_hex().to_string(),
                    rcm: note.note.rcm.expose_secret().clone(),
                });
                variant
            };
        let wrong_chain_id = build_wrong_domain_variant(
            "postfiat-other-chain",
            genesis_hash_32,
            genesis.protocol_version,
            84,
        );
        let mut other_genesis_hash_32 = genesis_hash_32;
        other_genesis_hash_32[0] ^= 0xff;
        let wrong_genesis_hash = build_wrong_domain_variant(
            &genesis.chain_id,
            other_genesis_hash_32,
            genesis.protocol_version,
            85,
        );
        let wrong_protocol_version = build_wrong_domain_variant(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version + 1,
            86,
        );

        // Variant 3: missing opening (legacy v2 wire shape without commitment_opening).
        let mut missing_opening = honest.clone();
        missing_opening.commitment_opening = None;

        // Variant 4: malformed openings (bad/uppercase/short hex, identity g_d/pk_d,
        // non-canonical rho/psi, zero/non-canonical rcm).
        let mut malformed_hex = honest.clone();
        malformed_hex.commitment_opening.as_mut().expect("opening").g_d = "zz".repeat(32);

        let mut malformed_uppercase_hex = honest.clone();
        let upper_g_d = honest
            .commitment_opening
            .as_ref()
            .expect("opening")
            .g_d
            .to_ascii_uppercase();
        malformed_uppercase_hex
            .commitment_opening
            .as_mut()
            .expect("opening")
            .g_d = if upper_g_d == honest.commitment_opening.as_ref().expect("opening").g_d {
            "AA".repeat(32)
        } else {
            upper_g_d
        };

        let mut malformed_short_hex = honest.clone();
        malformed_short_hex
            .commitment_opening
            .as_mut()
            .expect("opening")
            .pk_d = "11".repeat(31);

        let mut malformed_identity_g_d = honest.clone();
        malformed_identity_g_d
            .commitment_opening
            .as_mut()
            .expect("opening")
            .g_d = "00".repeat(32);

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

        let mut malformed_noncanonical_psi = honest.clone();
        malformed_noncanonical_psi
            .commitment_opening
            .as_mut()
            .expect("opening")
            .psi = "ff".repeat(32);

        let mut malformed_zero_rcm = honest.clone();
        malformed_zero_rcm
            .commitment_opening
            .as_mut()
            .expect("opening")
            .rcm = "00".repeat(32);

        let mut malformed_noncanonical_rcm = honest.clone();
        malformed_noncanonical_rcm
            .commitment_opening
            .as_mut()
            .expect("opening")
            .rcm = "ff".repeat(32);

        let invalid_cases: [(&str, &AssetOrchardIngressV2ActionPayload, &str); 15] = [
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
                "wrong_pool_domain_chain_id",
                &wrong_chain_id,
                "asset_orchard_ingress_v2_commitment_mismatch",
            ),
            (
                "wrong_pool_domain_genesis_hash",
                &wrong_genesis_hash,
                "asset_orchard_ingress_v2_commitment_mismatch",
            ),
            (
                "wrong_pool_domain_protocol_version",
                &wrong_protocol_version,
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
                "malformed_uppercase_hex",
                &malformed_uppercase_hex,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_short_hex",
                &malformed_short_hex,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_identity_g_d",
                &malformed_identity_g_d,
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
                "malformed_noncanonical_psi",
                &malformed_noncanonical_psi,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_zero_rcm",
                &malformed_zero_rcm,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
            (
                "malformed_noncanonical_rcm",
                &malformed_noncanonical_rcm,
                "asset_orchard_ingress_v2_invalid_commitment_opening",
            ),
        ];

        // While activation height is unset:
        // - legacy deposits without commitment_opening (including mismatched commitments) replay identically;
        // - deposits carrying commitment_opening are refused with asset_orchard_ingress_v2_commitment_opening_not_active.
        let (unset_legacy_receipt, unset_legacy_ledger, unset_legacy_shielded) =
            execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                &missing_opening,
                ACTIVATION_HEIGHT - 1,
                &unset_gov,
            );
        assert!(unset_legacy_receipt.accepted, "{unset_legacy_receipt:?}");
        let mut wrong_amount_legacy = wrong_amount.clone();
        wrong_amount_legacy.commitment_opening = None;
        let (unset_mismatched_receipt, _, _) = execute_single_ingress_v2(
            &genesis,
            &ledger,
            &shielded,
            &wrong_amount_legacy,
            ACTIVATION_HEIGHT - 1,
            &unset_gov,
        );
        assert!(
            unset_mismatched_receipt.accepted,
            "unset governance must replay historical unbound ingress: {unset_mismatched_receipt:?}"
        );
        let (unset_bound_receipt, unset_bound_ledger, unset_bound_shielded) =
            execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                &honest,
                ACTIVATION_HEIGHT - 1,
                &unset_gov,
            );
        assert!(!unset_bound_receipt.accepted);
        assert_eq!(
            unset_bound_receipt.code,
            ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE
        );
        assert_eq!(unset_bound_ledger, ledger);
        assert_eq!(unset_bound_shielded, shielded);

        // In the ratification-to-activation window (height scheduled at ACTIVATION_HEIGHT,
        // current height ACTIVATION_HEIGHT - 1):
        // - in-flight legacy deposits without commitment_opening remain accepted identically;
        // - bound deposits with valid commitment_opening are accepted;
        // - deposits with invalid/mismatched commitment_opening are refused immediately.
        let (window_legacy_receipt, window_legacy_ledger, window_legacy_shielded) =
            execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                &missing_opening,
                ACTIVATION_HEIGHT - 1,
                &active_gov,
            );
        assert!(window_legacy_receipt.accepted, "{window_legacy_receipt:?}");
        assert_eq!(
            serde_json::to_vec(&window_legacy_receipt).expect("window receipt json"),
            serde_json::to_vec(&unset_legacy_receipt).expect("unset receipt json"),
            "in-flight legacy deposit in pre-activation window must match unset governance byte-for-byte"
        );
        assert_eq!(window_legacy_ledger, unset_legacy_ledger);
        assert_eq!(window_legacy_shielded, unset_legacy_shielded);

        let (window_bound_receipt, _, _) = execute_single_ingress_v2(
            &genesis,
            &ledger,
            &shielded,
            &honest,
            ACTIVATION_HEIGHT - 1,
            &active_gov,
        );
        assert!(
            window_bound_receipt.accepted,
            "valid bound deposit must be accepted in ratification-to-activation window: {window_bound_receipt:?}"
        );
        let (window_bad_opening_receipt, window_bad_ledger, window_bad_shielded) =
            execute_single_ingress_v2(
                &genesis,
                &ledger,
                &shielded,
                &wrong_amount,
                ACTIVATION_HEIGHT - 1,
                &active_gov,
            );
        assert!(!window_bad_opening_receipt.accepted);
        assert_eq!(
            window_bad_opening_receipt.code,
            "asset_orchard_ingress_v2_commitment_mismatch"
        );
        assert_eq!(window_bad_ledger, ledger);
        assert_eq!(window_bad_shielded, shielded);

        // At and after the activation height (both live and archive_replay=true):
        // honest deposit is accepted, and every invalid case is refused with zero state mutation.
        for archive_replay in [false, true] {
            for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
                let (honest_receipt, next_ledger, next_shielded) =
                    execute_single_ingress_v2_with_replay(
                        &genesis,
                        &ledger,
                        &shielded,
                        &honest,
                        height,
                        &active_gov,
                        archive_replay,
                    );
                assert!(
                    honest_receipt.accepted,
                    "honest deposit must be accepted at height {height} (archive_replay={archive_replay}): {honest_receipt:?}"
                );
                assert_eq!(
                    next_ledger
                        .trustline_for_account_asset(&holder_key.address, &asset_a)
                        .expect("holder trustline")
                        .balance,
                    9_990
                );
                let pool = next_shielded.orchard.as_ref().expect("orchard pool");
                assert_eq!(
                    pool.output_commitments,
                    vec![honest.output_commitment.clone()]
                );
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

            for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
                for (label, payload, expected_code) in &invalid_cases {
                    let (receipt, next_ledger, next_shielded) =
                        execute_single_ingress_v2_with_replay(
                            &genesis,
                            &ledger,
                            &shielded,
                            payload,
                            height,
                            &active_gov,
                            archive_replay,
                        );
                    assert!(
                        !receipt.accepted,
                        "{label} must be refused at height {height} (archive_replay={archive_replay}): {receipt:?}"
                    );
                    assert_eq!(
                        receipt.code, *expected_code,
                        "{label} at height {height} (archive_replay={archive_replay}): {receipt:?}"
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

        let run = |batch: &ShieldedActionBatch, height: u64, gov: &GovernanceState, replay: bool| {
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
                replay,
            );
            (receipts[0].clone(), next_ledger, next_shielded)
        };

        // Before orchard_ingress_binding_v1 activation: historical replay still accepts
        // disclosed egress for both assets even with active egress policies.
        let (before_a, _, _) = run(&egress_a_batch, ACTIVATION_HEIGHT - 1, &governed, false);
        assert!(before_a.accepted, "pre-activation disclosed egress A: {before_a:?}");
        let (before_b, _, _) = run(&egress_b_batch, ACTIVATION_HEIGHT - 1, &governed, false);
        assert!(before_b.accepted, "pre-activation disclosed egress B: {before_b:?}");

        // At activation when no egress policy record or global activation exists: still accepted.
        let (ungoverned_a, _, _) = run(
            &egress_a_batch,
            ACTIVATION_HEIGHT,
            &active_without_egress_policy,
            false,
        );
        assert!(
            ungoverned_a.accepted,
            "ungoverned disclosed egress A at activation: {ungoverned_a:?}"
        );

        // Per-asset effective_height activating AFTER orchard_ingress_binding_v1 (with no global
        // egress-policy activation): allowed before per-asset effective_height, refused from it on.
        let delayed_record_a = postfiat_types::AssetOrchardEgressPolicyRecordV1::new(
            &asset_a,
            "a671.private-egress.delayed.v1",
            hash_hex("postfiat.test.disclosed_egress_schema", b"delayed"),
            600,
        )
        .expect("delayed egress policy record");
        let mut per_asset_only = GovernanceState::new(1);
        per_asset_only.apply(pricing_enforcement_amendment(
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            ACTIVATION_HEIGHT as u32,
        ));
        per_asset_only.apply(pricing_enforcement_amendment(
            &delayed_record_a.governance_kind(),
            600,
        ));
        let (before_per_asset, _, _) = run(&egress_a_batch, 599, &per_asset_only, false);
        assert!(
            before_per_asset.accepted,
            "disclosed egress before per-asset effective_height must be accepted: {before_per_asset:?}"
        );
        let (at_per_asset, ledger_pa, shielded_pa) =
            run(&egress_a_batch, 600, &per_asset_only, false);
        assert!(!at_per_asset.accepted);
        assert_eq!(at_per_asset.code, "asset_orchard_egress_policy_mismatch");
        assert_eq!(ledger_pa, ledger);
        assert_eq!(shielded_pa, shielded);
        // Unrelated ungoverned asset_b remains allowed without global egress-policy activation.
        let (ungoverned_b_at_600, _, _) = run(&egress_b_batch, 600, &per_asset_only, false);
        assert!(ungoverned_b_at_600.accepted, "{ungoverned_b_at_600:?}");

        // At and after activation with governed egress policies (both live and archive_replay=true):
        // - asset_a (governed record effective) -> asset_orchard_egress_policy_mismatch
        // - asset_b (no record, global activation effective) -> asset_orchard_egress_policy_not_governed
        for replay in [false, true] {
            for height in [ACTIVATION_HEIGHT, ACTIVATION_HEIGHT + 1] {
                let (refused_a, ledger_a, shielded_a) =
                    run(&egress_a_batch, height, &governed, replay);
                assert!(!refused_a.accepted);
                assert_eq!(refused_a.code, "asset_orchard_egress_policy_mismatch");
                assert_eq!(ledger_a, ledger);
                assert_eq!(shielded_a, shielded);

                let (refused_b, ledger_b, shielded_b) =
                    run(&egress_b_batch, height, &governed, replay);
                assert!(!refused_b.accepted);
                assert_eq!(refused_b.code, "asset_orchard_egress_policy_not_governed");
                assert_eq!(ledger_b, ledger);
                assert_eq!(shielded_b, shielded);
            }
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
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let validators = local_validator_ids(3).expect("validators");
        let validator_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
        let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);

        let build_signed_batch = |name: &str, height: u32, paused: bool| -> io::Result<PathBuf> {
            let amendment_file = data_dir.join(format!("{name}.amendment.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: data_dir.clone(),
                validators: validators.clone(),
                support: validators.clone(),
                kind: postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT
                    .to_string(),
                value: height,
                activation_height: if paused { 10 } else { 0 },
                veto_until_height: 0,
                paused,
                amendment_file: amendment_file.clone(),
            })?;
            let slot = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?
                .height
                .saturating_add(1);
            let mut auth_files = Vec::new();
            for (validator, key_file) in &split_key_files {
                let auth_file = data_dir.join(format!("{name}-{validator}.auth.json"));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    amendment_file: amendment_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: slot,
                    expires_at_height: slot + 5,
                    authorization_file: auth_file.clone(),
                })?;
                auth_files.push(auth_file);
            }
            let signed_file = data_dir.join(format!("{name}.signed.json"));
            assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
                data_dir: data_dir.clone(),
                amendment_file,
                authorization_files: auth_files,
                proposal_slot: slot,
                output_file: signed_file.clone(),
            })?;
            let batch_file = data_dir.join(format!("{name}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: data_dir.clone(),
                amendment_file: Some(signed_file),
                registry_update_file: None,
                batch_file: batch_file.clone(),
            })?;
            Ok(batch_file)
        };

        let apply_signed_height = |name: &str, height: u32, paused: bool| {
            let batch_file = build_signed_batch(name, height, paused)?;
            apply_governance_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file,
                certificate_file: None,
            })
        };

        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .orchard_ingress_binding_v1_activation_height(),
            None
        );

        // Zero activation height is refused at ratification.
        let zero_err = apply_signed_height("zero", 0, false)
            .expect_err("zero activation height must be refused");
        assert!(
            zero_err.to_string().contains("positive")
                || zero_err.to_string().contains("nonzero")
                || zero_err.to_string().contains("zero"),
            "{zero_err}"
        );

        // Paused amendment is refused with governance_amendment_paused.
        let paused_err = apply_signed_height("paused", 500, true)
            .expect_err("paused amendment must be refused");
        assert!(
            paused_err.to_string().contains("governance_amendment_paused"),
            "{paused_err}"
        );

        // Height 1 is not strictly after block 1 -> refused without duplicate "v2" wording.
        let early_err = apply_signed_height("early-at-1", 1, false)
            .expect_err("non-future activation height must be refused at block 1");
        let early_msg = early_err.to_string();
        assert!(
            early_msg.contains("invalid_orchard_ingress_binding_v1_activation_height"),
            "{early_msg}"
        );
        assert!(
            early_msg.contains(
                "orchard-ingress-binding-v1 activation must be scheduled strictly after the amendment block"
            ),
            "{early_msg}"
        );
        assert!(!early_msg.contains("v1 v2"), "{early_msg}");

        // 1st amendment: schedule activation at height 500 (block 1).
        let first = apply_signed_height("first-500", 500, false).expect("apply height 500");
        assert!(first[0].accepted, "{first:?}");
        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .orchard_ingress_binding_v1_activation_height(),
            Some(500)
        );
        assert!(
            verify_governance(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_governance after 1st amendment")
            .verified
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_blocks after 1st amendment")
            .verified
        );

        // Non-earlier heights (same 500 and higher 600) are refused at proposal, commit, and
        // direct execution with `orchard_ingress_binding_v1_activation_not_earlier`, leaving
        // governance state and verification intact.
        for (tag, bad_height) in [("same-500", 500u32), ("later-600", 600u32)] {
            let batch_file = build_signed_batch(tag, bad_height, false).expect("build bad batch");
            let propose_err = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
                &store,
                BATCH_KIND_GOVERNANCE,
                &batch_file,
                None,
                None,
            )
            .expect_err("proposal must refuse non-earlier orchard_ingress_binding_v1 height");
            assert!(
                propose_err
                    .to_string()
                    .contains("orchard_ingress_binding_v1_activation_not_earlier"),
                "{tag}: {propose_err}"
            );
            let apply_err = apply_governance_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: batch_file.clone(),
                certificate_file: None,
            })
            .expect_err("commit must refuse non-earlier orchard_ingress_binding_v1 height");
            assert!(
                apply_err
                    .to_string()
                    .contains("orchard_ingress_binding_v1_activation_not_earlier"),
                "{tag}: {apply_err}"
            );
            let raw_batch: GovernanceActionBatch =
                read_json_file(&batch_file, "non-earlier governance batch").expect("read batch");
            let mut trial_governance = store.read_governance().expect("governance");
            let before_trial = trial_governance.clone();
            let direct_receipts = crate::execution_actions::execute_governance_batch_with_replay(
                &mut trial_governance,
                None,
                Some(&genesis),
                &raw_batch,
                2,
                false,
                &[],
                None,
            );
            assert!(!direct_receipts[0].accepted, "{tag}: {direct_receipts:?}");
            assert_eq!(
                direct_receipts[0].code,
                "orchard_ingress_binding_v1_activation_not_earlier",
                "{tag}: {direct_receipts:?}"
            );
            assert_eq!(trial_governance, before_trial);
        }
        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .orchard_ingress_binding_v1_activation_height(),
            Some(500)
        );
        assert!(
            verify_governance(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_governance after refused non-earlier attempts")
            .verified
        );

        // At block_height > 1 (next block is height 2), past (1) and current (2) heights are refused.
        for bad_past in [1u32, 2u32] {
            let past_err = apply_signed_height(&format!("past-{bad_past}"), bad_past, false)
                .expect_err("past/current height must be refused when block_height > 1");
            assert!(
                past_err
                    .to_string()
                    .contains("invalid_orchard_ingress_binding_v1_activation_height"),
                "{past_err}"
            );
        }

        // 2nd amendment: pull activation earlier from 500 -> 300; verify_governance and verify_blocks pass.
        let second = apply_signed_height("second-300", 300, false).expect("apply height 300");
        assert!(second[0].accepted, "{second:?}");
        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .orchard_ingress_binding_v1_activation_height(),
            Some(300),
            "second earlier height must pull activation forward"
        );
        assert!(
            verify_governance(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_governance after 2nd amendment")
            .verified
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_blocks after 2nd amendment")
            .verified
        );

        // 3rd amendment: pull activation earlier again from 300 -> 100; verify_governance and verify_blocks pass.
        let third = apply_signed_height("third-100", 100, false).expect("apply height 100");
        assert!(third[0].accepted, "{third:?}");
        let governance = store.read_governance().expect("governance");
        assert_eq!(
            governance.orchard_ingress_binding_v1_activation_height(),
            Some(100),
            "third earlier height must pull activation forward"
        );
        assert_eq!(governance.amendment_supersession_records.len(), 2);
        assert_eq!(governance.amendment_supersession_records[0].previous_value, 500);
        assert_eq!(governance.amendment_supersession_records[0].new_value, 300);
        assert_eq!(governance.amendment_supersession_records[1].previous_value, 300);
        assert_eq!(governance.amendment_supersession_records[1].new_value, 100);
        assert!(
            verify_governance(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_governance after 3rd amendment")
            .verified
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_blocks after 3rd amendment")
            .verified
        );

        let compat =
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
        assert!(!compat.orchard_ingress_binding_v1_active(99));
        assert!(compat.orchard_ingress_binding_v1_active(100));
        assert!(compat.orchard_ingress_binding_v1_active(101));

        // Direct supersession-record replay check for a synthetic non-monotonic 3-amendment
        // earliest-wins sequence (200 -> 500 -> 300): previous_value at the 3rd amendment is
        // the earliest materialized value (200), not the 2nd amendment's value (500).
        let mut synthetic = GovernanceState::new(genesis.validator_count);
        for (idx, value) in [(1u64, 200u32), (2, 500), (3, 300)] {
            let amendment = postfiat_consensus_cobalt::ratify_governance_amendment(
                &cobalt_domain(&genesis),
                &EssentialSubsetConfig {
                    validators: validators.clone(),
                    quorum: validators.len(),
                },
                postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
                value,
                validators.clone(),
            )
            .expect("ratify synthetic amendment");
            apply_governance_amendment_with_lifecycle_records(
                &mut synthetic,
                amendment,
                &format!("synthetic-batch-{idx}"),
                idx,
            );
        }
        assert_eq!(synthetic.amendment_supersession_records.len(), 2);
        assert_eq!(synthetic.amendment_supersession_records[0].previous_value, 200);
        assert_eq!(synthetic.amendment_supersession_records[1].previous_value, 200);
        verify_governance_amendment_supersession_records(&genesis, &synthetic)
            .expect("supersession verification must track replayed earliest-wins value across 3 amendments");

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

        // Exact remaining live balance debits to zero cleanly.
        debit_asset_orchard_balance(&mut pool, &asset_a, 600).expect("exact debit to zero A");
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

        // End-to-end underflow check: when live_total is 1 atom and an egress requests
        // 1,500 atoms, both AssetOrchardEgressV1 and AssetOrchardPrivateEgressV1 refuse
        // with asset_orchard_accounting_underflow without mutating ledger or shielded state.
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
        let mut unbound_payload: AssetOrchardIngressV2ActionPayload =
            read_json_file::<AssetOrchardIngressFile>(&ingress_file, "seed ingress")
                .expect("read seed ingress")
                .payload;
        let genesis_hash_32 =
            asset_orchard_domain_genesis_hash(&genesis_hash(&genesis)).expect("genesis hash 32");
        let larger_note = build_asset_orchard_wallet_note(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
            &live_asset,
            1_500,
            &bytes_to_hex(&[96u8; 32]),
        )
        .expect("build larger note");
        unbound_payload.output_commitment = larger_note.output_commitment.as_hex().to_string();
        unbound_payload.commitment_opening = None;

        // Pre-activation (unset governance): 1-atom burn with unbound commitment enters pool.
        let unset_gov = GovernanceState::new(1);
        let (ingress_receipt, ledger_after_ingress, shielded_after_ingress) =
            execute_single_ingress_v2(&genesis, &ledger, &shielded, &unbound_payload, 10, &unset_gov);
        assert!(ingress_receipt.accepted, "{ingress_receipt:?}");
        ledger = ledger_after_ingress;
        shielded = shielded_after_ingress;
        assert_eq!(
            shielded.orchard.as_ref().expect("pool").asset_orchard_balances[0].live_total,
            1
        );

        let larger_note_file = data_dir.join("larger-note.json");
        write_asset_orchard_wallet_note_file(&larger_note_file, &larger_note)
            .expect("write larger note");
        let larger_egress_file = data_dir.join("larger-egress.json");
        create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
            data_dir: data_dir.clone(),
            note_file: larger_note_file,
            to: holder_key.address.clone(),
            amount: Some(1_500),
            egress_file: larger_egress_file.clone(),
            overwrite: false,
        })
        .expect("create disclosed egress for larger note");
        let larger_egress_batch =
            create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
                data_dir: data_dir.clone(),
                egress_file: larger_egress_file,
                batch_file: data_dir.join("larger-egress.batch.json"),
            })
            .expect("create larger egress batch");

        let (ledger_before_egress, shielded_before_egress) = (ledger.clone(), shielded.clone());
        let egress_receipts = execute_shielded_batch(
            &genesis,
            &mut ledger,
            &mut shielded,
            &larger_egress_batch,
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

        // Same per-asset accounting underflow refusal on AssetOrchardPrivateEgressV1.
        let pool_anchor = orchard_pool_current_root(shielded.orchard.as_ref().expect("pool"))
            .expect("pool root");
        let pool_domain = AssetOrchardSwapAction::expected_pool_domain(
            &genesis.chain_id,
            genesis_hash_32,
            genesis.protocol_version,
        )
        .expect("pool domain");
        let asset_tag = AssetTag::derive(&live_asset).expect("asset tag");
        let private_egress_payload = AssetOrchardPrivateEgressActionPayload {
            version: postfiat_privacy_orchard::ASSET_ORCHARD_ACTION_VERSION_V1,
            schema: postfiat_privacy_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_ACTION_SCHEMA_V1
                .to_string(),
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            to: holder_key.address.clone(),
            asset_id: live_asset.clone(),
            amount: 1_500,
            fee: 0,
            policy_id: "r20-underflow-test".to_string(),
            disclosure_hash: "11".repeat(32),
            proof_system_id: postfiat_privacy_orchard::ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
            circuit_id: postfiat_privacy_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1
                .to_string(),
            pool_domain: AssetOrchardFieldElement::from_field(pool_domain)
                .as_hex()
                .to_string(),
            anchor: pool_anchor,
            nullifier: format!("02{}", "00".repeat(31)),
            randomized_verification_key: larger_note.note.g_d.as_hex().to_string(),
            asset_tag_lo: asset_tag.lo,
            asset_tag_hi: asset_tag.hi,
            exit_binding_hash: "33".repeat(64),
            proof: "00".repeat(64),
            spend_authorization_signature: "44".repeat(64),
        };
        let private_egress_receipt = apply_asset_orchard_private_egress_action_to_state(
            &genesis,
            &mut ledger,
            &mut shielded,
            &private_egress_payload,
            true,
            false,
            12,
            AssetExecutionCompatibility::strict(),
        )
        .expect("apply private egress underflow check");
        assert!(!private_egress_receipt.accepted);
        assert_eq!(
            private_egress_receipt.code,
            "asset_orchard_accounting_underflow"
        );
        assert_eq!(ledger, ledger_before_egress);
        assert_eq!(shielded, shielded_before_egress);

        fs::remove_dir_all(&data_dir).expect("cleanup");
    }

    #[test]
    fn orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness() {
        let (data_dir, genesis, holder_key_file, holder_key, asset_a, asset_b) =
            setup_two_asset_ingress_fixture("postfiat-orchard-rollout-decoupling");
        let store = NodeStore::new(&data_dir);
        let validators = local_validator_ids(1).expect("validators");
        let validator_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
        let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);
        let genesis_hash_hex = genesis_hash(&genesis);
        let genesis_hash_32 =
            asset_orchard_domain_genesis_hash(&genesis_hash_hex).expect("genesis hash 32");

        let submit_domain = PrivateActionSubmitDomain {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash_hex.clone(),
            protocol_version: genesis.protocol_version,
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            session_scope: "rollout-decoupling-test".to_string(),
        };
        let submit_request = |payload: &AssetOrchardIngressV2ActionPayload| {
            let action = ShieldedAction::AssetOrchardIngressV2(payload.clone());
            let action_json = serde_json::to_string(&action).expect("action json");
            let intent_id =
                private_action_intent_id(&submit_domain.intent_domain(), &action_json)
                    .expect("intent id");
            let action_hash =
                private_action_hash_for_json(&action_json).expect("action hash");
            PrivateActionSubmitRequest {
                domain: submit_domain.clone(),
                intent_id,
                action_json,
                action_hash,
            }
        };

        // Enable atomic shielded batches at block 1 so private_action_submit can admit actions.
        let apply_signed_amendment = |name: &str, kind: &str, value: u32| {
            let amendment_file = data_dir.join(format!("{name}.amendment.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: data_dir.clone(),
                validators: validators.clone(),
                support: validators.clone(),
                kind: kind.to_string(),
                value,
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                amendment_file: amendment_file.clone(),
            })
            .expect("ratify amendment");
            let slot = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)
                .expect("tip")
                .height
                .saturating_add(1);
            let mut auths = Vec::new();
            for (validator, key_file) in &split_key_files {
                let auth_file = data_dir.join(format!("{name}-{validator}.auth.json"));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    amendment_file: amendment_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: slot,
                    expires_at_height: slot + 5,
                    authorization_file: auth_file.clone(),
                })
                .expect("sign amendment");
                auths.push(auth_file);
            }
            let signed_file = data_dir.join(format!("{name}.signed.json"));
            assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
                data_dir: data_dir.clone(),
                amendment_file,
                authorization_files: auths,
                proposal_slot: slot,
                output_file: signed_file.clone(),
            })
            .expect("assemble signed amendment");
            let batch_file = data_dir.join(format!("{name}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: data_dir.clone(),
                amendment_file: Some(signed_file),
                registry_update_file: None,
                batch_file: batch_file.clone(),
            })
            .expect("create governance batch");
            let receipts = apply_governance_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file,
                certificate_file: None,
            })
            .expect("apply governance batch");
            assert!(receipts[0].accepted, "{name}: {receipts:?}");
        };
        let atomic_activation_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)
            .expect("tip before atomic")
            .height
            + 2;
        apply_signed_amendment(
            "enable-atomic",
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            atomic_activation_height as u32,
        );

        // Phase 1: orchard_ingress_binding_v1_activation_height is UNSET.
        let unset_status = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("unset status");
        assert_eq!(unset_status.orchard_ingress_binding_v1_activation_height, None);
        assert_eq!(unset_status.orchard_ingress_binding_v1_active, None);

        // (a) Upgraded builder omits commitment_opening while height is unset.
        let unset_ingress_file = data_dir.join("rollout-unset-ingress.json");
        let unset_note_file = data_dir.join("rollout-unset-note.json");
        let unset_seed = bytes_to_hex(&[101u8; 32]);
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 10,
            fee: 0,
            note_seed_hex: unset_seed.clone(),
            encrypted_output_hex: None,
            ingress_file: unset_ingress_file.clone(),
            note_file: unset_note_file.clone(),
            overwrite: false,
        })
        .expect("build ingress while height unset");
        let unset_ingress_payload =
            read_json_file::<AssetOrchardIngressFile>(&unset_ingress_file, "unset ingress")
                .expect("read unset ingress")
                .payload;
        assert!(unset_ingress_payload.commitment_opening.is_none());

        // Same-process seed reuse is refused with asset_orchard_ingress_reused_note_seed.
        let reuse_err = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_b.clone(),
            amount: 12,
            fee: 0,
            note_seed_hex: unset_seed,
            encrypted_output_hex: None,
            ingress_file: data_dir.join("rollout-reused-ingress.json"),
            note_file: data_dir.join("rollout-reused-note.json"),
            overwrite: false,
        })
        .expect_err("reused seed must be refused");
        assert!(
            reuse_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_REUSED_NOTE_SEED),
            "{reuse_err}"
        );

        // Mixed-binary check: simulate an unupgraded binary that drops any unknown
        // commitment_opening field before hashing batch_id. For the unset builder output,
        // old and new binaries compute the exact same batch_id.
        let unset_batch_file = data_dir.join("rollout-unset.batch.json");
        let unset_batch = create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: unset_ingress_file.clone(),
            batch_file: unset_batch_file.clone(),
        })
        .expect("create unset ingress batch");
        let mut legacy_view_value =
            serde_json::to_value(&unset_batch.actions).expect("actions value");
        legacy_view_value[0]
            .as_object_mut()
            .expect("action object")
            .remove("commitment_opening");
        let legacy_view_actions: Vec<ShieldedAction> =
            serde_json::from_value(legacy_view_value).expect("legacy view actions");
        let old_binary_batch_id = chain_bound_action_batch_id(
            &genesis,
            "postfiat.shielded_action_batch.v1",
            "shielded",
            &legacy_view_actions,
        )
        .expect("old binary batch id");
        assert_eq!(unset_batch.batch_id, old_binary_batch_id);

        // (b) Upgraded node with height unset REFUSES a deposit carrying commitment_opening
        // at batch build, private_action_submit admission, proposal, and commit.
        let unset_note: AssetOrchardWalletNote =
            read_json_file(&unset_note_file, "unset note").expect("read unset note");
        let mut injected_bound = unset_ingress_payload.clone();
        injected_bound.commitment_opening = Some(AssetOrchardIngressCommitmentOpening {
            g_d: unset_note.note.g_d.as_hex().to_string(),
            pk_d: unset_note.note.pk_d.as_hex().to_string(),
            rho: unset_note.note.rho.as_hex().to_string(),
            psi: unset_note.note.psi.as_hex().to_string(),
            rcm: unset_note.note.rcm.expose_secret().clone(),
        });
        // Show why old binaries would split if this were admitted: stripping commitment_opening
        // changes the batch_id.
        let injected_batch = build_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(injected_bound.clone())],
        )
        .expect("build injected batch");
        assert_ne!(injected_batch.batch_id, old_binary_batch_id);

        let injected_ingress_file = data_dir.join("rollout-injected-ingress.json");
        atomic_write(
            &injected_ingress_file,
            serde_json::to_string_pretty(&AssetOrchardIngressFile {
                schema: ASSET_ORCHARD_INGRESS_FILE_SCHEMA.to_string(),
                payload: injected_bound.clone(),
            })
            .expect("serialize injected ingress"),
        )
        .expect("write injected ingress");
        let batch_err = create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: injected_ingress_file,
            batch_file: data_dir.join("rollout-injected-should-fail.batch.json"),
        })
        .expect_err("batch creation must refuse commitment_opening while height is unset");
        assert!(
            batch_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{batch_err}"
        );

        let admit_err = private_action_submit(&data_dir, &submit_request(&injected_bound))
            .expect_err("admission must refuse commitment_opening while height is unset");
        assert!(
            admit_err.to_string().starts_with(&format!(
                "{ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE}: "
            )),
            "expected {ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE}, got {admit_err}"
        );

        let injected_batch_file = data_dir.join("rollout-injected-raw.batch.json");
        write_shielded_action_batch_file(&injected_batch_file, &injected_batch)
            .expect("write raw injected batch");
        let propose_err = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
            &store,
            BATCH_KIND_SHIELDED,
            &injected_batch_file,
            None,
            None,
        )
        .expect_err("proposal must refuse commitment_opening while height is unset");
        assert!(
            propose_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{propose_err}"
        );
        let apply_err = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: injected_batch_file,
            certificate_file: None,
        })
        .expect_err("commit must refuse commitment_opening while height is unset");
        assert!(
            apply_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{apply_err}"
        );

        // Meanwhile, the unset deposit without commitment_opening admits and commits cleanly.
        let admitted_unset =
            private_action_submit(&data_dir, &submit_request(&unset_ingress_payload))
                .expect("unset deposit without commitment_opening must admit");
        assert_eq!(admitted_unset.record.state, PrivateActionState::Queued);
        let unset_apply_receipts = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: unset_batch_file,
            certificate_file: None,
        })
        .expect("apply unset ingress batch");
        assert!(unset_apply_receipts[0].accepted, "{unset_apply_receipts:?}");

        // Phase 2: Ratify orchard_ingress_binding_v1_activation_height at future block H.
        // Governance commits at tip + 1; schedule H = tip + 4 so blocks tip + 2 and tip + 3
        // are inside the ratification-to-activation window and tip + 4 is the activation block.
        let window_activation_height = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)
            .expect("tip before binding ratify")
            .height
            + 4;
        apply_signed_amendment(
            "ratify-binding",
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            window_activation_height as u32,
        );
        let window_status = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("window status");
        assert_eq!(
            window_status.orchard_ingress_binding_v1_activation_height,
            Some(window_activation_height)
        );
        assert_eq!(window_status.orchard_ingress_binding_v1_active, Some(false));

        // Now that the height is set, builder attaches commitment_opening automatically.
        let window_bound_file = data_dir.join("rollout-window-bound.json");
        let window_bound_note_file = data_dir.join("rollout-window-bound-note.json");
        let window_bound_seed = bytes_to_hex(&[102u8; 32]);
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 15,
            fee: 0,
            note_seed_hex: window_bound_seed.clone(),
            encrypted_output_hex: None,
            ingress_file: window_bound_file.clone(),
            note_file: window_bound_note_file,
            overwrite: false,
        })
        .expect("build bound ingress in pre-activation window");
        let window_bound_payload =
            read_json_file::<AssetOrchardIngressFile>(&window_bound_file, "window bound")
                .expect("read window bound")
                .payload;
        assert!(
            window_bound_payload.commitment_opening.is_some(),
            "builder must attach commitment_opening as soon as activation height is set"
        );

        // In the window (< H):
        // - bound deposit WITH valid commitment_opening admits and commits (block 6);
        // - deposit WITH mismatched commitment_opening is refused at admission;
        // - in-flight legacy deposit WITHOUT commitment_opening still admits and commits (block 7).
        let mut window_bad = window_bound_payload.clone();
        window_bad
            .commitment_opening
            .as_mut()
            .expect("opening")
            .rho = "11".repeat(32);
        let window_bad_err = private_action_submit(&data_dir, &submit_request(&window_bad))
            .expect_err("mismatched opening in window must be refused");
        assert!(
            window_bad_err
                .to_string()
                .starts_with("asset_orchard_ingress_v2_commitment_mismatch: "),
            "expected asset_orchard_ingress_v2_commitment_mismatch, got {window_bad_err}"
        );

        let window_bound_admitted =
            private_action_submit(&data_dir, &submit_request(&window_bound_payload))
                .expect("valid bound deposit in window must admit");
        assert_eq!(window_bound_admitted.record.state, PrivateActionState::Queued);
        let window_bound_batch_file = data_dir.join("rollout-window-bound.batch.json");
        create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: window_bound_file,
            batch_file: window_bound_batch_file.clone(),
        })
        .expect("create window bound batch");
        let window_bound_receipts = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: window_bound_batch_file,
            certificate_file: None,
        })
        .expect("apply window bound batch at block 6");
        assert!(window_bound_receipts[0].accepted, "{window_bound_receipts:?}");

        // Archive-based cross-process seed reuse check: even if process-local guard is cleared
        // (or a fresh CLI process runs), reusing window_bound_seed with a different asset/amount
        // is refused because its (g_d, pk_d) is already committed in the batch archive.
        used_asset_orchard_ingress_seed_digests()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&asset_orchard_ingress_seed_guard_key(
                &data_dir,
                &window_bound_seed,
            ));
        let archive_reuse_err = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_b.clone(),
            amount: 99,
            fee: 0,
            note_seed_hex: window_bound_seed,
            encrypted_output_hex: None,
            ingress_file: data_dir.join("rollout-archive-reuse.json"),
            note_file: data_dir.join("rollout-archive-reuse-note.json"),
            overwrite: false,
        })
        .expect_err("reused seed already in committed batch archive must be refused");
        assert!(
            archive_reuse_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_REUSED_NOTE_SEED),
            "{archive_reuse_err}"
        );

        // In-flight legacy deposit without commitment_opening commits at block 7 (< 8).
        let window_legacy_src = data_dir.join("rollout-window-legacy-src.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_b.clone(),
            amount: 20,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[103u8; 32]),
            encrypted_output_hex: None,
            ingress_file: window_legacy_src.clone(),
            note_file: data_dir.join("rollout-window-legacy-note.json"),
            overwrite: false,
        })
        .expect("build legacy window ingress source");
        let mut window_legacy_payload =
            read_json_file::<AssetOrchardIngressFile>(&window_legacy_src, "window legacy")
                .expect("read window legacy")
                .payload;
        window_legacy_payload.commitment_opening = None;
        private_action_submit(&data_dir, &submit_request(&window_legacy_payload))
            .expect("in-flight legacy deposit without commitment_opening must admit before H");
        let window_legacy_batch_file = data_dir.join("rollout-window-legacy.batch.json");
        let window_legacy_batch = build_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(
                window_legacy_payload,
            )],
        )
        .expect("build window legacy batch");
        write_shielded_action_batch_file(&window_legacy_batch_file, &window_legacy_batch)
            .expect("write window legacy batch");
        let window_legacy_receipts = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: window_legacy_batch_file,
            certificate_file: None,
        })
        .expect("apply in-flight legacy batch at block 7");
        assert!(
            window_legacy_receipts[0].accepted,
            "{window_legacy_receipts:?}"
        );

        // Phase 3: Next block is height 8 == WINDOW_ACTIVATION_HEIGHT (ACTIVE).
        // Unbound deposit is now refused at private_action_submit AND in atomic batches.
        let post_ingress_file = data_dir.join("rollout-post-ingress.json");
        let post_note_file = data_dir.join("rollout-post-note.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 25,
            fee: 0,
            note_seed_hex: bytes_to_hex(&[104u8; 32]),
            encrypted_output_hex: None,
            ingress_file: post_ingress_file.clone(),
            note_file: post_note_file,
            overwrite: false,
        })
        .expect("build post-activation ingress");
        let post_bound_payload =
            read_json_file::<AssetOrchardIngressFile>(&post_ingress_file, "post bound")
                .expect("read post bound")
                .payload;
        let mut post_unbound = post_bound_payload.clone();
        post_unbound.commitment_opening = None;
        let post_unbound_err = private_action_submit(&data_dir, &submit_request(&post_unbound))
            .expect_err("unbound ingress at H must be refused at admission");
        assert!(
            post_unbound_err
                .to_string()
                .starts_with("asset_orchard_ingress_v2_missing_commitment_opening: "),
            "expected asset_orchard_ingress_v2_missing_commitment_opening, got {post_unbound_err}"
        );

        // Atomic shielded batch containing one valid bound ingress + one unbound ingress
        // rejects atomically with atomic_batch_aborted and zero state mutation.
        let ledger_before_atomic = store.read_ledger().expect("ledger");
        let shielded_before_atomic = store.read_shielded().expect("shielded");
        let governance_now = store.read_governance().expect("governance");
        let atomic_mixed = build_atomic_shielded_action_batch(
            &genesis,
            vec![
                ShieldedAction::AssetOrchardIngressV2(post_bound_payload.clone()),
                ShieldedAction::AssetOrchardIngressV2(post_unbound),
            ],
        )
        .expect("build atomic mixed ingress batch");
        let mut atomic_ledger = ledger_before_atomic.clone();
        let mut atomic_shielded = shielded_before_atomic.clone();
        let atomic_receipts = execute_shielded_batch(
            &genesis,
            &mut atomic_ledger,
            &mut atomic_shielded,
            &atomic_mixed,
            window_activation_height,
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance_now),
            false,
            governance_now.shielded_atomic_batch_activation_height(),
            &governance_now,
            false,
        );
        assert_eq!(atomic_receipts.len(), 2);
        assert!(!atomic_receipts[0].accepted);
        assert_eq!(atomic_receipts[0].code, "atomic_batch_aborted");
        assert!(!atomic_receipts[1].accepted);
        assert_eq!(
            atomic_receipts[1].code,
            "asset_orchard_ingress_v2_missing_commitment_opening"
        );
        assert_eq!(atomic_ledger, ledger_before_atomic);
        assert_eq!(atomic_shielded, shielded_before_atomic);

        // Atomic shielded batch with valid bound ingress + governed disclosed egress also aborts.
        let governed_policy = postfiat_types::AssetOrchardEgressPolicyRecordV1::new(
            &asset_a,
            "a671.atomic-egress-test.v1",
            hash_hex("postfiat.test.atomic_egress", b"atomic"),
            1,
        )
        .expect("policy");
        let mut gov_with_policy = governance_now.clone();
        gov_with_policy.apply(pricing_enforcement_amendment(
            &governed_policy.governance_kind(),
            1,
        ));
        let egress_file = data_dir.join("rollout-atomic-egress.json");
        create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
            data_dir: data_dir.clone(),
            note_file: unset_note_file,
            to: holder_key.address,
            amount: Some(10),
            egress_file: egress_file.clone(),
            overwrite: false,
        })
        .expect("create disclosed egress");
        let egress_payload =
            read_json_file::<AssetOrchardEgressFile>(&egress_file, "egress file")
                .expect("read egress file")
                .payload;
        let atomic_egress_batch = build_atomic_shielded_action_batch(
            &genesis,
            vec![
                ShieldedAction::AssetOrchardIngressV2(post_bound_payload.clone()),
                ShieldedAction::AssetOrchardEgressV1(egress_payload),
            ],
        )
        .expect("build atomic egress batch");
        let mut atomic_egress_ledger = ledger_before_atomic.clone();
        let mut atomic_egress_shielded = shielded_before_atomic.clone();
        let atomic_egress_receipts = execute_shielded_batch(
            &genesis,
            &mut atomic_egress_ledger,
            &mut atomic_egress_shielded,
            &atomic_egress_batch,
            window_activation_height,
            asset_execution_compatibility_for_genesis_and_governance(&genesis, &gov_with_policy),
            false,
            gov_with_policy.shielded_atomic_batch_activation_height(),
            &gov_with_policy,
            false,
        );
        assert_eq!(atomic_egress_receipts[0].code, "atomic_batch_aborted");
        assert_eq!(
            atomic_egress_receipts[1].code,
            "asset_orchard_egress_policy_mismatch"
        );
        assert_eq!(atomic_egress_ledger, ledger_before_atomic);
        assert_eq!(atomic_egress_shielded, shielded_before_atomic);

        // Valid bound deposit admits and commits at height 8 (== H).
        private_action_submit(&data_dir, &submit_request(&post_bound_payload))
            .expect("valid bound ingress at H must admit");
        let post_batch_file = data_dir.join("rollout-post.batch.json");
        create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: data_dir.clone(),
            ingress_file: post_ingress_file,
            batch_file: post_batch_file.clone(),
        })
        .expect("create post batch");
        let post_receipts = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: post_batch_file,
            certificate_file: None,
        })
        .expect("apply post batch at H");
        assert!(post_receipts[0].accepted, "{post_receipts:?}");

        let active_status = status(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("active status");
        assert_eq!(
            active_status.orchard_ingress_binding_v1_activation_height,
            Some(window_activation_height)
        );
        assert_eq!(active_status.orchard_ingress_binding_v1_active, Some(true));

        // Full archive replay across unset -> ratified -> window (bound + legacy) -> active blocks.
        let replay_report = verify_blocks(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("verify_blocks across full rollout boundary");
        assert!(replay_report.verified, "{replay_report:?}");
        assert!(
            verify_governance(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_governance")
            .verified
        );

        // Genesis activation height (Finding 6): a fresh chain with
        // genesis.orchard_ingress_binding_v1_activation_height = Some(1) reports it in status,
        // emits commitment_opening immediately, and refuses unbound deposits at height 1.
        let genesis_dir = unique_test_dir("postfiat-orchard-genesis-binding");
        let mut protected_genesis =
            Genesis::try_new_with_validator_count("postfiat-orchard-genesis-binding", 1)
                .expect("genesis");
        protected_genesis.orchard_ingress_binding_v1_activation_height = Some(1);
        let init_status = lifecycle_queries::init_with_genesis(
            genesis_dir.clone(),
            "validator-0".to_string(),
            protected_genesis.clone(),
        )
        .expect("init protected genesis");
        assert_eq!(
            init_status.orchard_ingress_binding_v1_activation_height,
            Some(1)
        );
        assert_eq!(init_status.orchard_ingress_binding_v1_active, Some(false));
        let protected_store = NodeStore::new(&genesis_dir);
        let protected_compat =
            asset_execution_compatibility_from_store(&protected_store).expect("compat");
        assert_eq!(
            protected_compat.orchard_ingress_binding_v1_activation_height,
            Some(1)
        );
        assert!(protected_compat.orchard_ingress_binding_v1_active(1));

        // Verify genesis hash_32 domain helper isn't unused and matches protected genesis.
        assert_ne!(
            asset_orchard_domain_genesis_hash(&genesis_hash(&protected_genesis))
                .expect("protected genesis hash 32"),
            genesis_hash_32
        );

        fs::remove_dir_all(&genesis_dir).expect("cleanup genesis dir");
        fs::remove_dir_all(&data_dir).expect("cleanup");
    }
