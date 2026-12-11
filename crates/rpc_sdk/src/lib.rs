#![allow(clippy::manual_is_multiple_of, clippy::needless_borrow)]

#[cfg(feature = "new-devnet-accounts")]
pub mod root_accounts;

include!("protocol_requests.rs");
include!("response_validation.rs");

mod wallet_sdk;
pub use wallet_sdk::*;
mod atomic_swap_wallet;
pub use atomic_swap_wallet::*;
#[cfg(feature = "new-devnet-accounts")]
mod fastpay_filing;
#[cfg(feature = "new-devnet-accounts")]
pub use fastpay_filing::{
    build_fastpay_recovery_confirmation_in_form, build_fastpay_recovery_filing,
    build_fastpay_recovery_filing_in_form,
};
mod fastswap_wallet;
pub use fastswap_wallet::*;
mod fastswap_session;
pub use fastswap_session::*;
mod fastswap_client;
pub use fastswap_client::*;
mod fastswap_tcp;
pub use fastswap_tcp::*;
mod fastswap_signing;
pub use fastswap_signing::*;
mod fastswap_wire;
pub use fastswap_wire::*;
#[cfg(test)]
use wallet_sdk::{owned_transfer_signing_bytes, owned_unwrap_signing_bytes};

#[cfg(test)]
mod tests {
    include!("protocol_request_tests.rs");
    include!("response_validation_tests.rs");
    include!("vault_bridge_status_tests.rs");
    include!("market_ops_status_tests.rs");
    include!("owned_objects_tests.rs");
    include!("owned_recovery_status_tests.rs");
    include!("owned_recovery_capabilities_tests.rs");
    include!("owned_certificate_tests.rs");
    include!("atomic_swap_wallet_tests.rs");
    include!("navcoin_bridge_routes_contract_tests.rs");
}
