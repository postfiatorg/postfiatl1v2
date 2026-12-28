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
    /// When absent the address-forming key is also the signing key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotated_root: Option<String>,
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

pub const PROTECTED_EDIT_SLOT_UNITS: u64 = 4 * ROOT_VERIFY_FEE;
pub const PROTECTED_EDIT_RESERVE_UNITS: u64 = 2 * PROTECTED_EDIT_SLOT_UNITS;
pub const RECOVERY_BLOCK_SUBCAP_ML: u64 = 1_536;
pub const MAX_REJECTED_RECOVERY_FILINGS_PER_BLOCK: usize = 2;
const WORK_OVERFLOW: &str = "verification_units_overflow";

pub fn validator_sig_units(scheme: SignatureScheme) -> u64 {
    match scheme {
        SignatureScheme::MlDsa65 | SignatureScheme::MlDsa87 => 1,
        SignatureScheme::SlhDsaSha2_256s | SignatureScheme::SlhDsaShake256s => ROOT_VERIFY_FEE,
    }
}

pub fn wire_validator_sig_units(signature_hex_len: usize, active_scheme: SignatureScheme) -> u64 {
    validator_sig_units(active_scheme).max(
        if signature_hex_len >= 2 * postfiat_crypto_provider::SLH_DSA_256S_SIGNATURE_BYTES {
            ROOT_VERIFY_FEE
        } else {
            1
        },
    )
}

pub fn direct_owner_work(hex_len: usize) -> u64 {
    if hex_len < 2 * ROOT.signature_len() {
        1
    } else if hex_len < 2 * (ROOT.signature_len() + EVERYDAY.signature_len()) {
        ROOT_VERIFY_FEE
    } else if hex_len < 4 * ROOT.signature_len() {
        ROOT_VERIFY_FEE + 1
    } else {
        2 * ROOT_VERIFY_FEE
    }
}

pub fn fastpay_votes_units(
    sig_hex_lens: impl IntoIterator<Item = usize>,
    scheme: SignatureScheme,
) -> Result<u64> {
    sig_hex_lens.into_iter().try_fold(0u64, |sum, len| {
        sum.checked_add(wire_validator_sig_units(len, scheme))
            .ok_or(WORK_OVERFLOW)
    })
}

pub fn fastpay_certificate_owner_units(cert: &crate::FastPayCertificateV1) -> u64 {
    direct_owner_work(match cert {
        crate::FastPayCertificateV1::Transfer(c) => c.owner_signature_hex.len(),
        crate::FastPayCertificateV1::Unwrap(c) => c.owner_signature_hex.len(),
    })
}

pub fn fastpay_decision_owner_units(req: &crate::FastPayRecoveryDecisionRequestV1) -> u64 {
    direct_owner_work(match &req.signed_order {
        crate::FastPaySignedOrderV1::Transfer(o) => o.owner_signature_hex.len(),
        crate::FastPaySignedOrderV1::Unwrap(o) => o.owner_signature_hex.len(),
    })
}

pub fn fastpay_direct_effect_units(
    cert: &crate::FastPayCertificateV1,
    scheme: SignatureScheme,
) -> Result<u64> {
    let votes = match cert {
        crate::FastPayCertificateV1::Transfer(c) => {
            fastpay_votes_units(c.votes.iter().map(|v| v.signature_hex.len()), scheme)?
        }
        crate::FastPayCertificateV1::Unwrap(c) => {
            fastpay_votes_units(c.votes.iter().map(|v| v.signature_hex.len()), scheme)?
        }
    };
    fastpay_certificate_owner_units(cert)
        .checked_add(votes)
        .ok_or(WORK_OVERFLOW)
}

pub fn fastpay_reveal_units(
    cert: &crate::FastPayCertificateV1,
    scheme: SignatureScheme,
) -> Result<u64> {
    fastpay_direct_effect_units(cert, scheme)
}

pub fn fastpay_stateless_decision_units(
    req: &crate::FastPayRecoveryDecisionRequestV1,
    rules: crate::FastPayProfileRules,
    root_profile: bool,
    active_scheme: SignatureScheme,
) -> Result<u64> {
    if req.signed_order.recovery().owner_key_epoch.is_some() != root_profile {
        return Err("fastpay_owner_profile_mismatch");
    }
    let n = rules.voter_limit(root_profile);
    let m = req.cancel_attestations.len();
    if m > n {
        return Err("too_many_fastpay_attestations");
    }
    let att = fastpay_votes_units(
        req.cancel_attestations
            .iter()
            .map(|a| a.signature_hex.len()),
        active_scheme,
    )?;
    let roster = u64::try_from(m.max(n))
        .map_err(|_| WORK_OVERFLOW)?
        .checked_mul(validator_sig_units(active_scheme))
        .ok_or(WORK_OVERFLOW)?;
    fastpay_decision_owner_units(req)
        .checked_mul(2)
        .and_then(|work| work.checked_add(roster.max(att)))
        .ok_or(WORK_OVERFLOW)
}

pub fn fastpay_recovery_block_cap(limit: u64, active_scheme: SignatureScheme) -> Result<u64> {
    let regular = limit
        .checked_sub(PROTECTED_EDIT_RESERVE_UNITS)
        .ok_or("verification_limit_below_reserve")?;
    Ok(if validator_sig_units(active_scheme) == 1 {
        (regular / 2).min(RECOVERY_BLOCK_SUBCAP_ML)
    } else {
        regular
    })
}

pub fn fastpay_max_rejected_recovery_units(
    limit: u64,
    voter_cap: usize,
    active_scheme: SignatureScheme,
) -> Result<u64> {
    let k = fastpay_recovery_block_cap(limit, active_scheme)?;
    if validator_sig_units(active_scheme) != 1 {
        return Ok(k);
    }
    let bound = u64::try_from(voter_cap)
        .map_err(|_| WORK_OVERFLOW)?
        .checked_add(2)
        .and_then(|v| v.checked_mul(2))
        .ok_or(WORK_OVERFLOW)?;
    Ok(k.min(bound))
}

pub fn fastpay_stateless_filing_units(
    tx: &crate::FastLanePrimaryTransactionV1,
    root_profile: bool,
    rules: crate::FastPayProfileRules,
    active_scheme: SignatureScheme,
) -> Result<Option<u64>> {
    use crate::FastLanePrimaryOperationV1::*;
    tx.check_fastpay_filing_form(root_profile, rules)?;
    let expanded = tx.expanded().map_err(|_| "invalid_compact_filing")?;
    match &expanded.operation {
        FastPayRecoveryReveal { certificate } => {
            if certificate.recovery().owner_key_epoch.is_some() != root_profile
                || certificate.vote_count() > rules.voter_limit(root_profile)
                || certificate.inputs().len() > rules.input_limit(root_profile)
            {
                return Err("fastpay_certificate_profile_mismatch");
            }
            fastpay_reveal_units(certificate, active_scheme).map(Some)
        }
        FastPayRecoveryDecision { request } => {
            fastpay_stateless_decision_units(request, rules, root_profile, active_scheme).map(Some)
        }
        FastPayCompactRecoveryReveal { .. } | FastPayCompactRecoveryDecision { .. } => {
            Err("compact_filing_did_not_expand")
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod spending_tests {
    use super::*;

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

    #[test]
    fn fastpay_pricing_weights_and_edges() {
        use SignatureScheme::*;
        for (scheme, units) in [
            (MlDsa65, 1),
            (MlDsa87, 1),
            (SlhDsaSha2_256s, 128),
            (SlhDsaShake256s, 128),
        ] {
            assert_eq!(validator_sig_units(scheme), units);
            for len in [0, 6618, 9254, 59583] {
                assert_eq!(wire_validator_sig_units(len, scheme), units);
            }
            for len in [59584, 59585, usize::MAX] {
                assert_eq!(wire_validator_sig_units(len, scheme), 128);
            }
        }
        for (len, units) in [
            (0, 1),
            (59583, 1),
            (59584, 128),
            (68837, 128),
            (68838, 129),
            (119167, 129),
            (119168, 256),
            (usize::MAX, 256),
        ] {
            assert_eq!(direct_owner_work(len), units);
        }
        assert_eq!(
            crate::FastPayRecoveryCommitteeV1::expected_quorum(25),
            Some(17)
        );
        let cap = fastpay_recovery_block_cap(4096, MlDsa87).unwrap();
        assert_eq!(cap, 1536);
        assert_eq!((cap / 26, cap / 18, cap / 27), (59, 85, 56));
    }
}

pub const ROTATION_CONTEXT: &[u8] = b"postfiat.account.root.rotation.v1";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootRotation {
    pub next_root_hex: String,
    pub acceptance_base64: String,
}

impl crate::RootAuthority {
    pub fn active_root(&self) -> &str {
        self.epochs
            .last()
            .and_then(|row| row.rotated_root.as_deref())
            .unwrap_or(&self.root_public_key_hex)
    }
}

impl RootRotation {
    pub fn acceptance(&self) -> Result<Vec<u8>> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        STANDARD
            .decode(&self.acceptance_base64)
            .map_err(|_| "invalid rotation proof encoding")
    }
}
