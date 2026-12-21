// Activation tests for `navcoin_vault_safety_v1`: every rule it changes keeps
// the historical result before the activation height (so archived blocks
// replay to the same state root) and takes the new result from it.
use super::*;

const HEIGHT: u64 = 11;

fn not_yet_active() -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict()
        .with_unverified_pftl_uniswap_bridge_fixture()
        .with_navcoin_vault_safety_v1_activation_height(Some(HEIGHT + 1))
}

fn active() -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict()
        .with_unverified_pftl_uniswap_bridge_fixture()
        .with_navcoin_vault_safety_v1_activation_height(Some(HEIGHT))
}

fn unset() -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict().with_unverified_pftl_uniswap_bridge_fixture()
}

fn submit_with(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    kind: &str,
    operation: AssetTransactionOperation,
    compatibility: AssetExecutionCompatibility,
) -> Receipt {
    let owner = fixture_address(&key.public_key);
    let tx = signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        kind,
        ledger.account(&owner).unwrap().sequence + 1,
        operation,
    );
    execute_asset_transaction_with_compatibility(genesis, ledger, &tx, HEIGHT, compatibility)
}

fn redeem_output(base: u64, multiplier_bps: u32) -> u64 {
    (u128::from(base) * u128::from(multiplier_bps)
        / u128::from(postfiat_types::PFTL_UNISWAP_BPS_DENOMINATOR)) as u64
}

// Devnet-2 height 430: an a666 redemption of 1e6 atoms at NAV 0.90103113
// (USD_1E8 NAV, 6-decimal USDC settlement). Its value is 901,031.13 atoms.
const H430_AMOUNT: u64 = 1_000_000;
const H430_NAV: u64 = 90_103_113;
const H430_CEIL: u64 = 901_032;
const H430_FLOOR: u64 = 901_031;

#[test]
fn height_430_values_round_up_before_and_down_after() {
    let value = |rounding| {
        vault_bridge_settlement_atoms(H430_AMOUNT, 6, H430_NAV, "USD_1E8", "USDC", 6, rounding)
            .unwrap()
    };
    assert_eq!(value(SettlementRounding::Ceil), H430_CEIL);
    assert_eq!(value(SettlementRounding::Floor), H430_FLOOR);
    assert_eq!(
        required_vault_bridge_settlement_atoms(H430_AMOUNT, 6, H430_NAV, "USD_1E8", "USDC", 6)
            .unwrap(),
        H430_CEIL,
        "the inflow helper keeps ceil"
    );
    assert_eq!(
        redeem_output(H430_CEIL, PFTL_UNISWAP_A666_REDEEM_MULTIPLIER_BPS),
        900_581
    );
    assert_eq!(
        redeem_output(H430_FLOOR, PFTL_UNISWAP_A666_REDEEM_MULTIPLIER_BPS),
        900_580
    );

    for (compatibility, height, expected) in [
        (unset(), 430, SettlementRounding::Ceil),
        (unset(), u64::MAX, SettlementRounding::Ceil),
        (
            unset().with_navcoin_vault_safety_v1_activation_height(Some(431)),
            430,
            SettlementRounding::Ceil,
        ),
        (
            unset().with_navcoin_vault_safety_v1_activation_height(Some(430)),
            430,
            SettlementRounding::Floor,
        ),
        (
            unset().with_navcoin_vault_safety_v1_activation_height(Some(0)),
            430,
            SettlementRounding::Ceil,
        ),
    ] {
        assert_eq!(
            SettlementRounding::vault_outflow(compatibility, height),
            expected
        );
    }
}

/// The non-facility fixture route, priced like the height-430 redemption.
fn h430_route() -> (
    Genesis,
    LedgerState,
    MlDsa65KeyPair,
    PftlUniswapPrimaryRedeemOperation,
) {
    let (genesis, mut ledger, key, mut redeem) = facility_fixture(false);
    let nav = &mut ledger.nav_assets[0];
    nav.valuation_unit = "USD_1E8".to_string();
    nav.nav_per_unit = H430_NAV;
    redeem.nav_amount_atoms = H430_AMOUNT;
    redeem.min_settlement_value_atoms = 900_580;
    (genesis, ledger, key, redeem)
}

fn route_reserve(ledger: &LedgerState) -> u64 {
    ledger.pftl_uniswap_routes[0].settlement_reserve_atoms
}

#[test]
fn public_redeem_rounding_follows_activation_height() {
    let (genesis, ledger, key, redeem) = h430_route();
    let reserve_before = route_reserve(&ledger);
    // Sign each operation once: ML-DSA signatures are randomized, and the
    // pre-activation case must execute the very same transaction.
    let signed = |min_settlement| {
        let mut redeem = redeem.clone();
        redeem.min_settlement_value_atoms = min_settlement;
        let owner = fixture_address(&key.public_key);
        signed_asset_transaction_with_minimum_fee(
            &genesis,
            &ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            ledger.account(&owner).unwrap().sequence + 1,
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
        )
    };
    let (floor_min, ceil_min) = (signed(900_580), signed(900_581));
    let run = |compatibility, min_settlement| {
        let mut ledger = ledger.clone();
        let tx = if min_settlement == 900_580 {
            &floor_min
        } else {
            &ceil_min
        };
        let receipt = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            tx,
            HEIGHT,
            compatibility,
        );
        (receipt, ledger)
    };

    // Unset and not-yet-active: the historical ceil, with the same state.
    let (legacy, legacy_ledger) = run(unset(), 900_580);
    assert!(legacy.accepted, "{legacy:?}");
    assert_eq!(reserve_before - route_reserve(&legacy_ledger), H430_CEIL);
    let (pending, pending_ledger) = run(not_yet_active(), 900_580);
    assert_eq!(pending, legacy);
    assert_eq!(
        pending_ledger, legacy_ledger,
        "pre-activation state must not change"
    );

    // Active: floor. The reserve keeps the rounding atom.
    let (fixed, fixed_ledger) = run(active(), 900_580);
    assert!(fixed.accepted, "{fixed:?}");
    assert_eq!(reserve_before - route_reserve(&fixed_ledger), H430_FLOOR);
    assert_ne!(fixed_ledger, legacy_ledger);

    // A minimum computed with ceil (devnet-2 height 487) is accepted before
    // the activation and refused after it; a floor minimum works in both.
    let (old_min_before, _) = run(not_yet_active(), 900_581);
    assert!(old_min_before.accepted, "{old_min_before:?}");
    let (old_min_after, _) = run(active(), 900_581);
    assert!(!old_min_after.accepted);
    assert_eq!(old_min_after.code, "pftl_uniswap_redemption_unavailable");
}

#[test]
fn split_redemption_cannot_extract_rounding_atoms_after_activation() {
    // At NAV 1.000001 with min order 1, one 100-atom subscription costs
    // ceil(100.0001) = 101 atoms. Before the activation each 1-atom redemption
    // was paid ceil(1.000001) = 2; from it each is paid floor = 1.
    assert_eq!(
        required_vault_bridge_settlement_atoms(100, 6, 1_000_001, "USDC", "USDC", 6).unwrap(),
        101
    );
    let (genesis, mut ledger, key, mut redeem, _) = thousand_b23_fixture(false);
    ledger.nav_assets[0].nav_per_unit = 1_000_001;
    {
        let policy = &mut ledger.pftl_uniswap_routes[0]
            .v2
            .as_mut()
            .unwrap()
            .primary_market_policy;
        policy.min_order_atoms = 1;
        policy.redeem_multiplier_bps = 10_000;
        policy.policy_hash = policy.computed_hash();
        redeem.policy_hash = policy.policy_hash.clone();
    }
    redeem.nav_amount_atoms = 1;
    redeem.min_settlement_value_atoms = 1;
    for (compatibility, debited_per_atom) in [(not_yet_active(), 2), (active(), 1)] {
        let mut ledger = ledger.clone();
        let reserve_before = route_reserve(&ledger);
        for index in 0..100_u8 {
            let mut redeem = redeem.clone();
            redeem.redemption_nonce = format!("{index:02x}").repeat(32);
            let receipt = submit_with(
                &genesis,
                &mut ledger,
                &key,
                PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
                AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
                compatibility,
            );
            assert!(receipt.accepted, "{receipt:?}");
        }
        assert_eq!(
            reserve_before - route_reserve(&ledger),
            100 * debited_per_atom
        );
    }
}

fn b23_mint_fixture(
    paused: bool,
    live_value_enabled: bool,
) -> (Genesis, LedgerState, MlDsa65KeyPair, NavMintAtNavOperation) {
    let issuer_key = ml_dsa_65_keygen_from_seed(&[0x69; 32]);
    let issuer = fixture_address(&issuer_key.public_key);
    let (genesis, mut ledger, _, mut redeem) = facility_fixture_for_issuer(false, &issuer);
    let owner = redeem.owner.clone();
    enable_facility(&mut ledger, &mut redeem, &owner);
    ledger.pftl_uniswap_routes[0].live_value_enabled = live_value_enabled;
    ledger.pftl_uniswap_routes[0].paused = paused;
    let nav = ledger.pftl_uniswap_routes[0].native_nav_asset_id.clone();
    ledger.nav_assets[0].circulating_supply = 3_000_000;
    let operation = NavMintAtNavOperation {
        issuer,
        to: owner,
        asset_id: nav,
        amount: 1_000_000,
        epoch: redeem.pricing_nav_epoch,
        reserve_packet_hash: redeem.pricing_reserve_packet_hash,
        settlement_asset_id: String::new(),
        settlement_bucket_id: String::new(),
        settlement_allocation_id: String::new(),
        settlement_amount_atoms: 0,
    };
    (genesis, ledger, issuer_key, operation)
}

#[test]
fn b23_mint_route_rule_follows_activation_height() {
    for (paused, live_value_enabled) in [(true, true), (false, false), (true, false), (false, true)]
    {
        let open = !paused && live_value_enabled;
        for (compatibility, expect_accepted) in
            [(unset(), true), (not_yet_active(), true), (active(), open)]
        {
            let (genesis, mut ledger, issuer_key, operation) =
                b23_mint_fixture(paused, live_value_enabled);
            let before = ledger.pftl_uniswap_routes[0].clone();
            let receipt = submit_with(
                &genesis,
                &mut ledger,
                &issuer_key,
                NAV_MINT_AT_NAV_TRANSACTION_KIND,
                AssetTransactionOperation::NavMintAtNav(operation),
                compatibility,
            );
            let case = format!("paused={paused} live_value={live_value_enabled}");
            assert_eq!(receipt.accepted, expect_accepted, "{case}: {receipt:?}");
            let route = &ledger.pftl_uniswap_routes[0];
            if expect_accepted {
                assert_eq!(
                    route.authorized_valid_supply_atoms,
                    before.authorized_valid_supply_atoms + 1_000_000,
                    "{case}"
                );
            } else {
                assert_eq!(receipt.code, "pftl_uniswap_route_paused", "{case}");
                assert_eq!(
                    route, &before,
                    "{case}: refused mint must not move the route"
                );
            }
        }
    }
}

// Bounded property sweeps, from the PR #368 review. They use a fixed xorshift
// seed, so every run checks the same cases.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}

#[test]
fn capacity_never_breaks_the_backing_invariant_sweep() {
    use crate::market_policy::{
        compute_backing_capacity_with_rounding, post_mint_backing_invariant_holds_with_unit_scale,
        RequirementRounding,
    };
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    let scales = [
        1_u128,
        10,
        1_000_000,
        100_000_000,
        1_000_000_000_000_000_000,
    ];
    let mut checked = 0;
    for _ in 0..100_000 {
        let u = scales[rng.below(scales.len() as u64) as usize];
        let f = u128::from(rng.below(1_000_000_000)) + 1;
        let s = u128::from(rng.next()) % (u * 1000 + 1);
        let a = u128::from(rng.next() % 1_000_000_000_000);
        if post_mint_backing_invariant_holds_with_unit_scale(a, s, f, u) != Ok(true) {
            continue;
        }
        checked += 1;
        let exact = (a * u - s * f) / f;
        let cap =
            compute_backing_capacity_with_rounding(a, s, f, u, RequirementRounding::VaultSafeV1)
                .unwrap();
        assert!(
            post_mint_backing_invariant_holds_with_unit_scale(
                a,
                s + cap.verified_capacity_remaining_atoms,
                f,
                u
            )
            .unwrap(),
            "a={a} s={s} f={f} u={u}"
        );
        assert!(exact >= cap.verified_capacity_remaining_atoms);
        assert!(exact - cap.verified_capacity_remaining_atoms <= u / f + 1);
        // The legacy rounding overstates by at most ceil(u / f) atoms.
        let legacy =
            compute_backing_capacity_with_rounding(a, s, f, u, RequirementRounding::Legacy)
                .unwrap();
        assert!(legacy.verified_capacity_remaining_atoms >= cap.verified_capacity_remaining_atoms);
        assert!(legacy.verified_capacity_remaining_atoms <= exact + u.div_ceil(f));
    }
    assert!(checked > 10_000, "too few valid cases: {checked}");
}

#[test]
fn split_redemption_never_pays_out_more_than_paid_in_sweep() {
    let mut rng = XorShift(0xdead_beef_cafe_f00d);
    let units = [
        ("USDC", "USDC"),
        ("usd_1e8", "USDC"),
        ("USD_1E8", "USDC"),
        ("usd_1e6", "USDC"),
    ];
    let value = |amount, nav, nav_unit, settlement_unit, rounding| {
        vault_bridge_settlement_atoms(amount, 6, nav, nav_unit, settlement_unit, 6, rounding)
            .unwrap()
    };
    for _ in 0..20_000 {
        let (nav_unit, settlement_unit) = units[rng.below(units.len() as u64) as usize];
        let nav = rng.below(300_000_000) + 1;
        let amount = rng.below(5_000_000) + 1;
        let issue_bps = 10_000 + rng.below(200);
        let redeem_bps = (10_000 - rng.below(200)) as u32;
        let reserve_in = value(
            amount,
            nav,
            nav_unit,
            settlement_unit,
            SettlementRounding::Ceil,
        );
        let paid_in = (u128::from(reserve_in) * u128::from(issue_bps)).div_ceil(10_000) as u64;
        let parts = rng.below(50) + 1;
        let mut remaining = amount;
        let (mut debited, mut paid_out) = (0_u64, 0_u64);
        for index in 0..parts {
            if remaining == 0 {
                break;
            }
            let part = if index + 1 == parts {
                remaining
            } else {
                rng.below(remaining) + 1
            };
            remaining -= part;
            let floor = value(
                part,
                nav,
                nav_unit,
                settlement_unit,
                SettlementRounding::Floor,
            );
            let ceil = value(
                part,
                nav,
                nav_unit,
                settlement_unit,
                SettlementRounding::Ceil,
            );
            assert!(floor <= ceil && ceil - floor <= 1);
            debited += floor;
            paid_out += redeem_output(floor, redeem_bps);
        }
        assert!(
            debited <= reserve_in,
            "reserve debited beyond what was paid in"
        );
        assert!(paid_out <= paid_in && paid_out <= debited);
    }
    let floor = |amount, nav| {
        vault_bridge_settlement_atoms(amount, 6, nav, "USDC", "USDC", 6, SettlementRounding::Floor)
    };
    assert_eq!(floor(0, 1).unwrap(), 0);
    assert_eq!(floor(1, 0).unwrap(), 0);
    assert!(floor(u64::MAX, u64::MAX).is_err());
    assert!(
        vault_bridge_settlement_atoms(1, 255, 1, "USDC", "USDC", 6, SettlementRounding::Floor)
            .is_err()
    );
}

#[test]
fn nav_valuation_scale_v1_strict_fixes_precision_bug_and_rejects_unknown_units() {
    // Direct unit checks on `valuation_unit_scale_strict`.
    assert_eq!(valuation_unit_scale_strict("usd_1e6").unwrap(), 1_000_000);
    assert_eq!(valuation_unit_scale_strict("USD_1E8").unwrap(), 100_000_000);
    assert_eq!(valuation_unit_scale_strict("usd_1e0").unwrap(), 1);
    assert_eq!(valuation_unit_scale_strict("usdc").unwrap(), 1_000_000);
    assert_eq!(valuation_unit_scale_strict("USDC").unwrap(), 1_000_000);
    assert_eq!(valuation_unit_scale_strict("micro_usd").unwrap(), 1_000_000);
    assert_eq!(
        valuation_unit_scale_strict("  Micro_USD  ").unwrap(),
        1_000_000
    );

    // Unknown / malformed / overflowing valuation units MUST return Err (no silent 1:1 fallback).
    for bad in [
        "eur",
        "usd_1e40",
        "usd_1e39",
        "usdt_typo",
        "usd_1e",
        "usd_1e+6",
        "usd_1e-6",
        "usd_e8",
        "NAV_UNIT",
        "SOURCE_UNIT",
        "",
    ] {
        assert!(
            valuation_unit_scale_strict(bad).is_err(),
            "expected strict scale error for `{bad}`"
        );
    }

    // Bug reproduction & fix: `micro_usd` + `usd_1e6` with `settlement_asset.precision == 8`.
    // Legacy buggy behavior returned 10^8 for `micro_usd` and 10^6 for `usd_1e6`, causing a 100x error!
    let legacy_bug_settlement = vault_bridge_settlement_atoms_with_mode(
        1_000_000,
        6,
        1_000_000,
        "usd_1e6",
        "micro_usd",
        8,
        SettlementRounding::Ceil,
        false,
    )
    .unwrap();
    assert_eq!(
        legacy_bug_settlement, 100_000_000,
        "legacy pre-activation replay keeps historical 100x precision-coupled result"
    );

    let strict_fixed_settlement = vault_bridge_settlement_atoms_with_mode(
        1_000_000,
        6,
        1_000_000,
        "usd_1e6",
        "micro_usd",
        8,
        SettlementRounding::Ceil,
        true,
    )
    .unwrap();
    assert_eq!(
        strict_fixed_settlement, 1_000_000,
        "post-activation strict mode treats micro_usd as fixed 10^6 independent of precision=8"
    );

    // Same check for `vault_bridge_atoms_to_nav_value_with_mode` (overlay conversion).
    let legacy_overlay_value =
        vault_bridge_atoms_to_nav_value_with_mode(5_000_000, "usd_1e6", "micro_usd", 8, false)
            .unwrap();
    assert_eq!(
        legacy_overlay_value, 50_000,
        "legacy overlay conversion was off by 100x when settlement precision == 8"
    );
    let strict_overlay_value =
        vault_bridge_atoms_to_nav_value_with_mode(5_000_000, "usd_1e6", "micro_usd", 8, true)
            .unwrap();
    assert_eq!(
        strict_overlay_value, 5_000_000,
        "strict overlay conversion is exact 1:1 between usd_1e6 and micro_usd regardless of precision"
    );

    // `usd_1e8` NAV vs `usdc` settlement with precision == 8: strict converts 10^8 -> 10^6 (div by 100).
    let strict_usd8_to_usdc = vault_bridge_settlement_atoms_with_mode(
        1_000_000,
        6,
        200_000_000, // $2.00 in usd_1e8
        "usd_1e8",
        "usdc",
        8,
        SettlementRounding::Ceil,
        true,
    )
    .unwrap();
    assert_eq!(strict_usd8_to_usdc, 2_000_000);

    // Unknown valuation unit: legacy falls back silently 1:1, strict fails explicitly.
    for (nav_u, set_u) in [
        ("eur", "usdc"),
        ("usdc", "eur"),
        ("usd_1e40", "usdc"),
        ("usdt_typo", "micro_usd"),
    ] {
        assert_eq!(
            vault_bridge_settlement_atoms_with_mode(
                1_000_000,
                6,
                1_000_000,
                nav_u,
                set_u,
                6,
                SettlementRounding::Ceil,
                false,
            )
            .unwrap(),
            1_000_000,
            "legacy mode keeps silent 1:1 fallback for ({nav_u}, {set_u})"
        );
        let err = vault_bridge_settlement_atoms_with_mode(
            1_000_000,
            6,
            1_000_000,
            nav_u,
            set_u,
            6,
            SettlementRounding::Ceil,
            true,
        )
        .unwrap_err();
        assert_eq!(err.0, "invalid_nav_valuation_unit");

        let overlay_err =
            vault_bridge_atoms_to_nav_value_with_mode(1_000_000, nav_u, set_u, 6, true)
                .unwrap_err();
        assert_eq!(overlay_err.0, "invalid_nav_valuation_unit");
    }

    // Verify activation gate precedence & legacy genesis_hash invariance.
    let legacy_genesis = Genesis::new("postfiat-local");
    let legacy_json = legacy_genesis.to_json().unwrap();
    assert!(!legacy_json.contains("navcoin_valuation_scale_v1_activation_height"));
    assert!(!legacy_json.contains("solana_epoch_history_bounds_v1_activation_height"));
    assert_eq!(
        genesis_hash(&legacy_genesis),
        genesis_hash(&Genesis::from_json(&legacy_json).unwrap())
    );

    let compat_pre = AssetExecutionCompatibility::strict()
        .with_navcoin_valuation_scale_v1_activation_height(Some(50));
    assert!(!compat_pre.navcoin_valuation_scale_v1_active_for_genesis(&legacy_genesis, 49));
    assert!(compat_pre.navcoin_valuation_scale_v1_active_for_genesis(&legacy_genesis, 50));
    assert!(!AssetExecutionCompatibility::strict()
        .with_navcoin_valuation_scale_v1_activation_height(Some(0))
        .navcoin_valuation_scale_v1_active_for_genesis(&legacy_genesis, 50));

    let new_chain_genesis = Genesis::for_new_chain("postfiat-local", 4);
    assert!(AssetExecutionCompatibility::strict()
        .navcoin_valuation_scale_v1_active_for_genesis(&new_chain_genesis, 1));
    assert!(!AssetExecutionCompatibility::strict()
        .navcoin_valuation_scale_v1_active_for_genesis(&new_chain_genesis, 0));
}

#[test]
fn nav_reserve_overlay_respects_navcoin_valuation_scale_v1_activation() {
    let legacy_genesis = Genesis::new("postfiat-local");
    let nav_asset_def =
        AssetDefinition::new(&legacy_genesis.chain_id, "issuer-nav", "NAVX", 1, 6).unwrap();
    // Settlement asset with precision = 8 and valuation_unit = "micro_usd".
    let settlement_def =
        AssetDefinition::new(&legacy_genesis.chain_id, "issuer-set", "SET8", 1, 8).unwrap();
    let nav_asset = NavTrackedAsset::new(
        &nav_asset_def.asset_id,
        &nav_asset_def.issuer,
        &nav_asset_def.issuer,
        "profile-nav",
        "usd_1e6",
        &nav_asset_def.issuer,
    )
    .unwrap();
    let settlement_nav = NavTrackedAsset::new(
        &settlement_def.asset_id,
        &settlement_def.issuer,
        &settlement_def.issuer,
        "profile-set",
        "micro_usd",
        &settlement_def.issuer,
    )
    .unwrap();
    let bucket_id = "aa".repeat(48);
    let receipt_id = "bb".repeat(48);
    let mut ledger = LedgerState::new(Vec::new());
    ledger.asset_definitions.push(nav_asset_def.clone());
    ledger.asset_definitions.push(settlement_def.clone());
    ledger.nav_assets.push(nav_asset.clone());
    ledger.nav_assets.push(settlement_nav);
    ledger
        .vault_bridge_bucket_states
        .push(VaultBridgeBucketState {
            bucket_id: bucket_id.clone(),
            asset_id: settlement_def.asset_id.clone(),
            source_domain: "solana:mainnet".to_string(),
            policy_hash: "cc".repeat(48),
            gross_receipt_atoms: 5_000_000,
            counted_value_atoms: 5_000_000,
            nav_subscription_allocations_atoms: 5_000_000,
            redemption_queue_atoms: 0,
            outstanding_vault_bridge_atoms: 0,
            other_allocations_atoms: 0,
            impairment_factor_bps: 10_000,
            status: VAULT_BRIDGE_BUCKET_STATUS_ACTIVE.to_string(),
            last_packet_epoch: 1,
            last_updated_height: 1,
        });
    ledger.vault_bridge_receipts.push(VaultBridgeReceipt {
        receipt_id: receipt_id.clone(),
        asset_id: settlement_def.asset_id.clone(),
        source_domain: "solana:mainnet".to_string(),
        source_asset: "spl:test".to_string(),
        claim_type: "deposit".to_string(),
        source_tx_or_attestation: "dd".repeat(32),
        bucket_id: bucket_id.clone(),
        policy_hash: "cc".repeat(48),
        vault_id: "vault-1".to_string(),
        haircut_bps: 0,
        amount_atoms: 5_000_000,
        counted_value_atoms: 5_000_000,
        allocated_value_atoms: 5_000_000,
        finality_ref: "slot:1".to_string(),
        bridge_deposit_evidence: None,
        solana_deposit_evidence: None,
        status: VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.to_string(),
        created_at_height: 1,
        finalized_at_height: 1,
        counted_at_height: 1,
        expires_at_height: 1000,
    });
    ledger.vault_bridge_allocations.push(VaultBridgeAllocation {
        last_release_height: 0,
        allocation_id: "ee".repeat(48),
        asset_id: settlement_def.asset_id.clone(),
        bucket_id: bucket_id.clone(),
        receipt_id,
        purpose: VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION.to_string(),
        consumer_id: format!("nav_subscription:{}", nav_asset_def.asset_id),
        amount_atoms: 5_000_000,
        released_atoms: 0,
        created_at_height: 1,
        retired_at_height: 2,
    });

    let compat = AssetExecutionCompatibility::strict()
        .with_navcoin_valuation_scale_v1_activation_height(Some(10));

    // Pre-activation height 9: legacy precision-coupled behavior (5_000_000 * 10^6 / 10^8 = 50_000).
    let pre = nav_subscription_reserve_overlay_for_asset_with_compatibility(
        &ledger,
        &nav_asset_def.asset_id,
        &legacy_genesis,
        9,
        compat,
    )
    .unwrap()
    .unwrap();
    assert_eq!(pre.value_nav_units, 50_000);

    // Post-activation height 10: strict fixed 10^6 for micro_usd -> exact 5_000_000.
    let post = nav_subscription_reserve_overlay_for_asset_with_compatibility(
        &ledger,
        &nav_asset_def.asset_id,
        &legacy_genesis,
        10,
        compat,
    )
    .unwrap()
    .unwrap();
    assert_eq!(post.value_nav_units, 5_000_000);

    // Unknown valuation unit fails explicitly post-activation while legacy replays 1:1.
    ledger.nav_assets[1].valuation_unit = "eur".to_string();
    let pre_unknown = nav_subscription_reserve_overlay_for_asset_with_compatibility(
        &ledger,
        &nav_asset_def.asset_id,
        &legacy_genesis,
        9,
        compat,
    )
    .unwrap()
    .unwrap();
    assert_eq!(pre_unknown.value_nav_units, 5_000_000);
    let post_unknown = nav_subscription_reserve_overlay_for_asset_with_compatibility(
        &ledger,
        &nav_asset_def.asset_id,
        &legacy_genesis,
        10,
        compat,
    )
    .unwrap_err();
    assert!(
        post_unknown.contains("invalid_nav_valuation_unit"),
        "expected invalid_nav_valuation_unit, got: {post_unknown}"
    );
}

#[test]
fn subscribe_multiplier_step_rounds_up() {
    // The base is 901031.13, rounded to 901032 before applying 10050 bps.
    // Rounding only once would charge 905537 instead of 905538.
    let (genesis, mut ledger, key, redeem) = h430_route();
    let route = &mut ledger.pftl_uniswap_routes[0];
    route.paused = false;
    route.live_value_enabled = true;
    let settlement_asset_id = route.settlement_asset_id.clone();
    let reserve = PftlUniswapOrderReserveOperation {
        settlement_source_asset_id: None,
        subscriber: redeem.owner.clone(),
        route_id: redeem.route_id.clone(),
        reservation_id: "ab".repeat(48),
        ethereum_recipient: "0x1111111111111111111111111111111111111111".into(),
        route_epoch: redeem.route_epoch,
        policy_epoch: redeem.policy_epoch,
        policy_hash: redeem.policy_hash,
        mint_amount_atoms: H430_AMOUNT,
        max_settlement_value_atoms: 905_539,
        expires_at_height: HEIGHT + 1,
    };
    let receipt = submit_with(
        &genesis,
        &mut ledger,
        &key,
        PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND,
        AssetTransactionOperation::PftlUniswapOrderReserve(reserve.clone()),
        active(),
    );
    assert!(receipt.accepted, "{receipt:?}");
    let before = &ledger.pftl_uniswap_routes[0];
    for due in [905_537, 905_538, 905_539] {
        let mut trial = ledger.clone();
        let subscribe = PftlUniswapPrimarySubscribeV2Operation {
            subscriber: redeem.owner.clone(),
            route_id: redeem.route_id.clone(),
            reservation_id: reserve.reservation_id.clone(),
            subscription_nonce: "cd".repeat(32),
            settlement_asset_id: settlement_asset_id.clone(),
            settlement_value_atoms: due,
            pricing_nav_epoch: redeem.pricing_nav_epoch,
            pricing_reserve_packet_hash: redeem.pricing_reserve_packet_hash.clone(),
        };
        let receipt = submit_with(
            &genesis,
            &mut trial,
            &key,
            PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapPrimarySubscribeV2(subscribe),
            active(),
        );
        let after = &trial.pftl_uniswap_routes[0];
        if due == 905_538 {
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(
                after.settlement_reserve_atoms - before.settlement_reserve_atoms,
                H430_CEIL
            );
            assert_eq!(
                after.v2.as_ref().unwrap().non_nav_spread_atoms
                    - before.v2.as_ref().unwrap().non_nav_spread_atoms,
                due - H430_CEIL
            );
        } else {
            assert!(!receipt.accepted);
            assert_eq!(receipt.code, "pftl_uniswap_subscription_slippage");
            assert_eq!(after, before);
        }
    }
}

const NOT_LIVE: [(&str, bool, bool); 3] = [
    ("paused", true, true),
    ("live value disabled", false, false),
    ("paused and live value disabled", true, false),
];

fn set_route_flags(ledger: &mut LedgerState, paused: bool, live_value_enabled: bool) {
    let route = &mut ledger.pftl_uniswap_routes[0];
    route.paused = paused;
    route.live_value_enabled = live_value_enabled;
}

#[test]
fn route_state_that_breaks_supply_conservation_is_refused() {
    const LIVE_SUPPLY: &str = "pftl_uniswap_route live supply must equal authorized valid supply";
    const NATIVE_SUM: &str =
        "pftl_uniswap_route native spendable balances must sum to pftl spendable supply";
    let (genesis, ledger, key, redeem) = h430_route();
    let owner = redeem.owner.clone();
    let good = ledger.pftl_uniswap_routes[0].clone();
    good.validate().unwrap();

    type Break = fn(&mut PftlUniswapConsensusRouteState, &str);
    let cases: [(&str, Break, &str); 8] = [
        (
            "authorized above live supply",
            |route, _| route.authorized_valid_supply_atoms += 1,
            LIVE_SUPPLY,
        ),
        (
            "authorized below live supply",
            |route, _| route.authorized_valid_supply_atoms -= 1,
            LIVE_SUPPLY,
        ),
        (
            "unbacked bridge claim",
            |route, _| route.outstanding_bridge_claims_atoms += 1,
            "pftl_uniswap_route claims differ from source-debited exports",
        ),
        (
            "unbacked pending return import",
            |route, _| route.pending_return_import_claims_atoms += 1,
            LIVE_SUPPLY,
        ),
        (
            "unbacked Ethereum supply",
            |route, _| route.ethereum_spendable_supply_atoms += 1,
            LIVE_SUPPLY,
        ),
        (
            "unbacked other-venue supply",
            |route, _| route.other_registered_venue_supply_atoms += 1,
            LIVE_SUPPLY,
        ),
        (
            "wallet balance above PFTL spendable supply",
            |route, owner| {
                *route
                    .native_spendable_balances_atoms
                    .get_mut(owner)
                    .unwrap() += 1
            },
            NATIVE_SUM,
        ),
        (
            // Live supply still equals authorized supply; only the wallet sum is off.
            "PFTL spendable supply below the wallet balances",
            |route, _| {
                route.pftl_spendable_supply_atoms -= 1;
                route.ethereum_spendable_supply_atoms += 1;
            },
            NATIVE_SUM,
        ),
    ];
    for (case, break_route, expected) in cases {
        let mut route = good.clone();
        break_route(&mut route, &owner);
        assert_eq!(route.validate(), Err(expected.to_string()), "{case}");

        // Through a handler: a redemption on the broken route is refused when
        // the handler validates the next route state, and the route is kept.
        let mut ledger = ledger.clone();
        ledger.pftl_uniswap_routes[0] = route.clone();
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem.clone()),
            active(),
        );
        assert!(!receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(receipt.code, "bad_pftl_uniswap_route", "{case}");
        assert_eq!(ledger.pftl_uniswap_routes[0], route, "{case}");
    }

    // Control: the same redemption is accepted on the unbroken route.
    let mut ledger = ledger.clone();
    let receipt = submit_with(
        &genesis,
        &mut ledger,
        &key,
        PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
        AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
        active(),
    );
    assert!(receipt.accepted, "{receipt:?}");
}

fn private_issue_payload(
    ledger: &LedgerState,
    redeem: &PftlUniswapPrimaryRedeemOperation,
) -> AssetOrchardPrivatePrimaryIssueActionPayload {
    let base =
        required_vault_bridge_settlement_atoms(H430_AMOUNT, 6, H430_NAV, "USD_1E8", "USDC", 6)
            .unwrap();
    let policy = &ledger.pftl_uniswap_routes[0]
        .v2
        .as_ref()
        .unwrap()
        .primary_market_policy;
    AssetOrchardPrivatePrimaryIssueActionPayload {
        relayer: None,
        version: 1,
        schema: "postfiat-asset-orchard-private-primary-issue-action-v1".to_string(),
        pool_id: "asset-orchard-v1".to_string(),
        route_id: redeem.route_id.clone(),
        subscriber: redeem.owner.clone(),
        ethereum_recipient: "0x5555555555555555555555555555555555555555".to_string(),
        reservation_id: "c5".repeat(48),
        subscription_nonce: "c6".repeat(32),
        route_epoch: redeem.route_epoch,
        policy_epoch: redeem.policy_epoch,
        policy_hash: policy.policy_hash.clone(),
        pricing_nav_epoch: redeem.pricing_nav_epoch,
        pricing_reserve_packet_hash: redeem.pricing_reserve_packet_hash.clone(),
        mint_amount_atoms: H430_AMOUNT,
        settlement_value_atoms: (u128::from(base) * u128::from(policy.issue_multiplier_bps))
            .div_ceil(10_000) as u64,
        expires_at_height: 30,
        output_commitment: String::new(),
        encrypted_output: String::new(),
        output_validity_action_json: String::new(),
        proof_system_id: String::new(),
        circuit_id: String::new(),
        pool_domain: String::new(),
        anchor: String::new(),
        nullifier: String::new(),
        randomized_verification_key: String::new(),
        settlement_asset_tag_lo: 0,
        settlement_asset_tag_hi: 0,
        native_nav_asset_tag_lo: 0,
        native_nav_asset_tag_hi: 0,
        primary_binding_hash: String::new(),
        proof: String::new(),
        spend_authorization_signature: String::new(),
    }
}

#[test]
fn paused_or_value_disabled_route_refuses_private_issue() {
    let (_, ledger, _, redeem) = h430_route();
    let payload = private_issue_payload(&ledger, &redeem);

    // Control: the same payload is accepted on a live route and mints.
    let mut live = ledger.clone();
    set_route_flags(&mut live, false, true);
    let supply_before = live.pftl_uniswap_routes[0].authorized_valid_supply_atoms;
    apply_asset_orchard_private_primary_issue_route_transition(&mut live, &payload, HEIGHT)
        .expect("private issue on a live route");
    assert_eq!(
        live.pftl_uniswap_routes[0].authorized_valid_supply_atoms,
        supply_before + H430_AMOUNT
    );

    for (case, paused, live_value_enabled) in NOT_LIVE {
        let mut ledger = ledger.clone();
        set_route_flags(&mut ledger, paused, live_value_enabled);
        let before = ledger.clone();
        let error = apply_asset_orchard_private_primary_issue_route_transition(
            &mut ledger,
            &payload,
            HEIGHT,
        )
        .expect_err(case);
        assert_eq!(error.0, "pftl_uniswap_route_paused", "{case}");
        assert_eq!(
            ledger, before,
            "{case}: a refused issue must not move state"
        );
    }
}

const EXIT_ATOMS: u64 = 400_000;

/// The h430 route with `EXIT_ATOMS` of the owner's balance moved off PFTL:
/// into a source-debited export packet when `exported`, else onto Ethereum.
/// The owner is made reserve operator so it may sign the operator exits.
fn exit_fixture(exported: bool) -> (Genesis, LedgerState, MlDsa65KeyPair, String, String) {
    let (genesis, mut ledger, key, redeem) = h430_route();
    let owner = redeem.owner.clone();
    ledger.nav_assets[0].reserve_operator = owner.clone();
    let nav = ledger.pftl_uniswap_routes[0].native_nav_asset_id.clone();
    ledger
        .trustlines
        .iter_mut()
        .find(|line| line.account == owner && line.asset_id == nav)
        .unwrap()
        .balance -= EXIT_ATOMS;
    let packet_hash = "e1".repeat(48);
    let route = &mut ledger.pftl_uniswap_routes[0];
    route.pftl_spendable_supply_atoms -= EXIT_ATOMS;
    *route
        .native_spendable_balances_atoms
        .get_mut(&owner)
        .unwrap() -= EXIT_ATOMS;
    if exported {
        route.outstanding_bridge_claims_atoms += EXIT_ATOMS;
        route
            .export_nonces
            .insert("e2".repeat(32), packet_hash.clone());
        route.export_packets.insert(
            packet_hash.clone(),
            PftlUniswapConsensusExportPacket {
                packet_hash: packet_hash.clone(),
                nonce: "e2".repeat(32),
                source_wallet: owner.clone(),
                ethereum_recipient: "0x5555555555555555555555555555555555555555".to_string(),
                amount_atoms: EXIT_ATOMS,
                settlement_value_atoms: None,
                source_height: 5,
                destination_deadline_seconds: 1,
                refund_not_before_height: HEIGHT,
                status: PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED.to_string(),
                ethereum_packet_digest: None,
                ethereum_packet_schema_version: None,
                route_epoch: None,
                policy_hash: None,
                reservation_id: None,
            },
        );
    } else {
        route.ethereum_spendable_supply_atoms += EXIT_ATOMS;
    }
    route.validate().unwrap();
    (genesis, ledger, key, owner, packet_hash)
}

fn owner_nav_balance(ledger: &LedgerState, owner: &str) -> u64 {
    let nav = &ledger.pftl_uniswap_routes[0].native_nav_asset_id;
    ledger
        .trustline_for_account_asset(owner, nav)
        .unwrap()
        .balance
}

#[test]
fn paused_or_value_disabled_route_still_refunds_source() {
    for (case, paused, live_value_enabled) in NOT_LIVE {
        let (genesis, mut ledger, key, owner, packet_hash) = exit_fixture(true);
        set_route_flags(&mut ledger, paused, live_value_enabled);
        let before = ledger.pftl_uniswap_routes[0].clone();
        let balance_before = owner_nav_balance(&ledger, &owner);
        let refund = PftlUniswapRefundSourceOperation {
            cancelled_height: None,
            finalized_height: None,
            source_receipt_height: None,
            operator: owner.clone(),
            route_id: before.route_id.clone(),
            packet_hash: packet_hash.clone(),
            non_consumption_proof_hash: pftl_uniswap_non_consumption_proof_hash(
                &before.route_id,
                &packet_hash,
                HEIGHT,
            )
            .unwrap(),
            external_event_proof: None,
        };
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapRefundSource(refund),
            active(),
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        let route = &ledger.pftl_uniswap_routes[0];
        assert_eq!(
            (route.paused, route.live_value_enabled),
            (paused, live_value_enabled),
            "{case}"
        );
        assert_eq!(route.outstanding_bridge_claims_atoms, 0, "{case}");
        assert_eq!(
            route.pftl_spendable_supply_atoms,
            before.pftl_spendable_supply_atoms + EXIT_ATOMS,
            "{case}"
        );
        assert_eq!(
            route.authorized_valid_supply_atoms, before.authorized_valid_supply_atoms,
            "{case}: a refund does not change supply"
        );
        assert_eq!(
            route.export_packets[&packet_hash].status, PFTL_UNISWAP_EXPORT_STATUS_SOURCE_REFUNDED,
            "{case}"
        );
        assert_eq!(
            owner_nav_balance(&ledger, &owner),
            balance_before + EXIT_ATOMS,
            "{case}"
        );
    }
}

#[test]
fn paused_or_value_disabled_route_still_imports_return() {
    for (case, paused, live_value_enabled) in NOT_LIVE {
        let (genesis, mut ledger, key, owner, _) = exit_fixture(false);
        set_route_flags(&mut ledger, paused, live_value_enabled);
        let before = ledger.pftl_uniswap_routes[0].clone();
        let balance_before = owner_nav_balance(&ledger, &owner);
        let sender = "0x5555555555555555555555555555555555555555";
        let nonce = "ab".repeat(32);
        let (burn_height, finalized_height) = (20, 20 + before.return_finality_blocks);
        let burn_event_hash = pftl_uniswap_return_burn_id_from_fields(
            before.ethereum_chain_id,
            &before.handoff_controller,
            &before.wrapped_navcoin_token,
            &before.native_nav_asset_id,
            sender,
            &owner,
            EXIT_ATOMS,
            &nonce,
            burn_height,
        )
        .unwrap();
        let import = PftlUniswapReturnImportOperation {
            operator: owner.clone(),
            route_id: before.route_id.clone(),
            burn_event_hash: burn_event_hash.clone(),
            ethereum_chain_id: before.ethereum_chain_id,
            bridge_controller: before.handoff_controller.clone(),
            wrapped_navcoin_token: before.wrapped_navcoin_token.clone(),
            native_nav_asset_id: before.native_nav_asset_id.clone(),
            ethereum_sender: sender.to_string(),
            pftl_recipient: owner.clone(),
            amount_atoms: EXIT_ATOMS,
            return_nonce: nonce,
            burn_height,
            finalized_height,
            external_event_proof: None,
        };
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_RETURN_IMPORT_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapReturnImport(import),
            active(),
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        let route = &ledger.pftl_uniswap_routes[0];
        assert_eq!(
            (route.paused, route.live_value_enabled),
            (paused, live_value_enabled),
            "{case}"
        );
        assert_eq!(route.ethereum_spendable_supply_atoms, 0, "{case}");
        assert_eq!(
            route.pftl_spendable_supply_atoms,
            before.pftl_spendable_supply_atoms + EXIT_ATOMS,
            "{case}"
        );
        assert_eq!(
            route.authorized_valid_supply_atoms, before.authorized_valid_supply_atoms,
            "{case}: a return import does not change supply"
        );
        assert!(
            route.return_imports.contains_key(&burn_event_hash),
            "{case}"
        );
        assert_eq!(
            owner_nav_balance(&ledger, &owner),
            balance_before + EXIT_ATOMS,
            "{case}"
        );
    }
}

#[test]
fn paused_or_value_disabled_route_still_redeems() {
    for (_, paused, live) in NOT_LIVE {
        let (genesis, mut ledger, key, redeem) = h430_route();
        let route = &mut ledger.pftl_uniswap_routes[0];
        route.paused = paused;
        route.live_value_enabled = live;
        let before = route.authorized_valid_supply_atoms;
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
            active(),
        );
        assert!(receipt.accepted, "{receipt:?}");
        let after = &ledger.pftl_uniswap_routes[0];
        assert_eq!(after.authorized_valid_supply_atoms, before - H430_AMOUNT);
        assert_eq!((after.paused, after.live_value_enabled), (paused, live));
        after.validate().unwrap();
    }
}

#[test]
fn paused_or_value_disabled_route_refuses_reserve_funding() {
    let (genesis, mut ledger, key, mut redeem) = facility_fixture(false);
    let owner = redeem.owner.clone();
    enable_facility(&mut ledger, &mut redeem, &owner);
    ledger.nav_assets[0].reserve_operator = owner.clone();
    let funding = PftlUniswapRedemptionFundOperation {
        funding_sequence: Some(1),
        funder: owner,
        route_id: redeem.route_id,
        settlement_asset_id: ledger.pftl_uniswap_routes[0].settlement_asset_id.clone(),
        funding_nonce: "78".repeat(32),
        amount_atoms: 1_000_000,
    };
    for (paused, live) in [(true, true), (false, false), (true, false), (false, true)] {
        let mut trial = ledger.clone();
        let route = &mut trial.pftl_uniswap_routes[0];
        route.paused = paused;
        route.live_value_enabled = live;
        let before = route.clone();
        let receipt = submit_with(
            &genesis,
            &mut trial,
            &key,
            PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapRedemptionFund(funding.clone()),
            active(),
        );
        let after = &trial.pftl_uniswap_routes[0];
        if paused || !live {
            assert!(!receipt.accepted);
            assert_eq!(receipt.code, "pftl_uniswap_route_paused");
            assert_eq!(after, &before);
        } else {
            assert!(receipt.accepted, "{receipt:?}");
            assert_eq!(
                after.settlement_reserve_atoms - before.settlement_reserve_atoms,
                funding.amount_atoms
            );
        }
    }
}

#[test]
#[ignore = "opt-in fee sizing"]
fn empirical_fee_mint() {
    let _profile = crate::tests::pin_historical_fixture();
    let (genesis, ledger, key, op) = b23_mint_fixture(false, true);
    let tx = signed_asset_transaction_with_minimum_fee(
        &genesis,
        &ledger,
        &key,
        NAV_MINT_AT_NAV_TRANSACTION_KIND,
        ledger.account(&op.issuer).unwrap().sequence + 1,
        AssetTransactionOperation::NavMintAtNav(op),
    );
    let rules = AssetExecutionCompatibility::strict()
        .with_navcoin_vault_safety_v1_activation_height(Some(HEIGHT));
    crate::tests::fee_measure::measure(
        "nav_mint",
        serde_json::to_vec(&tx).unwrap().len(),
        minimum_asset_transaction_fee_for_ledger(&ledger, &tx),
        |_| ledger.clone(),
        |state| {
            let r = crate::execute_asset_transaction_with_compatibility(
                &genesis, state, &tx, HEIGHT, rules,
            );
            assert!(r.accepted, "{r:?}");
        },
        |state| serde_json::to_vec(state).unwrap().len(),
    );
}
