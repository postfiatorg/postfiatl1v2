#[cfg(feature = "engine-fixture-audit")]
include!("engine_fixture_audit.rs");
include!("core_asset_execution_tests.rs");
include!("fx_fix_execution_tests.rs");
include!("market_nav_execution_tests.rs");
include!("bridge_governance_execution_tests.rs");
include!("fee_replay_execution_tests.rs");
include!("atomic_swap_hashing_tests.rs");
include!("atomic_swap_execution_tests.rs");

include!("yolo_target_execution_tests.rs");
include!("swap_settlement_execution_tests.rs");
include!("pftl_uniswap_bridge_policy_update_tests.rs");
include!("signer_committee_rotation_dry_run_tests.rs");
include!("recipient_format_execution_tests.rs");
include!("rejected_fee_claim_execution_tests.rs");
