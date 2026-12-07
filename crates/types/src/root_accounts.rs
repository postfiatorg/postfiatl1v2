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

pub fn everyday_key_fingerprint(key: &[u8]) -> String {
    postfiat_crypto_provider::hash_hex("postfiat.account.everyday.identifier.v1", key)
}

/// Immutable binding used to replay effects a committee already certified.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyAppointment {
    pub owner: String,
    pub epoch: u64,
}

pub const ROOT_VERIFY_FEE: u64 = 128;
pub const MAX_PENDING_ROOT_CONTROLS: usize = 64;
pub const MAX_ROOT_CONTROLS_PER_BATCH: usize = 4;

pub const CONSENT_CONTEXT: &[u8] = b"postfiat.account.appointment.consent.v1";
pub const MAX_ROOT_RPC_BYTES: usize = 80 * 1024;

/// The position in the account's append-only sequence is epoch minus one.
/// A close only writes the exclusive end of the preceding open interval.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EverydayEpoch {
    pub epoch: u64,
    pub everyday_scheme: String,
    pub public_key_hex: String,
    pub guard: bool,
    pub active_from_height: u64,
    pub superseded_at_height: Option<u64>,
}

impl EverydayEpoch {
    pub fn contains(&self, height: u64) -> bool {
        height >= self.active_from_height
            && self.superseded_at_height.is_none_or(|end| height < end)
    }
}
