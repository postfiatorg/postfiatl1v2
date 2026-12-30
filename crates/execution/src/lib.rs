#![allow(
    clippy::manual_checked_ops,
    clippy::manual_div_ceil,
    clippy::redundant_field_names,
    clippy::unnecessary_map_or
)]

#[cfg(feature = "new-devnet-accounts")]
pub mod key_registry;
#[cfg(feature = "new-devnet-accounts")]
pub mod root_accounts;

mod deposit_authority;
mod input_commitment;
mod transparent_input;
mod verification;
pub use input_commitment::fastpay_input_commitment;
pub use transparent_input::TransparentInput;
pub use verification::with_transaction_verification;
pub mod fee_schedule_v1;
pub mod pq_proof_quota;
pub mod shielded_funding;

pub use postfiat_types::pftl_uniswap_route_state_hash;

#[cfg(all(test, feature = "engine-fixture-audit"))]
mod engine_fixture_audit;

// Exercise the real dispatch paths, including fully qualified calls from nested fixtures.
macro_rules! audit_ledger_fixture {
    ($ledger:ident, $kind:expr, $call:expr) => {
        #[cfg(all(test, feature = "engine-fixture-audit"))]
        if let Some(result) = crate::engine_fixture_audit::compare($ledger, $kind, |$ledger| $call)
        {
            return result;
        }
    };
}

include!("entrypoints.rs");
include!("recipient_format.rs");
include!("fees_offer_planning.rs");
include!("rejected_fee_claim.rs");
pub mod market_policy {
    include!("market_policy.rs");
}
include!("nav_sp1_verifier.rs");
mod nav_overlay;
pub use nav_overlay::{
    checkpoint_nav_cutoff, checkpoint_nav_cutoff_with_governance, checkpoint_nav_parent_into,
    install_nav_parent, nav_subscription_reserve_overlay_v2, project_nav_parent,
    project_nav_parent_with_governance,
};
include!("yolo_collection_verifier.rs");
include!("yolo_target_verifier.rs");
pub mod vault_bridge_policy {
    include!("vault_bridge_policy.rs");
}
include!("nft_escrow_asset_state.rs");
include!("tx_hashing.rs");
include!("owned_transfer.rs");
include!("owned_transfer_recovery.rs");
pub mod base_finality;
pub mod ethereum_beacon;
mod external_lane_release;
pub use external_lane_release::dry_run_external_lane_export;
pub mod fastlane_primary;
pub mod fastswap;
pub mod fastswap_asset_control;
pub mod fastswap_bridge;
pub mod fastswap_checkpoint;
pub mod fastswap_control;
pub mod fastswap_decision;
mod pftl_uniswap_ethereum_verification;
pub use pftl_uniswap_ethereum_verification::{
    resolve_ethereum_authority, verify_beacon_navcoin_event, weighted_bridge_authority,
    EthereumAuthority, ExpectedNavcoinEvent,
};
mod solana_bridge;
pub use solana_bridge::verify_solana_anchor;

#[cfg(test)]
mod tests {
    include!("tests.rs");
}

#[cfg(test)]
mod lock_minimum_binding_tests;

#[cfg(test)]
mod train_a_regression_tests;

include!("pftl_source_settlement.rs");

#[cfg(all(test, feature = "new-devnet-accounts"))]
#[path = "../tests/lean/account_trace.rs"]
mod account_conformance;

#[cfg(test)]
mod native_pilot_tests;
