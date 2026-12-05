use super::*;
use postfiat_crypto_provider::{bytes_to_hex, signature::SignatureScheme};
use postfiat_types::{
    compact_vote::{CompactVote, CompactVoteSet, CompactVoteSetKind as Kind},
    ConsensusV2Signature,
};

pub(super) fn qc_kind(phase: ConsensusV2Phase) -> Kind {
    match phase {
        ConsensusV2Phase::Prepare => Kind::Prepare,
        ConsensusV2Phase::Precommit => Kind::Precommit,
    }
}
impl ConsensusV2ValidatorSet {
    pub fn compact_at(&self, height: u64) -> bool {
        self.compact_vote_activation_height
            .is_some_and(|start| height >= start)
    }
    pub(super) fn pack<'a>(
        &self,
        kind: Kind,
        signatures: impl Iterator<Item = &'a ConsensusV2Signature>,
    ) -> Result<CompactVoteSet, OrderingError> {
        CompactVoteSet::from_signatures(
            kind,
            &self.committee_root,
            &self.validator_ids(),
            signatures.map(|s| {
                (
                    s.signer.as_str(),
                    s.algorithm_id.as_str(),
                    s.signature_hex.as_str(),
                )
            }),
        )
        .map_err(OrderingError::new)
    }
    pub(super) fn check_compact(
        &self,
        set: &CompactVoteSet,
        kind: Kind,
    ) -> Result<(), OrderingError> {
        set.check_slot(kind, &self.committee_root, &self.validator_ids())
            .map_err(OrderingError::new)?;
        // The v2 committee contains only validated ML-DSA-65 records (B4/C6).
        if set
            .votes
            .iter()
            .any(|v| v.scheme != SignatureScheme::MlDsa65)
        {
            return Err(OrderingError::new(
                "compact signature scheme differs from committee",
            ));
        }
        Ok(())
    }
    pub(super) fn resolve_signature(&self, v: &CompactVote) -> ConsensusV2Signature {
        let record = &self.validators[usize::from(v.signer_position)];
        ConsensusV2Signature {
            algorithm_id: ML_DSA_65_ALGORITHM.into(),
            signer: record.validator_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
            signature_hex: bytes_to_hex(&v.signature),
        }
    }

    /// Called by the proposal author after signing the ordinary proposal preimage.
    pub fn set_proposal_signature(
        &self,
        proposal: &mut ConsensusV2Proposal,
        signature: ConsensusV2Signature,
    ) -> Result<(), OrderingError> {
        proposal.signature = if self.compact_at(proposal.round.height) {
            ProposalSignature::Compact {
                signature_set: self.pack(Kind::ProposalSignature, std::iter::once(&signature))?,
            }
        } else {
            signature.into()
        };
        Ok(())
    }
}
