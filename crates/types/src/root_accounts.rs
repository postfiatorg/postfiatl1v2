//! Root authority for the opt-in account profile.
mod address;
pub mod deposit;
mod governance;
pub mod object_key;
pub use address::*;
pub use governance::*;
use postfiat_crypto_provider::signature::SignatureScheme;

pub const ROOT: SignatureScheme = SignatureScheme::SlhDsaSha2_256s;
pub const EVERYDAY: SignatureScheme = SignatureScheme::MlDsa87;
pub const SUCCESSOR: SignatureScheme = SignatureScheme::SlhDsaShake256s;

pub fn everyday_scheme(id: &str) -> Option<SignatureScheme> {
    [EVERYDAY, SUCCESSOR]
        .into_iter()
        .find(|scheme| scheme.algorithm_id() == id && scheme.is_built())
}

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
pub fn everyday_scheme_for_key_width(bytes: usize) -> Option<SignatureScheme> {
    [EVERYDAY, SUCCESSOR]
        .into_iter()
        .find(|scheme| cfg!(feature = "new-devnet-accounts") && scheme.public_key_len() == bytes)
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
pub const DEFAULT_VERIFICATION_UNITS: u32 = 4096;
pub const MAX_PENDING_ROOT_CONTROLS: usize = 64;
pub const MAX_ROOT_CONTROLS_PER_BATCH: usize = 4;

pub const CONSENT_CONTEXT: &[u8] = b"postfiat.account.appointment.consent.v1";
pub const MAX_ROOT_RPC_BYTES: usize = 128 * 1024;

pub fn everyday_work(algorithm: &str) -> u64 {
    if algorithm == SUCCESSOR.algorithm_id() {
        ROOT_VERIFY_FEE
    } else {
        1
    }
}

pub fn approval_work(signature_hex: Option<&str>) -> u64 {
    signature_hex.map_or(0, |s| {
        if s.len() == 2 * SUCCESSOR.signature_len() {
            ROOT_VERIFY_FEE
        } else {
            1
        }
    })
}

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

/// Gross native debits authorized by the everyday key during one block window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpendingMeter {
    pub limit: Option<u64>,
    pub window: u64,
    pub used: u128,
}

impl SpendingMeter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn after_debit(&self, height: u64, width: u64, debit: u128) -> Result<Self> {
        let window = height
            .checked_sub(1)
            .and_then(|h| h.checked_div(width))
            .ok_or("bad_guard_height")?;
        if window < self.window {
            return Err("bad_guard_height");
        }
        let prior = if self.window == window { self.used } else { 0 };
        let used = prior.checked_add(debit).ok_or("guard_meter_overflow")?;
        if self.limit.is_some_and(|limit| used > u128::from(limit)) && debit != 0 {
            return Err("guard_limit_exceeded");
        }
        Ok(Self {
            window,
            used,
            ..*self
        })
    }
}

#[cfg(test)]
mod spending_tests {
    use super::SpendingMeter;

    #[test]
    fn gross_native_budget_spans_edits_and_resets_at_the_first_block_of_a_window() {
        let mut meter = SpendingMeter::default().after_debit(1, 10, 60).unwrap();
        meter.limit = Some(100);
        assert_eq!(meter.after_debit(10, 10, 40).unwrap().used, 100);
        assert_eq!(meter.after_debit(10, 10, 41), Err("guard_limit_exceeded"));
        let renewed = meter.after_debit(11, 10, 100).unwrap();
        assert_eq!((renewed.window, renewed.used), (1, 100));
        assert_eq!(renewed.after_debit(10, 10, 1), Err("bad_guard_height"));
    }

    #[test]
    fn zero_limit_allows_credits_and_arithmetic_is_checked() {
        let meter = SpendingMeter {
            limit: Some(0),
            window: 0,
            used: u128::MAX,
        };
        assert_eq!(meter.after_debit(1, 1, 0), Ok(meter));
        assert_eq!(meter.after_debit(1, 1, 1), Err("guard_meter_overflow"));
        assert_eq!(meter.after_debit(2, 1, 1), Err("guard_limit_exceeded"));
        assert_eq!(meter.after_debit(0, 1, 1), Err("bad_guard_height"));
        assert_eq!(meter.after_debit(1, 0, 1), Err("bad_guard_height"));
    }
}
