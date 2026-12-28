    

    use super::*;

    fn test_domain() -> CobaltDomain {
        CobaltDomain {
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
            protocol_version: 1,
        }
    }

    fn registry_entry(node_id: &str, public_key_hex: &str, active: bool) -> ValidatorRegistryEntry {
        ValidatorRegistryEntry {
            node_id: node_id.to_string(),
            algorithm_id: "ML-DSA-65".to_string(),
            public_key_hex: public_key_hex.to_string(),
            active,
        }
    }

    fn root(byte: char) -> String {
        std::iter::repeat_n(byte, 96).collect()
    }

    #[test]
    fn governance_accepts_only_canonical_vault_bridge_route_authority_kinds() {
        assert!(validate_amendment_kind(
            GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT
        )
        .is_ok());
        let canonical = format!(
            "{GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1}:{}:{}",
            root('a'),
            root('b')
        );
        assert!(validate_amendment_kind(&canonical).is_ok());
        assert!(validate_amendment_value(&canonical, 1).is_ok());
        let bound = format!("{canonical}:arc-bootstrap-v2:{}", root('c'));
        assert!(validate_amendment_kind(&bound).is_ok());
        assert!(validate_amendment_value(&bound, 1).is_ok());
        for suffix in [root('C'), "cc".to_string(), format!("{}:extra", root('c'))] {
            assert!(validate_amendment_kind(&format!("{canonical}:arc-bootstrap-v2:{suffix}")).is_err());
        }

        for malformed in [
            format!("{GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1}:{}", root('a')),
            format!(
                "{GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1}:{}:{}",
                root('A'),
                root('b')
            ),
            format!(
                "{GOVERNANCE_VAULT_BRIDGE_ROUTE_KIND_PREFIX_V1}:{}:{}",
                "aa",
                root('b')
            ),
        ] {
            assert!(validate_amendment_kind(&malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn ratifies_crypto_policy_and_bridge_witness_epoch() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);

        let crypto_policy = ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_CRYPTO_POLICY,
            2,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .expect("ratify crypto policy");
        assert_eq!(crypto_policy.kind, GOVERNANCE_KIND_CRYPTO_POLICY);
        assert_eq!(crypto_policy.value, 2);
        verify_governance_amendment(&domain, &crypto_policy).expect("verify crypto policy");

        let bridge_epoch = ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH,
            7,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .expect("ratify bridge witness epoch");
        assert_eq!(bridge_epoch.kind, GOVERNANCE_KIND_BRIDGE_WITNESS_EPOCH);
        assert_eq!(bridge_epoch.value, 7);
        verify_governance_amendment(&domain, &bridge_epoch).expect("verify bridge epoch");

        assert_ne!(crypto_policy.instance_id, bridge_epoch.instance_id);
        assert_ne!(crypto_policy.amendment_id, bridge_epoch.amendment_id);
    }

    #[test]
    fn fastswap_bootstrap_governance_kind_is_exact_hash_bound() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let support = vec!["validator-0".to_string(), "validator-1".to_string()];
        let kind = format!(
            "{}{}",
            FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
            "ab".repeat(48)
        );
        let amendment = ratify_governance_amendment(
            &domain,
            &config,
            &kind,
            FASTSWAP_SCHEMA_VERSION_V1,
            support.clone(),
        )
        .expect("ratify FastSwap bootstrap binding");
        verify_governance_amendment(&domain, &amendment)
            .expect("verify FastSwap bootstrap binding");

        assert!(ratify_governance_amendment(
            &domain,
            &config,
            &format!(
                "{}{}",
                FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
                "AB".repeat(48)
            ),
            FASTSWAP_SCHEMA_VERSION_V1,
            support.clone(),
        )
        .is_err());
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            &format!(
                "{}{}",
                FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
                "ab".repeat(47)
            ),
            FASTSWAP_SCHEMA_VERSION_V1,
            support.clone(),
        )
        .is_err());
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            &kind,
            FASTSWAP_SCHEMA_VERSION_V1 + 1,
            support,
        )
        .is_err());

        let fastpay_kind = format!(
            "{}{}",
            FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
            "cd".repeat(48)
        );
        let fastpay = ratify_governance_amendment(
            &domain,
            &config,
            &fastpay_kind,
            FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .expect("ratify FastPay recovery payload binding");
        verify_governance_amendment(&domain, &fastpay)
            .expect("verify FastPay recovery payload binding");
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            &format!(
                "{}{}",
                FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1,
                "CD".repeat(48)
            ),
            FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .is_err());
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            &fastpay_kind,
            FASTPAY_RECOVERY_GOVERNANCE_VERSION_V1 + 1,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .is_err());
    }

    #[test]
    fn ratifies_atomic_swap_activation_and_boolean_pause_values() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let support = vec!["validator-0".to_string(), "validator-1".to_string()];

        let activation = ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            512,
            support.clone(),
        )
        .expect("ratify atomic swap activation");
        verify_governance_amendment(&domain, &activation).expect("verify activation");
        for value in [0, 1] {
            let pause = ratify_governance_amendment(
                &domain,
                &config,
                GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE,
                value,
                support.clone(),
            )
            .expect("ratify atomic swap pause value");
            verify_governance_amendment(&domain, &pause).expect("verify pause");
        }
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_ATOMIC_SWAP_PAUSE,
            2,
            support.clone(),
        )
        .is_err());
        assert!(ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT,
            0,
            support,
        )
        .is_err());
    }

    #[test]
    fn ratifies_recipient_fee_and_memo_activation_heights() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let support = vec!["validator-0".to_string(), "validator-1".to_string()];
        for kind in [
            GOVERNANCE_KIND_RECIPIENT_FORMAT_ACTIVATION_HEIGHT,
            GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT,
            GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_RECIPIENT_FORMAT_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FEE_SCHEDULE_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_DEX_FILL_BUDGET_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_DEX_LIMIT_PRICE_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_PRUNING_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_REDEMPTION_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_FASTPAY_STRICT_VOTES_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ARBITRUM_BRIDGE_RETIREMENT_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_PFUSDC_ARC_RECOVERY_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_VAULT_BRIDGE_DEPOSIT_LIVENESS_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
        ] {
            let activation =
                ratify_governance_amendment(&domain, &config, kind, 4096, support.clone())
                    .expect("ratify activation height");
            verify_governance_amendment(&domain, &activation).expect("verify activation");
            assert!(
                ratify_governance_amendment(&domain, &config, kind, 0, support.clone()).is_err(),
                "{kind} must reject a zero activation height"
            );
        }
    }

    #[test]
    fn governance_amendment_lifecycle_metadata_is_bound() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let support = vec!["validator-0".to_string(), "validator-1".to_string()];
        let lifecycle = GovernanceAmendmentLifecycle {
            activation_height: 8,
            veto_until_height: 7,
            paused: false,
        };
        let delayed = ratify_governance_amendment_with_lifecycle(
            &domain,
            &config,
            GOVERNANCE_KIND_CRYPTO_POLICY,
            3,
            support.clone(),
            lifecycle,
        )
        .expect("ratify delayed amendment");
        assert_eq!(delayed.activation_height, 8);
        assert_eq!(delayed.veto_until_height, 7);
        assert!(!delayed.paused);
        verify_governance_amendment(&domain, &delayed).expect("verify delayed amendment");

        let immediate = ratify_governance_amendment(
            &domain,
            &config,
            GOVERNANCE_KIND_CRYPTO_POLICY,
            3,
            support.clone(),
        )
        .expect("ratify immediate amendment");
        assert_ne!(delayed.instance_id, immediate.instance_id);
        assert_ne!(delayed.amendment_id, immediate.amendment_id);

        let mut tampered = delayed.clone();
        tampered.activation_height += 1;
        let error = verify_governance_amendment(&domain, &tampered)
            .expect_err("tampered activation height should fail");
        assert!(error.contains("governance amendment instance mismatch"));

        let paused = ratify_governance_amendment_with_lifecycle(
            &domain,
            &config,
            GOVERNANCE_KIND_CRYPTO_POLICY,
            4,
            support.clone(),
            GovernanceAmendmentLifecycle {
                activation_height: 10,
                veto_until_height: 9,
                paused: true,
            },
        )
        .expect("ratify paused amendment with lifecycle metadata");
        assert!(paused.paused);
        verify_governance_amendment(&domain, &paused).expect("verify paused amendment");

        assert!(ratify_governance_amendment_with_lifecycle(
            &domain,
            &config,
            GOVERNANCE_KIND_CRYPTO_POLICY,
            5,
            support,
            GovernanceAmendmentLifecycle {
                activation_height: 0,
                veto_until_height: 0,
                paused: true,
            },
        )
        .is_err());
    }

    #[test]
    fn rejects_insufficient_support() {
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let error = ratify_validator_set_amendment(
            &test_domain(),
            &config,
            2,
            vec!["validator-0".to_string()],
        )
        .expect_err("should reject");

        assert!(error.contains("insufficient support"));
    }

    #[test]
    fn certificate_tracks_sorted_unique_votes() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-1".to_string(),
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let (_proposal, certificate, support) = certify_validator_set(
            &domain,
            &config,
            2,
            vec![
                "validator-1".to_string(),
                "outsider".to_string(),
                "validator-0".to_string(),
                "validator-1".to_string(),
            ],
        )
        .expect("certify");

        assert_eq!(
            support,
            vec!["validator-0".to_string(), "validator-1".to_string()]
        );
        assert_eq!(certificate.votes.len(), 2);
        assert_eq!(certificate.votes[0].validator, "validator-0");
        assert_eq!(certificate.votes[1].validator, "validator-1");
        assert_eq!(certificate.chain_id, domain.chain_id);
        assert_eq!(certificate.genesis_hash, domain.genesis_hash);
        assert_eq!(certificate.protocol_version, domain.protocol_version);
        assert!(!certificate.certificate_id.is_empty());
    }

    #[test]
    fn rejects_malformed_essential_subset_config() {
        let domain = test_domain();
        let support = vec!["validator-0".to_string()];
        let cases = [
            EssentialSubsetConfig {
                validators: Vec::new(),
                quorum: 0,
            },
            EssentialSubsetConfig {
                validators: vec!["validator-0".to_string()],
                quorum: 0,
            },
            EssentialSubsetConfig {
                validators: vec!["validator-0".to_string()],
                quorum: 2,
            },
            EssentialSubsetConfig {
                validators: vec!["validator-1".to_string(), "validator-0".to_string()],
                quorum: 1,
            },
            EssentialSubsetConfig {
                validators: vec!["validator-0".to_string(), "validator-0".to_string()],
                quorum: 1,
            },
            EssentialSubsetConfig {
                validators: vec![" ".to_string()],
                quorum: 1,
            },
        ];

        for config in cases {
            assert!(
                ratify_validator_set_amendment(&domain, &config, 1, support.clone()).is_err(),
                "malformed config should fail: {config:?}"
            );
        }
    }

    #[test]
    fn verifies_certificate_backed_amendment_and_rejects_tampering() {
        let domain = test_domain();
        let config = EssentialSubsetConfig::all_of(vec![
            "validator-0".to_string(),
            "validator-1".to_string(),
        ]);
        let amendment = ratify_validator_set_amendment(
            &domain,
            &config,
            2,
            vec!["validator-0".to_string(), "validator-1".to_string()],
        )
        .expect("ratify");

        verify_governance_amendment(&domain, &amendment).expect("verify original amendment");

        let mut bad_vote = amendment.clone();
        bad_vote.votes[0].vote_id = "tampered-vote".to_string();
        let vote_error = verify_governance_amendment(&domain, &bad_vote)
            .expect_err("tampered vote id should fail");
        assert!(vote_error.contains("vote id mismatch"), "{vote_error}");

        let mut bad_certificate = amendment.clone();
        bad_certificate.certificate_id = "tampered-certificate".to_string();
        let certificate_error = verify_governance_amendment(&domain, &bad_certificate)
            .expect_err("tampered certificate should fail");
        assert!(
            certificate_error.contains("certificate mismatch"),
            "{certificate_error}"
        );

        let mut bad_support = amendment;
        bad_support.support.reverse();
        let support_error = verify_governance_amendment(&domain, &bad_support)
            .expect_err("unsorted support should fail");
        assert!(
            support_error.contains("support must be sorted unique"),
            "{support_error}"
        );
    }

    #[test]
    fn certifies_validator_registry_update_and_rejects_tampering() {
        let domain = test_domain();
        let config = EssentialSubsetConfig {
            validators: vec![
                "validator-0".to_string(),
                "validator-1".to_string(),
                "validator-2".to_string(),
            ],
            quorum: 2,
        };
        let request = ValidatorRegistryUpdateRequest {
            activation_height: 12,
            previous_registry_root: root('0'),
            new_registry_root: root('1'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: vec![
                "validator-0".to_string(),
                "validator-1".to_string(),
                "validator-2".to_string(),
            ],
            new_validators: vec![
                "validator-0".to_string(),
                "validator-1".to_string(),
                "validator-2".to_string(),
                "validator-3".to_string(),
            ],
            operation: VALIDATOR_REGISTRY_OP_ADMIT.to_string(),
            subject_node_id: "validator-3".to_string(),
            previous_record: None,
            new_record: Some(registry_entry("validator-3", "ab12", true)),
        };

        let update = certify_validator_registry_update(
            &domain,
            &config,
            request,
            vec![
                "validator-2".to_string(),
                "validator-0".to_string(),
                "outsider".to_string(),
            ],
        )
        .expect("certify registry update");

        assert_eq!(update.schema, VALIDATOR_REGISTRY_UPDATE_SCHEMA);
        assert_eq!(update.operation, VALIDATOR_REGISTRY_OP_ADMIT);
        assert_eq!(update.proposer, "validator-0");
        assert_eq!(
            update.support,
            vec!["validator-0".to_string(), "validator-2".to_string()]
        );
        assert_eq!(update.votes.len(), 2);
        assert!(!update.instance_id.is_empty());
        assert!(!update.proposal_id.is_empty());
        assert!(!update.certificate_id.is_empty());
        assert!(!update.update_id.is_empty());
        verify_validator_registry_update(&domain, &update).expect("verify registry update");

        let mut bad_root = update.clone();
        bad_root.new_registry_root = root('2');
        let root_error = verify_validator_registry_update(&domain, &bad_root)
            .expect_err("tampered root should fail");
        assert!(
            root_error.contains("instance mismatch") || root_error.contains("id mismatch"),
            "{root_error}"
        );

        let mut bad_vote = update.clone();
        bad_vote.votes[0].vote_id = "tampered-vote".to_string();
        let vote_error = verify_validator_registry_update(&domain, &bad_vote)
            .expect_err("tampered vote should fail");
        assert!(vote_error.contains("vote id mismatch"), "{vote_error}");

        let mut bad_support = update;
        bad_support.support.reverse();
        let support_error = verify_validator_registry_update(&domain, &bad_support)
            .expect_err("unsorted support should fail");
        assert!(
            support_error.contains("support must be sorted unique"),
            "{support_error}"
        );
    }

    #[test]
    fn validates_registry_update_lifecycle_shapes() {
        let domain = test_domain();
        let config = EssentialSubsetConfig {
            validators: vec!["validator-0".to_string(), "validator-1".to_string()],
            quorum: 2,
        };
        let support = config.validators.clone();

        let rotate = ValidatorRegistryUpdateRequest {
            activation_height: 7,
            previous_registry_root: root('a'),
            new_registry_root: root('b'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: config.validators.clone(),
            new_validators: config.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", true)),
            new_record: Some(registry_entry("validator-1", "cd34", true)),
        };
        let update = certify_validator_registry_update(&domain, &config, rotate, support.clone())
            .expect("valid key rotation");
        verify_validator_registry_update(&domain, &update).expect("verify key rotation");

        let inactive_config = EssentialSubsetConfig {
            validators: vec!["validator-0".to_string(), "validator-2".to_string()],
            quorum: 2,
        };
        let inactive_support = inactive_config.validators.clone();
        let inactive_rotate = ValidatorRegistryUpdateRequest {
            activation_height: 8,
            previous_registry_root: root('b'),
            new_registry_root: root('c'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: inactive_config.validators.clone(),
            new_validators: inactive_config.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", false)),
            new_record: Some(registry_entry("validator-1", "cd34", false)),
        };
        let inactive_update = certify_validator_registry_update(
            &domain,
            &inactive_config,
            inactive_rotate,
            inactive_support.clone(),
        )
        .expect("valid inactive key rotation");
        verify_validator_registry_update(&domain, &inactive_update)
            .expect("verify inactive key rotation");

        let inactive_rotate_with_scope = ValidatorRegistryUpdateRequest {
            activation_height: 8,
            previous_registry_root: root('b'),
            new_registry_root: root('c'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: config.validators.clone(),
            new_validators: config.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", false)),
            new_record: Some(registry_entry("validator-1", "cd34", false)),
        };
        let inactive_scope_error = certify_validator_registry_update(
            &domain,
            &config,
            inactive_rotate_with_scope,
            support.clone(),
        )
        .expect_err("inactive key rotation cannot keep subject in active scope");
        assert!(
            inactive_scope_error.contains("subject unexpectedly present"),
            "{inactive_scope_error}"
        );

        let rotate_and_reactivate = ValidatorRegistryUpdateRequest {
            activation_height: 8,
            previous_registry_root: root('b'),
            new_registry_root: root('c'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: inactive_config.validators.clone(),
            new_validators: config.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", false)),
            new_record: Some(registry_entry("validator-1", "cd34", true)),
        };
        let status_error = certify_validator_registry_update(
            &domain,
            &config,
            rotate_and_reactivate,
            inactive_support,
        )
        .expect_err("key rotation cannot also reactivate");
        assert!(
            status_error.contains("cannot change active status"),
            "{status_error}"
        );

        let unchanged_key = ValidatorRegistryUpdateRequest {
            activation_height: 7,
            previous_registry_root: root('a'),
            new_registry_root: root('b'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: config.validators.clone(),
            new_validators: config.validators.clone(),
            operation: VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", true)),
            new_record: Some(registry_entry("validator-1", "ab12", true)),
        };
        let error =
            certify_validator_registry_update(&domain, &config, unchanged_key, support.clone())
                .expect_err("unchanged key should fail");
        assert!(error.contains("must change public key"), "{error}");

        let malformed_root = ValidatorRegistryUpdateRequest {
            activation_height: 7,
            previous_registry_root: "not-a-root".to_string(),
            new_registry_root: root('b'),
            previous_trust_graph_root: None,
            new_trust_graph_root: None,
            trust_graph_transition_id: None,
            previous_validators: config.validators.clone(),
            new_validators: vec!["validator-0".to_string()],
            operation: VALIDATOR_REGISTRY_OP_REMOVE.to_string(),
            subject_node_id: "validator-1".to_string(),
            previous_record: Some(registry_entry("validator-1", "ab12", true)),
            new_record: None,
        };
        let error = certify_validator_registry_update(&domain, &config, malformed_root, support)
            .expect_err("malformed root should fail");
        assert!(error.contains("roots must be"), "{error}");
    }

    include!("solana_exit_first_release_cases.rs");

    /// `first_release_cases::outcomes()` run on origin/main a720cc80f, the live first release.
    const FIRST_RELEASE_GOLDEN: [(&str, &str); 7] = [
        (
            "close_5_of_6",
            "Solana exit decision requires the scheduled release and unanimous governance",
        ),
        (
            "close_6_of_6",
            "accepted",
        ),
        (
            "paid_5_of_6",
            "Solana exit decision requires the scheduled release and unanimous governance",
        ),
        (
            "open_5_of_6",
            "Solana exit decision requires the scheduled release and unanimous governance",
        ),
        (
            "retire_5_of_6",
            "Solana exit decision requires the scheduled release and unanimous governance",
        ),
        (
            "min_withdrawal_6_of_6",
            "unsupported governance amendment kind `solana_exit_min_withdrawal:300000`",
        ),
        (
            "min_withdrawal_5_of_6",
            "unsupported governance amendment kind `solana_exit_min_withdrawal:300000`",
        ),
    ];

    fn golden() -> Vec<(&'static str, String)> {
        FIRST_RELEASE_GOLDEN.iter().map(|(n, v)| (*n, v.to_string())).collect()
    }

    #[test]
    fn unset_second_release_checks_decisions_exactly_as_the_first_release() {
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        assert_eq!(first_release_cases::outcomes(), golden());
    }

    #[test]
    fn second_release_decision_quorum_starts_at_its_height() {
        // The cases activate at 1900: a second release at 1901 has not started.
        postfiat_types::solana_exit::set_second_release_for_tests(Some(1901));
        assert_eq!(first_release_cases::outcomes(), golden());
        postfiat_types::solana_exit::set_second_release_for_tests(Some(1900));
        let second = first_release_cases::outcomes();
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        let verdict = |name: &str| second.iter().find(|(n, _)| *n == name).unwrap().1.clone();
        for name in ["close_5_of_6", "paid_5_of_6", "open_5_of_6", "close_6_of_6"] {
            assert_eq!(verdict(name), "accepted", "{name}");
        }
        assert_eq!(
            verdict("retire_5_of_6"),
            "Solana exit decision requires the scheduled release and its governance quorum"
        );
        // The minimum kind is known now; these copies fail only their signed-kind binding.
        for name in ["min_withdrawal_6_of_6", "min_withdrawal_5_of_6"] {
            assert!(!verdict(name).contains("unsupported governance amendment kind"), "{name}");
        }
    }

    #[test]
    fn solana_exit_refund_kind_is_signable_only_under_the_second_release() {
        let validators: Vec<String> = (0..6).map(|i| format!("validator-{i}")).collect();
        let config = EssentialSubsetConfig { validators: validators.clone(), quorum: 5 };
        let domain = CobaltDomain {
            chain_id: "postfiat-wan-devnet-2".into(),
            genesis_hash: "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9".into(),
            protocol_version: 1,
        };
        let kind = format!(
            "{}{}:473300000:{}",
            postfiat_types::solana_exit::REFUND,
            "ab".repeat(48),
            "cd".repeat(64)
        );
        let ratify = |height| {
            let lifecycle = GovernanceAmendmentLifecycle {
                activation_height: height,
                ..GovernanceAmendmentLifecycle::immediate()
            };
            ratify_governance_amendment_with_lifecycle(&domain, &config, &kind, 1, validators[..5].to_vec(), lifecycle)
                .map(|_| ())
        };
        let unknown = Err(format!("unsupported governance amendment kind `{kind}`"));
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        assert_eq!(ratify(1900), unknown);
        postfiat_types::solana_exit::set_second_release_for_tests(Some(1900));
        assert_eq!(ratify(1899), unknown);
        assert_eq!(ratify(1900), Ok(()));
        // The production table: from 1890 on the WAN chain, never on a chain without an entry.
        postfiat_types::solana_exit::use_second_release_table_for_tests();
        assert_eq!(ratify(1889), unknown);
        assert_eq!(ratify(1890), Ok(()));
        let other = CobaltDomain { chain_id: "postfiat-local-devnet".into(), ..domain.clone() };
        let lifecycle = GovernanceAmendmentLifecycle { activation_height: 1900, ..GovernanceAmendmentLifecycle::immediate() };
        assert_eq!(
            ratify_governance_amendment_with_lifecycle(&other, &config, &kind, 1, validators[..5].to_vec(), lifecycle)
                .map(|_| ()),
            unknown
        );
        postfiat_types::solana_exit::set_second_release_for_tests(None);
    }

    #[test]
    fn solana_exit_minimum_kind_is_signable_only_under_the_second_release() {
        let validators: Vec<String> = (0..6).map(|i| format!("validator-{i}")).collect();
        let config = EssentialSubsetConfig { validators: validators.clone(), quorum: 5 };
        let domain = CobaltDomain {
            chain_id: "postfiat-wan-devnet-2".into(),
            genesis_hash: "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9".into(),
            protocol_version: 1,
        };
        let kind = "solana_exit_min_withdrawal:300000";
        let ratify = |height| {
            let lifecycle = GovernanceAmendmentLifecycle {
                activation_height: height,
                ..GovernanceAmendmentLifecycle::immediate()
            };
            ratify_governance_amendment_with_lifecycle(&domain, &config, kind, 1, validators[..5].to_vec(), lifecycle)
                .map(|_| ())
        };
        let unknown = Err(format!("unsupported governance amendment kind `{kind}`"));
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        assert_eq!(ratify(1900), unknown);
        postfiat_types::solana_exit::set_second_release_for_tests(Some(1900));
        assert_eq!(ratify(1899), unknown);
        assert_eq!(ratify(1900), Ok(()));
        // The production table: from 1890 on the WAN chain, never on a chain without an entry.
        postfiat_types::solana_exit::use_second_release_table_for_tests();
        assert_eq!(ratify(1889), unknown);
        assert_eq!(ratify(1890), Ok(()));
        let other = CobaltDomain { chain_id: "postfiat-local-devnet".into(), ..domain.clone() };
        let lifecycle = GovernanceAmendmentLifecycle { activation_height: 1900, ..GovernanceAmendmentLifecycle::immediate() };
        assert_eq!(
            ratify_governance_amendment_with_lifecycle(&other, &config, kind, 1, validators[..5].to_vec(), lifecycle)
                .map(|_| ()),
            unknown
        );
        postfiat_types::solana_exit::set_second_release_for_tests(None);
    }


    #[test]
    fn bridge_quorum_ratification_recognizes_gates_and_validates_bound_weights() {
        let config = EssentialSubsetConfig::all_of(vec!["validator-0".into()]);
        let ratify = |kind, value| ratify_governance_amendment(
            &test_domain(), &config, kind, value, config.validators.clone(),
        );
        let kind = format!("bridge_quorum_v2:{}:{}", root('a'), "ff".repeat(64));
        for k in [
            postfiat_types::GOVERNANCE_KIND_BRIDGE_QUORUM_POLICY_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_BRIDGE_CANCEL_V2_ACTIVATION_HEIGHT,
            postfiat_types::GOVERNANCE_KIND_NAVCOIN_OVERLAY_GUARDRAILS_V1_ACTIVATION_HEIGHT,
            &kind,
        ] {
            assert_eq!(ratify(k, 12).unwrap().kind, k);
        }
        assert_eq!(ratify(&kind, 0).unwrap_err(), postfiat_types::INVALID_BRIDGE_QUORUM_V2_BINDING);
        assert!(ratify(&kind.replace("ff", "00"), 1).is_err());
    }

    #[test]
    fn voting_rule2_policy_quorum_uses_inclusion_height() {
        use postfiat_types::{solana_exit as exit, validator_profile::POLICY_RELEASE_FOR_TESTS};
        let domain = test_domain();
        let ids: Vec<_> = (0..6).map(|i| format!("validator-{i}")).collect();
        exit::set_first_release_for_tests(Some(1));
        exit::set_second_release_for_tests(None);
        POLICY_RELEASE_FOR_TESTS.set(Some(10));
        for activation_height in [9, 10, 11] {
            for quorum in [5, 6] {
                let a = ratify_governance_amendment_with_lifecycle(
                    &domain,
                    &EssentialSubsetConfig { validators: ids.clone(), quorum },
                    exit::CLOSE,
                    1,
                    ids[..quorum].to_vec(),
                    GovernanceAmendmentLifecycle {
                        activation_height,
                        ..GovernanceAmendmentLifecycle::immediate()
                    },
                ).unwrap();
                for height in [9, 10, 11] {
                    let result = verify_governance_amendment_at(&domain, &a, height);
                    assert_eq!(result.is_ok(), quorum == if height < 10 { 6 } else { 5 },
                        "block={height}, activation={activation_height}, quorum={quorum}: {result:?}");
                }
            }
        }
        POLICY_RELEASE_FOR_TESTS.set(None);
        exit::set_first_release_for_tests(None);
        exit::use_second_release_table_for_tests();
    }
