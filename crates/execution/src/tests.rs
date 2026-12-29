#[path = "../../../benchmarks/fee-sizing/measure.rs"]
pub(crate) mod fee_measure;
mod empirical_fee_tests;
include!("account_profile_tests.rs");
include!("core_asset_execution_tests.rs");
include!("fx_fix_execution_tests.rs");
include!("market_nav_execution_tests.rs");
include!("bridge_governance_execution_tests.rs");
#[path = "vault_bridge_proof_lock_tests.rs"]
pub(crate) mod vault_bridge_proof_lock;
#[path = "escrow_security_tests.rs"]
mod escrow_security_tests;
include!("fee_replay_execution_tests.rs");
include!("atomic_swap_hashing_tests.rs");
include!("atomic_swap_execution_tests.rs");

include!("yolo_target_execution_tests.rs");
include!("swap_settlement_execution_tests.rs");
include!("pftl_uniswap_bridge_policy_update_tests.rs");
include!("signer_committee_rotation_dry_run_tests.rs");
include!("recipient_format_execution_tests.rs");
include!("rejected_fee_claim_execution_tests.rs");

#[cfg(feature = "engine-fixture-audit")]
#[test]
fn reserve_overlay_survives_engine_reload_with_shared_backing() {
    let (mut ledger, asset) = nav_reserve_fixture();
    let bucket = &mut ledger.vault_bridge_bucket_states[0];
    bucket.gross_receipt_atoms = 100_000_000;
    bucket.counted_value_atoms = 100_000_000;
    bucket.outstanding_vault_bridge_atoms = 100_000_000;
    let route = &mut ledger.pftl_uniswap_routes[0];
    route.route_id = "pftl-route-z".into();
    route.settlement_reserve_atoms = 80_000_000;
    let mut second = route.clone();
    second.route_id = "pftl-route-a".into();
    ledger.pftl_uniswap_routes.push(second);
    ledger.validate_asset_state("postfiat-local").unwrap();
    ledger.validate_nav_state("postfiat-local").unwrap();
    let restored = crate::engine_fixture_audit::reloaded_parent(&ledger);
    let overlay = |l: &LedgerState| {
        nav_subscription_reserve_overlay_for_asset(l, &asset)
            .unwrap()
            .unwrap()
    };
    assert_eq!(overlay(&ledger).source_root, overlay(&restored).source_root);
    assert_eq!(overlay(&restored).value_nav_units, 10_000_000_000);
}
include!("orchard_deposit_binding_execution_tests.rs");
