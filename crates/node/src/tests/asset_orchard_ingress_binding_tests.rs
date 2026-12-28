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
        setup_two_asset_ingress_fixture_on_genesis(
            prefix, Some(pre_cutover_orchard_genesis("postfiat-local", 1)),
        )
    }

    // Recreate the pre-cutover genesis explicitly for tests of historical
    // receipts and amendments. New chain initialization now enables both gates.
    fn pre_cutover_orchard_genesis(chain_id: &str, validators: u32) -> Genesis {
        let mut genesis = Genesis::for_new_chain(chain_id, validators);
        genesis.fee_schedule_v1_activation_height = None;
        genesis.orchard_ingress_binding_v1_activation_height = None;
        genesis.asset_orchard_sound_circuits_v1_activation_height = None;
        genesis.orchard_resource_limits_v1 = false;
        genesis.inbound_proof_height = None;
        genesis.nav_authentication_height = None;
        genesis
    }

    fn legacy_deposit_genesis(chain_id: &str) -> Genesis {
        let mut genesis = pre_cutover_orchard_genesis(chain_id, 1);
        genesis.orchard_deposit_binding_v1_activation_height = None;
        genesis
    }

    fn setup_two_asset_ingress_fixture_with_genesis(
        prefix: &str,
        orchard_ingress_binding_v1_activation_height: Option<u64>,
    ) -> (
        PathBuf,
        Genesis,
        PathBuf,
        DevKeyFile,
        String,
        String,
    ) {
        setup_two_asset_ingress_fixture_on_genesis(
            prefix,
            orchard_ingress_binding_v1_activation_height.map(|height| {
                let mut custom_genesis =
                    Genesis::try_new_with_validator_count("postfiat-local", 1).expect("genesis");
                custom_genesis.orchard_ingress_binding_v1_activation_height = Some(height);
                custom_genesis
            }),
        )
    }

    /// `None` initializes a new chain; `Some` initializes exactly that genesis.
    fn setup_two_asset_ingress_fixture_on_genesis(
        prefix: &str,
        custom_genesis: Option<Genesis>,
    ) -> (
        PathBuf,
        Genesis,
        PathBuf,
        DevKeyFile,
        String,
        String,
    ) {
        let data_dir = unique_test_dir(prefix);
        if let Some(custom_genesis) = custom_genesis {
            lifecycle_queries::init_with_genesis(
                data_dir.clone(),
                "validator-0".to_string(),
                custom_genesis,
            )
            .expect("init node with custom genesis");
        } else {
            init(InitOptions {
                data_dir: data_dir.clone(),
                chain_id: "postfiat-local".to_string(),
                node_id: "validator-0".to_string(),
                validator_count: 1,
            })
            .expect("init node");
        }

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
            setup_two_asset_ingress_fixture_on_genesis(
                "postfiat-orchard-ingress-binding",
                Some(legacy_deposit_genesis("postfiat-local")),
            );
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
            note_seed_hex: Some(bytes_to_hex(&[80u8; 32])),
            encrypted_output_hex: None,
            ingress_file: unset_ingress_file.clone(),
            note_file: unset_note_file.clone(),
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
            note_seed_hex: Some(bytes_to_hex(&[81u8; 32])),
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

        for (gov, height, ingress, refusal) in [
            (
                &unset_gov,
                1,
                &honest,
                Some("asset_orchard_ingress_v2_commitment_opening_not_active"),
            ),
            (
                &active_gov,
                ACTIVATION_HEIGHT - 1,
                &unset_built.payload,
                None,
            ),
            (
                &active_gov,
                ACTIVATION_HEIGHT,
                &unset_built.payload,
                Some("asset_orchard_ingress_v2_missing_commitment_opening"),
            ),
            (&active_gov, ACTIVATION_HEIGHT, &honest, None),
        ] {
            let result = assemble_shielded_atomic_batch_for_height(
                &genesis,
                gov,
                height,
                vec![ShieldedAction::AssetOrchardIngressV2(ingress.clone())],
            );
            if let Some(code) = refusal {
                assert!(result.unwrap_err().to_string().contains(code));
            } else {
                result.unwrap();
            }
        }
        let old_batch = build_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(
                unset_built.payload.clone(),
            )],
        )
        .unwrap();
        let refreshed = reconcile_cached_issue_ingress(
            &genesis,
            &active_gov,
            ACTIVATION_HEIGHT,
            old_batch.clone(),
            &unset_note_file,
        )
        .unwrap();
        let before_ratification = reconcile_cached_issue_ingress(
            &genesis,
            &unset_gov,
            ACTIVATION_HEIGHT - 1,
            old_batch.clone(),
            &unset_note_file,
        )
        .unwrap();
        assert_eq!(before_ratification, old_batch);
        let scheduled = reconcile_cached_issue_ingress(
            &genesis,
            &active_gov,
            ACTIVATION_HEIGHT - 1,
            old_batch.clone(),
            &unset_note_file,
        )
        .unwrap();
        assert_eq!(scheduled.batch_id, refreshed.batch_id);
        assert_ne!(old_batch.batch_id, refreshed.batch_id);
        verify_shielded_action_batch_id(&genesis, &refreshed).unwrap();
        let [ShieldedAction::AssetOrchardIngressV2(bound)] = refreshed.actions.as_slice() else {
            panic!("expected bound ingress")
        };
        let mut original = bound.clone();
        assert!(original.commitment_opening.take().is_some());
        assert_eq!(original, unset_built.payload);
        assert!(reconcile_cached_issue_ingress(
            &genesis,
            &active_gov,
            ACTIVATION_HEIGHT,
            old_batch,
            &note_file
        )
        .is_err());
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
            note_seed_hex: Some(bytes_to_hex(&[91u8; 32])),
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
            note_seed_hex: Some(bytes_to_hex(&[92u8; 32])),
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
        lifecycle_queries::init_with_genesis(
            data_dir.clone(),
            "validator-0".to_string(),
            pre_cutover_orchard_genesis("postfiat-orchard-ingress-binding-gov", 3),
        )
        .expect("init node");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let validators = local_validator_ids(3).expect("validators");
        let validator_keys =
            read_validator_key_file(&data_dir.join(VALIDATOR_KEYS_FILE)).expect("validator keys");
        let split_key_files = write_split_validator_key_files(&data_dir, &validator_keys);

        let build_signed_amendment =
            |name: &str, height: u32, paused: bool| -> io::Result<(PathBuf, GovernanceAmendment)> {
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
                let signed_amendment = assemble_signed_governance_amendment(
                    GovernanceAmendmentAssembleOptions {
                        data_dir: data_dir.clone(),
                        amendment_file,
                        authorization_files: auth_files,
                        proposal_slot: slot,
                        output_file: signed_file.clone(),
                    },
                )?;
                Ok((signed_file, signed_amendment))
            };

        let build_signed_batch = |name: &str, height: u32, paused: bool| -> io::Result<PathBuf> {
            let (signed_file, _) = build_signed_amendment(name, height, paused)?;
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

        // Intra-batch two-amendment checks in ensure_orchard_ingress_binding_v1_activation_earlier
        // (while current committed height is 500):
        // - [400, 400] and [400, 450] move earlier on the first amendment but fail the second.
        // - [400, 350] moves strictly earlier on both amendments and executes cleanly.
        let (_, signed_400) = build_signed_amendment("intra-400", 400, false).expect("signed 400");
        let (_, signed_400_dup) =
            build_signed_amendment("intra-400-dup", 400, false).expect("signed 400 dup");
        let (_, signed_450) = build_signed_amendment("intra-450", 450, false).expect("signed 450");
        let (_, signed_350) = build_signed_amendment("intra-350", 350, false).expect("signed 350");
        let gov_at_500 = store.read_governance().expect("governance at 500");
        for (tag, second_amendment) in [
            ("intra-same-400-400", signed_400_dup),
            ("intra-later-400-450", signed_450),
        ] {
            let two_bad_batch = build_governance_action_batch(
                &genesis,
                vec![signed_400.clone(), second_amendment],
                Vec::new(),
            )
            .expect("build two-amendment bad batch");
            let guard_err =
                crate::execution_actions::ensure_orchard_ingress_binding_v1_activation_earlier(
                    &genesis,
                    &gov_at_500,
                    &two_bad_batch,
                )
                .expect_err("intra-batch non-earlier pair must be refused");
            assert!(
                guard_err
                    .to_string()
                    .contains("orchard_ingress_binding_v1_activation_not_earlier"),
                "{tag}: {guard_err}"
            );
            let two_bad_file = data_dir.join(format!("{tag}.batch.json"));
            write_governance_action_batch_file(&two_bad_file, &two_bad_batch)
                .expect("write two-amendment bad batch");
            let prop_err = crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
                &store,
                BATCH_KIND_GOVERNANCE,
                &two_bad_file,
                None,
                None,
            )
            .expect_err("proposal must refuse intra-batch non-earlier pair");
            assert!(
                prop_err
                    .to_string()
                    .contains("orchard_ingress_binding_v1_activation_not_earlier"),
                "{tag}: {prop_err}"
            );
            let commit_err = apply_governance_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: two_bad_file,
                certificate_file: None,
            })
            .expect_err("commit must refuse intra-batch non-earlier pair");
            assert!(
                commit_err
                    .to_string()
                    .contains("orchard_ingress_binding_v1_activation_not_earlier"),
                "{tag}: {commit_err}"
            );
        }
        let two_good_batch = build_governance_action_batch(
            &genesis,
            vec![signed_400, signed_350],
            Vec::new(),
        )
        .expect("build two-amendment earlier pair");
        crate::execution_actions::ensure_orchard_ingress_binding_v1_activation_earlier(
            &genesis,
            &gov_at_500,
            &two_good_batch,
        )
        .expect("strictly earlier intra-batch pair [400, 350] must pass");
        let mut trial_two_good = gov_at_500;
        let two_good_receipts = crate::execution_actions::execute_governance_batch_with_replay(
            &mut trial_two_good,
            None,
            Some(&genesis),
            &two_good_batch,
            2,
            false,
            &[],
            None,
        );
        assert_eq!(two_good_receipts.len(), 2);
        assert!(two_good_receipts.iter().all(|r| r.accepted), "{two_good_receipts:?}");
        assert_eq!(
            trial_two_good.orchard_ingress_binding_v1_activation_height(),
            Some(350)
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
        let gov_report = verify_governance(NodeOptions {
            data_dir: data_dir.clone(),
        })
        .expect("verify_governance after 3rd amendment");
        assert!(gov_report.verified);
        assert!(
            verify_blocks(NodeOptions {
                data_dir: data_dir.clone(),
            })
            .expect("verify_blocks after 3rd amendment")
            .verified
        );

        // Replay-bundle supersession verification (500 -> 300 -> 100) passes cleanly and
        // rejects a tampered previous_value.
        let supersession_bundle = GovernanceAmendmentReplayBundle {
            schema: "postfiat-cobalt-amendment-replay-bundle-v0".to_string(),
            ordered_amendment_count: governance.amendments.len(),
            ordered_activation_record_count: governance.amendment_activation_records.len(),
            ordered_supersession_record_count: governance.amendment_supersession_records.len(),
            ordered_rollback_record_count: governance.amendment_rollback_records.len(),
            ordered_amendments: governance.amendments.clone(),
            ordered_activation_records: governance.amendment_activation_records.clone(),
            ordered_supersession_records: governance.amendment_supersession_records.clone(),
            ordered_rollback_records: governance.amendment_rollback_records.clone(),
            final_governance: GovernanceAmendmentReplayFinalGovernance {
                active_validator_count: gov_report.active_validator_count,
                crypto_policy_version: gov_report.crypto_policy_version,
                bridge_witness_epoch: gov_report.bridge_witness_epoch,
                authority_mode: gov_report.authority_mode,
                amendment_count: gov_report.amendment_count,
                latest_amendment_id: gov_report.latest_amendment_id,
                amendment_activation_record_count: gov_report.amendment_activation_record_count,
                latest_amendment_activation_record_id: gov_report
                    .latest_amendment_activation_record_id,
                amendment_supersession_record_count: gov_report.amendment_supersession_record_count,
                latest_amendment_supersession_record_id: gov_report
                    .latest_amendment_supersession_record_id,
                amendment_rollback_record_count: gov_report.amendment_rollback_record_count,
                latest_amendment_rollback_record_id: gov_report
                    .latest_amendment_rollback_record_id,
            },
        };
        let supersession_bundle_file = data_dir.join("orchard-supersession-replay-bundle.json");
        atomic_write(
            &supersession_bundle_file,
            serde_json::to_string_pretty(&supersession_bundle).expect("serialize bundle"),
        )
        .expect("write supersession replay bundle");
        assert!(
            verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
                bundle_file: supersession_bundle_file,
            })
            .expect("verify supersession replay bundle")
            .verified
        );
        let mut tampered_supersession_bundle = supersession_bundle;
        tampered_supersession_bundle.ordered_supersession_records[1].previous_value = 500;
        let tampered_supersession_id = governance_amendment_supersession_record_id(
            &tampered_supersession_bundle.ordered_supersession_records[1],
        );
        tampered_supersession_bundle.ordered_supersession_records[1].supersession_record_id =
            tampered_supersession_id.clone();
        tampered_supersession_bundle
            .final_governance
            .latest_amendment_supersession_record_id = tampered_supersession_id;
        let tampered_supersession_file =
            data_dir.join("orchard-tampered-supersession-replay-bundle.json");
        atomic_write(
            &tampered_supersession_file,
            serde_json::to_string_pretty(&tampered_supersession_bundle)
                .expect("serialize tampered bundle"),
        )
        .expect("write tampered supersession bundle");
        let tampered_supersession_err =
            verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
                bundle_file: tampered_supersession_file,
            })
            .expect_err(
                "replay bundle verification must reject mismatched supersession previous_value",
            );
        assert!(
            tampered_supersession_err
                .to_string()
                .contains("governance amendment supersession record previous value mismatch"),
            "unexpected tampered supersession error: {tampered_supersession_err}"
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

        // Rollback-record and replay-bundle rollback verification (500 -> 300 -> 500):
        // live consensus blocks non-earlier heights, but replay-bundle rollback helpers
        // must still compute the exact replayed previous_value (300) and fail on tampering.
        let mut rollback_state = GovernanceState::new(genesis.validator_count);
        let rollback_specs = [
            (1u64, 500u32, postfiat_consensus_cobalt::GovernanceAmendmentLifecycle::immediate()),
            (2u64, 300u32, postfiat_consensus_cobalt::GovernanceAmendmentLifecycle::immediate()),
            (
                3u64,
                500u32,
                postfiat_consensus_cobalt::GovernanceAmendmentLifecycle {
                    activation_height: 1,
                    veto_until_height: 0,
                    paused: false,
                },
            ),
        ];
        for (idx, value, lifecycle) in rollback_specs {
            let amendment = postfiat_consensus_cobalt::ratify_governance_amendment_with_lifecycle(
                &cobalt_domain(&genesis),
                &EssentialSubsetConfig {
                    validators: validators.clone(),
                    quorum: validators.len(),
                },
                postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
                value,
                validators.clone(),
                lifecycle,
            )
            .expect("ratify synthetic rollback amendment");
            apply_governance_amendment_with_lifecycle_records(
                &mut rollback_state,
                amendment,
                &format!("rollback-batch-{idx}"),
                idx,
            );
        }
        let expected_rollbacks =
            crate::execution_actions::expected_governance_amendment_rollbacks_with_previous(
                genesis.validator_count,
                &rollback_state.amendments,
            );
        assert_eq!(expected_rollbacks.len(), 1);
        assert_eq!(expected_rollbacks[0].3, 300);
        assert_eq!(rollback_state.amendment_rollback_records.len(), 1);
        assert_eq!(rollback_state.amendment_rollback_records[0].previous_value, 300);
        assert_eq!(rollback_state.amendment_rollback_records[0].restored_value, 500);
        let rollback_bundle = GovernanceAmendmentReplayBundle {
            schema: "postfiat-cobalt-amendment-replay-bundle-v0".to_string(),
            ordered_amendment_count: rollback_state.amendments.len(),
            ordered_activation_record_count: rollback_state.amendment_activation_records.len(),
            ordered_supersession_record_count: rollback_state.amendment_supersession_records.len(),
            ordered_rollback_record_count: rollback_state.amendment_rollback_records.len(),
            ordered_amendments: rollback_state.amendments.clone(),
            ordered_activation_records: rollback_state.amendment_activation_records.clone(),
            ordered_supersession_records: rollback_state.amendment_supersession_records.clone(),
            ordered_rollback_records: rollback_state.amendment_rollback_records.clone(),
            final_governance: GovernanceAmendmentReplayFinalGovernance {
                active_validator_count: rollback_state.active_validator_count,
                crypto_policy_version: rollback_state.crypto_policy_version,
                bridge_witness_epoch: rollback_state.bridge_witness_epoch,
                authority_mode: rollback_state.authority_mode,
                amendment_count: rollback_state.amendments.len(),
                latest_amendment_id: rollback_state
                    .amendments
                    .last()
                    .map(|a| a.amendment_id.clone())
                    .unwrap_or_default(),
                amendment_activation_record_count: rollback_state
                    .amendment_activation_records
                    .len(),
                latest_amendment_activation_record_id: rollback_state
                    .amendment_activation_records
                    .last()
                    .map(|r| r.activation_record_id.clone())
                    .unwrap_or_default(),
                amendment_supersession_record_count: rollback_state
                    .amendment_supersession_records
                    .len(),
                latest_amendment_supersession_record_id: rollback_state
                    .amendment_supersession_records
                    .last()
                    .map(|r| r.supersession_record_id.clone())
                    .unwrap_or_default(),
                amendment_rollback_record_count: rollback_state.amendment_rollback_records.len(),
                latest_amendment_rollback_record_id: rollback_state
                    .amendment_rollback_records
                    .last()
                    .map(|r| r.rollback_record_id.clone())
                    .unwrap_or_default(),
            },
        };
        let rollback_bundle_file = data_dir.join("orchard-rollback-replay-bundle.json");
        atomic_write(
            &rollback_bundle_file,
            serde_json::to_string_pretty(&rollback_bundle).expect("serialize rollback bundle"),
        )
        .expect("write rollback replay bundle");
        assert!(
            verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
                bundle_file: rollback_bundle_file,
            })
            .expect("verify rollback replay bundle")
            .verified
        );
        let mut tampered_rollback_bundle = rollback_bundle;
        tampered_rollback_bundle.ordered_rollback_records[0].previous_value = 500;
        let tampered_rollback_id = governance_amendment_rollback_record_id(
            &tampered_rollback_bundle.ordered_rollback_records[0],
        );
        tampered_rollback_bundle.ordered_rollback_records[0].rollback_record_id =
            tampered_rollback_id.clone();
        tampered_rollback_bundle
            .final_governance
            .latest_amendment_rollback_record_id = tampered_rollback_id;
        let tampered_rollback_file = data_dir.join("orchard-tampered-rollback-replay-bundle.json");
        atomic_write(
            &tampered_rollback_file,
            serde_json::to_string_pretty(&tampered_rollback_bundle)
                .expect("serialize tampered rollback bundle"),
        )
        .expect("write tampered rollback bundle");
        let tampered_rollback_err =
            verify_governance_amendment_replay_bundle(GovernanceAmendmentReplayVerifyOptions {
                bundle_file: tampered_rollback_file,
            })
            .expect_err(
                "replay bundle verification must reject mismatched rollback previous_value",
            );
        assert!(
            tampered_rollback_err
                .to_string()
                .contains("governance amendment rollback record previous value mismatch"),
            "unexpected tampered rollback error: {tampered_rollback_err}"
        );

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
            setup_two_asset_ingress_fixture_on_genesis(
                "postfiat-orchard-r20-underflow-backstop",
                Some(legacy_deposit_genesis("postfiat-local")),
            );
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
            note_seed_hex: Some(bytes_to_hex(&[95u8; 32])),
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
            relayer: None,
            association: None,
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
            &mut false,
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
            setup_two_asset_ingress_fixture_on_genesis(
                "postfiat-orchard-rollout-decoupling",
                Some(legacy_deposit_genesis("postfiat-local")),
            );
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
        let unset_seed = bytes_to_hex(&[0xabu8; 32]);
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_a.clone(),
            amount: 10,
            fee: 0,
            note_seed_hex: Some(unset_seed.clone()),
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

        // No durable local seed index or lock file is written under data_dir.
        assert!(
            !data_dir
                .join("asset-orchard-ingress-seed-index.v1.json")
                .exists(),
            "no durable seed index file may be created under data_dir"
        );
        assert!(
            !data_dir
                .join("asset-orchard-ingress-seed-index.v1.lock")
                .exists(),
            "no durable seed index lock file may be created under data_dir"
        );

        // In-process reuse refusal (no file I/O): repeating the same seed within one process
        // is refused even when overwrite=true or asset/amount differ.
        for (tag, overwrite) in [
            ("same-seed-no-overwrite", false),
            ("same-seed-overwrite-true", true),
        ] {
            let reuse_err = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
                data_dir: data_dir.clone(),
                key_file: holder_key_file.clone(),
                asset_id: asset_b.clone(),
                amount: 12,
                fee: 0,
                note_seed_hex: Some(unset_seed.clone()),
                encrypted_output_hex: None,
                ingress_file: data_dir.join(format!("rollout-{tag}-ingress.json")),
                note_file: data_dir.join(format!("rollout-{tag}-note.json")),
                overwrite,
            })
            .expect_err("reused seed must be refused in-process even with overwrite=true");
            assert!(
                reuse_err
                    .to_string()
                    .contains(ASSET_ORCHARD_INGRESS_REUSED_NOTE_SEED),
                "{tag}: {reuse_err}"
            );
        }

        // Uppercase hex note seed containing A-F is rejected by canonical lowercase hex parsing
        // inside build_asset_orchard_wallet_note (crates/privacy_orchard/src/asset_orchard.rs).
        let uppercase_seed = unset_seed.to_ascii_uppercase();
        assert_ne!(
            uppercase_seed, unset_seed,
            "uppercase seed case must exercise actual ASCII A-F letters"
        );
        let uppercase_err = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_b.clone(),
            amount: 12,
            fee: 0,
            note_seed_hex: Some(uppercase_seed),
            encrypted_output_hex: None,
            ingress_file: data_dir.join("rollout-uppercase-seed-ingress.json"),
            note_file: data_dir.join("rollout-uppercase-seed-note.json"),
            overwrite: true,
        })
        .expect_err("uppercase hex note seed must be rejected as noncanonical_hex");
        let uppercase_err_text = uppercase_err.to_string();
        assert!(
            uppercase_err_text.contains("noncanonical_hex")
                && uppercase_err_text.contains("must be lowercase"),
            "unexpected uppercase seed error: {uppercase_err_text}"
        );

        // Default random seed generation (note_seed_hex: None) succeeds against a read-only
        // data_dir (matching pftl_swapd's ProtectSystem=strict sandbox), produces distinct notes,
        // and creates zero files inside data_dir.
        {
            struct ReadOnlyDataDirGuard {
                data_dir: PathBuf,
                out_dir: PathBuf,
            }

            impl Drop for ReadOnlyDataDirGuard {
                fn drop(&mut self) {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ =
                            fs::set_permissions(&self.data_dir, fs::Permissions::from_mode(0o755));
                    }
                    let _ = fs::remove_dir_all(&self.out_dir);
                }
            }

            let readonly_out_dir = unique_test_dir("asset_orchard_ingress_readonly_data_dir_out");
            fs::create_dir_all(&readonly_out_dir).expect("create readonly out dir");
            let _readonly_guard = ReadOnlyDataDirGuard {
                data_dir: data_dir.clone(),
                out_dir: readonly_out_dir.clone(),
            };
            let mut data_dir_entries_before: Vec<String> = fs::read_dir(&data_dir)
                .expect("list data_dir before")
                .map(|entry| {
                    entry
                        .expect("dir entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            data_dir_entries_before.sort();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&data_dir, fs::Permissions::from_mode(0o555))
                    .expect("set data_dir read-only");
            }
            let rand_ingress_a_file = readonly_out_dir.join("random-default-a-ingress.json");
            let rand_note_a_file = readonly_out_dir.join("random-default-a-note.json");
            let rand_ingress_b_file = readonly_out_dir.join("random-default-b-ingress.json");
            let rand_note_b_file = readonly_out_dir.join("random-default-b-note.json");
            let rand_a_report = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
                data_dir: data_dir.clone(),
                key_file: holder_key_file.clone(),
                asset_id: asset_a.clone(),
                amount: 10,
                fee: 0,
                note_seed_hex: None,
                encrypted_output_hex: None,
                ingress_file: rand_ingress_a_file,
                note_file: rand_note_a_file.clone(),
                overwrite: false,
            })
            .expect("default random ingress a on read-only data_dir");
            let rand_b_report = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
                data_dir: data_dir.clone(),
                key_file: holder_key_file.clone(),
                asset_id: asset_a.clone(),
                amount: 10,
                fee: 0,
                note_seed_hex: None,
                encrypted_output_hex: None,
                ingress_file: rand_ingress_b_file,
                note_file: rand_note_b_file.clone(),
                overwrite: false,
            })
            .expect("default random ingress b on read-only data_dir");
            assert_ne!(
                rand_a_report.output_commitment,
                rand_b_report.output_commitment
            );
            let rand_note_a: AssetOrchardWalletNote =
                read_json_file(&rand_note_a_file, "rand note a").expect("read rand note a");
            let rand_note_b: AssetOrchardWalletNote =
                read_json_file(&rand_note_b_file, "rand note b").expect("read rand note b");
            assert_ne!(rand_note_a.note.g_d.as_hex(), rand_note_b.note.g_d.as_hex());
            assert_ne!(
                rand_note_a.note.pk_d.as_hex(),
                rand_note_b.note.pk_d.as_hex()
            );
            let mut data_dir_entries_after: Vec<String> = fs::read_dir(&data_dir)
                .expect("list data_dir after")
                .map(|entry| {
                    entry
                        .expect("dir entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            data_dir_entries_after.sort();
            assert_eq!(
                data_dir_entries_before, data_dir_entries_after,
                "create_asset_orchard_ingress must write nothing inside data_dir"
            );
        }

        // Fresh CSPRNG note-seed helper used as default generates distinct 32-byte lowercase hex.
        let random_seed_a =
            generate_random_asset_orchard_note_seed_hex().expect("random note seed a");
        let random_seed_b =
            generate_random_asset_orchard_note_seed_hex().expect("random note seed b");
        assert_eq!(random_seed_a.len(), 64);
        assert_eq!(random_seed_b.len(), 64);
        assert!(random_seed_a
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(random_seed_a, random_seed_b);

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
        let unset_proposal_file = data_dir.join("rollout-unset.block_proposal.json");
        let unset_proposal = propose_batch(BatchProposalOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            batch_kind: Some(BATCH_KIND_SHIELDED.to_string()),
            batch_file: unset_batch_file.clone(),
            proposal_file: unset_proposal_file.clone(),
            view: None,
            timeout_certificate_file: None,
            key_file: Some(data_dir.join(VALIDATOR_KEYS_FILE)),
            validator_id: Some("validator-0".to_string()),
        })
        .expect("propose unset shielded batch");
        let vote_err = create_block_vote_with_timings(BlockVoteOptions {
            data_dir: data_dir.clone(),
            verify_block_log: true,
            key_file: data_dir.join(VALIDATOR_KEYS_FILE),
            validator_id: Some("validator-0".to_string()),
            batch_file: Some(injected_batch_file.clone()),
            proposal_file: Some(unset_proposal_file),
            timeout_certificate_file: None,
            block_height: Some(unset_proposal.block_height),
            vote_file: data_dir.join("rollout-injected-vote.json"),
        })
        .expect_err("peer block vote must refuse commitment_opening while height is unset");
        assert!(
            vote_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{vote_err}"
        );
        let apply_err = apply_shielded_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: injected_batch_file.clone(),
            certificate_file: None,
        })
        .expect_err("commit must refuse commitment_opening while height is unset");
        assert!(
            apply_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{apply_err}"
        );

        // Atomic shielded batch build and conformance (both prefix and target atomic batch)
        // refuse commitment_opening while height is unset.
        let atomic_create_err = create_shielded_atomic_batch(ShieldedAtomicBatchOptions {
            data_dir: data_dir.clone(),
            source_batch_files: vec![injected_batch_file.clone()],
            batch_file: data_dir.join("rollout-injected-atomic-create.batch.json"),
        })
        .expect_err("create_shielded_atomic_batch must refuse commitment_opening while unset");
        assert!(
            atomic_create_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{atomic_create_err}"
        );
        let unset_atomic_batch = build_atomic_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(
                unset_ingress_payload.clone(),
            )],
        )
        .expect("build unset atomic batch");
        let unset_atomic_file = data_dir.join("rollout-unset-atomic.batch.json");
        write_shielded_action_batch_file(&unset_atomic_file, &unset_atomic_batch)
            .expect("write unset atomic batch");
        let injected_atomic_batch = build_atomic_shielded_action_batch(
            &genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(injected_bound)],
        )
        .expect("build injected atomic batch");
        let injected_atomic_file = data_dir.join("rollout-injected-atomic.batch.json");
        write_shielded_action_batch_file(&injected_atomic_file, &injected_atomic_batch)
            .expect("write injected atomic batch");
        let conf_prefix_err = conformance_shielded_batch(ShieldedBatchConformanceOptions {
            data_dir: data_dir.clone(),
            prefix_batch_files: vec![injected_batch_file],
            batch_file: unset_atomic_file,
        })
        .expect_err("conformance prefix batch must refuse commitment_opening while unset");
        assert!(
            conf_prefix_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{conf_prefix_err}"
        );
        let conf_target_err = conformance_shielded_batch(ShieldedBatchConformanceOptions {
            data_dir: data_dir.clone(),
            prefix_batch_files: Vec::new(),
            batch_file: injected_atomic_file,
        })
        .expect_err("conformance target atomic batch must refuse commitment_opening while unset");
        assert!(
            conf_target_err
                .to_string()
                .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
            "{conf_target_err}"
        );

        // Negative archive-replay test (block_replay_wallet.rs:440 & 3562):
        // Construct a syntactically valid archived shielded block carrying commitment_opening
        // while orchard_ingress_binding_v1_activation_height is still unset, with authentic
        // parent_hash, block_hash, certificate_id, state_root, receipts_root, and archive entry.
        // Both verify_blocks and replay_archived_payload must fail closed with
        // asset_orchard_ingress_v2_commitment_opening_not_active.
        {
            fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
                fs::create_dir_all(dst)?;
                for entry in fs::read_dir(src)? {
                    let entry = entry?;
                    let src_path = entry.path();
                    let dst_path = dst.join(entry.file_name());
                    if entry.file_type()?.is_dir() {
                        copy_dir_recursive(&src_path, &dst_path)?;
                    } else {
                        fs::copy(&src_path, &dst_path)?;
                    }
                }
                Ok(())
            }
            let rogue_dir = unique_test_dir("postfiat-orchard-negative-replay-unset");
            copy_dir_recursive(&data_dir, &rogue_dir).expect("clone unset data_dir");
            let rogue_store = NodeStore::new(&rogue_dir);
            let rogue_lock = rogue_store
                .lock_ordered_commit()
                .expect("acquire rogue commit lock");
            let rogue_genesis = rogue_store.read_genesis().expect("rogue genesis");
            let rogue_governance = rogue_store.read_governance().expect("rogue governance");
            let mut rogue_ledger = rogue_store.read_ledger().expect("rogue ledger");
            let mut rogue_shielded = rogue_store.read_shielded().expect("rogue shielded");
            let rogue_bridge = rogue_store.read_bridge().expect("rogue bridge");
            let rogue_tip = read_chain_tip_or_reconstruct_for_genesis(&rogue_store, &rogue_genesis)
                .expect("rogue tip");
            let rogue_height = rogue_tip.height + 1;
            let (proposed_ordered_batches, ordered_history) = proposed_ordered_state(
                &rogue_store,
                &rogue_genesis,
                &rogue_governance,
                &injected_batch.batch_id,
                rogue_height,
            )
            .expect("rogue ordered state");
            let mut rogue_ordered_batches = proposed_ordered_batches;
            if ordered_history.is_none() {
                rogue_ordered_batches.pop();
            } else {
                rogue_ordered_batches.clear();
            }
            let rogue_validators =
                active_validator_ids(&rogue_governance).expect("rogue validators");
            let rogue_cert_material =
                read_commit_certificate_material(&rogue_store, &rogue_validators, None, None)
                    .expect("rogue cert material");
            let rogue_fastpay_effects =
                fastpay_pre_state_effects_for_next_block(&rogue_store, &rogue_ledger)
                    .expect("rogue fastpay effects");
            let rogue_receipts = execute_shielded_batch(
                &rogue_genesis,
                &mut rogue_ledger,
                &mut rogue_shielded,
                &injected_batch,
                rogue_height,
                asset_execution_compatibility_for_genesis_and_governance(
                    &rogue_genesis,
                    &rogue_governance,
                ),
                rogue_governance.orchard_pool_paused,
                rogue_governance.shielded_atomic_batch_activation_height(),
                &rogue_governance,
                false,
            );
            assert_eq!(
                rogue_receipts[0].code,
                ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE
            );
            let rogue_commit = prepare_ordered_commit(OrderedCommitPlan {
                genesis: &rogue_genesis,
                governance: &rogue_governance,
                ledger: &rogue_ledger,
                ordered_batches: &rogue_ordered_batches,
                ordered_history: ordered_history.as_ref(),
                shielded: &rogue_shielded,
                bridge: &rogue_bridge,
                block_height: rogue_height,
                parent_hash: rogue_tip.block_hash,
                batch_kind: "shielded",
                batch_id: &injected_batch.batch_id,
                payload: &injected_batch,
                batch_receipts: &rogue_receipts,
                archived_payload_json: None,
                validator_keys: rogue_cert_material.validator_keys.as_ref(),
                external_certificate: None,
                external_validator_registry: None,
                external_certificate_preverified: false,
                historical_replay: None,
                certificate_validators: &rogue_validators,
                fastpay_pre_state_effects: &rogue_fastpay_effects,
            })
            .expect("prepare rogue archived block");
            write_ordered_commit_with_journal_locked(
                &rogue_store,
                &rogue_lock,
                OrderedCommitWrite {
                    ledger: Some(rogue_ledger.clone()),
                    governance: None,
                    shielded: Some(rogue_shielded.clone()),
                    bridge: None,
                    commit: rogue_commit,
                    validator_registry: None,
                },
            )
            .expect("write rogue archived block");
            drop(rogue_lock);

            // 1) verify_blocks rejects the archived block at block_replay_wallet.rs:440.
            let verify_err = verify_blocks(NodeOptions {
                data_dir: rogue_dir.clone(),
            })
            .expect_err("verify_blocks must fail closed on archived unset commitment_opening");
            assert!(
                verify_err
                    .to_string()
                    .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
                "{verify_err}"
            );

            // 2) replay_archived_payload directly rejects it at block_replay_wallet.rs:3562.
            let rogue_blocks = rogue_store.read_blocks().expect("rogue blocks");
            let rogue_block = rogue_blocks.blocks.last().expect("rogue last block");
            let rogue_archive = rogue_store.read_batch_archive().expect("rogue archive");
            let rogue_entry = rogue_archive
                .batches
                .iter()
                .find(|entry| {
                    entry.batch_kind == "shielded"
                        && entry.batch_id == rogue_block.header.batch_id
                })
                .expect("rogue archive entry");
            let mut replay_gov = rogue_governance;
            let mut replay_ledger = rogue_ledger;
            let mut replay_shielded = rogue_shielded;
            let mut replay_bridge = rogue_bridge;
            let rogue_registry =
                read_validator_registry_replay_base(&rogue_store).expect("rogue registry");
            let replay_err = crate::block_replay_wallet::replay_archived_payload(
                &rogue_genesis,
                rogue_block,
                rogue_entry,
                crate::block_replay_wallet::RegistryReplayPolicy::Historical,
                crate::block_replay_wallet::ArchivedReplayState {
                    parent_numbered_count: None,
                    governance: &mut replay_gov,
                    ledger: &mut replay_ledger,
                    shielded: &mut replay_shielded,
                    bridge: &mut replay_bridge,
                    validator_registry: &rogue_registry,
                },
            )
            .expect_err("replay_archived_payload must reject archived unset commitment_opening");
            assert!(
                replay_err
                    .to_string()
                    .contains(ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE),
                "{replay_err}"
            );

            fs::remove_dir_all(&rogue_dir).expect("cleanup rogue replay dir");
        }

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
            note_seed_hex: Some(window_bound_seed),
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

        // In-flight legacy deposit without commitment_opening commits at block 7 (< 8).
        let window_legacy_src = data_dir.join("rollout-window-legacy-src.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: data_dir.clone(),
            key_file: holder_key_file.clone(),
            asset_id: asset_b.clone(),
            amount: 20,
            fee: 0,
            note_seed_hex: Some(bytes_to_hex(&[103u8; 32])),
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
            note_seed_hex: Some(bytes_to_hex(&[104u8; 32])),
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

        // Genesis activation height (`Some(1)`): a fresh chain with
        // `genesis.orchard_ingress_binding_v1_activation_height = Some(1)` reports it in
        // status and private_readiness, immediately attaches commitment_opening in
        // create_asset_orchard_ingress, refuses unbound deposits at height 1 in both
        // private_action_submit and execute_shielded_batch, executes/commits bound deposits
        // with clean verify_blocks, and refuses any later governance activation amendment
        // with orchard_ingress_binding_v1_activation_not_earlier.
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
        let genesis_readiness = crate::private_readiness_read::private_readiness_with_probe(
            PrivateReadinessOptions {
                data_dir: genesis_dir.clone(),
                pool_id: None,
                admission_switch: None,
                service: None,
            },
            &ReadinessTestVerifiers::pinned(),
        )
        .expect("genesis private_readiness");
        assert_eq!(
            genesis_readiness.orchard_ingress_binding.effective_height,
            Some(1)
        );
        assert!(genesis_readiness
            .orchard_ingress_binding
            .active_at_next_height);
        let protected_store = NodeStore::new(&genesis_dir);
        let bridge_governance = protected_store.read_governance().expect("compat");
        let protected_compat =
            asset_execution_compatibility_from_store(&protected_store, &bridge_governance).expect("compat");
        assert_eq!(
            protected_compat.orchard_ingress_binding_v1_activation_height,
            Some(1)
        );
        assert!(protected_compat.orchard_ingress_binding_v1_active(1));
        assert_ne!(
            asset_orchard_domain_genesis_hash(&genesis_hash(&protected_genesis))
                .expect("protected genesis hash 32"),
            genesis_hash_32
        );
        fs::remove_dir_all(&genesis_dir).expect("cleanup genesis dir");

        // End-to-end execution, admission, and governance refusal on a genesis `Some(1)` chain.
        let (gen_exec_dir, gen_exec_genesis, gen_holder_key_file, _, gen_asset_a, _) =
            setup_two_asset_ingress_fixture_with_genesis(
                "postfiat-orchard-genesis-binding-exec",
                Some(1),
            );
        let gen_exec_store = NodeStore::new(&gen_exec_dir);
        let gen_validators = local_validator_ids(1).expect("gen validators");
        let gen_validator_keys =
            read_validator_key_file(&gen_exec_dir.join(VALIDATOR_KEYS_FILE)).expect("gen keys");
        let gen_split_keys = write_split_validator_key_files(&gen_exec_dir, &gen_validator_keys);
        let gen_submit_domain = PrivateActionSubmitDomain {
            chain_id: gen_exec_genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&gen_exec_genesis),
            protocol_version: gen_exec_genesis.protocol_version,
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            session_scope: "genesis-some-1-test".to_string(),
        };
        let gen_submit_request = |payload: &AssetOrchardIngressV2ActionPayload| {
            let action = ShieldedAction::AssetOrchardIngressV2(payload.clone());
            let action_json = serde_json::to_string(&action).expect("gen action json");
            let intent_id =
                private_action_intent_id(&gen_submit_domain.intent_domain(), &action_json)
                    .expect("gen intent id");
            let action_hash =
                private_action_hash_for_json(&action_json).expect("gen action hash");
            PrivateActionSubmitRequest {
                domain: gen_submit_domain.clone(),
                intent_id,
                action_json,
                action_hash,
            }
        };
        let build_gen_gov_batch = |name: &str, kind: &str, value: u32| -> PathBuf {
            let amendment_file = gen_exec_dir.join(format!("{name}.amendment.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: gen_exec_dir.clone(),
                validators: gen_validators.clone(),
                support: gen_validators.clone(),
                kind: kind.to_string(),
                value,
                activation_height: 0,
                veto_until_height: 0,
                paused: false,
                amendment_file: amendment_file.clone(),
            })
            .expect("ratify gen amendment");
            let slot = read_chain_tip_or_reconstruct_for_genesis(&gen_exec_store, &gen_exec_genesis)
                .expect("gen tip")
                .height
                .saturating_add(1);
            let mut auths = Vec::new();
            for (validator, key_file) in &gen_split_keys {
                let auth_file = gen_exec_dir.join(format!("{name}-{validator}.auth.json"));
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: gen_exec_dir.clone(),
                    amendment_file: amendment_file.clone(),
                    validator: validator.clone(),
                    validator_key_file: key_file.clone(),
                    proposal_slot: slot,
                    expires_at_height: slot + 5,
                    authorization_file: auth_file.clone(),
                })
                .expect("sign gen amendment");
                auths.push(auth_file);
            }
            let signed_file = gen_exec_dir.join(format!("{name}.signed.json"));
            assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
                data_dir: gen_exec_dir.clone(),
                amendment_file,
                authorization_files: auths,
                proposal_slot: slot,
                output_file: signed_file.clone(),
            })
            .expect("assemble gen amendment");
            let batch_file = gen_exec_dir.join(format!("{name}.batch.json"));
            create_governance_batch(GovernanceBatchOptions {
                data_dir: gen_exec_dir.clone(),
                amendment_file: Some(signed_file),
                registry_update_file: None,
                batch_file: batch_file.clone(),
            })
            .expect("create gen gov batch");
            batch_file
        };
        // Enable atomic shielded batches so private_action_submit can run.
        let gen_atomic_height =
            read_chain_tip_or_reconstruct_for_genesis(&gen_exec_store, &gen_exec_genesis)
                .expect("gen tip before atomic")
                .height
                + 2;
        let gen_atomic_batch = build_gen_gov_batch(
            "gen-enable-atomic",
            GOVERNANCE_KIND_SHIELDED_ATOMIC_BATCH_ACTIVATION_HEIGHT,
            gen_atomic_height as u32,
        );
        let gen_atomic_receipts = apply_governance_batch(ApplyBatchOptions {
            data_dir: gen_exec_dir.clone(),
            batch_file: gen_atomic_batch,
            certificate_file: None,
        })
        .expect("apply gen atomic batch");
        assert!(gen_atomic_receipts[0].accepted);

        // 1) Builder immediately emits commitment_opening with zero governance ratification.
        let gen_ingress_file = gen_exec_dir.join("gen-bound-ingress.json");
        let gen_note_file = gen_exec_dir.join("gen-bound-note.json");
        create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
            data_dir: gen_exec_dir.clone(),
            key_file: gen_holder_key_file,
            asset_id: gen_asset_a,
            amount: 33,
            fee: 0,
            note_seed_hex: Some(bytes_to_hex(&[107u8; 32])),
            encrypted_output_hex: None,
            ingress_file: gen_ingress_file.clone(),
            note_file: gen_note_file,
            overwrite: false,
        })
        .expect("create genesis-protected ingress");
        let gen_bound_payload =
            read_json_file::<AssetOrchardIngressFile>(&gen_ingress_file, "gen bound ingress")
                .expect("read gen bound ingress")
                .payload;
        assert!(
            gen_bound_payload.commitment_opening.is_some(),
            "genesis Some(1) chain must emit commitment_opening immediately"
        );

        // 2) Unbound deposit is refused at height 1 in execute_shielded_batch AND at admission.
        let mut gen_unbound_payload = gen_bound_payload.clone();
        gen_unbound_payload.commitment_opening = None;
        let gen_unbound_admit_err =
            private_action_submit(&gen_exec_dir, &gen_submit_request(&gen_unbound_payload))
                .expect_err("unbound deposit on genesis Some(1) chain must be refused at admission");
        assert!(
            gen_unbound_admit_err
                .to_string()
                .starts_with("asset_orchard_ingress_v2_missing_commitment_opening: "),
            "{gen_unbound_admit_err}"
        );
        let gen_unbound_batch = build_shielded_action_batch(
            &gen_exec_genesis,
            vec![ShieldedAction::AssetOrchardIngressV2(gen_unbound_payload)],
        )
        .expect("build gen unbound batch");
        let gen_ledger_before = gen_exec_store.read_ledger().expect("gen ledger");
        let gen_shielded_before = gen_exec_store.read_shielded().expect("gen shielded");
        let gen_gov_now = gen_exec_store.read_governance().expect("gen gov");
        let mut trial_gen_ledger = gen_ledger_before.clone();
        let mut trial_gen_shielded = gen_shielded_before.clone();
        let height_one_receipts = execute_shielded_batch(
            &gen_exec_genesis,
            &mut trial_gen_ledger,
            &mut trial_gen_shielded,
            &gen_unbound_batch,
            1,
            asset_execution_compatibility_for_genesis_and_governance(
                &gen_exec_genesis,
                &gen_gov_now,
            ),
            false,
            gen_gov_now.shielded_atomic_batch_activation_height(),
            &gen_gov_now,
            false,
        );
        assert!(!height_one_receipts[0].accepted);
        assert_eq!(
            height_one_receipts[0].code,
            "asset_orchard_ingress_v2_missing_commitment_opening"
        );
        assert_eq!(trial_gen_ledger, gen_ledger_before);
        assert_eq!(trial_gen_shielded, gen_shielded_before);

        // 3) Valid bound deposit admits, executes, commits, and verifies cleanly.
        let gen_admitted =
            private_action_submit(&gen_exec_dir, &gen_submit_request(&gen_bound_payload))
                .expect("bound deposit on genesis Some(1) chain must admit");
        assert_eq!(gen_admitted.record.state, PrivateActionState::Queued);
        let gen_batch_file = gen_exec_dir.join("gen-bound.batch.json");
        create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
            data_dir: gen_exec_dir.clone(),
            ingress_file: gen_ingress_file,
            batch_file: gen_batch_file.clone(),
        })
        .expect("create gen bound batch");
        let gen_commit_receipts = apply_shielded_batch(ApplyBatchOptions {
            data_dir: gen_exec_dir.clone(),
            batch_file: gen_batch_file,
            certificate_file: None,
        })
        .expect("apply gen bound batch");
        assert!(gen_commit_receipts[0].accepted, "{gen_commit_receipts:?}");
        let gen_status_after = status(NodeOptions {
            data_dir: gen_exec_dir.clone(),
        })
        .expect("gen status after commit");
        assert_eq!(
            gen_status_after.orchard_ingress_binding_v1_activation_height,
            Some(1)
        );
        assert_eq!(
            gen_status_after.orchard_ingress_binding_v1_active,
            Some(true)
        );
        assert!(
            verify_blocks(NodeOptions {
                data_dir: gen_exec_dir.clone(),
            })
            .expect("verify_blocks on genesis Some(1) chain")
            .verified
        );

        // 4) Governance ratification of any later height against genesis Some(1) is refused
        // at proposal and commit with orchard_ingress_binding_v1_activation_not_earlier.
        let gen_later_gov_batch = build_gen_gov_batch(
            "gen-later-50",
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            50,
        );
        let gen_gov_propose_err =
            crate::mempool_proposals::build_ordered_batch_proposal_with_timings(
                &gen_exec_store,
                BATCH_KIND_GOVERNANCE,
                &gen_later_gov_batch,
                None,
                None,
            )
            .expect_err("proposal must refuse later height on genesis Some(1) chain");
        assert!(
            gen_gov_propose_err
                .to_string()
                .contains("orchard_ingress_binding_v1_activation_not_earlier"),
            "{gen_gov_propose_err}"
        );
        let gen_gov_apply_err = apply_governance_batch(ApplyBatchOptions {
            data_dir: gen_exec_dir.clone(),
            batch_file: gen_later_gov_batch,
            certificate_file: None,
        })
        .expect_err("commit must refuse later height on genesis Some(1) chain");
        assert!(
            gen_gov_apply_err
                .to_string()
                .contains("orchard_ingress_binding_v1_activation_not_earlier"),
            "{gen_gov_apply_err}"
        );

        fs::remove_dir_all(&gen_exec_dir).expect("cleanup genesis exec dir");
        fs::remove_dir_all(&data_dir).expect("cleanup");
    }
