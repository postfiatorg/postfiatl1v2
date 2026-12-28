//! Shared formation and voting rules. Only the caller knows the signed statement.
use postfiat_crypto_provider::{signature, SignatureScheme};
pub use postfiat_types::{
    BridgeAttestationCommittee, BridgeChainDomain, BridgeCodecError, BridgeCommitteeRoot,
    BridgeMember, BridgeOpaqueHash48, BridgeQuorumPolicy, BRIDGE_ARC_ED25519,
    BRIDGE_MAX_STRING_BYTES, BRIDGE_MAX_VALIDATORS, BRIDGE_ML_DSA_65, BRIDGE_ML_DSA_87,
};
use sha3::{Digest, Keccak256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeQuorumError {
    InvalidPolicy,
    InvalidRoster,
    ConcentrationExceeded,
    RootMismatch,
    DuplicateSigner,
    UnknownSigner,
    InvalidSignature,
    PowerOverflow,
    BelowQuorum,
}

use BridgeQuorumError::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeQuorumReport {
    pub verified_signers: u16,
    pub signed_power: u128,
    pub total_power: u128,
}

fn product(power: u128, factor: u64) -> Result<u128, BridgeQuorumError> {
    power.checked_mul(factor.into()).ok_or(PowerOverflow)
}

fn reduced(mut a: u64, mut b: u64) -> bool {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a == 1
}

pub(crate) fn ethereum_scheme(tag: u8) -> Result<SignatureScheme, BridgeQuorumError> {
    match tag {
        BRIDGE_ML_DSA_65 => Ok(SignatureScheme::MlDsa65),
        BRIDGE_ML_DSA_87 => Ok(SignatureScheme::MlDsa87),
        _ => Err(InvalidRoster),
    }
}

fn valid_arc_key(member: &BridgeMember<'_>) -> bool {
    let Ok(bytes) = <&[u8; 32]>::try_from(member.public_key) else {
        return false;
    };
    member.member_id == &Keccak256::digest(bytes)[..20]
        && ed25519_dalek::VerifyingKey::from_bytes(bytes).is_ok_and(|key| !key.is_weak())
}

/// Returns the checked total power. Do not apply V2 key restrictions to V1 projections.
pub fn validate_bridge_committee(
    c: &BridgeAttestationCommittee<'_>,
) -> Result<u128, BridgeQuorumError> {
    let n = c.members.len();
    let arc = c.signature_scheme_tag == BRIDGE_ARC_ED25519;
    if !matches!(c.schema_version, 1 | 2)
        || (arc && (c.schema_version != 2 || !(1..=256).contains(&n)))
        || (!arc && !(4..=BRIDGE_MAX_VALIDATORS).contains(&n))
        || !c
            .members
            .windows(2)
            .all(|pair| pair[0].member_id < pair[1].member_id)
    {
        return Err(InvalidRoster);
    }
    if (c.schema_version == 1 && c.quorum_policy != BridgeQuorumPolicy::EqualWeight)
        || (arc && c.quorum_policy != BridgeQuorumPolicy::arc(n))
    {
        return Err(InvalidPolicy);
    }
    let mut keys = BTreeSet::new();
    let mut total = 0u128;
    for m in &c.members {
        if m.voting_power == 0 || (c.schema_version == 2 && !keys.insert(m.public_key)) {
            return Err(InvalidRoster);
        }
        if arc {
            if !valid_arc_key(m) {
                return Err(InvalidRoster);
            }
        } else {
            let scheme = ethereum_scheme(c.signature_scheme_tag)?;
            if std::str::from_utf8(m.member_id).is_err()
                || (c.schema_version == 2
                    && (!(1..=BRIDGE_MAX_STRING_BYTES).contains(&m.member_id.len())
                        || signature::validate_public_key(scheme, m.public_key).is_err()))
                || (c.schema_version == 1
                    && scheme == SignatureScheme::MlDsa87
                    && (!scheme.is_built() || m.public_key.len() != scheme.public_key_len()))
            {
                return Err(InvalidRoster);
            }
        }
        total = total
            .checked_add(m.voting_power.into())
            .ok_or(PowerOverflow)?;
    }
    match c.quorum_policy {
        BridgeQuorumPolicy::EqualWeight => {
            if c.members.iter().any(|m| m.voting_power != 1) {
                return Err(InvalidRoster);
            }
        }
        BridgeQuorumPolicy::WeightedSupermajority {
            numerator,
            denominator,
            min_signers,
            max_single_signer_bps,
        } => {
            if numerator >= denominator
                || product(numerator.into(), 2)? < denominator.into()
                || !reduced(numerator, denominator)
                || min_signers == 0
                || (n >= 4
                    && (usize::from(min_signers) >= n
                        || !(1..=3333).contains(&max_single_signer_bps)))
            {
                return Err(InvalidPolicy);
            }
            if n >= 4 {
                let cap = product(total, max_single_signer_bps.into())?;
                let threshold = product(total, numerator)?;
                for m in &c.members {
                    let power = u128::from(m.voting_power);
                    if product(power, 10000)? > cap
                        || product(total.checked_sub(power).ok_or(PowerOverflow)?, denominator)?
                            <= threshold
                    {
                        return Err(ConcentrationExceeded);
                    }
                }
            }
        }
    }
    if c.computed_root().map_err(|_| InvalidRoster)? != c.committee_root {
        return Err(RootMismatch);
    }
    Ok(total)
}

pub fn verify_bridge_checkpoint_certificate<'v, V>(
    c: &BridgeAttestationCommittee<'_>,
    expected_root: BridgeCommitteeRoot,
    votes: &'v [V],
    mut signer_id: impl FnMut(&'v V) -> &'v [u8],
    mut verify: impl FnMut(&V, &[u8]) -> bool,
) -> Result<BridgeQuorumReport, BridgeQuorumError> {
    let total_power = validate_bridge_committee(c)?;
    if expected_root != c.committee_root {
        return Err(RootMismatch);
    }
    let max = if c.signature_scheme_tag == BRIDGE_ARC_ED25519 {
        256
    } else {
        BRIDGE_MAX_VALIDATORS
    };
    if votes.is_empty() || votes.len() > max {
        return Err(InvalidRoster);
    }
    let (numerator, denominator, min) = match c.quorum_policy {
        BridgeQuorumPolicy::EqualWeight => (2, 3, 2 * c.members.len() / 3 + 1),
        BridgeQuorumPolicy::WeightedSupermajority {
            numerator,
            denominator,
            min_signers,
            ..
        } => (numerator, denominator, usize::from(min_signers)),
    };
    if c.schema_version == 1 && votes.len() < min {
        return Err(BelowQuorum);
    }
    let mut seen = BTreeSet::new();
    let mut signed_power = 0u128;
    for vote in votes {
        let id = signer_id(vote);
        if !seen.insert(id) {
            return Err(DuplicateSigner);
        }
        let index = c
            .members
            .binary_search_by(|m| m.member_id.cmp(id))
            .map_err(|_| UnknownSigner)?;
        let member = &c.members[index];
        if !verify(vote, member.public_key) {
            return Err(InvalidSignature);
        }
        signed_power = signed_power
            .checked_add(member.voting_power.into())
            .ok_or(PowerOverflow)?;
    }
    if signed_power == 0
        || signed_power > total_power
        || seen.len() < min
        || product(signed_power, denominator)? <= product(total_power, numerator)?
    {
        return Err(BelowQuorum);
    }
    Ok(BridgeQuorumReport {
        verified_signers: u16::try_from(seen.len()).map_err(|_| PowerOverflow)?,
        signed_power,
        total_power,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::ml_dsa_65_keygen_from_seed;
    use std::sync::OnceLock;

    fn committee(
        powers: &[u64],
        policy: BridgeQuorumPolicy,
    ) -> BridgeAttestationCommittee<'static> {
        static KEYS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
        let keys = KEYS.get_or_init(|| {
            (1..=5)
                .map(|i| ml_dsa_65_keygen_from_seed(&[i; 32]).public_key)
                .collect()
        });
        let members = powers
            .iter()
            .enumerate()
            .map(|(i, w)| BridgeMember {
                member_id: &b"abcde"[i..i + 1],
                public_key: &keys[i],
                voting_power: *w,
            })
            .collect();
        BridgeAttestationCommittee::new_v2(BRIDGE_ML_DSA_65, policy, members).unwrap()
    }

    fn verify(c: &BridgeAttestationCommittee<'_>, ids: &[u8]) -> Result<u128, BridgeQuorumError> {
        verify_bridge_checkpoint_certificate(
            c,
            c.committee_root,
            ids,
            std::slice::from_ref,
            |_, _| true,
        )
        .map(|r| r.signed_power)
    }

    fn policy(numerator: u64, denominator: u64, min_signers: u16) -> BridgeQuorumPolicy {
        BridgeQuorumPolicy::WeightedSupermajority {
            numerator,
            denominator,
            min_signers,
            max_single_signer_bps: 3333,
        }
    }

    #[test]
    fn q02_formation_rejects_noncanonical_rosters_and_unbound_roots() {
        let mut c = committee(&[1; 5], BridgeQuorumPolicy::ETHEREUM);
        c.members.swap(1, 2);
        assert_eq!(validate_bridge_committee(&c), Err(InvalidRoster));
        c.members.swap(1, 2);
        c.members[0].voting_power = 2;
        assert_eq!(validate_bridge_committee(&c), Err(ConcentrationExceeded));
        c.members[1].voting_power = 2;
        assert_eq!(validate_bridge_committee(&c), Err(RootMismatch));
        c.members[1].public_key = c.members[0].public_key;
        assert_eq!(validate_bridge_committee(&c), Err(InvalidRoster));
    }

    #[test]
    fn q03_strict_supermajority_and_no_count_veto() {
        let c = committee(&[3, 3, 2, 2, 2], BridgeQuorumPolicy::ETHEREUM);
        assert_eq!(verify(&c, b"abc"), Err(BelowQuorum));
        assert_eq!(verify(&c, b"acde"), Ok(9));
        assert_eq!(verify(&c, b"acdee"), Err(DuplicateSigner));
        assert_eq!(verify(&c, b"acdez"), Err(UnknownSigner));
        assert_eq!(
            verify_bridge_checkpoint_certificate(
                &c,
                c.committee_root,
                b"acdeb",
                std::slice::from_ref,
                |id, _| *id != b'b'
            ),
            Err(InvalidSignature)
        );
        assert_eq!(
            validate_bridge_committee(&committee(&[1; 5], policy(2, 3, 5))),
            Err(InvalidPolicy)
        );
    }

    #[test]
    fn q04_concentration_residual_and_overflow() {
        let p = BridgeQuorumPolicy::ETHEREUM;
        assert_eq!(
            validate_bridge_committee(&committee(&[3333, 3333, 1667, 1667], p)),
            Ok(10000)
        );
        assert_eq!(
            validate_bridge_committee(&committee(&[3334, 3332, 1667, 1667], p)),
            Err(ConcentrationExceeded)
        );
        assert_eq!(
            validate_bridge_committee(&committee(&[1; 4], policy(3, 4, 1))),
            Err(ConcentrationExceeded)
        );
        assert_eq!(
            validate_bridge_committee(&committee(&[0, 1, 1, 1], p)),
            Err(InvalidRoster)
        );
        for (n, d) in [(1, 3), (1, 0), (3, 3), (4, 6)] {
            assert_eq!(
                validate_bridge_committee(&committee(&[1; 4], policy(n, d, 3))),
                Err(InvalidPolicy)
            );
        }
        assert_eq!(product(u128::MAX, 3), Err(PowerOverflow));
        assert_eq!(
            validate_bridge_committee(&committee(
                &[u64::MAX; 5],
                policy(u64::MAX - 1, u64::MAX, 3)
            )),
            Err(PowerOverflow)
        );
    }

    #[test]
    fn q08_signer_floor_is_independent_of_power() {
        let c = committee(&[25, 25, 20, 15, 15], policy(2, 3, 4));
        assert_eq!(verify(&c, b"abc"), Err(BelowQuorum));
        assert_eq!(verify(&c, b"abcd"), Ok(85));
    }

    #[test]
    fn q09_ethereum_never_accepts_small_sets() {
        for n in 1..=3 {
            for p in [BridgeQuorumPolicy::ETHEREUM, BridgeQuorumPolicy::arc(n)] {
                assert_eq!(
                    validate_bridge_committee(&committee(&[1; 3][..n], p)),
                    Err(InvalidRoster)
                );
            }
        }
    }
}
