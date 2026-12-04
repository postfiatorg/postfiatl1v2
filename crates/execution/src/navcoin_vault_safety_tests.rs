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
    let owner = address_from_public_key(&key.public_key);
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
        let owner = address_from_public_key(&key.public_key);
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
    let issuer = address_from_public_key(&issuer_key.public_key);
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
fn paused_or_value_disabled_route_still_redeems() {
    // A pause stops issuance, not exits: a holder can still redeem on a
    // paused route and on a route whose live value is disabled.
    for (case, paused, live_value_enabled) in [
        ("paused", true, true),
        ("live value disabled", false, false),
        ("paused and live value disabled", true, false),
    ] {
        let (genesis, mut ledger, key, redeem) = h430_route();
        {
            let route = &mut ledger.pftl_uniswap_routes[0];
            route.paused = paused;
            route.live_value_enabled = live_value_enabled;
        }
        let supply_before = ledger.pftl_uniswap_routes[0].authorized_valid_supply_atoms;
        let reserve_before = route_reserve(&ledger);
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
            active(),
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        let route = &ledger.pftl_uniswap_routes[0];
        assert_eq!(route.paused, paused, "{case}");
        assert_eq!(
            supply_before - route.authorized_valid_supply_atoms,
            H430_AMOUNT,
            "{case}"
        );
        assert_eq!(
            reserve_before - route_reserve(&ledger),
            H430_FLOOR,
            "{case}"
        );
    }
}

// Single-purpose tests for rules of docs/specs/navcoin-vault-v1.md that had
// no test of their own: R8, R11 (private issue, reserve funding), R13 (source
// refund, return import) and the multiplier step of R4.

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
            LIVE_SUPPLY,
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
                route.outstanding_bridge_claims_atoms += 1;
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

#[test]
fn paused_or_value_disabled_route_refuses_reserve_funding() {
    let (genesis, mut ledger, key, mut redeem) = facility_fixture(false);
    let owner = redeem.owner.clone();
    enable_facility(&mut ledger, &mut redeem, &owner);
    ledger.nav_assets[0].reserve_operator = owner.clone();
    let fund = PftlUniswapRedemptionFundOperation {
        funding_sequence: Some(1),
        funder: owner,
        route_id: redeem.route_id.clone(),
        settlement_asset_id: ledger.pftl_uniswap_routes[0].settlement_asset_id.clone(),
        funding_nonce: "78".repeat(32),
        amount_atoms: 5_000_000,
    };
    let run = |paused, live_value_enabled| {
        let mut ledger = ledger.clone();
        set_route_flags(&mut ledger, paused, live_value_enabled);
        let before = ledger.pftl_uniswap_routes[0].clone();
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapRedemptionFund(fund.clone()),
            active(),
        );
        (receipt, before, ledger.pftl_uniswap_routes[0].clone())
    };

    // Control: the same funding is accepted on a live route.
    let (receipt, before, after) = run(false, true);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!(
        after.settlement_reserve_atoms,
        before.settlement_reserve_atoms + 5_000_000
    );

    for (case, paused, live_value_enabled) in NOT_LIVE {
        let (receipt, before, after) = run(paused, live_value_enabled);
        assert!(!receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(receipt.code, "pftl_uniswap_route_paused", "{case}");
        assert_eq!(
            after, before,
            "{case}: refused funding must not move the route"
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
fn subscribe_multiplier_step_rounds_up() {
    // 1e6 atoms at NAV 0.90103113 have base value ceil(901,031.13) = 901,032.
    // At the a666 issue multiplier 10050 the product is 9,055,371,600, which
    // 10000 does not divide: 905,537.16. The subscriber pays 905,538.
    const BASE: u64 = H430_CEIL;
    const DUE: u64 = 905_538;
    assert_eq!(PFTL_UNISWAP_A666_ISSUE_MULTIPLIER_BPS, 10_050);
    assert_ne!(u128::from(BASE) * 10_050 % 10_000, 0);
    assert_eq!(u128::from(BASE) * 10_050 / 10_000, u128::from(DUE - 1));
    assert_eq!(checked_mul_div_ceil(BASE, 10_050, 10_000).unwrap(), DUE);

    let (genesis, mut ledger, key, redeem) = h430_route();
    set_route_flags(&mut ledger, false, true);
    let owner = redeem.owner.clone();
    let settlement = ledger.pftl_uniswap_routes[0].settlement_asset_id.clone();
    let settlement_balance = |ledger: &LedgerState| {
        ledger
            .trustline_for_account_asset(&owner, &settlement)
            .unwrap()
            .balance
    };
    let reservation_id = "d1".repeat(48);
    let receipt = submit_with(
        &genesis,
        &mut ledger,
        &key,
        PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND,
        AssetTransactionOperation::PftlUniswapOrderReserve(PftlUniswapOrderReserveOperation {
            settlement_source_asset_id: None,
            subscriber: owner.clone(),
            route_id: redeem.route_id.clone(),
            reservation_id: reservation_id.clone(),
            ethereum_recipient: "0x4444444444444444444444444444444444444444".to_string(),
            route_epoch: redeem.route_epoch,
            policy_epoch: redeem.policy_epoch,
            policy_hash: redeem.policy_hash.clone(),
            mint_amount_atoms: H430_AMOUNT,
            max_settlement_value_atoms: DUE + 10,
            expires_at_height: 30,
        }),
        active(),
    );
    assert!(receipt.accepted, "reserve: {receipt:?}");
    let balance_before = settlement_balance(&ledger) + DUE + 10;
    let route_before = ledger.pftl_uniswap_routes[0].clone();
    let subscribe = |settlement_value_atoms| {
        AssetTransactionOperation::PftlUniswapPrimarySubscribeV2(
            PftlUniswapPrimarySubscribeV2Operation {
                subscriber: owner.clone(),
                route_id: redeem.route_id.clone(),
                reservation_id: reservation_id.clone(),
                subscription_nonce: "d2".repeat(32),
                settlement_asset_id: settlement.clone(),
                settlement_value_atoms,
                pricing_nav_epoch: redeem.pricing_nav_epoch,
                pricing_reserve_packet_hash: redeem.pricing_reserve_packet_hash.clone(),
            },
        )
    };

    // The rounded-down amount, and one atom too many, are both refused.
    for wrong in [DUE - 1, DUE + 1] {
        let receipt = submit_with(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND,
            subscribe(wrong),
            active(),
        );
        assert!(!receipt.accepted, "{wrong}: {receipt:?}");
        assert_eq!(receipt.code, "pftl_uniswap_subscription_slippage");
        assert_eq!(ledger.pftl_uniswap_routes[0], route_before);
    }

    let receipt = submit_with(
        &genesis,
        &mut ledger,
        &key,
        PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND,
        subscribe(DUE),
        active(),
    );
    assert!(receipt.accepted, "subscribe: {receipt:?}");
    let route = &ledger.pftl_uniswap_routes[0];
    assert_eq!(
        route.settlement_reserve_atoms - route_before.settlement_reserve_atoms,
        BASE,
        "the reserve takes the base value"
    );
    assert_eq!(
        route.v2.as_ref().unwrap().non_nav_spread_atoms
            - route_before.v2.as_ref().unwrap().non_nav_spread_atoms,
        DUE - BASE,
        "the spread is the rounded-up remainder"
    );
    assert_eq!(
        balance_before - settlement_balance(&ledger),
        DUE,
        "the subscriber pays settlement_due net of the escrow refund"
    );
    assert_eq!(
        route.authorized_valid_supply_atoms,
        route_before.authorized_valid_supply_atoms + H430_AMOUNT
    );
}

/// What the Rust side expects the Lean executable to print for one case.
enum RustSide {
    /// Rust accepts or refuses for a reason the model also has: exact line.
    Line(String),
    /// Rust refuses because a `u128` product overflows. The model uses
    /// unbounded naturals, so it must return a value (spec limit L2).
    BeyondU128,
    /// Rust refuses because the result does not fit `u64`. The model must
    /// return a value above `u64::MAX`.
    AboveU64,
}

/// Differential test (spec open item G1): the Rust functions and the Lean
/// model's executable functions get the same inputs and must agree on the
/// NAV floor, the backing capacity under both roundings, the settlement base
/// value under both roundings, and the two multiplier steps.
///
/// It needs the Lean toolchain, so it is ignored by default. Run it with:
///
/// ```text
/// export PATH=$HOME/.elan/bin:$PATH
/// cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs the Lean toolchain (`lake` on PATH); run with `-- --ignored`"]
fn rust_and_lean_agree_on_floor_capacity_and_settlement() {
    use crate::market_policy::{
        compute_backing_capacity_with_rounding, compute_nav_floor_with_unit_scale,
        MarketPolicyError, RequirementRounding,
    };
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut cases: Vec<(String, RustSide)> = Vec::new();

    let market = |result: Result<String, MarketPolicyError>, product_overflows: bool| match result {
        Ok(line) => RustSide::Line(line),
        Err(MarketPolicyError::Overflow) => {
            assert!(product_overflows, "unexpected intermediate overflow");
            RustSide::BeyondU128
        }
        Err(_) => RustSide::Line("err".to_string()),
    };
    let mut nav_floor = |a: u128, s: u128, f: u128, u: u128| {
        let rust = compute_nav_floor_with_unit_scale(a, s, f, u).map(|floor| {
            format!(
                "ok {} {}",
                floor.nav_per_unit_usd_e8, floor.nav_floor_usd_e8
            )
        });
        cases.push((
            format!("nav_floor {a} {s} {f} {u}"),
            market(rust, a.checked_mul(u).is_none()),
        ));
    };
    let scales = [
        1_u128,
        10,
        1_000_000,
        100_000_000,
        1_000_000_000_000_000_000,
    ];
    let mut rng = XorShift(0x0123_4567_89ab_cdef);
    // The worked example of the Lean executable, then refusals, then a sweep.
    nav_floor(125_000_000_000, 100 * scales[4], 9_500, scales[4]);
    nav_floor(1, 0, 1, 1);
    nav_floor(1, 1, 1, 0);
    nav_floor(1, 1, 10_001, 1);
    nav_floor(u128::MAX, 1, 10_000, 2);
    for _ in 0..2_000 {
        let u = scales[rng.below(scales.len() as u64) as usize];
        let a = u128::from(rng.next() % 1_000_000_000_000_000);
        let s = u128::from(rng.next()) % (u * 1000 + 1);
        let f = u128::from(rng.below(10_003));
        nav_floor(a, s, f, u);
    }

    let mut capacity = |a: u128, s: u128, f: u128, u: u128| {
        for (command, rounding) in [
            ("capacity_legacy", RequirementRounding::Legacy),
            ("capacity_ceil", RequirementRounding::VaultSafeV1),
        ] {
            let rust = compute_backing_capacity_with_rounding(a, s, f, u, rounding).map(|cap| {
                format!(
                    "ok {} {} {}",
                    cap.backing_required_usd_e8,
                    cap.verified_capacity_remaining_usd_e8,
                    cap.verified_capacity_remaining_atoms
                )
            });
            cases.push((
                format!("{command} {a} {s} {f} {u}"),
                market(rust, s.checked_mul(f).is_none()),
            ));
        }
    };
    // Spec section 3.2: legacy reports 1e10 atoms, the gated rule reports 0.
    capacity(100_000_000, scales[4] - 1, 100_000_000, scales[4]);
    capacity(1, 1, 0, 1);
    capacity(1, 1, 1, 0);
    capacity(u128::MAX, u128::MAX, 3, 7);
    for _ in 0..2_000 {
        let u = scales[rng.below(scales.len() as u64) as usize];
        let f = u128::from(rng.below(1_000_000_000));
        let s = u128::from(rng.next()) % (u * 1000 + 1);
        let a = u128::from(rng.next() % 1_000_000_000_000);
        capacity(a, s, f, u);
    }

    // Arithmetic parity for the current operand mapping (spec L7). Unit selection
    // is deliberately separate from the production valuation_unit_scale function.
    let units = |precision: u8| {
        [
            ("usd_1e8", 100_000_000_u128),
            ("usd_1e18", 10_u128.pow(18)),
            ("usdc", 10_u128.pow(precision.into())),
            ("micro_usd", 10_u128.pow(precision.into())),
        ]
    };
    let mut legacy_unit_results = 0;
    let mut base_value = |amount: u64,
                          nav: u64,
                          precision: u8,
                          settlement_precision: u8,
                          nav_index: usize,
                          settlement_index: usize| {
        let units = units(settlement_precision);
        let (nav_unit, nav_scale) = units[nav_index];
        let (settlement_unit, settlement_scale) = units[settlement_index];
        let asset_scale = 10_u128.pow(precision.into());
        // For a NAV quoted in micro-dollars the unit is fixed at six decimals.
        // G11 tracks the existing alternative mapping to settlement precision.
        let canonical_nav_scale = if matches!(nav_unit, "usdc" | "micro_usd") {
            1_000_000
        } else {
            nav_scale
        };
        for (command, rounding) in [
            ("base_ceil", SettlementRounding::Ceil),
            ("base_floor", SettlementRounding::Floor),
        ] {
            let rust = vault_bridge_settlement_atoms(
                amount,
                precision,
                nav,
                nav_unit,
                settlement_unit,
                settlement_precision,
                rounding,
            );
            let compare = |scale: u128| {
                let (factor, denominator) = if scale == settlement_scale {
                    (u128::from(nav), asset_scale)
                } else {
                    (u128::from(nav) * settlement_scale, scale * asset_scale)
                };
                let numerator = u128::from(amount).checked_mul(factor);
                let rounded = match rounding {
                    SettlementRounding::Floor => numerator,
                    SettlementRounding::Ceil => {
                        numerator.and_then(|n| n.checked_add(denominator - 1))
                    }
                };
                let expected = match (&rust, rounded) {
                    (Err(("nav_settlement_overflow", reason)), None)
                        if reason.ends_with("would overflow") =>
                    {
                        RustSide::BeyondU128
                    }
                    (Err(("nav_settlement_overflow", reason)), Some(n))
                        if reason == "nav settlement amount exceeds u64"
                            && n / denominator > u128::from(u64::MAX) =>
                    {
                        RustSide::AboveU64
                    }
                    (Ok(value), Some(n)) if u128::from(*value) == n / denominator => {
                        RustSide::Line(format!("ok {value}"))
                    }
                    _ => return None,
                };
                Some((factor, denominator, expected))
            };
            let (factor, denominator, expected) = compare(canonical_nav_scale).or_else(|| {
                if canonical_nav_scale == nav_scale {
                    return None;
                }
                let legacy = compare(nav_scale)?;
                legacy_unit_results += 1;
                Some(legacy)
            }).unwrap_or_else(|| panic!("unexpected settlement result {rust:?} for {command} {amount} {nav} {nav_unit} {settlement_unit} {precision} {settlement_precision}"));
            cases.push((
                format!("{command} {amount} {factor} {denominator}"),
                expected,
            ));
        }
    };
    base_value(H430_AMOUNT, H430_NAV, 6, 6, 0, 2);
    base_value(u64::MAX, u64::MAX, 0, 6, 2, 2);
    base_value(u64::MAX, u64::MAX, 18, 18, 0, 1);
    for precision in [0, 6, 8, 18] {
        for nav in 0..4 {
            for settlement in 0..4 {
                for amount in 1..=16 {
                    base_value(amount, 101, 6, precision, nav, settlement);
                }
            }
        }
    }
    for _ in 0..2_000 {
        let precision = [0, 6, 8, 18][rng.below(4) as usize];
        let settlement_precision = [0, 6, 8, 18][rng.below(4) as usize];
        let (amount, nav) = if rng.below(16) == 0 {
            (rng.next(), rng.next())
        } else {
            (rng.below(5_000_000_000_000), rng.below(300_000_000_000))
        };
        base_value(
            amount,
            nav,
            precision,
            settlement_precision,
            rng.below(4) as usize,
            rng.below(4) as usize,
        );
    }

    println!("G11: {legacy_unit_results} settlement results require the legacy NAV alias scale");

    let mut multiplier = |base: u64, bps: u32| {
        for (command, rust) in [
            ("settlement_due", checked_mul_div_ceil(base, bps, 10_000)),
            (
                "settlement_output",
                checked_mul_div_floor(base, bps, 10_000),
            ),
        ] {
            cases.push((
                format!("{command} {base} {bps}"),
                match rust {
                    Ok(value) => RustSide::Line(format!("ok {value}")),
                    Err(("pftl_uniswap_pricing_overflow", _)) => RustSide::AboveU64,
                    Err(other) => panic!("unexpected multiplier error: {other:?}"),
                },
            ));
        }
    };
    multiplier(H430_CEIL, PFTL_UNISWAP_A666_ISSUE_MULTIPLIER_BPS);
    multiplier(H430_FLOOR, PFTL_UNISWAP_A666_REDEEM_MULTIPLIER_BPS);
    multiplier(u64::MAX, 10_001);
    multiplier(u64::MAX, 10_000);
    for _ in 0..2_000 {
        let base = if rng.below(8) == 0 {
            rng.next()
        } else {
            rng.below(10_000_000_000_000)
        };
        multiplier(base, 9_500 + rng.below(1_001) as u32);
    }

    let package = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/lean/navcoin-vault"
    );
    let mut child = Command::new(std::env::var("LAKE").unwrap_or_else(|_| "lake".to_string()))
        .args(["exe", "navcoin_vault_check", "--differential"])
        .current_dir(package)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start `lake exe navcoin_vault_check --differential` (is `lake` on PATH?)");
    let input: String = cases.iter().map(|(line, _)| format!("{line}\n")).collect();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(
        output.status.success(),
        "lean executable failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lean: Vec<&str> = stdout.lines().collect();
    assert_eq!(lean.len(), cases.len(), "one result line per case");

    let (mut exact, mut beyond_u128, mut above_u64) = (0, 0, 0);
    for ((input, rust), lean) in cases.iter().zip(lean) {
        match rust {
            RustSide::Line(expected) => {
                assert_eq!(lean, expected, "case `{input}`");
                exact += 1;
            }
            RustSide::BeyondU128 => {
                assert!(lean.starts_with("ok "), "case `{input}`: lean `{lean}`");
                beyond_u128 += 1;
            }
            RustSide::AboveU64 => {
                let value: u128 = lean
                    .strip_prefix("ok ")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_else(|| panic!("case `{input}`: lean `{lean}`"));
                assert!(
                    value > u128::from(u64::MAX),
                    "case `{input}`: lean `{lean}`"
                );
                above_u64 += 1;
            }
        }
    }
    println!(
        "rust/lean differential: {} cases; {exact} equal results; {beyond_u128} where Rust \
         refuses a u128 overflow and the unbounded model returns a value; {above_u64} where \
         Rust refuses a result above u64 and the model's value is above u64::MAX",
        cases.len()
    );
    assert!(exact > 13_000 && beyond_u128 > 0 && above_u64 > 0);
}
