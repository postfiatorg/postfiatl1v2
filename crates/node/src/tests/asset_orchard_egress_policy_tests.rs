    use super::execution_actions::asset_orchard_egress_policy_refusal;
    use postfiat_privacy_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1;
    use postfiat_types::{
        AssetOrchardEgressPolicyRecordV1, AssetOrchardEgressPolicyRegistry,
        ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1,
        GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1,
    };

    const EGRESS_POLICY_ID: &str = "a666.private-egress.v1";

    fn egress_schema_hash() -> String {
        hash_hex("postfiat.test.egress_disclosure_schema", b"a666 public exit v1")
    }

    fn egress_policy_record(asset_id: &str, effective_height: u64) -> AssetOrchardEgressPolicyRecordV1 {
        AssetOrchardEgressPolicyRecordV1::new(
            asset_id,
            EGRESS_POLICY_ID,
            egress_schema_hash(),
            effective_height,
        )
        .expect("egress policy record")
    }

    /// A private egress payload whose proof fields are not real, so execution
    /// past the governed policy check stops at payload decoding.
    fn egress_policy_payload(
        asset_id: &str,
        policy_id: &str,
        disclosure_hash: &str,
    ) -> AssetOrchardPrivateEgressActionPayload {
        let tag = AssetTag::derive(asset_id).expect("asset tag");
        AssetOrchardPrivateEgressActionPayload {
            relayer: None,
            association: None,
            version: 1,
            schema: "postfiat.asset_orchard.private_egress.v1".to_string(),
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            to: address_from_public_key(&[3u8; 1952]),
            asset_id: asset_id.to_string(),
            amount: 5,
            fee: 0,
            policy_id: policy_id.to_string(),
            disclosure_hash: disclosure_hash.to_string(),
            proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.to_string(),
            circuit_id: ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1.to_string(),
            pool_domain: "11".repeat(32),
            anchor: "22".repeat(32),
            nullifier: "33".repeat(32),
            randomized_verification_key: "44".repeat(32),
            asset_tag_lo: tag.lo,
            asset_tag_hi: tag.hi,
            exit_binding_hash: "55".repeat(64),
            proof: "not-a-proof".to_string(),
            spend_authorization_signature: "66".repeat(64),
        }
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn private_egress_checks_root_recipient_before_proof() {
        let mut genesis = Genesis::new("test");
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        let mut payload = egress_policy_payload(&"11".repeat(32), "policy", "disclosure");
        assert!(validate_asset_orchard_private_egress_payload_for_genesis_with_cutover(&genesis, &payload, true).unwrap_err().to_string().contains("root account destination"));
        payload.to = postfiat_types::root_accounts::RootAddress([9;32]).to_string();
        assert!(!validate_asset_orchard_private_egress_payload_for_genesis_with_cutover(&genesis, &payload, true).unwrap_err().to_string().contains("root account destination"));
    }

    fn egress_policy_receipt(
        fixture: &PricingReadFixture,
        registry: &AssetOrchardEgressPolicyRegistry,
        payload: &AssetOrchardPrivateEgressActionPayload,
        height: u64,
    ) -> Receipt {
        let store = NodeStore::new(&fixture.data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let mut ledger = store.read_ledger().expect("ledger");
        let mut shielded = store.read_shielded().expect("shielded");
        let (ledger_before, shielded_before) = (ledger.clone(), shielded.clone());
        let receipt = execute_asset_orchard_private_egress_action(
            &mut false,
            &genesis,
            &mut ledger,
            &mut shielded,
            "egress-policy-batch",
            height,
            0,
            payload,
            registry,
            false,
            AssetExecutionCompatibility::strict(),
        );
        assert!(!receipt.accepted);
        assert_eq!(ledger, ledger_before, "a refused egress changes no ledger state");
        assert_eq!(shielded, shielded_before, "a refused egress changes no shielded state");
        receipt
    }

    fn governance_with(amendments: &[(String, u32)]) -> GovernanceState {
        let mut governance = GovernanceState::new(1);
        for (kind, value) in amendments {
            governance.apply(pricing_enforcement_amendment(kind, *value));
        }
        governance
    }

    #[test]
    fn asset_orchard_egress_policy_is_enforced_from_the_record_effective_height() {
        let fixture = pricing_read_fixture(700, |_, _| {});
        let asset = fixture.base_asset_id.clone();
        let record = egress_policy_record(&asset, 750);
        let registry = governance_with(&[(record.governance_kind(), 750)])
            .asset_orchard_egress_policy_registry();
        let governed = egress_policy_payload(&asset, EGRESS_POLICY_ID, &egress_schema_hash());
        let no_policy = AssetOrchardEgressPolicyRegistry::default();

        // Before the effective height the receipt is byte-identical to an
        // ungoverned chain for any policy and disclosure values.
        for payload in [
            governed.clone(),
            egress_policy_payload(&asset, "tnapp-owned-v3", &"0".repeat(64)),
        ] {
            let ungoverned = egress_policy_receipt(&fixture, &no_policy, &payload, 749);
            assert_eq!(ungoverned.code, "asset_orchard_private_egress_bad_payload");
            assert_eq!(
                serde_json::to_vec(&egress_policy_receipt(&fixture, &registry, &payload, 749))
                    .expect("receipt json"),
                serde_json::to_vec(&ungoverned).expect("receipt json")
            );
        }

        for height in [750, 751] {
            // The governed binding passes the policy check and reaches payload decoding.
            assert_eq!(
                egress_policy_receipt(&fixture, &registry, &governed, height).code,
                "asset_orchard_private_egress_bad_payload"
            );
            let mut tampered = egress_schema_hash();
            tampered.replace_range(0..1, if tampered.starts_with('0') { "1" } else { "0" });
            for (policy_id, disclosure_hash) in [
                ("tnapp-owned-v3", egress_schema_hash()),
                (EGRESS_POLICY_ID, tampered),
                (EGRESS_POLICY_ID, "0".repeat(96)),
                (EGRESS_POLICY_ID, "0".repeat(64)),
            ] {
                let payload = egress_policy_payload(&asset, policy_id, &disclosure_hash);
                let receipt = egress_policy_receipt(&fixture, &registry, &payload, height);
                assert_eq!(
                    receipt.code, "asset_orchard_egress_policy_mismatch",
                    "{policy_id}: {}",
                    receipt.message
                );
            }
        }
        fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
    }

    #[test]
    fn asset_orchard_egress_without_a_record_is_refused_after_the_global_activation() {
        let fixture = pricing_read_fixture(700, |_, _| {});
        let record = egress_policy_record(&fixture.base_asset_id, 750);
        let registry = governance_with(&[
            (record.governance_kind(), 750),
            (
                GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT.to_string(),
                800,
            ),
        ])
        .asset_orchard_egress_policy_registry();
        let quote = egress_policy_payload(&fixture.quote_asset_id, "anything", "anything");
        assert_eq!(
            egress_policy_receipt(&fixture, &registry, &quote, 799).code,
            "asset_orchard_private_egress_bad_payload"
        );
        for height in [800, 801] {
            assert_eq!(
                egress_policy_receipt(&fixture, &registry, &quote, height).code,
                "asset_orchard_egress_policy_not_governed"
            );
        }
        let governed =
            egress_policy_payload(&fixture.base_asset_id, EGRESS_POLICY_ID, &egress_schema_hash());
        assert_eq!(
            egress_policy_receipt(&fixture, &registry, &governed, 800).code,
            "asset_orchard_private_egress_bad_payload"
        );
        fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
    }

    #[test]
    fn asset_orchard_egress_policy_records_are_registered_by_governance() {
        let data_dir = unique_read_fixture_dir("postfiat-egress-policy-governance");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-egress-policy-governance".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 3,
        })
        .expect("init node");
        let validators = local_validator_ids(3).expect("validators");
        let asset = "ab".repeat(48);
        let apply = |name: &str, kind: String, value: u32| {
            let amendment_file = data_dir.join(format!("{name}.amendment.json"));
            ratify_governance(RatifyGovernanceOptions {
                data_dir: data_dir.clone(),
                validators: validators.clone(),
                support: validators.clone(),
                kind,
                value,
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
        let root_before = store.read_chain_tip().ok().map(|tip| tip.state_root);
        let record = egress_policy_record(&asset, 50);
        let receipts = apply("record", record.governance_kind(), 50).expect("apply record");
        assert!(receipts[0].accepted, "{receipts:?}");
        let activation = apply(
            "activation",
            GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_ACTIVATION_HEIGHT.to_string(),
            60,
        )
        .expect("apply activation");
        assert!(activation[0].accepted, "{activation:?}");
        let governance = store.read_governance().expect("governance");
        let registry = governance.asset_orchard_egress_policy_registry();
        assert_eq!(registry.records, vec![record.clone()]);
        assert_eq!(registry.activation_height, Some(60));
        assert_ne!(store.read_chain_tip().ok().map(|tip| tip.state_root), root_before);

        // A record that is already effective, or that binds an all-zero
        // schema hash, never becomes governed state.
        let too_early = apply("early", egress_policy_record(&asset, 1).governance_kind(), 1);
        let zero_hash_kind = format!(
            "{GOVERNANCE_KIND_ASSET_ORCHARD_EGRESS_POLICY_PREFIX_V1}:{asset}:{}:{EGRESS_POLICY_ID}",
            "0".repeat(96)
        );
        let zero_hash = apply("zero", zero_hash_kind, 90);
        for outcome in [too_early, zero_hash] {
            let rejected = match &outcome {
                Ok(receipts) => !receipts[0].accepted,
                Err(_) => true,
            };
            assert!(rejected, "{outcome:?}");
        }
        assert_eq!(
            store
                .read_governance()
                .expect("governance")
                .asset_orchard_egress_policy_registry()
                .records,
            vec![record]
        );
        assert_eq!(
            governance_amendment_lifecycle_rejection(
                &pricing_enforcement_amendment(&egress_policy_record(&asset, 9).governance_kind(), 9),
                9
            )
            .expect("not after the amendment block")
            .0,
            "invalid_asset_orchard_egress_policy_effective_height"
        );
        fs::remove_dir_all(&data_dir).expect("cleanup");
    }

    #[test]
    fn asset_orchard_private_egress_binding_reads_the_governed_record_consensus_enforces() {
        let fixture = pricing_read_fixture(700, |ledger, governance| {
            let base = ledger.nav_assets[0].asset_id.clone();
            let record = egress_policy_record(&base, 750);
            governance.apply(pricing_enforcement_amendment(&record.governance_kind(), 750));
        });
        let before = asset_orchard_private_egress_binding(pricing_read_options(&fixture, 749))
            .expect("binding before");
        assert_eq!(before.status, "ungoverned");
        assert!(!before.bindings[0].governed);
        let after = asset_orchard_private_egress_binding(pricing_read_options(&fixture, 750))
            .expect("binding after");
        let base = &after.bindings[0];
        assert!(base.governed);
        assert_eq!(base.policy_id.as_deref(), Some(EGRESS_POLICY_ID));
        assert_eq!(base.disclosure_hash.as_deref(), Some(egress_schema_hash().as_str()));
        assert_eq!(
            base.disclosure_schema_id.as_deref(),
            Some(ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1)
        );
        assert_eq!(base.effective_height, Some(750));
        assert!(!after.bindings[1].governed, "the quote asset has no record");
        assert_eq!(after.status, "ungoverned");

        // What the read returns is exactly what consensus accepts.
        let registry = NodeStore::new(&fixture.data_dir)
            .read_governance()
            .expect("governance")
            .asset_orchard_egress_policy_registry();
        let payload = egress_policy_payload(
            &fixture.base_asset_id,
            base.policy_id.as_deref().expect("policy"),
            base.disclosure_hash.as_deref().expect("disclosure"),
        );
        assert_eq!(asset_orchard_egress_policy_refusal(&registry, &payload, 750), None);

        let snapshot = private_pool_snapshot(PrivatePoolSnapshotOptions {
            data_dir: fixture.data_dir.clone(),
            pool_id: ASSET_ORCHARD_POOL_ID_V1.to_string(),
            address: None,
            base_asset_id: Some(fixture.base_asset_id.clone()),
            quote_asset_id: Some(fixture.quote_asset_id.clone()),
            inclusion_height: Some(750),
        })
        .expect("snapshot");
        assert_eq!(snapshot.policy_id.as_deref(), Some(EGRESS_POLICY_ID));
        assert_eq!(snapshot.disclosure_hash, Some(egress_schema_hash()));
        fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
    }

    #[test]
    fn asset_orchard_private_egress_binding_is_ok_when_both_assets_are_governed() {
        let fixture = pricing_read_fixture(700, |ledger, governance| {
            for asset_id in [
                ledger.nav_assets[0].asset_id.clone(),
                ledger
                    .asset_definitions
                    .iter()
                    .find(|asset| asset.code == "PFUSDC")
                    .expect("quote")
                    .asset_id
                    .clone(),
            ] {
                let record = egress_policy_record(&asset_id, 720);
                governance.apply(pricing_enforcement_amendment(&record.governance_kind(), 720));
            }
        });
        let report = asset_orchard_private_egress_binding(pricing_read_options(&fixture, 721))
            .expect("binding");
        assert_eq!(report.status, "ok", "{report:?}");
        assert!(report.refusal.is_none());
        assert!(report.bindings.iter().all(|binding| binding.governed));
        fs::remove_dir_all(&fixture.data_dir).expect("cleanup");
    }

    /// Serializes a JSON value with object keys sorted at every level and no
    /// whitespace, independent of serde_json's map ordering.
    fn canonical_json(value: &serde_json::Value) -> String {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                let fields: Vec<String> = keys
                    .into_iter()
                    .map(|key| {
                        format!(
                            "{}:{}",
                            serde_json::to_string(key).expect("key"),
                            canonical_json(&map[key])
                        )
                    })
                    .collect();
                format!("{{{}}}", fields.join(","))
            }
            serde_json::Value::Array(items) => format!(
                "[{}]",
                items.iter().map(canonical_json).collect::<Vec<_>>().join(",")
            ),
            other => serde_json::to_string(other).expect("scalar"),
        }
    }

    const EGRESS_DISCLOSURE_SCHEMA_HASH_V1: &str = "7a585bbd6b5682e0d4fe72bfafa7d7b2c0a19de73924429ef7b9e22c5e1dfa52be7c2de0804e7889900a8a32f9448831";

    #[test]
    fn asset_orchard_egress_disclosure_schema_hash_is_pinned() {
        let fixture = include_str!("../../tests/fixtures/private-egress-disclosure-schema-v1.json");
        let document = include_str!("../../../../docs/specs/asset-orchard-private-egress-disclosure-schema-v1.md");
        let parsed: serde_json::Value = serde_json::from_str(fixture).expect("schema json");
        assert_eq!(canonical_json(&parsed), fixture, "the fixture is the canonical document, no trailing newline");
        assert_eq!(parsed["schema_id"], ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1);
        assert_eq!(parsed["version"], 1);
        // The registry's v1 schema id is the hash domain (hash_hex: SHA3-384 of domain || 0x00 || bytes).
        let hash = hash_hex(ASSET_ORCHARD_EGRESS_DISCLOSURE_SCHEMA_ID_V1, fixture.as_bytes());
        assert_eq!(hash, EGRESS_DISCLOSURE_SCHEMA_HASH_V1);
        assert!(document.contains(&format!("**Schema hash:** `{hash}`")), "the document pins the hash");
        assert!(document.contains(fixture), "the document carries the canonical bytes");
        for (asset_id, policy_id) in [
            (
                "521c6c630bb48d4a37ab4a7bd4900dd2caa2d9e99499e452da3c7ce75b3d74b62d20e18555642bec32174498cbee5e2c",
                "a666-egress-v1",
            ),
            (
                "02c46a36eb0da3516b4d8affea8f4028ad3f36825a3e8f0e009ea9dbbbcfb3c233f6830bd5221fe2717fb6a1a7005d7b",
                "pfusdc-egress-v1",
            ),
        ] {
            let record = AssetOrchardEgressPolicyRecordV1::new(asset_id, policy_id, &hash, 1)
                .expect("proposed devnet record validates");
            assert!(record.governance_kind().len() <= 256);
            assert!(document.contains(asset_id) && document.contains(policy_id));
        }
    }

    #[test]
    fn shielded_funding_devnet2_cutover_keeps_legacy_pfeth_exits_in_history() {
        use postfiat_execution::shielded_funding::approved_tree;
        let archived = Genesis::from_json(include_str!(
            "../../testdata/pfeth-reserve-replay/genesis.json"
        )).unwrap();
        assert!(archived.shielded_funding.is_none());
        let new = Genesis::for_new_chain(&archived.chain_id, archived.validator_count);
        let mut exit = egress_policy_payload(
            "418c0dd528239758d2b684cd9fd06e066aefc5f4cc231a796a279e8cc0a31ad9e3bd474eb1c22847059300a2cce2bae2",
            "stakehub.asset_orchard.private_egress.v1",
            "disclosure",
        );
        // This fixture isolates route selection. The release replay checks the real proof.
        assert_eq!(approved_tree(&archived, "PFETH", &exit, 959), Ok(None));
        assert!(approved_tree(&archived, "pfETH", &exit, 2260).is_err());
        assert!(approved_tree(&new, "PFETH", &exit, 959).is_err());
        assert_eq!(approved_tree(&new, "OTHER", &exit, 959), Ok(None));

        let mut configured = archived.clone();
        configured.shielded_funding = Some(postfiat_types::ShieldedFundingPolicy {
            asset_id: exit.asset_id.clone(),
            association_key: [4; 32],
            venue_key: [7; 32],
            dex: "dex".into(),
            market: "ABC".into(),
        });
        assert!(approved_tree(&configured, "PFETH", &exit, 959).is_err());
        configured.shielded_funding.as_mut().unwrap().asset_id = "ff".repeat(48);
        assert!(approved_tree(&configured, "OTHER", &exit, 959).is_err());

        exit.policy_id = "shielded-funding.v1".into();
        assert!(approved_tree(&archived, "PFETH", &exit, 959).is_err());
        assert!(approved_tree(&new, "PFETH", &exit, 959).is_err());
        exit.policy_id = "stakehub.asset_orchard.private_egress.v1".into();
        exit.association = Some(postfiat_types::AssociationProof {
            root: "22".repeat(32),
            root_signature: vec![0; 64],
            proof: exit.proof.clone(),
            randomized_verification_key: String::new(),
            spend_authorization_signature: String::new(),
        });
        assert!(approved_tree(&archived, "PFETH", &exit, 959).is_err());
    }

    #[test]
    fn shielded_funding_authenticates_root_height_and_route() {
        use ed25519_dalek::{Signer, SigningKey};
        use postfiat_execution::shielded_funding::{approved_tree, association_message};
        let key = SigningKey::from_bytes(&[9; 32]);
        let mut genesis = Genesis::new("test");
        let mut p = egress_policy_payload(&"11".repeat(32), "shielded-funding.v1", "disclosure");
        genesis.shielded_funding = Some(postfiat_types::ShieldedFundingPolicy {
            asset_id: p.asset_id.clone(), association_key: key.verifying_key().to_bytes(),
            venue_key: [7; 32], dex: "dex".into(), market: "ABC".into(),
        });
        assert!(approved_tree(&genesis, "pfETH", &p, 7).is_err());
        let root = "22".repeat(32);
        p.association = Some(postfiat_types::AssociationProof {
            root_signature: key.sign(&association_message(&genesis, 7, &root)).to_bytes().to_vec(),
            root, proof: p.proof.clone(), randomized_verification_key: String::new(),
            spend_authorization_signature: String::new(),
        });
        assert!(approved_tree(&genesis, "pfETH", &p, 7).unwrap().is_some());
        assert!(approved_tree(&genesis, "pfETH", &p, 8).is_err());
        let mut shared_key = genesis.clone();
        shared_key.shielded_funding.as_mut().unwrap().venue_key = key.verifying_key().to_bytes();
        assert_eq!(
            approved_tree(&shared_key, "pfETH", &p, 7),
            Err("venue and association signers must differ")
        );
        p.association.as_mut().unwrap().root = "33".repeat(32);
        assert!(approved_tree(&genesis, "pfETH", &p, 7).is_err());
        p.asset_id = "44".repeat(32);
        assert!(approved_tree(&genesis, "pfETH", &p, 7).is_err());
    }
