//! Root authority for the opt-in account profile.
mod address;
pub use address::*;
use postfiat_crypto_provider::signature::SignatureScheme;

pub const ROOT: SignatureScheme = SignatureScheme::SlhDsaSha2_256s;
pub const EVERYDAY: SignatureScheme = SignatureScheme::MlDsa87;
pub type Result<T> = std::result::Result<T, &'static str>;

/// The epoch is signed in the FIPS context. Existing transaction preimages stay unchanged.
pub fn everyday_context(epoch: u64) -> Vec<u8> {
    let mut context = b"postfiat.account.everyday.v1/".to_vec();
    context.extend(epoch.to_be_bytes());
    context
}

/// Source-account authorization for existing domain-separated lane operations.
pub fn everyday_lane_context(domain: &[u8], epoch: u64) -> Vec<u8> {
    let mut context = everyday_context(epoch);
    context.extend_from_slice(domain);
    context
}

/// Recognize the additional owner-key width on length-delimited object wires.
pub fn is_everyday_public_key_len(bytes: usize) -> bool {
    cfg!(feature = "new-devnet-accounts") && bytes == EVERYDAY.public_key_len()
}
