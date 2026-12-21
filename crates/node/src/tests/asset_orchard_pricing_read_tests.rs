/// Parallel tests can read the same nanosecond clock tick; a sequence
/// number keeps their fixture directories distinct.
static READ_FIXTURE_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn unique_read_fixture_dir(prefix: &str) -> PathBuf {
    let sequence = READ_FIXTURE_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    unique_test_dir(&format!("{prefix}-{sequence}"))
}

const PRICING_READ_NAV_PER_UNIT: u64 = 1_234_500_000;
const PRICING_READ_FINALIZED_AT: u64 = 590;
const PRICING_READ_EPOCH_GAP: u64 = 200;

struct PricingReadFixture {
    data_dir: PathBuf,
    base_asset_id: String,
    quote_asset_id: String,
    profile_id: String,
    issuer: String,
}

/// A666-like NAV base and pfUSDC-like quote with one finalized NAV epoch,
/// committed under a chain tip at `tip_height` whose state root is the
/// root of exactly this state.
fn pricing_read_fixture(
    tip_height: u64,
    mutate: impl FnOnce(&mut LedgerState, &mut GovernanceState),
) -> PricingReadFixture {
    pricing_read_fixture_with(tip_height, init_pricing_read_fixture, mutate)
}

fn init_pricing_read_fixture(data_dir: &Path) -> String {
    lifecycle_queries::init_with_genesis(
        data_dir.to_owned(),
        "validator-0".to_string(),
        pre_cutover_orchard_genesis("postfiat-asset-orchard-pricing-read", 1),
    )
    .expect("init pricing read fixture");
    read_transfer_key_file(data_dir, None)
        .expect("issuer key")
        .address
}

fn pricing_read_fixture_with(
    tip_height: u64,
    initialize: impl FnOnce(&Path) -> String,
    mutate: impl FnOnce(&mut LedgerState, &mut GovernanceState),
) -> PricingReadFixture {
    let data_dir = unique_read_fixture_dir("postfiat-asset-orchard-pricing-read");
    let issuer = initialize(&data_dir);
    let store = NodeStore::new(&data_dir);
    let genesis = store.read_genesis().expect("genesis");
    let base = AssetDefinition::new(&genesis.chain_id, issuer.clone(), "A666".to_string(), 1, 6)
        .expect("A666 definition");
    let quote = AssetDefinition::new(
        &genesis.chain_id,
        issuer.clone(),
        "PFUSDC".to_string(),
        1,
        6,
    )
    .expect("pfUSDC definition");
    let profile = postfiat_types::NavProofProfile::new(
        issuer.clone(),
        postfiat_types::NAV_PROFILE_VERIFIER_PLACEHOLDER,
        "test-finalized-nav",
        100,
        1,
        PRICING_READ_EPOCH_GAP,
        0,
        0,
        0,
        0,
        "",
        "",
        "",
        0,
        0,
    )
    .expect("pricing profile");
    let mut nav = postfiat_types::NavTrackedAsset::new(
        base.asset_id.clone(),
        issuer.clone(),
        issuer.clone(),
        profile.profile_id.clone(),
        "usd_1e8",
        issuer.clone(),
    )
    .expect("NAV asset");
    nav.finalized_epoch = 7;
    nav.circulating_supply = 40;
    nav.nav_per_unit = PRICING_READ_NAV_PER_UNIT;
    nav.finalized_reserve_packet_hash = "ab".repeat(48);
    nav.finalized_at_height = PRICING_READ_FINALIZED_AT;
    let fixture = PricingReadFixture {
        data_dir: data_dir.clone(),
        base_asset_id: base.asset_id.clone(),
        quote_asset_id: quote.asset_id.clone(),
        profile_id: profile.profile_id.clone(),
        issuer,
    };
    let mut ledger = store.read_ledger().expect("ledger");
    ledger.asset_definitions.extend([base, quote]);
    ledger.nav_proof_profiles.push(profile);
    ledger.nav_assets.push(nav);
    let mut governance = store.read_governance().expect("governance");
    mutate(&mut ledger, &mut governance);
    store.write_ledger(&ledger).expect("write ledger");
    store
        .write_governance(&governance)
        .expect("write governance");
    let mut tip =
        read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis).expect("genesis tip");
    tip.height = tip_height;
    tip.state_root = current_replicated_state_root(&store, &genesis).expect("state root");
    store.write_chain_tip(&tip).expect("write tip");
    fixture
}

fn pricing_read_options(
    fixture: &PricingReadFixture,
    inclusion_height: u64,
) -> AssetOrchardPairReadOptions {
    AssetOrchardPairReadOptions {
        data_dir: fixture.data_dir.clone(),
        base_asset_id: fixture.base_asset_id.clone(),
        quote_asset_id: fixture.quote_asset_id.clone(),
        inclusion_height,
    }
}

fn pricing_read_status(fixture: &PricingReadFixture, inclusion_height: u64) -> (String, String) {
    let report = asset_orchard_pricing_claim(pricing_read_options(fixture, inclusion_height))
        .expect("pricing claim read");
    assert!(report.pricing_claim.is_none() || report.status == "ok");
    let code = report
        .refusal
        .map(|refusal| refusal.code)
        .unwrap_or_default();
    (report.status, code)
}

#[test]
fn asset_orchard_pricing_claim_round_trips_through_consensus_pricing_plan() {
    let fixture = pricing_read_fixture(700, |_, _| {});
    let report = asset_orchard_pricing_claim(pricing_read_options(&fixture, 701))
        .expect("pricing claim read");
    assert_eq!(report.schema, ASSET_ORCHARD_PRICING_CLAIM_READ_SCHEMA);
    assert_eq!(report.status, "ok", "{report:?}");
    assert!(report.refusal.is_none());
    let store = NodeStore::new(&fixture.data_dir);
    let tip = store.read_chain_tip().expect("tip");
    assert_eq!(report.finalized_height, 700);
    assert_eq!(report.finalized_block_hash, tip.block_hash);
    assert_eq!(report.finalized_state_root, tip.state_root);
    let base = report.base_asset.as_ref().expect("base asset");
    assert_eq!(base.asset_id, fixture.base_asset_id);
    assert_eq!(base.issuer, fixture.issuer);
    assert_eq!(
        base.proof_profile_id.as_deref(),
        Some(fixture.profile_id.as_str())
    );
    assert_eq!(base.finalized_epoch, Some(7));
    assert_eq!(
        base.nav_live_through_height,
        Some(PRICING_READ_FINALIZED_AT + PRICING_READ_EPOCH_GAP)
    );
    let quote = report.quote_asset.as_ref().expect("quote asset");
    assert_eq!(quote.asset_id, fixture.quote_asset_id);
    assert_eq!(quote.issuer, fixture.issuer);
    assert!(!quote.nav_tracked);
    assert_eq!(quote.proof_profile_id, None);

    let claim = report.pricing_claim.clone().expect("pricing claim");
    let base_tag = AssetTag::derive(&fixture.base_asset_id).expect("base tag");
    let quote_tag = AssetTag::derive(&fixture.quote_asset_id).expect("quote tag");
    assert_eq!(
        claim,
        AssetOrchardPricingClaim {
            nav_epoch: 7,
            reserve_packet_hash: "ab".repeat(48),
            ratio_numerator: PRICING_READ_NAV_PER_UNIT,
            ratio_denominator: postfiat_types::NAV_USD_E8_UNIT,
            mode: "at_nav_with_band".to_string(),
            band_bps: 0,
            base_asset_tag_lo: base_tag.lo,
            base_asset_tag_hi: base_tag.hi,
            quote_asset_tag_lo: quote_tag.lo,
            quote_asset_tag_hi: quote_tag.hi,
        }
    );
    assert_eq!(base.asset_tag_lo, format!("{:032x}", base_tag.lo));

    // Consensus accepts a verified swap bound to exactly this claim at the
    // intended inclusion height, and rejects any drift from it.
    let ledger = store.read_ledger().expect("ledger");
    let (_, mut verified) =
        asset_orchard_test_action_and_verified(asset_orchard_test_encrypted_outputs());
    verified.pricing.claim = claim.clone();
    assert_eq!(
        asset_orchard_swap_pricing_plan(&ledger, &verified, 701).expect("consensus accepts"),
        None
    );
    let mut stale = verified.clone();
    stale.pricing.claim.nav_epoch -= 1;
    assert_eq!(
        asset_orchard_swap_pricing_plan(&ledger, &stale, 701)
            .expect_err("older epoch")
            .code(),
        "asset_orchard_pricing_epoch_mismatch"
    );
    let mut off_band = verified.clone();
    off_band.pricing.claim.ratio_numerator += 1;
    assert_eq!(
        asset_orchard_swap_pricing_plan(&ledger, &off_band, 701)
            .expect_err("ratio drift")
            .code(),
        "asset_orchard_pricing_off_band"
    );
    let mut unknown_quote = verified.clone();
    let unknown_tag = AssetTag::derive(&"cd".repeat(48)).expect("unknown tag");
    unknown_quote.pricing.claim.quote_asset_tag_lo = unknown_tag.lo;
    unknown_quote.pricing.claim.quote_asset_tag_hi = unknown_tag.hi;
    assert_eq!(
        asset_orchard_swap_pricing_plan(&ledger, &unknown_quote, 701)
            .expect_err("unregistered quote")
            .code(),
        "asset_orchard_pricing_quote_asset_mismatch"
    );

    let encoded = serde_json::to_string(&report).expect("report json");
    assert!(encoded.contains("\"base_asset_tag_lo\":\""));
    fs::remove_dir_all(fixture.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_pricing_claim_changes_denominator_units_at_activation_height() {
    let fixture = pricing_read_fixture(600, |_, _| {});
    let before = asset_orchard_pricing_claim(pricing_read_options(
        &fixture,
        ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT - 1,
    ))
    .expect("pre-activation read");
    assert_eq!(before.status, "mismatch");
    assert_eq!(
        before.refusal.expect("refusal").code,
        "asset_orchard_pricing_before_nav_usd_e8_activation"
    );
    assert_eq!(
        before.ratio_denominator_unit,
        postfiat_types::VAULT_BRIDGE_UNIT
    );
    assert!(before.pricing_claim.is_none());

    let at = asset_orchard_pricing_claim(pricing_read_options(
        &fixture,
        ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT,
    ))
    .expect("activation read");
    assert_eq!(at.status, "ok", "{at:?}");
    assert_eq!(at.ratio_denominator_unit, postfiat_types::NAV_USD_E8_UNIT);
    let claim = at.pricing_claim.expect("claim");
    assert_eq!(claim.ratio_denominator, postfiat_types::NAV_USD_E8_UNIT);

    let ledger = NodeStore::new(&fixture.data_dir)
        .read_ledger()
        .expect("ledger");
    let (_, mut verified) =
        asset_orchard_test_action_and_verified(asset_orchard_test_encrypted_outputs());
    verified.pricing.claim = claim;
    asset_orchard_swap_pricing_plan(
        &ledger,
        &verified,
        ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT,
    )
    .expect("consensus accepts the claim at the activation height");
    assert_eq!(
        asset_orchard_swap_pricing_plan(
            &ledger,
            &verified,
            ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT - 1
        )
        .expect_err("legacy units one block earlier")
        .code(),
        "asset_orchard_pricing_off_band"
    );
    fs::remove_dir_all(fixture.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_pricing_claim_refuses_stale_and_halted_state() {
    let fixture = pricing_read_fixture(700, |_, _| {});
    assert_eq!(
        pricing_read_status(&fixture, 700),
        (
            "stale".to_string(),
            "asset_orchard_inclusion_height_not_after_finalized".to_string()
        )
    );
    let live_through = PRICING_READ_FINALIZED_AT + PRICING_READ_EPOCH_GAP;
    assert_eq!(pricing_read_status(&fixture, live_through).0, "ok");
    assert_eq!(
        pricing_read_status(&fixture, live_through + 1),
        (
            "stale".to_string(),
            "asset_orchard_pricing_nav_stale".to_string()
        )
    );
    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");

    let unfinalized = pricing_read_fixture(700, |ledger, _| {
        ledger.nav_assets[0].finalized_epoch = 0;
    });
    assert_eq!(
        pricing_read_status(&unfinalized, 701),
        (
            "stale".to_string(),
            "asset_orchard_pricing_not_finalized".to_string()
        )
    );
    fs::remove_dir_all(&unfinalized.data_dir).expect("cleanup");

    let halted = pricing_read_fixture(700, |ledger, _| {
        ledger.nav_assets[0].halted = true;
        ledger.nav_assets[0].halt_reason = "reserve shortfall".to_string();
    });
    let report =
        asset_orchard_pricing_claim(pricing_read_options(&halted, 701)).expect("halted read");
    assert_eq!(report.status, "halted");
    let refusal = report.refusal.expect("refusal");
    assert_eq!(refusal.code, "asset_orchard_pricing_halted");
    assert!(refusal.reason.contains("reserve shortfall"));
    assert!(report.pricing_claim.is_none());
    fs::remove_dir_all(&halted.data_dir).expect("cleanup");

    let paused = pricing_read_fixture(700, |_, governance| {
        governance.orchard_pool_paused = true;
    });
    assert_eq!(
        pricing_read_status(&paused, 701),
        ("halted".to_string(), "orchard_pool_paused".to_string())
    );
    fs::remove_dir_all(&paused.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_pricing_claim_refuses_unknown_and_ungoverned_assets() {
    let fixture = pricing_read_fixture(700, |_, _| {});
    let unknown = AssetOrchardPairReadOptions {
        quote_asset_id: "cd".repeat(48),
        ..pricing_read_options(&fixture, 701)
    };
    let report = asset_orchard_pricing_claim(unknown).expect("unknown asset read");
    assert_eq!(report.status, "mismatch");
    assert_eq!(
        report.refusal.expect("refusal").code,
        "asset_orchard_asset_unknown"
    );
    assert!(report.quote_asset.is_none());

    let reversed = AssetOrchardPairReadOptions {
        base_asset_id: fixture.quote_asset_id.clone(),
        quote_asset_id: fixture.base_asset_id.clone(),
        ..pricing_read_options(&fixture, 701)
    };
    let report = asset_orchard_pricing_claim(reversed).expect("non-NAV base read");
    assert_eq!(report.status, "mismatch");
    assert_eq!(
        report.refusal.expect("refusal").code,
        "asset_orchard_pricing_nav_asset_mismatch"
    );

    let identical = AssetOrchardPairReadOptions {
        quote_asset_id: fixture.base_asset_id.clone(),
        ..pricing_read_options(&fixture, 701)
    };
    assert_eq!(
        asset_orchard_pricing_claim(identical)
            .expect("identical read")
            .status,
        "mismatch"
    );

    let malformed = AssetOrchardPairReadOptions {
        base_asset_id: "A666".to_string(),
        ..pricing_read_options(&fixture, 701)
    };
    assert_eq!(
        asset_orchard_pricing_claim(malformed)
            .expect_err("symbols are not asset ids")
            .kind(),
        io::ErrorKind::InvalidInput
    );
    fs::remove_dir_all(fixture.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_pricing_reads_refuse_state_not_committed_by_the_tip() {
    let fixture = pricing_read_fixture(700, |_, _| {});
    let store = NodeStore::new(&fixture.data_dir);
    let mut ledger = store.read_ledger().expect("ledger");
    ledger.nav_assets[0].nav_per_unit += 1;
    store
        .write_ledger(&ledger)
        .expect("uncommitted ledger write");
    for error in [
        asset_orchard_pricing_claim(pricing_read_options(&fixture, 701)).map(|_| ()),
        asset_orchard_private_egress_binding(pricing_read_options(&fixture, 701)).map(|_| ()),
    ] {
        assert_eq!(
            error.expect_err("torn state").kind(),
            io::ErrorKind::Interrupted
        );
    }
    fs::remove_dir_all(fixture.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_private_egress_binding_reads_governed_state_only() {
    let fixture = pricing_read_fixture(700, |_, _| {});
    let report = asset_orchard_private_egress_binding(pricing_read_options(&fixture, 701))
        .expect("egress binding read");
    assert_eq!(
        report.schema,
        ASSET_ORCHARD_PRIVATE_EGRESS_BINDING_READ_SCHEMA
    );
    assert_eq!(report.status, "ungoverned");
    assert_eq!(
        report.refusal.as_ref().expect("refusal").code,
        "asset_orchard_private_egress_policy_ungoverned"
    );
    assert_eq!(report.finalized_height, 700);
    assert_eq!(
        report.finalized_state_root,
        NodeStore::new(&fixture.data_dir)
            .read_chain_tip()
            .expect("tip")
            .state_root
    );
    assert_eq!(
        report
            .bindings
            .iter()
            .map(|binding| binding.asset_id.as_str())
            .collect::<Vec<_>>(),
        [
            fixture.base_asset_id.as_str(),
            fixture.quote_asset_id.as_str()
        ]
    );
    assert!(report
        .bindings
        .iter()
        .all(|binding| binding.policy_id.is_none() && binding.disclosure_hash.is_none()));
    let encoded = serde_json::to_string(&report.bindings).expect("bindings json");
    assert!(!encoded.contains("tnapp-owned-v3"));
    assert!(!encoded.contains(&"0".repeat(64)));
    assert_eq!(
        report.base_asset.expect("base").proof_profile_id.as_deref(),
        Some(fixture.profile_id.as_str())
    );

    let unknown = AssetOrchardPairReadOptions {
        base_asset_id: "cd".repeat(48),
        ..pricing_read_options(&fixture, 701)
    };
    let report = asset_orchard_private_egress_binding(unknown).expect("unknown read");
    assert_eq!(report.status, "mismatch");
    assert_eq!(
        report.refusal.expect("refusal").code,
        "asset_orchard_asset_unknown"
    );
    assert_eq!(
        asset_orchard_private_egress_binding(pricing_read_options(&fixture, 700))
            .expect("stale read")
            .status,
        "stale"
    );
    fs::remove_dir_all(&fixture.data_dir).expect("cleanup");

    let halted = pricing_read_fixture(700, |ledger, _| {
        ledger.nav_assets[0].halted = true;
    });
    assert_eq!(
        asset_orchard_private_egress_binding(pricing_read_options(&halted, 701))
            .expect("halted read")
            .status,
        "halted"
    );
    fs::remove_dir_all(&halted.data_dir).expect("cleanup");
}

#[test]
fn asset_orchard_pricing_one_dollar_is_one_to_one_for_both_valuation_scales() {
    for (unit, scale) in [("usd_1e6", 1_000_000), ("usd_1e8", 100_000_000)] {
        let fixture = pricing_read_fixture(700, |ledger, _| {
            ledger.nav_assets[0].valuation_unit = unit.into();
            ledger.nav_assets[0].nav_per_unit = scale;
        });
        let report = asset_orchard_pricing_claim(pricing_read_options(&fixture, 701)).unwrap();
        assert_eq!(report.ratio_denominator_unit, scale);
        let claim = report.pricing_claim.expect("one-dollar claim");
        assert_eq!(
            (claim.ratio_numerator, claim.ratio_denominator),
            (scale, scale)
        );
        for base in [1, 99, 1_000_000] {
            assert_eq!(base * claim.ratio_numerator / claim.ratio_denominator, base);
        }
        let mut ledger = NodeStore::new(&fixture.data_dir).read_ledger().unwrap();
        ledger.pftl_uniswap_routes.push(governed_pricing_route(
            &fixture.base_asset_id,
            &fixture.quote_asset_id,
        ));
        let (_, mut verified) =
            asset_orchard_test_action_and_verified(asset_orchard_test_encrypted_outputs());
        verified.pricing.claim = claim;
        let height = PRICING_ENFORCEMENT_HEIGHT;
        assert_eq!(pricing_plan_code(&ledger, &verified, height, None), None);
        verified.pricing.claim.ratio_denominator *= 100;
        assert_eq!(
            pricing_plan_code(&ledger, &verified, height, None).as_deref(),
            Some("asset_orchard_pricing_off_band")
        );
        fs::remove_dir_all(fixture.data_dir).unwrap();
    }
}

#[test]
fn asset_orchard_pricing_converts_atom_precisions_and_refuses_unrepresentable_ratios() {
    let ratio = |nav, unit, base, quote| {
        execution_actions::asset_orchard_nav_ratio(
            nav,
            unit,
            base,
            quote,
            ASSET_ORCHARD_NAV_USD_E8_ACTIVATION_HEIGHT,
        )
    };
    for (base, quote) in [(6, 8), (8, 6), (6, 18)] {
        let (numerator, denominator) = ratio(125_000_000, "usd_1e8", base, quote).unwrap();
        assert_eq!(
            10_u128.pow(base.into()) * u128::from(numerator) / u128::from(denominator),
            125 * 10_u128.pow(quote.into()) / 100,
        );
    }
    for error in [
        ratio(u64::MAX, "usd_1e6", 6, 18).unwrap_err(),
        ratio(1, "usd_1e8", 8, 6).unwrap_err(),
    ] {
        assert_eq!(error.code(), "asset_orchard_pricing_overflow");
    }
}

#[test]
fn asset_orchard_pricing_unknown_valuation_unit_refuses_read_and_consensus() {
    let fixture = pricing_read_fixture(700, |ledger, _| {
        ledger.nav_assets[0].valuation_unit = "unknown".into();
    });
    let report = asset_orchard_pricing_claim(pricing_read_options(&fixture, 701)).unwrap();
    assert!(report.pricing_claim.is_none());
    assert_eq!(report.ratio_denominator_unit, 0);
    let code = "asset_orchard_pricing_invalid_valuation_unit";
    assert_eq!(report.refusal.unwrap().code, code);
    let ledger = NodeStore::new(&fixture.data_dir).read_ledger().unwrap();
    let error = asset_orchard_at_nav_pricing_policy(
        &ledger,
        AssetTag::derive(&fixture.base_asset_id).unwrap(),
        AssetTag::derive(&fixture.quote_asset_id).unwrap(),
        701,
    )
    .unwrap_err();
    assert_eq!(error.code(), code);
    fs::remove_dir_all(fixture.data_dir).unwrap();
}

#[test]
fn asset_orchard_pricing_paused_route_blocks_consensus_and_claim_until_resumed() {
    let height = PRICING_ENFORCEMENT_HEIGHT;
    let fixture = pricing_read_fixture(700, |ledger, governance| {
        let base = ledger.nav_assets[0].asset_id.clone();
        let quote = ledger
            .asset_definitions
            .iter()
            .find(|asset| asset.code == "PFUSDC")
            .unwrap()
            .asset_id
            .clone();
        ledger
            .pftl_uniswap_routes
            .push(governed_pricing_route(&base, &quote));
        governance.apply(pricing_enforcement_amendment(
            GOVERNANCE_KIND_ASSET_ORCHARD_PRICING_ENFORCEMENT_ACTIVATION_HEIGHT,
            height as u32,
        ));
    });
    let options = pricing_read_options(&fixture, height);
    let mut snapshot =
        asset_orchard_pricing_reads::read_finalized_pair_snapshot(&fixture.data_dir).unwrap();
    let read = |snapshot: &asset_orchard_pricing_reads::FinalizedPairSnapshot| {
        asset_orchard_pricing_reads::asset_orchard_pricing_claim_from_snapshot(snapshot, &options)
            .unwrap()
    };
    let (_, mut verified) =
        asset_orchard_test_action_and_verified(asset_orchard_test_encrypted_outputs());
    verified.pricing.claim = read(&snapshot).pricing_claim.unwrap();
    assert_eq!(
        pricing_plan_code(&snapshot.ledger, &verified, height, None),
        None
    );
    snapshot.ledger.pftl_uniswap_routes[0].paused = true;
    let code = "asset_orchard_pricing_route_paused";
    assert_eq!(
        pricing_plan_code(&snapshot.ledger, &verified, height, None).as_deref(),
        Some(code)
    );
    let paused = read(&snapshot);
    assert!(paused.pricing_claim.is_none());
    assert_eq!(paused.status, "halted");
    assert_eq!(paused.refusal.unwrap().code, code);
    snapshot.ledger.pftl_uniswap_routes[0].paused = false;
    assert_eq!(
        pricing_plan_code(&snapshot.ledger, &verified, height, None),
        None
    );
    assert_eq!(
        read(&snapshot).pricing_claim.unwrap(),
        verified.pricing.claim
    );
    fs::remove_dir_all(fixture.data_dir).unwrap();
}
