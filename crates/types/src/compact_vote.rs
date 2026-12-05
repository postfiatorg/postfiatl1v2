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

/// Which certificate a vote set belongs to (byte 1).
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
        self.validate()?;
        let mut bytes = Vec::with_capacity(self.encoded_len());
        bytes.push(COMPACT_VOTE_SET_VERSION);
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
        if bytes.len() < COMPACT_VOTE_SET_HEADER_BYTES {
            return Err(CompactVoteSetError::TooShort { len: bytes.len() });
        }
        if bytes[0] != COMPACT_VOTE_SET_VERSION {
            return Err(CompactVoteSetError::UnsupportedVersion(bytes[0]));
        }
        let kind = CompactVoteSetKind::from_tag(bytes[1])
            .ok_or(CompactVoteSetError::UnknownKind(bytes[1]))?;
        let mut committee_root = [0u8; COMPACT_VOTE_COMMITTEE_ROOT_BYTES];
        committee_root.copy_from_slice(&bytes[2..50]);
        let committee_size = u16::from_be_bytes([bytes[50], bytes[51]]);
        let count = u16::from_be_bytes([bytes[52], bytes[53]]);
        if committee_size == 0 || committee_size > COMPACT_VOTE_SET_MAX_COMMITTEE {
            return Err(CompactVoteSetError::CommitteeSize(committee_size));
        }
        if count == 0 || count > committee_size {
            return Err(CompactVoteSetError::VoteCount {
                count,
                committee_size,
            });
        }
        if kind == CompactVoteSetKind::ProposalSignature && count != 1 {
            return Err(CompactVoteSetError::ProposalVoteCount(count));
        }
        let mut rest = &bytes[COMPACT_VOTE_SET_HEADER_BYTES..];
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
        let bytes = STANDARD
            .decode(text)
            .map_err(|_| CompactVoteSetError::Base64)?;
        if STANDARD.encode(&bytes) != text {
            return Err(CompactVoteSetError::Base64);
        }
        Self::decode(&bytes)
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
        let raw = self.encode()?;
        preimage.extend_from_slice(format!("vote_set={}:", raw.len()).as_bytes());
        preimage.extend_from_slice(&raw);
        preimage.push(b'\n');
        Ok(())
    }
}
