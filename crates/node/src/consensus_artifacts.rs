#[path = "pq_transport.rs"]
pub mod pq_transport;
use super::*;
use crate::pq_payment_actions::{PqPins, PqWorkClass};
use postfiat_types::pq_proof_quota::{PqBlockMeter, PqBlockQuota, PqPricingState, PqQuotaError};
#[path = "consensus_artifacts_compact.rs"]
mod compact;
pub(crate) use compact::check_transport_certificate_file;
pub(super) use compact::{
    block_votes_for_height, committee_for_vote_height, precommit_reference,
    validator_set_for_height, vote_context_at, vote_registry_at,
};
pub use compact::{
    check_transport_certificate, compact_vote_registry_at, next_profile_vote_registry,
};
use compact::{compact_block_certificate_id, resolve_block_votes};

impl OwnedBlockEvidence {
    pub(super) fn from_block(block: &BlockRecord) -> Self {
        Self {
            height: block.header.height,
            view: block.header.view,
            parent_hash: block.header.parent_hash.clone(),
            proposer: block.header.proposer.clone(),
            batch_kind: block.header.batch_kind.clone(),
            batch_id: block.header.batch_id.clone(),
            state_root: block.header.state_root.clone(),
            bridge_exit_root: block.header.bridge_exit_root.clone(),
            pftl_uniswap_receipt_root: block.header.pftl_uniswap_receipt_root.clone(),
            external_lane_export_root: block.header.external_lane_export_root.clone(),
            block_time_ms: block.header.block_time_ms,
            late_votes: block.header.late_votes.clone(),
            time_and_late_votes_root: optional_time_and_late_votes_root(
                block.header.block_time_ms,
                &block.header.late_votes,
            ),
            receipt_ids: block.receipt_ids.clone(),
            fastpay_pre_state_effects: block.fastpay_pre_state_effects.clone(),
        }
    }

    pub(super) fn from_proposal(proposal: &BlockProposalFile) -> Self {
        Self {
            height: proposal.block_height,
            view: proposal.view,
            parent_hash: proposal.parent_hash.clone(),
            proposer: proposal.proposer.clone(),
            batch_kind: proposal.batch_kind.clone(),
            batch_id: proposal.batch_id.clone(),
            state_root: proposal.state_root.clone(),
            bridge_exit_root: proposal.bridge_exit_root.clone(),
            pftl_uniswap_receipt_root: proposal.pftl_uniswap_receipt_root.clone(),
            external_lane_export_root: proposal.external_lane_export_root.clone(),
            block_time_ms: proposal.block_time_ms,
            late_votes: proposal.late_votes.clone(),
            time_and_late_votes_root: optional_time_and_late_votes_root(
                proposal.block_time_ms,
                &proposal.late_votes,
            ),
            receipt_ids: proposal.receipt_ids.clone(),
            fastpay_pre_state_effects: proposal.fastpay_pre_state_effects.clone(),
        }
    }

    pub(super) fn as_evidence(&self) -> BlockEvidence<'_> {
        BlockEvidence {
            height: self.height,
            view: self.view,
            parent_hash: &self.parent_hash,
            proposer: &self.proposer,
            batch_kind: &self.batch_kind,
            batch_id: &self.batch_id,
            state_root: &self.state_root,
            bridge_exit_root: self.bridge_exit_root.as_deref(),
            pftl_uniswap_receipt_root: self.pftl_uniswap_receipt_root.as_deref(),
            external_lane_export_root: self.external_lane_export_root.as_deref(),
            time_and_late_votes_root: self.time_and_late_votes_root.clone(),
            receipt_ids: &self.receipt_ids,
            fastpay_pre_state_effects: &self.fastpay_pre_state_effects,
        }
    }
}

pub(super) struct BlockVoteTarget {
    pub(super) evidence: OwnedBlockEvidence,
    pub(super) validators: Vec<String>,
    pub(super) block_hash: Option<String>,
    pub(super) proposal_hash: Option<String>,
}

pub(super) fn block_hash(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate_id: &str,
) -> io::Result<String> {
    if let Some(time_and_late_votes_root) = evidence.time_and_late_votes_root.as_deref() {
        let encoded = serde_json::to_vec(&(
            "postfiat.block.v6",
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            (
                evidence.bridge_exit_root,
                evidence.pftl_uniswap_receipt_root,
                evidence.external_lane_export_root,
                time_and_late_votes_root,
            ),
            evidence.receipt_ids,
            certificate_id,
            evidence.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block.v6", &encoded));
    }
    if let Some(external_lane_export_root) = evidence.external_lane_export_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block.v5",
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            (
                evidence.bridge_exit_root,
                evidence.pftl_uniswap_receipt_root,
                external_lane_export_root,
            ),
            evidence.receipt_ids,
            certificate_id,
            evidence.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block.v5", &encoded));
    }
    if let Some(pftl_uniswap_receipt_root) = evidence.pftl_uniswap_receipt_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block.v4",
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.bridge_exit_root,
            pftl_uniswap_receipt_root,
            evidence.receipt_ids,
            certificate_id,
            evidence.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block.v4", &encoded));
    }
    if let Some(bridge_exit_root) = evidence.bridge_exit_root {
        let encoded = serde_json::to_vec(&(
            "postfiat.block.v3",
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            bridge_exit_root,
            evidence.receipt_ids,
            certificate_id,
            evidence.fastpay_pre_state_effects,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block.v3", &encoded));
    }
    if evidence.fastpay_pre_state_effects.is_empty() {
        let encoded = serde_json::to_vec(&(
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.receipt_ids,
            certificate_id,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block.v1", &encoded));
    }
    let encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        evidence.height,
        evidence.view,
        evidence.parent_hash,
        evidence.proposer,
        evidence.batch_kind,
        evidence.batch_id,
        evidence.state_root,
        evidence.receipt_ids,
        certificate_id,
        evidence.fastpay_pre_state_effects,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.block.v2", &encoded))
}

fn expected_certificate_file_block_hash(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate_id: &str,
    certificate_file: &BlockCertificateFile,
) -> io::Result<String> {
    if consensus_v2_active_at(genesis, evidence.height) {
        let commit = certificate_file
            .consensus_v2_commit
            .as_ref()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "activated consensus v2 certificate is missing its commit artifact",
                )
            })?;
        let proposal = &commit.proposal;
        let parent_matches = proposal.block.parent_block_id == evidence.parent_hash
            || (evidence.height == 1 && evidence.parent_hash == "genesis");
        if proposal.round.height != evidence.height
            || proposal.round.view != evidence.view
            || proposal.proposer != evidence.proposer
            || proposal.block.height != evidence.height
            || !parent_matches
            || proposal.block.state_root != evidence.state_root
            || proposal.block.bridge_exit_root.as_deref() != evidence.bridge_exit_root
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 certificate commit does not match block evidence",
            ));
        }
        Ok(proposal.block.block_id.clone())
    } else {
        if certificate_file.consensus_v2_commit.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "consensus v2 certificate commit appears before activation",
            ));
        }
        block_hash(genesis, evidence, certificate_id)
    }
}

pub(super) fn tx_finality_proof_id(
    genesis: &Genesis,
    receipt: &Receipt,
    receipt_index: u64,
    block: &BlockRecord,
) -> io::Result<String> {
    let g_hash = genesis_hash(genesis);
    tx_finality_proof_id_for_domain(
        genesis.chain_id.as_str(),
        g_hash.as_str(),
        genesis.protocol_version,
        receipt,
        receipt_index,
        block,
    )
}

/// Computes the finality proof identifier for one receipt in `block`.
/// For consensus-v2 blocks, hashes only round-invariant block fields so two
/// nodes holding the same block committed in different views produce the same
/// `proof_id`. Pre-v2 blocks keep their original encoding.
pub fn tx_finality_proof_id_for_domain(
    chain_id: &str,
    genesis_hash_hex: &str,
    protocol_version: u32,
    receipt: &Receipt,
    receipt_index: u64,
    block: &BlockRecord,
) -> io::Result<String> {
    if block.header.consensus_v2_commit.is_some() {
        #[derive(Serialize)]
        struct ConsensusV2TxFinalityProofPayload<'a> {
            chain_id: &'a str,
            genesis_hash: &'a str,
            protocol_version: u32,
            receipt: &'a Receipt,
            receipt_index: u64,
            height: u64,
            parent_hash: &'a str,
            batch_kind: &'a str,
            batch_id: &'a str,
            state_root: &'a str,
            bridge_exit_root: Option<&'a str>,
            pftl_uniswap_receipt_root: Option<&'a str>,
            external_lane_export_root: Option<&'a str>,
            receipt_count: u64,
            block_hash: &'a str,
            receipt_ids: &'a [String],
            fastpay_pre_state_effects: &'a [postfiat_types::FastPayVersionFenceV1],
        }
        let header = &block.header;
        let payload = ConsensusV2TxFinalityProofPayload {
            chain_id,
            genesis_hash: genesis_hash_hex,
            protocol_version,
            receipt,
            receipt_index,
            height: header.height,
            parent_hash: header.parent_hash.as_str(),
            batch_kind: header.batch_kind.as_str(),
            batch_id: header.batch_id.as_str(),
            state_root: header.state_root.as_str(),
            bridge_exit_root: header.bridge_exit_root.as_deref(),
            pftl_uniswap_receipt_root: header.pftl_uniswap_receipt_root.as_deref(),
            external_lane_export_root: header.external_lane_export_root.as_deref(),
            receipt_count: header.receipt_count,
            block_hash: header.block_hash.as_str(),
            receipt_ids: &block.receipt_ids,
            fastpay_pre_state_effects: &block.fastpay_pre_state_effects,
        };
        let encoded = serde_json::to_vec(&payload).map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.tx_finality.v3", &encoded));
    }
    if block.fastpay_pre_state_effects.is_empty() {
        let encoded = serde_json::to_vec(&(
            chain_id,
            genesis_hash_hex,
            protocol_version,
            receipt,
            receipt_index,
            &block.header,
            &block.receipt_ids,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.tx_finality.v1", &encoded));
    }
    let encoded = serde_json::to_vec(&(
        chain_id,
        genesis_hash_hex,
        protocol_version,
        receipt,
        receipt_index,
        &block.header,
        &block.receipt_ids,
        &block.fastpay_pre_state_effects,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.tx_finality.v2", &encoded))
}

pub(super) fn validate_finality_tx_id(tx_id: &str) -> io::Result<()> {
    if tx_id.len() != 96
        || !tx_id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "tx_id must be 96 lowercase hex characters",
        ));
    }
    Ok(())
}

pub(super) fn block_certificate(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    validator_keys: &ValidatorKeyFile,
    validators: &[String],
) -> io::Result<(String, BlockCertificate)> {
    let quorum = block_certificate_quorum(validators)?;
    let registry = validator_registry_from_keys_for_validators(validator_keys, validators)?;
    let registry_root = validator_registry_root(&registry, validators)?;
    let votes = validators
        .iter()
        .map(|validator| {
            let key_record = validator_key_record(validator_keys, validator)?;
            let message =
                block_certificate_vote_message(genesis, evidence, validator, true, &registry_root)?;
            let private_key =
                Zeroizing::new(hex_to_bytes(&key_record.private_key_hex).map_err(invalid_data)?);
            let scheme = genesis
                .validator_scheme(&key_record.algorithm_id)
                .map_err(invalid_data)?;
            let signature = if genesis.validator_profile.is_some() {
                postfiat_crypto_provider::signature::sign(
                    scheme,
                    &private_key,
                    BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                    &message,
                )
                .map_err(invalid_data)?
            } else {
                let signature_seed = block_certificate_signature_seed(&message)?;
                ml_dsa_65_sign_with_context_seed(
                    &private_key,
                    &message,
                    BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
                    &signature_seed,
                )
                .map_err(invalid_data)?
                .to_vec()
            };
            Ok(BlockCertificateVote {
                vote_id: block_certificate_vote_id(&message),
                validator: validator.clone(),
                accept: true,
                algorithm_id: key_record.algorithm_id.clone(),
                registry_root: registry_root.clone(),
                public_key_hex: String::new(),
                signature_hex: bytes_to_hex(&signature),
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let certificate = BlockCertificate {
        validators: validators.to_vec(),
        quorum,
        votes: block_votes_for_height(genesis, evidence.height, &registry_root, validators, votes)?,
        registry_root,
    };
    let certificate_id = block_certificate_id(genesis, evidence, &certificate)?;
    Ok((certificate_id, certificate))
}

pub(super) fn verify_external_block_certificate(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate_file: &BlockCertificateFile,
    expected_proposal_hash: Option<&str>,
    validator_registry: &ValidatorRegistry,
    expected_validators: &[String],
) -> io::Result<(String, BlockCertificate)> {
    verify_external_block_certificate_timed(
        genesis,
        evidence,
        certificate_file,
        expected_proposal_hash,
        validator_registry,
        expected_validators,
        None,
    )
}

pub(super) fn verify_external_block_certificate_timed(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate_file: &BlockCertificateFile,
    expected_proposal_hash: Option<&str>,
    validator_registry: &ValidatorRegistry,
    expected_validators: &[String],
    mut timings: Option<&mut ApplyBatchPrepareTimingReport>,
) -> io::Result<(String, BlockCertificate)> {
    let stage_start = std::time::Instant::now();
    if certificate_file.schema != BLOCK_CERTIFICATE_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported block certificate schema `{}`",
                certificate_file.schema
            ),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if certificate_file.chain_id != genesis.chain_id
        || certificate_file.genesis_hash != expected_genesis_hash
        || certificate_file.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate chain domain mismatch",
        ));
    }
    if certificate_file.block_height != evidence.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "external block certificate height {} does not match block {}",
                certificate_file.block_height, evidence.height
            ),
        ));
    }
    if certificate_file.view != evidence.view || certificate_file.proposer != evidence.proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate ordering metadata mismatch",
        ));
    }
    if certificate_file.fastpay_pre_state_effects != evidence.fastpay_pre_state_effects {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate FastPay pre-state evidence mismatch",
        ));
    }
    if certificate_file.proposal_hash.as_deref() != expected_proposal_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate proposal hash mismatch",
        ));
    }
    if certificate_file.certificate.validators != expected_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate validator set mismatch",
        ));
    }
    let expected_quorum = block_certificate_quorum(expected_validators)?;
    if certificate_file.certificate.quorum != expected_quorum
        || certificate_file.certificate.votes.len() < expected_quorum
        || certificate_file.certificate.votes.len() > expected_validators.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate quorum mismatch",
        ));
    }
    if let Some(timings) = &mut timings {
        timings.certificate_structural_ms = apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    if genesis.validator_profile.is_some() {
        compact::check_precommit_reference(
            &certificate_file.certificate,
            &certificate_file.certificate_id,
            certificate_file.consensus_v2_commit.as_ref(),
            validator_registry,
            expected_validators,
        )?;
    } else {
        let votes = resolve_block_votes(
            genesis,
            evidence,
            &certificate_file.certificate,
            validator_registry,
            expected_validators,
        )?;
        validate_block_certificate_vote_set(
            &votes,
            expected_validators,
            "external block certificate",
        )?;
        if let Some(timings) = &mut timings {
            timings.certificate_vote_set_ms = apply_batch_elapsed_ms(stage_start);
        }

        let stage_start = std::time::Instant::now();
        let registry_root = certificate_registry_root(
            &certificate_file.certificate.registry_root,
            validator_registry,
            expected_validators,
            "external block certificate",
        )?;
        if let Some(timings) = &mut timings {
            timings.certificate_registry_root_ms = apply_batch_elapsed_ms(stage_start);
        }

        let stage_start = std::time::Instant::now();
        for vote in votes.iter() {
            verify_block_certificate_vote_for_evidence(
                genesis,
                evidence,
                validator_registry,
                vote,
                &vote.validator,
                &registry_root,
            )?;
        }
        if let Some(timings) = &mut timings {
            timings.certificate_vote_signature_ms = apply_batch_elapsed_ms(stage_start);
        }
    }
    let stage_start = std::time::Instant::now();
    let certificate_id = block_certificate_id(genesis, evidence, &certificate_file.certificate)?;
    if certificate_file.certificate_id != certificate_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "external block certificate id mismatch",
        ));
    }
    if let Some(timings) = &mut timings {
        timings.certificate_id_ms = apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    if let Some(block_hash_value) = certificate_file.block_hash.as_ref() {
        let expected_block_hash = expected_certificate_file_block_hash(
            genesis,
            evidence,
            &certificate_id,
            certificate_file,
        )?;
        if block_hash_value != &expected_block_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "external block certificate block hash mismatch",
            ));
        }
    }
    if let Some(timings) = &mut timings {
        timings.certificate_block_hash_ms = apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    let certificate = certificate_file.certificate.clone();
    if let Some(timings) = &mut timings {
        timings.certificate_clone_ms = apply_batch_elapsed_ms(stage_start);
    }
    Ok((certificate_id, certificate))
}

pub(super) fn verify_preverified_external_block_certificate_timed(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate_file: &BlockCertificateFile,
    expected_proposal_hash: Option<&str>,
    validator_registry: &ValidatorRegistry,
    expected_validators: &[String],
    mut timings: Option<&mut ApplyBatchPrepareTimingReport>,
) -> io::Result<(String, BlockCertificate)> {
    let stage_start = std::time::Instant::now();
    if certificate_file.schema != BLOCK_CERTIFICATE_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported block certificate schema `{}`",
                certificate_file.schema
            ),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if certificate_file.chain_id != genesis.chain_id
        || certificate_file.genesis_hash != expected_genesis_hash
        || certificate_file.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate chain domain mismatch",
        ));
    }
    if certificate_file.block_height != evidence.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "preverified block certificate height {} does not match block {}",
                certificate_file.block_height, evidence.height
            ),
        ));
    }
    if certificate_file.view != evidence.view || certificate_file.proposer != evidence.proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate ordering metadata mismatch",
        ));
    }
    if certificate_file.fastpay_pre_state_effects != evidence.fastpay_pre_state_effects {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate FastPay pre-state evidence mismatch",
        ));
    }
    if certificate_file.proposal_hash.as_deref() != expected_proposal_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate proposal hash mismatch",
        ));
    }
    if certificate_file.certificate.validators != expected_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate validator set mismatch",
        ));
    }
    let expected_quorum = block_certificate_quorum(expected_validators)?;
    if certificate_file.certificate.quorum != expected_quorum
        || certificate_file.certificate.votes.len() < expected_quorum
        || certificate_file.certificate.votes.len() > expected_validators.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "preverified block certificate quorum mismatch",
        ));
    }
    if let Some(timings) = &mut timings {
        timings.certificate_structural_ms = apply_batch_elapsed_ms(stage_start);
    }

    let certificate_id = if genesis.validator_profile.is_some() {
        let stage_start = std::time::Instant::now();
        compact::check_precommit_reference(
            &certificate_file.certificate,
            &certificate_file.certificate_id,
            certificate_file.consensus_v2_commit.as_ref(),
            validator_registry,
            expected_validators,
        )?;
        if let Some(timings) = &mut timings {
            timings.certificate_vote_set_ms = apply_batch_elapsed_ms(stage_start);
        }
        let stage_start = std::time::Instant::now();
        let id = block_certificate_id(genesis, evidence, &certificate_file.certificate)?;
        if certificate_file.certificate_id != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preverified block certificate id mismatch",
            ));
        }
        if let Some(timings) = &mut timings {
            timings.certificate_id_ms = apply_batch_elapsed_ms(stage_start);
        }
        id
    } else if genesis.compact_votes_at(evidence.height) {
        let postfiat_types::CertificateVotes::Compact { vote_set } =
            &certificate_file.certificate.votes
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block certificate format differs from activation height",
            ));
        };
        let stage_start = std::time::Instant::now();
        let registry_root = certificate_registry_root(
            &certificate_file.certificate.registry_root,
            validator_registry,
            expected_validators,
            "preverified block certificate",
        )?;
        if let Some(timings) = &mut timings {
            timings.certificate_registry_root_ms = apply_batch_elapsed_ms(stage_start);
        }
        let stage_start = std::time::Instant::now();
        vote_set
            .check_slot(
                postfiat_types::compact_vote::CompactVoteSetKind::BlockCertificate,
                &registry_root,
                expected_validators,
            )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for vote in &vote_set.votes {
            let name = &expected_validators[usize::from(vote.signer_position)];
            let record = validator_registry_record(validator_registry, name)?;
            if genesis.validator_scheme(&record.algorithm_id).is_err()
                || vote.scheme.algorithm_id() != record.algorithm_id
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "preverified compact block vote scheme differs from registry",
                ));
            }
        }
        if let Some(timings) = &mut timings {
            timings.certificate_vote_set_ms = apply_batch_elapsed_ms(stage_start);
        }
        let stage_start = std::time::Instant::now();
        let id = block_certificate_id(genesis, evidence, &certificate_file.certificate)?;
        if certificate_file.certificate_id != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preverified block certificate id mismatch",
            ));
        }
        if let Some(timings) = &mut timings {
            timings.certificate_id_ms = apply_batch_elapsed_ms(stage_start);
        }
        id
    } else {
        let votes = certificate_file.certificate.votes.legacy().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected compact block certificate",
            )
        })?;
        let stage_start = std::time::Instant::now();
        validate_block_certificate_vote_set(
            votes,
            expected_validators,
            "preverified block certificate",
        )?;
        if let Some(timings) = &mut timings {
            timings.certificate_vote_set_ms = apply_batch_elapsed_ms(stage_start);
        }

        let stage_start = std::time::Instant::now();
        let registry_root = certificate_registry_root(
            &certificate_file.certificate.registry_root,
            validator_registry,
            expected_validators,
            "preverified block certificate",
        )?;
        for vote in votes {
            if vote.registry_root != registry_root {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "preverified block certificate vote registry root mismatch",
                ));
            }
        }
        if let Some(timings) = &mut timings {
            timings.certificate_registry_root_ms = apply_batch_elapsed_ms(stage_start);
        }

        let stage_start = std::time::Instant::now();
        let id = certificate_file.certificate_id.clone();
        if let Some(timings) = &mut timings {
            timings.certificate_id_ms = apply_batch_elapsed_ms(stage_start);
        }
        id
    };

    let stage_start = std::time::Instant::now();
    if let Some(block_hash_value) = certificate_file.block_hash.as_ref() {
        let expected_block_hash = expected_certificate_file_block_hash(
            genesis,
            evidence,
            &certificate_id,
            certificate_file,
        )?;
        if block_hash_value != &expected_block_hash {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preverified block certificate block hash mismatch",
            ));
        }
    }
    if let Some(timings) = &mut timings {
        timings.certificate_block_hash_ms = apply_batch_elapsed_ms(stage_start);
    }

    let stage_start = std::time::Instant::now();
    let certificate = certificate_file.certificate.clone();
    if let Some(timings) = &mut timings {
        timings.certificate_clone_ms = apply_batch_elapsed_ms(stage_start);
    }
    Ok((certificate_id, certificate))
}

pub(super) fn verify_block_certificate_evidence(
    genesis: &Genesis,
    block: &BlockRecord,
    validator_registry: &ValidatorRegistry,
    expected_validators: &[String],
) -> io::Result<()> {
    let expected_proposer =
        leader_for_view(expected_validators, block.header.height, block.header.view)
            .map_err(invalid_data)?;
    if block.header.proposer != expected_proposer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} proposer mismatch", block.header.height),
        ));
    }
    if block.header.certificate.validators != expected_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate validator set mismatch",
                block.header.height
            ),
        ));
    }
    let expected_quorum = block_certificate_quorum(expected_validators)?;
    if block.header.certificate.quorum != expected_quorum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} certificate quorum mismatch", block.header.height),
        ));
    }
    if block.header.certificate.votes.len() < expected_quorum
        || block.header.certificate.votes.len() > expected_validators.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate vote count mismatch",
                block.header.height
            ),
        ));
    }
    if genesis.validator_profile.is_some() {
        return compact::check_precommit_reference(
            &block.header.certificate,
            &block.header.certificate_id,
            block.header.consensus_v2_commit.as_ref(),
            validator_registry,
            expected_validators,
        );
    }
    let vote_set_context = format!("block {} certificate", block.header.height);
    let votes = resolve_block_votes(
        genesis,
        &BlockEvidence::from_block(block),
        &block.header.certificate,
        validator_registry,
        expected_validators,
    )?;
    validate_block_certificate_vote_set(&votes, expected_validators, &vote_set_context)?;
    let registry_root = certificate_registry_root_or_legacy(
        &block.header.certificate.registry_root,
        validator_registry,
        expected_validators,
        &vote_set_context,
    )?;
    for vote in votes.iter() {
        verify_block_certificate_vote(
            genesis,
            block,
            validator_registry,
            vote,
            &vote.validator,
            &registry_root,
        )?;
    }
    let block_evidence = BlockEvidence::from_block(block);
    let expected_certificate_id =
        block_certificate_id(genesis, &block_evidence, &block.header.certificate)?;
    if block.header.certificate_id != expected_certificate_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} certificate id mismatch", block.header.height),
        ));
    }
    Ok(())
}

pub(super) fn verify_block_certificate_vote(
    genesis: &Genesis,
    block: &BlockRecord,
    validator_registry: &ValidatorRegistry,
    vote: &BlockCertificateVote,
    expected_validator: &str,
    expected_registry_root: &str,
) -> io::Result<()> {
    let block_evidence = BlockEvidence::from_block(block);
    verify_block_certificate_vote_for_evidence(
        genesis,
        &block_evidence,
        validator_registry,
        vote,
        expected_validator,
        expected_registry_root,
    )
}

pub(super) fn verify_block_certificate_vote_for_evidence(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    validator_registry: &ValidatorRegistry,
    vote: &BlockCertificateVote,
    expected_validator: &str,
    expected_registry_root: &str,
) -> io::Result<()> {
    if vote.validator != expected_validator || !vote.accept {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} certificate vote mismatch", evidence.height),
        ));
    }
    if vote.registry_root != expected_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate vote registry root mismatch",
                evidence.height
            ),
        ));
    }
    let registry_record = validator_registry_record(validator_registry, expected_validator)?;
    if vote.algorithm_id != registry_record.algorithm_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate vote algorithm mismatch",
                evidence.height
            ),
        ));
    }
    if !vote.public_key_hex.is_empty() && vote.public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate vote public key mismatch",
                evidence.height
            ),
        ));
    }
    let message = block_certificate_vote_message(
        genesis,
        evidence,
        expected_validator,
        true,
        expected_registry_root,
    )?;
    let expected_vote_id = block_certificate_vote_id(&message);
    if vote.vote_id != expected_vote_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block {} certificate vote mismatch", evidence.height),
        ));
    }
    let public_key = hex_to_bytes(&registry_record.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(&vote.signature_hex).map_err(invalid_data)?;
    let verified = if genesis.compact_votes_at(evidence.height) {
        use postfiat_crypto_provider::signature::verify;
        let scheme = genesis
            .validator_scheme(&registry_record.algorithm_id)
            .map_err(invalid_data)?;
        verify(
            scheme,
            &public_key,
            BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
            &message,
            &signature,
        )
        .is_ok()
    } else {
        ml_dsa_65_verify_with_context(
            &public_key,
            &message,
            &signature,
            BLOCK_CERTIFICATE_SIGNATURE_CONTEXT,
        )
    };
    if !verified {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "block {} certificate vote signature mismatch",
                evidence.height
            ),
        ));
    }
    Ok(())
}

pub(super) fn verify_block_timeout_vote_for_target(
    genesis: &Genesis,
    block_height: u64,
    view: u64,
    validator_registry: &ValidatorRegistry,
    vote: &BlockTimeoutVote,
    expected_validator: &str,
    expected_registry_root: &str,
) -> io::Result<()> {
    if vote.validator != expected_validator {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote validator mismatch for `{expected_validator}`"),
        ));
    }
    if vote.high_qc_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout vote high_qc_id must be nonempty",
        ));
    }
    if vote.registry_root != expected_registry_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote `{expected_validator}` registry root mismatch"),
        ));
    }
    let registry_record = validator_registry_record(validator_registry, expected_validator)?;
    if vote.algorithm_id != registry_record.algorithm_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote `{expected_validator}` algorithm mismatch"),
        ));
    }
    if !vote.public_key_hex.is_empty() && vote.public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote `{expected_validator}` public key mismatch"),
        ));
    }
    let message = block_timeout_vote_message(
        genesis,
        block_height,
        view,
        &vote.high_qc_id,
        expected_validator,
        expected_registry_root,
    )?;
    let expected_vote_id = block_timeout_vote_id(&message);
    if vote.vote_id != expected_vote_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote `{expected_validator}` id mismatch"),
        ));
    }
    let public_key = hex_to_bytes(&registry_record.public_key_hex).map_err(invalid_data)?;
    let signature = hex_to_bytes(&vote.signature_hex).map_err(invalid_data)?;
    let scheme = genesis
        .validator_scheme(&registry_record.algorithm_id)
        .map_err(invalid_data)?;
    if postfiat_crypto_provider::signature::verify(
        scheme,
        &public_key,
        BLOCK_TIMEOUT_SIGNATURE_CONTEXT,
        &message,
        &signature,
    )
    .is_err()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("block timeout vote `{expected_validator}` signature mismatch"),
        ));
    }
    Ok(())
}

pub(super) fn verify_block_timeout_certificate_material(
    genesis: &Genesis,
    validator_registry: &ValidatorRegistry,
    expected_validators: &[String],
    certificate_file: &BlockTimeoutCertificateFile,
) -> io::Result<()> {
    if certificate_file.schema != BLOCK_TIMEOUT_CERTIFICATE_FILE_SCHEMA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported block timeout certificate schema `{}`",
                certificate_file.schema
            ),
        ));
    }
    let expected_genesis_hash = genesis_hash(genesis);
    if certificate_file.chain_id != genesis.chain_id
        || certificate_file.genesis_hash != expected_genesis_hash
        || certificate_file.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate chain domain mismatch",
        ));
    }
    if certificate_file.block_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate height must be positive",
        ));
    }
    if certificate_file.certificate.validators != expected_validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate validator set mismatch",
        ));
    }
    let expected_quorum = block_certificate_quorum(expected_validators)?;
    if genesis.validator_profile.is_some() && certificate_file.certificate.votes.is_empty() {
        let timeout = certificate_file
            .consensus_v2_certificate
            .as_ref()
            .ok_or_else(|| invalid_data("missing profile timeout certificate"))?;
        if !consensus_v2_active_at(genesis, certificate_file.block_height)
            || !matches!(timeout.votes, postfiat_types::TimeoutVotes::Compact { .. })
            || timeout.phase != postfiat_types::ConsensusV2Phase::Precommit
            || timeout.validators != expected_validators
            || timeout.quorum != expected_quorum
            || certificate_file.certificate.quorum != timeout.quorum
            || certificate_file.certificate.registry_root != timeout.domain.committee_root
            || certificate_file.certificate.high_qc_id
                != timeout
                    .high_qc
                    .as_ref()
                    .map(|qc| qc.certificate_id.as_str())
                    .unwrap_or("")
            || !certificate_file.hotstuff_certificate_id.is_empty()
            || certificate_file.certificate_id != timeout.certificate_id
            || certificate_file.consensus_v2_high_qcs.len() > expected_validators.len()
        {
            return Err(invalid_data(
                "profile timeout header differs from its certificate",
            ));
        }
        // Callers next verify the v2 signatures against the local height's committee.
        return Ok(());
    }
    if certificate_file.certificate.quorum != expected_quorum
        || certificate_file.certificate.votes.len() < expected_quorum
        || certificate_file.certificate.votes.len() > expected_validators.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate quorum mismatch",
        ));
    }
    validate_block_timeout_vote_set(
        &certificate_file.certificate.votes,
        expected_validators,
        "block timeout certificate",
    )?;
    let expected_high_qc_id = certificate_file
        .certificate
        .votes
        .iter()
        .map(|vote| vote.high_qc_id.clone())
        .max()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "block timeout certificate has no votes",
            )
        })?;
    if certificate_file.certificate.high_qc_id != expected_high_qc_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate high_qc mismatch",
        ));
    }
    let registry_root = certificate_registry_root(
        &certificate_file.certificate.registry_root,
        validator_registry,
        expected_validators,
        "block timeout certificate",
    )?;
    for vote in &certificate_file.certificate.votes {
        verify_block_timeout_vote_for_target(
            genesis,
            certificate_file.block_height,
            certificate_file.view,
            validator_registry,
            vote,
            &vote.validator,
            &registry_root,
        )?;
    }
    let expected_hotstuff_certificate_id = verify_hotstuff_timeout_certificate(
        genesis,
        expected_validators,
        certificate_file.block_height,
        certificate_file.view,
        &certificate_file.certificate.votes,
    )?;
    if certificate_file.hotstuff_certificate_id != expected_hotstuff_certificate_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate hotstuff id mismatch",
        ));
    }
    let expected_certificate_id = block_timeout_certificate_id(
        genesis,
        certificate_file.block_height,
        certificate_file.view,
        &certificate_file.hotstuff_certificate_id,
        &certificate_file.certificate,
    )?;
    if certificate_file.certificate_id != expected_certificate_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout certificate id mismatch",
        ));
    }
    Ok(())
}

/// The numbered set `validator-0 … validator-{n-1}`, in text order: the one
/// order every validator list is checked and sorted in (here, in the consensus
/// validator set and in the wallet proxy). Up to ten validators this is also
/// number order; above ten, `validator-10` comes before `validator-2`.
pub(super) fn local_validator_ids(validator_count: u32) -> io::Result<Vec<String>> {
    if validator_count == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block certificate validator count must be positive",
        ));
    }
    let mut validators = (0..validator_count)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    validators.sort();
    Ok(validators)
}

pub fn active_validator_ids_for_node(options: NodeOptions) -> io::Result<Vec<String>> {
    let store = NodeStore::new(&options.data_dir);
    let governance = store.read_governance()?;
    active_validator_ids(&governance)
}

/// Active validator ids that certify the block at `block_height`: the
/// committed set with every validator registry update due at that height
/// applied, exactly as voters and block replay derive it.
pub fn active_validator_ids_for_block(
    data_dir: &Path,
    block_height: u64,
) -> io::Result<Vec<String>> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let (governance, _) = validator_set_state_for_block(&store, &genesis, block_height)?;
    active_validator_ids(&governance)
}

pub(super) fn active_validator_ids(governance: &GovernanceState) -> io::Result<Vec<String>> {
    if governance.active_validators.is_empty() {
        return local_validator_ids(governance.active_validator_count);
    }
    validate_active_validator_ids(
        &governance.active_validators,
        "governance active validators",
    )?;
    if governance.active_validators.len() != governance.active_validator_count as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance active validator count does not match active validator list",
        ));
    }
    Ok(governance.active_validators.clone())
}

pub(super) fn set_active_validator_ids(
    governance: &mut GovernanceState,
    validators: Vec<String>,
) -> io::Result<()> {
    validate_active_validator_ids(&validators, "governance active validators")?;
    let validator_count = u32::try_from(validators.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "governance active validator list exceeds u32",
        )
    })?;
    governance.active_validator_count = validator_count;
    if validators == local_validator_ids(validator_count)? {
        governance.active_validators.clear();
    } else {
        governance.active_validators = validators;
    }
    Ok(())
}

pub(super) fn validate_active_validator_ids(
    validators: &[String],
    context: &str,
) -> io::Result<()> {
    if validators.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} must be nonempty"),
        ));
    }
    let mut sorted = validators.to_vec();
    sorted.sort();
    sorted.dedup();
    if sorted != validators {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} must be sorted unique"),
        ));
    }
    Ok(())
}

pub(super) fn block_certificate_quorum(validators: &[String]) -> io::Result<usize> {
    bft_quorum_threshold(validators.len()).map_err(invalid_data)
}

pub(super) fn certificate_registry_root_or_legacy(
    certificate_root: &str,
    registry: &ValidatorRegistry,
    expected_validators: &[String],
    context: &str,
) -> io::Result<String> {
    if certificate_root.is_empty() {
        return Ok(String::new());
    }
    let expected_root = validator_registry_root(registry, expected_validators)?;
    if certificate_root != expected_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} registry root mismatch"),
        ));
    }
    Ok(expected_root)
}

pub(super) fn certificate_registry_root(
    certificate_root: &str,
    registry: &ValidatorRegistry,
    expected_validators: &[String],
    context: &str,
) -> io::Result<String> {
    if certificate_root.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{context} registry root is required"),
        ));
    }
    certificate_registry_root_or_legacy(certificate_root, registry, expected_validators, context)
}

pub(super) fn validate_block_certificate_vote_set(
    votes: &[BlockCertificateVote],
    expected_validators: &[String],
    context: &str,
) -> io::Result<()> {
    let mut seen_validators = HashSet::new();
    let mut last_validator_index = None;
    for vote in votes {
        let validator_index = expected_validators
            .iter()
            .position(|validator| validator == &vote.validator)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{context} unexpected vote validator"),
                )
            })?;
        if !seen_validators.insert(vote.validator.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{context} duplicate vote validator"),
            ));
        }
        if last_validator_index.is_some_and(|last_index| validator_index <= last_index) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{context} vote validator order mismatch"),
            ));
        }
        last_validator_index = Some(validator_index);
    }
    Ok(())
}

pub(super) fn validate_block_timeout_vote_set(
    votes: &[BlockTimeoutVote],
    expected_validators: &[String],
    context: &str,
) -> io::Result<()> {
    let mut seen_validators = HashSet::new();
    let mut last_validator_index = None;
    for vote in votes {
        let validator_index = expected_validators
            .iter()
            .position(|validator| validator == &vote.validator)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{context} unexpected timeout vote validator"),
                )
            })?;
        if !seen_validators.insert(vote.validator.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{context} duplicate timeout vote validator"),
            ));
        }
        if last_validator_index.is_some_and(|last_index| validator_index <= last_index) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{context} timeout vote validator order mismatch"),
            ));
        }
        last_validator_index = Some(validator_index);
    }
    Ok(())
}

pub(super) fn block_proposal_signature_message(
    proposal: &BlockProposalFile,
) -> io::Result<Vec<u8>> {
    if let Some(time_and_late_votes_root) = postfiat_types::block_time_and_late_votes_root_for(
        proposal.block_time_ms,
        &proposal.late_votes,
    ) {
        return serde_json::to_vec(&(
            "postfiat.block_proposal.signature-message.v6",
            proposal.chain_id.as_str(),
            proposal.genesis_hash.as_str(),
            proposal.protocol_version,
            proposal.block_height,
            proposal.view,
            proposal.parent_hash.as_str(),
            proposal.proposer.as_str(),
            proposal.batch_kind.as_str(),
            proposal.batch_id.as_str(),
            proposal.payload_hash.as_str(),
            proposal.state_root.as_str(),
            (
                proposal.bridge_exit_root.as_deref(),
                proposal.pftl_uniswap_receipt_root.as_deref(),
                proposal.external_lane_export_root.as_deref(),
                time_and_late_votes_root.as_str(),
            ),
            proposal.receipt_ids.as_slice(),
            proposal.fastpay_pre_state_effects.as_slice(),
        ))
        .map_err(invalid_data);
    }
    if let Some(external_lane_export_root) = proposal.external_lane_export_root.as_deref() {
        return serde_json::to_vec(&(
            "postfiat.block_proposal.signature-message.v5",
            proposal.chain_id.as_str(),
            proposal.genesis_hash.as_str(),
            proposal.protocol_version,
            proposal.block_height,
            proposal.view,
            proposal.parent_hash.as_str(),
            proposal.proposer.as_str(),
            proposal.batch_kind.as_str(),
            proposal.batch_id.as_str(),
            proposal.payload_hash.as_str(),
            proposal.state_root.as_str(),
            (
                proposal.bridge_exit_root.as_deref(),
                proposal.pftl_uniswap_receipt_root.as_deref(),
                external_lane_export_root,
            ),
            proposal.receipt_ids.as_slice(),
            proposal.fastpay_pre_state_effects.as_slice(),
        ))
        .map_err(invalid_data);
    }
    if let Some(pftl_uniswap_receipt_root) = proposal.pftl_uniswap_receipt_root.as_deref() {
        return serde_json::to_vec(&(
            "postfiat.block_proposal.signature-message.v4",
            proposal.chain_id.as_str(),
            proposal.genesis_hash.as_str(),
            proposal.protocol_version,
            proposal.block_height,
            proposal.view,
            proposal.parent_hash.as_str(),
            proposal.proposer.as_str(),
            proposal.batch_kind.as_str(),
            proposal.batch_id.as_str(),
            proposal.payload_hash.as_str(),
            proposal.state_root.as_str(),
            proposal.bridge_exit_root.as_deref(),
            pftl_uniswap_receipt_root,
            proposal.receipt_ids.as_slice(),
            proposal.fastpay_pre_state_effects.as_slice(),
        ))
        .map_err(invalid_data);
    }
    if let Some(bridge_exit_root) = proposal.bridge_exit_root.as_deref() {
        return serde_json::to_vec(&(
            "postfiat.block_proposal.signature-message.v3",
            proposal.chain_id.as_str(),
            proposal.genesis_hash.as_str(),
            proposal.protocol_version,
            proposal.block_height,
            proposal.view,
            proposal.parent_hash.as_str(),
            proposal.proposer.as_str(),
            proposal.batch_kind.as_str(),
            proposal.batch_id.as_str(),
            proposal.payload_hash.as_str(),
            proposal.state_root.as_str(),
            bridge_exit_root,
            proposal.receipt_ids.as_slice(),
            proposal.fastpay_pre_state_effects.as_slice(),
        ))
        .map_err(invalid_data);
    }
    if !proposal.fastpay_pre_state_effects.is_empty() {
        return serde_json::to_vec(&(
            "postfiat.block_proposal.signature-message.v2",
            proposal.chain_id.as_str(),
            proposal.genesis_hash.as_str(),
            proposal.protocol_version,
            proposal.block_height,
            proposal.view,
            proposal.parent_hash.as_str(),
            proposal.proposer.as_str(),
            proposal.batch_kind.as_str(),
            proposal.batch_id.as_str(),
            proposal.payload_hash.as_str(),
            proposal.state_root.as_str(),
            proposal.receipt_ids.as_slice(),
            proposal.fastpay_pre_state_effects.as_slice(),
        ))
        .map_err(invalid_data);
    }
    serde_json::to_vec(&(
        proposal.chain_id.as_str(),
        proposal.genesis_hash.as_str(),
        proposal.protocol_version,
        proposal.block_height,
        proposal.view,
        proposal.parent_hash.as_str(),
        proposal.proposer.as_str(),
        proposal.batch_kind.as_str(),
        proposal.batch_id.as_str(),
        proposal.payload_hash.as_str(),
        proposal.state_root.as_str(),
        proposal.receipt_ids.as_slice(),
    ))
    .map_err(invalid_data)
}

pub(super) fn block_certificate_vote_message(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    validator: &str,
    accept: bool,
    registry_root: &str,
) -> io::Result<Vec<u8>> {
    if let Some(time_and_late_votes_root) = evidence.time_and_late_votes_root.as_deref() {
        return serde_json::to_vec(&(
            "postfiat.block_certificate_vote.message.v6",
            (
                genesis.chain_id.as_str(),
                genesis_hash(genesis),
                genesis.protocol_version,
                registry_root,
                evidence.height,
                evidence.view,
                evidence.parent_hash,
                evidence.proposer,
                evidence.batch_kind,
                evidence.batch_id,
                evidence.state_root,
                evidence.bridge_exit_root,
                evidence.pftl_uniswap_receipt_root,
                evidence.external_lane_export_root,
                time_and_late_votes_root,
            ),
            (
                evidence.receipt_ids,
                evidence.fastpay_pre_state_effects,
                validator,
                accept,
            ),
        ))
        .map_err(invalid_data);
    }
    if let Some(external_lane_export_root) = evidence.external_lane_export_root {
        return serde_json::to_vec(&(
            "postfiat.block_certificate_vote.message.v5",
            (
                genesis.chain_id.as_str(),
                genesis_hash(genesis),
                genesis.protocol_version,
                registry_root,
                evidence.height,
                evidence.view,
                evidence.parent_hash,
                evidence.proposer,
                evidence.batch_kind,
                evidence.batch_id,
                evidence.state_root,
                evidence.bridge_exit_root,
                evidence.pftl_uniswap_receipt_root,
                external_lane_export_root,
            ),
            (
                evidence.receipt_ids,
                evidence.fastpay_pre_state_effects,
                validator,
                accept,
            ),
        ))
        .map_err(invalid_data);
    }
    if let Some(pftl_uniswap_receipt_root) = evidence.pftl_uniswap_receipt_root {
        return serde_json::to_vec(&(
            "postfiat.block_certificate_vote.message.v4",
            (
                genesis.chain_id.as_str(),
                genesis_hash(genesis),
                genesis.protocol_version,
                registry_root,
                evidence.height,
                evidence.view,
                evidence.parent_hash,
                evidence.proposer,
                evidence.batch_kind,
                evidence.batch_id,
                evidence.state_root,
                evidence.bridge_exit_root,
                pftl_uniswap_receipt_root,
            ),
            (
                evidence.receipt_ids,
                evidence.fastpay_pre_state_effects,
                validator,
                accept,
            ),
        ))
        .map_err(invalid_data);
    }
    if let Some(bridge_exit_root) = evidence.bridge_exit_root {
        return serde_json::to_vec(&(
            "postfiat.block_certificate_vote.message.v3",
            (
                genesis.chain_id.as_str(),
                genesis_hash(genesis),
                genesis.protocol_version,
                registry_root,
                evidence.height,
                evidence.view,
                evidence.parent_hash,
                evidence.proposer,
                evidence.batch_kind,
                evidence.batch_id,
                evidence.state_root,
                bridge_exit_root,
            ),
            (
                evidence.receipt_ids,
                evidence.fastpay_pre_state_effects,
                validator,
                accept,
            ),
        ))
        .map_err(invalid_data);
    }
    if !evidence.fastpay_pre_state_effects.is_empty() {
        return serde_json::to_vec(&(
            "postfiat.block_certificate_vote.message.v2",
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            registry_root,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.receipt_ids,
            evidence.fastpay_pre_state_effects,
            validator,
            accept,
        ))
        .map_err(invalid_data);
    }
    if registry_root.is_empty() {
        return serde_json::to_vec(&(
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.receipt_ids,
            validator,
            accept,
        ))
        .map_err(invalid_data);
    }
    serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        registry_root,
        evidence.height,
        evidence.view,
        evidence.parent_hash,
        evidence.proposer,
        evidence.batch_kind,
        evidence.batch_id,
        evidence.state_root,
        evidence.receipt_ids,
        validator,
        accept,
    ))
    .map_err(invalid_data)
}

pub(super) fn block_timeout_vote_message(
    genesis: &Genesis,
    block_height: u64,
    view: u64,
    high_qc_id: &str,
    validator: &str,
    registry_root: &str,
) -> io::Result<Vec<u8>> {
    if registry_root.is_empty() {
        return serde_json::to_vec(&(
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            block_height,
            view,
            high_qc_id,
            validator,
        ))
        .map_err(invalid_data);
    }
    serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        registry_root,
        block_height,
        view,
        high_qc_id,
        validator,
    ))
    .map_err(invalid_data)
}

pub(super) fn block_certificate_vote_id(message: &[u8]) -> String {
    hash_hex("postfiat.block_certificate_vote.local.v1", message)
}

pub(super) fn block_timeout_vote_id(message: &[u8]) -> String {
    hash_hex("postfiat.block_timeout_vote.local.v1", message)
}

pub(super) fn block_proposal_signature_seed(message: &[u8]) -> io::Result<[u8; 32]> {
    let digest = hash_bytes("postfiat.block_proposal.signature_seed.v1", message);
    digest[..32].try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "block proposal signature seed length mismatch",
        )
    })
}

pub(super) fn block_certificate_signature_seed(message: &[u8]) -> io::Result<[u8; 32]> {
    let digest = hash_bytes("postfiat.block_certificate.signature_seed.v1", message);
    digest[..32].try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "block certificate signature seed length mismatch",
        )
    })
}

pub(super) fn block_timeout_signature_seed(message: &[u8]) -> io::Result<[u8; 32]> {
    let digest = hash_bytes("postfiat.block_timeout.signature_seed.v1", message);
    digest[..32].try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "block timeout signature seed length mismatch",
        )
    })
}

pub(super) fn block_certificate_id(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate: &BlockCertificate,
) -> io::Result<String> {
    if genesis.validator_profile.is_some() {
        return match &certificate.votes {
            postfiat_types::CertificateVotes::Precommit { precommit } => {
                Ok(precommit.certificate_id.clone())
            }
            _ => Err(invalid_data("profile block requires a precommit reference")),
        };
    }
    let votes = match &certificate.votes {
        postfiat_types::CertificateVotes::Compact { vote_set }
            if genesis.compact_votes_at(evidence.height) =>
        {
            return compact_block_certificate_id(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
                evidence,
                certificate,
                vote_set,
            )
        }
        postfiat_types::CertificateVotes::Legacy { votes }
            if !genesis.compact_votes_at(evidence.height) =>
        {
            votes
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "block certificate format differs from activation height",
            ))
        }
    };
    if !evidence.fastpay_pre_state_effects.is_empty() {
        let encoded = serde_json::to_vec(&(
            "postfiat.block_certificate.v4",
            (
                genesis.chain_id.as_str(),
                genesis_hash(genesis),
                genesis.protocol_version,
                certificate.registry_root.as_str(),
            ),
            (
                evidence.height,
                evidence.view,
                evidence.parent_hash,
                evidence.proposer,
                evidence.batch_kind,
                evidence.batch_id,
                evidence.state_root,
                evidence.receipt_ids,
                evidence.fastpay_pre_state_effects,
            ),
            (&certificate.validators, certificate.quorum, votes),
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_certificate.local.v4", &encoded));
    }
    if certificate.registry_root.is_empty() {
        let encoded = serde_json::to_vec(&(
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.receipt_ids,
            &certificate.validators,
            certificate.quorum,
            votes,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex("postfiat.block_certificate.local.v2", &encoded));
    }
    let encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        certificate.registry_root.as_str(),
        evidence.height,
        evidence.view,
        evidence.parent_hash,
        evidence.proposer,
        evidence.batch_kind,
        evidence.batch_id,
        evidence.state_root,
        evidence.receipt_ids,
        &certificate.validators,
        certificate.quorum,
        votes,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.block_certificate.local.v3", &encoded))
}

pub(super) fn block_timeout_certificate_id(
    genesis: &Genesis,
    block_height: u64,
    view: u64,
    hotstuff_certificate_id: &str,
    certificate: &BlockTimeoutCertificate,
) -> io::Result<String> {
    if certificate.registry_root.is_empty() {
        let encoded = serde_json::to_vec(&(
            genesis.chain_id.as_str(),
            genesis_hash(genesis),
            genesis.protocol_version,
            block_height,
            view,
            hotstuff_certificate_id,
            &certificate.validators,
            certificate.quorum,
            certificate.high_qc_id.as_str(),
            &certificate.votes,
        ))
        .map_err(invalid_data)?;
        return Ok(hash_hex(
            "postfiat.block_timeout_certificate.local.v1",
            &encoded,
        ));
    }
    let encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash(genesis),
        genesis.protocol_version,
        certificate.registry_root.as_str(),
        block_height,
        view,
        hotstuff_certificate_id,
        &certificate.validators,
        certificate.quorum,
        certificate.high_qc_id.as_str(),
        &certificate.votes,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex(
        "postfiat.block_timeout_certificate.local.v2",
        &encoded,
    ))
}

pub(super) fn verify_hotstuff_timeout_certificate(
    genesis: &Genesis,
    validators: &[String],
    block_height: u64,
    view: u64,
    votes: &[BlockTimeoutVote],
) -> io::Result<String> {
    let domain = ConsensusDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
    };
    let validator_set = ValidatorSet::try_new(validators.to_vec()).map_err(invalid_data)?;
    let timeout_votes = votes
        .iter()
        .map(|vote| {
            TimeoutVote::new(
                &domain,
                block_height,
                view,
                vote.high_qc_id.clone(),
                vote.validator.clone(),
            )
            .map_err(invalid_data)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let certificate = certify_timeout(&domain, &validator_set, block_height, view, timeout_votes)
        .map_err(invalid_data)?;
    verify_timeout_certificate(&domain, &validator_set, &certificate).map_err(invalid_data)?;
    Ok(certificate.certificate_id)
}

pub(super) fn write_batch_file(path: &Path, batch: &TransactionBatch) -> io::Result<()> {
    let mut json = Vec::new();
    write_batch_json(&mut json, batch)?;
    atomic_write(path, json)
}

fn write_batch_json(mut out: impl io::Write, batch: &TransactionBatch) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut out, batch).map_err(invalid_data)?;
    out.write_all(b"\n")
}

/// Count the batch file as one JSON string, including its quotes and final LF.
/// Pretty JSON never contains raw controls other than line breaks.
pub(super) fn written_batch_bytes(batch: &TransactionBatch, limit: usize) -> io::Result<usize> {
    struct Counter(usize, usize);
    impl io::Write for Counter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            for byte in buf {
                self.0 += 1 + usize::from(matches!(byte, b'"' | b'\\' | b'\n'));
                if self.0 > self.1 {
                    return Err(io::ErrorKind::FileTooLarge.into());
                }
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Counter(2, limit);
    let result = write_batch_json(&mut count, batch);
    if count.0 <= limit {
        result?;
    }
    Ok(count.0)
}

pub(super) fn read_batch_file(path: &Path) -> io::Result<TransactionBatch> {
    read_json_file(path, "transaction batch")
}

#[cfg(test)]
pub(super) fn write_signed_transfer_file(path: &Path, transfer: &SignedTransfer) -> io::Result<()> {
    transfer
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let json = serde_json::to_string_pretty(transfer).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_signed_transfer_file(path: &Path) -> io::Result<SignedTransfer> {
    let transfer: SignedTransfer = read_json_file(path, "signed transfer")?;
    transfer
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(transfer)
}

fn check_pq_pool_owner(action: &ShieldedAction) -> io::Result<()> {
    // The PQ selector belongs only to its versioned action. An
    // authenticated operator uses the same namespace as a public caller.
    let pq_id = postfiat_types::pq_payment::POOL_ID;
    let wrong_pool = match action {
        ShieldedAction::AssetOrchardIngressV1(a) => a.pool_id == pq_id,
        ShieldedAction::AssetOrchardIngressV2(a) => a.pool_id == pq_id,
        ShieldedAction::AssetOrchardEgressV1(a) => a.pool_id == pq_id,
        ShieldedAction::AssetOrchardPrivateEgressV1(a) => a.pool_id == pq_id,
        ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(a) => a.pool_id == pq_id,
        ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(a) => a.pool_id == pq_id,
        ShieldedAction::ShieldedSwapV1(a) => {
            serde_json::from_str::<serde_json::Value>(&a.swap_json)
                .is_ok_and(|v| v["pool_id"].as_str() == Some(pq_id))
        }
        _ => false,
    };
    if wrong_pool {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "pq_pool_owner"));
    }
    Ok(())
}

pub(super) fn build_shielded_action_batch(
    genesis: &Genesis,
    actions: Vec<ShieldedAction>,
) -> io::Result<ShieldedActionBatch> {
    for action in &actions {
        check_pq_pool_owner(action)?;
    }
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.shielded_action_batch.v1",
        "shielded",
        &actions,
    )?;
    Ok(ShieldedActionBatch::new(batch_id, actions))
}

fn atomic_action_limit(actions: &[ShieldedAction]) -> usize {
    if actions
        .iter()
        .all(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
    {
        postfiat_types::PQ_REHEARSAL_PROOFS
    } else {
        3
    }
}

pub fn build_atomic_shielded_action_batch(
    genesis: &Genesis,
    actions: Vec<ShieldedAction>,
) -> io::Result<ShieldedActionBatch> {
    build_atomic_shielded_action_batch_for_quota(genesis, actions, PqBlockQuota::default())
}

pub fn build_atomic_shielded_action_batch_for_quota(
    genesis: &Genesis,
    actions: Vec<ShieldedAction>,
    quota: PqBlockQuota,
) -> io::Result<ShieldedActionBatch> {
    if actions.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic shielded batch requires at least one action",
        ));
    }
    let limit = if actions
        .iter()
        .all(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
    {
        quota.max_pq_proofs_per_block.min(16) as usize
    } else {
        3
    };
    if actions.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic shielded batch exceeds action limit (three ordinary or the effective PQ quota)",
        ));
    }
    for action in &actions {
        check_pq_pool_owner(action)?;
    }
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.shielded_action_batch.atomic.v2",
        "shielded",
        &actions,
    )?;
    Ok(ShieldedActionBatch::new_atomic(batch_id, actions))
}

pub(super) fn pq_account_limit(genesis: &Genesis) -> u64 {
    u64::from(genesis.account_verification_units.map_or(
        postfiat_types::root_accounts::DEFAULT_VERIFICATION_UNITS,
        |n| n.get(),
    ))
}
pub(super) fn quota_at(g: &Genesis, gov: &GovernanceState, h: u64) -> io::Result<PqBlockQuota> {
    let hash = genesis_hash(g);
    if gov.pq_quota_active_at(&g.chain_id, &hash, g.protocol_version, h) {
        gov.pq_block_quota_at(&g.chain_id, &hash, g.protocol_version, h)
            .map_err(invalid_data)
    } else {
        Ok(Default::default())
    }
}
pub(super) fn active_pq(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
) -> bool {
    b.actions
        .iter()
        .any(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
        && gov.pq_quota_active_at(&g.chain_id, &genesis_hash(g), g.protocol_version, h)
}

pub(super) fn check_pq_block_with_pricing(
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
    batches: &[ShieldedActionBatch],
    pricing_state: Option<&PqPricingState>,
    effects_encoded_bytes: u64,
    anchored_effects_work: u64,
    active_validator_count: u64,
) -> io::Result<PqBlockMeter> {
    use postfiat_execution::pq_proof_quota::*;
    let hash = genesis_hash(genesis);
    if !governance.pq_quota_active_at(&genesis.chain_id, &hash, genesis.protocol_version, height) {
        check_legacy_pq_block(genesis, governance, height, batches)?;
        return Ok(Default::default());
    }
    let view = PqValidationView {
        genesis,
        genesis_hash: &hash,
        governance,
        candidate_height: height,
        active_validator_count,
        effects_encoded_bytes,
        anchored_effects_work,
        account_work_limit: pq_account_limit(genesis),
        pricing_state,
    };
    let meter = check_pq_block_v1(&view, batches).map_err(invalid_data)?;
    if meter.proofs == 0 {
        for a in batches.iter().flat_map(|b| &b.actions) {
            check_pq_pool_owner(a)?
        }
    }
    Ok(meter)
}
/// Compatibility path for legacy batches and the pricing activation block.
/// Later priced PQ payments require authenticated parent pages. Call
/// check_pq_candidate with the actual ShieldedState for those blocks.
pub(super) fn check_pq_block<'a>(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    batches: impl IntoIterator<Item = &'a ShieldedActionBatch>,
) -> io::Result<()> {
    if !gov.pq_quota_active_at(&g.chain_id, &genesis_hash(g), g.protocol_version, h) {
        return check_legacy_pq_block(g, gov, h, batches);
    }
    let mut iter = batches.into_iter();
    let Some(first) = iter.next() else {
        return Ok(());
    };
    if let Some(other) = iter.next() {
        if [first, other]
            .into_iter()
            .chain(iter)
            .any(|b| active_pq(g, gov, h, b))
        {
            return Err(invalid_data(PqQuotaError::MultipleBatches));
        }
        return Ok(());
    }
    if active_pq(g, gov, h, first)
        && gov
            .pq_congestion_pricing_v1_activation_height(
                &g.chain_id,
                &genesis_hash(g),
                g.protocol_version,
            )
            .is_some_and(|start| h > start)
    {
        return Err(invalid_data(
            "priced PQ block requires parent shielded state via check_pq_candidate",
        ));
    }
    check_pq_block_with_pricing(
        g,
        gov,
        h,
        std::slice::from_ref(first),
        None,
        0,
        0,
        gov.active_validator_count.into(),
    )
    .map(|_| ())
}

pub(super) fn shielded_account_work_for_height(
    gov: &GovernanceState,
    g: &Genesis,
    h: u64,
    b: &ShieldedActionBatch,
) -> Result<u64, PqQuotaError> {
    let base = shielded_account_work(b);
    if !active_pq(g, gov, h, b) {
        return Ok(base);
    }
    b.actions.iter().try_fold(base, |sum, a| {
        let ShieldedAction::PqPaymentV1(p) = a else {
            return Ok(sum);
        };
        let mode = p.parts().map_err(|_| PqQuotaError::Encoding)?.0.mode;
        sum.checked_add(postfiat_types::pq_proof_quota::weights(mode).1)
            .ok_or(PqQuotaError::MeterOverflow)
    })
}

pub(super) fn check_pq_candidate(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
    shielded: &ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<PqBlockMeter> {
    if !active_pq(g, gov, h, b) {
        check_pq_block(g, gov, h, [b])?;
        return Ok(Default::default());
    }
    let pricing = postfiat_execution::pq_proof_quota::recover_pq_pricing(
        g,
        &genesis_hash(g),
        gov,
        shielded,
        h,
    )
    .map_err(invalid_data)?;
    check_pq_effects(g, gov, h, b, pricing.as_ref(), effects)
}

pub(super) fn check_pq_effects(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
    pricing: Option<&PqPricingState>,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<PqBlockMeter> {
    use postfiat_types::FastPayCertificateV1;
    let bytes = if effects.is_empty() {
        0
    } else {
        u64::try_from(serde_json::to_vec(effects).map_err(invalid_data)?.len())
            .map_err(invalid_data)?
    };
    let mut work = 0u64;
    for effect in effects {
        let (owner, votes) = match effect
            .certificate
            .as_ref()
            .ok_or_else(|| invalid_data(PqQuotaError::StateRejected))?
        {
            FastPayCertificateV1::Transfer(c) => (c.owner_signature_hex.len(), c.votes.len()),
            FastPayCertificateV1::Unwrap(c) => (c.owner_signature_hex.len(), c.votes.len()),
        };
        work = work
            .checked_add(postfiat_mempool_dag::direct_owner_work(owner))
            .and_then(|w| w.checked_add(u64::try_from(votes).ok()?))
            .ok_or_else(|| invalid_data(PqQuotaError::MeterOverflow))?;
    }
    let meter = check_pq_block_with_pricing(
        g,
        gov,
        h,
        std::slice::from_ref(b),
        pricing,
        bytes,
        work,
        gov.active_validator_count.into(),
    )?;
    if meter.proofs > 0 {
        let payload = shielded_account_work_for_height(gov, g, h, b).map_err(invalid_data)?;
        crate::account_block_budget::check_total(g, work, payload)
            .map_err(|_| invalid_data(PqQuotaError::AccountBudget))?;
    }
    Ok(meter)
}
pub(super) fn check_legacy_pq_block<'a>(
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
    batches: impl IntoIterator<Item = &'a ShieldedActionBatch>,
) -> io::Result<()> {
    let mut proofs = 0;
    let mut bytes = 0;
    let hash = std::cell::OnceCell::new();
    for batch in batches {
        for action in &batch.actions {
            check_pq_pool_owner(action)?;
            let ShieldedAction::PqPaymentV1(payment) = action else {
                continue;
            };
            let (terms, _, inner) = payment
                .parts()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            let digest = hash.get_or_init(|| genesis_hash(genesis));
            if !postfiat_types::pq_rehearsal_domain(&genesis.chain_id, digest) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pq_settlement_inactive",
                ));
            }
            if let Err(code) = governance.pq_rehearsal_mode_allowed(
                &genesis.chain_id,
                digest,
                genesis.protocol_version,
                height,
                terms.mode,
            ) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, code));
            }
            if !batch.atomic && governance.pq_fee_schedule_in_force(height) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pq_atomic_batch_required",
                ));
            }
            proofs += 1;
            if proofs > postfiat_types::PQ_REHEARSAL_PROOFS {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "pq_block_limit"));
            }
            // Both authenticated digests have fixed-width lowercase hex encoding.
            let digest = "0".repeat(96);
            let reference = serde_json::json!({"pq_body_v1": &digest});
            let logical = BatchArchiveEntry::pq_archived_payment_bytes(
                &batch.batch_id,
                &digest,
                batch.atomic,
                batch.actions.len() > 1,
                &reference,
                payment.bytes().len(),
            )
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            bytes += postfiat_types::pq_payment::checked_archive_size(
                logical,
                postfiat_types::PQ_REHEARSAL_ARCHIVE_OVERHEAD,
            )
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            if bytes > postfiat_types::PQ_REHEARSAL_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pq_block_byte_limit",
                ));
            }
            let inner_fee = u64::from_le_bytes(inner[104..112].try_into().unwrap());
            let (fee, minimum) =
                pq_payment_actions::fee_terms(governance, &terms, inner_fee, height)
                    .map_err(|code| io::Error::new(io::ErrorKind::InvalidData, code))?;
            if fee < minimum {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "pq_minimum_fee"));
            }
        }
    }
    Ok(())
}

pub(super) fn verify_development_pq_payments_for_height(
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
    batch: &ShieldedActionBatch,
    work_class: PqWorkClass,
) -> io::Result<(PqPins, PqProofLatencyMetrics)> {
    let quota = quota_at(genesis, governance, height)?;
    let payments: Vec<_> = batch
        .actions
        .iter()
        .filter_map(|a| match a {
            ShieldedAction::PqPaymentV1(p) => Some(p),
            _ => None,
        })
        .collect();
    if payments.len() > quota.max_pq_proofs_per_block as usize {
        return Err(invalid_data(PqQuotaError::BlockLimit));
    }
    if payments.is_empty() {
        return Ok((pq_payment_actions::pin(vec![]), Default::default()));
    }
    let quota_active = active_pq(genesis, governance, height, batch);
    let hash = genesis_hash(genesis);
    if !postfiat_types::pq_rehearsal_domain(&genesis.chain_id, &hash) {
        return Err(if quota_active {
            invalid_data(PqQuotaError::SettlementInactive)
        } else {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PQ L1 profile is restricted to enabled PQ domains",
            )
        });
    }
    let chain = postfiat_types::pq_payment::Chain {
        id: &genesis.chain_id,
        genesis: hex_to_bytes(&hash)
            .map_err(invalid_data)?
            .try_into()
            .map_err(|_| invalid_data(PqQuotaError::LocalUnavailable))?,
        protocol: genesis.protocol_version,
    };
    let mut units = 0u64;
    for payment in &payments {
        let (terms, _, inner) = payment
            .parts()
            .map_err(|_| invalid_data(PqQuotaError::Encoding))?;
        postfiat_privacy_binius::l1_public_statement(payment)
            .map_err(|_| invalid_data(PqQuotaError::Encoding))?;
        if terms.mode == postfiat_types::pq_payment::Mode::Exit {
            let address = format!("pf{}", bytes_to_hex(&inner[84..104]));
            if postfiat_execution::destination_address_rejection_for_genesis(
                genesis,
                &[("pq_exit", &address)],
            )
            .is_some()
                || (address == postfiat_execution::FEE_COLLECTOR_ADDRESS && quota_active)
            {
                return Err(invalid_data(PqQuotaError::RecipientPolicy));
            }
        }
        units = units
            .checked_add(postfiat_types::pq_proof_quota::weights(terms.mode).0)
            .ok_or_else(|| invalid_data(PqQuotaError::MeterOverflow))?;
    }
    let policy =
        crate::lifecycle_queries::pq_runtime_policy(quota, quota_active).map_err(invalid_data)?;
    pq_payment_actions::verify_group(&payments, chain, work_class, policy, height, units).map_err(
        |e| {
            if quota_active || e != PqQuotaError::InvalidProof {
                invalid_data(e)
            } else {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("PQ L1 verification failed: {e}"),
                )
            }
        },
    )
}

pub(super) fn check_pq_shape(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
) -> io::Result<()> {
    if active_pq(g, gov, h, b) {
        if !b.atomic {
            return Err(invalid_data(PqQuotaError::AtomicBatchRequired));
        }
        if !b
            .actions
            .iter()
            .all(|a| matches!(a, ShieldedAction::PqPaymentV1(_)))
        {
            return Err(invalid_data(PqQuotaError::MixedBatch));
        }
    }
    Ok(())
}

/// A shielded block has one logical batch. Meter it before splitting execution
/// into account phases. Charge the maximum native bundle width, even for
/// malformed JSON, so the meter never needs to decode an untrusted proof.
pub(super) fn check_orchard_block_budget(
    genesis: &Genesis,
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    if !genesis.orchard_resource_limits_v1 {
        return Ok(());
    }
    const BLOCK_UNITS: usize = 128;
    const ASSET_PROOF: usize = 16;
    let mut remaining = BLOCK_UNITS;
    for action in &batch.actions {
        let cost = match action {
            ShieldedAction::OrchardV1(_)
            | ShieldedAction::OrchardDepositV1(_)
            | ShieldedAction::OrchardWithdrawV1(_) => DEFAULT_MAX_ORCHARD_ACTIONS,
            ShieldedAction::ShieldedSwapV1(_) | ShieldedAction::AssetOrchardPrivateEgressV1(_) => {
                ASSET_PROOF
            }
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(_)
            | ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(_) => 2 * ASSET_PROOF,
            ShieldedAction::AssetOrchardIngressV1(_)
            | ShieldedAction::AssetOrchardIngressV2(_)
            | ShieldedAction::AssetOrchardEgressV1(_) => 1,
            ShieldedAction::Mint(_)
            | ShieldedAction::Spend(_)
            | ShieldedAction::Migrate(_)
            | ShieldedAction::PqPaymentV1(_)
            | ShieldedAction::PqFixtureHop { .. } => 0,
        };
        remaining = remaining.checked_sub(cost).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "orchard_block_verification_budget_exceeded",
            )
        })?;
    }
    Ok(())
}

pub(super) fn check_shielded_budget_at(
    g: &Genesis,
    gov: &GovernanceState,
    height: u64,
    batch: &ShieldedActionBatch,
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<()> {
    if !crate::fee_schedule_v1::active(g, gov, height) {
        return check_orchard_block_budget(g, batch);
    }
    crate::fee_schedule_v1::check_batch(batch)?;
    let work = shielded_account_work_for_height(gov, g, height, batch).map_err(invalid_data)?;
    crate::account_block_budget::check_v1(
        g,
        effects,
        work.saturating_add(crate::fee_schedule_v1::additional_signature_work(batch)),
    )
}

/// The v1 caller has already checked the complete logical batch ID in the
/// height-aware meter. Preserve legacy shape, ID and domain rules otherwise.
pub(super) fn verify_shielded_for_height(
    g: &Genesis,
    gov: &GovernanceState,
    h: u64,
    b: &ShieldedActionBatch,
    class: PqWorkClass,
) -> io::Result<(PqPins, PqProofLatencyMetrics)> {
    check_shielded_budget_at(g, gov, h, b, &[])?;
    pq_payment_fixture::check_batch_domain(g, b)?;
    check_pq_shape(g, gov, h, b)?;
    if !active_pq(g, gov, h, b) && g.root_account_hash.is_some() {
        crate::account_block_budget::check_total(g, 0, shielded_account_work(b))?;
    }
    let pins = verify_development_pq_payments_for_height(g, gov, h, b, class)?;
    if !active_pq(g, gov, h, b) {
        verify_legacy_batch_shape_and_id(g, b)?;
    }
    Ok(pins)
}
/// Charge transparent account signatures embedded in a shielded batch before proof verification.
pub(super) fn shielded_account_work(batch: &ShieldedActionBatch) -> u64 {
    use postfiat_types::root_accounts::{approval_work, everyday_work, ROOT, ROOT_VERIFY_FEE};
    fn orchard_burn_work(tx: &postfiat_types::SignedAssetTransaction) -> u64 {
        if tx.algorithm_id == ROOT.algorithm_id() {
            ROOT_VERIFY_FEE
                + approval_work(
                    tx.unsigned
                        .root_business
                        .as_ref()
                        .and_then(|auth| auth.everyday_approval.as_deref()),
                )
        } else {
            everyday_work(&tx.algorithm_id)
        }
    }
    batch
        .actions
        .iter()
        .map(|action| match action {
            ShieldedAction::OrchardDepositV1(p) => everyday_work(&p.funding_transfer.algorithm_id),
            ShieldedAction::AssetOrchardIngressV1(p) => orchard_burn_work(&p.burn_transaction),
            ShieldedAction::AssetOrchardIngressV2(p) => orchard_burn_work(&p.burn_transaction),
            _ => 0,
        })
        .sum()
}

pub fn verify_shielded_action_batch_id(
    genesis: &Genesis,
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    verify_shielded_for_height(
        genesis,
        &genesis.initial_governance(),
        0,
        batch,
        PqWorkClass::Consensus,
    )
    .map(|_| ())
}

pub(super) fn verify_legacy_batch_shape_and_id(
    genesis: &Genesis,
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    if batch.atomic
        && (batch.actions.is_empty() || batch.actions.len() > atomic_action_limit(&batch.actions))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "atomic shielded batch must contain between one and three ordinary actions or up to four PQ actions",
        ));
    }
    let expected = chain_bound_action_batch_id(
        genesis,
        if batch.atomic {
            "postfiat.shielded_action_batch.atomic.v2"
        } else {
            "postfiat.shielded_action_batch.v1"
        },
        "shielded",
        &batch.actions,
    )?;
    if batch.batch_id != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "shielded batch id mismatch",
        ));
    }
    Ok(())
}

pub(super) const ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE: &str =
    "asset_orchard_ingress_v2_commitment_opening_not_active";

pub(super) fn reject_unset_orchard_ingress_binding_openings(
    genesis: &Genesis,
    governance: &GovernanceState,
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    if postfiat_types::orchard_ingress_binding_v1_activation_height(genesis, governance).is_some() {
        return Ok(());
    }
    if batch.actions.iter().any(|action| {
        matches!(
            action,
            ShieldedAction::AssetOrchardIngressV2(payload)
                if payload.commitment_opening.is_some()
        )
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE}: AssetOrchard ingress v2 commitment_opening is refused while orchard_ingress_binding_v1_activation_height is unset"
            ),
        ));
    }
    Ok(())
}

pub(super) fn reject_live_legacy_cleartext_shielded_actions(
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    if batch.actions.iter().any(|action| {
        matches!(
            action,
            ShieldedAction::Mint(_)
                | ShieldedAction::Spend(_)
                | ShieldedAction::AssetOrchardIngressV1(_)
        )
    }) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "legacy cleartext shield_mint/shield_spend and AssetOrchard ingress v1 actions are historical-replay-only; use Asset-Orchard ingress v2",
        ));
    }
    Ok(())
}

pub(super) fn write_shielded_action_batch_file(
    path: &Path,
    batch: &ShieldedActionBatch,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(batch).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_shielded_action_batch_file_for_chain(
    store: &NodeStore,
    g: &Genesis,
    path: &Path,
) -> io::Result<ShieldedActionBatch> {
    use postfiat_types::pq_proof_quota::*;
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() || magic != *PQ_BINARY_BATCH_MAGIC {
        return read_shielded_action_batch_file(path);
    }
    let gov = store.read_governance()?;
    let h = read_chain_tip_or_reconstruct_for_genesis_read_only(store, g)?
        .height
        .checked_add(1)
        .ok_or_else(|| invalid_data(PqQuotaError::MeterOverflow))?;
    let hash = genesis_hash(g);
    if !gov.pq_quota_active_at(&g.chain_id, &hash, g.protocol_version, h) {
        return Err(invalid_data(PqQuotaError::SettlementInactive));
    }
    let mut bytes = magic.to_vec();
    file.take(PQ_BATCH_LIMIT_BYTES - 3)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > PQ_BATCH_LIMIT_BYTES {
        return Err(invalid_data(PqQuotaError::TransportBudget));
    }
    decode_binary_batch(
        &bytes,
        quota_at(g, &gov, h)?,
        &g.chain_id,
        &hash,
        g.protocol_version,
        None,
    )
    .map_err(invalid_data)
}

pub(super) fn read_shielded_action_batch_file(path: &Path) -> io::Result<ShieldedActionBatch> {
    let raw = read_bounded_json_text_file(path, "shielded action batch")?;
    if raw.len() > postfiat_types::pq_payment::REQUEST_LIMIT
        && ShieldedActionBatch::contains_pq_json(&raw).map_err(invalid_data)?
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PQ batch transport exceeds 1048576 bytes",
        ));
    }
    serde_json::from_str(&raw).map_err(invalid_data)
}

pub(super) fn build_bridge_action_batch(
    genesis: &Genesis,
    actions: Vec<BridgeAction>,
) -> io::Result<BridgeActionBatch> {
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.bridge_action_batch.v1",
        "bridge",
        &actions,
    )?;
    Ok(BridgeActionBatch::new(batch_id, actions))
}

pub(super) fn verify_bridge_action_batch_id(
    genesis: &Genesis,
    batch: &BridgeActionBatch,
) -> io::Result<()> {
    let expected = chain_bound_action_batch_id(
        genesis,
        "postfiat.bridge_action_batch.v1",
        "bridge",
        &batch.actions,
    )?;
    if batch.batch_id != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bridge batch id mismatch",
        ));
    }
    Ok(())
}

pub(super) fn write_bridge_action_batch_file(
    path: &Path,
    batch: &BridgeActionBatch,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(batch).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_bridge_action_batch_file(path: &Path) -> io::Result<BridgeActionBatch> {
    read_json_file(path, "bridge action batch")
}

pub fn build_governance_action_batch(
    genesis: &Genesis,
    amendments: Vec<GovernanceAmendment>,
    registry_updates: Vec<ValidatorRegistryUpdateRecord>,
) -> io::Result<GovernanceActionBatch> {
    build_governance_action_batch_with_agent_dry_runs(
        genesis,
        amendments,
        registry_updates,
        Vec::new(),
    )
}

pub(super) fn build_governance_action_batch_with_agent_dry_runs(
    genesis: &Genesis,
    amendments: Vec<GovernanceAmendment>,
    registry_updates: Vec<ValidatorRegistryUpdateRecord>,
    governance_agent_dry_runs: Vec<GovernanceAgentDryRunAmendment>,
) -> io::Result<GovernanceActionBatch> {
    let batch_id = if governance_agent_dry_runs.is_empty() {
        chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(&amendments, &registry_updates),
        )?
    } else {
        chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(&amendments, &registry_updates, &governance_agent_dry_runs),
        )?
    };
    Ok(GovernanceActionBatch::with_governance_agent_dry_runs(
        batch_id,
        amendments,
        registry_updates,
        governance_agent_dry_runs,
    ))
}

pub fn build_governance_action_batch_with_cobalt_authority_transition(
    genesis: &Genesis,
    transition: postfiat_types::CobaltGovernanceAuthorityTransitionV1,
) -> io::Result<GovernanceActionBatch> {
    let transitions = vec![transition.clone()];
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.governance_action_batch.v1",
        "governance",
        &(
            Vec::<GovernanceAmendment>::new(),
            Vec::<ValidatorRegistryUpdateRecord>::new(),
            &transitions,
            Vec::<GovernanceAgentDryRunAmendment>::new(),
            Vec::<postfiat_types::FastSwapGovernanceBootstrapV1>::new(),
            Vec::<postfiat_types::FastPayRecoveryGovernanceBootstrapV1>::new(),
            Vec::<postfiat_types::VaultBridgeRouteProfileActivationV1>::new(),
        ),
    )?;
    Ok(GovernanceActionBatch::with_cobalt_authority_transition(
        batch_id, transition,
    ))
}

pub fn build_governance_action_batch_with_fastswap_bootstraps(
    genesis: &Genesis,
    fastswap_bootstraps: Vec<postfiat_types::FastSwapGovernanceBootstrapV1>,
) -> io::Result<GovernanceActionBatch> {
    let amendments: Vec<GovernanceAmendment> = Vec::new();
    let registry_updates: Vec<ValidatorRegistryUpdateRecord> = Vec::new();
    let governance_agent_dry_runs: Vec<GovernanceAgentDryRunAmendment> = Vec::new();
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.governance_action_batch.v1",
        "governance",
        &(
            &amendments,
            &registry_updates,
            &governance_agent_dry_runs,
            &fastswap_bootstraps,
        ),
    )?;
    Ok(GovernanceActionBatch {
        root_approval: None,
        validator_change: None,
        profile_approval: None,
        validator_decision_v2: None,
        validator_decision_v1: None,
        batch_id,
        amendments,
        validator_registry_updates: registry_updates,
        cobalt_authority_transitions: Vec::new(),
        governance_agent_dry_runs,
        fastswap_bootstraps,
        fastpay_recovery_bootstraps: Vec::new(),
        vault_bridge_route_profile_activations: Vec::new(),
        storage_commitment_activations: Vec::new(),
        storage_commitment_cancellations: Vec::new(),
    })
}

pub(super) fn build_governance_action_batch_with_fastpay_recovery_bootstrap(
    genesis: &Genesis,
    bootstrap: postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
) -> io::Result<GovernanceActionBatch> {
    let bootstraps = vec![bootstrap.clone()];
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.governance_action_batch.v1",
        "governance",
        &(
            Vec::<GovernanceAmendment>::new(),
            Vec::<ValidatorRegistryUpdateRecord>::new(),
            Vec::<GovernanceAgentDryRunAmendment>::new(),
            Vec::<postfiat_types::FastSwapGovernanceBootstrapV1>::new(),
            &bootstraps,
            Vec::<postfiat_types::VaultBridgeRouteProfileActivationV1>::new(),
        ),
    )?;
    Ok(GovernanceActionBatch::with_fastpay_recovery_bootstrap(
        batch_id, bootstrap,
    ))
}

pub(super) fn build_governance_action_batch_with_vault_bridge_route_profile_activation(
    genesis: &Genesis,
    activation: postfiat_types::VaultBridgeRouteProfileActivationV1,
) -> io::Result<GovernanceActionBatch> {
    let activations = vec![activation.clone()];
    let batch_id = chain_bound_action_batch_id(
        genesis,
        "postfiat.governance_action_batch.v1",
        "governance",
        &(
            Vec::<GovernanceAmendment>::new(),
            Vec::<ValidatorRegistryUpdateRecord>::new(),
            Vec::<GovernanceAgentDryRunAmendment>::new(),
            Vec::<postfiat_types::FastSwapGovernanceBootstrapV1>::new(),
            &activations,
        ),
    )?;
    Ok(GovernanceActionBatch::with_vault_bridge_route_profile_activation(batch_id, activation))
}

fn verify_fastswap_governance_bootstrap_evidence(
    genesis: &Genesis,
    bootstrap: &postfiat_types::FastSwapGovernanceBootstrapV1,
) -> io::Result<()> {
    bootstrap.validate_payload().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid FastSwap bootstrap payload",
        )
    })?;
    verify_governance_amendment_evidence(genesis, &bootstrap.amendment)?;
    let bootstrap_id = bootstrap
        .bootstrap_id()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid FastSwap bootstrap id"))?;
    let expected_kind = format!(
        "{}{}",
        postfiat_types::FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
        bytes_to_hex(&bootstrap_id.0)
    );
    let committee_validators = bootstrap
        .payload
        .committee
        .validators
        .iter()
        .map(|validator| validator.validator_id.as_str())
        .collect::<Vec<_>>();
    if bootstrap.amendment.kind != expected_kind
        || bootstrap.amendment.value != postfiat_types::FASTSWAP_SCHEMA_VERSION_V1
        || bootstrap.amendment.chain_id != genesis.chain_id
        || bootstrap.amendment.genesis_hash != genesis_hash(genesis)
        || bootstrap.amendment.protocol_version != genesis.protocol_version
        || bootstrap.payload.committee.domain.chain.chain_id != genesis.chain_id
        || bytes_to_hex(&bootstrap.payload.committee.domain.chain.genesis_hash.0)
            != genesis_hash(genesis)
        || bootstrap.payload.committee.domain.chain.protocol_version != genesis.protocol_version
        || committee_validators
            != bootstrap
                .amendment
                .validators
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastSwap bootstrap governance binding mismatch",
        ));
    }
    Ok(())
}

fn verify_fastpay_recovery_bootstrap_evidence(
    genesis: &Genesis,
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
) -> io::Result<()> {
    bootstrap
        .validate_payload_binding_with_profile(genesis.validator_profile.is_some())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    verify_governance_amendment_evidence(genesis, &bootstrap.amendment)?;
    if bootstrap.payload.committee.chain_id != genesis.chain_id
        || bootstrap.payload.committee.genesis_hash != genesis_hash(genesis)
        || bootstrap.payload.committee.protocol_version != genesis.protocol_version
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay recovery bootstrap chain domain mismatch",
        ));
    }
    Ok(())
}

fn verify_storage_commitment_action_bindings(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    let action_count =
        batch.storage_commitment_activations.len() + batch.storage_commitment_cancellations.len();
    if action_count == 0 {
        return Ok(());
    }
    if action_count != 1
        || batch.amendments.len() != 1
        || !batch.validator_registry_updates.is_empty()
        || !batch.cobalt_authority_transitions.is_empty()
        || !batch.governance_agent_dry_runs.is_empty()
        || !batch.fastswap_bootstraps.is_empty()
        || !batch.fastpay_recovery_bootstraps.is_empty()
        || !batch.vault_bridge_route_profile_activations.is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage commitment governance action must contain exactly one authorization amendment and one activation or cancellation record",
        ));
    }
    let amendment = &batch.amendments[0];
    let expected_genesis_hash = genesis_hash(genesis);
    let expected_value;
    let expected_kind;
    let authorization_amendment_id;
    let record_chain_id;
    let record_genesis_hash;
    let record_protocol_version;
    if let Some(record) = batch.storage_commitment_activations.first() {
        // This is a chain rule shared by proposal validation and archived
        // replay. Only the live path checks local migration readiness.
        if genesis.ordered_history_v2_activation_height.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "storage_activation_genesis_conflict: genesis already fixes the storage activation height",
            ));
        }
        record
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        expected_value = u32::try_from(record.activation_height).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "storage commitment activation height exceeds governance value range",
            )
        })?;
        expected_kind = record.authorization_kind();
        authorization_amendment_id = &record.authorization_amendment_id;
        record_chain_id = &record.chain_id;
        record_genesis_hash = &record.genesis_hash;
        record_protocol_version = record.protocol_version;
    } else {
        let record = &batch.storage_commitment_cancellations[0];
        record
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        expected_value = u32::try_from(record.cancellation_height).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "storage commitment cancellation height exceeds governance value range",
            )
        })?;
        expected_kind = record.authorization_kind();
        authorization_amendment_id = &record.authorization_amendment_id;
        record_chain_id = &record.chain_id;
        record_genesis_hash = &record.genesis_hash;
        record_protocol_version = record.protocol_version;
    }
    if record_chain_id != &genesis.chain_id
        || record_genesis_hash != &expected_genesis_hash
        || record_protocol_version != genesis.protocol_version
        || authorization_amendment_id != &amendment.amendment_id
        || amendment.kind != expected_kind
        || amendment.value != expected_value
        || amendment.activation_height != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "storage commitment governance action binding mismatch",
        ));
    }
    Ok(())
}

pub(super) fn storage_commitment_action_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<String> {
    chain_bound_action_batch_id(
        genesis,
        "postfiat.governance_action_batch.v1",
        "governance",
        &(
            &batch.amendments,
            &batch.validator_registry_updates,
            &batch.cobalt_authority_transitions,
            &batch.governance_agent_dry_runs,
            &batch.fastswap_bootstraps,
            &batch.fastpay_recovery_bootstraps,
            &batch.vault_bridge_route_profile_activations,
            &batch.storage_commitment_activations,
            &batch.storage_commitment_cancellations,
        ),
    )
}

pub fn build_storage_commitment_activation_batch(
    genesis: &Genesis,
    authorization: GovernanceAmendment,
    activation: postfiat_types::StorageCommitmentActivationRecordV1,
) -> io::Result<GovernanceActionBatch> {
    let mut batch = GovernanceActionBatch::with_storage_commitment_activation(
        String::new(),
        authorization,
        activation,
    );
    batch.batch_id = storage_commitment_action_batch_id(genesis, &batch)?;
    verify_governance_action_batch_id(genesis, &batch)?;
    Ok(batch)
}

pub fn build_storage_commitment_cancellation_batch(
    genesis: &Genesis,
    authorization: GovernanceAmendment,
    cancellation: postfiat_types::StorageCommitmentCancellationRecordV1,
) -> io::Result<GovernanceActionBatch> {
    let mut batch = GovernanceActionBatch::with_storage_commitment_cancellation(
        String::new(),
        authorization,
        cancellation,
    );
    batch.batch_id = storage_commitment_action_batch_id(genesis, &batch)?;
    verify_governance_action_batch_id(genesis, &batch)?;
    Ok(batch)
}

fn verify_account_policy_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    let expected = genesis
        .root_account_hash
        .zip(batch.root_approval.as_ref())
        .and_then(|(hash, approval)| {
            let digest = hex_to_bytes(&genesis_hash(genesis)).ok()?.try_into().ok()?;
            postfiat_types::root_accounts::account_policy_batch_id(hash, &digest, approval).ok()
        });
    if expected.as_ref() == Some(&batch.batch_id) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "governance batch has no recognized actions",
    ))
}

pub fn validator_change_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<String> {
    let change = batch
        .validator_change
        .as_ref()
        .ok_or_else(|| invalid_data("expected validator change"))?;
    if genesis.root_account_hash.is_none()
        || batch.profile_approval.is_some()
        || crate::cobalt_handoff::governance_batch_action_count(batch) != 1
    {
        return Err(invalid_data(
            "expected a single validator change on the root-key profile",
        ));
    }
    chain_bound_action_batch_id_for_genesis_hash(
        genesis,
        &genesis_hash(genesis),
        "postfiat.validator.change.batch.v2",
        "governance",
        change,
    )
}

fn verify_validator_change_id(genesis: &Genesis, batch: &GovernanceActionBatch) -> io::Result<()> {
    if validator_change_batch_id(genesis, batch)? != batch.batch_id {
        return Err(invalid_data("validator change batch id mismatch"));
    }
    Ok(())
}

pub fn verify_governance_action_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    if crate::cobalt_authority::is_trust_batch(batch) {
        if crate::cobalt_authority::trust_batch_id(genesis, batch)? != batch.batch_id {
            return Err(invalid_data("Cobalt profile batch ID mismatch"));
        }
        return Ok(());
    }
    check_quota_domains(genesis, batch)?;
    postfiat_types::validator_profile::check_batch_roster_domain(genesis, batch)
        .map_err(invalid_data)?;
    if batch.validator_change.is_some() {
        return verify_validator_change_id(genesis, batch);
    }
    if !batch.cobalt_authority_transitions.is_empty()
        && (batch.cobalt_authority_transitions.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Cobalt authority transition must be the only action in its batch",
        ));
    }
    if !batch.fastswap_bootstraps.is_empty()
        && (batch.fastswap_bootstraps.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastSwap governance bootstrap must be the only action in its batch",
        ));
    }
    if !batch.vault_bridge_route_profile_activations.is_empty()
        && (batch.vault_bridge_route_profile_activations.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "vault bridge route profile activation must be the only action in its batch",
        ));
    }
    if !batch.fastpay_recovery_bootstraps.is_empty()
        && (batch.fastpay_recovery_bootstraps.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay recovery bootstrap must be the only action in its batch",
        ));
    }
    for amendment in &batch.amendments {
        if batch.validator_decision_v2.is_some() {
            postfiat_consensus_cobalt::verify_policy_amendment_evidence(
                &cobalt_domain(genesis),
                amendment,
            )
            .map_err(invalid_data)?;
        } else {
            verify_governance_amendment_evidence(genesis, amendment)?;
        }
    }
    let domain = cobalt_domain(genesis);
    for update in &batch.validator_registry_updates {
        verify_cobalt_validator_registry_update(&domain, update)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    }
    for transition in &batch.cobalt_authority_transitions {
        if transition.schema != postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1
            || transition.chain_id != genesis.chain_id
            || transition.genesis_hash != genesis_hash(genesis)
            || transition.transition_id
                != crate::cobalt_handoff::cobalt_authority_transition_id(transition)?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Cobalt authority transition batch binding mismatch",
            ));
        }
    }
    for dry_run in &batch.governance_agent_dry_runs {
        if dry_run.chain_id != genesis.chain_id
            || dry_run.genesis_hash != genesis_hash(genesis)
            || dry_run.protocol_version != genesis.protocol_version
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance agent dry-run domain mismatch",
            ));
        }
        validate_governance_agent_dry_run_amendment(dry_run)?;
    }
    for bootstrap in &batch.fastswap_bootstraps {
        verify_fastswap_governance_bootstrap_evidence(genesis, bootstrap)?;
    }
    for bootstrap in &batch.fastpay_recovery_bootstraps {
        verify_fastpay_recovery_bootstrap_evidence(genesis, bootstrap)?;
    }
    for activation in &batch.vault_bridge_route_profile_activations {
        activation
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        verify_governance_amendment_evidence(genesis, &activation.amendment)?;
    }
    verify_storage_commitment_action_bindings(genesis, batch)?;
    if batch.validator_decision_v2.is_some() {
        if batch.batch_id != crate::policy::batch_id(genesis, batch)? {
            return Err(invalid_data("policy batch id mismatch"));
        }
        return Ok(());
    }
    if batch.amendments.is_empty()
        && batch.validator_registry_updates.is_empty()
        && batch.cobalt_authority_transitions.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
        && batch.storage_commitment_activations.is_empty()
        && batch.storage_commitment_cancellations.is_empty()
    {
        if batch.root_approval.is_some() {
            return verify_account_policy_batch_id(genesis, batch);
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance batch has no actions",
        ));
    }
    if !batch.storage_commitment_activations.is_empty()
        || !batch.storage_commitment_cancellations.is_empty()
    {
        if batch.batch_id != storage_commitment_action_batch_id(genesis, batch)? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "storage commitment governance batch id mismatch",
            ));
        }
        return Ok(());
    }
    let expected = if batch.cobalt_authority_transitions.is_empty() {
        chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.fastpay_recovery_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?
    } else {
        chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.cobalt_authority_transitions,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.fastpay_recovery_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?
    };
    let five_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
    {
        Some(chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?)
    } else {
        None
    };
    let four_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
            ),
        )?)
    } else {
        None
    };
    let three_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
            ),
        )?)
    } else {
        None
    };
    let two_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(&batch.amendments, &batch.validator_registry_updates),
        )?)
    } else {
        None
    };
    let legacy_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.validator_registry_updates.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id(
            genesis,
            "postfiat.governance_action_batch.v1",
            "governance",
            &batch.amendments,
        )?)
    } else {
        None
    };
    if batch.batch_id != expected
        && five_tuple_expected.as_ref() != Some(&batch.batch_id)
        && four_tuple_expected.as_ref() != Some(&batch.batch_id)
        && three_tuple_expected.as_ref() != Some(&batch.batch_id)
        && two_tuple_expected.as_ref() != Some(&batch.batch_id)
        && legacy_expected.as_ref() != Some(&batch.batch_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance batch id mismatch",
        ));
    }
    Ok(())
}

pub(super) fn verify_archived_governance_action_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    if batch.validator_decision_v2.is_some() {
        return verify_governance_action_batch_id(genesis, batch);
    }
    if batch.validator_change.is_some() {
        return verify_validator_change_id(genesis, batch);
    }
    if !batch.cobalt_authority_transitions.is_empty()
        && (batch.cobalt_authority_transitions.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Cobalt authority transition must be the only action in its batch",
        ));
    }
    if !batch.fastswap_bootstraps.is_empty()
        && (batch.fastswap_bootstraps.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastSwap governance bootstrap must be the only action in its batch",
        ));
    }
    if !batch.vault_bridge_route_profile_activations.is_empty()
        && (batch.vault_bridge_route_profile_activations.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.fastpay_recovery_bootstraps.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "vault bridge route profile activation must be the only action in its batch",
        ));
    }
    if !batch.fastpay_recovery_bootstraps.is_empty()
        && (batch.fastpay_recovery_bootstraps.len() != 1
            || !batch.amendments.is_empty()
            || !batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || !batch.governance_agent_dry_runs.is_empty()
            || !batch.fastswap_bootstraps.is_empty()
            || !batch.vault_bridge_route_profile_activations.is_empty()
            || !batch.storage_commitment_activations.is_empty()
            || !batch.storage_commitment_cancellations.is_empty())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "FastPay recovery bootstrap must be the only action in its batch",
        ));
    }
    for amendment in &batch.amendments {
        verify_governance_amendment_evidence(genesis, amendment)?;
    }
    for update in &batch.validator_registry_updates {
        verify_historical_cobalt_validator_registry_update(genesis, update)?;
    }
    for transition in &batch.cobalt_authority_transitions {
        if transition.schema != postfiat_types::COBALT_AUTHORITY_TRANSITION_SCHEMA_V1
            || transition.chain_id != genesis.chain_id
            || transition.genesis_hash != genesis_hash(genesis)
            || transition.transition_id
                != crate::cobalt_handoff::cobalt_authority_transition_id(transition)?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "archived Cobalt authority transition binding mismatch",
            ));
        }
    }
    for dry_run in &batch.governance_agent_dry_runs {
        if dry_run.chain_id != genesis.chain_id
            || dry_run.genesis_hash != genesis_hash(genesis)
            || dry_run.protocol_version != genesis.protocol_version
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance agent dry-run domain mismatch",
            ));
        }
        validate_governance_agent_dry_run_amendment(dry_run)?;
    }
    for bootstrap in &batch.fastswap_bootstraps {
        verify_fastswap_governance_bootstrap_evidence(genesis, bootstrap)?;
    }
    for bootstrap in &batch.fastpay_recovery_bootstraps {
        verify_fastpay_recovery_bootstrap_evidence(genesis, bootstrap)?;
    }
    for activation in &batch.vault_bridge_route_profile_activations {
        activation
            .validate_for_replay()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        verify_governance_amendment_evidence(genesis, &activation.amendment)?;
    }
    verify_storage_commitment_action_bindings(genesis, batch)?;
    if batch.amendments.is_empty()
        && batch.validator_registry_updates.is_empty()
        && batch.cobalt_authority_transitions.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
        && batch.storage_commitment_activations.is_empty()
        && batch.storage_commitment_cancellations.is_empty()
    {
        if batch.root_approval.is_some() {
            return verify_account_policy_batch_id(genesis, batch);
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance batch has no actions",
        ));
    }
    if governance_action_batch_id_matches_genesis_hash(genesis, batch, &genesis_hash(genesis))? {
        return Ok(());
    }
    if governance_action_batch_id_matches_pre_age_release_schema(genesis, batch)? {
        return Ok(());
    }
    if batch.amendments.is_empty()
        && batch.cobalt_authority_transitions.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
        && batch.storage_commitment_activations.is_empty()
        && batch.storage_commitment_cancellations.is_empty()
    {
        if let Some(embedded_genesis_hash) = common_embedded_registry_update_genesis_hash(batch) {
            if embedded_genesis_hash != genesis_hash(genesis)
                && governance_action_batch_id_matches_genesis_hash(
                    genesis,
                    batch,
                    &embedded_genesis_hash,
                )?
            {
                return Ok(());
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "governance batch id mismatch for archived batch {}",
            batch.batch_id
        ),
    ))
}

pub(super) fn governance_action_batch_id_matches_pre_age_release_schema(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<bool> {
    Ok(
        pre_age_release_governance_action_batch_id(genesis, batch)?.as_ref()
            == Some(&batch.batch_id),
    )
}

pub(super) fn pre_age_release_governance_action_batch_id(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
) -> io::Result<Option<String>> {
    if !batch.amendments.is_empty()
        || !batch.validator_registry_updates.is_empty()
        || !batch.cobalt_authority_transitions.is_empty()
        || !batch.governance_agent_dry_runs.is_empty()
        || !batch.fastswap_bootstraps.is_empty()
        || !batch.fastpay_recovery_bootstraps.is_empty()
        || !batch.storage_commitment_activations.is_empty()
        || !batch.storage_commitment_cancellations.is_empty()
        || batch.vault_bridge_route_profile_activations.len() != 1
    {
        return Ok(None);
    }
    let Some(config) = batch.vault_bridge_route_profile_activations[0]
        .tier4_finality_bootstrap
        .as_ref()
        .and_then(|state| state.fast_ingress_verifier.as_ref())
    else {
        return Ok(None);
    };
    if config.age_release_enabled {
        return Ok(None);
    }

    let genesis_hash_hex = genesis_hash(genesis);
    let mut encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash_hex.as_str(),
        genesis.protocol_version,
        "governance",
        (
            &batch.amendments,
            &batch.validator_registry_updates,
            &batch.governance_agent_dry_runs,
            &batch.fastswap_bootstraps,
            &batch.vault_bridge_route_profile_activations,
        ),
    ))
    .map_err(invalid_data)?;
    const OMITTED_DEFAULT: &[u8] = b"\"age_release_enabled\":false,";
    let positions = encoded
        .windows(OMITTED_DEFAULT.len())
        .enumerate()
        .filter_map(|(index, window)| (window == OMITTED_DEFAULT).then_some(index))
        .collect::<Vec<_>>();
    let [position] = positions.as_slice() else {
        return Ok(None);
    };
    encoded.drain(*position..position + OMITTED_DEFAULT.len());
    Ok(Some(hash_hex(
        "postfiat.governance_action_batch.v1",
        &encoded,
    )))
}

pub(super) fn common_embedded_registry_update_genesis_hash(
    batch: &GovernanceActionBatch,
) -> Option<String> {
    let mut updates = batch.validator_registry_updates.iter();
    let first = updates.next()?.genesis_hash.clone();
    if updates.all(|update| update.genesis_hash == first) {
        Some(first)
    } else {
        None
    }
}

pub(super) fn governance_action_batch_id_matches_genesis_hash(
    genesis: &Genesis,
    batch: &GovernanceActionBatch,
    genesis_hash_hex: &str,
) -> io::Result<bool> {
    if !batch.storage_commitment_activations.is_empty()
        || !batch.storage_commitment_cancellations.is_empty()
    {
        let expected = chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.cobalt_authority_transitions,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.fastpay_recovery_bootstraps,
                &batch.vault_bridge_route_profile_activations,
                &batch.storage_commitment_activations,
                &batch.storage_commitment_cancellations,
            ),
        )?;
        return Ok(batch.batch_id == expected);
    }
    let expected = if batch.cobalt_authority_transitions.is_empty() {
        chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.fastpay_recovery_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?
    } else {
        chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.cobalt_authority_transitions,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.fastpay_recovery_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?
    };
    let five_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
    {
        Some(chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
                &batch.vault_bridge_route_profile_activations,
            ),
        )?)
    } else {
        None
    };
    let four_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
                &batch.fastswap_bootstraps,
            ),
        )?)
    } else {
        None
    };
    let three_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(
                &batch.amendments,
                &batch.validator_registry_updates,
                &batch.governance_agent_dry_runs,
            ),
        )?)
    } else {
        None
    };
    let two_tuple_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &(&batch.amendments, &batch.validator_registry_updates),
        )?)
    } else {
        None
    };
    let legacy_expected = if batch.cobalt_authority_transitions.is_empty()
        && batch.validator_registry_updates.is_empty()
        && batch.governance_agent_dry_runs.is_empty()
        && batch.fastswap_bootstraps.is_empty()
        && batch.fastpay_recovery_bootstraps.is_empty()
        && batch.vault_bridge_route_profile_activations.is_empty()
    {
        Some(chain_bound_action_batch_id_for_genesis_hash(
            genesis,
            genesis_hash_hex,
            "postfiat.governance_action_batch.v1",
            "governance",
            &batch.amendments,
        )?)
    } else {
        None
    };
    Ok(batch.batch_id == expected
        || five_tuple_expected.as_ref() == Some(&batch.batch_id)
        || four_tuple_expected.as_ref() == Some(&batch.batch_id)
        || three_tuple_expected.as_ref() == Some(&batch.batch_id)
        || two_tuple_expected.as_ref() == Some(&batch.batch_id)
        || legacy_expected.as_ref() == Some(&batch.batch_id))
}

pub(super) fn cobalt_domain(genesis: &Genesis) -> CobaltDomain {
    CobaltDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
    }
}

pub(super) fn mempool_batch_domain(genesis: &Genesis) -> MempoolBatchDomain {
    MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        root_accounts: genesis.root_account_hash.is_some(),
        account_verification_units: genesis.account_verification_units,
        fastpay_compact_filings: genesis.root_account_hash.is_some()
            && genesis.fastpay_compact_recovery_activation_height.is_some(),
    }
}

pub(super) fn verify_governance_amendment_evidence(
    genesis: &Genesis,
    amendment: &GovernanceAmendment,
) -> io::Result<()> {
    let domain = cobalt_domain(genesis);
    verify_cobalt_governance_amendment(&domain, amendment)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(super) const GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2: &[u8] =
    b"postfiat-l1-v2/governance-authorization/v2";

pub(super) fn governance_amendment_authorization_signing_bytes(
    amendment: &GovernanceAmendment,
    authorization: &SignedGovernanceAuthorizationV2,
) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        (
            SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2,
            "amendment",
            amendment.chain_id.as_str(),
            amendment.genesis_hash.as_str(),
            amendment.protocol_version,
            amendment.instance_id.as_str(),
            amendment.proposal_id.as_str(),
            amendment.proposer.as_str(),
            amendment.validators.as_slice(),
            amendment.quorum,
            amendment.kind.as_str(),
            amendment.value,
            amendment.activation_height,
            amendment.veto_until_height,
            amendment.paused,
        ),
        (
            authorization.old_registry_root.as_str(),
            authorization.committee_epoch,
            authorization.proposal_slot,
            authorization.expires_at_height,
            authorization.validator.as_str(),
            authorization.vote_id.as_str(),
            true,
            authorization.algorithm_id.as_str(),
        ),
    ))
    .map_err(invalid_data)
}

pub(super) fn validator_registry_update_authorization_signing_bytes(
    update: &ValidatorRegistryUpdateRecord,
    authorization: &SignedGovernanceAuthorizationV2,
) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&(
        (
            SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2,
            "validator_registry_update",
            update.chain_id.as_str(),
            update.genesis_hash.as_str(),
            update.protocol_version,
            update.instance_id.as_str(),
            update.proposal_id.as_str(),
            update.proposer.as_str(),
            update.validators.as_slice(),
            update.quorum,
            update.activation_height,
            update.previous_registry_root.as_str(),
            update.new_registry_root.as_str(),
            update.operation.as_str(),
            update.subject_node_id.as_str(),
        ),
        (
            update.previous_trust_graph_root.as_deref(),
            update.new_trust_graph_root.as_deref(),
            update.trust_graph_transition_id.as_deref(),
            update.previous_validators.as_slice(),
            update.new_validators.as_slice(),
            update.previous_record.as_ref(),
            update.new_record.as_ref(),
        ),
        (
            authorization.old_registry_root.as_str(),
            authorization.committee_epoch,
            authorization.proposal_slot,
            authorization.expires_at_height,
            authorization.validator.as_str(),
            authorization.vote_id.as_str(),
            true,
            authorization.algorithm_id.as_str(),
        ),
    ))
    .map_err(invalid_data)
}

fn verify_signed_governance_authorization_set<F>(
    independent_approval: bool,
    label: &str,
    validators: &[String],
    quorum: usize,
    support: &[String],
    votes: &[GovernanceVote],
    authorizations: &[SignedGovernanceAuthorizationV2],
    registry: &ValidatorRegistry,
    expected_registry_root: &str,
    expected_committee_epoch: u64,
    expected_proposal_slot: u64,
    signing_bytes: F,
) -> io::Result<()>
where
    F: Fn(&SignedGovernanceAuthorizationV2) -> io::Result<Vec<u8>>,
{
    if independent_approval {
        if !authorizations.is_empty() {
            return Err(invalid_data(
                "profile governance expects an independent quorum witness",
            ));
        }
        return Ok(());
    }
    if authorizations.len() != votes.len() || authorizations.len() != support.len() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} requires one signed governance authorization for every support vote"),
        ));
    }
    if authorizations.len() < quorum {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{label} signed governance authorization set is below quorum"),
        ));
    }
    let mut prior_validator: Option<&str> = None;
    for ((authorization, vote), support_validator) in authorizations.iter().zip(votes).zip(support)
    {
        if prior_validator.is_some_and(|prior| prior >= authorization.validator.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{label} signed authorizations must be sorted unique"),
            ));
        }
        prior_validator = Some(authorization.validator.as_str());
        if authorization.schema != SIGNED_GOVERNANCE_AUTHORIZATION_SCHEMA_V2
            || authorization.validator != *support_validator
            || authorization.validator != vote.validator
            || authorization.vote_id != vote.vote_id
            || !vote.accept
            || !validators.contains(&authorization.validator)
            || authorization.old_registry_root != expected_registry_root
            || authorization.committee_epoch != expected_committee_epoch
            || authorization.proposal_slot != expected_proposal_slot
            || authorization.expires_at_height < expected_proposal_slot
            || authorization.algorithm_id != ML_DSA_65_ALGORITHM
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{label} signed authorization binding mismatch"),
            ));
        }
        let record = validator_registry_record(registry, &authorization.validator)?;
        if record.algorithm_id != authorization.algorithm_id {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{label} signed authorization key algorithm mismatch"),
            ));
        }
        let public_key = decode_ml_dsa_65_public_key_hex(
            &format!("{label} validator public key"),
            &record.public_key_hex,
        )?;
        let signature = decode_ml_dsa_65_signature_hex(
            &format!("{label} authorization signature"),
            &authorization.signature_hex,
        )?;
        let message = signing_bytes(authorization)?;
        if !ml_dsa_65_verify_with_context(
            &public_key,
            &message,
            &signature,
            GOVERNANCE_AUTHORIZATION_SIGNATURE_CONTEXT_V2,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{label} signed authorization signature verification failed"),
            ));
        }
    }
    Ok(())
}

/// A release cap amendment or committee move admitted at `proposal_slot`
/// names a lane genesis configures, is declared by the active set at the
/// registry threshold, and names the slot as its activation height (design
/// sections 4.1 and 5.1); a committee move's epoch advances over the lane's
/// genesis epoch and its committed moves. Admission has no ledger: whether a
/// move binds the newest unfenced registered committee is checked at
/// ratification and again at block execution, which refuses it in the
/// block's receipt.
pub(super) fn verify_external_lane_amendment_admission(
    genesis: &Genesis,
    governance: &GovernanceState,
    active_validators: &[String],
    amendment: &GovernanceAmendment,
    proposal_slot: u64,
) -> io::Result<()> {
    let refusal = postfiat_types::external_lane_amendment_lane_refusal(
        &amendment.kind,
        genesis.external_lanes().iter().map(|lane| lane.id.as_str()),
    )
    .or_else(|| {
        postfiat_types::external_lane_amendment_authority_refusal(
            amendment,
            Some(active_validators),
        )
    })
    .or_else(|| {
        postfiat_types::external_lane_amendment_slot_refusal(amendment, Some(proposal_slot))
    })
    .or_else(|| {
        let (lane_id, _) =
            postfiat_types::external_lane_committee_amendment_parts(&amendment.kind)?;
        postfiat_types::external_lane_committee_epoch_refusal(
            genesis.external_lanes(),
            &governance.external_lane_committee_amendments(lane_id),
            &amendment.kind,
            amendment.value,
        )
    });
    match refusal {
        Some((code, message)) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{code}: {message}"),
        )),
        None => Ok(()),
    }
}

pub(super) fn requires_signed_pq_governance(amendment: &GovernanceAmendment) -> bool {
    postfiat_types::pq_fee_governance_kind(&amendment.kind)
        || postfiat_types::is_pq_quota_governance_kind(&amendment.kind)
}

pub(super) fn requires_pq_registry(
    amendment: &GovernanceAmendment,
    governance: &GovernanceState,
    height: u64,
) -> bool {
    requires_signed_pq_governance(amendment)
        || (amendment.kind == postfiat_types::PQ_REHEARSAL_V1
            && governance.pq_fee_schedule_in_force(height))
}

/// With the FastPay committee rules v1 in force, a batch carrying a FastPay
/// committee install must have its signatures checked on every path: live,
/// follower, and archived replay.
pub(super) fn fastpay_committee_rules_v1_require_signatures(
    governance: &GovernanceState,
    batch: &GovernanceActionBatch,
    height: u64,
) -> bool {
    !batch.fastpay_recovery_bootstraps.is_empty()
        && governance.fastpay_committee_rules_v1_active(height)
}

/// The FastPay committee rules v1, checked with the signatures:
/// - the install amendment's quorum is at least the BFT quorum of the active
///   validators, so at least that many distinct active validators sign it,
///   whatever quorum the amendment declares;
/// - the members are exactly the active validators, each with its currently
///   registered key;
/// - the committee has at least four members (one fault tolerated) and its
///   quorum is the BFT quorum for its size;
/// - its order window is 1,000 to 1,000,000 blocks long.
pub(super) fn verify_fastpay_committee_rules_v1(
    independent_approval: bool,
    validators: &[String],
    registry: &ValidatorRegistry,
    lane_members: &[String],
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
) -> io::Result<()> {
    verify_fastpay_committee_rules_v1_with_min_window(
        independent_approval,
        validators,
        registry,
        lane_members,
        bootstrap,
        postfiat_execution::FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1,
    )
}

/// `verify_fastpay_committee_rules_v1` with another shortest window, for the
/// prepare command's `--min-window-blocks` (test fixtures). The consensus
/// path always uses `FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1`.
pub(super) fn verify_fastpay_committee_rules_v1_with_min_window(
    independent_approval: bool,
    validators: &[String],
    registry: &ValidatorRegistry,
    lane_members: &[String],
    bootstrap: &postfiat_types::FastPayRecoveryGovernanceBootstrapV1,
    min_window_blocks: u64,
) -> io::Result<()> {
    let refuse = |message: String| Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
    let required = bft_quorum_threshold(validators.len()).map_err(invalid_data)?;
    if bootstrap.amendment.quorum < required
        || (!independent_approval && bootstrap.amendment.signed_authorizations.len() < required)
    {
        return refuse(format!(
            "fastpay_committee_rules_v1: a FastPay committee install needs signatures from at \
             least {required} of the {} active validators (amendment quorum {}, {} signed)",
            validators.len(),
            bootstrap.amendment.quorum,
            bootstrap.amendment.signed_authorizations.len()
        ));
    }
    let committee = &bootstrap.payload.committee;
    let size = committee.validators.len();
    if size < 4 {
        return refuse(format!(
            "fastpay_committee_rules_v1: a FastPay committee of {size} tolerates no fault; at \
             least 4 members are required"
        ));
    }
    let window = committee
        .new_orders_through_height
        .saturating_sub(committee.valid_from_height)
        .saturating_add(1);
    if window < min_window_blocks.min(postfiat_execution::FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1)
        || window > postfiat_execution::FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1
    {
        return refuse(format!(
            "fastpay_committee_rules_v1: an order window of {window} blocks is outside {}..={}",
            min_window_blocks.min(postfiat_execution::FASTPAY_COMMITTEE_MIN_WINDOW_BLOCKS_V1),
            postfiat_execution::FASTPAY_COMMITTEE_MAX_WINDOW_BLOCKS_V1
        ));
    }
    let committee_quorum = bft_quorum_threshold(size).map_err(invalid_data)?;
    if committee.quorum != committee_quorum {
        return refuse(format!(
            "fastpay_committee_rules_v1: committee quorum {} is not the BFT quorum {committee_quorum} \
             for {size} members",
            committee.quorum
        ));
    }
    verify_fastpay_lane_members(registry, lane_members, committee)
}

fn verify_fastpay_lane_members(
    registry: &ValidatorRegistry,
    lane_members: &[String],
    committee: &postfiat_types::FastPayRecoveryCommitteeV1,
) -> io::Result<()> {
    let refuse = |message: String| Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
    let mut active = lane_members.to_vec();
    active.sort();
    if committee
        .validators
        .iter()
        .map(|member| &member.validator_id)
        .ne(active.iter())
    {
        return refuse(
            "fastpay_committee_rules_v1: committee members must be exactly the active validators"
                .to_string(),
        );
    }
    for member in &committee.validators {
        let record = validator_registry_record(registry, &member.validator_id)?;
        if record.public_key_hex != member.public_key_hex
            || record.algorithm_id != member.algorithm_id
        {
            return refuse(format!(
                "fastpay_committee_rules_v1: {} committee key is not its registered validator key",
                member.validator_id
            ));
        }
    }
    Ok(())
}

/// Governance BFT quorum v1 admits a validator registry update only when no
/// other one is pending, and at most one per batch. Each update binds the
/// registry root of its signing time, so a second one recorded before the
/// first activates fails its previous-root check at activation and no node
/// could commit that block.
fn verify_one_pending_validator_registry_update(
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
) -> io::Result<()> {
    if batch.validator_registry_updates.len() > 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "governance_bft_quorum_v1: one validator registry update per governance batch",
        ));
    }
    if let Some(pending) =
        crate::execution_actions::pending_validator_registry_update(governance, proposal_slot)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "governance_bft_quorum_v1: validator registry update `{}` is pending until \
                 block {}; another one is refused until it activates",
                pending.update_id, pending.activation_height
            ),
        ));
    }
    // The update takes the only pending slot: it must be able to activate.
    for update in &batch.validator_registry_updates {
        if let Some(reason) = crate::execution_actions::gated_registry_update_refusal(
            Some(registry),
            update,
            proposal_slot,
        ) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
        }
    }
    Ok(())
}

fn check_quota_domains(genesis: &Genesis, batch: &GovernanceActionBatch) -> io::Result<()> {
    if batch.amendments.iter().any(|a| {
        postfiat_types::is_pq_quota_governance_kind(&a.kind)
            && crate::execution_actions::pq_governance_domain_rejection(a, Some(genesis)).is_some()
    }) {
        return Err(invalid_data(PqQuotaError::GovernanceDomain));
    }
    Ok(())
}

pub(super) fn verify_live_signed_governance_batch(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
) -> io::Result<()> {
    if batch.validator_decision_v1.is_some()
        || batch.validator_decision_v2.is_some()
        || crate::cobalt_authority::active(genesis, proposal_slot)
    {
        return Err(invalid_data(
            "validator decisions require the finalized parent",
        ));
    }
    if crate::fee_schedule_v1::active(genesis, governance, proposal_slot) {
        crate::fee_schedule_v1::governance_gate(batch).map_err(invalid_data)?;
    }
    check_quota_domains(genesis, batch)?;
    if let Some(change) = &batch.validator_change {
        if batch.root_approval.is_some() {
            return Err(invalid_data(
                "validator change cannot carry account root approval",
            ));
        }
        verify_validator_change_id(genesis, batch)?;
        return change
            .check_with_nonce(
                genesis,
                &genesis_hash(genesis),
                &governance.validator_changes,
                proposal_slot,
                governance.profile_governance_nonce,
            )
            .map_err(invalid_data);
    }
    if batch.profile_approval.is_none() || batch.root_approval.is_some() {
        crate::execution_actions::verify_account_governance(
            genesis,
            governance,
            batch,
            proposal_slot,
        )
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    verify_governance_action_authorizations(genesis, governance, registry, batch, proposal_slot)
}

pub(super) fn verify_governance_action_authorizations(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
) -> io::Result<()> {
    if crate::cobalt_authority::active(genesis, proposal_slot)
        || batch.validator_decision_v1.is_some()
        || batch.validator_decision_v2.is_some()
    {
        return Err(invalid_data(
            "validator decisions require the finalized parent",
        ));
    }
    verify_policy(genesis, governance, registry, batch, proposal_slot, false)
}

pub(super) fn verify_policy(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    batch: &GovernanceActionBatch,
    proposal_slot: u64,
    validator_quorum: bool,
) -> io::Result<()> {
    let independent = validator_quorum || batch.profile_approval.is_some();
    for amendment in &batch.amendments {
        if let Some((_, message)) =
            crate::execution_actions::pq_governance_domain_rejection(amendment, Some(genesis))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, message));
        }
    }
    verify_storage_commitment_action_bindings(genesis, batch)?;
    for activation in &batch.storage_commitment_activations {
        if activation.scheduling_block_height != proposal_slot {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "storage commitment activation scheduling height does not match proposal slot",
            ));
        }
    }
    for cancellation in &batch.storage_commitment_cancellations {
        if cancellation.cancellation_height != proposal_slot {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "storage commitment cancellation height does not match proposal slot",
            ));
        }
    }
    if !batch.validator_registry_updates.is_empty()
        && postfiat_types::governance_bft_quorum_v1_active(genesis, governance, proposal_slot)
    {
        verify_one_pending_validator_registry_update(governance, registry, batch, proposal_slot)?;
    }
    if !validator_quorum {
        match crate::cobalt_handoff::verify_governance_authority_batch(
            genesis,
            governance,
            registry,
            batch,
            proposal_slot,
        )? {
            crate::cobalt_handoff::GovernanceAuthorityBatchKind::Foundation => {}
            crate::cobalt_handoff::GovernanceAuthorityBatchKind::AuthorityTransition
            | crate::cobalt_handoff::GovernanceAuthorityBatchKind::CobaltValidatorTrustUpdate => {
                return Ok(())
            }
        }
    }
    let validators = active_validator_ids(governance)?;
    let registry_root = validator_registry_root(registry, &validators)?;
    let committee_epoch = governance
        .validator_registry_updates
        .iter()
        .filter(|update| update.activation_height < proposal_slot)
        .count() as u64;
    let bft_quorum_v1 =
        postfiat_types::governance_bft_quorum_v1_active(genesis, governance, proposal_slot);
    let subset: Vec<_> = batch
        .amendments
        .iter()
        .filter(|a| postfiat_types::is_pq_quota_governance_kind(&a.kind))
        .collect();
    if !subset.is_empty() {
        if !bft_quorum_v1 || independent {
            return Err(invalid_data(PqQuotaError::GovernanceQuorum));
        }
        for a in &subset {
            verify_signed_governance_authorization_set(
                false,
                "PQ quota",
                &validators,
                a.quorum,
                &a.support,
                &a.votes,
                &a.signed_authorizations,
                registry,
                &registry_root,
                committee_epoch,
                proposal_slot,
                |auth| governance_amendment_authorization_signing_bytes(a, auth),
            )
            .map_err(|_| invalid_data(PqQuotaError::GovernanceQuorum))?;
        }
        governance
            .validate_pq_quota_governance_subset(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
                proposal_slot,
                &validators,
                bft_quorum_v1,
                &subset,
            )
            .map_err(invalid_data)?;
    }
    let bft_required = bft_quorum_threshold(validators.len()).map_err(invalid_data)?;
    // With the governance BFT quorum v1 every signed action needs a declared
    // quorum of at least the BFT quorum of the active validators. The
    // authorization-set check below then requires that many distinct valid
    // signatures from them, one per supporter.
    let require_bft = |label: &str, declared: usize, signed: usize| -> io::Result<()> {
        if bft_quorum_v1 && (declared < bft_required || (!independent && signed < bft_required)) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "governance_bft_quorum_v1: {label} needs a declared quorum and signatures \
                     from at least {bft_required} of the {} active validators (declared \
                     {declared}, {signed} signed)",
                    validators.len()
                ),
            ));
        }
        Ok(())
    };
    if bft_quorum_v1 && !batch.governance_agent_dry_runs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "governance_bft_quorum_v1: unsigned governance agent dry-run records are refused",
        ));
    }
    for amendment in &batch.amendments {
        if postfiat_types::solana_exit::is_decision(
            &amendment.kind,
            crate::solana_exit_governance::second_release(genesis, proposal_slot),
        ) {
            crate::solana_exit_governance::validate_decision(
                genesis,
                governance,
                amendment,
                proposal_slot,
                independent,
            )
            .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e))?;
        }
        if requires_pq_registry(amendment, governance, proposal_slot) {
            validate_governance_genesis_quorum(amendment.quorum, validators.len())?;
        }
        if amendment.kind == postfiat_types::PQ_EXIT_FREEZE_UNTIL_V1 {
            let required = postfiat_types::pq_exit_freeze_quorum(validators.len());
            if amendment.quorum < required {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "pq_exit_freeze_threshold: requires elevated quorum {required}/{} (got {})",
                        validators.len(),
                        amendment.quorum
                    ),
                ));
            }
            if amendment.value != 0
                && u64::from(amendment.value)
                    > proposal_slot.saturating_add(postfiat_types::MAX_PQ_EXIT_FREEZE_BLOCKS)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pq_exit_freeze_exceeds_cap",
                ));
            }
        }
        verify_external_lane_amendment_admission(
            genesis,
            governance,
            &validators,
            amendment,
            proposal_slot,
        )?;
        crate::solana_exit_governance::refuse_unreleased_kind(genesis, amendment, proposal_slot)?;
        postfiat_consensus_cobalt::verify_governance_amendment_at(
            &cobalt_domain(genesis),
            amendment,
            proposal_slot,
        )
        .map_err(invalid_data)?;
        if amendment.validators != validators {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "governance amendment validator set does not match the old active registry",
            ));
        }
        require_bft(
            "governance amendment",
            amendment.quorum,
            amendment.signed_authorizations.len(),
        )?;
        // The complete quota subset was authenticated before lifecycle checks.
        if postfiat_types::is_pq_quota_governance_kind(&amendment.kind) {
            continue;
        }
        verify_signed_governance_authorization_set(
            independent,
            "governance amendment",
            &amendment.validators,
            amendment.quorum,
            &amendment.support,
            &amendment.votes,
            &amendment.signed_authorizations,
            registry,
            &registry_root,
            committee_epoch,
            proposal_slot,
            |authorization| {
                governance_amendment_authorization_signing_bytes(amendment, authorization)
            },
        )?;
    }
    for update in &batch.validator_registry_updates {
        let domain = cobalt_domain(genesis);
        verify_cobalt_validator_registry_update(&domain, update)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if update.validators != validators || update.previous_registry_root != registry_root {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "validator registry update does not bind the old active registry",
            ));
        }
        require_bft(
            "validator registry update",
            update.quorum,
            update.signed_authorizations.len(),
        )?;
        verify_signed_governance_authorization_set(
            independent,
            "validator registry update",
            &update.validators,
            update.quorum,
            &update.support,
            &update.votes,
            &update.signed_authorizations,
            registry,
            &registry_root,
            committee_epoch,
            proposal_slot,
            |authorization| {
                validator_registry_update_authorization_signing_bytes(update, authorization)
            },
        )?;
    }
    for bootstrap in &batch.fastswap_bootstraps {
        let amendment = &bootstrap.amendment;
        if amendment.validators != validators {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "FastSwap governance bootstrap validator set does not match the old active registry",
            ));
        }
        require_bft(
            "FastSwap governance bootstrap",
            amendment.quorum,
            amendment.signed_authorizations.len(),
        )?;
        verify_signed_governance_authorization_set(
            independent,
            "FastSwap governance bootstrap",
            &amendment.validators,
            amendment.quorum,
            &amendment.support,
            &amendment.votes,
            &amendment.signed_authorizations,
            registry,
            &registry_root,
            committee_epoch,
            proposal_slot,
            |authorization| {
                governance_amendment_authorization_signing_bytes(amendment, authorization)
            },
        )?;
    }
    for bootstrap in &batch.fastpay_recovery_bootstraps {
        let amendment = &bootstrap.amendment;
        if amendment.validators != validators {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "FastPay recovery bootstrap validator set does not match the active registry",
            ));
        }
        require_bft(
            "FastPay recovery governance bootstrap",
            amendment.quorum,
            amendment.signed_authorizations.len(),
        )?;
        let committee_rules = governance.fastpay_committee_rules_v1_active(proposal_slot);
        if committee_rules || genesis.validator_profile.is_some() {
            let lane = lane_registry_at(genesis, governance, registry, proposal_slot)?;
            let lane_members = lane_validator_ids(genesis, &lane, &validators);
            if committee_rules {
                verify_fastpay_committee_rules_v1(
                    independent,
                    &validators,
                    &lane,
                    &lane_members,
                    bootstrap,
                )?;
            } else if lane_members.len() != validators.len()
                || bootstrap.payload.committee.validators.len() != validators.len()
            {
                verify_fastpay_lane_members(&lane, &lane_members, &bootstrap.payload.committee)?;
            }
        }
        verify_signed_governance_authorization_set(
            independent,
            "FastPay recovery governance bootstrap",
            &amendment.validators,
            amendment.quorum,
            &amendment.support,
            &amendment.votes,
            &amendment.signed_authorizations,
            registry,
            &registry_root,
            committee_epoch,
            proposal_slot,
            |authorization| {
                governance_amendment_authorization_signing_bytes(amendment, authorization)
            },
        )?;
    }
    for activation in &batch.vault_bridge_route_profile_activations {
        let amendment = &activation.amendment;
        // This signature verifier is also used by archive replay. V1 live
        // admission is rejected by verify_governance_action_batch_id; V2 must
        // bind the bootstrap here even when called independently.
        activation
            .validate_for_replay()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if amendment.validators != validators {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "vault bridge route profile validator set does not match the old active registry",
            ));
        }
        if amendment
            .kind
            .ends_with(postfiat_types::solana_exit::custody(&genesis.chain_id).profile_hash)
            && activation.profile
                == postfiat_types::solana_exit::custody(&genesis.chain_id).descriptor()
            && postfiat_types::solana_exit::release_height(
                &genesis.chain_id,
                &genesis_hash(genesis),
            )
            .is_some_and(|release| proposal_slot >= release)
        {
            crate::solana_exit_governance::require_registration(
                genesis,
                amendment,
                &validators,
                independent,
                batch.validator_decision_v2.is_some(),
            )
            .map_err(|message| io::Error::new(io::ErrorKind::PermissionDenied, message))?;
        }
        require_bft(
            "vault bridge route profile activation",
            amendment.quorum,
            amendment.signed_authorizations.len(),
        )?;
        verify_signed_governance_authorization_set(
            independent,
            "vault bridge route profile activation",
            &amendment.validators,
            amendment.quorum,
            &amendment.support,
            &amendment.votes,
            &amendment.signed_authorizations,
            registry,
            &registry_root,
            committee_epoch,
            proposal_slot,
            |authorization| {
                governance_amendment_authorization_signing_bytes(amendment, authorization)
            },
        )?;
    }
    Ok(())
}

pub(super) fn chain_bound_action_batch_id<T: Serialize>(
    genesis: &Genesis,
    hash_domain: &str,
    batch_kind: &str,
    payload: &T,
) -> io::Result<String> {
    chain_bound_action_batch_id_for_genesis_hash(
        genesis,
        &genesis_hash(genesis),
        hash_domain,
        batch_kind,
        payload,
    )
}

pub(super) fn chain_bound_action_batch_id_for_genesis_hash<T: Serialize>(
    genesis: &Genesis,
    genesis_hash_hex: &str,
    hash_domain: &str,
    batch_kind: &str,
    payload: &T,
) -> io::Result<String> {
    let encoded = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash_hex,
        genesis.protocol_version,
        batch_kind,
        payload,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex(hash_domain, &encoded))
}

pub(super) fn write_governance_action_batch_file(
    path: &Path,
    batch: &GovernanceActionBatch,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(batch).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_governance_action_batch_file(path: &Path) -> io::Result<GovernanceActionBatch> {
    read_json_file(path, "governance action batch")
}

pub(super) fn read_operator_manifest_file(path: &Path) -> io::Result<OperatorManifest> {
    let raw = read_bounded_json_text_file(path, "operator manifest")?;
    reject_operator_manifest_private_material(&raw)?;
    serde_json::from_str(&raw).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "failed to parse operator manifest `{}`: {error}",
                path.display()
            ),
        )
    })
}

pub(super) fn write_operator_manifest_file(
    path: &Path,
    manifest: &OperatorManifest,
) -> io::Result<()> {
    reject_operator_manifest_private_material(
        &serde_json::to_string(manifest).map_err(invalid_data)?,
    )?;
    verify_operator_manifest_record(manifest, path)?;
    let json = serde_json::to_string_pretty(manifest).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn write_governance_genesis_bundle_file(
    path: &Path,
    bundle: &GovernanceGenesisBundle,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(bundle).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_governance_genesis_bundle_file(
    path: &Path,
) -> io::Result<GovernanceGenesisBundle> {
    read_json_file(path, "governance genesis bundle")
}

pub(super) fn write_validator_registry_update_file(
    path: &Path,
    update: &ValidatorRegistryUpdateRecord,
) -> io::Result<()> {
    let json = serde_json::to_string_pretty(update).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_validator_registry_update_file(
    path: &Path,
) -> io::Result<ValidatorRegistryUpdateRecord> {
    read_json_file(path, "validator registry update")
}

pub(super) fn canonical_governance_replay_batch_payload_json(
    batch_kind: &str,
    batch_file: &Path,
) -> io::Result<String> {
    match normalize_block_proposal_batch_kind(Some(batch_kind))? {
        BATCH_KIND_TRANSPARENT => {
            let batch = read_batch_file(batch_file)?;
            serde_json::to_string(&batch).map_err(invalid_data)
        }
        BATCH_KIND_GOVERNANCE => {
            let batch = read_governance_action_batch_file(batch_file)?;
            serde_json::to_string(&batch).map_err(invalid_data)
        }
        BATCH_KIND_SHIELDED => {
            let batch = read_shielded_action_batch_file(batch_file)?;
            serde_json::to_string(&batch).map_err(invalid_data)
        }
        BATCH_KIND_BRIDGE => {
            let batch = read_bridge_action_batch_file(batch_file)?;
            serde_json::to_string(&batch).map_err(invalid_data)
        }
        _ => unreachable!("normalize_block_proposal_batch_kind only returns supported kinds"),
    }
}

pub(super) fn resolve_governance_replay_path(
    package_file: &Path,
    path: &str,
) -> io::Result<PathBuf> {
    if path.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "governance replay package contains an empty path",
        ));
    }
    let path = PathBuf::from(path);
    if path.is_absolute() {
        return Ok(path);
    }
    Ok(package_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(path))
}

pub(super) fn governance_replay_path_reference(package_file: &Path, path: &Path) -> String {
    let package_dir = package_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let (Ok(package_dir), Ok(path)) = (
        std::fs::canonicalize(package_dir),
        std::fs::canonicalize(path),
    ) {
        if let Ok(relative) = path.strip_prefix(&package_dir) {
            return relative.to_string_lossy().into_owned();
        }
        return path.to_string_lossy().into_owned();
    }
    if let Ok(relative) = path.strip_prefix(package_dir) {
        return relative.to_string_lossy().into_owned();
    }
    if path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .is_some_and(|parent| parent == package_dir)
    {
        if let Some(file_name) = path.file_name() {
            return file_name.to_string_lossy().into_owned();
        }
    }
    path.to_string_lossy().into_owned()
}

#[derive(Serialize)]
pub(super) struct OperatorManifestSigningPayload<'a> {
    pub(super) schema: &'a str,
    pub(super) chain_id: &'a str,
    pub(super) network: &'a str,
    pub(super) validator_id: &'a str,
    pub(super) master_public_key_hex: &'a str,
    pub(super) hot_public_key_hex: &'a str,
    pub(super) algorithm_id: &'a str,
    pub(super) key_role: &'a str,
    pub(super) operator: &'a str,
    pub(super) contact: &'a str,
    pub(super) infrastructure: &'a OperatorInfrastructureLabels,
    pub(super) rotation_state: &'a str,
    pub(super) effective_height: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cobalt_trust: Option<&'a OperatorCobaltTrustBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) independence_evidence: Option<&'a OperatorIndependenceEvidence>,
    pub(super) manifest_signing_key_hex: &'a str,
}

#[derive(Serialize)]
pub(super) struct OperatorManifestHashPayload<'a> {
    pub(super) signing_payload: OperatorManifestSigningPayload<'a>,
    pub(super) signature_hex: &'a str,
}

#[derive(Serialize)]
pub(super) struct GovernanceGenesisBundleHashPayload<'a> {
    pub(super) schema: &'a str,
    pub(super) chain_id: &'a str,
    pub(super) genesis_hash: &'a str,
    pub(super) protocol_version: u32,
    pub(super) network: &'a str,
    pub(super) validators: &'a [String],
    pub(super) validator_count: usize,
    pub(super) quorum: usize,
    pub(super) registry_root: &'a str,
    pub(super) registry_records: &'a [ValidatorRegistryRecord],
    pub(super) operator_manifests: &'a [GovernanceGenesisOperatorManifestRef],
}

pub(super) fn verify_operator_manifest_record(
    manifest: &OperatorManifest,
    manifest_file: &Path,
) -> io::Result<OperatorManifestVerifyReport> {
    validate_operator_manifest_fields(manifest)?;
    let signer_public_key = decode_ml_dsa_65_public_key_hex(
        "operator manifest signing key",
        &manifest.manifest_signing_key_hex,
    )?;
    let signature =
        decode_ml_dsa_65_signature_hex("operator manifest signature", &manifest.signature_hex)?;
    let signing_payload = operator_manifest_signing_payload_bytes(manifest)?;
    let signature_context = operator_manifest_signature_context(&manifest.schema)?;
    let signature_verified = ml_dsa_65_verify_with_context(
        &signer_public_key,
        &signing_payload,
        &signature,
        signature_context,
    );
    if !signature_verified {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest signature verification failed",
        ));
    }
    let expected_manifest_hash = operator_manifest_hash(manifest)?;
    if manifest.manifest_hash != expected_manifest_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest hash mismatch",
        ));
    }
    Ok(OperatorManifestVerifyReport {
        schema: OPERATOR_MANIFEST_VERIFY_REPORT_SCHEMA.to_string(),
        verified: true,
        manifest_file: manifest_file.display().to_string(),
        manifest_hash: manifest.manifest_hash.clone(),
        chain_id: manifest.chain_id.clone(),
        network: manifest.network.clone(),
        validator_id: manifest.validator_id.clone(),
        algorithm_id: manifest.algorithm_id.clone(),
        key_role: manifest.key_role.clone(),
        rotation_state: manifest.rotation_state.clone(),
        effective_height: manifest.effective_height,
        hot_public_key_hex: manifest.hot_public_key_hex.clone(),
        cobalt_trust: manifest.cobalt_trust.clone(),
        independence_evidence: manifest.independence_evidence.clone(),
        manifest_signer_matches_master: manifest.manifest_signing_key_hex
            == manifest.master_public_key_hex,
        signature_verified: true,
        redaction_checked: true,
    })
}

pub(super) fn validate_operator_manifest_fields(manifest: &OperatorManifest) -> io::Result<()> {
    validate_operator_manifest_fields_for_signing(manifest)?;
    decode_ml_dsa_65_signature_hex("operator manifest signature", &manifest.signature_hex)?;
    validate_hex_string("operator manifest hash", &manifest.manifest_hash, Some(96))?;
    Ok(())
}

pub(super) fn validate_operator_manifest_fields_for_signing(
    manifest: &OperatorManifest,
) -> io::Result<()> {
    if !matches!(
        manifest.schema.as_str(),
        OPERATOR_MANIFEST_FILE_SCHEMA_V1 | OPERATOR_MANIFEST_FILE_SCHEMA
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported operator manifest schema `{}`", manifest.schema),
        ));
    }
    validate_manifest_text_field("operator manifest chain id", &manifest.chain_id)?;
    validate_manifest_text_field("operator manifest network", &manifest.network)?;
    validate_manifest_text_field("operator manifest validator id", &manifest.validator_id)?;
    validate_manifest_text_field("operator manifest key role", &manifest.key_role)?;
    validate_manifest_text_field("operator manifest operator", &manifest.operator)?;
    validate_manifest_text_field("operator manifest contact", &manifest.contact)?;
    validate_manifest_text_field("operator manifest rotation state", &manifest.rotation_state)?;
    if let Some(cobalt_trust) = &manifest.cobalt_trust {
        validate_operator_cobalt_trust_binding(cobalt_trust)?;
    }
    if let Some(evidence) = &manifest.independence_evidence {
        validate_operator_independence_evidence(
            evidence,
            manifest.schema == OPERATOR_MANIFEST_FILE_SCHEMA,
        )?;
    }
    validate_manifest_text_field(
        "operator manifest provider group",
        &manifest.infrastructure.provider_group,
    )?;
    validate_manifest_text_field(
        "operator manifest region group",
        &manifest.infrastructure.region_group,
    )?;
    validate_manifest_text_field(
        "operator manifest jurisdiction group",
        &manifest.infrastructure.jurisdiction_group,
    )?;
    validate_manifest_text_field(
        "operator manifest legal domain group",
        &manifest.infrastructure.legal_domain_group,
    )?;
    validate_manifest_text_field(
        "operator manifest funding domain group",
        &manifest.infrastructure.funding_domain_group,
    )?;
    if manifest.algorithm_id != ML_DSA_65_ALGORITHM {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "operator manifest uses unsupported algorithm `{}`",
                manifest.algorithm_id
            ),
        ));
    }
    if manifest.key_role != "validator-hot" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest key role must be validator-hot",
        ));
    }
    if !matches!(
        manifest.rotation_state.as_str(),
        "active" | "staged" | "retiring" | "suspended" | "removed"
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest rotation state is unsupported",
        ));
    }
    decode_ml_dsa_65_public_key_hex(
        "operator manifest master public key",
        &manifest.master_public_key_hex,
    )?;
    decode_ml_dsa_65_public_key_hex(
        "operator manifest hot public key",
        &manifest.hot_public_key_hex,
    )?;
    decode_ml_dsa_65_public_key_hex(
        "operator manifest signing key",
        &manifest.manifest_signing_key_hex,
    )?;
    if manifest.manifest_signing_key_hex != manifest.master_public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest signer must match master public key in v1",
        ));
    }
    Ok(())
}

pub(super) fn operator_cobalt_trust_binding_from_options(
    trust_graph_root: Option<String>,
    trust_graph_version: Option<u64>,
    trust_view_id: Option<String>,
    trust_view_version: Option<u64>,
) -> io::Result<Option<OperatorCobaltTrustBinding>> {
    let any_set = trust_graph_root.is_some()
        || trust_graph_version.is_some()
        || trust_view_id.is_some()
        || trust_view_version.is_some();
    if !any_set {
        return Ok(None);
    }
    let cobalt_trust = OperatorCobaltTrustBinding {
        trust_graph_root: trust_graph_root.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "operator manifest Cobalt metadata requires --trust-graph-root",
            )
        })?,
        trust_graph_version: trust_graph_version.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "operator manifest Cobalt metadata requires --trust-graph-version",
            )
        })?,
        trust_view_id: trust_view_id.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "operator manifest Cobalt metadata requires --trust-view-id",
            )
        })?,
        trust_view_version: trust_view_version.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "operator manifest Cobalt metadata requires --trust-view-version",
            )
        })?,
    };
    validate_operator_cobalt_trust_binding(&cobalt_trust)?;
    Ok(Some(cobalt_trust))
}

pub(super) fn validate_operator_cobalt_trust_binding(
    cobalt_trust: &OperatorCobaltTrustBinding,
) -> io::Result<()> {
    validate_hex_string(
        "operator manifest Cobalt trust graph root",
        &cobalt_trust.trust_graph_root,
        Some(96),
    )?;
    if cobalt_trust.trust_graph_version == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest Cobalt trust graph version must be nonzero",
        ));
    }
    validate_hex_string(
        "operator manifest Cobalt trust view id",
        &cobalt_trust.trust_view_id,
        Some(96),
    )?;
    if cobalt_trust.trust_view_version == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest Cobalt trust view version must be nonzero",
        ));
    }
    Ok(())
}

pub(super) fn validate_operator_independence_evidence(
    evidence: &OperatorIndependenceEvidence,
    require_custody_attestation: bool,
) -> io::Result<()> {
    validate_hex_string(
        "operator independence Section 2 packet root",
        &evidence.section2_packet_root,
        Some(64),
    )?;
    validate_hex_string(
        "operator independence source commit",
        &evidence.source_commit,
        Some(40),
    )?;
    validate_hex_string(
        "operator independence release binary SHA-256",
        &evidence.release_binary_sha256,
        Some(64),
    )?;
    for (label, value) in [
        (
            "operator independence onboarding challenge id",
            &evidence.onboarding_challenge_id,
        ),
        (
            "operator independence provider account fingerprint",
            &evidence.provider_account_fingerprint,
        ),
        (
            "operator independence host admin fingerprint",
            &evidence.host_admin_fingerprint,
        ),
        (
            "operator independence key custody fingerprint",
            &evidence.key_custody_fingerprint,
        ),
        (
            "operator independence provider attestation hash",
            &evidence.provider_attestation_hash,
        ),
        (
            "operator independence host-control attestation hash",
            &evidence.host_control_attestation_hash,
        ),
    ] {
        validate_hex_string(label, value, Some(64))?;
    }
    if require_custody_attestation || !evidence.custody_attestation_hash.is_empty() {
        validate_hex_string(
            "operator independence custody attestation hash",
            &evidence.custody_attestation_hash,
            Some(64),
        )?;
    }
    Ok(())
}

pub(super) fn operator_manifest_signature_context(schema: &str) -> io::Result<&'static [u8]> {
    match schema {
        OPERATOR_MANIFEST_FILE_SCHEMA_V1 => Ok(OPERATOR_MANIFEST_SIGNATURE_CONTEXT_V1),
        OPERATOR_MANIFEST_FILE_SCHEMA => Ok(OPERATOR_MANIFEST_SIGNATURE_CONTEXT),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported operator manifest schema `{schema}`"),
        )),
    }
}

pub(super) fn validate_operator_manifest_for_genesis(
    manifest: &OperatorManifest,
    genesis: &Genesis,
    network: &str,
    validator_id: &str,
    registry_record: &ValidatorRegistryRecord,
) -> io::Result<()> {
    if manifest.chain_id != genesis.chain_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest chain id mismatch",
        ));
    }
    if manifest.network != network {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest network mismatch",
        ));
    }
    if manifest.validator_id != validator_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest validator id mismatch",
        ));
    }
    if manifest.rotation_state != "active" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "genesis operator manifest rotation state must be active",
        ));
    }
    if manifest.effective_height != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "genesis operator manifest effective height must be zero",
        ));
    }
    if manifest.hot_public_key_hex != registry_record.public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest hot public key does not match validator registry",
        ));
    }
    Ok(())
}

pub(super) fn validate_governance_genesis_manifest_ref(
    manifest: &OperatorManifest,
    manifest_ref: &GovernanceGenesisOperatorManifestRef,
) -> io::Result<()> {
    if manifest.manifest_hash != manifest_ref.manifest_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis operator manifest hash mismatch",
        ));
    }
    if manifest.hot_public_key_hex != manifest_ref.hot_public_key_hex {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis operator manifest hot key mismatch",
        ));
    }
    if manifest.cobalt_trust != manifest_ref.cobalt_trust {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis operator manifest Cobalt trust metadata mismatch",
        ));
    }
    if manifest.independence_evidence != manifest_ref.independence_evidence {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis operator manifest independence evidence mismatch",
        ));
    }
    if manifest.infrastructure.provider_group != manifest_ref.provider_group
        || manifest.infrastructure.region_group != manifest_ref.region_group
        || manifest.infrastructure.jurisdiction_group != manifest_ref.jurisdiction_group
        || manifest.infrastructure.legal_domain_group != manifest_ref.legal_domain_group
        || manifest.infrastructure.funding_domain_group != manifest_ref.funding_domain_group
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis operator manifest infrastructure labels mismatch",
        ));
    }
    Ok(())
}

pub(super) fn validate_governance_genesis_cobalt_trust(
    operator_manifests: &[GovernanceGenesisOperatorManifestRef],
) -> io::Result<()> {
    let with_cobalt_trust = operator_manifests
        .iter()
        .filter(|manifest| manifest.cobalt_trust.is_some())
        .count();
    if with_cobalt_trust == 0 {
        return Ok(());
    }
    if with_cobalt_trust != operator_manifests.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis manifests must either all omit or all include Cobalt trust metadata",
        ));
    }

    let first = operator_manifests[0]
        .cobalt_trust
        .as_ref()
        .expect("count checked");
    let mut trust_view_ids = BTreeSet::new();
    for manifest in operator_manifests {
        let cobalt_trust = manifest.cobalt_trust.as_ref().expect("count checked");
        validate_operator_cobalt_trust_binding(cobalt_trust)?;
        if cobalt_trust.trust_graph_root != first.trust_graph_root
            || cobalt_trust.trust_graph_version != first.trust_graph_version
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance genesis manifests contain stale or mixed Cobalt trust graph metadata",
            ));
        }
        if !trust_view_ids.insert(cobalt_trust.trust_view_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "governance genesis manifests contain duplicate Cobalt trust view id",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_governance_genesis_quorum(
    quorum: usize,
    validator_count: usize,
) -> io::Result<()> {
    if quorum == 0 || quorum > validator_count {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "governance genesis quorum must be between 1 and validator count",
        ));
    }
    let minimum = bft_quorum_threshold(validator_count).map_err(invalid_data)?;
    if quorum < minimum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("governance genesis quorum must be at least BFT threshold {minimum}"),
        ));
    }
    Ok(())
}

pub(super) fn validate_manifest_text_field(label: &str, value: &str) -> io::Result<()> {
    if value.is_empty() || value.trim() != value {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} must be nonempty and trimmed"),
        ));
    }
    if value.len() > MAX_OPERATOR_MANIFEST_TEXT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} exceeds {MAX_OPERATOR_MANIFEST_TEXT_BYTES} bytes"),
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} contains a control character"),
        ));
    }
    Ok(())
}

pub(super) fn reject_operator_manifest_private_material(raw: &str) -> io::Result<()> {
    let lower = raw.to_ascii_lowercase();
    let sensitive_markers = [
        "private_key_hex",
        "seed_hex",
        "mnemonic",
        "password",
        "secret_access_key",
        "ssh_cred",
        "machine_1_private_key",
        "machine_2_private_key",
        "machine_3_private_key",
        "machine_4_private_key",
        "machine_5_private_key",
    ];
    if sensitive_markers
        .iter()
        .any(|marker| lower.contains(marker))
        || (raw.contains("BEGIN ") && raw.contains("PRIVATE KEY"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "operator manifest contains private material marker",
        ));
    }
    Ok(())
}

pub(super) fn operator_manifest_signing_payload_bytes(
    manifest: &OperatorManifest,
) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&operator_manifest_signing_payload(manifest)).map_err(invalid_data)
}

pub(super) fn operator_manifest_signing_payload(
    manifest: &OperatorManifest,
) -> OperatorManifestSigningPayload<'_> {
    OperatorManifestSigningPayload {
        schema: manifest.schema.as_str(),
        chain_id: manifest.chain_id.as_str(),
        network: manifest.network.as_str(),
        validator_id: manifest.validator_id.as_str(),
        master_public_key_hex: manifest.master_public_key_hex.as_str(),
        hot_public_key_hex: manifest.hot_public_key_hex.as_str(),
        algorithm_id: manifest.algorithm_id.as_str(),
        key_role: manifest.key_role.as_str(),
        operator: manifest.operator.as_str(),
        contact: manifest.contact.as_str(),
        infrastructure: &manifest.infrastructure,
        rotation_state: manifest.rotation_state.as_str(),
        effective_height: manifest.effective_height,
        cobalt_trust: manifest.cobalt_trust.as_ref(),
        independence_evidence: manifest.independence_evidence.as_ref(),
        manifest_signing_key_hex: manifest.manifest_signing_key_hex.as_str(),
    }
}

pub(super) fn operator_manifest_hash(manifest: &OperatorManifest) -> io::Result<String> {
    let payload = OperatorManifestHashPayload {
        signing_payload: operator_manifest_signing_payload(manifest),
        signature_hex: manifest.signature_hex.as_str(),
    };
    let encoded = serde_json::to_vec(&payload).map_err(invalid_data)?;
    let domain = match manifest.schema.as_str() {
        OPERATOR_MANIFEST_FILE_SCHEMA_V1 => "postfiat.operator_manifest.v1",
        OPERATOR_MANIFEST_FILE_SCHEMA => "postfiat.operator_manifest.v2",
        schema => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported operator manifest schema `{schema}`"),
            ));
        }
    };
    Ok(hash_hex(domain, &encoded))
}

pub(super) fn governance_genesis_bundle_hash(
    bundle: &GovernanceGenesisBundle,
) -> io::Result<String> {
    let payload = GovernanceGenesisBundleHashPayload {
        schema: bundle.schema.as_str(),
        chain_id: bundle.chain_id.as_str(),
        genesis_hash: bundle.genesis_hash.as_str(),
        protocol_version: bundle.protocol_version,
        network: bundle.network.as_str(),
        validators: &bundle.validators,
        validator_count: bundle.validator_count,
        quorum: bundle.quorum,
        registry_root: bundle.registry_root.as_str(),
        registry_records: &bundle.registry_records,
        operator_manifests: &bundle.operator_manifests,
    };
    let encoded = serde_json::to_vec(&payload).map_err(invalid_data)?;
    Ok(hash_hex("postfiat.governance_genesis_bundle.v1", &encoded))
}

pub(super) fn decode_ml_dsa_65_public_key_hex(label: &str, value: &str) -> io::Result<Vec<u8>> {
    validate_hex_string(label, value, Some(ML_DSA_65_PUBLIC_KEY_BYTES * 2))?;
    let bytes = hex_to_bytes(value).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} has invalid hex: {error}"),
        )
    })?;
    ml_dsa_65_validate_public_key(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} is not a valid ML-DSA-65 public key: {error}"),
        )
    })?;
    Ok(bytes)
}

pub(super) fn decode_ml_dsa_65_signature_hex(label: &str, value: &str) -> io::Result<Vec<u8>> {
    validate_hex_string(label, value, Some(ML_DSA_65_SIGNATURE_BYTES * 2))?;
    hex_to_bytes(value).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} has invalid hex: {error}"),
        )
    })
}

pub(super) fn validate_hex_string(
    label: &str,
    value: &str,
    expected_len: Option<usize>,
) -> io::Result<()> {
    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} must be nonempty"),
        ));
    }
    if expected_len.is_some_and(|len| value.len() != len) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label} has length {}, expected {}",
                value.len(),
                expected_len.unwrap()
            ),
        ));
    }
    if !value
        .as_bytes()
        .iter()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} must be lowercase hex"),
        ));
    }
    Ok(())
}

pub(super) fn display_relative_artifact_path(base_dir: &Path, artifact_file: &Path) -> String {
    artifact_file
        .strip_prefix(base_dir)
        .unwrap_or(artifact_file)
        .display()
        .to_string()
}

pub(super) fn resolve_governance_genesis_path(
    bundle_file: &Path,
    path: &str,
) -> io::Result<PathBuf> {
    if path.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "governance genesis bundle contains an empty path",
        ));
    }
    let path = PathBuf::from(path);
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "governance genesis bundle path must not contain parent components",
        ));
    }
    if path.is_absolute() {
        return Ok(path);
    }
    Ok(bundle_file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(path))
}

pub(super) fn read_validator_registry_entry_file(
    path: &Path,
) -> io::Result<ValidatorRegistryEntry> {
    read_json_file(path, "validator registry entry")
}

pub(super) fn write_amendment_file(path: &Path, amendment: &GovernanceAmendment) -> io::Result<()> {
    let json = serde_json::to_string_pretty(amendment).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_amendment_file(path: &Path) -> io::Result<GovernanceAmendment> {
    read_json_file(path, "governance amendment")
}

pub(super) fn write_snapshot_manifest(path: &Path, manifest: &SnapshotManifest) -> io::Result<()> {
    let json = serde_json::to_string_pretty(manifest).map_err(invalid_data)?;
    atomic_write(path, format!("{json}\n"))
}

pub(super) fn read_snapshot_manifest(path: &Path) -> io::Result<SnapshotManifest> {
    read_json_file(path, "snapshot manifest")
}

pub(super) fn read_json_file<T: DeserializeOwned>(path: &Path, label: &str) -> io::Result<T> {
    let raw = read_bounded_json_text_file(path, label)?;
    serde_json::from_str(&raw).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to parse {label} `{}`: {error}", path.display()),
        )
    })
}

pub(super) fn read_bounded_json_text_file(path: &Path, label: &str) -> io::Result<String> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("failed to stat {label} `{}`: {error}", path.display()),
        )
    })?;
    if metadata.len() > MAX_LOCAL_JSON_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label} `{}` exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes",
                path.display()
            ),
        ));
    }
    let raw = std::fs::read_to_string(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("failed to read {label} `{}`: {error}", path.display()),
        )
    })?;
    if raw.len() as u64 > MAX_LOCAL_JSON_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{label} `{}` exceeds {MAX_LOCAL_JSON_FILE_BYTES} bytes",
                path.display()
            ),
        ));
    }
    Ok(raw)
}

pub(super) fn validate_snapshot_manifest_files(manifest: &SnapshotManifest) -> io::Result<()> {
    let expected_files = match manifest.snapshot_version {
        SNAPSHOT_VERSION => SNAPSHOT_FILES,
        PRE_STORAGE_SNAPSHOT_VERSION => PRE_STORAGE_SNAPSHOT_FILES,
        LEGACY_SNAPSHOT_VERSION => LEGACY_SNAPSHOT_FILES,
        version => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported snapshot version {version}"),
            ));
        }
    };
    let expected = expected_files.iter().copied().collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    for file in &manifest.files {
        let file_name = file.name.as_str();
        if !expected.contains(file_name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "storage_snapshot_unexpected_file: unexpected snapshot file `{file_name}` in manifest"
                ),
            ));
        }
        if !seen.insert(file_name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "storage_snapshot_duplicate_file: duplicate snapshot file `{file_name}` in manifest"
                ),
            ));
        }
    }
    for &file_name in expected_files {
        if !seen.contains(file_name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "storage_snapshot_missing: missing snapshot file `{file_name}` in manifest"
                ),
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn set_private_file_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o600);
    std::fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
pub(super) fn set_private_file_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub(super) fn validate_private_file_permissions(path: &Path, label: &str) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{label} `{}` has mode {:o}, expected 600",
                path.display(),
                mode
            ),
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn validate_private_file_permissions(_path: &Path, _label: &str) -> io::Result<()> {
    Ok(())
}

pub(super) fn invalid_data(
    error: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

pub(super) fn shielded_error(error: ShieldedError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

pub(super) fn shielded_state_error(error: ShieldedError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

pub(super) fn bridge_error(error: BridgeError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, error)
}

pub(super) fn shielded_action_rejection_id(batch_id: &str, index: usize, code: &str) -> String {
    hash_hex(
        "postfiat.shielded_action_rejection.v1",
        format!("{batch_id}:{index}:{code}").as_bytes(),
    )
}

pub(super) fn ordered_shielded_mint_creator(batch_id: &str, index: usize) -> String {
    format!("ordered-shielded:{batch_id}:{index}")
}

pub(super) fn bridge_action_rejection_id(batch_id: &str, index: usize, code: &str) -> String {
    hash_hex(
        "postfiat.bridge_action_rejection.v1",
        format!("{batch_id}:{index}:{code}").as_bytes(),
    )
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

/// Wrap: debit an account balance and mint an owned object of equal value
/// (account lane -> owned lane). This is the bridge from Cobalt account
/// balance to FastPay owned objects.
pub fn wrap_owned(
    _options: NodeOptions,
    _from_address: &str,
    _owner_pubkey_hex: &str,
    _amount: u64,
    _asset: &str,
    _object_id_override: Option<&str>,
) -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "unsigned wrap_owned is disabled; use a signed FastLane primary deposit admitted through consensus",
    ))
}

/// Unwrap: retire an owned object and credit its value to an account balance
/// (owned lane -> account lane). Only the object's owner may unwrap it.
pub fn unwrap_owned(
    _options: NodeOptions,
    _object_id: &str,
    _owner_pubkey_hex: &str,
    _to_address: &str,
) -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "unsigned unwrap_owned is disabled; use owned_unwrap_sign + owned_unwrap_apply",
    ))
}

/// Apply a FastPay CERTIFIED owned-transfer to this node's ledger. Verifies the
/// certificate (owner auth + >= quorum validator votes, via the registry
/// pubkeys) then applies `apply_owned_certificate` (single-consumption +
/// conservation), writes the ledger back. A bare order is never trusted.
pub fn owned_certificate_domain(
    data_dir: &std::path::Path,
) -> io::Result<postfiat_types::OwnedCertificateDomain> {
    let genesis = NodeStore::new(data_dir).read_genesis()?;
    Ok(postfiat_types::OwnedCertificateDomain {
        schema: postfiat_types::OWNED_CERTIFICATE_DOMAIN_SCHEMA_V2.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        registry_id: current_registry_id(data_dir)?,
    })
}

pub fn owned_apply_report(options: NodeOptions, cert_json: &str) -> io::Result<OwnedApplyReport> {
    let profile_store = NodeStore::new(&options.data_dir);
    if profile_store.read_genesis()?.root_account_hash.is_some() {
        let cert: postfiat_types::OwnedTransferCertificateV3 =
            serde_json::from_str(cert_json).map_err(invalid_data)?;
        let result = crate::fastpay_recovery_node::owned_apply_v3_with_result(
            options,
            cert,
            &profile_store.read_node_state()?.node_id,
        )?;
        let effect = result.effect;
        return Ok(OwnedApplyReport {
            schema: "postfiat-owned-apply-report-v1".into(),
            quorum: result.quorum,
            validator_count: result.validator_count,
            consumed_count: effect.as_ref().map_or(0, |e| e.consumed),
            created_count: effect.as_ref().map_or(0, |e| e.created.len()),
            created_objects: effect.map_or_else(Vec::new, |e| e.created),
            summary: result.response.to_json_string()?,
        });
    }
    let cert: postfiat_types::OwnedTransferCertificate =
        serde_json::from_str(cert_json).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("owned-transfer cert parse failed: {error}"),
            )
        })?;
    let validator_pks = load_lane_registry_keys(&options.data_dir)?;
    let n = validator_pks.len();
    let quorum = bft_quorum_threshold(n).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("owned-transfer validator quorum failed: {error}"),
        )
    })?;
    let store = NodeStore::new(&options.data_dir);
    let mut ledger = store.read_ledger()?;
    let domain = owned_certificate_domain(&options.data_dir)?;
    let outcome = postfiat_execution::apply_owned_certificate(
        &mut ledger,
        &cert,
        &validator_pks,
        &domain,
        quorum,
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::Other,
            format!("owned-transfer apply failed: {error:?}"),
        )
    })?;
    store.write_ledger(&ledger)?;
    crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
    let cert_hash = postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.owned-cert-hash.v2",
        cert_json.as_bytes(),
    ));
    let registry_id = current_registry_id(&options.data_dir)?;
    let _ = record_pending_checkpoint(&options.data_dir, &cert_hash, cert_json, &registry_id);
    let mut summary = format!(
        "certified owned-transfer applied (quorum {quorum} of {n}): consumed {} input(s), created {} output(s)",
        outcome.consumed,
        outcome.created.len()
    );
    for object in &outcome.created {
        summary.push_str(&format!(
            "\n  id={} value={} asset={}",
            object.id, object.value, object.asset
        ));
    }
    Ok(OwnedApplyReport {
        schema: "postfiat-owned-apply-report-v1".to_string(),
        quorum,
        validator_count: n,
        consumed_count: outcome.consumed,
        created_count: outcome.created.len(),
        created_objects: outcome.created,
        summary,
    })
}

pub fn owned_apply(options: NodeOptions, cert_json: &str) -> io::Result<String> {
    owned_apply_report(options, cert_json).map(|report| report.summary)
}

/// Apply a FastPay CERTIFIED owned-unwrap to this node's ledger. Verifies owner
/// auth + quorum before crediting an account balance.
pub fn owned_unwrap_apply_report(
    options: NodeOptions,
    cert_json: &str,
) -> io::Result<OwnedUnwrapApplyReport> {
    let profile_store = NodeStore::new(&options.data_dir);
    if profile_store.read_genesis()?.root_account_hash.is_some() {
        let cert: postfiat_types::OwnedUnwrapCertificateV3 =
            serde_json::from_str(cert_json).map_err(invalid_data)?;
        let credited_to = cert.order.to_address.clone();
        let result = crate::fastpay_recovery_node::owned_unwrap_apply_v3_with_result(
            options,
            cert,
            &profile_store.read_node_state()?.node_id,
        )?;
        let effect = result.effect;
        return Ok(OwnedUnwrapApplyReport {
            schema: "postfiat-owned-unwrap-apply-report-v1".into(),
            quorum: result.quorum,
            validator_count: result.validator_count,
            consumed_count: effect.as_ref().map_or(0, |e| e.consumed),
            credited: effect.as_ref().map_or(0, |e| e.credited),
            credited_to,
            change_object: effect.and_then(|e| e.change_object),
            summary: result.response,
        });
    }
    let cert: postfiat_types::OwnedUnwrapCertificate =
        serde_json::from_str(cert_json).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("owned-unwrap cert parse failed: {error}"),
            )
        })?;
    let validator_pks = load_lane_registry_keys(&options.data_dir)?;
    let n = validator_pks.len();
    let quorum = bft_quorum_threshold(n).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("owned-unwrap validator quorum failed: {error}"),
        )
    })?;
    let store = NodeStore::new(&options.data_dir);
    let mut ledger = store.read_ledger()?;
    let domain = owned_certificate_domain(&options.data_dir)?;
    let outcome = postfiat_execution::apply_owned_unwrap_certificate(
        &mut ledger,
        &cert,
        &validator_pks,
        &domain,
        quorum,
    )
    .map_err(|error| {
        io::Error::new(
            io::ErrorKind::Other,
            format!("owned-unwrap apply failed: {error:?}"),
        )
    })?;
    store.write_ledger(&ledger)?;
    crate::fastpay_recovery_node::invalidate_fastpay_ledger_cache(store.data_dir());
    let cert_hash = postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.owned-unwrap-cert-hash.v2",
        cert_json.as_bytes(),
    ));
    let registry_id = current_registry_id(&options.data_dir)?;
    let _ = record_pending_checkpoint(&options.data_dir, &cert_hash, cert_json, &registry_id);
    let mut summary = format!(
        "certified owned-unwrap applied (quorum {quorum} of {n}): consumed {} input(s), credited {} {} to account {}",
        outcome.consumed,
        outcome.credited,
        cert.order.asset,
        outcome.credited_to,
    );
    if let Some(change) = &outcome.change_object {
        summary.push_str(&format!(
            "\n  change id={} value={} asset={}",
            change.id, change.value, change.asset
        ));
    }
    Ok(OwnedUnwrapApplyReport {
        schema: "postfiat-owned-unwrap-apply-report-v1".to_string(),
        quorum,
        validator_count: n,
        consumed_count: outcome.consumed,
        credited: outcome.credited,
        credited_to: outcome.credited_to,
        change_object: outcome.change_object,
        summary,
    })
}

pub fn owned_unwrap_apply(options: NodeOptions, cert_json: &str) -> io::Result<String> {
    owned_unwrap_apply_report(options, cert_json).map(|report| report.summary)
}

/// Validator-side consensusless "validate + durable lock + sign". The request
/// must include the owner's authorization. Live ownership/version/conservation
/// checks run before a lock is acquired, and the lock is durably persisted
/// before this validator emits a signature.
pub fn owned_sign(
    options: NodeOptions,
    signed_order_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    if NodeStore::new(&options.data_dir)
        .read_genesis()?
        .root_account_hash
        .is_some()
    {
        return owned_sign_v3(options, signed_order_json, validator_id);
    }
    let signed: postfiat_types::SignedOwnedTransferOrder = serde_json::from_str(signed_order_json)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("signed owned-transfer order parse failed: {error}"),
            )
        })?;
    let ledger = NodeStore::new(&options.data_dir).read_ledger()?;
    let domain = owned_certificate_domain(&options.data_dir)?;
    postfiat_execution::validate_owned_transfer_admission(&ledger, &signed, &domain).map_err(
        |error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("owned-transfer admission failed: {error:?}"),
            )
        },
    )?;

    let signing_bytes = postfiat_execution::owned_transfer_signing_bytes(&signed.order);
    let order_hash = postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.owned-order-hash.v2",
        &signing_bytes,
    ));
    let registry_id = current_registry_id(&options.data_dir)?;

    // This compare-and-set is serialized across RPC threads/processes by an OS
    // file lock and uses a synced atomic rename. It must complete before sign.
    reserve_owned_input_locks(
        &options.data_dir,
        &signed.order.inputs,
        &registry_id,
        &order_hash,
        "owned-sign",
    )?;
    let signature = sign_owned_lane_message(
        &options.data_dir,
        validator_id,
        postfiat_execution::OWNED_TRANSFER_CONTEXT,
        &signing_bytes,
        &serde_json::to_string(&signed.order).map_err(invalid_data)?,
    )
    .map_err(|error| {
        io::Error::new(error.kind(), format!("owned-transfer sign failed: {error}"))
    })?;

    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "validator_id": validator_id,
        "signature_hex": postfiat_crypto_provider::bytes_to_hex(&signature),
    }))
    .unwrap_or_else(|_| "{}".to_string()))
}

/// Validator-side lock + sign for certified owned unwrap. Shares the same
/// object-version lock table as `owned_sign`, so a transfer and unwrap cannot
/// both receive votes for the same owned object version.
pub fn owned_unwrap_sign(
    options: NodeOptions,
    signed_order_json: &str,
    validator_id: &str,
) -> io::Result<String> {
    if NodeStore::new(&options.data_dir)
        .read_genesis()?
        .root_account_hash
        .is_some()
    {
        return owned_unwrap_sign_v3(options, signed_order_json, validator_id);
    }
    let signed: postfiat_types::SignedOwnedUnwrapOrder = serde_json::from_str(signed_order_json)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("signed owned-unwrap order parse failed: {error}"),
            )
        })?;
    let ledger = NodeStore::new(&options.data_dir).read_ledger()?;
    let domain = owned_certificate_domain(&options.data_dir)?;
    postfiat_execution::validate_owned_unwrap_admission(&ledger, &signed, &domain).map_err(
        |error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("owned-unwrap admission failed: {error:?}"),
            )
        },
    )?;

    let signing_bytes = postfiat_execution::owned_unwrap_signing_bytes(&signed.order);
    let order_hash = postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.owned-unwrap-order-hash.v2",
        &signing_bytes,
    ));
    let registry_id = current_registry_id(&options.data_dir)?;
    reserve_owned_input_locks(
        &options.data_dir,
        &signed.order.inputs,
        &registry_id,
        &order_hash,
        "owned-unwrap-sign",
    )?;
    let signature = sign_owned_lane_message(
        &options.data_dir,
        validator_id,
        postfiat_execution::OWNED_UNWRAP_CONTEXT,
        &signing_bytes,
        &serde_json::to_string(&signed.order).map_err(invalid_data)?,
    )
    .map_err(|error| io::Error::new(error.kind(), format!("owned-unwrap sign failed: {error}")))?;

    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "validator_id": validator_id,
        "signature_hex": postfiat_crypto_provider::bytes_to_hex(&signature),
    }))
    .unwrap_or_else(|_| "{}".to_string()))
}

/// A profile operator can retain the ML committee signer across a vote-suite change.
pub fn local_lane_key_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    let lane = data_dir.join("committee_keys.json");
    if lane.exists() {
        lane
    } else {
        data_dir.join(VALIDATOR_KEYS_FILE)
    }
}

/// Signs an owned-lane or FastPay message as `validator_id`. With a validator
/// signer registered for `data_dir` (`rpc-serve --finality-signer-socket`)
/// the signer process signs: it re-encodes `payload_json`, requires the same
/// bytes and checks its own durable FastPay record before signing. Otherwise
/// the key file `<data-dir>/validator_keys.json` signs, which socket mode
/// refuses to read.
pub(super) fn sign_owned_lane_message(
    data_dir: &std::path::Path,
    validator_id: &str,
    context: &[u8],
    message: &[u8],
    payload_json: &str,
) -> io::Result<Vec<u8>> {
    let socket = crate::registered_validator_signer_for_data_dir(data_dir);
    #[cfg(feature = "new-devnet-accounts")]
    if NodeStore::new(data_dir)
        .read_genesis()?
        .validator_profile
        .is_some()
    {
        let file;
        let signer: &dyn crate::validator_signer::ValidatorSigner = if let Some(signer) = &socket {
            signer.as_ref()
        } else {
            file = validator_signer_for(&local_lane_key_path(data_dir))?;
            file.as_ref()
        };
        let key = signer.validator_key(context, Some(validator_id))?;
        if key.algorithm_id != postfiat_types::validator_profile::ACTIVE.algorithm_id()
            || !load_lane_registry_keys(data_dir)?
                .contains(&(validator_id.to_owned(), key.public_key_hex))
        {
            return Err(invalid_data(
                "owned-lane signer differs from the active ML committee identity",
            ));
        }
        if socket.is_none() {
            return signer.sign(validator_id, context, message);
        }
    }
    if let Some(signer) = socket {
        return signer.sign_with_payload(validator_id, context, message, Some(payload_json));
    }
    let secret_key = load_owned_validator_secret_key(data_dir, validator_id)?;
    postfiat_crypto_provider::ml_dsa_65_sign_with_context(&secret_key, message, context)
        .map_err(|error| io::Error::other(format!("owned-lane sign failed: {error}")))
}

pub(super) fn load_owned_validator_secret_key(
    data_dir: &std::path::Path,
    validator_id: &str,
) -> io::Result<Vec<u8>> {
    let key_path = data_dir.join("validator_keys.json");
    crate::validator_signer::refuse_key_file_in_socket_mode(&key_path)?;
    let key_text = std::fs::read_to_string(&key_path).map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("validator_keys.json: {error}"),
        )
    })?;
    let key_file: serde_json::Value = serde_json::from_str(&key_text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("validator_keys parse: {error}"),
        )
    })?;
    let private_key_hex = key_file
        .get("validators")
        .and_then(serde_json::Value::as_array)
        .and_then(|validators| {
            validators.iter().find_map(|entry| {
                let id = entry.get("node_id")?.as_str()?;
                let private_key = entry.get("private_key_hex")?.as_str()?;
                (id == validator_id).then(|| private_key.to_string())
            })
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("validator {validator_id} not in key file"),
            )
        })?;
    postfiat_crypto_provider::hex_to_bytes(&private_key_hex).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("validator private key hex: {error}"),
        )
    })
}

/// All writers serialize on owned_locks.guard. A different writer, a
/// snapshot restore, or a torn append invalidates the in-process index.
/// Only take a clean, previously synced entry. On any error drop it and
/// replay from disk on the next call. No new on-disk format.
#[cfg(unix)]
mod owned_lock_index {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[derive(PartialEq, Eq)]
    struct Identity {
        dev: u64,
        inode: u64,
        len: u64,
        modified: std::time::SystemTime,
        changed: (i64, i64),
    }

    fn identity(path: PathBuf) -> io::Result<Option<Identity>> {
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        Ok(Some(Identity {
            dev: meta.dev(),
            inode: meta.ino(),
            len: meta.len(),
            modified: meta.modified()?,
            changed: (meta.ctime(), meta.ctime_nsec()),
        }))
    }

    struct Entry {
        dir: PathBuf,
        snapshot: Option<Identity>,
        wal: Identity,
        state: LoadedOwnedInputLocks,
    }
    static CACHE: std::sync::Mutex<Vec<Entry>> = std::sync::Mutex::new(Vec::new());

    pub(super) fn take(dir: &Path) -> Option<LoadedOwnedInputLocks> {
        let mut cache = CACHE.lock().ok()?;
        let pos = cache.iter().position(|entry| entry.dir == dir)?;
        let entry = cache.swap_remove(pos);
        drop(cache);
        (identity(dir.join("owned_locks.wal")).ok()?? == entry.wal
            && identity(dir.join("owned_locks.json")).ok()? == entry.snapshot)
            .then_some(entry.state)
    }

    pub(super) fn remember(dir: &Path, state: LoadedOwnedInputLocks) {
        let Ok(Some(wal)) = identity(dir.join("owned_locks.wal")) else {
            return;
        };
        let Ok(snapshot) = identity(dir.join("owned_locks.json")) else {
            return;
        };
        if let Ok(mut cache) = CACHE.lock() {
            if cache.len() >= 8 {
                cache.remove(0);
            }
            cache.push(Entry {
                dir: dir.into(),
                snapshot,
                wal,
                state,
            });
        }
    }
}

pub(super) fn reserve_owned_input_locks(
    data_dir: &std::path::Path,
    inputs: &[postfiat_types::OwnedObjectRef],
    registry_id: &str,
    order_hash: &str,
    operation: &str,
) -> io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let guard_path = data_dir.join("owned_locks.guard");
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&guard_path)?;
    guard.lock()?;

    #[cfg(unix)]
    let index_dir = crate::fastpay_recovery_node::fastpay_hot_path_enabled()
        .then(|| std::fs::canonicalize(data_dir))
        .transpose()?;
    #[cfg(unix)]
    let cached = index_dir.as_deref().and_then(owned_lock_index::take);
    #[cfg(not(unix))]
    let cached: Option<LoadedOwnedInputLocks> = None;
    let mut loaded = match cached {
        Some(state) => state,
        None => load_owned_input_locks_with_format(data_dir)?,
    };
    if let Some(valid_len) = loaded.torn_tail_truncate_len {
        // Truncate any torn uncommitted partial line before appending the v2
        // upgrade marker or a new lock record so the next append does not fuse
        // with the torn fragment into one corrupt newline-terminated line.
        truncate_owned_lock_wal(data_dir, valid_len)?;
        loaded.torn_tail_truncate_len = None;
    }
    let locks_map = &mut loaded.locks;
    if !loaded.upgraded && !locks_map.is_empty() {
        // One-way upgrade of a v1 file on first open, before any signature:
        // from here on a release that reads only v1 refuses this file.
        append_owned_lock_wal(data_dir, &owned_lock_wal_v2_marker()?)?;
        loaded.upgraded = true;
    }

    // A lock is on the object version, whatever committee or registry root it
    // was taken under. Keys stay `{id}:{version}:{registry_id}` on disk; the
    // check matches every key with the `{id}:{version}:` prefix, and the v2
    // schema keeps releases that match the exact key only from reading them. Without this, an honest signer could vote
    // for order A under one FastPay committee epoch and a conflicting order B
    // on the same input version under the next epoch's new root.
    for input in inputs {
        let prefix = format!("{}:{}:", input.id, input.version);
        for (key, existing) in locks_map.range(prefix.clone()..) {
            if !key.starts_with(&prefix) {
                break;
            }
            if !owned_lock_key_matches(key, &prefix) {
                continue;
            }
            let existing_hash = existing.as_str().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("owned lock `{key}` is not a string"),
                )
            })?;
            if existing_hash != order_hash {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "{operation} refused: input {} v{} is locked by a different order (equivocation refused)",
                        input.id, input.version
                    ),
                ));
            }
        }
    }
    let mut entries = serde_json::Map::new();
    for input in inputs {
        let key = format!("{}:{}:{}", input.id, input.version, registry_id);
        if !locks_map.contains_key(&key) {
            entries.insert(key, serde_json::Value::String(order_hash.to_string()));
        }
    }
    if entries.is_empty() {
        // An earlier process may have died after write_all but before sync.
        // Seeing a complete record in the page cache is not proof of durability.
        if !inputs.is_empty() {
            let wal = std::fs::OpenOptions::new()
                .write(true)
                .open(data_dir.join("owned_locks.wal"))?;
            sync_owned_lock_wal(data_dir, &wal)?;
        }
    } else {
        let record = serde_json::json!({
            "schema": OWNED_LOCK_WAL_SCHEMA_V2,
            "operation": operation,
            "registry_id": registry_id,
            "order_hash": order_hash,
            "entries": entries,
        });
        let mut encoded = serde_json::to_vec(&record).map_err(invalid_data)?;
        encoded.push(b'\n');
        append_owned_lock_wal(data_dir, &encoded)?;
        loaded.upgraded = true;
        locks_map.extend(entries);
    }
    #[cfg(unix)]
    if let Some(dir) = index_dir {
        owned_lock_index::remember(&dir, loaded);
    }
    Ok(())
}

/// `key` is `{id}:{version}:{registry_id}` with this `{id}:{version}:` prefix.
/// Object ids and versions contain no `:`, so the prefix cannot match a
/// different object or version.
fn owned_lock_key_matches(key: &str, prefix: &str) -> bool {
    key.strip_prefix(prefix)
        .is_some_and(|registry_id| !registry_id.is_empty() && !registry_id.contains(':'))
}

/// Node FastPay lock WAL record schemas. Releases before locks held across
/// committee registry roots wrote v1 and look a lock up under its exact root
/// only. This release writes v2, which those releases refuse, so a node moved
/// back to one fails closed instead of signing the same input version under
/// another root. A v1 file is upgraded one way on first open
/// (`reserve_owned_input_locks`); a v1 record after a v2 one is refused.
const OWNED_LOCK_WAL_SCHEMA_V1: &str = "postfiat-owned-lock-wal-v1";
const OWNED_LOCK_WAL_SCHEMA_V2: &str = "postfiat-owned-lock-wal-v2";

/// Load the legacy snapshot plus the append-only lock WAL. The WAL is the
/// persist-before-sign path; the snapshot remains readable for rolling upgrade
/// compatibility. Any conflicting or corrupt durable record fails closed.
fn load_owned_input_locks(
    data_dir: &std::path::Path,
) -> io::Result<serde_json::Map<String, serde_json::Value>> {
    load_owned_input_locks_with_format(data_dir).map(|loaded| loaded.locks.into_iter().collect())
}

struct LoadedOwnedInputLocks {
    locks: BTreeMap<String, serde_json::Value>,
    upgraded: bool,
    /// Byte length of the committed prefix when `owned_locks.wal` ends with an
    /// uncommitted partial line (no trailing `\n`). `None` when the WAL is
    /// absent, empty, or cleanly newline-terminated.
    torn_tail_truncate_len: Option<u64>,
}

/// The locks, whether the WAL is already in the v2 format, and whether a torn
/// uncommitted trailing line must be truncated by the lock-holding writer
/// before appending.
fn load_owned_input_locks_with_format(
    data_dir: &std::path::Path,
) -> io::Result<LoadedOwnedInputLocks> {
    let lock_path = data_dir.join("owned_locks.json");
    let mut locks: BTreeMap<String, serde_json::Value> =
        match std::fs::read_to_string(&lock_path) {
            Ok(text) => serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|error| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("owned_locks.json parse failed: {error}"),
                    )
                })?
                .as_object()
                .cloned()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "owned_locks.json is not an object",
                    )
                })?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => serde_json::Map::new(),
            Err(error) => return Err(error),
        }
        .into_iter()
        .collect();

    let wal_path = data_dir.join("owned_locks.wal");
    let wal = match std::fs::read(&wal_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(LoadedOwnedInputLocks {
                locks,
                upgraded: false,
                torn_tail_truncate_len: None,
            });
        }
        Err(error) => return Err(error),
    };
    let mut upgraded = false;
    let ends_with_newline = wal.last().copied() == Some(b'\n');
    let lines: Vec<&[u8]> = wal.split(|byte| *byte == b'\n').collect();
    for (index, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        if index + 1 == lines.len() && !ends_with_newline {
            // A torn final append cannot have preceded an emitted signature:
            // signing occurs only after sync_data succeeds. Ignore that tail.
            break;
        }
        let record: serde_json::Value = serde_json::from_slice(line).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("owned_locks.wal line {} parse failed: {error}", index + 1),
            )
        })?;
        match record.get("schema").and_then(serde_json::Value::as_str) {
            Some(OWNED_LOCK_WAL_SCHEMA_V2) => upgraded = true,
            Some(OWNED_LOCK_WAL_SCHEMA_V1) if !upgraded => {}
            Some(OWNED_LOCK_WAL_SCHEMA_V1) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "owned_locks.wal line {} is a v1 record after the v2 upgrade",
                        index + 1
                    ),
                ));
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("owned_locks.wal line {} has unsupported schema", index + 1),
                ));
            }
        }
        let entries = record
            .get("entries")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "owned_locks.wal line {} entries is not an object",
                        index + 1
                    ),
                )
            })?;
        for (key, value) in entries {
            let order_hash = value.as_str().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("owned_locks.wal lock `{key}` is not a string"),
                )
            })?;
            if let Some(existing) = locks.get(key).and_then(serde_json::Value::as_str) {
                if existing != order_hash {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("owned_locks.wal contains conflicting durable lock `{key}`"),
                    ));
                }
            } else {
                locks.insert(
                    key.clone(),
                    serde_json::Value::String(order_hash.to_string()),
                );
            }
        }
    }
    let torn_tail_truncate_len = (!wal.is_empty() && !ends_with_newline).then(|| {
        wal.iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |pos| pos + 1) as u64
    });
    Ok(LoadedOwnedInputLocks {
        locks,
        upgraded,
        torn_tail_truncate_len,
    })
}

fn truncate_owned_lock_wal(data_dir: &std::path::Path, valid_len: u64) -> io::Result<()> {
    let wal_path = data_dir.join("owned_locks.wal");
    let wal = std::fs::OpenOptions::new().write(true).open(&wal_path)?;
    wal.set_len(valid_len)?;
    wal.sync_all()?;
    std::fs::File::open(data_dir)?.sync_all()?;
    Ok(())
}

fn append_owned_lock_wal(data_dir: &std::path::Path, record: &[u8]) -> io::Result<()> {
    let wal_path = data_dir.join("owned_locks.wal");
    let mut wal = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&wal_path)?;
    wal.write_all(record)?;
    #[cfg(test)]
    if std::env::var("POSTFIAT_TEST_LOCK_CRASH").as_deref() == Ok("before") {
        std::process::exit(86);
    }
    sync_owned_lock_wal(data_dir, &wal)?;
    #[cfg(test)]
    if std::env::var("POSTFIAT_TEST_LOCK_CRASH").as_deref() == Ok("after") {
        std::process::exit(86);
    }
    Ok(())
}

fn sync_owned_lock_wal(data_dir: &Path, wal: &std::fs::File) -> io::Result<()> {
    let _sync = crate::fastpay_recovery_node::PhaseTimer::start(|p| &mut p.lock_fsync_ms);
    wal.sync_all()?;
    // A previous first append may have failed before syncing the directory.
    std::fs::File::open(data_dir)?.sync_all()
}

#[cfg(test)]
pub(super) fn reserve_owned_transfer_lock_for_test(
    options: NodeOptions,
    order: &postfiat_types::OwnedTransferOrder,
) -> io::Result<()> {
    let signing_bytes = postfiat_execution::owned_transfer_signing_bytes(order);
    let order_hash = postfiat_crypto_provider::bytes_to_hex(&postfiat_crypto_provider::hash_bytes(
        "postfiat.owned-order-hash.v2",
        &signing_bytes,
    ));
    let registry_id = current_registry_id(&options.data_dir)?;
    reserve_owned_input_locks(
        &options.data_dir,
        &order.inputs,
        &registry_id,
        &order_hash,
        "owned-sign-test",
    )
}

#[cfg(test)]
pub(super) fn load_owned_input_locks_for_test(
    data_dir: &std::path::Path,
) -> io::Result<serde_json::Map<String, serde_json::Value>> {
    load_owned_input_locks(data_dir)
}

pub(super) fn load_owned_input_locks_for_snapshot(
    data_dir: &std::path::Path,
) -> io::Result<serde_json::Map<String, serde_json::Value>> {
    load_owned_input_locks(data_dir)
}

/// The WAL a snapshot exports next to the merged `owned_locks.json`: empty
/// when there are no locks and the file was never upgraded (as before),
/// otherwise the single v2 marker record, so the restored directory keeps
/// the one-way format and a release that reads only v1 refuses it.
pub(super) fn owned_locks_wal_for_snapshot(data_dir: &std::path::Path) -> io::Result<Vec<u8>> {
    let loaded = load_owned_input_locks_with_format(data_dir)?;
    if loaded.upgraded || !loaded.locks.is_empty() {
        owned_lock_wal_v2_marker()
    } else {
        Ok(Vec::new())
    }
}

/// A v2 WAL record without entries: written once when a v1 file is
/// upgraded and as the WAL of an exported snapshot holding locks.
fn owned_lock_wal_v2_marker() -> io::Result<Vec<u8>> {
    let record = serde_json::json!({
        "schema": OWNED_LOCK_WAL_SCHEMA_V2,
        "operation": "upgrade-from-v1",
        "entries": {},
    });
    let mut encoded = serde_json::to_vec(&record).map_err(invalid_data)?;
    encoded.push(b'\n');
    Ok(encoded)
}

#[cfg(test)]
pub(super) fn load_validator_pubkeys(
    data_dir: &std::path::Path,
) -> io::Result<Vec<(String, String)>> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let expected_validators = local_validator_ids(genesis.validator_count)?;
    let registry = read_validator_registry_file(&data_dir.join("validator_registry.json"))?;
    validate_validator_registry_for_count(&registry, genesis.validator_count)?;
    let active_registry =
        validator_registry_subset_for_validators(&registry, &expected_validators)?;
    Ok(active_registry
        .validators
        .into_iter()
        .map(|record| (record.node_id, record.public_key_hex))
        .collect())
}

/// `(validator_id, public_key_hex)` of each validator in the governed active
/// set for the next block (`tip.height + 1`), from the node's consistent
/// registry state. This follows removals, suspensions, admissions and key
/// rotations, including right after a `remove` or `suspend` activates at the
/// tip before the next block commits; `load_validator_pubkeys` reads only the
/// genesis names.
pub(super) fn load_active_validator_pubkeys(
    data_dir: &std::path::Path,
) -> io::Result<Vec<(String, String)>> {
    Ok(load_next_validator_keys(data_dir, None, false)?.public_keys)
}

/// Registered lane keys for the next block.
pub(super) fn load_lane_registry_keys(
    data_dir: &std::path::Path,
) -> io::Result<Vec<(String, String)>> {
    Ok(load_next_validator_keys(data_dir, None, true)?.public_keys)
}

pub(super) struct NextValidatorKeys {
    pub(super) active_ids: Vec<String>,
    pub(super) public_keys: Vec<(String, String)>,
}

/// Read both sets at one height. After retirement a consensus member can
/// hold certified effects even when it has no registered lane signing key.
pub(super) fn load_next_validator_keys(
    data_dir: &std::path::Path,
    committed_registry: Option<&ValidatorRegistry>,
    committee_keys: bool,
) -> io::Result<NextValidatorKeys> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    let next_height = tip
        .height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let (governance, registry) =
        validator_set_state_for_block_from(&store, &genesis, next_height, committed_registry)?;
    let active_ids = active_validator_ids(&governance)?;
    let public_keys = if committee_keys {
        let lane = lane_registry_at(&genesis, &governance, &registry, next_height)?;
        validator_pubkeys_for_ids(&lane, &lane_validator_ids(&genesis, &lane, &active_ids))?
    } else {
        validator_pubkeys_for_ids(&registry, &active_ids)?
    };
    Ok(NextValidatorKeys {
        active_ids,
        public_keys,
    })
}

/// The ML committee slot survives a switch of the block voting suite.
pub(super) fn lane_registry_at<'a>(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &'a ValidatorRegistry,
    height: u64,
) -> io::Result<std::borrow::Cow<'a, ValidatorRegistry>> {
    if genesis.validator_profile.is_none() {
        return Ok(std::borrow::Cow::Borrowed(registry));
    }
    let epoch = crate::cobalt_authority::effective_epoch(genesis, governance, height)
        .map_err(invalid_data)?;
    let validators = epoch
        .members
        .into_iter()
        .filter(|member| {
            epoch.scheme != postfiat_types::validator_profile::EMERGENCY
                || !member.vote_key.is_empty()
        })
        .map(|member| ValidatorRegistryRecord {
            node_id: member.validator_id,
            algorithm_id: postfiat_types::validator_profile::ACTIVE
                .algorithm_id()
                .into(),
            public_key_hex: member.vote_key,
        })
        .collect();
    Ok(std::borrow::Cow::Owned(ValidatorRegistry { validators }))
}

/// A profile lane registry contains exactly the members with lane keys.
pub(super) fn lane_validator_ids(
    genesis: &Genesis,
    registry: &ValidatorRegistry,
    active: &[String],
) -> Vec<String> {
    if genesis.validator_profile.is_some() {
        registry
            .validators
            .iter()
            .map(|member| member.node_id.clone())
            .collect()
    } else {
        active.to_vec()
    }
}

pub(super) fn active_validator_pubkeys_in(
    registry: &ValidatorRegistry,
    governance: &GovernanceState,
) -> io::Result<Vec<(String, String)>> {
    validator_pubkeys_for_ids(registry, &active_validator_ids(governance)?)
}

pub(super) fn validator_pubkeys_for_ids(
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<Vec<(String, String)>> {
    validate_validator_registry_for_validators(registry, validators)?;
    Ok(
        validator_registry_subset_for_validators(registry, validators)?
            .validators
            .into_iter()
            .map(|record| (record.node_id, record.public_key_hex))
            .collect(),
    )
}

/// Content-based fingerprint of the active validator registry. Changes across a
/// governed registry transition — which is what scopes owned-transfer locks and
/// enables safe-unlock at the boundary (#4).
pub(super) fn current_registry_id(data_dir: &std::path::Path) -> io::Result<String> {
    let registry_path = data_dir.join("validator_registry.json");
    let bytes = std::fs::read(&registry_path).map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("validator_registry.json: {error}"),
        )
    })?;
    Ok(postfiat_crypto_provider::bytes_to_hex(
        &postfiat_crypto_provider::hash_bytes("postfiat.registry-id.v1", &bytes),
    ))
}

/// #3 checkpoint lane — record a finalized cert as pending checkpoint (called
/// after a successful owned-apply). `checkpoint_pending` later moves pending
/// certs into the durable checkpoint log (committed state that survives registry
/// transitions + is part of history).
pub(super) fn record_pending_checkpoint(
    data_dir: &std::path::Path,
    cert_hash: &str,
    cert_json: &str,
    registry_id: &str,
) -> io::Result<()> {
    let pending_path = data_dir.join("pending_checkpoint_certs.json");
    let mut pending: serde_json::Value = std::fs::read_to_string(&pending_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!([]));
    let arr = pending.as_array_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "pending_checkpoint_certs.json is not an array",
        )
    })?;
    arr.push(serde_json::json!({
        "cert_hash": cert_hash,
        "cert": serde_json::from_str::<serde_json::Value>(cert_json).unwrap_or(serde_json::Value::Null),
        "registry_id": registry_id,
    }));
    std::fs::write(
        &pending_path,
        serde_json::to_string_pretty(&pending).unwrap_or_default(),
    )?;
    Ok(())
}

/// #3 checkpoint lane — move all pending finalized certs into the durable
/// checkpoint log (committed state — survives registry transitions + is part of
/// history), then clear the pending queue. This is the FastPay "after-the-fact
/// checkpointing" landing: finalized certs become durable committed state.
pub fn checkpoint_pending(options: NodeOptions) -> io::Result<String> {
    let pending_path = options.data_dir.join("pending_checkpoint_certs.json");
    let log_path = options.data_dir.join("checkpoint_log.json");
    let pending: serde_json::Value = std::fs::read_to_string(&pending_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!([]));
    let arr = pending.as_array().cloned().unwrap_or_default();
    if arr.is_empty() {
        return Ok("no pending certs to checkpoint".into());
    }
    let mut log: serde_json::Value = std::fs::read_to_string(&log_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!([]));
    let log_arr = log.as_array_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "checkpoint_log.json is not an array",
        )
    })?;
    for entry in &arr {
        log_arr.push(entry.clone());
    }
    std::fs::write(
        &log_path,
        serde_json::to_string_pretty(&log).unwrap_or_default(),
    )?;
    std::fs::write(&pending_path, "[]")?;
    Ok(format!(
        "checkpointed {} finalized cert(s) into the durable checkpoint log",
        arr.len()
    ))
}

/// Fail-closed placeholder for owned-lock reconfiguration recovery.
///
/// Deleting an old-registry lock is unsafe while a quorum certificate produced
/// under that registry can still arrive and execute. Safe release requires a
/// canonical epoch drain/checkpoint (or a quorum-certified cancel/tombstone),
/// neither of which exists in the payment lane today. Preserve every lock until
/// that structural protocol is implemented.
pub fn owned_safe_unlock(options: NodeOptions) -> io::Result<String> {
    let retained = load_owned_input_locks(&options.data_dir)?.len();
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "owned-safe-unlock disabled: retained {retained} lock(s); safe release requires canonical registry drain/checkpoint proof or quorum-certified cancellation"
        ),
    ))
}
