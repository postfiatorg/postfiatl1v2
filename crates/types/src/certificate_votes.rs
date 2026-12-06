use super::compact_vote::CompactVoteSet;
use super::{
    BlockCertificateVote, ConsensusV2QcRef, ConsensusV2Signature, ConsensusV2TimeoutVote,
    ConsensusV2Vote,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecommitReference {
    pub certificate_id: String,
    pub signer_positions: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum CertificateVotes<V> {
    Legacy {
        votes: Vec<V>,
    },
    Compact {
        vote_set: CompactVoteSet,
    },
    #[cfg_attr(not(feature = "new-devnet-accounts"), serde(skip))]
    Precommit {
        precommit: PrecommitReference,
    },
}

impl<V> From<Vec<V>> for CertificateVotes<V> {
    fn from(votes: Vec<V>) -> Self {
        Self::Legacy { votes }
    }
}
impl<V> CertificateVotes<V> {
    pub fn len(&self) -> usize {
        match self {
            Self::Legacy { votes } => votes.len(),
            Self::Compact { vote_set } => vote_set.votes.len(),
            Self::Precommit { precommit } => precommit.signer_positions.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn legacy(&self) -> Option<&[V]> {
        match self {
            Self::Legacy { votes } => Some(votes),
            _ => None,
        }
    }
    pub fn legacy_mut(&mut self) -> Option<&mut Vec<V>> {
        match self {
            Self::Legacy { votes } => Some(votes),
            _ => None,
        }
    }
}

pub trait CertificateVoter {
    fn validator(&self) -> &str;
}
impl CertificateVoter for BlockCertificateVote {
    fn validator(&self) -> &str {
        &self.validator
    }
}
impl CertificateVoter for ConsensusV2Vote {
    fn validator(&self) -> &str {
        &self.validator
    }
}

impl<V: CertificateVoter> CertificateVotes<V> {
    /// For attendance and reporting on an already verified certificate.
    pub fn voters<'a>(
        &'a self,
        validators: &'a [String],
    ) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        match self {
            Self::Legacy { votes } => Box::new(votes.iter().map(CertificateVoter::validator)),
            Self::Precommit { precommit } => {
                Box::new(precommit.signer_positions.iter().filter_map(|position| {
                    validators.get(usize::from(*position)).map(String::as_str)
                }))
            }
            Self::Compact { vote_set } => Box::new(vote_set.votes.iter().filter_map(|v| {
                validators
                    .get(usize::from(v.signer_position))
                    .map(String::as_str)
            })),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TimeoutVotes {
    Legacy {
        votes: Vec<ConsensusV2TimeoutVote>,
    },
    Compact {
        vote_set: CompactVoteSet,
        vote_high_qcs: Vec<Option<ConsensusV2QcRef>>,
    },
}
impl TimeoutVotes {
    pub fn high_qcs(&self) -> Box<dyn Iterator<Item = &ConsensusV2QcRef> + '_> {
        match self {
            Self::Legacy { votes } => Box::new(votes.iter().filter_map(|v| v.high_qc.as_ref())),
            Self::Compact { vote_high_qcs, .. } => Box::new(vote_high_qcs.iter().flatten()),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Self::Legacy { votes } => votes.len(),
            Self::Compact { vote_set, .. } => vote_set.votes.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
impl From<Vec<ConsensusV2TimeoutVote>> for TimeoutVotes {
    fn from(votes: Vec<ConsensusV2TimeoutVote>) -> Self {
        Self::Legacy { votes }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ProposalSignature {
    Legacy { signature: ConsensusV2Signature },
    Compact { signature_set: CompactVoteSet },
}
impl From<ConsensusV2Signature> for ProposalSignature {
    fn from(signature: ConsensusV2Signature) -> Self {
        Self::Legacy { signature }
    }
}

impl ProposalSignature {
    pub fn legacy_mut(&mut self) -> Option<&mut ConsensusV2Signature> {
        match self {
            Self::Legacy { signature } => Some(signature),
            _ => None,
        }
    }
}

// Keep definite-length CBOR maps for proof witnesses as well as the original
// JSON field order. Serde's flattened map serializer uses indefinite length.
use super::compact_vote::CompactVoteSetKind;
use super::{
    BlockCertificate, ConsensusV2Phase, ConsensusV2Proposal, ConsensusV2QuorumCertificate,
    ConsensusV2TimeoutCertificate,
};
use serde::ser::SerializeMap;

impl<V: Serialize> CertificateVotes<V> {
    fn write<M: SerializeMap>(
        &self,
        map: &mut M,
        kind: CompactVoteSetKind,
        root: &str,
        validators: &[String],
        quorum: usize,
    ) -> Result<(), M::Error> {
        match self {
            Self::Legacy { votes } => map.serialize_entry("votes", votes),
            Self::Precommit { precommit }
                if kind == CompactVoteSetKind::BlockCertificate
                    && cfg!(feature = "new-devnet-accounts") =>
            {
                map.serialize_entry("precommit", precommit)
            }
            Self::Precommit { .. } => Err(serde::ser::Error::custom(
                "precommit reference outside the profile block certificate",
            )),
            Self::Compact { vote_set } => {
                check_certificate::<M::Error>(vote_set, kind, root, validators, quorum)?;
                map.serialize_entry("vote_set", vote_set)
            }
        }
    }
}
fn check_certificate<E: serde::ser::Error>(
    set: &CompactVoteSet,
    kind: CompactVoteSetKind,
    root: &str,
    validators: &[String],
    quorum: usize,
) -> Result<(), E> {
    set.check_slot(kind, root, validators).map_err(E::custom)?;
    if quorum != validators.len() * 2 / 3 + 1 {
        return Err(E::custom("compact certificate quorum mismatch"));
    }
    Ok(())
}
impl Serialize for BlockCertificate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(4))?;
        map.serialize_entry("validators", &self.validators)?;
        map.serialize_entry("quorum", &self.quorum)?;
        map.serialize_entry("registry_root", &self.registry_root)?;
        self.votes.write(
            &mut map,
            CompactVoteSetKind::BlockCertificate,
            &self.registry_root,
            &self.validators,
            self.quorum,
        )?;
        map.end()
    }
}
impl Serialize for ConsensusV2QuorumCertificate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(8 + usize::from(self.block.is_some())))?;
        map.serialize_entry("schema", &self.schema)?;
        map.serialize_entry("domain", &self.domain)?;
        map.serialize_entry("round", &self.round)?;
        map.serialize_entry("phase", &self.phase)?;
        if let Some(block) = &self.block {
            map.serialize_entry("block", block)?;
        }
        map.serialize_entry("validators", &self.validators)?;
        map.serialize_entry("quorum", &self.quorum)?;
        let kind = match self.phase {
            ConsensusV2Phase::Prepare => CompactVoteSetKind::Prepare,
            ConsensusV2Phase::Precommit => CompactVoteSetKind::Precommit,
        };
        self.votes.write(
            &mut map,
            kind,
            &self.domain.committee_root,
            &self.validators,
            self.quorum,
        )?;
        map.serialize_entry("certificate_id", &self.certificate_id)?;
        map.end()
    }
}
impl Serialize for ConsensusV2TimeoutCertificate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let extra = usize::from(self.high_qc.is_some())
            + usize::from(matches!(self.votes, TimeoutVotes::Compact { .. }));
        let mut map = s.serialize_map(Some(8 + extra))?;
        map.serialize_entry("schema", &self.schema)?;
        map.serialize_entry("domain", &self.domain)?;
        map.serialize_entry("round", &self.round)?;
        map.serialize_entry("phase", &self.phase)?;
        if let Some(qc) = &self.high_qc {
            map.serialize_entry("high_qc", qc)?;
        }
        map.serialize_entry("validators", &self.validators)?;
        map.serialize_entry("quorum", &self.quorum)?;
        match &self.votes {
            TimeoutVotes::Legacy { votes } => map.serialize_entry("votes", votes)?,
            TimeoutVotes::Compact {
                vote_set,
                vote_high_qcs,
            } => {
                check_certificate::<S::Error>(
                    vote_set,
                    CompactVoteSetKind::TimeoutCertificate,
                    &self.domain.committee_root,
                    &self.validators,
                    self.quorum,
                )?;
                if vote_set.votes.len() != vote_high_qcs.len() {
                    return Err(serde::ser::Error::custom(
                        "compact timeout high QC count mismatch",
                    ));
                }
                map.serialize_entry("vote_set", vote_set)?;
                map.serialize_entry("vote_high_qcs", vote_high_qcs)?;
            }
        }
        map.serialize_entry("certificate_id", &self.certificate_id)?;
        map.end()
    }
}
impl Serialize for ConsensusV2Proposal {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(
            6 + usize::from(self.valid_qc.is_some())
                + usize::from(self.timeout_certificate_id.is_some()),
        ))?;
        map.serialize_entry("schema", &self.schema)?;
        map.serialize_entry("domain", &self.domain)?;
        map.serialize_entry("round", &self.round)?;
        map.serialize_entry("block", &self.block)?;
        if let Some(qc) = &self.valid_qc {
            map.serialize_entry("valid_qc", qc)?;
        }
        if let Some(id) = &self.timeout_certificate_id {
            map.serialize_entry("timeout_certificate_id", id)?;
        }
        map.serialize_entry("proposer", &self.proposer)?;
        match &self.signature {
            ProposalSignature::Legacy { signature } => {
                map.serialize_entry("signature", signature)?
            }
            ProposalSignature::Compact { signature_set } => {
                signature_set
                    .check_slot_header(
                        CompactVoteSetKind::ProposalSignature,
                        &self.domain.committee_root,
                    )
                    .map_err(serde::ser::Error::custom)?;
                map.serialize_entry("signature_set", signature_set)?
            }
        }
        map.end()
    }
}
