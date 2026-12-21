use super::*;

include!("atomic_swap_type_tests.rs");
include!("atomic_swap_batch_tests.rs");
include!("pfusdc_tier4_type_tests.rs");
include!("pfusdc_arc_type_tests.rs");
include!("genesis_registry_tests.rs");
include!("external_lane_type_tests.rs");
include!("external_lane_export_type_tests.rs");
include!("external_lane_egress_type_tests.rs");

#[test]
fn genesis_round_trip() {
    let genesis = Genesis::new("postfiat-local");
    let json = genesis.to_json().expect("serialize genesis");
    let parsed = Genesis::from_json(&json).expect("parse genesis");
    assert_eq!(genesis, parsed);
}

#[test]
fn genesis_round_trip_preserves_validator_count() {
    let genesis =
        Genesis::try_new_with_validator_count("postfiat-local", 4).expect("valid genesis");
    let json = genesis.to_json().expect("serialize genesis");
    let parsed = Genesis::from_json(&json).expect("parse genesis");
    assert_eq!(genesis, parsed);
    assert_eq!(4, parsed.validator_count);
    assert!(Genesis::try_new_with_validator_count("postfiat-local", 0).is_err());
}

#[test]
fn genesis_bridge_verification_activation_height_is_backward_compatible() {
    let genesis = Genesis::new("postfiat-local");
    let json = genesis.to_json().expect("serialize genesis");
    assert!(json.contains("\"replicated_state_v2_activation_height\": 0"));
    assert!(json.contains("\"native_supply_atoms\": 1000000000"));
    assert!(!json.contains("bridge_verification_activation_height"));

    let legacy_json =
            "{\n  \"chain_id\": \"postfiat-local\",\n  \"protocol_version\": 1,\n  \"validator_count\": 1\n}\n";
    let parsed = Genesis::from_json(legacy_json).expect("parse legacy genesis");
    assert_eq!(parsed.replicated_state_v2_activation_height, None);
    assert_eq!(parsed.native_supply_atoms, None);
    assert_eq!(
        parsed.expected_native_supply_atoms(),
        GENESIS_NATIVE_SUPPLY_ATOMS
    );
    assert_eq!(parsed.bridge_verification_activation_height, None);
    assert_eq!(parsed.orchard_aware_bridge_claim_activation_height, None);
    assert_eq!(parsed.atomic_swap_activation_height, None);
    assert_eq!(parsed.consensus_v2_activation_height, None);

    let mut activated = Genesis::new("postfiat-local");
    activated.bridge_verification_activation_height = Some(300);
    let json = activated.to_json().expect("serialize activated genesis");
    assert!(json.contains("\"bridge_verification_activation_height\": 300"));
    let parsed = Genesis::from_json(&json).expect("parse activated genesis");
    assert_eq!(parsed.bridge_verification_activation_height, Some(300));

    let mut orchard_aware = Genesis::new("postfiat-local");
    orchard_aware.orchard_aware_bridge_claim_activation_height = Some(901);
    let json = orchard_aware
        .to_json()
        .expect("serialize Orchard-aware claim activation genesis");
    assert!(json.contains("\"orchard_aware_bridge_claim_activation_height\": 901"));
    let parsed = Genesis::from_json(&json).expect("parse Orchard-aware activation genesis");
    assert_eq!(
        parsed.orchard_aware_bridge_claim_activation_height,
        Some(901)
    );

    let mut source_series = Genesis::new("postfiat-local");
    source_series.pfusdc_source_series_activation_height = Some(904);
    let json = source_series
        .to_json()
        .expect("serialize source-series activation genesis");
    assert!(json.contains("\"pfusdc_source_series_activation_height\": 904"));
    let parsed = Genesis::from_json(&json).expect("parse source-series activation genesis");
    assert_eq!(parsed.pfusdc_source_series_activation_height, Some(904));

    let mut atomic = Genesis::new("postfiat-local");
    atomic.atomic_swap_activation_height = Some(512);
    let json = atomic
        .to_json()
        .expect("serialize atomic activation genesis");
    assert!(json.contains("\"atomic_swap_activation_height\": 512"));
    let parsed = Genesis::from_json(&json).expect("parse atomic activation genesis");
    assert_eq!(parsed.atomic_swap_activation_height, Some(512));

    let mut consensus_v2 = Genesis::new("postfiat-local");
    consensus_v2.consensus_v2_activation_height = Some(900);
    let json = consensus_v2
        .to_json()
        .expect("serialize consensus v2 activation genesis");
    assert!(json.contains("\"consensus_v2_activation_height\": 900"));
    let parsed = Genesis::from_json(&json).expect("parse consensus v2 activation genesis");
    assert_eq!(parsed.consensus_v2_activation_height, Some(900));
}

#[test]
fn pfusdc_source_series_identity_binds_every_governed_source_field() {
    let base = pfusdc_source_series_id(
        "postfiat-wan-devnet-2",
        &"11".repeat(48),
        1,
        &format!("0x{}", "22".repeat(20)),
        &format!("0x{}", "33".repeat(20)),
        6,
        &"44".repeat(48),
    )
    .expect("source series");
    assert_eq!(base.len(), 96);
    let changed_epoch = pfusdc_source_series_id(
        "postfiat-wan-devnet-2",
        &"11".repeat(48),
        1,
        &format!("0x{}", "22".repeat(20)),
        &format!("0x{}", "33".repeat(20)),
        7,
        &"44".repeat(48),
    )
    .expect("changed series");
    assert_ne!(base, changed_epoch);

    let family = AssetDefinition::new(
        "postfiat-wan-devnet-2",
        "pf1111111111111111111111111111111111111111",
        "PFUSDC",
        1,
        6,
    )
    .expect("family asset");
    let bucket_id = vault_bridge_bucket_id(
        &family.asset_id,
        "erc20_bridge_vault:1:0x2222222222222222222222222222222222222222:0x3333333333333333333333333333333333333333",
        &"44".repeat(48),
    )
    .expect("bucket id");
    let source_asset = AssetDefinition::new_source_series(
        &family,
        base.clone(),
        bucket_id.clone(),
        "pfUSDC · source epoch 6",
    )
    .expect("source-series asset");
    assert_eq!(source_asset.asset_id, base);
    assert_eq!(source_asset.asset_family_id, family.asset_id);
    assert_eq!(source_asset.source_bucket_id, bucket_id);
    source_asset
        .validate_for_chain("postfiat-wan-devnet-2")
        .expect("source-series asset validates");
}

#[test]
fn genesis_validation_rejects_malformed_domain_fields() {
    assert!(Genesis::try_new(" ").is_err());
    assert!(Genesis::try_new(" postfiat-local").is_err());
    assert!(Genesis::try_new("postfiat-local\n").is_err());

    let mut zero_protocol = Genesis::new("postfiat-local");
    zero_protocol.protocol_version = 0;
    assert!(zero_protocol.validate().is_err());

    let mut zero_validators = Genesis::new("postfiat-local");
    zero_validators.validator_count = 0;
    assert!(zero_validators.validate().is_err());

    let mut zero_native_supply = Genesis::new("postfiat-local");
    zero_native_supply.native_supply_atoms = Some(0);
    assert!(zero_native_supply.validate().is_err());

    let mainnet_supply = Genesis::new("postfiat-mainnet")
        .with_native_supply_atoms(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS);
    mainnet_supply
        .validate()
        .expect("100B PFT genesis native supply validates");
    assert_eq!(
        mainnet_supply.expected_native_supply_atoms(),
        MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS
    );
    assert_eq!(
        mainnet_supply.genesis_faucet_balance_atoms(),
        Ok(MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS)
    );
    let mainnet_json = mainnet_supply.to_json().expect("serialize 100B genesis");
    assert!(mainnet_json.contains("\"native_supply_atoms\": 100000000000000000"));
    assert_eq!(
        Genesis::from_json(&mainnet_json).expect("parse 100B genesis"),
        mainnet_supply
    );

    let mut zero_consensus_v2_activation = Genesis::new("postfiat-local");
    zero_consensus_v2_activation.consensus_v2_activation_height = Some(0);
    assert!(zero_consensus_v2_activation.validate().is_err());

    let invalid_json =
        "{\n  \"chain_id\": \" \",\n  \"protocol_version\": 1,\n  \"validator_count\": 1\n}\n";
    assert!(Genesis::from_json(invalid_json).is_err());
}

#[test]
fn genesis_from_json_rejects_trailing_numeric_garbage() {
    let invalid_json = "{\n  \"chain_id\": \"postfiat-local\",\n  \"protocol_version\": 1xxx,\n  \"validator_count\": 1\n}\n";
    assert!(Genesis::from_json(invalid_json).is_err());
}

#[test]
fn node_state_from_json_decodes_escaped_strings_strictly() {
    let json = "{\n  \"node_id\": \"validator-\\\"0\\\"\",\n  \"status\": \"running\\\\ready\",\n  \"last_run_unix\": 7\n}\n";
    let parsed = NodeState::from_json(json).expect("parse escaped node state");

    assert_eq!("validator-\"0\"", parsed.node_id);
    assert_eq!("running\\ready", parsed.status);

    let invalid_json =
            "{\n  \"node_id\": \"validator-0\",\n  \"status\": \"running\",\n  \"last_run_unix\": 7xxx\n}\n";
    assert!(NodeState::from_json(invalid_json).is_err());
}

#[test]
fn status_report_to_json_uses_strict_json_escaping() {
    let report = StatusReport {
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
            protocol_version: 1,
            rpc_schema: "postfiat-local-rpc-v1".to_string(),
            build_git_revision: "test-revision".to_string(),
            build_profile: "test".to_string(),
            active_nav_profiles: Vec::new(),
            deployment_manifest_sha256: None,
            deployment_manifest_verified: false,
            deployment_validator_id: None,
            deployment_service_artifacts: Vec::new(),
            deployment_runtime_artifacts: None,
            validator_count: 1,
            node_id: "validator-\u{0008}-0".to_string(),
            status: "running\u{000c}ready".to_string(),
            last_run_unix: 7,
            state_root: "root".to_string(),
            block_height: 1,
            block_tip_hash: "tip".to_string(),
            block_tip_time_ms: None,
            compact_vote_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            clock_warning: None,
            late_vote_window_ms: None,
            mempool_pending: 0,
            storage: None,
            fastpay_committee: None,
            orchard_delivery_hash: None,
            orchard_deposit_binding_v1_activation_height: None,
            orchard_deposit_binding_v1_active: None,
            orchard_ingress_binding_v1_activation_height: None,
            orchard_ingress_binding_v1_active: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_active: None,
        };
    let json = report.to_json().expect("serialize status report");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid status JSON");

    assert_eq!(parsed["node_id"], "validator-\u{0008}-0");
    assert_eq!(parsed["status"], "running\u{000c}ready");
    assert!(parsed.get("orchard_delivery_hash").is_none());
    assert!(parsed
        .get("orchard_deposit_binding_v1_activation_height")
        .is_none());
    assert!(parsed.get("orchard_deposit_binding_v1_active").is_none());
    assert!(parsed
        .get("orchard_ingress_binding_v1_activation_height")
        .is_none());
    assert!(parsed.get("orchard_ingress_binding_v1_active").is_none());
}

#[test]
fn issued_asset_id_is_deterministic_and_domain_separated() {
    let issuer = "pfissuer000000000000000000000000000000000";
    let asset_id = issued_asset_id("postfiat-local", issuer, "USD", 1).expect("asset id");
    assert_eq!(
            "7eb4ab19c010edff936edcff5e4e8c04300d15e1751c102ab91fcec8ac3e0c49738c877dcde38c473050c2d68ecff45f",
            asset_id
        );
    assert_eq!(ISSUED_ASSET_ID_HEX_LEN, asset_id.len());
    assert_ne!(
        asset_id,
        issued_asset_id("postfiat-local", issuer, "USD", 2).expect("versioned id")
    );
    assert_ne!(
        asset_id,
        issued_asset_id("postfiat-other", issuer, "USD", 1).expect("chain id")
    );

    assert!(issued_asset_id("postfiat-local", issuer, " ", 1).is_err());
    assert!(issued_asset_id("postfiat-local", issuer, "A".repeat(33).as_str(), 1).is_err());
    assert!(issued_asset_id("postfiat-local", issuer, "USD", 0).is_err());
}

#[test]
fn pfeth_asset_id_is_deterministic_and_uses_the_nine_decimal_definition() {
    let issuer = "pf23d8831301aa1cce6fdd7bf4a2db2aead1619ba8";
    let asset_id = pfeth_asset_id("postfiat-wan-devnet-2", issuer).expect("pfETH asset id");
    assert_eq!(
        asset_id,
        "629f1ba8f36963662d6e36243aea85627787cd72d41a9e92c5f01b60e3e68c1b951af771d16780bf13c4036b8d2a4996"
    );
    let definition = AssetDefinition::new(
        "postfiat-wan-devnet-2",
        issuer,
        PFETH_ASSET_CODE,
        PFETH_ASSET_VERSION,
        PFETH_ASSET_PRECISION,
    )
    .expect("pfETH definition");
    assert_eq!(definition.asset_id, asset_id);
    assert_eq!(WETH_WEI_PER_PFETH_ATOM, 1_000_000_000);
}

#[test]
fn asset_definition_and_trustline_validate_deterministic_ids() {
    let chain_id = "postfiat-local";
    let issuer = "pfissuer000000000000000000000000000000000";
    let holder = "pfholder00000000000000000000000000000000";
    let mut asset = AssetDefinition::new(chain_id, issuer, "USD", 1, 6).expect("asset");
    asset.display_name = "US Dollar".to_string();
    asset.max_supply = Some(1_000_000);
    asset.requires_authorization = true;
    asset.validate_for_chain(chain_id).expect("valid asset");
    assert_eq!(
            "7eb4ab19c010edff936edcff5e4e8c04300d15e1751c102ab91fcec8ac3e0c49738c877dcde38c473050c2d68ecff45f",
            asset.asset_id
        );

    let line =
        TrustLine::new(holder, issuer, asset.asset_id.clone(), 5_000, 10).expect("trustline");
    assert_eq!(
            "64311431d94bbfe26b4652a620a0fac3f41ed5b288e5e2d1899a9aa5dd88babbb0cbe7f3e9f688e74f55818da3d51bd4",
            line.trustline_id
        );
    assert_eq!(TRUSTLINE_ID_HEX_LEN, line.trustline_id.len());

    let ledger = LedgerState::new_with_assets(Vec::new(), vec![asset], vec![line]);
    ledger
        .validate_asset_state(chain_id)
        .expect("valid asset ledger state");
}

#[test]
fn ledger_asset_state_rejects_duplicates_and_missing_assets() {
    let chain_id = "postfiat-local";
    let issuer = "pfissuer000000000000000000000000000000000";
    let holder = "pfholder00000000000000000000000000000000";
    let asset = AssetDefinition::new(chain_id, issuer, "USD", 1, 6).expect("asset");
    let line =
        TrustLine::new(holder, issuer, asset.asset_id.clone(), 5_000, 10).expect("trustline");

    let duplicate_assets =
        LedgerState::new_with_assets(Vec::new(), vec![asset.clone(), asset.clone()], Vec::new());
    assert!(duplicate_assets.validate_asset_state(chain_id).is_err());

    let duplicate_lines =
        LedgerState::new_with_assets(Vec::new(), vec![asset.clone()], vec![line.clone(), line]);
    assert!(duplicate_lines.validate_asset_state(chain_id).is_err());

    let missing_asset_line = TrustLine::new(
        holder,
        issuer,
        "a".repeat(ISSUED_ASSET_ID_HEX_LEN),
        5_000,
        10,
    )
    .expect("syntactically valid trustline");
    let missing_asset =
        LedgerState::new_with_assets(Vec::new(), vec![asset], vec![missing_asset_line]);
    assert!(missing_asset.validate_asset_state(chain_id).is_err());
}

#[test]
fn nft_id_and_state_validate_metadata_bounds_and_indexes() {
    let chain_id = "postfiat-local";
    let issuer = "pfissuer000000000000000000000000000000000";
    let owner = "pfowner0000000000000000000000000000000000";
    let collection_id = "ART-2026";
    let metadata_hash = "ab".repeat(32);
    let mut nft = NftDefinition::new(
        chain_id,
        issuer,
        collection_id,
        42,
        owner,
        metadata_hash.clone(),
    )
    .expect("nft");
    nft.metadata_uri = "ipfs://bafybeigdyrzt".to_string();
    nft.flags = NFT_FLAG_TRANSFERABLE | NFT_FLAG_ISSUER_BURNABLE;
    nft.validate_for_chain(chain_id).expect("valid nft");
    assert_eq!(
            "1eab659bd92b86f52685ef5159fcceb9e54ed3e1ccde671c95c1dc21bc55360d61db50a3b666c001f710a018d0c0df31",
            nft.nft_id
        );
    assert_eq!(NFT_ID_HEX_LEN, nft.nft_id.len());
    assert_ne!(
        nft.nft_id,
        nft_id(chain_id, issuer, collection_id, 43).expect("different serial")
    );
    assert_ne!(
        nft.nft_id,
        nft_id("postfiat-other", issuer, collection_id, 42).expect("different chain")
    );
    assert_eq!(
            serde_json::to_string(&nft).expect("serialize nft"),
            format!(
                "{{\"nft_id\":\"{}\",\"issuer\":\"{}\",\"collection_id\":\"{}\",\"serial\":42,\"owner\":\"{}\",\"metadata_hash\":\"{}\",\"metadata_uri\":\"ipfs://bafybeigdyrzt\",\"flags\":3}}",
                nft.nft_id, issuer, collection_id, owner, metadata_hash
            )
        );

    let ledger = LedgerState::new_with_nfts(Vec::new(), vec![nft.clone()]);
    ledger
        .validate_nft_state(chain_id)
        .expect("valid nft ledger state");
    assert!(ledger.nft(&nft.nft_id).is_some());
    let indexes = ledger.nft_indexes(chain_id).expect("nft indexes");
    assert_eq!(
        indexes.by_owner.get(owner).expect("owner index"),
        &vec![nft.nft_id.clone()]
    );
    assert_eq!(
        indexes.by_issuer.get(issuer).expect("issuer index"),
        &vec![nft.nft_id.clone()]
    );
    assert_eq!(
        indexes
            .by_collection
            .get(collection_id)
            .expect("collection index"),
        &vec![nft.nft_id.clone()]
    );

    let mut burned = nft.clone();
    burned.burned = true;
    let burned_ledger = LedgerState::new_with_nfts(Vec::new(), vec![burned]);
    let burned_indexes = burned_ledger.nft_indexes(chain_id).expect("burned indexes");
    assert!(!burned_indexes.by_owner.contains_key(owner));
    assert_eq!(
        burned_indexes
            .by_issuer
            .get(issuer)
            .expect("issuer keeps burned"),
        &vec![nft.nft_id]
    );
}

#[test]
fn ledger_nft_state_rejects_duplicates_and_malformed_metadata() {
    let chain_id = "postfiat-local";
    let issuer = "pfissuer000000000000000000000000000000000";
    let owner = "pfowner0000000000000000000000000000000000";
    let metadata_hash = "cd".repeat(32);
    let nft =
        NftDefinition::new(chain_id, issuer, "COLLECT", 1, owner, metadata_hash).expect("nft");

    let duplicate = LedgerState::new_with_nfts(Vec::new(), vec![nft.clone(), nft.clone()]);
    assert!(duplicate.validate_nft_state(chain_id).is_err());

    let mut wrong_id = nft.clone();
    wrong_id.nft_id = "a".repeat(NFT_ID_HEX_LEN);
    assert!(wrong_id.validate_for_chain(chain_id).is_err());

    let mut uppercase_hash = nft.clone();
    uppercase_hash.metadata_hash = "AB".repeat(32);
    assert!(uppercase_hash.validate().is_err());

    let mut long_uri = nft.clone();
    long_uri.metadata_uri = "u".repeat(MAX_NFT_METADATA_URI_BYTES + 1);
    assert!(long_uri.validate().is_err());

    let mut unsupported_flags = nft.clone();
    unsupported_flags.flags = NFT_ALLOWED_FLAGS | 0x8000_0000;
    assert!(unsupported_flags.validate().is_err());

    let mut unsupported_collection_flags = nft.clone();
    unsupported_collection_flags.collection_flags = NFT_COLLECTION_ALLOWED_FLAGS | 0x8000_0000;
    assert!(unsupported_collection_flags.validate().is_err());

    let mut collection_policy_a = nft.clone();
    collection_policy_a.collection_flags = NFT_COLLECTION_FLAG_TRANSFER_LOCKED;
    let mut collection_policy_b =
        NftDefinition::new(chain_id, issuer, "COLLECT", 2, owner, "aa").expect("nft");
    collection_policy_b.collection_flags = NFT_COLLECTION_FLAG_BURN_LOCKED;
    let mismatched_collection_policy =
        LedgerState::new_with_nfts(Vec::new(), vec![collection_policy_a, collection_policy_b]);
    assert!(mismatched_collection_policy
        .validate_nft_state(chain_id)
        .is_err());

    assert!(NftDefinition::new(chain_id, issuer, "C".repeat(65), 1, owner, "aa").is_err());
    assert!(NftDefinition::new(chain_id, issuer, "COLLECT", 0, owner, "aa").is_err());
    assert!(NftDefinition::new(chain_id, issuer, "COLLECT", 1, owner, "").is_err());
}

#[test]
fn offer_id_and_state_validate_assets_and_indexes() {
    let chain_id = "postfiat-local";
    let owner = "pfowner0000000000000000000000000000000000";
    let issuer = "pfissuer000000000000000000000000000000000";
    let asset = AssetDefinition::new(chain_id, issuer, "USD", 1, 6).expect("asset");
    let offer = Offer::new(
        chain_id,
        owner,
        11,
        "PFT",
        125,
        asset.asset_id.clone(),
        50,
        9,
        25,
    )
    .expect("offer");
    assert_eq!(OFFER_ID_HEX_LEN, offer.offer_id.len());
    assert_ne!(
        offer.offer_id,
        offer_id(chain_id, owner, 12).expect("different sequence")
    );
    assert_ne!(
        offer.offer_id,
        offer_id("postfiat-other", owner, 11).expect("different chain")
    );
    assert_eq!(
        offer_book_key("PFT", &asset.asset_id).expect("book key"),
        format!("PFT->{}", asset.asset_id)
    );
    assert!(offer.is_open());

    let ledger = LedgerState::new_with_offers(
        Vec::new(),
        vec![asset.clone()],
        Vec::new(),
        vec![offer.clone()],
    );
    ledger
        .validate_offer_state(chain_id)
        .expect("valid offer ledger state");
    assert!(ledger.offer(&offer.offer_id).is_some());
    let indexes = ledger.offer_indexes(chain_id).expect("offer indexes");
    assert_eq!(
        indexes.by_owner.get(owner).expect("owner index"),
        &vec![offer.offer_id.clone()]
    );
    assert_eq!(
        indexes
            .by_book
            .get(&format!("PFT->{}", asset.asset_id))
            .expect("book index"),
        &vec![offer.offer_id.clone()]
    );
    assert_eq!(
        indexes.by_state.get(OFFER_STATE_OPEN).expect("state index"),
        &vec![offer.offer_id.clone()]
    );
    assert_eq!(
        indexes
            .by_expiration_height
            .get(&25)
            .expect("expiration index"),
        &vec![offer.offer_id]
    );

    let legacy: LedgerState =
        serde_json::from_str(r#"{"accounts":[]}"#).expect("parse legacy ledger");
    assert!(legacy.offers.is_empty());
    assert!(legacy.fastpay_recovery_policy.is_none());
    assert!(legacy.fastpay_recovery_committees.is_empty());
    assert!(legacy.fastpay_recovery_reveals.is_empty());
    assert!(legacy.fastpay_version_fences.is_empty());
    let json = serde_json::to_string(&LedgerState::empty()).expect("serialize empty ledger");
    assert!(!json.contains("offers"));
    assert!(!json.contains("fastpay_recovery_policy"));
    assert!(!json.contains("fastpay_recovery_committees"));
    assert!(!json.contains("fastpay_recovery_reveals"));
    assert!(!json.contains("fastpay_version_fences"));
}

#[test]
fn ledger_offer_state_rejects_duplicates_missing_assets_and_malformed_offers() {
    let chain_id = "postfiat-local";
    let owner = "pfowner0000000000000000000000000000000000";
    let issuer = "pfissuer000000000000000000000000000000000";
    let asset = AssetDefinition::new(chain_id, issuer, "USD", 1, 6).expect("asset");
    let offer = Offer::new(
        chain_id,
        owner,
        11,
        "PFT",
        125,
        asset.asset_id.clone(),
        50,
        9,
        25,
    )
    .expect("offer");

    let duplicate = LedgerState::new_with_offers(
        Vec::new(),
        vec![asset.clone()],
        Vec::new(),
        vec![offer.clone(), offer.clone()],
    );
    assert!(duplicate.validate_offer_state(chain_id).is_err());

    let missing_asset_offer = Offer::new(
        chain_id,
        owner,
        12,
        "PFT",
        125,
        "aa".repeat(ISSUED_ASSET_ID_HEX_LEN / 2),
        50,
        9,
        25,
    )
    .expect("syntactically valid offer");
    let missing_asset = LedgerState::new_with_offers(
        Vec::new(),
        vec![asset],
        Vec::new(),
        vec![missing_asset_offer],
    );
    assert!(missing_asset.validate_offer_state(chain_id).is_err());

    assert!(Offer::new(chain_id, owner, 13, "PFT", 0, "PFT", 50, 9, 25).is_err());
    assert!(Offer::new(chain_id, owner, 14, "PFT", 125, "PFT", 50, 9, 25).is_err());

    let mut wrong_id = offer.clone();
    wrong_id.offer_id = "bb".repeat(OFFER_ID_HEX_LEN / 2);
    assert!(wrong_id.validate_for_chain(chain_id).is_err());

    let mut filled = offer;
    filled.state = OFFER_STATE_FILLED.to_string();
    assert!(filled.validate().is_err());
    filled.taker_gets_amount_remaining = 0;
    filled.taker_pays_amount_remaining = 0;
    assert!(filled.validate().is_ok());
}

#[test]
fn escrow_security_v2_genesis_preserves_legacy_bytes_and_enables_new_chains() {
    let legacy = "{\n  \"chain_id\": \"postfiat-wan-devnet\",\n  \"protocol_version\": 1,\n  \"validator_count\": 6\n}\n";
    let parsed = Genesis::from_json(legacy).unwrap();
    assert_eq!(parsed.escrow_security_v2_activation_height, None);
    assert_eq!(
        parsed.solana_epoch_history_bounds_v1_activation_height,
        None
    );
    assert_eq!(parsed.navcoin_valuation_scale_v1_activation_height, None);
    assert_eq!(parsed.to_json().unwrap(), legacy);

    let fresh = Genesis::for_new_chain("postfiat-local", 4);
    assert_eq!(fresh.escrow_security_v2_activation_height, Some(1));
    assert_eq!(
        fresh.solana_epoch_history_bounds_v1_activation_height,
        Some(1)
    );
    assert_eq!(fresh.navcoin_valuation_scale_v1_activation_height, Some(1));
    assert_eq!(
        Genesis::from_json(&fresh.to_json().unwrap()).unwrap(),
        fresh
    );
}

#[test]
fn escrow_id_and_state_validate_deterministic_ids() {
    let chain_id = "postfiat-local";
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let escrow = Escrow::new(
        chain_id,
        owner,
        7,
        recipient,
        "PFT",
        125,
        1,
        "time_lock",
        10,
        20,
        3,
    )
    .expect("escrow");
    assert_eq!(
            "c7da2391e2c9d15690d0933503c5f3bdbe72ccf479a9aa0cb66465497961eda73770c040e33b2ec9e59dd75acac79c2f",
            escrow.escrow_id
        );
    assert_eq!(ESCROW_ID_HEX_LEN, escrow.escrow_id.len());
    assert_ne!(
        escrow.escrow_id,
        escrow_id(chain_id, owner, 8).expect("different sequence")
    );
    assert_ne!(
        escrow.escrow_id,
        escrow_id("postfiat-other", owner, 7).expect("different chain")
    );
    escrow.validate_for_chain(chain_id).expect("valid escrow");
    assert_eq!(
            serde_json::to_string(&escrow).expect("serialize escrow"),
            format!(
                "{{\"escrow_id\":\"{}\",\"owner\":\"{}\",\"owner_sequence\":7,\"recipient\":\"{}\",\"asset_id\":\"PFT\",\"amount\":125,\"fee\":1,\"condition\":\"time_lock\",\"finish_after\":10,\"cancel_after\":20,\"state\":\"open\",\"created_height\":3}}",
                escrow.escrow_id, owner, recipient
            )
        );

    let ledger = LedgerState::new_with_ledger_objects(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![escrow.clone()],
    );
    ledger
        .validate_escrow_state(chain_id)
        .expect("valid escrow ledger state");
    assert!(ledger.escrow(&escrow.escrow_id).is_some());
}

#[test]
fn atomic_settlement_template_id_is_symmetric_and_builds_escrow_creates() {
    let chain_id = "postfiat-local";
    let pft_owner = "pfpftowner0000000000000000000000000000000";
    let issued_owner = "pfissuedowner000000000000000000000000000";
    let asset_id = "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2);
    let template = AtomicSettlementTemplate {
        left: AtomicSettlementTemplateLeg {
            owner: pft_owner.to_string(),
            recipient: issued_owner.to_string(),
            asset_id: "PFT".to_string(),
            amount: 125,
            owner_sequence: 7,
        },
        right: AtomicSettlementTemplateLeg {
            owner: issued_owner.to_string(),
            recipient: pft_owner.to_string(),
            asset_id: asset_id.clone(),
            amount: 40,
            owner_sequence: 3,
        },
        condition: "atomic-secret".to_string(),
        finish_after: 10,
        cancel_after: 20,
    };
    template.validate().expect("valid template");
    let settlement_id = atomic_settlement_template_id(chain_id, &template).expect("settlement id");
    assert_eq!(
            "1d4d5fe12a7f63874c512a210e14f17a3906dcfa24924bc37d0ab82e577de8f0cb558fff0f4cf222aaa9a1a3fbda074c",
            settlement_id
        );
    assert_eq!(ATOMIC_SETTLEMENT_TEMPLATE_ID_HEX_LEN, settlement_id.len());
    assert_ne!(
        settlement_id,
        atomic_settlement_template_id("postfiat-other", &template).expect("chain id")
    );

    let swapped = AtomicSettlementTemplate {
        left: template.right.clone(),
        right: template.left.clone(),
        ..template.clone()
    };
    assert_eq!(
        settlement_id,
        atomic_settlement_template_id(chain_id, &swapped).expect("symmetric id")
    );

    let (left, right) = template
        .escrow_create_operations()
        .expect("escrow create operations");
    assert_eq!(left.owner, pft_owner);
    assert_eq!(left.recipient, issued_owner);
    assert_eq!(left.asset_id, "PFT");
    assert_eq!(right.owner, issued_owner);
    assert_eq!(right.recipient, pft_owner);
    assert_eq!(right.asset_id, asset_id);
    assert_eq!(left.condition, "atomic-secret");
    assert_eq!(right.condition, "atomic-secret");
}

#[test]
fn atomic_settlement_template_rejects_non_reciprocal_or_non_swap_legs() {
    let pft_owner = "pfpftowner0000000000000000000000000000000";
    let issued_owner = "pfissuedowner000000000000000000000000000";
    let other = "pfother00000000000000000000000000000000000";
    let asset_id = "02".repeat(ISSUED_ASSET_ID_HEX_LEN / 2);
    let valid = AtomicSettlementTemplate {
        left: AtomicSettlementTemplateLeg {
            owner: pft_owner.to_string(),
            recipient: issued_owner.to_string(),
            asset_id: "PFT".to_string(),
            amount: 1,
            owner_sequence: 1,
        },
        right: AtomicSettlementTemplateLeg {
            owner: issued_owner.to_string(),
            recipient: pft_owner.to_string(),
            asset_id,
            amount: 1,
            owner_sequence: 1,
        },
        condition: "secret".to_string(),
        finish_after: 0,
        cancel_after: 5,
    };
    assert!(valid.validate().is_ok());

    let mut non_reciprocal = valid.clone();
    non_reciprocal.right.recipient = other.to_string();
    assert!(non_reciprocal.validate().is_err());

    let mut both_pft = valid.clone();
    both_pft.right.asset_id = "PFT".to_string();
    assert!(both_pft.validate().is_err());

    let mut missing_cancel = valid.clone();
    missing_cancel.cancel_after = 0;
    assert!(missing_cancel.validate().is_err());

    let mut empty_condition = valid;
    empty_condition.condition.clear();
    assert!(empty_condition.validate().is_err());
}

#[test]
fn escrow_indexes_group_deterministically_by_owner_recipient_condition_and_expiry() {
    let chain_id = "postfiat-local";
    let owner_a = "pfownera000000000000000000000000000000000";
    let owner_b = "pfownerb000000000000000000000000000000000";
    let recipient_a = "pfrecipienta0000000000000000000000000000";
    let recipient_b = "pfrecipientb0000000000000000000000000000";
    let escrow_later = Escrow::new(
        chain_id,
        owner_a,
        2,
        recipient_b,
        "PFT",
        50,
        1,
        "hashlock",
        5,
        20,
        3,
    )
    .expect("later escrow");
    let escrow_finish_only =
        Escrow::new(chain_id, owner_b, 1, recipient_a, "PFT", 10, 1, "", 5, 0, 1)
            .expect("finish-only escrow");
    let escrow_earlier = Escrow::new(
        chain_id,
        owner_a,
        1,
        recipient_a,
        "PFT",
        25,
        1,
        "hashlock",
        0,
        10,
        2,
    )
    .expect("earlier escrow");
    let ledger = LedgerState::new_with_ledger_objects(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![
            escrow_later.clone(),
            escrow_finish_only.clone(),
            escrow_earlier.clone(),
        ],
    );

    let indexes = ledger.escrow_indexes(chain_id).expect("escrow indexes");
    let mut owner_a_ids = vec![
        escrow_later.escrow_id.clone(),
        escrow_earlier.escrow_id.clone(),
    ];
    owner_a_ids.sort();
    assert_eq!(
        indexes.by_owner.get(owner_a).expect("owner a index"),
        &owner_a_ids
    );
    let mut recipient_a_ids = vec![
        escrow_finish_only.escrow_id.clone(),
        escrow_earlier.escrow_id.clone(),
    ];
    recipient_a_ids.sort();
    assert_eq!(
        indexes
            .by_recipient
            .get(recipient_a)
            .expect("recipient a index"),
        &recipient_a_ids
    );

    let condition_hash = escrow_condition_hash("hashlock").expect("condition hash");
    assert_eq!(ESCROW_CONDITION_HASH_HEX_LEN, condition_hash.len());
    let mut condition_ids = vec![
        escrow_later.escrow_id.clone(),
        escrow_earlier.escrow_id.clone(),
    ];
    condition_ids.sort();
    assert_eq!(
        indexes
            .by_condition_hash
            .get(&condition_hash)
            .expect("condition index"),
        &condition_ids
    );
    let empty_condition_hash = escrow_condition_hash("").expect("empty condition hash");
    assert!(!indexes
        .by_condition_hash
        .contains_key(&empty_condition_hash));
    assert_eq!(
        indexes.by_expiry_height.get(&10).expect("expiry 10"),
        &vec![escrow_earlier.escrow_id.clone()]
    );
    assert_eq!(
        indexes.by_expiry_height.get(&20).expect("expiry 20"),
        &vec![escrow_later.escrow_id.clone()]
    );
    assert!(!indexes.by_expiry_height.contains_key(&0));
}

#[test]
fn ledger_escrow_state_rejects_duplicates_and_malformed_objects() {
    let chain_id = "postfiat-local";
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let escrow = Escrow::new(
        chain_id,
        owner,
        7,
        recipient,
        "PFT",
        125,
        1,
        "time_lock",
        10,
        20,
        3,
    )
    .expect("escrow");

    let duplicate_escrows = LedgerState::new_with_ledger_objects(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![escrow.clone(), escrow.clone()],
    );
    assert!(duplicate_escrows.validate_escrow_state(chain_id).is_err());

    let mut wrong_id = escrow.clone();
    wrong_id.escrow_id = "a".repeat(ESCROW_ID_HEX_LEN);
    let wrong_id_ledger =
        LedgerState::new_with_ledger_objects(Vec::new(), Vec::new(), Vec::new(), vec![wrong_id]);
    assert!(wrong_id_ledger.validate_escrow_state(chain_id).is_err());

    let mut invalid_state = escrow.clone();
    invalid_state.state = "released".to_string();
    assert!(invalid_state.validate_for_chain(chain_id).is_err());

    let mut invalid_timing = escrow.clone();
    invalid_timing.cancel_after = invalid_timing.finish_after;
    assert!(invalid_timing.validate_for_chain(chain_id).is_err());

    assert!(escrow_id(chain_id, owner, 0).is_err());
    assert!(Escrow::new(chain_id, owner, 1, owner, "PFT", 1, 1, "time_lock", 0, 1, 1).is_err());
}

#[test]
fn ledger_state_preserves_legacy_empty_serialization() {
    let ledger = LedgerState::empty();
    let json = serde_json::to_string(&ledger).expect("serialize ledger");
    assert_eq!(r#"{"accounts":[]}"#, json);

    let parsed: LedgerState = serde_json::from_str(r#"{"accounts":[]}"#).expect("parse ledger");
    assert!(parsed.asset_definitions.is_empty());
    assert!(parsed.trustlines.is_empty());
    assert!(parsed.escrows.is_empty());
    assert!(parsed.nfts.is_empty());
    assert_eq!(
        json,
        serde_json::to_string(&parsed).expect("serialize parsed")
    );
}

#[test]
fn unsigned_transfer_validation_rejects_malformed_fields() {
    let mut transfer = UnsignedTransfer {
        everyday_intent: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        from: "pfsender00000000000000000000000000000000".to_string(),
        to: "bridge-recipient-000000000000000000000000".to_string(),
        amount: 1,
        fee: 1,
        sequence: 1,
        orchard_deposit_binding: None,
    };
    assert!(transfer.validate().is_ok());

    transfer.chain_id = " postfiat-local".to_string();
    assert!(transfer.validate().is_err());
    transfer.chain_id = "postfiat-local".to_string();

    transfer.genesis_hash = "A".repeat(96);
    assert!(transfer.validate().is_err());
    transfer.genesis_hash = "a".repeat(96);

    transfer.protocol_version = 0;
    assert!(transfer.validate().is_err());
    transfer.protocol_version = 1;

    transfer.address_namespace = " ".to_string();
    assert!(transfer.validate().is_err());
    transfer.address_namespace = ADDRESS_NAMESPACE.to_string();

    transfer.from = "\npfsender00000000000000000000000000000000".to_string();
    assert!(transfer.validate().is_err());
    transfer.from = "p".repeat(MAX_TEXT_FIELD_BYTES + 1);
    assert!(transfer.validate().is_err());
    transfer.from = "pfsender00000000000000000000000000000000".to_string();
}

#[test]
fn signed_transfer_validation_rejects_malformed_or_oversized_hex() {
    let unsigned = UnsignedTransfer {
        everyday_intent: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        from: "pfsender00000000000000000000000000000000".to_string(),
        to: "bridge-recipient-000000000000000000000000".to_string(),
        amount: 1,
        fee: 1,
        sequence: 1,
        orchard_deposit_binding: None,
    };
    let mut transfer = SignedTransfer {
        unsigned,
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(transfer.validate().is_ok());

    transfer.public_key_hex = "AA".to_string();
    assert!(transfer.validate().is_err());
    transfer.public_key_hex = "a".repeat(MAX_TRANSFER_PUBLIC_KEY_HEX_LEN + 2);
    assert!(transfer.validate().is_err());
    transfer.public_key_hex = "aa".to_string();

    transfer.signature_hex = "b".to_string();
    assert!(transfer.validate().is_err());
    transfer.signature_hex = "b".repeat(MAX_TRANSFER_SIGNATURE_HEX_LEN + 2);
    assert!(transfer.validate().is_err());
}

#[test]
fn transfer_hex_caps_track_allowed_schemes_and_preserve_default() {
    let default_schemes = postfiat_crypto_provider::AllowedSchemes::default();
    assert_eq!(transfer_public_key_hex_cap(&default_schemes), 4_096);
    assert_eq!(transfer_signature_hex_cap(&default_schemes), 8_192);

    let allow_87 = postfiat_crypto_provider::AllowedSchemes::new(
        postfiat_crypto_provider::SignatureScheme::MlDsa87,
        &[],
    )
    .expect("ml-dsa-87 allowed set");
    assert_eq!(transfer_public_key_hex_cap(&allow_87), 5_184);
    assert_eq!(transfer_signature_hex_cap(&allow_87), 9_254);

    let allow_both = postfiat_crypto_provider::AllowedSchemes::new(
        postfiat_crypto_provider::SignatureScheme::MlDsa87,
        &[postfiat_crypto_provider::SignatureScheme::MlDsa65],
    )
    .expect("both allowed set");
    assert_eq!(transfer_public_key_hex_cap(&allow_both), 5_184);
    assert_eq!(transfer_signature_hex_cap(&allow_both), 9_254);

    let mut transfer = SignedTransfer {
        unsigned: UnsignedTransfer {
            everyday_intent: None,
            chain_id: "postfiat-local".to_string(),
            genesis_hash: "a".repeat(96),
            protocol_version: 1,
            address_namespace: ADDRESS_NAMESPACE.to_string(),
            transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
            signature_algorithm_id: "ML-DSA-87".to_string(),
            from: "pfsender00000000000000000000000000000000".to_string(),
            to: "bridge-recipient-000000000000000000000000".to_string(),
            amount: 1,
            fee: 30,
            sequence: 1,
            orchard_deposit_binding: None,
        },
        algorithm_id: "ML-DSA-87".to_string(),
        public_key_hex: "a".repeat(5_184),
        signature_hex: "b".repeat(9_254),
    };
    assert!(transfer.validate().is_err());
    assert!(transfer.validate_with_allowed_schemes(&allow_87).is_ok());
    transfer.unsigned.from = format!("pf{}", "a".repeat(64));
    assert_eq!(
        transfer.validate().is_ok(),
        cfg!(feature = "new-devnet-accounts")
    );

    transfer.public_key_hex = "a".repeat(5_186);
    assert!(transfer.validate_with_allowed_schemes(&allow_87).is_err());
    transfer.public_key_hex = "a".repeat(5_184);
    transfer.signature_hex = "b".repeat(9_256);
    assert!(transfer.validate_with_allowed_schemes(&allow_87).is_err());
}

fn payment_v2_with_memos(memos: Vec<PaymentMemo>) -> UnsignedPaymentV2 {
    UnsignedPaymentV2 {
        everyday_intent: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        from: "pfsender00000000000000000000000000000000".to_string(),
        to: "bridge-recipient-000000000000000000000000".to_string(),
        amount: 25,
        fee: 3,
        sequence: 7,
        memos,
    }
}

fn asset_create_unsigned() -> UnsignedAssetTransaction {
    UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: ASSET_CREATE_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: "pfissuer000000000000000000000000000000000".to_string(),
        fee: 5,
        sequence: 3,
        operation: AssetTransactionOperation::AssetCreate(AssetCreateOperation {
            issuer: "pfissuer000000000000000000000000000000000".to_string(),
            code: "USD".to_string(),
            version: 1,
            precision: 6,
            display_name: "US Dollar".to_string(),
            max_supply: Some(1_000_000),
            requires_authorization: true,
            freeze_enabled: true,
            clawback_enabled: false,
        }),
    }
}

fn escrow_create_unsigned() -> UnsignedEscrowTransaction {
    UnsignedEscrowTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: ESCROW_CREATE_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: "pfowner0000000000000000000000000000000000".to_string(),
        fee: 5,
        sequence: 7,
        operation: EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
            owner: "pfowner0000000000000000000000000000000000".to_string(),
            recipient: "bridge-recipient-000000000000000000000000".to_string(),
            asset_id: "PFT".to_string(),
            amount: 125,
            condition: "time_lock".to_string(),
            finish_after: 10,
            cancel_after: 20,
        }),
    }
}

fn nft_mint_unsigned() -> UnsignedNftTransaction {
    UnsignedNftTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: NFT_MINT_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: "pfissuer000000000000000000000000000000000".to_string(),
        fee: 5,
        sequence: 9,
        operation: NftTransactionOperation::NftMint(NftMintOperation {
            issuer: "pfissuer000000000000000000000000000000000".to_string(),
            collection_id: "ART-2026".to_string(),
            serial: 42,
            owner: "pfowner0000000000000000000000000000000000".to_string(),
            metadata_hash: "ab".repeat(32),
            metadata_uri: "ipfs://bafybeigdyrzt".to_string(),
            flags: NFT_FLAG_TRANSFERABLE,
            collection_flags: 0,
            issuer_transfer_fee: 0,
        }),
    }
}

fn offer_create_unsigned() -> UnsignedOfferTransaction {
    UnsignedOfferTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: OFFER_CREATE_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: "pfowner0000000000000000000000000000000000".to_string(),
        fee: 5,
        sequence: 11,
        operation: OfferTransactionOperation::OfferCreate(OfferCreateOperation {
            owner: "pfowner0000000000000000000000000000000000".to_string(),
            taker_gets_asset_id: "PFT".to_string(),
            taker_gets_amount: 125,
            taker_pays_asset_id: "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2),
            taker_pays_amount: 50,
            expiration_height: 25,
        }),
    }
}

#[test]
fn legacy_transfer_signing_bytes_are_unchanged() {
    let transfer = UnsignedTransfer {
        everyday_intent: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        from: "pfsender00000000000000000000000000000000".to_string(),
        to: "bridge-recipient-000000000000000000000000".to_string(),
        amount: 25,
        fee: 3,
        sequence: 7,
        orchard_deposit_binding: None,
    };

    let expected = format!(
            "postfiat.transfer.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nfrom=pfsender00000000000000000000000000000000\nto=bridge-recipient-000000000000000000000000\namount=25\nfee=3\nsequence=7\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            TRANSFER_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), transfer.signing_bytes());
}

#[test]
fn payment_v2_signing_bytes_are_canonical_and_memo_bounded() {
    let payment = payment_v2_with_memos(vec![PaymentMemo {
        memo_type: "7061796d656e74".to_string(),
        memo_format: "746578742f706c61696e".to_string(),
        memo_data: "68656c6c6f".to_string(),
    }]);

    assert!(payment.validate().is_ok());
    assert_eq!(22, payment.memo_bytes());
    let expected = format!(
            "postfiat.payment.v2\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nfrom=pfsender00000000000000000000000000000000\nto=bridge-recipient-000000000000000000000000\namount=25\nfee=3\nsequence=7\nmemo_count=1\nmemo[0].type_bytes=7\nmemo[0].type=7061796d656e74\nmemo[0].format_bytes=10\nmemo[0].format=746578742f706c61696e\nmemo[0].data_bytes=5\nmemo[0].data=68656c6c6f\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            PAYMENT_V2_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), payment.signing_bytes());
}

#[test]
fn payment_v2_rejects_malformed_memos_and_zero_amount() {
    let valid_memo = PaymentMemo {
        memo_type: "74797065".to_string(),
        memo_format: "666d74".to_string(),
        memo_data: "00ff".to_string(),
    };
    assert!(payment_v2_with_memos(vec![valid_memo.clone()])
        .validate()
        .is_ok());

    let mut zero_amount = payment_v2_with_memos(vec![valid_memo.clone()]);
    zero_amount.amount = 0;
    assert!(zero_amount.validate().is_err());

    let mut odd_hex = valid_memo.clone();
    odd_hex.memo_data = "abc".to_string();
    assert!(payment_v2_with_memos(vec![odd_hex]).validate().is_err());

    let mut uppercase_hex = valid_memo.clone();
    uppercase_hex.memo_type = "AA".to_string();
    assert!(payment_v2_with_memos(vec![uppercase_hex])
        .validate()
        .is_err());

    let mut oversized_data = valid_memo.clone();
    oversized_data.memo_data = "aa".repeat(MAX_PAYMENT_MEMO_DATA_BYTES + 1);
    assert!(payment_v2_with_memos(vec![oversized_data])
        .validate()
        .is_err());

    let empty_memo = PaymentMemo {
        memo_type: String::new(),
        memo_format: String::new(),
        memo_data: String::new(),
    };
    assert!(payment_v2_with_memos(vec![empty_memo]).validate().is_err());
}

#[test]
fn payment_v2_rejects_memo_count_and_total_byte_overflow() {
    let memos = (0..=MAX_PAYMENT_MEMOS)
        .map(|_| PaymentMemo {
            memo_type: String::new(),
            memo_format: String::new(),
            memo_data: "aa".to_string(),
        })
        .collect::<Vec<_>>();
    assert!(payment_v2_with_memos(memos).validate().is_err());

    let oversized_total_memos = (0..3)
        .map(|_| PaymentMemo {
            memo_type: String::new(),
            memo_format: String::new(),
            memo_data: "aa".repeat(180),
        })
        .collect::<Vec<_>>();
    assert!(payment_v2_with_memos(oversized_total_memos)
        .validate()
        .is_err());
}

#[test]
fn signed_payment_v2_preimage_is_stable() {
    let signed = SignedPaymentV2 {
        unsigned: payment_v2_with_memos(Vec::new()),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(signed.validate().is_ok());

    let expected = format!(
            "postfiat.payment.v2\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nfrom=pfsender00000000000000000000000000000000\nto=bridge-recipient-000000000000000000000000\namount=25\nfee=3\nsequence=7\nmemo_count=0\nalgorithm=ML-DSA-65\npublic_key=aa\nsignature=bb\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            PAYMENT_V2_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), signed.tx_id_preimage_bytes());
}

#[test]
fn asset_transaction_create_signing_bytes_are_canonical() {
    let unsigned = asset_create_unsigned();
    assert!(unsigned.validate().is_ok());

    let expected = format!(
            "postfiat.asset_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfissuer000000000000000000000000000000000\nfee=5\nsequence=3\noperation={}\nissuer=pfissuer000000000000000000000000000000000\ncode_bytes=3\ncode=USD\nversion=1\nprecision=6\ndisplay_name_bytes=9\ndisplay_name=US Dollar\nmax_supply_present=true\nmax_supply=1000000\nrequires_authorization=true\nfreeze_enabled=true\nclawback_enabled=false\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            ASSET_CREATE_TRANSACTION_KIND,
            ASSET_CREATE_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), unsigned.signing_bytes());

    let json = serde_json::to_string(&unsigned).expect("serialize asset transaction");
    assert!(json.contains(r#""operation":"asset_create""#));
    assert!(json.contains(r#""issuer":"pfissuer000000000000000000000000000000000""#));
}

#[test]
fn signed_asset_transaction_preimage_is_stable() {
    let signed = SignedAssetTransaction {
        unsigned: asset_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(signed.validate().is_ok());

    let expected = format!(
            "postfiat.asset_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfissuer000000000000000000000000000000000\nfee=5\nsequence=3\noperation={}\nissuer=pfissuer000000000000000000000000000000000\ncode_bytes=3\ncode=USD\nversion=1\nprecision=6\ndisplay_name_bytes=9\ndisplay_name=US Dollar\nmax_supply_present=true\nmax_supply=1000000\nrequires_authorization=true\nfreeze_enabled=true\nclawback_enabled=false\nalgorithm=ML-DSA-65\npublic_key=aa\nsignature=bb\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            ASSET_CREATE_TRANSACTION_KIND,
            ASSET_CREATE_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), signed.tx_id_preimage_bytes());
}

#[test]
fn asset_transaction_validation_covers_all_asset_operations() {
    let issuer = "pfissuer000000000000000000000000000000000";
    let holder = "pfholder00000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let asset_id = issued_asset_id("postfiat-local", issuer, "USD", 1).expect("asset id");

    let trust_set = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRUST_SET_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: holder.to_string(),
        fee: 4,
        sequence: 1,
        operation: AssetTransactionOperation::TrustSet(TrustSetOperation {
            account: holder.to_string(),
            issuer: issuer.to_string(),
            asset_id: asset_id.clone(),
            limit: 500,
            authorized: false,
            frozen: false,
            reserve_paid: 10,
        }),
    };
    assert!(trust_set.validate().is_ok());

    let issued_payment = UnsignedAssetTransaction {
        transaction_kind: ISSUED_PAYMENT_TRANSACTION_KIND.to_string(),
        source: holder.to_string(),
        operation: AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: holder.to_string(),
            to: recipient.to_string(),
            issuer: issuer.to_string(),
            asset_id: asset_id.clone(),
            amount: 25,
        }),
        ..trust_set.clone()
    };
    assert!(issued_payment.validate().is_ok());

    let asset_burn = UnsignedAssetTransaction {
        transaction_kind: ASSET_BURN_TRANSACTION_KIND.to_string(),
        source: holder.to_string(),
        operation: AssetTransactionOperation::AssetBurn(AssetBurnOperation {
            orchard_delivery: None,
            owner: holder.to_string(),
            issuer: issuer.to_string(),
            asset_id: asset_id.clone(),
            amount: 10,
        }),
        ..trust_set
    };
    assert!(asset_burn.validate().is_ok());

    let asset_clawback = UnsignedAssetTransaction {
        transaction_kind: ASSET_CLAWBACK_TRANSACTION_KIND.to_string(),
        source: issuer.to_string(),
        operation: AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
            owned_inputs: Vec::new(),
            owner: holder.to_string(),
            issuer: issuer.to_string(),
            asset_id: asset_id.clone(),
            amount: 5,
            offer_ids: Vec::new(),
            escrow_ids: Vec::new(),
            include_bridge_hold: false,
        }),
        ..asset_burn.clone()
    };
    assert!(asset_clawback.validate().is_ok());
    let expected_clawback_signing_bytes = format!(
            "postfiat.asset_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource={}\nfee=4\nsequence=1\noperation={}\nowner={}\nissuer={}\nasset_id={}\namount=5\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            ASSET_CLAWBACK_TRANSACTION_KIND,
            issuer,
            ASSET_CLAWBACK_TRANSACTION_KIND,
            holder,
            issuer,
            asset_id
        );
    assert_eq!(
        expected_clawback_signing_bytes.into_bytes(),
        asset_clawback.signing_bytes()
    );

    let wrong_clawback_source = UnsignedAssetTransaction {
        everyday_intent: None,
        source: holder.to_string(),
        ..asset_clawback.clone()
    };
    assert!(wrong_clawback_source.validate().is_err());

    let native_pft_clawback = UnsignedAssetTransaction {
        operation: AssetTransactionOperation::AssetClawback(AssetClawbackOperation {
            owned_inputs: Vec::new(),
            owner: holder.to_string(),
            issuer: issuer.to_string(),
            asset_id: "PFT".to_string(),
            amount: 5,
            offer_ids: Vec::new(),
            escrow_ids: Vec::new(),
            include_bridge_hold: false,
        }),
        ..asset_clawback
    };
    assert!(native_pft_clawback.validate().is_err());

    let mut wrong_kind = asset_create_unsigned();
    wrong_kind.transaction_kind = ISSUED_PAYMENT_TRANSACTION_KIND.to_string();
    assert!(wrong_kind.validate().is_err());

    let mut wrong_source = asset_create_unsigned();
    wrong_source.source = holder.to_string();
    assert!(wrong_source.validate().is_err());

    let mut zero_amount = issued_payment;
    if let AssetTransactionOperation::IssuedPayment(operation) = &mut zero_amount.operation {
        operation.amount = 0;
    }
    assert!(zero_amount.validate().is_err());
}

#[test]
fn escrow_transaction_create_signing_bytes_are_canonical() {
    let unsigned = escrow_create_unsigned();
    assert!(unsigned.validate().is_ok());

    let expected = format!(
            "postfiat.escrow_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfowner0000000000000000000000000000000000\nfee=5\nsequence=7\noperation={}\nowner=pfowner0000000000000000000000000000000000\nrecipient=bridge-recipient-000000000000000000000000\nasset_id=PFT\namount=125\ncondition_bytes=9\ncondition=time_lock\nfinish_after=10\ncancel_after=20\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            ESCROW_CREATE_TRANSACTION_KIND,
            ESCROW_CREATE_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), unsigned.signing_bytes());
}

#[test]
fn signed_escrow_transaction_preimage_is_stable() {
    let signed = SignedEscrowTransaction {
        unsigned: escrow_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(signed.validate().is_ok());

    let expected = format!(
            "postfiat.escrow_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfowner0000000000000000000000000000000000\nfee=5\nsequence=7\noperation={}\nowner=pfowner0000000000000000000000000000000000\nrecipient=bridge-recipient-000000000000000000000000\nasset_id=PFT\namount=125\ncondition_bytes=9\ncondition=time_lock\nfinish_after=10\ncancel_after=20\nalgorithm=ML-DSA-65\npublic_key=aa\nsignature=bb\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            ESCROW_CREATE_TRANSACTION_KIND,
            ESCROW_CREATE_TRANSACTION_KIND
        );
    assert_eq!(expected.into_bytes(), signed.tx_id_preimage_bytes());
}

#[test]
fn escrow_transaction_validation_covers_all_operations() {
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let escrow_id = escrow_id("postfiat-local", owner, 7).expect("escrow id");

    let create = escrow_create_unsigned();
    assert!(create.validate().is_ok());
    let mut issued_create = escrow_create_unsigned();
    if let EscrowTransactionOperation::EscrowCreate(operation) = &mut issued_create.operation {
        operation.asset_id = "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2);
    }
    assert!(issued_create.validate().is_ok());

    let finish = UnsignedEscrowTransaction {
        transaction_kind: ESCROW_FINISH_TRANSACTION_KIND.to_string(),
        source: recipient.to_string(),
        operation: EscrowTransactionOperation::EscrowFinish(EscrowFinishOperation {
            escrow_id: escrow_id.clone(),
            owner: owner.to_string(),
            recipient: recipient.to_string(),
            fulfillment: "preimage".to_string(),
        }),
        ..create.clone()
    };
    assert!(finish.validate().is_ok());

    let cancel = UnsignedEscrowTransaction {
        transaction_kind: ESCROW_CANCEL_TRANSACTION_KIND.to_string(),
        source: owner.to_string(),
        operation: EscrowTransactionOperation::EscrowCancel(EscrowCancelOperation {
            escrow_id,
            owner: owner.to_string(),
        }),
        ..create
    };
    assert!(cancel.validate().is_ok());

    let mut wrong_kind = escrow_create_unsigned();
    wrong_kind.transaction_kind = ESCROW_CANCEL_TRANSACTION_KIND.to_string();
    assert!(wrong_kind.validate().is_err());

    let mut wrong_source = escrow_create_unsigned();
    wrong_source.source = recipient.to_string();
    assert!(wrong_source.validate().is_err());

    let mut zero_amount = escrow_create_unsigned();
    if let EscrowTransactionOperation::EscrowCreate(operation) = &mut zero_amount.operation {
        operation.amount = 0;
    }
    assert!(zero_amount.validate().is_err());

    let mut bad_asset_id = escrow_create_unsigned();
    if let EscrowTransactionOperation::EscrowCreate(operation) = &mut bad_asset_id.operation {
        operation.asset_id = "USD".to_string();
    }
    assert!(bad_asset_id.validate().is_err());
}

#[test]
fn nft_transaction_mint_signing_bytes_are_canonical() {
    let unsigned = nft_mint_unsigned();
    assert!(unsigned.validate().is_ok());

    let expected = format!(
            "postfiat.nft_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfissuer000000000000000000000000000000000\nfee=5\nsequence=9\noperation={}\nissuer=pfissuer000000000000000000000000000000000\ncollection_id_bytes=8\ncollection_id=ART-2026\nserial=42\nowner=pfowner0000000000000000000000000000000000\nmetadata_hash_bytes=32\nmetadata_hash={}\nmetadata_uri_bytes=20\nmetadata_uri=ipfs://bafybeigdyrzt\nflags=1\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            NFT_MINT_TRANSACTION_KIND,
            NFT_MINT_TRANSACTION_KIND,
            "ab".repeat(32)
        );
    assert_eq!(expected.into_bytes(), unsigned.signing_bytes());

    let json = serde_json::to_string(&unsigned).expect("serialize nft transaction");
    assert!(json.contains(r#""operation":"nft_mint""#));
    assert!(json.contains(r#""collection_id":"ART-2026""#));
}

#[test]
fn nft_mint_collection_flags_signing_bytes_are_canonical() {
    let mut unsigned = nft_mint_unsigned();
    if let NftTransactionOperation::NftMint(operation) = &mut unsigned.operation {
        operation.collection_flags =
            NFT_COLLECTION_FLAG_TRANSFER_LOCKED | NFT_COLLECTION_FLAG_BURN_LOCKED;
    }
    assert!(unsigned.validate().is_ok());
    let signing_bytes = String::from_utf8(unsigned.signing_bytes()).expect("utf8 preimage");
    assert!(signing_bytes.contains("flags=1\ncollection_flags=3\n"));

    if let NftTransactionOperation::NftMint(operation) = &mut unsigned.operation {
        operation.collection_flags = NFT_COLLECTION_ALLOWED_FLAGS | 0x8000_0000;
    }
    assert!(unsigned.validate().is_err());
}

#[test]
fn nft_transfer_issuer_fee_signing_bytes_are_canonical() {
    let issuer = "pfissuer000000000000000000000000000000000";
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let nft_id = nft_id("postfiat-local", issuer, "ART-2026", 42).expect("nft id");
    let unsigned = UnsignedNftTransaction {
        transaction_kind: NFT_TRANSFER_TRANSACTION_KIND.to_string(),
        source: owner.to_string(),
        operation: NftTransactionOperation::NftTransfer(NftTransferOperation {
            nft_id: nft_id.clone(),
            from: owner.to_string(),
            to: recipient.to_string(),
            issuer: issuer.to_string(),
            issuer_transfer_fee: 7,
        }),
        ..nft_mint_unsigned()
    };
    assert!(unsigned.validate().is_ok());

    let expected = format!(
            "postfiat.nft_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource={}\nfee=5\nsequence=9\noperation={}\nnft_id={}\nfrom={}\nto={}\nissuer={}\nissuer_transfer_fee=7\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            NFT_TRANSFER_TRANSACTION_KIND,
            owner,
            NFT_TRANSFER_TRANSACTION_KIND,
            nft_id,
            owner,
            recipient,
            issuer
        );
    assert_eq!(expected.into_bytes(), unsigned.signing_bytes());
}

#[test]
fn signed_nft_transaction_preimage_is_stable() {
    let signed = SignedNftTransaction {
        unsigned: nft_mint_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(signed.validate().is_ok());

    let expected = format!(
            "postfiat.nft_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfissuer000000000000000000000000000000000\nfee=5\nsequence=9\noperation={}\nissuer=pfissuer000000000000000000000000000000000\ncollection_id_bytes=8\ncollection_id=ART-2026\nserial=42\nowner=pfowner0000000000000000000000000000000000\nmetadata_hash_bytes=32\nmetadata_hash={}\nmetadata_uri_bytes=20\nmetadata_uri=ipfs://bafybeigdyrzt\nflags=1\nalgorithm=ML-DSA-65\npublic_key=aa\nsignature=bb\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            NFT_MINT_TRANSACTION_KIND,
            NFT_MINT_TRANSACTION_KIND,
            "ab".repeat(32)
        );
    assert_eq!(expected.into_bytes(), signed.tx_id_preimage_bytes());
}

#[test]
fn nft_transaction_validation_covers_all_operations() {
    let issuer = "pfissuer000000000000000000000000000000000";
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let nft_id = nft_id("postfiat-local", issuer, "ART-2026", 42).expect("nft id");

    let mint = nft_mint_unsigned();
    assert!(mint.validate().is_ok());

    let transfer = UnsignedNftTransaction {
        transaction_kind: NFT_TRANSFER_TRANSACTION_KIND.to_string(),
        source: owner.to_string(),
        operation: NftTransactionOperation::NftTransfer(NftTransferOperation {
            nft_id: nft_id.clone(),
            from: owner.to_string(),
            to: recipient.to_string(),
            issuer: String::new(),
            issuer_transfer_fee: 0,
        }),
        ..mint.clone()
    };
    assert!(transfer.validate().is_ok());

    let burn = UnsignedNftTransaction {
        transaction_kind: NFT_BURN_TRANSACTION_KIND.to_string(),
        source: owner.to_string(),
        operation: NftTransactionOperation::NftBurn(NftBurnOperation {
            nft_id,
            owner: owner.to_string(),
            issuer: String::new(),
        }),
        ..mint.clone()
    };
    assert!(burn.validate().is_ok());

    let mut wrong_kind = nft_mint_unsigned();
    wrong_kind.transaction_kind = NFT_TRANSFER_TRANSACTION_KIND.to_string();
    assert!(wrong_kind.validate().is_err());

    let mut wrong_source = nft_mint_unsigned();
    wrong_source.source = owner.to_string();
    assert!(wrong_source.validate().is_err());

    let mut oversized_uri = nft_mint_unsigned();
    if let NftTransactionOperation::NftMint(operation) = &mut oversized_uri.operation {
        operation.metadata_uri = "u".repeat(MAX_NFT_METADATA_URI_BYTES + 1);
    }
    assert!(oversized_uri.validate().is_err());

    let mut same_recipient = transfer;
    if let NftTransactionOperation::NftTransfer(operation) = &mut same_recipient.operation {
        operation.to = operation.from.clone();
    }
    assert!(same_recipient.validate().is_err());

    let mut bad_nft_id = burn;
    if let NftTransactionOperation::NftBurn(operation) = &mut bad_nft_id.operation {
        operation.nft_id = "AA".repeat(NFT_ID_HEX_LEN / 2);
    }
    assert!(bad_nft_id.validate().is_err());
}

#[test]
fn offer_transaction_create_signing_bytes_are_canonical() {
    let unsigned = offer_create_unsigned();
    assert!(unsigned.validate().is_ok());

    let expected = format!(
            "postfiat.offer_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfowner0000000000000000000000000000000000\nfee=5\nsequence=11\noperation={}\nowner=pfowner0000000000000000000000000000000000\ntaker_gets_asset_id=PFT\ntaker_gets_amount=125\ntaker_pays_asset_id={}\ntaker_pays_amount=50\nexpiration_height=25\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            OFFER_CREATE_TRANSACTION_KIND,
            OFFER_CREATE_TRANSACTION_KIND,
            "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2)
        );
    assert_eq!(expected.into_bytes(), unsigned.signing_bytes());

    let json = serde_json::to_string(&unsigned).expect("serialize offer transaction");
    assert!(json.contains(r#""operation":"offer_create""#));
    assert!(json.contains(r#""taker_gets_asset_id":"PFT""#));
}

#[test]
fn signed_offer_transaction_preimage_is_stable() {
    let signed = SignedOfferTransaction {
        unsigned: offer_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    assert!(signed.validate().is_ok());

    let expected = format!(
            "postfiat.offer_transaction.v1\nchain_id=postfiat-local\ngenesis_hash={}\nprotocol_version=1\naddress_namespace={}\ntransaction_kind={}\nsignature_algorithm_id=ML-DSA-65\nsource=pfowner0000000000000000000000000000000000\nfee=5\nsequence=11\noperation={}\nowner=pfowner0000000000000000000000000000000000\ntaker_gets_asset_id=PFT\ntaker_gets_amount=125\ntaker_pays_asset_id={}\ntaker_pays_amount=50\nexpiration_height=25\nalgorithm=ML-DSA-65\npublic_key=aa\nsignature=bb\n",
            "a".repeat(96),
            ADDRESS_NAMESPACE,
            OFFER_CREATE_TRANSACTION_KIND,
            OFFER_CREATE_TRANSACTION_KIND,
            "01".repeat(ISSUED_ASSET_ID_HEX_LEN / 2)
        );
    assert_eq!(expected.into_bytes(), signed.tx_id_preimage_bytes());
}

#[test]
fn offer_transaction_validation_covers_create_and_cancel() {
    let owner = "pfowner0000000000000000000000000000000000";
    let recipient = "bridge-recipient-000000000000000000000000";
    let offer_id = offer_id("postfiat-local", owner, 11).expect("offer id");

    let create = offer_create_unsigned();
    assert!(create.validate().is_ok());

    let cancel = UnsignedOfferTransaction {
        transaction_kind: OFFER_CANCEL_TRANSACTION_KIND.to_string(),
        source: owner.to_string(),
        operation: OfferTransactionOperation::OfferCancel(OfferCancelOperation {
            offer_id,
            owner: owner.to_string(),
        }),
        ..create.clone()
    };
    assert!(cancel.validate().is_ok());

    let mut wrong_kind = offer_create_unsigned();
    wrong_kind.transaction_kind = OFFER_CANCEL_TRANSACTION_KIND.to_string();
    assert!(wrong_kind.validate().is_err());

    let mut wrong_source = offer_create_unsigned();
    wrong_source.source = recipient.to_string();
    assert!(wrong_source.validate().is_err());

    let mut zero_amount = offer_create_unsigned();
    if let OfferTransactionOperation::OfferCreate(operation) = &mut zero_amount.operation {
        operation.taker_gets_amount = 0;
    }
    assert!(zero_amount.validate().is_err());

    let mut same_asset = offer_create_unsigned();
    if let OfferTransactionOperation::OfferCreate(operation) = &mut same_asset.operation {
        operation.taker_pays_asset_id = "PFT".to_string();
    }
    assert!(same_asset.validate().is_err());

    let mut bad_offer_id = cancel;
    if let OfferTransactionOperation::OfferCancel(operation) = &mut bad_offer_id.operation {
        operation.offer_id = "AA".repeat(OFFER_ID_HEX_LEN / 2);
    }
    assert!(bad_offer_id.validate().is_err());
}

#[test]
fn nav_profile_register_omits_default_sp1_fields_for_legacy_serialization() {
    let legacy_json = r#"{"registrant":"pfissuer","verifier_kind":"placeholder","source_class":"a651-interim","max_snapshot_age_blocks":100000,"challenge_window_blocks":1,"max_epoch_gap_blocks":100000,"settle_deadline_blocks":0,"min_challenge_bond":0,"min_attestations":0,"tolerance_bp":0,"valuation_policy_hash":""}"#;
    let op: NavProfileRegisterOperation =
        serde_json::from_str(legacy_json).expect("parse legacy nav profile register");
    let json = serde_json::to_string(&op).expect("serialize nav profile register");
    assert_eq!(legacy_json, json);
}

#[test]
fn nav_reserve_packet_id_matches_python_sdk_vector() {
    // Same vector asserted in python/tests/test_navcoin.py
    // (test_nav_reserve_packet_id_matches_rust_vector).
    let packet_id = nav_reserve_packet_id(
        "f0fcc338230cfbc693203d46deb36c39cfe7f492c088dbb4811b0bca54eda8082ec3d7c4bbfe0fe79fa42fe10b1713b8",
        1,
        "75c981a212c520fa45f7846c0265740a9ed9b8c7bedf9963ead6e0dd1828951c1337df22d68d2487516c68d3927a47f5",
    )
    .expect("valid packet id inputs");
    assert_eq!(
        packet_id,
        "69eb1f8adda23bfd3f8078d4ad76e7cca15f9d80d191e0dfb57f79e5319f63fd708b2080afae35e0fce5c9f4952dcab9"
    );
}

#[test]
fn nav_reserve_profile_identity_and_signing_bind_every_successor_field() {
    let build_profile = |manifest: &str, unit: &str, span: u64, controlled: bool| {
        NavProofProfile::new(
            "pfissuer",
            NAV_PROFILE_VERIFIER_SP1_GROTH16,
            "manifest-driven-reserves",
            100,
            2,
            1_000,
            0,
            0,
            0,
            0,
            "11".repeat(32),
            format!("0x{}", "22".repeat(32)),
            NAV_SP1_PROOF_ENCODING_GROTH16,
            1_024,
            NAV_RESERVE_PUBLIC_VALUES_V1_BYTES as u64,
        )
        .expect("SP1 base profile")
        .with_nav_reserve_bindings(
            NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1,
            manifest,
            unit,
            span,
            controlled,
        )
        .expect("reserve profile")
    };
    let baseline = build_profile(&"33".repeat(48), &"44".repeat(48), 8, false);
    for changed in [
        build_profile(&"55".repeat(48), &"44".repeat(48), 8, false),
        build_profile(&"33".repeat(48), &"66".repeat(48), 8, false),
        build_profile(&"33".repeat(48), &"44".repeat(48), 9, false),
        build_profile(&"33".repeat(48), &"44".repeat(48), 8, true),
    ] {
        assert_ne!(baseline.profile_id, changed.profile_id);
    }

    let operation = NavProfileRegisterOperation {
        registrant: "pfissuer".to_string(),
        verifier_kind: NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1.to_string(),
        source_class: baseline.source_class.clone(),
        max_snapshot_age_blocks: baseline.max_snapshot_age_blocks,
        challenge_window_blocks: baseline.challenge_window_blocks,
        max_epoch_gap_blocks: baseline.max_epoch_gap_blocks,
        settle_deadline_blocks: baseline.settle_deadline_blocks,
        min_challenge_bond: baseline.min_challenge_bond,
        min_attestations: baseline.min_attestations,
        tolerance_bp: baseline.tolerance_bp,
        bridge_observer_min_confirmations: baseline.bridge_observer_min_confirmations,
        valuation_policy_hash: baseline.valuation_policy_hash.clone(),
        vault_bridge_route_policy_hash: baseline.vault_bridge_route_policy_hash.clone(),
        sp1_program_vkey: baseline.sp1_program_vkey.clone(),
        sp1_proof_encoding: baseline.sp1_proof_encoding.clone(),
        max_proof_bytes: baseline.max_proof_bytes,
        max_public_values_bytes: baseline.max_public_values_bytes,
        public_values_schema: baseline.public_values_schema.clone(),
        source_manifest_hash: baseline.source_manifest_hash.clone(),
        valuation_unit_id: baseline.valuation_unit_id.clone(),
        max_observation_span_blocks: baseline.max_observation_span_blocks,
        allow_controlled_sources: baseline.allow_controlled_sources,
    };
    operation
        .validate()
        .expect("reserve registration operation");
    assert_eq!(
        operation.to_profile().expect("derive registered profile"),
        baseline,
        "public tooling and consensus must derive one exact successor profile",
    );
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "77".repeat(48),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: NAV_PROFILE_REGISTER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        source: operation.registrant.clone(),
        fee: 1,
        sequence: 1,
        operation: AssetTransactionOperation::NavProfileRegister(operation.clone()),
    };
    let baseline_bytes = unsigned.signing_bytes();
    for mutate in 0..5 {
        let mut changed = operation.clone();
        match mutate {
            0 => changed.public_values_schema.push_str("-changed"),
            1 => changed.source_manifest_hash = "88".repeat(48),
            2 => changed.valuation_unit_id = "99".repeat(48),
            3 => changed.max_observation_span_blocks += 1,
            4 => changed.allow_controlled_sources = true,
            _ => unreachable!(),
        }
        let mut changed_unsigned = unsigned.clone();
        changed_unsigned.operation = AssetTransactionOperation::NavProfileRegister(changed);
        assert_ne!(baseline_bytes, changed_unsigned.signing_bytes());
    }
}

#[test]
fn nav_profile_register_binds_governed_route_separately_from_sp1_policy() {
    let route_hash = "33".repeat(NAV_PROFILE_ID_HEX_LEN / 2);
    let operation = NavProfileRegisterOperation {
        registrant: "pfissuer".to_string(),
        verifier_kind: NAV_PROFILE_VERIFIER_SP1_GROTH16.to_string(),
        source_class: "vault_bridge:erc20_bridge_vault:42161:vault:token".to_string(),
        max_snapshot_age_blocks: 100,
        challenge_window_blocks: 2,
        max_epoch_gap_blocks: 1_000,
        settle_deadline_blocks: 1_000,
        min_challenge_bond: 1,
        min_attestations: 0,
        tolerance_bp: 0,
        bridge_observer_min_confirmations: 0,
        valuation_policy_hash: "44".repeat(NAV_SP1_POLICY_HASH_HEX_LEN / 2),
        vault_bridge_route_policy_hash: route_hash.clone(),
        sp1_program_vkey: format!("0x{}", "55".repeat(32)),
        sp1_proof_encoding: NAV_SP1_PROOF_ENCODING_GROTH16.to_string(),
        max_proof_bytes: 512,
        max_public_values_bytes: 256,
        public_values_schema: String::new(),
        source_manifest_hash: String::new(),
        valuation_unit_id: String::new(),
        max_observation_span_blocks: 0,
        allow_controlled_sources: false,
    };
    operation.validate().expect("route-bound SP1 profile");
    let json = serde_json::to_value(&operation).expect("route-bound profile JSON");
    assert_eq!(
        json["vault_bridge_route_policy_hash"],
        serde_json::json!(route_hash)
    );

    let mut non_bridge = operation;
    non_bridge.source_class = "a651-sp1".to_string();
    assert!(non_bridge
        .validate()
        .expect_err("route hash outside vault bridge must reject")
        .contains("requires vault_bridge source_class"));
}

#[test]
fn nav_sp1_profile_requires_policy_hash_and_omits_default_limits() {
    let sp1_vkey = format!("0x{}", "11".repeat(32));
    let missing_policy = NavProfileRegisterOperation {
        registrant: "pfissuer".to_string(),
        verifier_kind: NAV_PROFILE_VERIFIER_SP1_GROTH16.to_string(),
        source_class: "a651-sp1".to_string(),
        max_snapshot_age_blocks: 100_000,
        challenge_window_blocks: 1,
        max_epoch_gap_blocks: 100_000,
        settle_deadline_blocks: 0,
        min_challenge_bond: 0,
        min_attestations: 0,
        tolerance_bp: 0,
        bridge_observer_min_confirmations: 0,
        valuation_policy_hash: String::new(),
        vault_bridge_route_policy_hash: String::new(),
        sp1_program_vkey: sp1_vkey.clone(),
        sp1_proof_encoding: NAV_SP1_PROOF_ENCODING_GROTH16.to_string(),
        max_proof_bytes: 0,
        max_public_values_bytes: 0,
        public_values_schema: String::new(),
        source_manifest_hash: String::new(),
        valuation_unit_id: String::new(),
        max_observation_span_blocks: 0,
        allow_controlled_sources: false,
    };
    let error = missing_policy
        .validate()
        .expect_err("sp1 profile without policy hash must reject");
    assert!(error.contains("valuation_policy_hash is required"));

    let profile = NavProofProfile::new(
        "pfissuer",
        NAV_PROFILE_VERIFIER_SP1_GROTH16,
        "a651-sp1",
        100_000,
        1,
        100_000,
        0,
        0,
        0,
        0,
        "22".repeat(NAV_SP1_POLICY_HASH_HEX_LEN / 2),
        &sp1_vkey,
        NAV_SP1_PROOF_ENCODING_GROTH16,
        0,
        0,
    )
    .expect("valid sp1 profile");
    let json = serde_json::to_string(&profile).expect("serialize sp1 profile");
    assert!(!json.contains("max_proof_bytes"));
    assert!(!json.contains("max_public_values_bytes"));
}

fn sample_market_ops_envelope() -> MarketOpsEnvelope {
    MarketOpsEnvelope {
        encoding_version: 1,
        chain_id: 1,
        adapter_address: [0x11; 20],
        vault_address: [0x12; 20],
        mint_controller_address: [0x13; 20],
        asset_id: [0x21; 32],
        epoch: 42,
        program_id: [0x31; 32],
        policy_hash: [0x32; 32],
        parameter_hash: [0x33; 32],
        reserve_packet_hash: [0x34; 32],
        supply_packet_hash: [0x35; 32],
        evidence_root: [0x36; 32],
        previous_market_state_hash: [0x37; 32],
        venue_id: [0x41; 32],
        pool_config_hash: [0x42; 32],
        hook_code_hash: [0x43; 32],
        nav_floor_usd_e8: 500_000_000,
        valid_global_supply_atoms: 1_000_000_000_000_000_000_000_000,
        verified_net_assets_usd_e8: 5_000_000_000_000_000,
        funded_alignment_reserve_usd_e8: 15_000_000_000_000,
        required_alignment_reserve_usd_e8: 13_500_000_000_000,
        max_reserve_deploy_usd_e8: 2_587_500_000_000,
        max_mint_atoms: 8_300_000_000_000_000_000_000,
        discount_trigger_bps: 250,
        premium_trigger_bps: 1_000,
        data_window_start: 1_800_000_000,
        data_window_end: 1_801_209_600,
        valid_after: 1_801_210_200,
        expires_at: 1_801_213_800,
        cooldown_seconds: 3_600,
        nonce: [0x51; 32],
    }
}

#[test]
fn market_ops_envelope_hash_is_deterministic_and_covers_every_field() {
    let base = sample_market_ops_envelope();
    let base_hash = base.envelope_hash();
    assert_eq!(base_hash, base.clone().envelope_hash());

    macro_rules! assert_hash_changes {
        ($field:literal, $mutate:expr) => {{
            let mut changed = base.clone();
            $mutate(&mut changed);
            assert_ne!(
                base_hash,
                changed.envelope_hash(),
                "{} did not affect envelope_hash",
                $field
            );
        }};
    }

    assert_hash_changes!("encoding_version", |e: &mut MarketOpsEnvelope| e
        .encoding_version +=
        1);
    assert_hash_changes!("chain_id", |e: &mut MarketOpsEnvelope| e.chain_id += 1);
    assert_hash_changes!("adapter_address", |e: &mut MarketOpsEnvelope| e
        .adapter_address[0] ^=
        0x01);
    assert_hash_changes!("vault_address", |e: &mut MarketOpsEnvelope| e
        .vault_address[0] ^=
        0x01);
    assert_hash_changes!("mint_controller_address", |e: &mut MarketOpsEnvelope| e
        .mint_controller_address[0] ^=
        0x01);
    assert_hash_changes!("asset_id", |e: &mut MarketOpsEnvelope| e.asset_id[0] ^=
        0x01);
    assert_hash_changes!("epoch", |e: &mut MarketOpsEnvelope| e.epoch += 1);
    assert_hash_changes!("program_id", |e: &mut MarketOpsEnvelope| e.program_id[0] ^=
        0x01);
    assert_hash_changes!("policy_hash", |e: &mut MarketOpsEnvelope| e.policy_hash
        [0] ^= 0x01);
    assert_hash_changes!("parameter_hash", |e: &mut MarketOpsEnvelope| e
        .parameter_hash[0] ^=
        0x01);
    assert_hash_changes!("reserve_packet_hash", |e: &mut MarketOpsEnvelope| e
        .reserve_packet_hash[0] ^=
        0x01);
    assert_hash_changes!("supply_packet_hash", |e: &mut MarketOpsEnvelope| e
        .supply_packet_hash[0] ^=
        0x01);
    assert_hash_changes!("evidence_root", |e: &mut MarketOpsEnvelope| e
        .evidence_root[0] ^=
        0x01);
    assert_hash_changes!("previous_market_state_hash", |e: &mut MarketOpsEnvelope| {
        e.previous_market_state_hash[0] ^= 0x01
    });
    assert_hash_changes!("venue_id", |e: &mut MarketOpsEnvelope| e.venue_id[0] ^=
        0x01);
    assert_hash_changes!("pool_config_hash", |e: &mut MarketOpsEnvelope| e
        .pool_config_hash[0] ^=
        0x01);
    assert_hash_changes!("hook_code_hash", |e: &mut MarketOpsEnvelope| e
        .hook_code_hash[0] ^=
        0x01);
    assert_hash_changes!("nav_floor_usd_e8", |e: &mut MarketOpsEnvelope| e
        .nav_floor_usd_e8 +=
        1);
    assert_hash_changes!("valid_global_supply_atoms", |e: &mut MarketOpsEnvelope| {
        e.valid_global_supply_atoms += 1
    });
    assert_hash_changes!("verified_net_assets_usd_e8", |e: &mut MarketOpsEnvelope| {
        e.verified_net_assets_usd_e8 += 1
    });
    assert_hash_changes!(
        "funded_alignment_reserve_usd_e8",
        |e: &mut MarketOpsEnvelope| e.funded_alignment_reserve_usd_e8 += 1
    );
    assert_hash_changes!(
        "required_alignment_reserve_usd_e8",
        |e: &mut MarketOpsEnvelope| e.required_alignment_reserve_usd_e8 += 1
    );
    assert_hash_changes!("max_reserve_deploy_usd_e8", |e: &mut MarketOpsEnvelope| {
        e.max_reserve_deploy_usd_e8 += 1
    });
    assert_hash_changes!("max_mint_atoms", |e: &mut MarketOpsEnvelope| e
        .max_mint_atoms +=
        1);
    assert_hash_changes!("discount_trigger_bps", |e: &mut MarketOpsEnvelope| e
        .discount_trigger_bps +=
        1);
    assert_hash_changes!("premium_trigger_bps", |e: &mut MarketOpsEnvelope| e
        .premium_trigger_bps +=
        1);
    assert_hash_changes!("data_window_start", |e: &mut MarketOpsEnvelope| e
        .data_window_start +=
        1);
    assert_hash_changes!("data_window_end", |e: &mut MarketOpsEnvelope| e
        .data_window_end +=
        1);
    assert_hash_changes!("valid_after", |e: &mut MarketOpsEnvelope| e.valid_after +=
        1);
    assert_hash_changes!("expires_at", |e: &mut MarketOpsEnvelope| e.expires_at += 1);
    assert_hash_changes!("cooldown_seconds", |e: &mut MarketOpsEnvelope| e
        .cooldown_seconds +=
        1);
    assert_hash_changes!("nonce", |e: &mut MarketOpsEnvelope| e.nonce[0] ^= 0x01);
}

#[test]
fn transaction_batch_omits_empty_payment_v2_for_legacy_serialization() {
    let batch = TransactionBatch::new("batch-1", Vec::new());
    let json = serde_json::to_string(&batch).expect("serialize batch");
    assert_eq!(r#"{"batch_id":"batch-1","transactions":[]}"#, json);
    let parsed: TransactionBatch = serde_json::from_str(&json).expect("parse batch");
    assert!(parsed.payments_v2.is_empty());
    assert!(parsed.asset_transactions.is_empty());
    assert!(parsed.escrow_transactions.is_empty());
    assert!(parsed.nft_transactions.is_empty());
    assert_eq!(0, parsed.transaction_count());
}

#[test]
fn transaction_batch_counts_asset_transactions() {
    let signed = SignedAssetTransaction {
        unsigned: asset_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    let batch = TransactionBatch::new_with_asset_transactions(
        "batch-assets",
        Vec::new(),
        Vec::new(),
        vec![signed],
    );
    assert_eq!(1, batch.transaction_count());
    assert!(!batch.is_empty());
    let json = serde_json::to_string(&batch).expect("serialize asset batch");
    assert!(json.contains(r#""asset_transactions""#));
    let parsed: TransactionBatch = serde_json::from_str(&json).expect("parse asset batch");
    assert_eq!(1, parsed.asset_transactions.len());
}

#[test]
fn transaction_batch_counts_escrow_transactions() {
    let signed = SignedEscrowTransaction {
        unsigned: escrow_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    let batch = TransactionBatch::new_with_escrow_transactions(
        "batch-escrows",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![signed],
    );
    assert_eq!(1, batch.transaction_count());
    assert!(!batch.is_empty());
    let json = serde_json::to_string(&batch).expect("serialize escrow batch");
    assert!(json.contains(r#""escrow_transactions""#));
    let parsed: TransactionBatch = serde_json::from_str(&json).expect("parse escrow batch");
    assert_eq!(1, parsed.escrow_transactions.len());
}

#[test]
fn transaction_batch_counts_nft_transactions() {
    let signed = SignedNftTransaction {
        unsigned: nft_mint_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    let batch = TransactionBatch::new_with_nft_transactions(
        "batch-nfts",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![signed],
    );
    assert_eq!(1, batch.transaction_count());
    assert!(!batch.is_empty());
    let json = serde_json::to_string(&batch).expect("serialize nft batch");
    assert!(json.contains(r#""nft_transactions""#));
    let parsed: TransactionBatch = serde_json::from_str(&json).expect("parse nft batch");
    assert_eq!(1, parsed.nft_transactions.len());
}

#[test]
fn transaction_batch_counts_offer_transactions() {
    let signed = SignedOfferTransaction {
        unsigned: offer_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    let batch = TransactionBatch::new_with_offer_transactions(
        "batch-offers",
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![signed],
    );
    assert_eq!(1, batch.transaction_count());
    assert!(!batch.is_empty());
    let json = serde_json::to_string(&batch).expect("serialize offer batch");
    assert!(json.contains(r#""offer_transactions""#));
    let parsed: TransactionBatch = serde_json::from_str(&json).expect("parse offer batch");
    assert_eq!(1, parsed.offer_transactions.len());
}

#[test]
fn mempool_state_omits_empty_payment_v2_for_legacy_serialization() {
    let mempool = MempoolState::empty();
    let json = serde_json::to_string(&mempool).expect("serialize mempool");
    assert_eq!(r#"{"pending":[]}"#, json);
    let parsed: MempoolState = serde_json::from_str(r#"{"pending":[]}"#).expect("parse");
    assert!(parsed.is_empty());
    assert!(parsed.pending_nft_transactions.is_empty());
    assert!(parsed.pending_offer_transactions.is_empty());

    let signed = SignedOfferTransaction {
        unsigned: offer_create_unsigned(),
        algorithm_id: "ML-DSA-65".to_string(),
        public_key_hex: "aa".to_string(),
        signature_hex: "bb".to_string(),
    };
    let mut mempool = MempoolState::empty();
    mempool
        .pending_offer_transactions
        .push(MempoolOfferTransactionEntry::new("offer-tx", signed));
    assert_eq!(1, mempool.len());
    assert!(mempool.has_sender_sequence("pfowner0000000000000000000000000000000000", 11));
}

#[test]
fn node_state_round_trip() {
    let mut state = NodeState::initialized("validator-0");
    state.mark_running();
    let json = state.to_json().expect("serialize state");
    let parsed = NodeState::from_json(&json).expect("parse state");
    assert_eq!(state, parsed);
}

#[test]
fn nav_reserve_collateralization_accepts_over_collateralized_floor_nav() {
    let verified_net_assets = 2_032_945_386_170u64;
    let circulating_supply = 4_000u64;
    let nav_per_unit = nav_per_unit_floor(verified_net_assets, circulating_supply).expect("floor");
    assert_eq!(nav_per_unit, 508_236_346);
    assert!(validate_nav_reserve_collateralization(
        verified_net_assets,
        circulating_supply,
        nav_per_unit
    )
    .is_ok());
    let collateralized = circulating_supply * nav_per_unit;
    assert!(verified_net_assets > collateralized);
}

#[test]
fn nav_reserve_collateralization_rejects_under_collateralized_nav() {
    let verified_net_assets = 2_032_945_386_170u64;
    let circulating_supply = 4_000u64;
    let nav_per_unit =
        nav_per_unit_floor(verified_net_assets, circulating_supply).expect("floor") + 1;
    assert!(validate_nav_reserve_collateralization(
        verified_net_assets,
        circulating_supply,
        nav_per_unit
    )
    .is_err());
}

#[test]
fn nav_reserve_collateralization_accepts_vault_bridge_atom_scaled_unit_nav() {
    assert!(
        validate_nav_reserve_collateralization(5_000_000, 5_000_000, VAULT_BRIDGE_UNIT).is_ok()
    );
    assert!(
        validate_nav_reserve_collateralization(4_999_999, 5_000_000, VAULT_BRIDGE_UNIT).is_err()
    );
}

#[test]
fn nav_reserve_collateralization_accepts_precision_scaled_fractional_nav() {
    assert_eq!(
        nav_per_unit_floor_with_unit_scale(5_000_005, 5_000_000, 1_000_000).expect("scaled nav"),
        1_000_001
    );
    assert!(validate_nav_reserve_collateralization_with_unit_scale(
        5_000_005,
        5_000_000,
        VAULT_BRIDGE_UNIT + 1,
        u128::from(VAULT_BRIDGE_UNIT),
    )
    .is_ok());
    assert!(validate_nav_reserve_collateralization_with_unit_scale(
        5_000_004,
        5_000_000,
        VAULT_BRIDGE_UNIT + 1,
        u128::from(VAULT_BRIDGE_UNIT),
    )
    .is_err());
}

#[test]
fn nav_redemption_claim_accepts_precision_scaled_fractional_nav() {
    let chain_id = "postfiat-local";
    let redemption = NavRedemption::new_with_unit_scale(
        chain_id,
        "pfowner0000000000000000000000000000000000",
        "issuer",
        "aa".repeat(48),
        7,
        500_000,
        3,
        696_184_909,
        1_000_000,
        "bb".repeat(48),
    )
    .expect("scaled redemption");
    assert_eq!(redemption.unit_scale, 1_000_000);
    assert_eq!(redemption.redemption_claim, 348_092_455);
    redemption
        .validate_for_chain(chain_id)
        .expect("valid scaled redemption");
}

#[test]
fn nav_reserve_packet_accepts_over_collateralized_floor_nav() {
    let verified_net_assets = 2_032_945_386_170u64;
    let circulating_supply = 4_000u64;
    let nav_per_unit = nav_per_unit_floor(verified_net_assets, circulating_supply).expect("floor");
    let packet = NavReservePacket::new(
        "aa".repeat(48),
        "issuer",
        "submitter",
        2,
        nav_per_unit,
        circulating_supply,
        verified_net_assets,
        "profile",
        "bb".repeat(48),
        "cc".repeat(48),
        "dd".repeat(48),
    )
    .expect("packet");
    assert_eq!(packet.nav_per_unit, nav_per_unit);
}

#[test]
fn nav_reserve_packet_rejects_uncommitted_derived_fields_and_unbounded_sources() {
    let base_packet = || {
        NavReservePacket::new(
            "aa".repeat(48),
            "issuer",
            "submitter",
            2,
            1,
            100,
            100,
            "profile",
            "bb".repeat(48),
            "cc".repeat(48),
            "dd".repeat(48),
        )
        .expect("base packet")
    };

    let mut hidden = base_packet();
    hidden.source_manifest_hash = "11".repeat(48);
    assert!(hidden
        .validate()
        .expect_err("derived field without schema must reject")
        .contains("require a public-values schema"));

    let mut unbounded = base_packet();
    unbounded.public_values_schema = NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1.to_string();
    unbounded.source_manifest_hash = "11".repeat(48);
    unbounded.valuation_unit_id = "22".repeat(48);
    unbounded.proof_verified_net_assets = 100;
    unbounded.gross_assets = 100;
    unbounded.source_count = NAV_RESERVE_MAX_SOURCES_V1 + 1;
    unbounded.quantity_trust_counts.controlled = unbounded.source_count;
    unbounded.valuation_trust_counts.controlled = unbounded.source_count;
    unbounded.controlled_value = 100;
    unbounded.quantity_trust_root = "33".repeat(48);
    unbounded.valuation_trust_root = "44".repeat(48);
    unbounded.source_disclosure_root = "55".repeat(48);
    assert!(unbounded
        .validate()
        .expect_err("source count above ABI maximum must reject")
        .contains("trust counts do not match source_count"));
}

#[test]
fn vault_bridge_receipt_bucket_and_allocation_ids_are_deterministic() {
    assert_eq!(
        vault_bridge_route_binding(&"11".repeat(48), 7).expect("route binding"),
        "bceb5f7d7b32245250a394adb9f4a29c83e8806f805d6427caa4e055aa17473a"
    );
    assert_ne!(
        vault_bridge_route_binding(&"12".repeat(48), 7).expect("changed route binding"),
        vault_bridge_route_binding(&"11".repeat(48), 7).expect("baseline route binding")
    );
    assert!(vault_bridge_route_binding(&"11".repeat(48), 0).is_err());
    let solidity_vector = VaultBridgeDepositEvidence {
        source_chain_id: 42_161,
        vault_address: "0x1455bd7fbfbf92a171ef36025e13959e3b0ad8c0".to_string(),
        token_address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        depositor: "0x1111111111111111111111111111111111111111".to_string(),
        pftl_recipient: "unused-for-deposit-id".to_string(),
        pftl_recipient_hash: "66".repeat(32),
        amount_atoms: 10_000_099,
        nonce: "22".repeat(32),
        route_binding: vault_bridge_route_binding(&"11".repeat(48), 7).expect("route binding"),
        deposit_id: String::new(),
        block_hash: "00".repeat(32),
        tx_hash: "00".repeat(32),
        log_index: 0,
    };
    assert_eq!(
        vault_bridge_deposit_id(&solidity_vector).expect("v2 Solidity ABI deposit id"),
        "319368bc7bae3f5806a0a0ba8920f5b6c7e865df6ea460c9e8b291a32fc74dee"
    );
    let chain_id = "postfiat-local";
    let asset_id = "aa".repeat(48);
    let policy_hash = "42".repeat(48);
    let pftl_recipient = "bridge-recipient-000000000000000000000000".to_string();
    let pftl_recipient_hash =
        vault_bridge_pftl_recipient_hash(&pftl_recipient).expect("recipient hash");
    let mut evidence = VaultBridgeDepositEvidence {
        source_chain_id: 42_161,
        vault_address: "0x1455bd7fbfbf92a171ef36025e13959e3b0ad8c0".to_string(),
        token_address: "0xaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        depositor: "0x1111111111111111111111111111111111111111".to_string(),
        pftl_recipient,
        pftl_recipient_hash,
        amount_atoms: 10_000_099,
        nonce: "22".repeat(32),
        route_binding: String::new(),
        deposit_id: "33".repeat(32),
        block_hash: "44".repeat(32),
        tx_hash: "55".repeat(32),
        log_index: 7,
    };
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("deposit id");
    let source_domain = evidence.source_domain();
    let receipt = VaultBridgeReceipt::new(
        chain_id,
        asset_id.clone(),
        source_domain.clone(),
        evidence.source_asset_ref(),
        VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
        10_000_099,
        evidence.source_tx_or_attestation(),
        evidence.finality_ref(),
        evidence.vault_id(),
        policy_hash.clone(),
        10,
        1_000,
        Some(evidence.clone()),
    )
    .expect("receipt");
    assert_eq!(
        vault_bridge_deposit_evidence_root(&evidence)
            .expect("evidence root")
            .len(),
        96
    );
    assert_eq!(
        receipt.receipt_id,
        vault_bridge_receipt_id(
            chain_id,
            &asset_id,
            &source_domain,
            &evidence.source_tx_or_attestation(),
            &evidence.finality_ref(),
            10_000_099,
            &policy_hash,
        )
        .expect("receipt id")
    );
    assert_eq!(
        receipt.bucket_id,
        vault_bridge_bucket_id(&asset_id, &source_domain, &policy_hash).expect("bucket id")
    );
    let sp1_policy_hash = "24".repeat(NAV_SP1_POLICY_HASH_HEX_LEN / 2);
    assert!(vault_bridge_bucket_id(&asset_id, &source_domain, &sp1_policy_hash).is_ok());
    assert!(vault_bridge_receipt_id(
        chain_id,
        &asset_id,
        &source_domain,
        &evidence.source_tx_or_attestation(),
        &evidence.finality_ref(),
        10_000_099,
        &sp1_policy_hash,
    )
    .is_ok());
    assert!(vault_bridge_bucket_id(&asset_id, &source_domain, &"24".repeat(31)).is_err());
    assert_eq!(
        vault_bridge_deposit_public_values_hash(
            &evidence,
            &vault_bridge_deposit_evidence_root(&evidence).expect("evidence root"),
            &sp1_policy_hash,
        )
        .expect("public values hash")
        .len(),
        96
    );

    let changed = vault_bridge_receipt_id(
        chain_id,
        &asset_id,
        &source_domain,
        "erc20_bridge_deposit:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        &evidence.finality_ref(),
        10_000_099,
        &policy_hash,
    )
    .expect("changed receipt id");
    assert_ne!(receipt.receipt_id, changed);

    let allocation = VaultBridgeAllocation::new(
        chain_id,
        receipt.receipt_id.clone(),
        asset_id.clone(),
        receipt.bucket_id.clone(),
        5_000_000,
        VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
        "vault_bridge_supply:7:0",
        12,
    )
    .expect("allocation");
    assert_eq!(
        allocation.allocation_id,
        vault_bridge_allocation_id(
            chain_id,
            &receipt.receipt_id,
            &asset_id,
            &receipt.bucket_id,
            5_000_000,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
            "vault_bridge_supply:7:0",
        )
        .expect("allocation id")
    );
}

#[test]
fn vault_bridge_routes_bind_the_exact_chain_token_and_proof_kind() {
    assert_eq!(
        vault_bridge_route_id_for_source(
            SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
            ETHEREUM_MAINNET_CHAIN_ID,
            ETHEREUM_MAINNET_WETH9_ADDRESS,
        ),
        Some(VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_WETH_V1)
    );
    assert_eq!(
        vault_bridge_route_id_for_source(
            SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
            ETHEREUM_MAINNET_CHAIN_ID,
            ETHEREUM_MAINNET_USDC_ADDRESS,
        ),
        Some(VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1)
    );
    assert_eq!(
        vault_bridge_route_id_for_source(
            SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
            ETHEREUM_MAINNET_CHAIN_ID,
            "0x2222222222222222222222222222222222222222",
        ),
        None,
        "an arbitrary mainnet token must never inherit a registered route"
    );
    assert_eq!(
        vault_bridge_route_id_for_source(
            NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1,
            ARBITRUM_ONE_CHAIN_ID,
            ETHEREUM_MAINNET_WETH9_ADDRESS,
        ),
        None,
        "a token address from another chain must never select a route"
    );
}

#[test]
fn ethereum_route_backing_is_route_indexed_and_six_replica_deterministic() {
    let asset_id = "ab".repeat(48);
    let policy_hash = "cd".repeat(48);
    let recipient = "pf-ethereum-fast-lane-test".to_string();
    let mut evidence = VaultBridgeDepositEvidence {
        source_chain_id: 1,
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        token_address: ETHEREUM_MAINNET_USDC_ADDRESS.to_string(),
        depositor: "0x3333333333333333333333333333333333333333".to_string(),
        pftl_recipient_hash: vault_bridge_pftl_recipient_hash(&recipient).expect("recipient hash"),
        pftl_recipient: recipient,
        amount_atoms: 2_000_000,
        nonce: "44".repeat(32),
        route_binding: "55".repeat(32),
        deposit_id: String::new(),
        block_hash: "66".repeat(32),
        tx_hash: "77".repeat(32),
        log_index: 0,
    };
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("deposit id");
    let evidence_root = vault_bridge_deposit_evidence_root(&evidence).expect("evidence root");
    assert!(
        VaultBridgeDepositRecord::new(
            asset_id.clone(),
            evidence_root.clone(),
            evidence.clone(),
            policy_hash.clone(),
            SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
            "88".repeat(48),
            "99".repeat(48),
            "proposer",
            10,
            1_000,
        )
        .is_err(),
        "Ethereum proof records must persist the authenticated nullifier"
    );
    let mut record = VaultBridgeDepositRecord::new_with_source_nullifier(
        asset_id.clone(),
        evidence_root,
        evidence.clone(),
        policy_hash.clone(),
        SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
        "88".repeat(48),
        "99".repeat(48),
        "aa".repeat(32),
        "proposer",
        10,
        1_000,
    )
    .expect("deposit record");
    record.status = VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED.to_string();
    record.finalized_at_height = 11;
    record.validate().expect("finalized record");
    let mut receipt = VaultBridgeReceipt::new(
        "pftl-test",
        asset_id.clone(),
        evidence.source_domain(),
        evidence.source_asset_ref(),
        VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
        evidence.amount_atoms,
        evidence.source_tx_or_attestation(),
        evidence.finality_ref(),
        evidence.vault_id(),
        policy_hash,
        10,
        1_000,
        Some(evidence),
    )
    .expect("receipt");
    receipt.status = VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.to_string();
    receipt.counted_value_atoms = 2_000_000;
    receipt.allocated_value_atoms = 1_250_000;
    receipt.finalized_at_height = 11;
    receipt.counted_at_height = 12;

    let mut ledger = LedgerState::empty();
    ledger.vault_bridge_deposits.push(record);
    ledger.vault_bridge_receipts.push(receipt);
    let expected = ledger
        .vault_bridge_route_backing(&asset_id)
        .expect("route backing");
    assert_eq!(expected.len(), 1);
    assert_eq!(
        expected[0].route_id,
        VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1
    );
    assert_eq!(expected[0].deposits_verified, 2_000_000);
    assert_eq!(expected[0].claims_minted, 1_250_000);
    assert_eq!(
        expected[0].finalized_unclaimed().expect("unclaimed"),
        750_000
    );
    assert_eq!(expected[0].finalized_unspent().expect("unspent"), 2_000_000);
    for replica in std::iter::repeat_with(|| ledger.clone()).take(6) {
        assert_eq!(
            replica
                .vault_bridge_route_backing(&asset_id)
                .expect("replica"),
            expected
        );
    }
    let mut overclaimed = expected[0].clone();
    overclaimed.claims_minted = overclaimed.deposits_verified + 1;
    assert!(overclaimed.validate().is_err());
    let mut overreserved = expected[0].clone();
    overreserved.withdrawals_reserved = overreserved.deposits_verified + 1;
    assert!(overreserved.validate().is_err());
}

#[test]
fn arbitrum_confirmed_and_bonded_backing_share_one_route_across_six_replicas() {
    let asset_id = "ba".repeat(48);
    let policy_hash = "dc".repeat(48);
    let mut ledger = LedgerState::empty();
    for (index, source_proof_kind, amount_atoms) in [
        (0_u64, NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1, 3_u64),
        (1_u64, NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1, 4_u64),
    ] {
        let recipient = format!("pf-arbitrum-combined-route-{index}");
        let mut evidence = VaultBridgeDepositEvidence {
            source_chain_id: ARBITRUM_ONE_CHAIN_ID,
            vault_address: "0x1111111111111111111111111111111111111111".to_string(),
            token_address: ARBITRUM_ONE_USDC_ADDRESS.to_string(),
            depositor: "0x3333333333333333333333333333333333333333".to_string(),
            pftl_recipient_hash: vault_bridge_pftl_recipient_hash(&recipient)
                .expect("recipient hash"),
            pftl_recipient: recipient,
            amount_atoms,
            nonce: format!("{index:064x}"),
            route_binding: "55".repeat(32),
            deposit_id: String::new(),
            block_hash: "66".repeat(32),
            tx_hash: format!("{:064x}", index + 1),
            log_index: index,
        };
        evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("deposit id");
        let evidence_root = vault_bridge_deposit_evidence_root(&evidence).expect("evidence root");
        let mut record = VaultBridgeDepositRecord::new(
            asset_id.clone(),
            evidence_root,
            evidence,
            policy_hash.clone(),
            source_proof_kind,
            "88".repeat(48),
            "99".repeat(48),
            "proposer",
            10,
            1_000,
        )
        .expect("deposit record");
        record.status = VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED.to_string();
        record.finalized_at_height = 11;
        record.validate().expect("finalized record");
        ledger.vault_bridge_deposits.push(record);
    }

    let expected = ledger
        .vault_bridge_route_backing(&asset_id)
        .expect("route backing");
    assert_eq!(expected.len(), 1);
    assert_eq!(
        expected[0].route_id,
        VAULT_BRIDGE_ROUTE_ARBITRUM_ONE_USDC_V1
    );
    assert_eq!(expected[0].deposits_verified, 7);
    for replica in std::iter::repeat_with(|| ledger.clone()).take(6) {
        assert_eq!(
            replica
                .vault_bridge_route_backing(&asset_id)
                .expect("replica"),
            expected
        );
    }
}

#[test]
fn proof_bounded_nav_cap_checkpoint_is_route_and_evidence_bound() {
    let asset = "aa".repeat(48);
    let evidence = "bb".repeat(48);
    let baseline = proof_bounded_nav_cap_checkpoint_hash(
        &asset,
        VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1,
        &evidence,
        10,
        20,
    )
    .expect("checkpoint");
    assert_ne!(
        baseline,
        proof_bounded_nav_cap_checkpoint_hash(
            &asset,
            VAULT_BRIDGE_ROUTE_ARBITRUM_ONE_USDC_V1,
            &evidence,
            10,
            20,
        )
        .expect("route mutation")
    );
    assert_ne!(
        baseline,
        proof_bounded_nav_cap_checkpoint_hash(
            &asset,
            VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1,
            &"bc".repeat(48),
            10,
            20,
        )
        .expect("evidence mutation")
    );
    assert!(proof_bounded_nav_cap_checkpoint_hash(
        &asset,
        VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1,
        &evidence,
        20,
        20,
    )
    .is_err());
}

#[test]
fn ethereum_sepolia_p0_route_profile_binds_manifest_program_and_domain() {
    let profile = VaultBridgeRouteProfileV1 {
        solana: None,
        schema: VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.to_string(),
        route_id: VAULT_BRIDGE_ROUTE_ETHEREUM_SEPOLIA_USDC_V1.to_string(),
        asset_id: "aa".repeat(48),
        source_chain_id: ETHEREUM_SEPOLIA_CHAIN_ID,
        vault_address: "0x12f2e6ed1fd447c0eec77ca5890ec7edcb973d22".to_string(),
        vault_runtime_code_hash:
            "0x9d627d3fc54ebdcbe1f5d48b21fbf231eac08a48a204734756342b2ba88245ed".to_string(),
        token_address: "0x1c7d4b196cb0c7b01d743fbc6116a902379c7238".to_string(),
        token_runtime_code_hash:
            "0xcd3f29e2ea9c61dadd48bfeaf8b2884b6de9dfee7bf45329452c4c33d0868ceb".to_string(),
        route_epoch: 1,
        verifier_kind: NAV_PROFILE_VERIFIER_SP1_GROTH16.to_string(),
        evidence_tier: VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.to_string(),
        verifier_policy_hash: SP1_ETHEREUM_FINALITY_SEPOLIA_P0_MANIFEST_HASH.to_string(),
        verifier_program_vkey: SP1_ETHEREUM_FINALITY_SEPOLIA_P0_PROGRAM_VKEY.to_string(),
        verifier_proof_encoding: NAV_SP1_PROOF_ENCODING_GROTH16.to_string(),
        max_proof_bytes: DEFAULT_MAX_NAV_SP1_PROOF_BYTES,
        max_public_values_bytes: DEFAULT_MAX_NAV_SP1_PUBLIC_VALUES_BYTES,
        max_snapshot_age_blocks: 7_200,
        challenge_window_blocks: 1,
        max_epoch_gap_blocks: 7_200,
        settle_deadline_blocks: 7_200,
        min_challenge_bond: 0,
        min_attestations: 0,
        minimum_confirmations: 0,
        activation_height: 100,
        expires_at_height: 10_000,
    };
    profile.validate().expect("Ethereum route profile");
    assert_eq!(
        profile.source_domain(),
        "erc20_bridge_vault:11155111:0x12f2e6ed1fd447c0eec77ca5890ec7edcb973d22:0x1c7d4b196cb0c7b01d743fbc6116a902379c7238"
    );
    let baseline = profile.profile_hash().expect("profile hash");
    let mut cross_domain = profile.clone();
    cross_domain.source_chain_id = ETHEREUM_MAINNET_CHAIN_ID;
    cross_domain.route_id = VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1.to_string();
    assert_ne!(
        baseline,
        cross_domain.profile_hash().expect("cross-domain hash")
    );
    let mut cross_vkey = profile;
    cross_vkey.verifier_program_vkey = format!("0x{}", "55".repeat(32));
    assert_ne!(
        baseline,
        cross_vkey.profile_hash().expect("cross-vkey hash")
    );
}

#[test]
fn ethereum_ingress_public_values_are_canonical_and_source_kind_is_proof_native() {
    let values = PfUsdcEthereumIngressPublicValuesV1 {
        schema: PFUSDC_ETHEREUM_INGRESS_PUBLIC_VALUES_SCHEMA_V1.to_string(),
        route_id: VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1.to_string(),
        source_chain_id: 1,
        route_epoch: 1,
        prior_finalized_beacon_root: "01".repeat(32),
        prior_finalized_slot: 100,
        prior_sync_committee_root: "11".repeat(32),
        finalized_beacon_root: "02".repeat(32),
        finalized_slot: 132,
        current_sync_committee_root: "11".repeat(32),
        finalized_execution_block_hash: "03".repeat(32),
        finalized_execution_block_number: 1_000,
        execution_state_root: "04".repeat(32),
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        vault_runtime_code_hash: "05".repeat(32),
        token_address: "0x2222222222222222222222222222222222222222".to_string(),
        token_runtime_code_hash: "06".repeat(32),
        depositor: "0x3333333333333333333333333333333333333333".to_string(),
        pftl_recipient: "pf-eth-ingress-test".to_string(),
        pftl_recipient_hash: vault_bridge_pftl_recipient_hash("pf-eth-ingress-test")
            .expect("recipient hash"),
        amount_atoms: 10,
        nonce: "08".repeat(32),
        route_binding: "09".repeat(32),
        deposit_id: "0a".repeat(32),
        evidence_root: "0c".repeat(48),
        manifest_hash: "0d".repeat(32),
        deposit_nullifier: "0e".repeat(32),
        total_obligations_atoms: "10".to_string(),
        vault_token_balance_atoms: "10".to_string(),
    };
    let encoded = serde_cbor::to_vec(&values).expect("encode");
    assert_eq!(
        PfUsdcEthereumIngressPublicValuesV1::from_canonical_bytes(&encoded).expect("decode"),
        values
    );
    let mut pfeth_values = values.clone();
    pfeth_values.schema = PFETH_ETHEREUM_INGRESS_PUBLIC_VALUES_SCHEMA_V1.to_string();
    pfeth_values.route_id = VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_WETH_V1.to_string();
    pfeth_values.token_address = ETHEREUM_MAINNET_WETH9_ADDRESS.to_string();
    pfeth_values
        .validate()
        .expect("pfETH shares the canonical wire layout under a distinct schema");

    let mut underbacked = values.clone();
    underbacked.vault_token_balance_atoms = "9".to_string();
    assert!(underbacked.validate().is_err());

    let mut evidence = VaultBridgeDepositEvidence {
        source_chain_id: 1,
        vault_address: values.vault_address,
        token_address: values.token_address,
        depositor: values.depositor,
        pftl_recipient: values.pftl_recipient,
        pftl_recipient_hash: values.pftl_recipient_hash,
        amount_atoms: values.amount_atoms,
        nonce: values.nonce,
        route_binding: values.route_binding,
        deposit_id: String::new(),
        block_hash: values.finalized_execution_block_hash.clone(),
        tx_hash: "0b".repeat(32),
        log_index: 0,
    };
    evidence.deposit_id = vault_bridge_deposit_id(&evidence).expect("deposit id");
    let operation = VaultBridgeDepositProposeOperation {
        proposer: "proposer".to_string(),
        asset_id: "aa".repeat(48),
        evidence_root: "bb".repeat(48),
        evidence,
        policy_hash: "cc".repeat(48),
        source_proof_kind: SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1.to_string(),
        source_proof_hash: "dd".repeat(48),
        source_public_values_hash: "ee".repeat(48),
        source_proof_bytes: vec![1],
        source_public_values: encoded,
        expires_at_height: 100,
    };
    // Evidence-root mismatch is checked separately during execution; type
    // validation proves the new kind is classified as proof-native.
    operation
        .validate()
        .expect("proof-native Ethereum operation");
    let mut missing = operation;
    missing.source_proof_bytes.clear();
    assert!(missing.validate().is_err());
}

#[test]
fn pftl_uniswap_return_burn_id_binds_burn_height() {
    let native_nav_asset_id = "65".repeat(48);
    let burn_id = pftl_uniswap_return_burn_id_from_fields(
        1,
        "0x1111111111111111111111111111111111111111",
        "0x3333333333333333333333333333333333333333",
        &native_nav_asset_id,
        "0x5555555555555555555555555555555555555555",
        "pf124071fd53a12ca4556b7aa1f5ec98b585e73468",
        40,
        &"ab".repeat(32),
        20,
    )
    .expect("return burn id");
    let different_height = pftl_uniswap_return_burn_id_from_fields(
        1,
        "0x1111111111111111111111111111111111111111",
        "0x3333333333333333333333333333333333333333",
        &native_nav_asset_id,
        "0x5555555555555555555555555555555555555555",
        "pf124071fd53a12ca4556b7aa1f5ec98b585e73468",
        40,
        &"ab".repeat(32),
        21,
    )
    .expect("return burn id");
    assert_eq!(burn_id.len(), 64);
    assert_ne!(burn_id, different_height);
}

#[test]
fn pftl_uniswap_non_consumption_proof_hash_binds_refund_height() {
    let packet_hash = "66".repeat(48);
    let commitment = pftl_uniswap_non_consumption_proof_hash("pftl-uniswap-a651", &packet_hash, 13)
        .expect("commitment");
    let different_height =
        pftl_uniswap_non_consumption_proof_hash("pftl-uniswap-a651", &packet_hash, 14)
            .expect("commitment");
    assert_eq!(commitment.len(), 96);
    assert_ne!(commitment, different_height);
}

#[test]
fn legacy_vault_bridge_withdrawal_packet_without_domain_binding_loads_but_is_not_valid() {
    let json = format!(
        r#"{{
                "pftl_chain_id": 13299438584480955342,
                "vault_bridge_asset_id": "{asset_id}",
                "burn_tx_id": "{burn_tx_id}",
                "withdrawal_id": "{withdrawal_id}",
                "recipient": "0x1455bd7fbfbf92a171ef36025e13959e3b0ad8c0",
                "amount_atoms": 1,
                "source_bucket_id": "{bucket_id}",
                "destination_hash": "{destination_hash}",
                "finalized_height": 46,
                "evidence_root": "{evidence_root}"
            }}"#,
        asset_id = "aa".repeat(48),
        burn_tx_id = "bb".repeat(48),
        withdrawal_id = "cc".repeat(48),
        bucket_id = "dd".repeat(48),
        destination_hash = "ee".repeat(48),
        evidence_root = "ff".repeat(48),
    );
    let packet: VaultBridgeWithdrawalPacket =
        serde_json::from_str(&json).expect("legacy packet loads");

    assert_eq!(packet.source_chain_id, 0);
    assert!(packet.vault_address.is_empty());
    assert!(packet.token_address.is_empty());
    assert!(packet.is_legacy_domainless());
    assert!(packet.validate().is_err());
    assert!(vault_bridge_withdrawal_packet_hash(&packet).is_err());
    assert!(vault_bridge_withdrawal_packet_evm_digest(&packet).is_err());
}

#[test]
fn legacy_vault_bridge_redemption_domainless_packet_validates_as_state_record_only() {
    let chain_id = "postfiat-local";
    let issuer = "pfissuer000000000000000000000000000000000";
    let owner = "pfholder00000000000000000000000000000000";
    let asset = AssetDefinition::new(chain_id, issuer, "USDC", 1, 6).expect("asset");
    let source_domain = "erc20_bridge_vault:42161:0x1111111111111111111111111111111111111111:0x2222222222222222222222222222222222222222";
    let bucket =
        VaultBridgeBucketState::new(asset.asset_id.clone(), source_domain, "11".repeat(48), 10)
            .expect("bucket");
    let mut redemption = VaultBridgeRedemption::new(
        chain_id,
        owner,
        issuer,
        asset.asset_id.clone(),
        bucket.bucket_id.clone(),
        source_domain,
        7,
        1_000_000,
        1,
        "22".repeat(48),
        "evm-erc20:42161:0x3333333333333333333333333333333333333333",
        "44".repeat(48),
        11,
    )
    .expect("redemption");

    redemption.withdrawal_packet.source_chain_id = 0;
    redemption.withdrawal_packet.vault_address.clear();
    redemption.withdrawal_packet.token_address.clear();
    redemption.withdrawal_packet_hash = "55".repeat(48);
    redemption.withdrawal_packet_evm_digest = "66".repeat(32);

    assert!(redemption.withdrawal_packet.is_legacy_domainless());
    assert!(redemption.withdrawal_packet.validate().is_err());
    assert!(vault_bridge_withdrawal_packet_hash(&redemption.withdrawal_packet).is_err());
    assert!(vault_bridge_withdrawal_packet_evm_digest(&redemption.withdrawal_packet).is_err());
    redemption
        .validate_for_chain(chain_id)
        .expect("legacy record remains state-valid");

    let mut ledger = LedgerState::new_with_assets(Vec::new(), vec![asset], Vec::new());
    ledger.vault_bridge_bucket_states.push(bucket);
    ledger.vault_bridge_redemptions.push(redemption);
    ledger
        .validate_asset_state(chain_id)
        .expect("legacy redemption must not brick unrelated state transitions");
}

#[test]
fn vault_bridge_withdrawal_packet_evm_digest_matches_solidity_abi_vector() {
    let packet = VaultBridgeWithdrawalPacket {
        pftl_chain_id: 65_100,
        source_chain_id: 42_161,
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        token_address: "0x3333333333333333333333333333333333333333".to_string(),
        vault_bridge_asset_id: "aa".repeat(48),
        burn_tx_id: "bb".repeat(48),
        withdrawal_id: "cc".repeat(48),
        recipient: "0x2222222222222222222222222222222222222222".to_string(),
        amount_atoms: 1_000_000,
        source_bucket_id: "dd".repeat(48),
        destination_hash: "ee".repeat(48),
        finalized_height: 77,
        evidence_root: "11".repeat(48),
    };
    let digest = vault_bridge_withdrawal_packet_evm_digest(&packet).expect("evm digest");
    assert_eq!(
        digest,
        "faf77ea9f7590b08fdaa1ce11263a0d952781118a867e0dbfe99c34e31c8e0c3"
    );
}

#[test]
fn pftl_uniswap_receipt_merkle_proof_is_bounded_and_tamper_evident() {
    let mut receipts = (1_u64..=5)
        .map(|height| {
            let mut receipt = PftlUniswapConsensusReceipt {
                redemption_settlement: None,
                receipt_hash: "00".repeat(48),
                transition: "export_debit".to_string(),
                route_id: "a666-mainnet".to_string(),
                state_before_hash: format!("{:096x}", height),
                state_after_hash: format!("{:096x}", height + 10),
                packet_hash: Some(format!("{:096x}", height + 20)),
                burn_event_hash: None,
                wallet: Some("bob".to_string()),
                amount_atoms: Some(250_000_000_000),
                block_height: height,
            };
            receipt.receipt_hash = pftl_uniswap_consensus_receipt_computed_hash(&receipt);
            receipt
        })
        .collect::<Vec<_>>();
    receipts.reverse();
    let root = pftl_uniswap_consensus_receipt_root(&receipts).expect("root");
    let hashes = receipts
        .iter()
        .map(|receipt| receipt.receipt_hash.clone())
        .collect::<Vec<_>>();
    for target in &hashes {
        let proof = pftl_uniswap_consensus_receipt_merkle_proof(&hashes, target).expect("proof");
        assert!(proof.steps.len() <= 3);
        verify_pftl_uniswap_consensus_receipt_merkle_proof(&root, target, &proof)
            .expect("valid proof");
        let mut tampered = proof;
        tampered.steps[0].sibling_hash = "ff".repeat(48);
        assert!(
            verify_pftl_uniswap_consensus_receipt_merkle_proof(&root, target, &tampered).is_err()
        );
    }
}

#[test]
fn pftl_uniswap_private_primary_subscription_receipt_is_canonical() {
    let mut receipt = PftlUniswapConsensusReceipt {
        redemption_settlement: None,
        receipt_hash: "00".repeat(48),
        transition: "private_primary_subscription".to_string(),
        route_id: "a666-mainnet".to_string(),
        state_before_hash: "11".repeat(48),
        state_after_hash: "22".repeat(48),
        packet_hash: Some("33".repeat(48)),
        burn_event_hash: None,
        wallet: Some("bob".to_string()),
        amount_atoms: Some(1_000_000),
        block_height: 377,
    };
    receipt.receipt_hash = pftl_uniswap_consensus_receipt_computed_hash(&receipt);
    receipt
        .validate()
        .expect("private primary subscription receipt must be canonical");

    receipt.transition = "private_primary_subscription_typo".to_string();
    assert_eq!(
        receipt.validate().unwrap_err(),
        "unsupported pftl_uniswap receipt transition"
    );
}

#[test]
fn pftl_uniswap_mint_packet_v2_digest_is_stable_and_receipt_independent() {
    let mut packet = PftlUniswapMintPacketV2 {
        route_config_digest: "11".repeat(48),
        source_packet_hash: "22".repeat(48),
        reservation_id: "aa".repeat(48),
        source_receipt_hash: "33".repeat(48),
        source_receipt_root: "44".repeat(48),
        settlement_asset_id: "55".repeat(48),
        native_nav_asset_id: "66".repeat(48),
        pricing_reserve_packet_hash: "77".repeat(48),
        policy_hash_commitment: "88".repeat(32),
        route_epoch: 7,
        pricing_nav_epoch: 9,
        deadline_seconds: 1_800_000_000,
        nonce: "99".repeat(32),
        destination_chain_id: 1,
        destination_controller: "0x1111111111111111111111111111111111111111".to_string(),
        wrapped_token: "0x2222222222222222222222222222222222222222".to_string(),
        ethereum_recipient: "0x3333333333333333333333333333333333333333".to_string(),
        mint_amount_atoms: 250_000_000_000,
        settlement_value_atoms: 251_250_000_000,
    };
    let digest = packet.evm_digest().expect("digest");
    assert_eq!(
        digest,
        "a8bfc40472aed2c1cc514509249c8d0477962a41f262545dd53e24550d8c67c3"
    );
    packet.source_receipt_hash = "aa".repeat(48);
    packet.source_receipt_root = "bb".repeat(48);
    assert_eq!(packet.evm_digest().expect("digest"), digest);
    packet.reservation_id = "ab".repeat(48);
    assert_ne!(packet.evm_digest().expect("digest"), digest);
}

#[test]
fn nav_mint_vault_bridge_settlement_signing_bytes_are_optional_and_committed() {
    let legacy = NavMintAtNavOperation {
        issuer: "pfissuer000000000000000000000000000000000".to_string(),
        to: "pfsubscriber000000000000000000000000000000".to_string(),
        asset_id: "aa".repeat(48),
        amount: 5,
        epoch: 1,
        reserve_packet_hash: "bb".repeat(48),
        settlement_asset_id: String::new(),
        settlement_bucket_id: String::new(),
        settlement_allocation_id: String::new(),
        settlement_amount_atoms: 0,
    };
    legacy.validate().expect("legacy mint validates");
    assert!(!legacy.has_vault_bridge_settlement());
    let legacy_bytes = String::from_utf8(legacy.signing_bytes()).expect("legacy bytes");
    assert!(!legacy_bytes.contains("settlement_asset_id"));

    let mut settled = legacy.clone();
    settled.settlement_asset_id = "cc".repeat(48);
    settled.settlement_bucket_id = "dd".repeat(48);
    settled.settlement_allocation_id = "ee".repeat(48);
    settled.settlement_amount_atoms = 5_000_000;
    settled.validate().expect("settled mint validates");
    assert!(settled.has_vault_bridge_settlement());
    let settled_bytes = String::from_utf8(settled.signing_bytes()).expect("settled bytes");
    assert_ne!(legacy_bytes, settled_bytes);
    assert!(settled_bytes.contains("settlement_asset_id="));
    assert!(settled_bytes.contains("settlement_amount_atoms=5000000"));
}

#[test]
fn vault_bridge_nav_subscription_allocate_operation_commits_kind_and_source() {
    let operation = VaultBridgeNavSubscriptionAllocateOperation {
        operator: "pfissuer000000000000000000000000000000000".to_string(),
        nav_asset_id: "aa".repeat(48),
        settlement_asset_id: "bb".repeat(48),
        settlement_bucket_id: "cc".repeat(48),
        settlement_receipt_id: "dd".repeat(48),
        settlement_amount_atoms: 5_000_000,
        consume_supply_owner: None,
        consume_supply_allocation_id: None,
        nav_recipient: None,
        subscription_id: None,
    };
    operation.validate().expect("operation validates");
    let asset_operation = AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(operation);
    assert_eq!(
        asset_operation.transaction_kind(),
        VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND
    );
    assert!(asset_operation.source_matches("pfissuer000000000000000000000000000000000"));
    let signing_bytes = String::from_utf8(asset_operation.signing_bytes()).expect("signing bytes");
    assert!(signing_bytes.contains("operation=vault_bridge_nav_subscription_allocate"));
    assert!(signing_bytes.contains("settlement_amount_atoms=5000000"));

    let consume_supply_operation = AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(
        VaultBridgeNavSubscriptionAllocateOperation {
            operator: "pfissuer000000000000000000000000000000000".to_string(),
            nav_asset_id: "aa".repeat(48),
            settlement_asset_id: "bb".repeat(48),
            settlement_bucket_id: "cc".repeat(48),
            settlement_receipt_id: "dd".repeat(48),
            settlement_amount_atoms: 5_000_000,
            consume_supply_owner: Some("pfholder000000000000000000000000000000000".to_string()),
            consume_supply_allocation_id: Some("ee".repeat(48)),
            nav_recipient: Some("pfholder000000000000000000000000000000000".to_string()),
            subscription_id: Some("navsub-0001".to_string()),
        },
    );
    consume_supply_operation
        .validate()
        .expect("consume supply operation validates");
    assert!(consume_supply_operation.source_matches("pfholder000000000000000000000000000000000"));
    assert!(!consume_supply_operation.source_matches("pfissuer000000000000000000000000000000000"));
    let consume_signing_bytes =
        String::from_utf8(consume_supply_operation.signing_bytes()).expect("consume signing bytes");
    assert!(consume_signing_bytes.contains("consume_supply_owner="));
    assert!(consume_signing_bytes.contains("consume_supply_allocation_id="));
    assert!(consume_signing_bytes.contains("nav_recipient="));
    assert!(consume_signing_bytes.contains("subscription_id=navsub-0001"));
}

#[test]
fn vault_bridge_source_root_is_sorted_and_commits_bucket_fields() {
    let asset_id = "aa".repeat(48);
    let policy_hash = "42".repeat(48);
    let mut left = VaultBridgeBucketState::new(
        asset_id.clone(),
        "erc20_bridge_primary_source",
        policy_hash.clone(),
        10,
    )
    .expect("left bucket");
    left.gross_receipt_atoms = 10_000_099;
    left.counted_value_atoms = 9_975_098;
    let mut right = VaultBridgeBucketState::new(
        asset_id.clone(),
        "erc20_bridge_secondary_source",
        policy_hash,
        11,
    )
    .expect("right bucket");
    right.gross_receipt_atoms = 1_000_000;
    right.counted_value_atoms = 1_000_000;

    let sorted_root = vault_bridge_source_root_for_asset(&[left.clone(), right.clone()], &asset_id)
        .expect("sorted root");
    let reversed_root = vault_bridge_source_root_for_asset(&[right, left.clone()], &asset_id)
        .expect("reversed root");
    assert_eq!(sorted_root, reversed_root);

    left.outstanding_vault_bridge_atoms = 5_000_000;
    let changed_root =
        vault_bridge_source_root_for_asset(&[left], &asset_id).expect("changed root");
    assert_ne!(sorted_root, changed_root);
}

#[test]
fn vault_bridge_bucket_impairment_factor_is_deterministic() {
    let asset_id = "aa".repeat(48);
    let policy_hash = "42".repeat(48);
    let mut bucket =
        VaultBridgeBucketState::new(asset_id, "erc20_bridge_primary_source", policy_hash, 10)
            .expect("bucket");
    bucket.counted_value_atoms = 3_000_000;
    bucket.outstanding_vault_bridge_atoms = 4_000_000;
    assert!(bucket.validate().is_err());

    bucket.status = VAULT_BRIDGE_BUCKET_STATUS_IMPAIRED.to_string();
    bucket.impairment_factor_bps = 7_501;
    assert!(bucket.validate().is_err());

    bucket.impairment_factor_bps = 7_500;
    bucket
        .validate()
        .expect("impaired bucket with exact factor");
}

fn pfusdc_ingress_public_values_fixture() -> PfUsdcIngressPublicValuesV3 {
    let mut values = PfUsdcIngressPublicValuesV3 {
        schema: PFUSDC_INGRESS_PUBLIC_VALUES_SCHEMA_V3.to_string(),
        proof_program_version: 3,
        pftl_chain_id: "postfiat-devnet".to_string(),
        pftl_genesis_hash: "01".repeat(48),
        pftl_protocol_version: 1,
        route_profile_hash: "02".repeat(48),
        route_epoch: 7,
        ethereum_chain_id: 1,
        prior_ethereum_finalized_beacon_root: "15".repeat(32),
        prior_ethereum_finalized_slot: 12_344,
        ethereum_finalized_beacon_root: "03".repeat(32),
        ethereum_finalized_slot: 12_345,
        arbitrum_chain_id: 42_161,
        arbitrum_rollup_address: "0x1111111111111111111111111111111111111111".to_string(),
        arbitrum_rollup_runtime_code_hash: "16".repeat(32),
        rollup_latest_confirmed_storage_slot: "17".repeat(32),
        arbitrum_assertion_hash: "04".repeat(32),
        assertion_l2_block_hash: "05".repeat(32),
        assertion_l2_state_root: "18".repeat(32),
        assertion_send_root: "06".repeat(32),
        output_index: 3,
        output_item_hash: "07".repeat(32),
        output_l2_block_number: 98_765,
        output_l1_block_number: 22_345_678,
        output_timestamp: 1_700_000_000,
        output_sender: "0x2222222222222222222222222222222222222222".to_string(),
        output_destination: "0x5555555555555555555555555555555555555555".to_string(),
        ingress_anchor_runtime_code_hash: "19".repeat(32),
        output_calldata_hash: "08".repeat(32),
        vault_address: "0x2222222222222222222222222222222222222222".to_string(),
        vault_runtime_code_hash: "09".repeat(32),
        token_address: "0x3333333333333333333333333333333333333333".to_string(),
        token_runtime_code_hash: "0a".repeat(32),
        depositor: "0x4444444444444444444444444444444444444444".to_string(),
        pftl_recipient: "pfrecipient000000000000000000000000000000000".to_string(),
        pftl_recipient_hash: "0b".repeat(32),
        amount_atoms: 1_000_000,
        nonce: "0c".repeat(32),
        route_binding: "0d".repeat(32),
        deposit_id: "0e".repeat(32),
        evidence_root: "0f".repeat(48),
        public_values_commitment: String::new(),
    };
    values.seal().expect("seal ingress fixture");
    values
}

#[test]
fn pfusdc_ingress_public_values_round_trip_is_canonical_and_strict() {
    let values = pfusdc_ingress_public_values_fixture();
    let bytes = values
        .canonical_bytes_without_commitment()
        .expect("canonical ingress bytes");
    let decoded =
        PfUsdcIngressPublicValuesV3::from_canonical_bytes(&bytes).expect("strict ingress decode");
    assert_eq!(decoded, values);

    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(PfUsdcIngressPublicValuesV3::from_canonical_bytes(&trailing).is_err());

    let mut wrong_tag = bytes.clone();
    let first_tag = b"PFTL-PFUSDC-TIER4".len() + 4 + PFUSDC_INGRESS_PUBLIC_VALUES_SCHEMA_V3.len();
    wrong_tag[first_tag + 1] = 2;
    assert!(PfUsdcIngressPublicValuesV3::from_canonical_bytes(&wrong_tag).is_err());
}

#[test]
fn pfusdc_ingress_commitment_changes_for_each_field_class() {
    let original = pfusdc_ingress_public_values_fixture();
    let commitment = original.expected_commitment().expect("original commitment");
    let mut mutations = Vec::new();

    let mut value = original.clone();
    value.route_epoch += 1;
    mutations.push(value);
    let mut value = original.clone();
    value.ethereum_finalized_beacon_root = "10".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.assertion_send_root = "11".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.arbitrum_rollup_runtime_code_hash = "1a".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.rollup_latest_confirmed_storage_slot = "1b".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.assertion_l2_state_root = "1c".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.output_sender = "0x6666666666666666666666666666666666666666".to_string();
    mutations.push(value);
    let mut value = original.clone();
    value.ingress_anchor_runtime_code_hash = "1d".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.vault_address = "0x5555555555555555555555555555555555555555".to_string();
    mutations.push(value);
    let mut value = original.clone();
    value.output_item_hash = "12".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.amount_atoms += 1;
    mutations.push(value);
    let mut value = original.clone();
    value.pftl_recipient.push('1');
    mutations.push(value);
    let mut value = original.clone();
    value.route_binding = "13".repeat(32);
    mutations.push(value);
    let mut value = original.clone();
    value.evidence_root = "14".repeat(48);
    mutations.push(value);

    for mut value in mutations {
        value.public_values_commitment.clear();
        assert_ne!(
            value.expected_commitment().expect("mutated commitment"),
            commitment
        );
    }
}

#[test]
fn pfusdc_finality_state_requires_retained_ancestry_and_monotonic_advance() {
    let values = pfusdc_ingress_public_values_fixture();
    let initial = EthereumArbitrumCheckpointV1 {
        ethereum_finalized_beacon_root: values.prior_ethereum_finalized_beacon_root.clone(),
        ethereum_finalized_slot: values.prior_ethereum_finalized_slot,
        arbitrum_assertion_hash: "20".repeat(32),
        assertion_l2_block_hash: "21".repeat(32),
        assertion_send_root: "22".repeat(32),
    };
    let mut state = EthereumArbitrumFinalityStateV2 {
        schema: ETHEREUM_ARBITRUM_FINALITY_STATE_SCHEMA_V2.to_string(),
        route_profile_hash: values.route_profile_hash.clone(),
        route_epoch: values.route_epoch,
        ethereum_chain_id: values.ethereum_chain_id,
        arbitrum_chain_id: values.arbitrum_chain_id,
        arbitrum_rollup_address: values.arbitrum_rollup_address.clone(),
        arbitrum_rollup_runtime_code_hash: format!(
            "0x{}",
            values.arbitrum_rollup_runtime_code_hash
        ),
        rollup_latest_confirmed_storage_slot: values.rollup_latest_confirmed_storage_slot.clone(),
        vault_address: values.vault_address.clone(),
        vault_runtime_code_hash: format!("0x{}", values.vault_runtime_code_hash),
        token_address: values.token_address.clone(),
        token_runtime_code_hash: format!("0x{}", values.token_runtime_code_hash),
        ethereum_ingress_anchor_address: values.output_destination.clone(),
        ethereum_ingress_anchor_runtime_code_hash: format!(
            "0x{}",
            values.ingress_anchor_runtime_code_hash
        ),
        fast_ingress_verifier: None,
        latest: initial.clone(),
        retained: vec![initial],
    };
    let before = state
        .state_commitment_bytes()
        .expect("initial state commitment");
    state
        .verify_and_advance(&values)
        .expect("valid finality advance");
    assert_eq!(
        state.latest.ethereum_finalized_slot,
        values.ethereum_finalized_slot
    );
    assert_ne!(
        state
            .state_commitment_bytes()
            .expect("advanced state commitment"),
        before
    );

    // An idempotent proof of the already-retained result remains admissible.
    state
        .verify_and_advance(&values)
        .expect("retained checkpoint replay is idempotent");

    let mut unknown_parent = values.clone();
    unknown_parent.prior_ethereum_finalized_beacon_root = "25".repeat(32);
    assert!(state.verify_and_advance(&unknown_parent).is_err());

    let mut conflict = values.clone();
    conflict.assertion_send_root = "26".repeat(32);
    assert!(state.verify_and_advance(&conflict).is_err());

    let mut route_mutations = Vec::new();
    let mut value = values.clone();
    value.arbitrum_rollup_runtime_code_hash = "27".repeat(32);
    route_mutations.push(value);
    let mut value = values.clone();
    value.rollup_latest_confirmed_storage_slot = "28".repeat(32);
    route_mutations.push(value);
    let mut value = values.clone();
    value.vault_address = "0x6666666666666666666666666666666666666666".to_string();
    route_mutations.push(value);
    let mut value = values.clone();
    value.output_sender = "0x6666666666666666666666666666666666666666".to_string();
    route_mutations.push(value);
    let mut value = values.clone();
    value.vault_runtime_code_hash = "29".repeat(32);
    route_mutations.push(value);
    let mut value = values.clone();
    value.token_address = "0x7777777777777777777777777777777777777777".to_string();
    route_mutations.push(value);
    let mut value = values.clone();
    value.token_runtime_code_hash = "2a".repeat(32);
    route_mutations.push(value);
    let mut value = values.clone();
    value.output_destination = "0x8888888888888888888888888888888888888888".to_string();
    route_mutations.push(value);
    let mut value = values;
    value.ingress_anchor_runtime_code_hash = "2b".repeat(32);
    route_mutations.push(value);
    assert!(route_mutations
        .iter()
        .all(|mutation| state.clone().verify_and_advance(mutation).is_err()));
}

#[test]
fn fastswap_hash48_newtypes_round_trip_json_and_cbor() {
    let root = FastSwapCommitteeRootV1([0x5a; 48]);

    let json = serde_json::to_vec(&root).expect("encode hash48 JSON");
    assert_eq!(
        serde_json::from_slice::<FastSwapCommitteeRootV1>(&json).expect("decode hash48 JSON"),
        root
    );

    let cbor = serde_cbor::to_vec(&root).expect("encode hash48 CBOR");
    assert_eq!(
        serde_cbor::from_slice::<FastSwapCommitteeRootV1>(&cbor).expect("decode hash48 CBOR bytes"),
        root
    );
}

#[test]
fn pftl_source_selections_are_signed() {
    let reserve: PftlUniswapOrderReserveOperation = serde_json::from_value(serde_json::json!({
        "subscriber":"pfholder", "route_id":"route", "reservation_id":"11".repeat(48),
        "ethereum_recipient":"0x1111111111111111111111111111111111111111",
        "route_epoch":1,"policy_epoch":1,"policy_hash":"22".repeat(48),
        "mint_amount_atoms":1000000,"max_settlement_value_atoms":1005000,"expires_at_height":100
    }))
    .unwrap();
    let legacy = reserve.signing_bytes();
    let mut source = reserve.clone();
    source.settlement_source_asset_id = Some("33".repeat(48));
    source.validate().unwrap();
    assert!(source.signing_bytes().starts_with(&legacy));
    assert_ne!(source.signing_bytes(), legacy);
    source.settlement_source_asset_id = Some("44".repeat(48));
    assert_ne!(source.signing_bytes(), {
        let mut r = reserve.clone();
        r.settlement_source_asset_id = Some("33".repeat(48));
        r.signing_bytes()
    });
    assert!(!serde_json::to_value(&reserve)
        .unwrap()
        .as_object()
        .unwrap()
        .contains_key("settlement_source_asset_id"));
    source.settlement_source_asset_id = Some("bad\nsource=other".to_string());
    assert!(source.validate().is_err());

    let mut redeem: PftlUniswapPrimaryRedeemOperation=serde_json::from_value(serde_json::json!({
        "owner":"pfholder","settlement_recipient":"pfholder","route_id":"route","redemption_nonce":"55".repeat(32),
        "nav_amount_atoms":1000000,"min_settlement_value_atoms":999500,"route_epoch":1,"policy_epoch":1,
        "policy_hash":"22".repeat(48),"pricing_nav_epoch":1,"pricing_reserve_packet_hash":"66".repeat(48),"expires_at_height":100
    })).unwrap();
    let legacy = redeem.signing_bytes();
    redeem.settlement_source_asset_id = Some("33".repeat(48));
    redeem.validate().unwrap();
    assert!(redeem.signing_bytes().starts_with(&legacy));
    assert_ne!(redeem.signing_bytes(), legacy);
}

#[test]
fn pftl_source_governance_signs_unchanged_disabled_and_selected_states() {
    let mut policy = PftlUniswapPrimaryMarketPolicyV2 {
        spread_recipient: None,
        policy_hash: String::new(),
        policy_epoch: 2,
        issue_multiplier_bps: 10050,
        redeem_multiplier_bps: 9995,
        issue_capacity_atoms: 100000000,
        redeem_capacity_atoms: 100000000,
        max_order_atoms: 10000000,
        min_order_atoms: 1,
        valid_from_height: 1,
        expires_at_height: 100,
        max_nav_age_blocks: 100,
        pricing_nav_epoch: 1,
        pricing_reserve_packet_hash: "11".repeat(48),
    };
    policy.policy_hash = policy.computed_hash();
    let mut op = PftlUniswapRouteEpochAdvanceOperation {
        settlement_source_asset_ids: None,
        operator: "pfissuer".to_string(),
        route_id: "route".to_string(),
        prior_route_epoch: 1,
        next_route_epoch: 2,
        next_route_config_digest: "22".repeat(48),
        live_value_enabled: true,
        next_primary_market_policy: policy,
    };
    op.validate().unwrap();
    let unchanged = op.signing_bytes();
    op.settlement_source_asset_ids = Some(Vec::new());
    op.validate().unwrap();
    let disabled = op.signing_bytes();
    assert_ne!(unchanged, disabled);
    op.settlement_source_asset_ids = Some(vec!["33".repeat(48)]);
    op.validate().unwrap();
    assert_ne!(disabled, op.signing_bytes());
    let selected = op.signing_bytes();
    op.settlement_source_asset_ids = Some(vec!["44".repeat(48)]);
    assert_ne!(selected, op.signing_bytes());
    op.settlement_source_asset_ids = Some(vec!["33".repeat(48), "33".repeat(48)]);
    assert!(op.validate().is_err());
}

#[test]
fn pftl_uniswap_route_bridge_policy_update_json_and_preimage_are_canonical() {
    let wire = serde_json::json!({
        "operation": "pftl_uniswap_route_bridge_policy_update",
        "issuer": "pf-issuer",
        "route_id": "pftl-a666-ethereum-wA666-usdc-v1",
        "authority_epoch": 2,
        "committee_root": "ab".repeat(48),
        "minimum_confirmations": 12,
        "handoff_controller_code_hash": "cd".repeat(32),
        "wrapped_navcoin_code_hash": "ef".repeat(32),
    });
    let operation: AssetTransactionOperation =
        serde_json::from_value(wire.clone()).expect("decode bridge policy update");
    assert_eq!(
        operation.transaction_kind(),
        PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND
    );
    operation.validate().expect("valid bridge policy update");
    assert_eq!(serde_json::to_value(&operation).expect("encode"), wire);
    assert_eq!(
        String::from_utf8(operation.signing_bytes()).expect("utf8 preimage"),
        format!(
            "operation=pftl_uniswap_route_bridge_policy_update\nissuer=pf-issuer\nroute_id=pftl-a666-ethereum-wA666-usdc-v1\nauthority_epoch=2\ncommittee_root={}\nminimum_confirmations=12\nhandoff_controller_code_hash={}\nwrapped_navcoin_code_hash={}\n",
            "ab".repeat(48),
            "cd".repeat(32),
            "ef".repeat(32),
        )
    );
    let AssetTransactionOperation::PftlUniswapRouteBridgePolicyUpdate(update) = &operation else {
        panic!("wrong variant");
    };
    let policy = update.ethereum_verification_policy().expect("policy");
    assert_eq!(policy.committee_root.0, [0xab; 48]);
    assert_eq!(policy.handoff_controller_code_hash, [0xcd; 32]);
    assert!(operation.source_matches("pf-issuer") && !operation.source_matches("pf-reserve"));
    for (field, value) in [
        ("authority_epoch", serde_json::json!(1)),
        ("committee_root", serde_json::json!("AB".repeat(48))),
        ("minimum_confirmations", serde_json::json!(0)),
        (
            "wrapped_navcoin_code_hash",
            serde_json::json!("00".repeat(32)),
        ),
    ] {
        let mut bad = wire.clone();
        bad[field] = value;
        let decoded: AssetTransactionOperation = serde_json::from_value(bad).expect("decode");
        assert!(decoded.validate().is_err(), "{field} must be rejected");
    }
}

/// R2-1: the Ethereum ingress lane published where its light-client proof
/// started (`prior_finalized_beacon_root` / `prior_finalized_slot`) and the
/// chain never compared those fields with anything, so a prover could begin from
/// a store they invented -- their own sync committee -- and "prove" a deposit
/// that never happened. These tests pin the comparison that closes it.
fn beacon_anchor_fixture() -> (
    PfUsdcBeaconFinalityStateV1,
    PfUsdcEthereumIngressPublicValuesV1,
) {
    let state = PfUsdcBeaconFinalityStateV1 {
        schema: PFUSDC_BEACON_FINALITY_STATE_SCHEMA_V1.to_string(),
        route_profile_hash: "ab".repeat(48),
        route_epoch: 1,
        source_chain_id: 1,
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        token_address: "0x2222222222222222222222222222222222222222".to_string(),
        route_binding: "09".repeat(32),
        finalized_beacon_root: "01".repeat(32),
        finalized_slot: 100,
        current_sync_committee_root: "11".repeat(32),
    };
    let values = PfUsdcEthereumIngressPublicValuesV1 {
        schema: PFUSDC_ETHEREUM_INGRESS_PUBLIC_VALUES_SCHEMA_V1.to_string(),
        route_id: VAULT_BRIDGE_ROUTE_ETHEREUM_MAINNET_USDC_V1.to_string(),
        source_chain_id: 1,
        route_epoch: 1,
        prior_finalized_beacon_root: "01".repeat(32),
        prior_finalized_slot: 100,
        prior_sync_committee_root: "11".repeat(32),
        finalized_beacon_root: "02".repeat(32),
        finalized_slot: 132,
        current_sync_committee_root: "11".repeat(32),
        finalized_execution_block_hash: "03".repeat(32),
        finalized_execution_block_number: 1_000,
        execution_state_root: "04".repeat(32),
        vault_address: "0x1111111111111111111111111111111111111111".to_string(),
        vault_runtime_code_hash: "05".repeat(32),
        token_address: "0x2222222222222222222222222222222222222222".to_string(),
        token_runtime_code_hash: "06".repeat(32),
        depositor: "0x3333333333333333333333333333333333333333".to_string(),
        pftl_recipient: "pf-eth-ingress-test".to_string(),
        pftl_recipient_hash: vault_bridge_pftl_recipient_hash("pf-eth-ingress-test")
            .expect("recipient hash"),
        amount_atoms: 10,
        nonce: "08".repeat(32),
        route_binding: "09".repeat(32),
        deposit_id: "0a".repeat(32),
        evidence_root: "0c".repeat(48),
        manifest_hash: "0d".repeat(32),
        deposit_nullifier: "0e".repeat(32),
        total_obligations_atoms: "10".to_string(),
        vault_token_balance_atoms: "10".to_string(),
    };
    (state, values)
}

#[test]
fn beacon_anchor_accepts_a_proof_that_starts_at_the_anchor_and_advances_it() {
    let (mut state, values) = beacon_anchor_fixture();
    state.verify_and_advance(&values).expect("conforming proof");
    assert_eq!(state.finalized_beacon_root, "02".repeat(32));
    assert_eq!(state.finalized_slot, 132);
}

#[test]
fn beacon_anchor_rejects_an_invented_starting_state() {
    // The R2-1 attack: the prover begins from a light-client store of their own
    // making. Every other field is well formed.
    let (mut state, mut values) = beacon_anchor_fixture();
    values.prior_finalized_beacon_root = "ff".repeat(32);
    let error = state.verify_and_advance(&values).expect_err("must reject");
    assert!(
        error.contains("does not start from the pinned beacon finality anchor"),
        "{error}"
    );
    assert_eq!(
        state.finalized_slot, 100,
        "anchor must not move on rejection"
    );
}

#[test]
fn beacon_anchor_rejects_a_starting_slot_that_is_not_the_pinned_one() {
    let (mut state, mut values) = beacon_anchor_fixture();
    values.prior_finalized_slot = 99;
    let error = state.verify_and_advance(&values).expect_err("must reject");
    assert!(
        error.contains("does not start from the pinned beacon finality anchor"),
        "{error}"
    );
    assert_eq!(
        state.finalized_slot, 100,
        "anchor must not move on rejection"
    );
}

#[test]
fn beacon_anchor_rejects_replayed_or_rewound_finality() {
    let (mut state, mut values) = beacon_anchor_fixture();
    // Two layers reject this, and that is deliberate: the public values
    // validator refuses a non-advancing slot on its own ("must advance"), and
    // the anchor refuses it again against the pinned slot. Either message is a
    // correct rejection; what matters is that nothing is credited and the
    // anchor does not move.
    values.finalized_slot = 100; // equal to the anchor
    let error = state
        .verify_and_advance(&values)
        .expect_err("must reject equal");
    assert!(
        error.contains("monotonically advance") || error.contains("must advance"),
        "{error}"
    );

    values.finalized_slot = 99; // below the anchor
    let error = state
        .verify_and_advance(&values)
        .expect_err("must reject below");
    assert!(
        error.contains("monotonically advance") || error.contains("must advance"),
        "{error}"
    );
    assert_eq!(
        state.finalized_slot, 100,
        "anchor must not move on rejection"
    );
}

#[test]
fn beacon_anchor_rejects_a_proof_for_another_route() {
    let (mut state, mut values) = beacon_anchor_fixture();
    values.vault_address = "0x9999999999999999999999999999999999999999".to_string();
    let error = state.verify_and_advance(&values).expect_err("must reject");
    assert!(
        error.contains("does not match its pinned finality-state route"),
        "{error}"
    );
}

/// The export proof used to require the A666 multipliers exactly
/// (10050/9995), so no other fee could mint into MetaMask -- the 20 bps
/// one-click target was unreachable. The fee is already bound
/// cryptographically: policy_hash is computed over both multipliers and the
/// mint packet commits it. So the rule is now a guardrail, not a pinned number.
fn spread_policy(issue_bps: u32, redeem_bps: u32) -> PftlUniswapPrimaryMarketPolicyV2 {
    let mut policy = PftlUniswapPrimaryMarketPolicyV2 {
        spread_recipient: None,
        policy_hash: String::new(),
        policy_epoch: 2,
        issue_multiplier_bps: issue_bps,
        redeem_multiplier_bps: redeem_bps,
        issue_capacity_atoms: 100_000_000,
        redeem_capacity_atoms: 100_000_000,
        max_order_atoms: 50_000_000,
        min_order_atoms: 1_000_000,
        valid_from_height: 10,
        expires_at_height: 500_000,
        max_nav_age_blocks: 1_000,
        pricing_nav_epoch: 1,
        pricing_reserve_packet_hash: "4a".repeat(48),
    };
    policy.policy_hash = policy.computed_hash();
    policy
}

#[test]
fn primary_policy_accepts_a_twenty_bps_route() {
    // 20 bps on the buy, 0 on the sell: the one-click checkout target.
    spread_policy(10_020, 10_000)
        .validate()
        .expect("a 20 bps route must be expressible");
}

#[test]
fn primary_policy_still_accepts_the_a666_fee() {
    spread_policy(
        PFTL_UNISWAP_A666_ISSUE_MULTIPLIER_BPS,
        PFTL_UNISWAP_A666_REDEEM_MULTIPLIER_BPS,
    )
    .validate()
    .expect("the existing A666 fee must remain valid");
}

#[test]
fn primary_policy_rejects_an_extortionate_spread() {
    let error = spread_policy(10_000 + PFTL_UNISWAP_MAX_PRIMARY_SPREAD_BPS + 1, 10_000)
        .validate()
        .expect_err("issue spread beyond the guardrail must be refused");
    assert!(
        error.contains("spread exceeds the protocol guardrail"),
        "{error}"
    );

    let error = spread_policy(10_000, 10_000 - PFTL_UNISWAP_MAX_PRIMARY_SPREAD_BPS - 1)
        .validate()
        .expect_err("redemption spread beyond the guardrail must be refused");
    assert!(
        error.contains("spread exceeds the protocol guardrail"),
        "{error}"
    );
}

#[test]
fn primary_policy_still_rejects_pricing_on_the_wrong_side_of_nav() {
    let error = spread_policy(9_999, 10_000)
        .validate()
        .expect_err("issuing below NAV must stay refused");
    assert!(error.contains("at or above NAV"), "{error}");

    let error = spread_policy(10_000, 10_001)
        .validate()
        .expect_err("redeeming above NAV must stay refused");
    assert!(error.contains("at or above NAV"), "{error}");
}

#[test]
fn changing_a_multiplier_changes_the_policy_hash() {
    // This is why the proof no longer needs to pin the numbers: the fee is
    // already committed, so a proof generated under one fee cannot be redeemed
    // under another.
    let a = spread_policy(10_020, 10_000);
    let b = spread_policy(10_050, 10_000);
    assert_ne!(
        a.policy_hash, b.policy_hash,
        "fee must be bound into policy_hash"
    );
}

#[test]
fn an_unpinned_beacon_anchor_does_not_change_the_replicated_encoding() {
    // The field is skipped when empty, and state_commitment only appends when
    // non-empty. So a validator running this build produces byte-identical
    // state to one running the old build until an anchor is actually pinned.
    // That is what makes this a rolling deploy rather than a consensus
    // migration: the encoding changes at the moment governance pins an anchor,
    // deliberately and visibly, not at the moment the binary ships.
    let ledger = LedgerState::new(Vec::new());
    assert!(ledger.beacon_finality_states.is_empty());
    let encoded = serde_cbor::to_vec(&ledger).expect("encode empty ledger");
    let decoded: LedgerState = serde_cbor::from_slice(&encoded).expect("decode");
    assert!(decoded.beacon_finality_states.is_empty());
    let json = serde_json::to_string(&ledger).expect("json");
    assert!(
        !json.contains("beacon_finality_states"),
        "an empty anchor list must not appear in the serialized ledger"
    );
}

#[test]
fn a_pinned_beacon_anchor_is_covered_by_the_state_commitment() {
    // If the anchor were not committed, two validators could hold different
    // anchors, agree on the same state root, and disagree about which Ethereum
    // history is trusted -- reopening R2-1 behind the state root.
    let (state, _) = beacon_anchor_fixture();
    let first = state.state_commitment_bytes().expect("commitment");
    let mut moved = state.clone();
    moved.finalized_slot += 1;
    let second = moved.state_commitment_bytes().expect("commitment");
    assert_ne!(
        first, second,
        "advancing the anchor must change its commitment"
    );

    let mut other_root = state.clone();
    other_root.finalized_beacon_root = "ff".repeat(32);
    assert_ne!(
        first,
        other_root.state_commitment_bytes().expect("commitment"),
        "a different beacon root must change the commitment"
    );
}

#[test]
fn vault_bridge_solana_destination_binds_the_bucket_genesis_and_full_owner() {
    let genesis = "1a".repeat(32);
    let owner = "ce".repeat(32);
    let vault = "33".repeat(32);
    let mint = "44".repeat(32);
    let source = format!("spl:{genesis}:{vault}:{mint}");
    let destination = format!("solana-spl:{genesis}:{owner}");
    let (chain, v, m, recipient) = solana_packet_destination(&source, &destination).unwrap();
    assert_eq!(chain.to_be_bytes(), *b"SOLANA01");
    assert_eq!(v, solana_egress_packet_alias(&vault).unwrap());
    assert_eq!(m, solana_egress_packet_alias(&mint).unwrap());
    assert_eq!(recipient, solana_egress_packet_alias(&owner).unwrap());
    let other = format!("solana-spl:{genesis}:{}00", &owner[..62]);
    assert_ne!(
        vault_bridge_destination_ref_hash(&other),
        vault_bridge_destination_ref_hash(&destination)
    );
    for invalid in [
        format!("solana-spl:{}:{owner}", "22".repeat(32)),
        format!("solana-spl:{genesis}:{}", owner.to_uppercase()),
        format!("solana-spl:{genesis}:{}", &owner[..62]),
        format!("{destination}:extra"),
        format!("evm-erc20:1:0x{}", "aa".repeat(20)),
    ] {
        assert!(solana_packet_destination(&source, &invalid).is_err());
    }
    let evm_source = format!(
        "erc20_bridge_vault:1:0x{}:0x{}",
        "33".repeat(20),
        "44".repeat(20)
    );
    assert!(solana_packet_destination(&evm_source, &destination).is_err());
    let error = VaultBridgeRedemption::new(
        "test-chain",
        "holder",
        "issuer",
        "11".repeat(48),
        "22".repeat(48),
        evm_source,
        1,
        20_000,
        1,
        "33".repeat(48),
        destination,
        "44".repeat(48),
        1755,
    )
    .unwrap_err();
    assert!(
        error.contains("destination_ref") && error.contains("evm"),
        "{error}"
    );
}

const SOLANA_EXIT_TEST_DOMAIN: &str = "spl:45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0:e2a6fbfcf1e65a0f3e08d400c97d913e3e4eca81f84c814efa0bbcada24aac8b:c6fa7af3bedbad3a3d65f36aabc97431b1bbe4c2d2f6e0e47ca60203452f5d61";

#[test]
fn solana_exit_covers_every_revision_bucket_of_the_shared_custody() {
    use crate::solana_exit::{matches_bucket, BUCKET, FAMILY, POLICY};
    let bucket = |family: &str, domain: &str, policy: &str| {
        VaultBridgeBucketState::new(family, domain, policy, 1).unwrap()
    };
    assert_eq!(
        bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, POLICY).bucket_id,
        BUCKET
    );
    for policy in [POLICY.to_string(), "03".repeat(48), "09".repeat(48)] {
        assert!(
            matches_bucket(&bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &policy), true),
            "revision bucket for {policy} must be able to exit"
        );
        // The first release covers revision 8 only.
        assert_eq!(
            matches_bucket(&bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &policy), false),
            policy == POLICY
        );
    }
    let other_custody = format!(
        "spl:45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0:{}:c6fa7af3bedbad3a3d65f36aabc97431b1bbe4c2d2f6e0e47ca60203452f5d61",
        "77".repeat(32)
    );
    let ethereum = format!(
        "erc20_bridge_vault:1:0x{}:0x{}",
        "e7".repeat(20),
        "a0".repeat(20)
    );
    let mut forged = bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &"09".repeat(48));
    forged.bucket_id = BUCKET.into();
    for outside in [
        bucket(FAMILY, &other_custody, &"09".repeat(48)),
        bucket(&"ab".repeat(48), SOLANA_EXIT_TEST_DOMAIN, &"09".repeat(48)),
        bucket(FAMILY, &ethereum, &"09".repeat(48)),
        forged,
    ] {
        assert!(!matches_bucket(&outside, true), "{outside:?}");
        assert!(!matches_bucket(&outside, false), "{outside:?}");
    }
}

/// Golden values recorded at a6cec1361, before the Solana exit covered every revision bucket.
#[test]
fn ethereum_redemption_packet_bytes_are_unchanged_by_the_solana_exit() {
    let source = format!(
        "erc20_bridge_vault:1:0x{}:0x{}",
        "e7".repeat(20),
        "a0".repeat(20)
    );
    let redemption = VaultBridgeRedemption::new(
        "postfiat-wan-devnet-2",
        "holder",
        "issuer",
        crate::solana_exit::FAMILY,
        "ab".repeat(48),
        source,
        7,
        20_000,
        11,
        "cd".repeat(48),
        format!("evm-erc20:1:0x{}", "22".repeat(20)),
        "ef".repeat(48),
        1800,
    )
    .unwrap();
    assert_eq!(redemption.withdrawal_packet_hash, "aa7de55e456d47da523aaa10f43e27399afae9728a7d591c94dc5c32cb283ceca815517951b7aa6f6df3b93c5c8a7fe6");
    assert_eq!(
        redemption.withdrawal_packet_evm_digest,
        "368a1a48396a4c03c1c0f6b4bc0f1b4b250cd07835ab98d4e87f56849ad34543"
    );
    #[cfg(feature = "new-devnet-accounts")]
    {
        let mut updated = redemption.clone();
        let intent = root_accounts::AccountIntent {
            chain_hash: root_accounts::ChainHash::Sha3_384,
            id: redemption.withdrawal_packet.burn_tx_id.clone(),
        };
        let mut other = intent.clone();
        other.id = "31".repeat(48);
        assert!(updated.bind_creation_intent(other).is_err());
        assert_eq!(updated, redemption);
        updated.bind_creation_intent(intent).unwrap();
        assert_ne!(updated.redemption_id, redemption.redemption_id);
        assert_eq!(
            updated.redemption_id,
            updated.withdrawal_packet.withdrawal_id
        );
        assert_ne!(
            updated.withdrawal_packet_evm_digest,
            redemption.withdrawal_packet_evm_digest
        );
        updated.validate_for_chain("postfiat-wan-devnet-2").unwrap();
    }
}

#[test]
fn solana_exit_close_and_settlement_need_the_normal_quorum_only() {
    use crate::solana_exit::{decision_quorum, CLOSE, OPEN, PAID, RETIRE};
    let paid = format!("{PAID}{}:12345:0:{}", "11".repeat(48), "ab".repeat(64));
    for n in [4usize, 6, 7] {
        let normal = external_lane_amendment_threshold(n);
        assert!(normal < n, "one lost validator must not block");
        assert_eq!(decision_quorum(CLOSE, n, true), normal);
        assert_eq!(decision_quorum(&paid, n, true), normal);
        // Opening and retirement stay unanimous.
        assert_eq!(decision_quorum(OPEN, n, true), n);
        assert_eq!(decision_quorum(RETIRE, n, true), n);
        // The first release needs every validator for every decision.
        for kind in [CLOSE, paid.as_str(), OPEN, RETIRE] {
            assert_eq!(decision_quorum(kind, n, false), n);
        }
    }
}

#[test]
fn solana_exit_minimum_withdrawal_is_one_canonical_governed_amount() {
    use crate::solana_exit::{
        decision_quorum, is_decision, min_withdrawal_atoms, minimum_withdrawal,
        DEFAULT_MIN_WITHDRAWAL_ATOMS, MIN_WITHDRAWAL,
    };
    // The default covers the relayer's permanent rent per payout (marker, checkpoint, ATA).
    assert_eq!(DEFAULT_MIN_WITHDRAWAL_ATOMS, 300_000);
    let kind = format!("{MIN_WITHDRAWAL}20000");
    assert!(is_decision(&kind, true));
    // Before the second release the kind is no Solana exit decision.
    assert!(!is_decision(&kind, false));
    assert_eq!(minimum_withdrawal(&kind), Ok(20_000));
    for bad in [
        "",
        "0",
        "020000",
        "+20000",
        "20000:",
        "18446744073709551616",
        "2e4",
    ] {
        assert!(
            minimum_withdrawal(&format!("{MIN_WITHDRAWAL}{bad}")).is_err(),
            "{bad}"
        );
    }
    assert_eq!(
        decision_quorum(&kind, 6, true),
        external_lane_amendment_threshold(6)
    );
    // Without a registered descriptor and a later governed value, the default applies.
    assert_eq!(
        min_withdrawal_atoms(&GovernanceState::new(6)),
        DEFAULT_MIN_WITHDRAWAL_ATOMS
    );
}

#[test]
fn solana_exit_refund_is_a_second_release_decision_with_a_canonical_cancel_reference() {
    use crate::solana_exit::{decision_quorum, is_decision, refund_fields, CancelledBurn, REFUND};
    let packet = "ab".repeat(48);
    let signature = "cd".repeat(64);
    let kind = format!("{REFUND}{packet}:473300000:{signature}");
    // Before the second release the kind is no Solana exit decision.
    assert!(!is_decision(&kind, false));
    assert!(is_decision(&kind, true));
    assert_eq!(
        decision_quorum(&kind, 6, true),
        external_lane_amendment_threshold(6)
    );
    assert_eq!(
        refund_fields(&kind),
        Ok(CancelledBurn {
            packet_hash: &packet,
            slot: 473_300_000,
            signature_hex: &signature
        })
    );
    for bad in [
        format!("{REFUND}{packet}:0:{signature}"),
        format!("{REFUND}{packet}:0473300000:{signature}"),
        format!("{REFUND}{packet}:473300000:{}", "0".repeat(128)),
        format!("{REFUND}{packet}:473300000:{signature}:0"),
        format!("{REFUND}{}:473300000:{signature}", "AB".repeat(48)),
        format!("{REFUND}{packet}:473300000"),
        format!("solana_exit_r8_paid:{packet}:473300000:0:{signature}"),
    ] {
        assert!(refund_fields(&bad).is_err(), "{bad}");
    }
}

#[test]
fn refunded_redemption_state_is_refused_while_the_second_release_is_unset() {
    let main_text = Err("vault_bridge_redemption.state must be pending or settled".to_string());
    crate::solana_exit::set_second_release_for_tests(None);
    // Unset, as in a build without the entry: no chain schedules the second release.
    assert!(!crate::solana_exit::second_release_scheduled_on(
        "postfiat-wan-devnet-2"
    ));
    assert!(!crate::solana_exit::second_release_scheduled_on(
        "some-other-chain"
    ));
    // The context-free check is main's, always.
    assert_eq!(
        validate_vault_bridge_redemption_state(VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED),
        main_text
    );
    assert_eq!(
        validate_vault_bridge_redemption_state(VAULT_BRIDGE_REDEMPTION_STATE_SETTLED),
        Ok(())
    );
    // A chain's records accept "refunded" only where that chain schedules the second release.
    assert_eq!(
        validate_redemption_state_for_chain(
            VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED,
            0,
            "postfiat-wan-devnet-2"
        ),
        main_text
    );
    crate::solana_exit::set_second_release_for_tests(Some(2000));
    assert_eq!(
        validate_redemption_state_for_chain(
            VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED,
            0,
            "postfiat-wan-devnet-2"
        ),
        Ok(())
    );
    assert!(validate_redemption_state_for_chain(
        VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED,
        1,
        "postfiat-wan-devnet-2"
    )
    .is_err());
    assert_eq!(
        validate_vault_bridge_redemption_state(VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED),
        main_text
    );
    // The production table schedules it on the WAN chain only.
    crate::solana_exit::use_second_release_table_for_tests();
    assert!(crate::solana_exit::second_release_scheduled_on(
        "postfiat-wan-devnet-2"
    ));
    assert!(!crate::solana_exit::second_release_scheduled_on(
        "some-other-chain"
    ));
    assert_eq!(
        validate_redemption_state_for_chain(
            VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED,
            0,
            "postfiat-wan-devnet-2"
        ),
        Ok(())
    );
    assert_eq!(
        validate_redemption_state_for_chain(
            VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED,
            0,
            "some-other-chain"
        ),
        main_text
    );
    crate::solana_exit::set_second_release_for_tests(None);
}

/// Scheduling matches the chain id alone (see `second_release_scheduled_on`); activation also
/// needs the WAN genesis, so a chain with the same id and another genesis never activates it.
#[test]
fn a_chain_with_the_wan_id_and_another_genesis_never_activates_the_second_release() {
    use crate::solana_exit::{
        second_release_active, second_release_height, second_release_scheduled_on,
    };
    let chain = "postfiat-wan-devnet-2";
    let wan = "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9";
    let other = "00".repeat(48);
    crate::solana_exit::use_second_release_table_for_tests();
    assert!(second_release_scheduled_on(chain));
    assert_eq!(second_release_height(chain, wan), Some(1890));
    assert!(second_release_active(chain, wan, 1890));
    assert_eq!(second_release_height(chain, &other), None);
    assert!(!second_release_active(chain, &other, 1890));
    assert!(!second_release_active(chain, &other, u64::MAX));
    crate::solana_exit::set_second_release_for_tests(None);
}

#[test]
fn solana_exit_reopening_after_a_close_needs_only_the_close_quorum() {
    use crate::solana_exit::{required_quorum, signer_floor, CLOSE, OPEN, RETIRE};
    for n in [4usize, 6, 7] {
        let normal = external_lane_amendment_threshold(n);
        // The first opening stays unanimous; a re-opening follows the close.
        assert_eq!(required_quorum(OPEN, false, n, true), n);
        assert_eq!(required_quorum(OPEN, true, n, true), normal);
        assert_eq!(required_quorum(CLOSE, false, n, true), normal);
        assert_eq!(required_quorum(RETIRE, true, n, true), n);
        // The stateless domain check admits the lowest quorum any state allows.
        assert_eq!(signer_floor(OPEN, n, true), normal);
        assert_eq!(signer_floor(RETIRE, n, true), n);
        // The first release: a re-opening is unanimous too.
        assert_eq!(required_quorum(OPEN, true, n, false), n);
        assert_eq!(signer_floor(OPEN, n, false), n);
        assert_eq!(signer_floor(CLOSE, n, false), n);
    }
}

/// Golden bucket of a non-revision-8 policy of the shared custody. The payout
/// service's Python derivation (`ops/sol-live/test_exit_custody_buckets.py`) must
/// reproduce the same value.
#[test]
fn solana_exit_bucket_of_another_revision_is_the_shared_golden_value() {
    use crate::solana_exit::{matches_bucket, FAMILY, SOURCE_DOMAIN};
    let policy = "09".repeat(48);
    let bucket = vault_bridge_bucket_id(FAMILY, SOURCE_DOMAIN, &policy).unwrap();
    assert_eq!(
        bucket,
        "4683dbe99fcb2aef277f095e459ff541e1ef0774222aa6c1962e091d8f18c14743b82a54518b1f7eb48c451c9c5b21ce"
    );
    let state = VaultBridgeBucketState::new(FAMILY, SOURCE_DOMAIN, &policy, 1).unwrap();
    assert_eq!(state.bucket_id, bucket);
    assert!(matches_bucket(&state, true));
    assert!(!matches_bucket(&state, false));
}

#[test]
fn solana_exit_second_release_is_off_unless_set_and_never_before_the_first() {
    use crate::solana_exit::{release_height, second_release_active, second_release_height};
    let (chain, genesis) = (
        "postfiat-wan-devnet-2",
        "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9",
    );
    // Both releases are live on the WAN chain: the first from 1841, the second from 1890.
    assert_eq!(release_height(chain, genesis), Some(1841));
    assert_eq!(second_release_height(chain, genesis), Some(1890));
    for h in [0, 1840, 1841, 1842, 1889] {
        assert!(!second_release_active(chain, genesis, h), "{h}");
    }
    for h in [1890, 1891, u64::MAX] {
        assert!(second_release_active(chain, genesis, h), "{h}");
    }
    // A chain or genesis without an entry has no second release.
    assert_eq!(second_release_height("unrelated-chain", genesis), None);
    assert_eq!(second_release_height(chain, &"00".repeat(48)), None);
    assert!(!second_release_active("unrelated-chain", genesis, u64::MAX));
    assert!(!second_release_active(chain, &"00".repeat(48), u64::MAX));
    // Unset, as in a build without the entry: off at every height.
    crate::solana_exit::set_second_release_for_tests(None);
    for h in [0, 1840, 1841, 1890, u64::MAX] {
        assert!(!second_release_active(chain, genesis, h), "{h}");
    }
    crate::solana_exit::set_second_release_for_tests(Some(2000));
    assert!(!second_release_active(chain, genesis, 1999));
    assert!(second_release_active(chain, genesis, 2000));
    // Tests may set it on any chain; there the first release is absent.
    assert!(second_release_active("unrelated-chain", genesis, 2000));
    // A second height below the first still waits for the first.
    crate::solana_exit::set_second_release_for_tests(Some(10));
    assert!(!second_release_active(chain, genesis, 1840));
    assert!(second_release_active(chain, genesis, 1841));
    crate::solana_exit::set_second_release_for_tests(None);
}

/// origin/main a720cc80f's predicates, copied verbatim, against which the unset second
/// release is compared.
mod solana_exit_first_release {
    use super::*;
    use crate::solana_exit::{BUCKET, CLOSE, FAMILY, OPEN, PAID, POLICY, RETIRE};

    pub fn matches_bucket(bucket: &VaultBridgeBucketState) -> bool {
        bucket.bucket_id == BUCKET
            && bucket.policy_hash == POLICY
            && bucket.asset_id == FAMILY
            && vault_bridge_bucket_id(FAMILY, &bucket.source_domain, POLICY).as_deref()
                == Ok(BUCKET)
    }

    pub fn is_decision(kind: &str) -> bool {
        matches!(kind, OPEN | CLOSE | RETIRE) || kind.starts_with(PAID)
    }
}

#[test]
fn solana_exit_first_release_predicates_equal_origin_main() {
    use crate::solana_exit::{
        decision_quorum, is_decision, matches_bucket, required_quorum, signer_floor, CLOSE, FAMILY,
        MIN_WITHDRAWAL, OPEN, PAID, POLICY, RETIRE,
    };
    let paid = format!("{PAID}{}:12345:0:{}", "11".repeat(48), "ab".repeat(64));
    let minimum = format!("{MIN_WITHDRAWAL}300000");
    for kind in [
        OPEN,
        CLOSE,
        RETIRE,
        &paid,
        &minimum,
        "validator_set",
        "",
        "solana_exit_r8",
    ] {
        assert_eq!(
            is_decision(kind, false),
            solana_exit_first_release::is_decision(kind),
            "{kind}"
        );
        for n in [4usize, 6, 7] {
            // The first release needs every validator: `require_unanimity`.
            assert_eq!(decision_quorum(kind, n, false), n);
            assert_eq!(required_quorum(kind, true, n, false), n);
            assert_eq!(signer_floor(kind, n, false), n);
        }
    }
    let bucket = |family: &str, domain: &str, policy: &str| {
        VaultBridgeBucketState::new(family, domain, policy, 1).unwrap()
    };
    let mut forged = bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &"09".repeat(48));
    forged.bucket_id = crate::solana_exit::BUCKET.into();
    for b in [
        bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, POLICY),
        bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &"09".repeat(48)),
        bucket(FAMILY, SOLANA_EXIT_TEST_DOMAIN, &"03".repeat(48)),
        bucket(&"ab".repeat(48), SOLANA_EXIT_TEST_DOMAIN, POLICY),
        forged,
    ] {
        assert_eq!(
            matches_bucket(&b, false),
            solana_exit_first_release::matches_bucket(&b),
            "{b:?}"
        );
    }
}

/// Point 6 (A7): a Train A activation height, once reached, cannot be moved
/// or unset by a later amendment of the same kind.
#[test]
fn train_a_activation_heights_are_one_way() {
    let amendment = |kind: &str, value: u32| GovernanceAmendment {
        amendment_id: format!("{kind}-{value}"),
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "ce".repeat(48),
        protocol_version: 1,
        instance_id: "i".to_string(),
        proposal_id: "p".to_string(),
        certificate_id: "c".to_string(),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: kind.to_string(),
        value,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    };
    for kind in [
        GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ASSET_GATE_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT,
        GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT,
    ] {
        let read = |governance: &GovernanceState| match kind {
            GOVERNANCE_KIND_FASTPAY_FEE_V1_ACTIVATION_HEIGHT => {
                governance.fastpay_fee_v1_activation_height()
            }
            GOVERNANCE_KIND_NFT_SCALING_V1_ACTIVATION_HEIGHT => {
                governance.nft_scaling_v1_activation_height()
            }
            GOVERNANCE_KIND_NAVCOIN_VAULT_SAFETY_V1_ACTIVATION_HEIGHT => {
                governance.navcoin_vault_safety_v1_activation_height()
            }
            GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT => {
                governance.orchard_ingress_binding_v1_activation_height()
            }
            GOVERNANCE_KIND_ASSET_ORCHARD_SOUND_CIRCUITS_V1_ACTIVATION_HEIGHT => {
                governance.asset_orchard_sound_circuits_v1_activation_height()
            }
            GOVERNANCE_KIND_ESCROW_SECURITY_V2_ACTIVATION_HEIGHT => {
                governance.escrow_security_v2_activation_height()
            }
            GOVERNANCE_KIND_SOLANA_EPOCH_HISTORY_BOUNDS_V1_ACTIVATION_HEIGHT => {
                governance.solana_epoch_history_bounds_v1_activation_height()
            }
            GOVERNANCE_KIND_NAVCOIN_VALUATION_SCALE_V1_ACTIVATION_HEIGHT => {
                governance.navcoin_valuation_scale_v1_activation_height()
            }
            _ => governance.asset_gate_v1_activation_height(),
        };
        let mut governance = GovernanceState::new(1);
        assert_eq!(read(&governance), None);
        governance.apply(amendment(kind, 500));
        assert_eq!(read(&governance), Some(500));
        // Certified at a block after 500: it cannot move the reached height.
        governance.apply(amendment(kind, 900));
        assert_eq!(
            read(&governance),
            Some(500),
            "{kind} moved after activation"
        );
        governance.apply(amendment(kind, 0));
        assert_eq!(
            read(&governance),
            Some(500),
            "{kind} unset after activation"
        );
    }
}

#[test]
fn orchard_ingress_binding_v1_activation_height_sources() {
    let genesis = Genesis::new("postfiat-local");
    let json = genesis.to_json().expect("serialize genesis");
    assert!(!json.contains("orchard_ingress_binding_v1_activation_height"));
    let mut zero = genesis.clone();
    zero.orchard_ingress_binding_v1_activation_height = Some(0);
    assert!(zero.validate().is_err());

    let mut set = genesis.clone();
    set.orchard_ingress_binding_v1_activation_height = Some(100);
    set.validate().expect("positive genesis height validates");

    let mut governance = GovernanceState::new(1);
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&genesis, &governance),
        None
    );
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&set, &governance),
        Some(100)
    );
    governance.apply(GovernanceAmendment {
        amendment_id: "amend-200".to_string(),
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "00".repeat(48),
        protocol_version: PROTOCOL_VERSION,
        instance_id: "i".to_string(),
        proposal_id: "p-200".to_string(),
        certificate_id: "c-200".to_string(),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT.to_string(),
        value: 200,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    });
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&genesis, &governance),
        Some(200)
    );
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&set, &governance),
        Some(100)
    );
    governance.apply(GovernanceAmendment {
        amendment_id: "amend-50".to_string(),
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "00".repeat(48),
        protocol_version: PROTOCOL_VERSION,
        instance_id: "i".to_string(),
        proposal_id: "p-50".to_string(),
        certificate_id: "c-50".to_string(),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: GOVERNANCE_KIND_ORCHARD_INGRESS_BINDING_V1_ACTIVATION_HEIGHT.to_string(),
        value: 50,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    });
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&set, &governance),
        Some(50)
    );
}

/// The timeout-QC merge activation: absent from existing genesis files (so
/// their bytes and hash are unchanged), positive when set, the genesis value
/// first, else the lowest unpaused governance amendment.
#[test]
fn consensus_v2_timeout_qc_merge_activation_height_sources() {
    let genesis = Genesis::new("postfiat-local");
    let json = genesis.to_json().expect("serialize genesis");
    assert!(!json.contains("consensus_v2_timeout_qc_merge_activation_height"));
    let mut set = genesis.clone();
    set.consensus_v2_timeout_qc_merge_activation_height = Some(1);
    let json = set
        .to_json()
        .expect("serialize genesis with merge activation");
    assert!(json.contains("\"consensus_v2_timeout_qc_merge_activation_height\": 1"));
    assert_eq!(Genesis::from_json(&json).expect("parse"), set);
    let mut zero = genesis.clone();
    zero.consensus_v2_timeout_qc_merge_activation_height = Some(0);
    assert!(zero.validate().is_err());

    let amendment = |value: u32, paused: bool| GovernanceAmendment {
        amendment_id: format!("merge-{value}-{paused}"),
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "ce".repeat(48),
        protocol_version: 1,
        instance_id: "i".to_string(),
        proposal_id: "p".to_string(),
        certificate_id: "c".to_string(),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: GOVERNANCE_KIND_CONSENSUS_V2_TIMEOUT_QC_MERGE_ACTIVATION_HEIGHT.to_string(),
        value,
        activation_height: 0,
        veto_until_height: 0,
        paused,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    };
    let mut governance = GovernanceState::new(1);
    assert_eq!(
        consensus_v2_timeout_qc_merge_activation_height(&genesis, &governance),
        None
    );
    governance.apply(amendment(300, true));
    assert_eq!(
        governance.consensus_v2_timeout_qc_merge_activation_height(),
        None
    );
    governance.apply(amendment(500, false));
    governance.apply(amendment(900, false));
    assert_eq!(
        consensus_v2_timeout_qc_merge_activation_height(&genesis, &governance),
        Some(500)
    );
    assert_eq!(
        consensus_v2_timeout_qc_merge_activation_height(&set, &governance),
        Some(1)
    );
}

#[test]
fn solana_deposit_public_values_versions_legacy_and_v3_root_magics() {
    let build = |magic: &[u8; 8], recipient: &[u8], tip: Option<u64>| {
        let mut out = magic.to_vec();
        out.extend([4u8; 32]); // validator_set_hash
        out.extend(600u128.to_le_bytes()); // total_stake
        out.push(1); // fast_finality
        out.extend(1011u64.to_le_bytes()); // slot
        out.extend([3u8; 32]); // block_id
        out.extend(50093u16.to_le_bytes()); // shred_version
        out.extend([6u8; 64]); // bank_hash + parent_bank_hash
        out.extend([7u8; 32]); // vault_program
        out.extend([8u8; 32]); // route_binding
        out.extend(1u32.to_le_bytes()); // changed_accounts
        out.extend(1u32.to_le_bytes()); // receipt count
        out.extend([9u8; 32]); // deposit_id
        out.extend([10u8; 32]); // receipt_address
        out.extend_from_slice(recipient);
        out.extend(5_000_000u64.to_le_bytes()); // amount
        out.extend([12u8; 32]); // nonce
        out.extend([13u8; 32]); // depositor
        if let Some(tip) = tip {
            out.extend(tip.to_le_bytes());
        }
        out
    };

    let v1 = SolanaDepositPublicValues::decode(&build(b"PFSOLDP1", &[0x11; 20], None)).unwrap();
    assert!(!v1.root_recipient_format);
    assert_eq!(v1.certificate_slot, 1011);
    assert_eq!(v1.receipts[0].recipient, format!("pf{}", "11".repeat(20)));
    v1.receipts[0].validate().unwrap();

    let v2 =
        SolanaDepositPublicValues::decode(&build(b"PFSOLDP2", &[0x22; 20], Some(1101))).unwrap();
    assert!(!v2.root_recipient_format);
    assert_eq!(v2.certificate_slot, 1101);
    assert_eq!(v2.receipts[0].recipient, format!("pf{}", "22".repeat(20)));

    let v3 = SolanaDepositPublicValues::decode(&build(b"PFSOLDP3", &[0xab; 32], None)).unwrap();
    assert!(v3.root_recipient_format);
    assert_eq!(v3.certificate_slot, 1011);
    assert_eq!(v3.receipts[0].recipient, format!("pf{}", "ab".repeat(32)));
    assert!(root_accounts::RootAddress::is_canonical(
        &v3.receipts[0].recipient
    ));
    v3.receipts[0].validate().unwrap();

    let v4 =
        SolanaDepositPublicValues::decode(&build(b"PFSOLDP4", &[0xcd; 32], Some(1205))).unwrap();
    assert!(v4.root_recipient_format);
    assert_eq!(v4.certificate_slot, 1205);
    assert_eq!(v4.receipts[0].recipient, format!("pf{}", "cd".repeat(32)));
    v4.receipts[0].validate().unwrap();

    // Cross-magic row lengths and non-descendant ancestry must fail closed.
    assert!(SolanaDepositPublicValues::decode(&build(b"PFSOLDP3", &[0x11; 20], None)).is_err());
    assert!(SolanaDepositPublicValues::decode(&build(b"PFSOLDP1", &[0xab; 32], None)).is_err());
    assert!(
        SolanaDepositPublicValues::decode(&build(b"PFSOLDP4", &[0xcd; 32], Some(1011))).is_err()
    );
    assert!(SolanaDepositPublicValues::decode(&build(b"PFSOLDP9", &[0xcd; 32], None)).is_err());

    // header[56] fast_finality flag preservation: 1 -> true, 0 -> false, 2 -> Err.
    assert!(v1.fast_finality);
    assert!(v3.fast_finality);
    let mut slow_bytes = build(b"PFSOLDP3", &[0xab; 32], None);
    slow_bytes[56] = 0;
    let slow = SolanaDepositPublicValues::decode(&slow_bytes).unwrap();
    assert!(!slow.fast_finality);
    assert!(slow.root_recipient_format);
    let mut bad_flag = build(b"PFSOLDP3", &[0xab; 32], None);
    bad_flag[56] = 2;
    assert!(SolanaDepositPublicValues::decode(&bad_flag).is_err());
}

#[test]
fn solana_route_state_epoch_history_bounds_pruning_and_legacy_replay() {
    let anchor = SolanaLightClient {
        epoch: 10,
        validator_set_hash: format!("{:064x}", 10u64),
        total_stake: "600".to_string(),
        known_key_table_hash: "05".repeat(32),
        handoff: None,
    };
    let family = AssetDefinition::new("postfiat-local", "test-issuer", "pfUSDC", 1, 6).unwrap();
    let profile = VaultBridgeRouteProfileV1 {
        schema: VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.into(),
        route_id: SOLANA_USDC_ROUTE.into(),
        asset_id: family.asset_id.clone(),
        source_chain_id: 0,
        vault_address: "07".repeat(32),
        token_address: "08".repeat(32),
        vault_runtime_code_hash: String::new(),
        token_runtime_code_hash: String::new(),
        route_epoch: 1,
        verifier_kind: SOLANA_DEPOSIT_PROOF.into(),
        verifier_program_vkey: format!("0x{}", "01".repeat(32)),
        verifier_policy_hash: String::new(),
        verifier_proof_encoding: NAV_SP1_PROOF_ENCODING_GROTH16.into(),
        evidence_tier: VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.into(),
        min_attestations: 0,
        minimum_confirmations: 0,
        min_challenge_bond: 0,
        max_proof_bytes: 4096,
        max_public_values_bytes: 16384,
        max_snapshot_age_blocks: 100,
        challenge_window_blocks: 1,
        max_epoch_gap_blocks: 100,
        settle_deadline_blocks: 10,
        activation_height: 1,
        expires_at_height: 1000,
        solana: Some(SolanaRoutePins {
            safety: None,
            genesis_hash: "01".repeat(32),
            route_binding: "03".repeat(32),
            shred_version: 50093,
            handoff_program_vkey: format!("0x{}", "02".repeat(32)),
            slots_per_epoch: 100,
            epoch_warmup: false,
            recorder_program: "06".repeat(32),
            anchor_slot: 1010,
            anchor: anchor.clone(),
        }),
    };
    let make_handoff_journal = |prev_epoch: u64, next_epoch: u64| -> Vec<u8> {
        let mut out = b"PFSOLHP2".to_vec();
        out.extend([6u8; 32]); // recorder_program
        out.extend((next_epoch * 100 + 10).to_le_bytes()); // slot
        out.extend(50093u16.to_le_bytes()); // shred_version
        out.extend(100u64.to_le_bytes()); // slots_per_epoch
        out.push(0u8); // warmup
        out.extend(next_epoch.to_le_bytes()); // epoch
        out.extend(decode_lower_hex_exact("prev", &format!("{:064x}", prev_epoch), 32).unwrap());
        out.extend(decode_lower_hex_exact("next", &format!("{:064x}", next_epoch), 32).unwrap());
        out.extend(600u64.to_le_bytes()); // total_stake
        out.extend(500u64.to_le_bytes()); // listed_stake
        out.extend([5u8; 32]); // known_key_table_hash
        assert_eq!(out.len(), 179);
        out
    };

    // Pre-activation (enforce_epoch_lag_bounds = false): retains all historical epochs.
    let mut legacy_route = SolanaRouteState {
        exclusions: Default::default(),
        profile: profile.clone(),
        client: anchor.clone(),
        epoch_history: std::collections::BTreeMap::from([(anchor.epoch, anchor.clone())]),
    };
    let total_steps = MAX_EPOCH_LAG + 5;
    for step in 0..total_steps {
        let prev = anchor.epoch + step;
        let next = prev + 1;
        legacy_route
            .apply_verified_handoff_with_bounds(&make_handoff_journal(prev, next), false)
            .unwrap();
    }
    assert_eq!(legacy_route.client.epoch, anchor.epoch + total_steps);
    assert_eq!(legacy_route.epoch_history.len(), total_steps as usize);
    assert!(legacy_route.epoch_history.contains_key(&(anchor.epoch + 1)));

    // Post-activation (enforce_epoch_lag_bounds = true): prunes non-anchor entries
    // older than client.epoch - MAX_EPOCH_LAG while keeping anchor so validate_asset_state passes.
    let mut bounded_route = SolanaRouteState {
        exclusions: Default::default(),
        profile,
        client: anchor.clone(),
        epoch_history: std::collections::BTreeMap::from([(anchor.epoch, anchor.clone())]),
    };
    for step in 0..total_steps {
        let prev = anchor.epoch + step;
        let next = prev + 1;
        bounded_route
            .apply_verified_handoff_with_bounds(&make_handoff_journal(prev, next), true)
            .unwrap();
    }
    let tip_epoch = anchor.epoch + total_steps; // 10 + 21 = 31
    assert_eq!(bounded_route.client.epoch, tip_epoch);
    let min_retained = tip_epoch - MAX_EPOCH_LAG; // 15
    assert_eq!(
        bounded_route.epoch_history.len(),
        MAX_EPOCH_LAG as usize + 1,
        "retained window (MAX_EPOCH_LAG entries) + governed anchor"
    );
    assert_eq!(
        bounded_route.epoch_history.get(&anchor.epoch),
        Some(&anchor),
        "governed anchor retained for validate_asset_state invariant"
    );
    for pruned_epoch in (anchor.epoch + 1)..min_retained {
        assert!(
            !bounded_route.epoch_history.contains_key(&pruned_epoch),
            "epoch {pruned_epoch} should have been pruned"
        );
    }
    for kept_epoch in min_retained..tip_epoch {
        assert!(
            bounded_route.epoch_history.contains_key(&kept_epoch),
            "epoch {kept_epoch} within MAX_EPOCH_LAG should be retained"
        );
    }

    // Stale historical handoff (trying to backfill epoch 11 from retained anchor 10) is rejected.
    let stale_err = bounded_route
        .apply_verified_handoff_with_bounds(
            &make_handoff_journal(anchor.epoch, anchor.epoch + 1),
            true,
        )
        .unwrap_err();
    assert!(
        stale_err.contains("MAX_EPOCH_LAG"),
        "expected MAX_EPOCH_LAG rejection, got: {stale_err}"
    );

    // LedgerState::validate_asset_state still succeeds with pruned epoch_history.
    let mut ledger = LedgerState::new(Vec::new());
    ledger.asset_definitions.push(family);
    ledger.solana_route = ledger_option(Some(bounded_route));
    ledger.validate_asset_state("postfiat-local").unwrap();
}

fn orchard_deposit_binding_test_transfer(binding: Option<String>) -> UnsignedTransfer {
    UnsignedTransfer {
        everyday_intent: None,
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        address_namespace: ADDRESS_NAMESPACE.to_string(),
        transaction_kind: TRANSFER_TRANSACTION_KIND.to_string(),
        signature_algorithm_id: "ML-DSA-65".to_string(),
        from: "pfsender00000000000000000000000000000000".to_string(),
        to: "pffee000000000000000000000000000000000000".to_string(),
        amount: 25,
        fee: 3,
        sequence: 7,
        orchard_deposit_binding: binding,
    }
}

/// An unbound transfer keeps its historical signing bytes and JSON; a bound one
/// signs the binding under its own domain tag.
#[test]
fn transfer_orchard_deposit_binding_is_signed_and_absent_from_legacy_bytes() {
    let legacy = orchard_deposit_binding_test_transfer(None);
    let legacy_json = serde_json::to_string(&legacy).expect("serialize legacy transfer");
    assert!(!legacy_json.contains("orchard_deposit_binding"));
    assert!(legacy.signing_bytes().ends_with(b"sequence=7\n"));
    assert_eq!(
        serde_json::from_str::<UnsignedTransfer>(&legacy_json).expect("parse legacy transfer"),
        legacy
    );

    let bound = orchard_deposit_binding_test_transfer(Some("1f".repeat(48)));
    bound.validate().expect("bound transfer validates");
    let mut expected = legacy.signing_bytes();
    expected.extend_from_slice(ORCHARD_DEPOSIT_BINDING_SIGNING_DOMAIN);
    expected.extend_from_slice("1f".repeat(48).as_bytes());
    expected.push(b'\n');
    assert_eq!(bound.signing_bytes(), expected);
    let other = orchard_deposit_binding_test_transfer(Some("2e".repeat(48)));
    assert_ne!(bound.signing_bytes(), other.signing_bytes());

    let bound_json = serde_json::to_string(&bound).expect("serialize bound transfer");
    assert_eq!(
        serde_json::from_str::<UnsignedTransfer>(&bound_json).expect("parse bound transfer"),
        bound
    );
    for malformed in ["1f".repeat(47), "1F".repeat(48), "zz".repeat(48)] {
        assert!(orchard_deposit_binding_test_transfer(Some(malformed))
            .validate()
            .is_err());
    }
}

/// The signed delivery travels on every build once set, and a plain burn keeps
/// its historical JSON and signing bytes.
#[test]
fn asset_burn_orchard_delivery_roundtrips_and_is_absent_from_legacy_bytes() {
    let burn = |orchard_delivery: Option<String>| AssetBurnOperation {
        orchard_delivery,
        owner: "pfowner000000000000000000000000000000000".to_string(),
        issuer: "pfissuer00000000000000000000000000000000".to_string(),
        asset_id: "ab".repeat(ISSUED_ASSET_ID_HEX_LEN / 2),
        amount: 10,
    };
    let plain = burn(None);
    let plain_json = serde_json::to_string(&plain).expect("serialize plain burn");
    assert!(!plain_json.contains("orchard_delivery"));
    assert_eq!(
        plain.signing_bytes(),
        format!(
            "owner=pfowner000000000000000000000000000000000\nissuer=pfissuer00000000000000000000000000000000\nasset_id={}\namount=10\n",
            "ab".repeat(ISSUED_ASSET_ID_HEX_LEN / 2)
        )
        .into_bytes()
    );

    let bound = burn(Some("3c".repeat(48)));
    bound.validate().expect("bound burn validates");
    let bound_json = serde_json::to_string(&bound).expect("serialize bound burn");
    let parsed: AssetBurnOperation = serde_json::from_str(&bound_json).expect("parse bound burn");
    assert_eq!(parsed, bound);
    assert_ne!(bound.signing_bytes(), plain.signing_bytes());
    assert_ne!(
        bound.signing_bytes(),
        burn(Some("4d".repeat(48))).signing_bytes()
    );
}

/// Absent from legacy genesis files (bytes and hash unchanged), on from the
/// first block of a new chain, and governed with the earliest height winning.
#[test]
fn orchard_deposit_binding_v1_activation_height_sources() {
    let genesis = Genesis::new("postfiat-local");
    assert_eq!(genesis.orchard_deposit_binding_v1_activation_height, None);
    let json = genesis.to_json().expect("serialize genesis");
    assert!(!json.contains("orchard_deposit_binding_v1_activation_height"));
    assert_eq!(
        Genesis::new_with_validator_count("postfiat-local", 4)
            .orchard_deposit_binding_v1_activation_height,
        None
    );
    let fresh = Genesis::for_new_chain("postfiat-local", 4);
    assert_eq!(fresh.orchard_deposit_binding_v1_activation_height, Some(1));
    fresh.validate().expect("new-chain genesis validates");
    let reparsed: Genesis =
        serde_json::from_str(&fresh.to_json().expect("serialize new genesis")).expect("parse");
    assert_eq!(
        reparsed.orchard_deposit_binding_v1_activation_height,
        Some(1)
    );

    let mut zero = genesis.clone();
    zero.orchard_deposit_binding_v1_activation_height = Some(0);
    assert!(zero.validate().is_err());
    let mut set = genesis.clone();
    set.orchard_deposit_binding_v1_activation_height = Some(100);
    set.validate().expect("positive genesis height validates");

    let amendment = |value: u32| GovernanceAmendment {
        amendment_id: format!("amend-{value}"),
        chain_id: "postfiat-local".to_string(),
        genesis_hash: "00".repeat(48),
        protocol_version: PROTOCOL_VERSION,
        instance_id: "i".to_string(),
        proposal_id: format!("p-{value}"),
        certificate_id: format!("c-{value}"),
        proposer: "validator-0".to_string(),
        validators: vec!["validator-0".to_string()],
        quorum: 1,
        kind: GOVERNANCE_KIND_ORCHARD_DEPOSIT_BINDING_V1_ACTIVATION_HEIGHT.to_string(),
        value,
        activation_height: 0,
        veto_until_height: 0,
        paused: false,
        support: vec!["validator-0".to_string()],
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
    };
    let mut governance = GovernanceState::new(1);
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&genesis, &governance),
        None
    );
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&set, &governance),
        Some(100)
    );
    governance.apply(amendment(200));
    assert_eq!(
        governance.orchard_deposit_binding_v1_activation_height(),
        Some(200)
    );
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&genesis, &governance),
        Some(200)
    );
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&set, &governance),
        Some(100)
    );
    governance.apply(amendment(50));
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&set, &governance),
        Some(50)
    );
    // One-way: a later or zero amendment cannot move or unset the height.
    governance.apply(amendment(900));
    governance.apply(amendment(0));
    assert_eq!(
        orchard_deposit_binding_v1_activation_height(&genesis, &governance),
        Some(50)
    );
}

#[test]
fn asset_orchard_account_delivery_matches_wallet_sha3_384_vectors() {
    let asset = "aa".repeat(48);
    let commitment = "11".repeat(32);
    let ciphertext = format!("5046414f454e4331{}", "22".repeat(16));
    let opening = AssetOrchardIngressCommitmentOpening {
        g_d: "33".repeat(32),
        pk_d: "44".repeat(32),
        rho: "55".repeat(32),
        psi: "66".repeat(32),
        rcm: "77".repeat(32),
    };
    let without_opening = asset_orchard_account_delivery(
        crate::root_accounts::ChainHash::Sha3_384,
        "asset-orchard-v1",
        &asset,
        250_000,
        &commitment,
        &ciphertext,
        None,
    );
    assert_eq!(
        without_opening,
        "e005cb96cc46a2ce6e0ded08ff9f5d9d865a939cc672d9d64badee012689e5e6fadcc0e3fa867dd53ddc8806070e665f"
    );
    let with_opening = asset_orchard_account_delivery(
        crate::root_accounts::ChainHash::Sha3_384,
        "asset-orchard-v1",
        &asset,
        250_000,
        &commitment,
        &ciphertext,
        Some(&opening),
    );
    assert_eq!(
        with_opening,
        "7d31faa5c249fff59ef79e271fe1cc55dc6df9dbf81ab0a495b46c4f1a0053e9ccf7985291e0c7d781fa8d6aafac5dac"
    );
}

#[test]
fn pftl_refund_signed_height_group_preserves_legacy_bytes() {
    let mut op = PftlUniswapRefundSourceOperation {
        operator: "issuer".into(),
        route_id: "nav".into(),
        packet_hash: "ab".repeat(48),
        non_consumption_proof_hash: "cd".repeat(48),
        external_event_proof: None,
        cancelled_height: None,
        finalized_height: None,
        source_receipt_height: None,
    };
    let legacy = format!(
        "operator=issuer\nroute_id=nav\npacket_hash={}\nnon_consumption_proof_hash={}\n",
        "ab".repeat(48),
        "cd".repeat(48)
    );
    assert_eq!(op.signing_bytes().unwrap(), legacy.as_bytes());
    let json = serde_json::to_string(&op).unwrap();
    assert!(!json.contains("height"));
    assert_eq!(
        serde_json::from_str::<PftlUniswapRefundSourceOperation>(&json).unwrap(),
        op
    );
    op.cancelled_height = Some(140);
    op.finalized_height = Some(152);
    op.source_receipt_height = Some(12);
    op.validate().unwrap();
    let complete = op.signing_bytes().unwrap();
    assert_eq!(
        complete,
        format!("{legacy}cancelled_height=140\nfinalized_height=152\nsource_receipt_height=12\n")
            .as_bytes()
    );
    let mut rejected = std::collections::BTreeSet::new();
    for field in 0..3 {
        for change in [None, Some(0), Some(141)] {
            let mut bad = op.clone();
            match field {
                0 => bad.cancelled_height = change,
                1 => bad.finalized_height = change,
                _ => bad.source_receipt_height = change,
            }
            if change == Some(141) {
                bad.validate().unwrap();
                assert_ne!(bad.signing_bytes().unwrap(), complete);
            } else {
                assert!(bad.signing_bytes().is_err());
                assert_eq!(
                    bad.validate().unwrap_err(),
                    "pftl_uniswap_cancel_heights_invalid"
                );
                let bytes = AssetTransactionOperation::PftlUniswapRefundSource(bad).signing_bytes();
                assert!(!bytes.is_empty() && rejected.insert(bytes));
            }
        }
    }
}

#[test]
fn orchard_new_genesis_and_legacy_round_trip() {
    let new = Genesis::for_new_chain("new", 4);
    let gov = new.initial_governance();
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&new, &gov),
        Some(1)
    );
    assert_eq!(
        asset_orchard_sound_circuits_v1_activation_height(&new, &gov),
        Some(1)
    );
    assert!(new.orchard_resource_limits_v1);
    let old = Genesis::new("archive");
    let json = serde_json::to_string(&old).unwrap();
    assert!(!json.contains("orchard_resource_limits_v1"));
    assert!(!json.contains("asset_orchard_sound_circuits"));
    let restored: Genesis = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, old);
    assert_eq!(
        asset_orchard_sound_circuits_v1_activation_height(&restored, &gov),
        None
    );
    assert_eq!(
        orchard_ingress_binding_v1_activation_height(&restored, &gov),
        None
    );
}

#[test]
fn orchard_nullifier_index_preserves_wire_order_and_rebuilds() {
    let mut pool = OrchardPoolState::empty("orchard-v1");
    pool.nullifiers
        .extend(["z".to_owned(), "a".to_owned(), "a".to_owned()]);
    let json = serde_json::to_string(&pool).unwrap();
    assert!(json.contains(r#""nullifiers":["z","a","a"]"#));
    let restored: OrchardPoolState = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, pool);
    assert!(restored.is_nullified("a"));
    assert!(!restored.is_nullified("b"));
}
