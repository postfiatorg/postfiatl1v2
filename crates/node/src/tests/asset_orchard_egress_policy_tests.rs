    
    use postfiat_privacy_orchard::ASSET_ORCHARD_PRIVATE_EGRESS_CIRCUIT_ID_V1;
    use postfiat_types::AssetOrchardEgressPolicyRecordV1;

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
