//! Compact consensus vote sets: `docs/specs/consensus-compact-vote-v1.md`,
//! Section 4.
//!
//! One vote shape for every vote set of a block: the signer's position in the
//! verifier's committee list for the certificate's height, a one-byte scheme
//! tag and the signature as bytes. No public key travels; a verifier looks the
//! key and the scheme up in the signer's committee record. The fields every
//! vote of a certificate shares stay in the certificate.
//!
//! Certificate writers and verifiers select this codec at the genesis activation height.

use base64::{engine::general_purpose::STANDARD, Engine};
use postfiat_crypto_provider::signature::SignatureScheme;

pub const COMPACT_VOTE_SET_VERSION: u8 = 0x01;
/// Version, kind, committee root, committee size, vote count.
pub const COMPACT_VOTE_SET_HEADER_BYTES: usize = 1 + 1 + COMPACT_VOTE_COMMITTEE_ROOT_BYTES + 2 + 2;
/// Signer position, scheme tag, signature length.
pub const COMPACT_VOTE_RECORD_OVERHEAD_BYTES: usize = 2 + 1 + 2;
/// A registry or committee root: 96 hexadecimal characters as bytes.
pub const COMPACT_VOTE_COMMITTEE_ROOT_BYTES: usize = 48;
pub const COMPACT_VOTE_SET_MAX_COMMITTEE: u16 = 1024;

pub const COMPACT_VOTE_SET_VERSION_V2: u8 = 0x02;
pub const COMPACT_VOTE_SET_V2_PROFILE_U16_LEN: u8 = 0x01;
pub const COMPACT_VOTE_SET_V2_HEADER_BYTES: usize =
    1 + 1 + 1 + COMPACT_VOTE_COMMITTEE_ROOT_BYTES + 2 + 2;
pub const COMPACT_VOTE_MIN_SIGNATURE_BYTES: usize = 3_309;
pub const COMPACT_VOTE_MAX_SIGNATURE_BYTES: usize = 29_792;
pub const COMPACT_VOTE_MIN_RECORD_BYTES: usize =
    COMPACT_VOTE_RECORD_OVERHEAD_BYTES + COMPACT_VOTE_MIN_SIGNATURE_BYTES;
pub const COMPACT_VOTE_MAX_RECORD_BYTES: usize =
    COMPACT_VOTE_RECORD_OVERHEAD_BYTES + COMPACT_VOTE_MAX_SIGNATURE_BYTES;

pub const fn compact_vote_set_v2_len(votes: usize, signature_len: usize) -> usize {
    COMPACT_VOTE_SET_V2_HEADER_BYTES + votes * (COMPACT_VOTE_RECORD_OVERHEAD_BYTES + signature_len)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactVoteDecodePolicy {
    pub version: u8,
    pub max_committee: u16,
}

impl CompactVoteDecodePolicy {
    pub const fn v1_legacy() -> Self {
        Self {
            version: COMPACT_VOTE_SET_VERSION,
            max_committee: COMPACT_VOTE_SET_MAX_COMMITTEE,
        }
    }
    pub const fn v1_root_profile() -> Self {
        Self {
            max_committee: crate::validator_profile::PROFILE_EMERGENCY_SLH_CEILING as u16,
            ..Self::v1_legacy()
        }
    }
    pub const fn v2_root_profile() -> Self {
        Self {
            version: COMPACT_VOTE_SET_VERSION_V2,
            ..Self::v1_root_profile()
        }
    }
    pub const fn v2_legacy() -> Self {
        Self {
            version: COMPACT_VOTE_SET_VERSION_V2,
            max_committee: crate::validator_profile::LEGACY_CONSENSUS_CAP as u16,
        }
    }
    pub const fn for_profile(
        root_profile: bool,
        _unified_bounds_active: bool,
        v2_active: bool,
    ) -> Self {
        match (root_profile, v2_active) {
            (true, true) => Self::v2_root_profile(),
            (false, true) => Self::v2_legacy(),
            (_, false) => Self::v1_legacy(),
        }
    }
    pub fn header_bytes(self) -> Result<usize, CompactVoteSetError> {
        match self.version {
            COMPACT_VOTE_SET_VERSION => Ok(COMPACT_VOTE_SET_HEADER_BYTES),
            COMPACT_VOTE_SET_VERSION_V2 => Ok(COMPACT_VOTE_SET_V2_HEADER_BYTES),
            v => Err(CompactVoteSetError::UnsupportedVersion(v)),
        }
    }
    fn cap(self) -> u16 {
        self.max_committee
            .min(if self.version == COMPACT_VOTE_SET_VERSION_V2 {
                Self::v2_legacy().max_committee
            } else {
                COMPACT_VOTE_SET_MAX_COMMITTEE
            })
    }
    fn check_size(self, size: u16) -> Result<(), CompactVoteSetError> {
        if size == 0 || size > COMPACT_VOTE_SET_MAX_COMMITTEE {
            return Err(CompactVoteSetError::CommitteeSize(size));
        }
        let max = self.cap();
        if size > max {
            return Err(CompactVoteSetError::CommitteeCapExceeded { size, max });
        }
        Ok(())
    }
    pub fn max_encoded_bytes(self) -> Result<usize, CompactVoteSetError> {
        Ok(self.header_bytes()? + usize::from(self.cap()) * COMPACT_VOTE_MAX_RECORD_BYTES)
    }
    pub fn max_base64_len(self) -> Result<usize, CompactVoteSetError> {
        Ok(4 * self.max_encoded_bytes()?.div_ceil(3))
    }
}

/// Which certificate a vote set belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompactVoteSetKind {
    BlockCertificate,
    Prepare,
    Precommit,
    TimeoutCertificate,
    /// The proposal's own signature: exactly one vote, the proposer's.
    ProposalSignature,
}

impl CompactVoteSetKind {
    pub const fn tag(self) -> u8 {
        match self {
            Self::BlockCertificate => 0x01,
            Self::Prepare => 0x02,
            Self::Precommit => 0x03,
            Self::TimeoutCertificate => 0x04,
            Self::ProposalSignature => 0x05,
        }
    }

    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0x01 => Some(Self::BlockCertificate),
            0x02 => Some(Self::Prepare),
            0x03 => Some(Self::Precommit),
            0x04 => Some(Self::TimeoutCertificate),
            0x05 => Some(Self::ProposalSignature),
            _ => None,
        }
    }
}

/// The scheme tag of Section 4.1. The two SLH-DSA tags are reserved: they
/// decode, and the committee verifier refuses them while no
/// committee record names an SLH-DSA scheme (rules B4 and B12).
pub const fn compact_scheme_tag(scheme: SignatureScheme) -> u8 {
    match scheme {
        SignatureScheme::MlDsa65 => 0x01,
        SignatureScheme::MlDsa87 => 0x02,
        SignatureScheme::SlhDsaSha2_256s => 0x03,
        SignatureScheme::SlhDsaShake256s => 0x04,
    }
}

pub const fn compact_scheme_from_tag(tag: u8) -> Option<SignatureScheme> {
    match tag {
        0x01 => Some(SignatureScheme::MlDsa65),
        0x02 => Some(SignatureScheme::MlDsa87),
        0x03 => Some(SignatureScheme::SlhDsaSha2_256s),
        0x04 => Some(SignatureScheme::SlhDsaShake256s),
        _ => None,
    }
}

/// Bytes of a vote set of `votes` votes whose signatures are `signature_len`
/// bytes each: `54 + votes * (5 + signature_len)`.
pub const fn compact_vote_set_len(votes: usize, signature_len: usize) -> usize {
    COMPACT_VOTE_SET_HEADER_BYTES + votes * (COMPACT_VOTE_RECORD_OVERHEAD_BYTES + signature_len)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactVote {
    /// Index into the verifier's committee list for the certificate's height
    /// (rule B2).
    pub signer_position: u16,
    pub scheme: SignatureScheme,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactVoteSet {
    pub kind: CompactVoteSetKind,
    /// The root the certificate binds its committee by (rule B2).
    pub committee_root: [u8; COMPACT_VOTE_COMMITTEE_ROOT_BYTES],
    pub committee_size: u16,
    /// In strictly increasing signer position.
    pub votes: Vec<CompactVote>,
}

/// Why a vote set is refused (Section 4.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactVoteSetError {
    TooShort {
        len: usize,
    },
    UnsupportedVersion(u8),
    UnsupportedProfile(u8),
    CommitteeCapExceeded {
        size: u16,
        max: u16,
    },
    Base64TooLong {
        len: usize,
        max: usize,
    },
    UnknownKind(u8),
    CommitteeSize(u16),
    VoteCount {
        count: u16,
        committee_size: u16,
    },
    ProposalVoteCount(u16),
    SignerOutsideCommittee {
        position: u16,
        committee_size: u16,
    },
    SignerNotAscending {
        position: u16,
        previous: u16,
    },
    UnknownSchemeTag(u8),
    SignatureLength {
        scheme: SignatureScheme,
        expected: usize,
        found: usize,
    },
    Truncated,
    TrailingBytes(usize),
    Base64,
}

impl std::fmt::Display for CompactVoteSetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort { len } => {
                write!(f, "vote set of {len} bytes is shorter than its header")
            }
            Self::UnsupportedVersion(version) => {
                write!(f, "vote set version {version} is not supported")
            }
            Self::UnsupportedProfile(p) => write!(f, "unsupported compact vote profile {p}"),
            Self::CommitteeCapExceeded { size, max } => {
                write!(f, "committee size {size} exceeds {max}")
            }
            Self::Base64TooLong { len, max } => write!(f, "vote base64 length {len} exceeds {max}"),
            Self::UnknownKind(kind) => write!(f, "vote set kind {kind:#04x} is unknown"),
            Self::CommitteeSize(size) => write!(
                f,
                "committee size {size} is outside 1..={COMPACT_VOTE_SET_MAX_COMMITTEE}"
            ),
            Self::VoteCount {
                count,
                committee_size,
            } => {
                write!(f, "vote count {count} is outside 1..={committee_size}")
            }
            Self::ProposalVoteCount(count) => {
                write!(f, "a proposal signature holds one vote, not {count}")
            }
            Self::SignerOutsideCommittee {
                position,
                committee_size,
            } => write!(
                f,
                "signer position {position} is outside a committee of {committee_size}"
            ),
            Self::SignerNotAscending { position, previous } => write!(
                f,
                "signer position {position} does not follow {previous}: duplicate or out of order"
            ),
            Self::UnknownSchemeTag(tag) => write!(f, "scheme tag {tag:#04x} is unknown"),
            Self::SignatureLength {
                scheme,
                expected,
                found,
            } => write!(
                f,
                "{} signature is {found} bytes, not {expected}",
                scheme.algorithm_id()
            ),
            Self::Truncated => write!(f, "vote set ends inside a vote record"),
            Self::TrailingBytes(count) => write!(f, "{count} bytes follow the last vote record"),
            Self::Base64 => write!(f, "vote set is not standard padded base64"),
        }
    }
}

impl std::error::Error for CompactVoteSetError {}

impl CompactVoteSet {
    /// Every rule of Section 4.3 that a decoded value can break.
    pub fn validate(&self) -> Result<(), CompactVoteSetError> {
        let n = self.committee_size;
        if n == 0 || n > COMPACT_VOTE_SET_MAX_COMMITTEE {
            return Err(CompactVoteSetError::CommitteeSize(n));
        }
        let count = u16::try_from(self.votes.len()).unwrap_or(u16::MAX);
        if count == 0 || count > n {
            return Err(CompactVoteSetError::VoteCount {
                count,
                committee_size: n,
            });
        }
        if self.kind == CompactVoteSetKind::ProposalSignature && count != 1 {
            return Err(CompactVoteSetError::ProposalVoteCount(count));
        }
        let mut previous: Option<u16> = None;
        for vote in &self.votes {
            if vote.signer_position >= n {
                return Err(CompactVoteSetError::SignerOutsideCommittee {
                    position: vote.signer_position,
                    committee_size: n,
                });
            }
            if let Some(previous) = previous {
                if vote.signer_position <= previous {
                    return Err(CompactVoteSetError::SignerNotAscending {
                        position: vote.signer_position,
                        previous,
                    });
                }
            }
            previous = Some(vote.signer_position);
            let expected = vote.scheme.signature_len();
            if vote.signature.len() != expected {
                return Err(CompactVoteSetError::SignatureLength {
                    scheme: vote.scheme,
                    expected,
                    found: vote.signature.len(),
                });
            }
        }
        Ok(())
    }

    pub fn encoded_len(&self) -> usize {
        COMPACT_VOTE_SET_HEADER_BYTES
            + self
                .votes
                .iter()
                .map(|vote| COMPACT_VOTE_RECORD_OVERHEAD_BYTES + vote.signature.len())
                .sum::<usize>()
    }

    /// The canonical bytes. Refuses a value that breaks Section 4.3, so a
    /// written vote set always decodes.
    pub fn encode(&self) -> Result<Vec<u8>, CompactVoteSetError> {
        self.encode_with_policy(CompactVoteDecodePolicy::v1_legacy())
    }

    pub fn validate_with_policy(
        &self,
        policy: CompactVoteDecodePolicy,
    ) -> Result<(), CompactVoteSetError> {
        policy.header_bytes()?;
        policy.check_size(self.committee_size)?;
        self.validate()
    }

    pub fn encoded_len_for_version(&self, version: u8) -> Result<usize, CompactVoteSetError> {
        let header = CompactVoteDecodePolicy {
            version,
            ..CompactVoteDecodePolicy::v1_legacy()
        }
        .header_bytes()?;
        Ok(header + (self.encoded_len() - COMPACT_VOTE_SET_HEADER_BYTES))
    }

    /// Structural V2 encoding up to LEGACY_CONSENSUS_CAP (64). Chain callers
    /// must use `encode_with_policy` to enforce their root (35) or legacy (64) cap.
    pub fn encode_v2(&self) -> Result<Vec<u8>, CompactVoteSetError> {
        self.encode_with_policy(CompactVoteDecodePolicy::v2_legacy())
    }

    pub fn encode_with_policy(
        &self,
        policy: CompactVoteDecodePolicy,
    ) -> Result<Vec<u8>, CompactVoteSetError> {
        self.validate_with_policy(policy)?;
        let mut bytes = Vec::with_capacity(self.encoded_len_for_version(policy.version)?);
        bytes.push(policy.version);
        if policy.version == COMPACT_VOTE_SET_VERSION_V2 {
            bytes.push(COMPACT_VOTE_SET_V2_PROFILE_U16_LEN);
        }
        bytes.push(self.kind.tag());
        bytes.extend_from_slice(&self.committee_root);
        bytes.extend_from_slice(&self.committee_size.to_be_bytes());
        bytes.extend_from_slice(&(self.votes.len() as u16).to_be_bytes());
        for vote in &self.votes {
            bytes.extend_from_slice(&vote.signer_position.to_be_bytes());
            bytes.push(compact_scheme_tag(vote.scheme));
            bytes.extend_from_slice(&(vote.signature.len() as u16).to_be_bytes());
            bytes.extend_from_slice(&vote.signature);
        }
        Ok(bytes)
    }

    /// Reads exactly one canonical vote set; anything else is refused before
    /// any signature is looked at.
    pub fn decode(bytes: &[u8]) -> Result<Self, CompactVoteSetError> {
        Self::decode_with_policy(bytes, CompactVoteDecodePolicy::v1_legacy())
    }

    pub fn decode_with_policy(
        bytes: &[u8],
        policy: CompactVoteDecodePolicy,
    ) -> Result<Self, CompactVoteSetError> {
        let header = policy.header_bytes()?;
        if bytes.len() < header {
            return Err(CompactVoteSetError::TooShort { len: bytes.len() });
        }
        if bytes[0] != policy.version {
            return Err(CompactVoteSetError::UnsupportedVersion(bytes[0]));
        }
        if policy.version == COMPACT_VOTE_SET_VERSION_V2
            && bytes[1] != COMPACT_VOTE_SET_V2_PROFILE_U16_LEN
        {
            return Err(CompactVoteSetError::UnsupportedProfile(bytes[1]));
        }
        let fields = &bytes[header - COMPACT_VOTE_SET_HEADER_BYTES + 1..header];
        let kind = CompactVoteSetKind::from_tag(fields[0])
            .ok_or(CompactVoteSetError::UnknownKind(fields[0]))?;
        let mut committee_root = [0; COMPACT_VOTE_COMMITTEE_ROOT_BYTES];
        committee_root.copy_from_slice(&fields[1..49]);
        let committee_size = u16::from_be_bytes([fields[49], fields[50]]);
        let count = u16::from_be_bytes([fields[51], fields[52]]);
        policy.check_size(committee_size)?;
        if count == 0 || count > committee_size {
            return Err(CompactVoteSetError::VoteCount {
                count,
                committee_size,
            });
        }
        if kind == CompactVoteSetKind::ProposalSignature && count != 1 {
            return Err(CompactVoteSetError::ProposalVoteCount(count));
        }
        let mut rest = &bytes[header..];
        let min_rem = usize::from(count)
            .checked_mul(COMPACT_VOTE_MIN_RECORD_BYTES)
            .ok_or(CompactVoteSetError::Truncated)?;
        let max_rem = usize::from(count)
            .checked_mul(COMPACT_VOTE_MAX_RECORD_BYTES)
            .ok_or(CompactVoteSetError::Truncated)?;
        if rest.len() < min_rem {
            return Err(CompactVoteSetError::Truncated);
        }
        if rest.len() > max_rem {
            return Err(CompactVoteSetError::TrailingBytes(rest.len() - max_rem));
        }
        let mut votes = Vec::with_capacity(usize::from(count));
        let mut previous: Option<u16> = None;
        for _ in 0..count {
            if rest.len() < COMPACT_VOTE_RECORD_OVERHEAD_BYTES {
                return Err(CompactVoteSetError::Truncated);
            }
            let position = u16::from_be_bytes([rest[0], rest[1]]);
            if position >= committee_size {
                return Err(CompactVoteSetError::SignerOutsideCommittee {
                    position,
                    committee_size,
                });
            }
            if let Some(previous) = previous {
                if position <= previous {
                    return Err(CompactVoteSetError::SignerNotAscending { position, previous });
                }
            }
            previous = Some(position);
            let scheme = compact_scheme_from_tag(rest[2])
                .ok_or(CompactVoteSetError::UnknownSchemeTag(rest[2]))?;
            let length = usize::from(u16::from_be_bytes([rest[3], rest[4]]));
            let expected = scheme.signature_len();
            if length != expected {
                return Err(CompactVoteSetError::SignatureLength {
                    scheme,
                    expected,
                    found: length,
                });
            }
            rest = &rest[COMPACT_VOTE_RECORD_OVERHEAD_BYTES..];
            if rest.len() < length {
                return Err(CompactVoteSetError::Truncated);
            }
            votes.push(CompactVote {
                signer_position: position,
                scheme,
                signature: rest[..length].to_vec(),
            });
            rest = &rest[length..];
        }
        if !rest.is_empty() {
            return Err(CompactVoteSetError::TrailingBytes(rest.len()));
        }
        Ok(Self {
            kind,
            committee_root,
            committee_size,
            votes,
        })
    }

    /// The JSON field of rule B8: standard base64 with padding.
    pub fn to_base64(&self) -> Result<String, CompactVoteSetError> {
        Ok(STANDARD.encode(self.encode()?))
    }

    /// Reads the JSON field of rule B8. Refuses any text that is not exactly
    /// the standard padded base64 of its bytes: missing padding, nonzero
    /// unused bits, whitespace or another alphabet.
    pub fn from_base64(text: &str) -> Result<Self, CompactVoteSetError> {
        Self::from_base64_with_policy(text, CompactVoteDecodePolicy::v1_legacy())
    }
    pub fn to_base64_with_policy(
        &self,
        policy: CompactVoteDecodePolicy,
    ) -> Result<String, CompactVoteSetError> {
        Ok(STANDARD.encode(self.encode_with_policy(policy)?))
    }
    pub fn from_base64_with_policy(
        text: &str,
        policy: CompactVoteDecodePolicy,
    ) -> Result<Self, CompactVoteSetError> {
        let max = policy.max_base64_len()?;
        if text.len() > max {
            return Err(CompactVoteSetError::Base64TooLong {
                len: text.len(),
                max,
            });
        }
        let bytes = STANDARD
            .decode(text)
            .map_err(|_| CompactVoteSetError::Base64)?;
        if STANDARD.encode(&bytes) != text {
            return Err(CompactVoteSetError::Base64);
        }
        Self::decode_with_policy(&bytes, policy)
    }
}

#[cfg(test)]
mod tests;

impl serde::Serialize for CompactVoteSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_base64().map_err(serde::ser::Error::custom)?)
    }
}
impl<'de> serde::Deserialize<'de> for CompactVoteSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
        Self::from_base64(&text).map_err(serde::de::Error::custom)
    }
}

impl CompactVoteSet {
    /// Pack signatures in certifying committee order. Callers check their individual
    /// vote targets and signatures before aggregating.
    pub fn from_signatures<'a>(
        kind: CompactVoteSetKind,
        root: &str,
        validators: &[String],
        signatures: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<Self, String> {
        let committee_root = postfiat_crypto_provider::hex_to_bytes(root)
            .map_err(|e| e.to_string())?
            .try_into()
            .map_err(|_| "invalid compact committee root")?;
        let committee_size =
            u16::try_from(validators.len()).map_err(|_| "compact committee too large")?;
        let votes = signatures
            .map(|(name, algorithm, signature)| {
                let position = validators
                    .binary_search_by(|v| v.as_str().cmp(name))
                    .map_err(|_| "compact signer outside committee")?;
                Ok(CompactVote {
                    signer_position: position as u16,
                    scheme: SignatureScheme::from_algorithm_id(algorithm)
                        .ok_or("unknown compact signature scheme")?,
                    signature: postfiat_crypto_provider::hex_to_bytes(signature)
                        .map_err(|e| e.to_string())?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let set = Self {
            kind,
            committee_root,
            committee_size,
            votes,
        };
        set.check_slot(kind, root, validators)?;
        Ok(set)
    }

    pub(crate) fn check_slot_header(
        &self,
        kind: CompactVoteSetKind,
        root: &str,
    ) -> Result<(), String> {
        self.validate().map_err(|e| e.to_string())?;
        if self.kind != kind || postfiat_crypto_provider::bytes_to_hex(&self.committee_root) != root
        {
            return Err("compact vote slot or committee mismatch".into());
        }
        Ok(())
    }

    /// Check all positions before a caller resolves any key or verifies any signature.
    pub fn check_slot(
        &self,
        kind: CompactVoteSetKind,
        root: &str,
        validators: &[String],
    ) -> Result<(), String> {
        self.check_slot_header(kind, root)?;
        if usize::from(self.committee_size) != validators.len()
            || validators.windows(2).any(|w| w[0] >= w[1])
        {
            return Err("compact vote slot or committee mismatch".into());
        }
        if kind != CompactVoteSetKind::ProposalSignature
            && self.votes.len() < validators.len() * 2 / 3 + 1
        {
            return Err("compact vote set below quorum".into());
        }
        Ok(())
    }

    pub fn append_id_field(&self, preimage: &mut Vec<u8>) -> Result<(), CompactVoteSetError> {
        self.append_id_field_with_policy(CompactVoteDecodePolicy::v1_legacy(), preimage)
    }

    pub fn check_slot_with_policy(
        &self,
        kind: CompactVoteSetKind,
        root: &str,
        validators: &[String],
        policy: CompactVoteDecodePolicy,
    ) -> Result<(), String> {
        policy
            .header_bytes()
            .and_then(|_| policy.check_size(self.committee_size))
            .map_err(|e| e.to_string())?;
        self.check_slot(kind, root, validators)
    }

    pub fn append_id_field_with_policy(
        &self,
        policy: CompactVoteDecodePolicy,
        preimage: &mut Vec<u8>,
    ) -> Result<(), CompactVoteSetError> {
        let raw = self.encode_with_policy(policy)?;
        preimage.extend_from_slice(format!("vote_set={}:", raw.len()).as_bytes());
        preimage.extend_from_slice(&raw);
        preimage.push(b'\n');
        Ok(())
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    use CompactVoteDecodePolicy as Policy;
    use CompactVoteSetError as Error;
    fn set(n: u16) -> CompactVoteSet {
        CompactVoteSet {
            kind: CompactVoteSetKind::Prepare,
            committee_root: [0; 48],
            committee_size: n,
            votes: (1..=4)
                .map(|tag| {
                    let scheme = compact_scheme_from_tag(tag).unwrap();
                    CompactVote {
                        signer_position: (tag - 1).into(),
                        scheme,
                        signature: vec![tag; scheme.signature_len()],
                    }
                })
                .collect(),
        }
    }

    #[test]
    fn policies_and_ids() {
        let set = set(4);
        let mut golden = vec![1, 2];
        golden.extend([0; 48]);
        golden.extend([0, 4, 0, 4]);
        for (tag, width) in [(1, 3309u16), (2, 4627), (3, 29792), (4, 29792)] {
            golden.extend([0, tag - 1, tag]);
            golden.extend(width.to_be_bytes());
            golden.extend(vec![tag; width as usize]);
        }
        assert_eq!(set.encode().unwrap(), golden);
        let mut id = vec![];
        set.append_id_field(&mut id).unwrap();
        assert_eq!(
            id,
            [
                format!("vote_set={}:", golden.len()).into_bytes(),
                golden,
                vec![10]
            ]
            .concat()
        );
        for p in [
            Policy::v1_legacy(),
            Policy::v1_root_profile(),
            Policy::v2_legacy(),
            Policy::v2_root_profile(),
        ] {
            let raw = set.encode_with_policy(p).unwrap();
            let text = set.to_base64_with_policy(p).unwrap();
            assert_eq!(
                CompactVoteSet::from_base64_with_policy(&text, p).unwrap(),
                set
            );
            let mut field = vec![];
            set.append_id_field_with_policy(p, &mut field).unwrap();
            assert_eq!(field == id, p.version == 1);
            let mut bad = raw.clone();
            bad[0] = 3 - p.version;
            assert!(matches!(
                CompactVoteSet::decode_with_policy(&bad, p),
                Err(Error::UnsupportedVersion(_))
            ));
            let mut bad = raw.clone();
            bad.push(0);
            assert!(matches!(
                CompactVoteSet::decode_with_policy(&bad, p),
                Err(Error::TrailingBytes(1))
            ));
            for pos in [0, 1] {
                let mut bad = raw.clone();
                bad[p.header_bytes().unwrap() + 3314 + 4632 + 1] = pos;
                assert!(matches!(
                    CompactVoteSet::decode_with_policy(&bad, p),
                    Err(Error::SignerNotAscending { .. })
                ));
            }
        }
    }

    #[test]
    fn profile_cap_changes_only_at_v2() {
        for root in [true, false] {
            for unified in [true, false] {
                let v1 = Policy::for_profile(root, unified, false);
                assert_eq!(v1, Policy::v1_legacy());
                set(1024).encode_with_policy(v1).unwrap();
            }
            let v2 = Policy::for_profile(root, true, true);
            let cap = if root { 35 } else { 64 };
            assert_eq!(v2.version, COMPACT_VOTE_SET_VERSION_V2);
            set(cap).encode_with_policy(v2).unwrap();
            assert!(set(cap + 1).encode_with_policy(v2).is_err());
        }
    }

    #[test]
    fn preallocation_and_slot_checks() {
        for p in [Policy::v1_legacy(), Policy::v2_root_profile()] {
            let mut raw = set(4).encode_with_policy(p).unwrap();
            let h = p.header_bytes().unwrap();
            raw.truncate(h);
            raw[h - 4..].copy_from_slice(&p.max_committee.to_be_bytes().repeat(2));
            assert_eq!(
                CompactVoteSet::decode_with_policy(&raw, p),
                Err(Error::Truncated)
            );
        }
        let p = Policy::v2_root_profile();
        let mut bad = set(4).encode_v2().unwrap();
        bad[1] = 42;
        assert_eq!(
            CompactVoteSet::decode_with_policy(&bad, p),
            Err(Error::UnsupportedProfile(42))
        );
        assert!(matches!(
            CompactVoteSet::from_base64_with_policy(
                &"!".repeat(p.max_base64_len().unwrap() + 1),
                p
            ),
            Err(Error::Base64TooLong { .. })
        ));
        for policy in [p, Policy::v1_root_profile(), Policy::v2_legacy()] {
            assert!(matches!(
                set(policy.max_committee + 1).encode_with_policy(policy),
                Err(Error::CommitteeCapExceeded { .. })
            ));
        }
        let ids = ["a", "b", "c", "d"].map(String::from);
        let mut s = set(4);
        let check = |s: &CompactVoteSet, ids: &[String]| {
            s.check_slot_with_policy(s.kind, &"00".repeat(48), ids, p)
        };
        check(&s, &ids).unwrap();
        assert!(check(&s, &ids[..3]).is_err());
        let mut bad = ids.clone();
        bad.swap(0, 1);
        assert!(check(&s, &bad).is_err());
        s.votes.truncate(2);
        assert!(check(&s, &ids).is_err());
    }

    #[test]
    fn codec_size_delta() {
        for (v, w, raw, b64, delta) in [
            (17, 4627, 78798, 105064, 4),
            (24, 4627, 111222, 148296, 4),
            (17, 29792, 506603, 675472, 0),
            (24, 29792, 715182, 953576, 4),
            (35, 29792, 1042949, 1390600, 0),
        ] {
            assert_eq!(compact_vote_set_len(v, w), raw);
            assert_eq!(compact_vote_set_v2_len(v, w), raw + 1);
            assert_eq!(4 * raw.div_ceil(3), b64);
            assert_eq!(4 * (raw + 1).div_ceil(3), b64 + delta);
        }
    }
}
