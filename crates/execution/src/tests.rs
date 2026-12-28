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

include!("swap_settlement_execution_tests.rs");
include!("pftl_uniswap_bridge_policy_update_tests.rs");
include!("recipient_format_execution_tests.rs");
include!("rejected_fee_claim_execution_tests.rs");

include!("orchard_deposit_binding_execution_tests.rs");
