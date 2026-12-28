#![allow(clippy::large_enum_variant, clippy::too_many_arguments)]

mod nav_provenance;
pub use nav_provenance::*;
mod dex_grid;
pub use dex_grid::{DexGrid, DEX_GRID_PREFIX};
mod offer_book;
pub use offer_book::OfferRows;
mod nav_overlay;
pub use nav_overlay::*;
mod refund_receipts;
pub use refund_receipts::PftlReceiptHistory;
mod certificate_votes;
pub use certificate_votes::*;
pub mod compact_vote;
pub mod fastpay_compact_filing;
pub mod pq_address;
pub mod pq_payment;
pub mod pq_proof_quota;
pub mod root_accounts;
pub mod validator_profile;

include!("core_chain.rs");
include!("block_clock_types.rs");
include!("external_lane_types.rs");
include!("ledger_assets.rs");
include!("bridge_quorum_types.rs");
include!("fastswap_types.rs");
include!("ethereum_bridge_types.rs");
include!("consensus_v2_types.rs");
include!("shielded_bridge_governance.rs");
include!("transactions_mempool_receipts.rs");
include!("pfusdc_tier4_types.rs");
include!("external_lane_egress_types.rs");
include!("external_lane_export_proof_types.rs");
include!("solana_bridge.rs");
pub mod solana_exit;
include!("pfusdc_bonded_ingress_types.rs");
include!("nav_reserve_public_values.rs");
include!("yolo_collection_public_values.rs");
include!("yolo_target_public_values.rs");
include!("yolo_target_receipt.rs");
include!("genesis_registry.rs");
include!("private_actions_v1.rs");

#[cfg(test)]
mod tests {
    include!("tests.rs");
}

#[cfg(feature = "keyed-ledger")]
pub mod keyed_ledger;
#[cfg(feature = "keyed-ledger")]
pub use keyed_ledger::{LedgerMap, LedgerOption, LedgerVec};
#[cfg(not(feature = "keyed-ledger"))]
pub type LedgerVec<T> = Vec<T>;
#[cfg(not(feature = "keyed-ledger"))]
pub type LedgerMap<T> = std::collections::BTreeMap<String, T>;
#[cfg(not(feature = "keyed-ledger"))]
pub type LedgerOption<T> = Option<T>;

/// Move an existing vector into the active ledger representation.
#[cfg(feature = "keyed-ledger")]
pub fn ledger_vec<T: Clone>(rows: Vec<T>) -> LedgerVec<T> {
    rows.into()
}

#[cfg(not(feature = "keyed-ledger"))]
pub fn ledger_vec<T>(rows: Vec<T>) -> LedgerVec<T> {
    rows
}

/// Move an optional record into the active ledger representation.
pub fn ledger_option<T>(row: Option<T>) -> LedgerOption<T> {
    #[cfg(feature = "keyed-ledger")]
    {
        row.into()
    }
    #[cfg(not(feature = "keyed-ledger"))]
    {
        row
    }
}
