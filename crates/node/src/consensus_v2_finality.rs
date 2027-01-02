use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use postfiat_crypto_provider::{bytes_to_hex, hash_hex};
#[cfg(test)]
use postfiat_ordering_fast::consensus_v2_commit_from_precommit_qc;
use postfiat_ordering_fast::{
    certify_consensus_v2_votes, consensus_v2_block_ref,
    consensus_v2_block_ref_with_bridge_exit_root, consensus_v2_block_ref_with_commitment_roots,
    consensus_v2_block_ref_with_external_lane_export_root,
    consensus_v2_block_ref_with_time_and_late_votes_root, consensus_v2_genesis_parent_id,
    consensus_v2_proposal_signing_bytes, consensus_v2_timeout_vote_signing_bytes,
    consensus_v2_vote_signing_bytes, verify_consensus_v2_commit, verify_consensus_v2_proposal,
    verify_consensus_v2_timeout_vote, verify_consensus_v2_vote, ConsensusV2ValidatorSet,
    CONSENSUS_V2_PROPOSAL_CONTEXT, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, CONSENSUS_V2_VOTE_CONTEXT,
};
use postfiat_types::{
    ConsensusV2Commit, ConsensusV2Domain, ConsensusV2Phase, ConsensusV2Proposal,
    ConsensusV2QuorumCertificate, ConsensusV2Round, ConsensusV2Signature,
    ConsensusV2TimeoutCertificate, ConsensusV2TimeoutVote, ConsensusV2Vote, Genesis,
    CONSENSUS_V2_COMMIT_SCHEMA, CONSENSUS_V2_PROPOSAL_SCHEMA, CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA,
    CONSENSUS_V2_VOTE_SCHEMA,
};

use crate::{
    live_consensus_v2_context, live_consensus_v2_timeout_qc_merge_activation_height,
    persist_consensus_v2_precommit_authorization_with,
    persist_consensus_v2_prepare_authorization_with, read_consensus_v2_qc_graph_for_proposal,
    read_consensus_v2_safety_state, validator_signer_for, write_block_certificate_file,
    write_verified_consensus_v2_qc, BlockCertificateFile, BlockProposalFile,
};

#[cfg(test)]
use crate::read_consensus_v2_qc_graph;

const VERIFIED_CONSENSUS_V2_COMMIT_CACHE_CAPACITY: usize = 64;

static VERIFIED_CONSENSUS_V2_COMMIT_CACHE_HITS: AtomicU64 = AtomicU64::new(0);

#[doc(hidden)]
pub fn verified_consensus_v2_commit_cache_hits() -> u64 {
    VERIFIED_CONSENSUS_V2_COMMIT_CACHE_HITS.load(Ordering::Relaxed)
}

fn verified_consensus_v2_commit_cache() -> &'static Mutex<VecDeque<String>> {
    static CACHE: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(VecDeque::with_capacity(
            VERIFIED_CONSENSUS_V2_COMMIT_CACHE_CAPACITY,
        ))
    })
}

fn verified_view0_commit_cache_key(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    merge_activation: Option<u64>,
    commit: &ConsensusV2Commit,
) -> Option<String> {
    // Only cache view-0 commits with zero ancestry QCs / timeout certificates:
    // those depend purely on `(domain, validators, merge_activation, commit)`
    // with no external QC-graph lookup.
    if commit.proposal.round.view != 0
        || commit.proposal.valid_qc.is_some()
        || commit.timeout_certificate.is_some()
        || !commit.prior_qcs.is_empty()
    {
        return None;
    }
    let encoded = serde_json::to_vec(&(
        domain,
        validators,
        validators.compact_vote_activation_height,
        validators.vote_scheme().algorithm_id(),
        merge_activation,
        commit,
    ))
    .ok()?;
    Some(hash_hex(
        "postfiat.consensus_v2.verified_commit_cache.v1",
        &encoded,
    ))
}

fn verified_commit_cache_contains(key: &str) -> bool {
    let cache = verified_consensus_v2_commit_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.iter().any(|entry| entry == key)
}

fn verified_commit_cache_insert(key: String) {
    let mut cache = verified_consensus_v2_commit_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.iter().any(|entry| entry == &key) {
        return;
    }
    if cache.len() >= VERIFIED_CONSENSUS_V2_COMMIT_CACHE_CAPACITY {
        cache.pop_front();
    }
    cache.push_back(key);
}

pub fn consensus_v2_active_at(genesis: &Genesis, height: u64) -> bool {
    genesis
        .consensus_v2_activation_height
        .is_some_and(|activation| height >= activation)
}

pub fn create_consensus_v2_proposal_for_block(
    data_dir: &Path,
    block_proposal: &BlockProposalFile,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
    key_file: &Path,
) -> io::Result<ConsensusV2Proposal> {
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        data_dir,
        block_proposal.block_height,
        Some(&block_proposal.parent_hash),
    )?;
    let (domain, validators) =
        crate::signing_context_for_height(data_dir, block_proposal.block_height)?;
    let valid_qc = timeout_certificate.and_then(|certificate| certificate.high_qc.clone());
    let graph = read_consensus_v2_qc_graph_for_proposal(
        data_dir,
        &domain,
        &validators,
        block_proposal.view,
        valid_qc.as_ref(),
        timeout_certificate,
    )?;
    let timeout_certificate_id =
        timeout_certificate.map(|certificate| certificate.certificate_id.clone());
    let block = consensus_v2_block_ref_for_proposal(data_dir, &domain, block_proposal)?;
    let signer = validator_signer_for(key_file)?;
    let key = signer.validator_key(
        CONSENSUS_V2_PROPOSAL_CONTEXT,
        Some(&block_proposal.proposer),
    )?;
    check_signer_key(
        &validators,
        block_proposal.block_height,
        &key.node_id,
        &key.public_key_hex,
    )?;
    let mut proposal = ConsensusV2Proposal {
        schema: CONSENSUS_V2_PROPOSAL_SCHEMA.to_string(),
        domain: domain.clone(),
        round: ConsensusV2Round {
            height: block_proposal.block_height,
            view: block_proposal.view,
        },
        block,
        valid_qc,
        timeout_certificate_id,
        proposer: key.node_id.clone(),
        signature: signature_shell(&key).into(),
    };
    let merge_height = live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?;
    if validators.compact_at(proposal.round.height) {
        postfiat_ordering_fast::verify_consensus_v2_proposal_evidence(
            &domain,
            &validators,
            &proposal,
            timeout_certificate,
            &graph,
            merge_height,
        )
        .map_err(ordering_error)?;
    }
    let message = consensus_v2_proposal_signing_bytes(&proposal).map_err(ordering_error)?;
    let mut signature = signature_shell(&key);
    signature.signature_hex =
        bytes_to_hex(&signer.sign(&key.node_id, CONSENSUS_V2_PROPOSAL_CONTEXT, &message)?);
    crate::crash_injection::cut(
        "C2c",
        data_dir,
        Some(proposal.round.height),
        Some(proposal.round.view),
    );
    validators
        .set_proposal_signature(&mut proposal, signature)
        .map_err(ordering_error)?;
    verify_consensus_v2_proposal(
        &domain,
        &validators,
        &proposal,
        timeout_certificate,
        &graph,
        merge_height,
    )
    .map_err(ordering_error)?;
    verify_consensus_v2_proposal_matches_block(data_dir, block_proposal, &proposal)?;
    Ok(proposal)
}

/// Start of the error a proposer returns when the timeout certificate's high
/// QC fixes the block its view must carry and its proposal carries another.
pub const CONSENSUS_V2_VIEW_MUST_REPROPOSE: &str = "consensus v2 view must re-propose";

/// Read only. When the timeout certificate carries a prepare QC, a proposal at
/// the next view must carry that QC's block (the prepare rule then lets
/// validators locked on it vote). Returns the reason when this proposal
/// carries a different block, so the proposer stops before it signs anything.
pub fn consensus_v2_required_reproposal(
    data_dir: &Path,
    block_proposal: &BlockProposalFile,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
) -> io::Result<Option<String>> {
    let Some(high_qc) = timeout_certificate.and_then(|certificate| certificate.high_qc.as_ref())
    else {
        return Ok(None);
    };
    let (domain, _) = live_consensus_v2_context(data_dir)?;
    let block = consensus_v2_block_ref_for_proposal(data_dir, &domain, block_proposal)?;
    if block == high_qc.block {
        return Ok(None);
    }
    Ok(Some(format!(
        "{CONSENSUS_V2_VIEW_MUST_REPROPOSE}: view {} at height {} must carry block {} (payload {}, state root {}) from the timeout certificate's prepare QC at view {}, not block {}; propose the batch with that payload at view {} with this timeout certificate",
        block_proposal.view,
        block_proposal.block_height,
        high_qc.block.block_id,
        high_qc.block.payload_hash,
        high_qc.block.state_root,
        high_qc.round.view,
        block.block_id,
        block_proposal.view
    )))
}

fn consensus_v2_block_ref_for_proposal(
    data_dir: &Path,
    domain: &postfiat_types::ConsensusV2Domain,
    block_proposal: &BlockProposalFile,
) -> io::Result<postfiat_types::ConsensusV2BlockRef> {
    let payload = proposal_payload_commitment(data_dir, block_proposal)?;
    let parent_block_id = consensus_v2_parent_block_id(domain, block_proposal)?;
    if let Some(time_root) = postfiat_types::block_time_and_late_votes_root_for(
        block_proposal.block_time_ms,
        &block_proposal.late_votes,
    ) {
        return consensus_v2_block_ref_with_time_and_late_votes_root(
            domain,
            block_proposal.block_height,
            parent_block_id,
            payload,
            block_proposal.state_root.clone(),
            block_proposal.bridge_exit_root.clone(),
            block_proposal.pftl_uniswap_receipt_root.clone(),
            block_proposal.external_lane_export_root.clone(),
            time_root,
        )
        .map_err(ordering_error);
    }
    if let Some(export_root) = block_proposal.external_lane_export_root.clone() {
        consensus_v2_block_ref_with_external_lane_export_root(
            domain,
            block_proposal.block_height,
            parent_block_id,
            payload,
            block_proposal.state_root.clone(),
            block_proposal.bridge_exit_root.clone(),
            block_proposal.pftl_uniswap_receipt_root.clone(),
            export_root,
        )
    } else if let Some(receipt_root) = block_proposal.pftl_uniswap_receipt_root.clone() {
        consensus_v2_block_ref_with_commitment_roots(
            domain,
            block_proposal.block_height,
            parent_block_id,
            payload,
            block_proposal.state_root.clone(),
            block_proposal.bridge_exit_root.clone(),
            receipt_root,
        )
    } else {
        match block_proposal.bridge_exit_root.clone() {
            Some(bridge_exit_root) => consensus_v2_block_ref_with_bridge_exit_root(
                domain,
                block_proposal.block_height,
                parent_block_id,
                payload,
                block_proposal.state_root.clone(),
                bridge_exit_root,
            ),
            None => consensus_v2_block_ref(
                domain,
                block_proposal.block_height,
                parent_block_id,
                payload,
                block_proposal.state_root.clone(),
            ),
        }
    }
    .map_err(ordering_error)
}

pub fn create_consensus_v2_prepare_vote(
    data_dir: &Path,
    proposal: &ConsensusV2Proposal,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
    key_file: &Path,
    validator_id: &str,
) -> io::Result<ConsensusV2Vote> {
    create_consensus_v2_prepare_vote_for_collection(
        data_dir,
        proposal,
        timeout_certificate,
        key_file,
        validator_id,
        false,
    )
}

pub fn create_consensus_v2_prepare_vote_for_collection(
    data_dir: &Path,
    proposal: &ConsensusV2Proposal,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
    key_file: &Path,
    validator_id: &str,
    keep: bool,
) -> io::Result<ConsensusV2Vote> {
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        data_dir,
        proposal.round.height,
        None,
    )?;
    let (domain, validators) = live_consensus_v2_context(data_dir)?;
    let graph = read_consensus_v2_qc_graph_for_proposal(
        data_dir,
        &domain,
        &validators,
        proposal.round.view,
        proposal.valid_qc.as_ref(),
        timeout_certificate,
    )?;
    let vote = persist_consensus_v2_prepare_authorization_with(
        data_dir,
        proposal,
        timeout_certificate,
        &graph,
        |authorized_domain, authorized_validators, _| {
            sign_consensus_v2_vote(
                keep,
                data_dir,
                key_file,
                validator_id,
                authorized_domain.clone(),
                authorized_validators,
                proposal.round,
                ConsensusV2Phase::Prepare,
                Some(proposal.block.clone()),
            )
        },
    )?;
    // With the block clock: note the block this validator voted for, so it
    // can sign an attendance vote should its vote miss the certificate.
    if proposal.block.time_and_late_votes_root.is_some() {
        if let Ok(genesis) = crate::NodeStore::new(data_dir).read_genesis() {
            crate::block_clock::note_prepare_vote(
                data_dir,
                &genesis,
                proposal.round.height,
                &proposal.block.block_id,
            );
        }
    }
    Ok(vote)
}

pub fn create_consensus_v2_precommit_vote(
    data_dir: &Path,
    prepare_qc: &ConsensusV2QuorumCertificate,
    key_file: &Path,
    validator_id: &str,
) -> io::Result<ConsensusV2Vote> {
    create_consensus_v2_precommit_vote_for_collection(
        data_dir,
        prepare_qc,
        key_file,
        validator_id,
        false,
    )
}

pub fn create_consensus_v2_precommit_vote_for_collection(
    data_dir: &Path,
    prepare_qc: &ConsensusV2QuorumCertificate,
    key_file: &Path,
    validator_id: &str,
    keep: bool,
) -> io::Result<ConsensusV2Vote> {
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        data_dir,
        prepare_qc.round.height,
        None,
    )?;
    // `persist_consensus_v2_precommit_authorization_with` cryptographically
    // verifies `prepare_qc` via `authorize_consensus_v2_precommit_vote` and
    // atomically persists `prepare_qc` under the same safety guard BEFORE
    // persisting the safety state that references it.
    persist_consensus_v2_precommit_authorization_with(
        data_dir,
        prepare_qc,
        |authorized_domain, authorized_validators, _| {
            sign_consensus_v2_vote(
                keep,
                data_dir,
                key_file,
                validator_id,
                authorized_domain.clone(),
                authorized_validators,
                prepare_qc.round,
                ConsensusV2Phase::Precommit,
                prepare_qc.block.clone(),
            )
        },
    )
}

/// Fast-path verification for a profile validator receiving a Consensus V2
/// `Precommit` request: if this validator already executed and durably
/// reserved a local Prepare vote lock for this exact `(height, view,
/// proposal_hash)` and recorded Prepare authorization in its durable
/// Consensus V2 safety state, validate all lightweight proposal/committee/
/// storage/timeout invariants and return `Ok(Some(timings))` without
/// re-executing the batch.
///
/// Returns `Ok(None)` whenever the local Prepare vote lock or safety state is
/// absent or does not match this proposal, so the caller falls back to full
/// `validate_profile_vote_target` (preserving liveness when a validator missed
/// Prepare and preserving equivocation detection on conflicting locks).
#[allow(clippy::too_many_arguments)]
pub fn try_verify_profile_precommit_target_from_prepare_lock(
    data_dir: &Path,
    validator: &str,
    expected_batch_kind: &str,
    block_proposal: &BlockProposalFile,
    consensus_v2_proposal: &ConsensusV2Proposal,
    prepare_qc: &ConsensusV2QuorumCertificate,
    timeout_certificate_file: Option<&Path>,
    height: u64,
    view: u64,
) -> io::Result<Option<crate::BlockVoteTargetTimingReport>> {
    let total_start = std::time::Instant::now();
    let mut timings = crate::BlockVoteTargetTimingReport {
        schema: "postfiat.block_vote_target_timing.v1".to_string(),
        ..crate::BlockVoteTargetTimingReport::default()
    };
    let store = crate::NodeStore::try_new(data_dir)?;
    let genesis = store.read_genesis()?;
    if genesis.validator_profile.is_none() {
        return Err(invalid_data("expected a validator profile"));
    }
    if block_proposal.block_height != height
        || block_proposal.view != view
        || block_proposal.batch_kind != expected_batch_kind
        || consensus_v2_proposal.round.height != height
        || consensus_v2_proposal.round.view != view
        || prepare_qc.phase != ConsensusV2Phase::Prepare
        || prepare_qc.round != consensus_v2_proposal.round
        || prepare_qc.block.as_ref() != Some(&consensus_v2_proposal.block)
    {
        return Ok(None);
    }

    let stage_start = std::time::Instant::now();
    let proposal_hash = crate::block_proposal_hash(block_proposal)?;
    timings.proposal_hash_ms = crate::node_timing_elapsed_ms(stage_start);

    let recorded_hash = crate::recorded_block_proposal_vote_hash(
        &store,
        &genesis,
        block_proposal.block_height,
        block_proposal.view,
        validator,
    )?;
    if recorded_hash.as_deref() != Some(proposal_hash.as_str()) {
        return Ok(None);
    }
    let (domain, _) = crate::consensus_v2_context_for_height(data_dir, height)?;
    if consensus_v2_proposal.domain != domain {
        return Ok(None);
    }
    let safety_state = read_consensus_v2_safety_state(data_dir, &domain, height)?;
    if safety_state.highest_prepare_round != Some(consensus_v2_proposal.round) {
        return Ok(None);
    }

    let stage_start = std::time::Instant::now();
    crate::validate_block_proposal_file(block_proposal, &genesis)?;
    timings.proposal_validate_ms = crate::node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    crate::verify_block_proposal_signature_if_present(&store, block_proposal)?;
    timings.proposal_signature_verify_ms = crate::node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    crate::validate_block_proposal_timeout_evidence(
        &store,
        block_proposal,
        timeout_certificate_file,
        false,
    )?;
    timings.timeout_evidence_ms = crate::node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let governance = crate::governance_with_due_validator_registry_activations(
        &store,
        &genesis,
        block_proposal.block_height,
    )?;
    crate::validate_bridge_exit_root_activation(block_proposal, &genesis, &governance)?;
    crate::validate_external_lane_export_root_activation(block_proposal, &genesis, &governance)?;
    crate::block_clock::validate_block_clock_presence(
        &genesis,
        block_proposal.block_height,
        block_proposal.block_time_ms,
        &block_proposal.late_votes,
    )?;
    timings.governance_ms = crate::node_timing_elapsed_ms(stage_start);

    let stage_start = std::time::Instant::now();
    let validators = crate::active_validator_ids(&governance)?;
    timings.active_validators_ms = crate::node_timing_elapsed_ms(stage_start);

    let (committee, _) =
        crate::consensus_artifacts::committee_for_vote_height(&store, &genesis, height)?;
    if committee != validators || !committee.iter().any(|member| member == validator) {
        return Err(invalid_data(
            "validator or proposal committee differs from the governing epoch",
        ));
    }
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(
        store.data_dir(),
        height,
        Some(&block_proposal.parent_hash),
    )?;
    timings.total_ms = crate::node_timing_elapsed_ms(total_start);
    Ok(Some(timings))
}

/// Persist the timeout high-water mark before emitting the timeout signature.
pub fn create_consensus_v2_timeout_vote(
    data_dir: &Path,
    round: ConsensusV2Round,
    key_file: &Path,
    validator_id: &str,
) -> io::Result<ConsensusV2TimeoutVote> {
    crate::storage_vote_guard::require_unambiguous_storage_for_vote(data_dir, round.height, None)?;
    crate::consensus_v2_timeout_vote_once(
        data_dir,
        round,
        validator_id,
        |authorized_domain, authorized_validators, graph, high_qc, _| {
            let signer = validator_signer_for(key_file)?;
            let key =
                signer.validator_key(CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, Some(validator_id))?;
            check_signer_key(
                authorized_validators,
                round.height,
                &key.node_id,
                &key.public_key_hex,
            )?;
            let mut vote = ConsensusV2TimeoutVote {
                schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
                domain: authorized_domain.clone(),
                round,
                phase: ConsensusV2Phase::Precommit,
                high_qc: high_qc.cloned(),
                validator: validator_id.to_string(),
                signature: signature_shell(&key),
            };
            let message = consensus_v2_timeout_vote_signing_bytes(&vote).map_err(ordering_error)?;
            vote.signature.signature_hex = bytes_to_hex(&signer.sign(
                validator_id,
                CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                &message,
            )?);
            verify_consensus_v2_timeout_vote(
                authorized_domain,
                authorized_validators,
                &vote,
                graph,
            )
            .map_err(ordering_error)?;
            if crate::NodeStore::new(data_dir)
                .read_genesis()
                .is_ok_and(|g| g.validator_profile.is_some())
            {
                trace_vote_time(
                    "timeout",
                    validator_id,
                    round,
                    vote.phase,
                    std::time::SystemTime::now(),
                );
            }
            Ok(vote)
        },
    )
}

pub fn certify_and_persist_consensus_v2_votes(
    data_dir: &Path,
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: Option<postfiat_types::ConsensusV2BlockRef>,
    votes: Vec<ConsensusV2Vote>,
) -> io::Result<ConsensusV2QuorumCertificate> {
    ConsensusV2VoteRound::load(data_dir, round.height)?.certify(round, phase, block, votes)
}

pub fn assemble_consensus_v2_commit(
    data_dir: &Path,
    block_proposal: &BlockProposalFile,
    proposal: ConsensusV2Proposal,
    timeout_certificate: Option<ConsensusV2TimeoutCertificate>,
    prepare_qc: ConsensusV2QuorumCertificate,
    precommit_qc: ConsensusV2QuorumCertificate,
) -> io::Result<ConsensusV2Commit> {
    ConsensusV2VoteRound::for_proposal(data_dir, block_proposal.block_height, &proposal)?.assemble(
        block_proposal,
        proposal,
        timeout_certificate,
        prepare_qc,
        precommit_qc,
    )
}

#[derive(Default)]
struct ReplyHistory {
    first: Option<ConsensusV2Vote>,
    reported: bool,
}

type ReplySlots = BTreeMap<(ConsensusV2Phase, String), std::sync::Arc<Mutex<ReplyHistory>>>;

/// One coordinator's snapshot for validating replies and building both QCs.
/// Never supplied by a peer, persisted, or used to authorize a signature.
pub struct ConsensusV2VoteRound {
    data_dir: std::path::PathBuf,
    height: u64,
    context: (ConsensusV2Domain, ConsensusV2ValidatorSet),
    verified: Mutex<ReplySlots>,
}

impl ConsensusV2VoteRound {
    pub fn for_proposal(
        data_dir: &Path,
        block_height: u64,
        proposal: &ConsensusV2Proposal,
    ) -> io::Result<Self> {
        if proposal.round.height != block_height {
            return Err(invalid_data("consensus proposal height mismatch"));
        }
        Self::load(data_dir, block_height)
    }

    fn load(data_dir: &Path, height: u64) -> io::Result<Self> {
        let context = crate::consensus_v2_context_for_height(data_dir, height)?;
        Ok(Self {
            data_dir: data_dir.to_owned(),
            height,
            context,
            verified: Mutex::default(),
        })
    }

    pub fn context(&self) -> &(ConsensusV2Domain, ConsensusV2ValidatorSet) {
        &self.context
    }

    /// Share successful response checks with early quorum counting. The domain,
    /// scheme and keys are immutable for this instance. Keep at most one full
    /// signed vote per member per phase. Serialize verification only for that voter.
    /// Certification and commit verification still run independently.
    pub fn verify_reply(&self, vote: &ConsensusV2Vote) -> io::Result<()> {
        self.record_reply(vote, false)
    }

    pub fn record_reply(&self, vote: &ConsensusV2Vote, watch: bool) -> io::Result<()> {
        if vote.round.height != self.height {
            return Err(invalid_data("vote round height mismatch"));
        }
        let key = (vote.phase, vote.validator.clone());
        // Do not allocate entries for unverified, peer-chosen names.
        let (domain, validators) = self.context();
        if !validators
            .validators
            .iter()
            .any(|v| v.validator_id == vote.validator)
        {
            return Err(invalid_data("unknown vote signer"));
        }
        let slot = self
            .verified
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(key)
            .or_default()
            .clone();
        let mut history = slot.lock().unwrap_or_else(|e| e.into_inner());
        if history.first.as_ref() == Some(vote) {
            return Ok(());
        }
        verify_consensus_v2_vote(domain, validators, vote).map_err(ordering_error)?;
        let ReplyHistory { first, reported } = &mut *history;
        let first = first.get_or_insert_with(|| vote.clone());
        if watch && first.round == vote.round && first.block != vote.block {
            if !*reported {
                *reported = true;
                let evidence = serde_json::to_string(&[&*first, vote]).map_err(invalid_data)?;
                drop(history);
                eprintln!("WARN conflicting signed votes {evidence}");
            }
            return Err(invalid_data(
                "conflicting vote after this validator's first answer",
            ));
        }
        Ok(())
    }

    pub fn certify(
        &self,
        round: ConsensusV2Round,
        phase: ConsensusV2Phase,
        block: Option<postfiat_types::ConsensusV2BlockRef>,
        votes: Vec<ConsensusV2Vote>,
    ) -> io::Result<ConsensusV2QuorumCertificate> {
        if round.height != self.height {
            return Err(invalid_data("vote round height mismatch"));
        }
        let data_dir = &self.data_dir;
        let (domain, validators) = self.context();
        let certificate =
            certify_consensus_v2_votes(domain, validators, round, phase, block, votes)
                .map_err(ordering_error)?;
        // `certify_consensus_v2_votes` just verified every vote and constructed
        // `certificate` for the live `(domain, validators)` at `round.height`.
        write_verified_consensus_v2_qc(data_dir, &certificate)?;
        Ok(certificate)
    }

    pub fn assemble(
        &self,
        block_proposal: &BlockProposalFile,
        proposal: ConsensusV2Proposal,
        timeout_certificate: Option<ConsensusV2TimeoutCertificate>,
        prepare_qc: ConsensusV2QuorumCertificate,
        precommit_qc: ConsensusV2QuorumCertificate,
    ) -> io::Result<ConsensusV2Commit> {
        if proposal.round.height != self.height {
            return Err(invalid_data("commit round height mismatch"));
        }
        let data_dir = &self.data_dir;
        let (domain, validators) = self.context();
        verify_consensus_v2_proposal_matches_block(data_dir, block_proposal, &proposal)?;
        let graph = read_consensus_v2_qc_graph_for_proposal(
            data_dir,
            domain,
            validators,
            proposal.round.view,
            proposal.valid_qc.as_ref(),
            timeout_certificate.as_ref(),
        )?;
        let mut prior_references = Vec::new();
        if let Some(reference) = proposal.valid_qc.as_ref() {
            prior_references.push(reference);
        }
        if let Some(certificate) = timeout_certificate.as_ref() {
            prior_references.extend(certificate.required_qcs());
        }
        prior_references.sort_by(|left, right| left.certificate_id.cmp(&right.certificate_id));
        prior_references.dedup_by(|left, right| left.certificate_id == right.certificate_id);
        let prior_qcs = prior_references
            .into_iter()
            .map(|reference| {
                graph
                    .resolve_verified(domain, validators, reference)
                    .cloned()
                    .map_err(ordering_error)
            })
            .collect::<io::Result<Vec<_>>>()?;
        let commit = ConsensusV2Commit {
            schema: CONSENSUS_V2_COMMIT_SCHEMA.to_string(),
            proposal,
            prior_qcs,
            timeout_certificate,
            prepare_qc,
            precommit_qc,
        };
        verify_commit_in_context(data_dir, block_proposal, &commit, domain, validators)?;
        Ok(commit)
    }
}

pub fn verify_consensus_v2_commit_for_block(
    data_dir: &Path,
    block_proposal: &BlockProposalFile,
    commit: &ConsensusV2Commit,
) -> io::Result<()> {
    let (domain, validators) =
        crate::consensus_v2_context_for_height(data_dir, block_proposal.block_height)?;
    verify_commit_in_context(data_dir, block_proposal, commit, &domain, &validators)
}

fn verify_commit_in_context(
    data_dir: &Path,
    block_proposal: &BlockProposalFile,
    commit: &ConsensusV2Commit,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
) -> io::Result<()> {
    let merge_activation = live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?;
    verify_consensus_v2_proposal_matches_block(data_dir, block_proposal, &commit.proposal)?;
    let cache_key = verified_view0_commit_cache_key(domain, validators, merge_activation, commit);
    if cache_key
        .as_deref()
        .is_some_and(verified_commit_cache_contains)
    {
        VERIFIED_CONSENSUS_V2_COMMIT_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
        return Ok(());
    }
    let graph = read_consensus_v2_qc_graph_for_proposal(
        data_dir,
        domain,
        validators,
        commit.proposal.round.view,
        commit.proposal.valid_qc.as_ref(),
        commit.timeout_certificate.as_ref(),
    )?;
    // `verify_consensus_v2_commit` already verifies `commit.prepare_qc`,
    // `commit.precommit_qc`, and calls `consensus_v2_commit_from_precommit_qc`.
    let committed =
        verify_consensus_v2_commit(domain, validators, commit, &graph, merge_activation)
            .map_err(ordering_error)?;
    if committed != commit.proposal.block {
        return Err(invalid_data(
            "consensus v2 commit block does not match signed proposal",
        ));
    }
    if let Some(key) = cache_key {
        verified_commit_cache_insert(key);
    }
    Ok(())
}

pub fn verify_consensus_v2_finality_requirement(
    data_dir: &Path,
    genesis: &Genesis,
    block_proposal: &BlockProposalFile,
    certificate_file: Option<&BlockCertificateFile>,
) -> io::Result<()> {
    // Every certified block is applied through here: its time and late votes
    // are checked against this validator's chain before anything is written.
    crate::block_clock::validate_certified_block_clock(
        data_dir,
        genesis,
        block_proposal.block_height,
        certificate_file,
    )?;
    let active = consensus_v2_active_at(genesis, block_proposal.block_height);
    match (active, certificate_file) {
        (false, Some(certificate)) if certificate.consensus_v2_commit.is_some() => Err(
            invalid_data("consensus v2 commit supplied before activation height"),
        ),
        (false, _) => Ok(()),
        (true, None) => Err(invalid_data(
            "consensus v2 activation requires an external finality certificate",
        )),
        (true, Some(certificate)) => {
            let commit = certificate.consensus_v2_commit.as_ref().ok_or_else(|| {
                invalid_data("consensus v2 activation requires a precommit QC artifact")
            })?;
            // A block built locally from the batch has no time and no late
            // votes: the proposer chose them, and the certificate carries them.
            if block_proposal.block_time_ms.is_none() && certificate.block_time_ms.is_some() {
                let mut block_proposal = block_proposal.clone();
                block_proposal.block_time_ms = certificate.block_time_ms;
                block_proposal.late_votes = certificate.late_votes.clone();
                return verify_consensus_v2_commit_for_block(data_dir, &block_proposal, commit);
            }
            verify_consensus_v2_commit_for_block(data_dir, block_proposal, commit)
        }
    }
}

pub fn write_consensus_v2_block_certificate_file(
    path: &Path,
    certificate: &BlockCertificateFile,
) -> io::Result<()> {
    if certificate.consensus_v2_commit.is_none() {
        return Err(invalid_data(
            "consensus v2 certificate write requires attached commit",
        ));
    }
    write_block_certificate_file(path, certificate)
}

fn check_signer_key(
    validators: &ConsensusV2ValidatorSet,
    height: u64,
    name: &str,
    key: &str,
) -> io::Result<()> {
    if validators.compact_at(height)
        && !validators
            .validators
            .iter()
            .any(|v| v.validator_id == name && v.public_key_hex == key)
    {
        return Err(invalid_data(
            "local signer key differs from certifying registry",
        ));
    }
    Ok(())
}

pub fn trace_vote_time(
    event: &str,
    validator: &str,
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    at: std::time::SystemTime,
) {
    let unix_ms = at
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    eprintln!("vote_time event={event} unix_ms={unix_ms} height={} view={} phase={phase:?} validator={validator}", round.height, round.view);
}

fn sign_consensus_v2_vote(
    keep: bool,
    data_dir: &Path,
    key_file: &Path,
    validator_id: &str,
    domain: postfiat_types::ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: Option<postfiat_types::ConsensusV2BlockRef>,
) -> io::Result<ConsensusV2Vote> {
    let signer = validator_signer_for(key_file)?;
    let key = signer.validator_key(CONSENSUS_V2_VOTE_CONTEXT, Some(validator_id))?;
    check_signer_key(validators, round.height, &key.node_id, &key.public_key_hex)?;
    let mut vote = ConsensusV2Vote {
        schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
        domain,
        round,
        phase,
        block,
        validator: key.node_id.clone(),
        signature: signature_shell(&key),
    };
    let message = consensus_v2_vote_signing_bytes(&vote).map_err(ordering_error)?;
    vote.signature.signature_hex =
        bytes_to_hex(&signer.sign(&key.node_id, CONSENSUS_V2_VOTE_CONTEXT, &message)?);
    if keep {
        trace_vote_time(
            "signed",
            validator_id,
            round,
            phase,
            std::time::SystemTime::now(),
        );
    }
    if phase == ConsensusV2Phase::Prepare {
        crate::crash_injection::cut("C2b", data_dir, Some(round.height), Some(round.view));
    } else {
        crate::crash_injection::cut("C2d", data_dir, Some(round.height), Some(round.view));
    }
    verify_consensus_v2_vote(&vote.domain, validators, &vote).map_err(ordering_error)?;
    if keep {
        let path = crate::kept_vote_path(data_dir, &vote.domain, round, phase);
        let write = || -> io::Result<()> {
            std::fs::create_dir_all(path.parent().expect("kept votes directory"))?;
            let tmp = path.with_extension("vote.tmp");
            std::fs::write(&tmp, serde_json::to_vec(&vote).map_err(invalid_data)?)?;
            std::fs::rename(tmp, &path)
        };
        if let Err(error) = write() {
            eprintln!("WARN could not keep vote {}: {error}", path.display());
        }
    }
    Ok(vote)
}

/// The V2 proposal and both QCs cover the exact archive payload, ordered receipts
/// and FastPay evidence on the registered validator profile.
pub fn finality_payload_commitment(
    genesis: &Genesis,
    payload: &str,
    receipts: &[String],
    effects: &[postfiat_types::FastPayVersionFenceV1],
) -> io::Result<String> {
    let Some(hash) = genesis.root_account_hash else {
        if genesis.ledger_engine_activation_height.is_some() {
            return Err(invalid_data(
                "ledger engine finality requires root_account_hash",
            ));
        }
        return Ok(payload.to_owned());
    };
    let fields = serde_json::to_vec(&(payload, receipts, effects)).map_err(io::Error::other)?;
    Ok(bytes_to_hex(
        &hash.digest(&[b"postfiat.finality.payload.v1", &fields]),
    ))
}

/// The payload hash a consensus V2 block reference carries for `block`: on a
/// chain with root accounts it also covers the receipts and FastPay evidence,
/// so it is not `block.payload_hash`.
pub fn proposal_payload_commitment(
    data_dir: &Path,
    block: &BlockProposalFile,
) -> io::Result<String> {
    #[cfg(feature = "new-devnet-accounts")]
    {
        let genesis = postfiat_storage::NodeStore::new(data_dir).read_genesis()?;
        finality_payload_commitment(
            &genesis,
            &block.payload_hash,
            &block.receipt_ids,
            &block.fastpay_pre_state_effects,
        )
    }
    #[cfg(not(feature = "new-devnet-accounts"))]
    {
        let _ = data_dir;
        Ok(block.payload_hash.clone())
    }
}

pub fn verify_consensus_v2_proposal_matches_block(
    data_dir: &Path,
    block: &BlockProposalFile,
    proposal: &ConsensusV2Proposal,
) -> io::Result<()> {
    let expected_parent = consensus_v2_parent_block_id(&proposal.domain, block)?;
    if proposal.round.height != block.block_height
        || proposal.round.view != block.view
        || proposal.proposer != block.proposer
        || proposal.block.height != block.block_height
        || proposal.block.parent_block_id != expected_parent
        || proposal.block.payload_hash != proposal_payload_commitment(data_dir, block)?
        || proposal.block.state_root != block.state_root
        || proposal.block.bridge_exit_root != block.bridge_exit_root
        || proposal.block.pftl_uniswap_receipt_root != block.pftl_uniswap_receipt_root
        || proposal.block.external_lane_export_root != block.external_lane_export_root
        || proposal.block.time_and_late_votes_root
            != postfiat_types::block_time_and_late_votes_root_for(
                block.block_time_ms,
                &block.late_votes,
            )
    {
        return Err(invalid_data(
            "consensus v2 proposal does not match ordered block proposal",
        ));
    }
    Ok(())
}

fn consensus_v2_parent_block_id(
    domain: &postfiat_types::ConsensusV2Domain,
    block: &BlockProposalFile,
) -> io::Result<String> {
    if block.block_height == 1 && block.parent_hash == "genesis" {
        return consensus_v2_genesis_parent_id(domain).map_err(ordering_error);
    }
    Ok(block.parent_hash.clone())
}

fn signature_shell(key: &crate::validator_signer::ValidatorPublicKey) -> ConsensusV2Signature {
    ConsensusV2Signature {
        algorithm_id: key.algorithm_id.clone(),
        signer: key.node_id.clone(),
        public_key_hex: key.public_key_hex.clone(),
        signature_hex: "00".to_string(),
    }
}

fn ordering_error(error: impl std::fmt::Display) -> io::Error {
    invalid_data(error)
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
#[path = "consensus_v2_delayed_certificate_tests.rs"]
mod delayed_certificate_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use postfiat_ordering_fast::{certify_consensus_v2_timeouts, leader_for_view};

    use crate::{
        export_snapshot, import_snapshot, init_consensus_v2, InitConsensusV2Options, NodeStore,
        SnapshotExportOptions, SnapshotImportOptions, BLOCK_PROPOSAL_FILE_SCHEMA,
        VALIDATOR_KEYS_FILE, VALIDATOR_REGISTRY_FILE,
    };

    #[test]
    fn ledger_engine_finality_requires_root_hash_and_binds_each_receipt() {
        let mut genesis = Genesis::new("finality-binding");
        let payload = "ab".repeat(48);
        let receipts = ["11".repeat(48), "22".repeat(48), "33".repeat(48)];
        let commit =
            |g: &Genesis, ids: &[String]| finality_payload_commitment(g, &payload, ids, &[]);
        assert_eq!(commit(&genesis, &receipts).unwrap(), payload);

        genesis.ledger_engine_activation_height = Some(1);
        genesis.ledger_engine_row_version = Some(1);
        genesis.ordered_history_v2_activation_height = Some(1);
        assert_eq!(
            commit(&genesis, &receipts).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(commit(&genesis, &[]).is_err());

        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        let expected = commit(&genesis, &receipts).unwrap();
        for i in 0..receipts.len() {
            let mut changed = receipts.clone();
            changed[i] = "ff".repeat(48);
            assert_ne!(commit(&genesis, &changed).unwrap(), expected);
        }
        assert_ne!(commit(&genesis, &receipts[..2]).unwrap(), expected);
        let mut reordered = receipts;
        reordered.swap(0, 1);
        assert_ne!(commit(&genesis, &reordered).unwrap(), expected);
    }

    fn unique_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "postfiat-consensus-v2-finality-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ))
    }

    fn check_reply_reuse(data_dir: &Path, proposal: &ConsensusV2Proposal, vote: &ConsensusV2Vote) {
        use postfiat_crypto_provider::take_signature_verifications;

        let load = || ConsensusV2VoteRound::for_proposal(data_dir, 1, proposal).unwrap();
        let round = load();
        take_signature_verifications();
        round.verify_reply(vote).unwrap();
        round.verify_reply(vote).unwrap();
        assert_eq!(take_signature_verifications(), 1);
        let mut changed = vote.clone();
        changed.signature.signature_hex = "00".repeat(vote.signature.signature_hex.len() / 2);
        assert!(round.verify_reply(&changed).is_err());
        assert!(round.verify_reply(&changed).is_err());
        changed = vote.clone();
        changed.round.view += 1;
        assert!(round.verify_reply(&changed).is_err());
        changed = vote.clone();
        changed.domain.committee_epoch += 1;
        assert!(round.verify_reply(&changed).is_err());
        let other = load();
        take_signature_verifications();
        other.verify_reply(vote).unwrap();
        assert_eq!(take_signature_verifications(), 1);
    }

    #[test]
    fn four_nodes_require_prepare_and_precommit_qcs_for_exact_block() {
        let root = unique_root();
        let mut data_dirs = Vec::new();
        let mut statuses = Vec::new();
        for index in 0..4 {
            let data_dir = root.join(format!("validator-{index}"));
            let status = init_consensus_v2(InitConsensusV2Options {
                data_dir: data_dir.clone(),
                chain_id: "postfiat-consensus-v2-finality-test".to_string(),
                node_id: format!("validator-{index}"),
                validator_count: 4,
                activation_height: 1,
                storage_activation_height: None,
            })
            .expect("init validator");
            data_dirs.push(data_dir);
            statuses.push(status);
        }
        assert!(statuses
            .windows(2)
            .all(|pair| pair[0].genesis_hash == pair[1].genesis_hash));
        let shared_keys = std::fs::read(data_dirs[0].join(VALIDATOR_KEYS_FILE))
            .expect("read shared validator keys");
        let shared_registry = std::fs::read(data_dirs[0].join(VALIDATOR_REGISTRY_FILE))
            .expect("read shared validator registry");
        for data_dir in data_dirs.iter().skip(1) {
            std::fs::write(data_dir.join(VALIDATOR_KEYS_FILE), &shared_keys)
                .expect("stage shared validator keys");
            std::fs::write(data_dir.join(VALIDATOR_REGISTRY_FILE), &shared_registry)
                .expect("stage shared validator registry");
        }
        let (domain, validators) = live_consensus_v2_context(&data_dirs[0]).expect("live context");
        let proposer = leader_for_view(&validators.validator_ids(), 1, 0).expect("leader");
        let proposer_index = validators
            .validator_ids()
            .iter()
            .position(|validator| validator == &proposer)
            .expect("proposer index");
        let block = BlockProposalFile {
            schema: BLOCK_PROPOSAL_FILE_SCHEMA.to_string(),
            chain_id: domain.chain_id.clone(),
            genesis_hash: domain.genesis_hash.clone(),
            protocol_version: domain.protocol_version,
            block_height: 1,
            view: 0,
            parent_hash: statuses[0].block_tip_hash.clone(),
            proposer,
            batch_kind: "transparent".to_string(),
            batch_id: "11".repeat(48),
            payload_hash: "22".repeat(48),
            state_root: "33".repeat(48),
            bridge_exit_root: None,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: Vec::new(),
            receipt_count: 0,
            receipt_ids: Vec::new(),
            fastpay_pre_state_effects: Vec::new(),
            signature: None,
        };
        let proposal = create_consensus_v2_proposal_for_block(
            &data_dirs[proposer_index],
            &block,
            None,
            &data_dirs[proposer_index].join(VALIDATOR_KEYS_FILE),
        )
        .expect("create v2 proposal");
        let prepare_votes = data_dirs
            .iter()
            .enumerate()
            .map(|(index, data_dir)| {
                create_consensus_v2_prepare_vote(
                    data_dir,
                    &proposal,
                    None,
                    &data_dir.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{index}"),
                )
                .expect("prepare vote")
            })
            .collect::<Vec<_>>();
        // The mismatched proposal must fail before looking up any committee.
        let error = ConsensusV2VoteRound::for_proposal(&root.join("absent"), 2, &proposal)
            .err()
            .expect("wrong height");
        assert_eq!(error.to_string(), "consensus proposal height mismatch");
        check_reply_reuse(&data_dirs[proposer_index], &proposal, &prepare_votes[0]);
        let prepare_qc = certify_and_persist_consensus_v2_votes(
            &data_dirs[proposer_index],
            proposal.round,
            ConsensusV2Phase::Prepare,
            Some(proposal.block.clone()),
            prepare_votes,
        )
        .expect("prepare QC");
        let precommit_votes = data_dirs
            .iter()
            .enumerate()
            .map(|(index, data_dir)| {
                create_consensus_v2_precommit_vote(
                    data_dir,
                    &prepare_qc,
                    &data_dir.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{index}"),
                )
                .expect("precommit vote")
            })
            .collect::<Vec<_>>();
        check_reply_reuse(&data_dirs[proposer_index], &proposal, &precommit_votes[0]);
        let precommit_qc = certify_and_persist_consensus_v2_votes(
            &data_dirs[proposer_index],
            proposal.round,
            ConsensusV2Phase::Precommit,
            Some(proposal.block.clone()),
            precommit_votes,
        )
        .expect("precommit QC");
        let commit = assemble_consensus_v2_commit(
            &data_dirs[proposer_index],
            &block,
            proposal.clone(),
            None,
            prepare_qc.clone(),
            precommit_qc.clone(),
        )
        .expect("assemble commit");
        for data_dir in &data_dirs {
            verify_consensus_v2_commit_for_block(data_dir, &block, &commit)
                .expect("every node verifies commit");
        }
        let mut wrong_block = block.clone();
        wrong_block.state_root = "44".repeat(48);
        assert!(
            verify_consensus_v2_commit_for_block(&data_dirs[0], &wrong_block, &commit).is_err()
        );

        let genesis = NodeStore::new(&data_dirs[0])
            .read_genesis()
            .expect("read genesis");
        assert!(consensus_v2_active_at(&genesis, 1));

        // A timeout after view zero is signed only after each node has
        // durably advanced its timeout high-water mark. The recovered leader
        // must re-propose the locked block and obtain a fresh two-phase commit.
        let timeout_round = ConsensusV2Round { height: 1, view: 0 };
        let timeout_votes = data_dirs
            .iter()
            .enumerate()
            .map(|(index, data_dir)| {
                create_consensus_v2_timeout_vote(
                    data_dir,
                    timeout_round,
                    &data_dir.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{index}"),
                )
                .expect("timeout vote after restart-safe lock")
            })
            .collect::<Vec<_>>();
        let graph = read_consensus_v2_qc_graph(&data_dirs[proposer_index], &domain, &validators)
            .expect("read persisted QC graph");
        let timeout_certificate = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            timeout_round,
            ConsensusV2Phase::Precommit,
            timeout_votes,
            &graph,
            None,
        )
        .expect("timeout certificate");
        let recovery_view = 1;
        let recovery_proposer =
            leader_for_view(&validators.validator_ids(), 1, recovery_view).expect("leader");
        let recovery_index = validators
            .validator_ids()
            .iter()
            .position(|validator| validator == &recovery_proposer)
            .expect("recovery proposer index");
        let mut recovery_block = block.clone();
        recovery_block.view = recovery_view;
        recovery_block.proposer = recovery_proposer;
        let recovery_proposal = create_consensus_v2_proposal_for_block(
            &data_dirs[recovery_index],
            &recovery_block,
            Some(&timeout_certificate),
            &data_dirs[recovery_index].join(VALIDATOR_KEYS_FILE),
        )
        .expect("recovery proposal");
        assert_eq!(recovery_proposal.block, proposal.block);
        let recovery_prepare_votes = data_dirs
            .iter()
            .enumerate()
            .map(|(index, data_dir)| {
                create_consensus_v2_prepare_vote(
                    data_dir,
                    &recovery_proposal,
                    Some(&timeout_certificate),
                    &data_dir.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{index}"),
                )
                .expect("recovery prepare")
            })
            .collect::<Vec<_>>();
        let recovery_prepare_qc = certify_and_persist_consensus_v2_votes(
            &data_dirs[recovery_index],
            recovery_proposal.round,
            ConsensusV2Phase::Prepare,
            Some(recovery_proposal.block.clone()),
            recovery_prepare_votes,
        )
        .expect("recovery prepare QC");
        let recovery_precommit_votes = data_dirs
            .iter()
            .enumerate()
            .map(|(index, data_dir)| {
                create_consensus_v2_precommit_vote(
                    data_dir,
                    &recovery_prepare_qc,
                    &data_dir.join(VALIDATOR_KEYS_FILE),
                    &format!("validator-{index}"),
                )
                .expect("recovery precommit")
            })
            .collect::<Vec<_>>();
        let recovery_precommit_qc = certify_and_persist_consensus_v2_votes(
            &data_dirs[recovery_index],
            recovery_proposal.round,
            ConsensusV2Phase::Precommit,
            Some(recovery_proposal.block.clone()),
            recovery_precommit_votes,
        )
        .expect("recovery precommit QC");
        let recovery_commit = assemble_consensus_v2_commit(
            &data_dirs[recovery_index],
            &recovery_block,
            recovery_proposal,
            Some(timeout_certificate),
            recovery_prepare_qc,
            recovery_precommit_qc,
        )
        .expect("recovery commit");
        assert_eq!(recovery_commit.prior_qcs, vec![prepare_qc.clone()]);
        verify_consensus_v2_commit(
            &domain,
            &validators,
            &recovery_commit,
            &postfiat_ordering_fast::ConsensusV2QcGraph::default(),
            None,
        )
        .expect("self-contained recovery commit");

        // Tampering the stored view-0 prepare QC on disk must fail closed even
        // though `recovery_commit.prior_qcs` carries an intact copy.
        let stored_qc_path = data_dirs[recovery_index]
            .join(crate::CONSENSUS_V2_QC_DIR)
            .join(format!(
                "epoch-{}-{}-{}.json",
                domain.committee_epoch, domain.committee_root, prepare_qc.certificate_id
            ));
        let original_stored_qc =
            std::fs::read(&stored_qc_path).expect("read stored view-0 prepare QC");
        let mut tampered_stored_qc = prepare_qc.clone();
        tampered_stored_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            .replace_range(0..2, "00");
        if tampered_stored_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            == prepare_qc.votes.legacy().unwrap()[0]
                .signature
                .signature_hex
        {
            tampered_stored_qc.votes.legacy_mut().unwrap()[0]
                .signature
                .signature_hex
                .replace_range(0..2, "ff");
        }
        std::fs::write(
            &stored_qc_path,
            serde_json::to_vec_pretty(&tampered_stored_qc).expect("serialize tampered QC"),
        )
        .expect("write tampered stored QC");
        let tampered_commit_err = verify_consensus_v2_commit_for_block(
            &data_dirs[recovery_index],
            &recovery_block,
            &recovery_commit,
        )
        .expect_err("tampered stored QC must fail closed even when commit carries prior_qcs");
        assert!(
            tampered_commit_err
                .to_string()
                .contains("consensus v2 persisted QC"),
            "{tampered_commit_err}"
        );
        let tampered_proposal_err = create_consensus_v2_proposal_for_block(
            &data_dirs[recovery_index],
            &recovery_block,
            recovery_commit.timeout_certificate.as_ref(),
            &data_dirs[recovery_index].join(VALIDATOR_KEYS_FILE),
        )
        .expect_err("tampered stored QC must fail closed during view-1 proposal creation");
        assert!(
            tampered_proposal_err
                .to_string()
                .contains("consensus v2 persisted QC"),
            "{tampered_proposal_err}"
        );
        std::fs::write(&stored_qc_path, &original_stored_qc).expect("restore stored QC");
        verify_consensus_v2_commit_for_block(
            &data_dirs[recovery_index],
            &recovery_block,
            &recovery_commit,
        )
        .expect("restored stored QC verifies cleanly");

        let snapshot_dir = root.join("snapshot");
        let restored_dir = root.join("restored");
        export_snapshot(SnapshotExportOptions {
            data_dir: data_dirs[0].clone(),
            snapshot_dir: snapshot_dir.clone(),
        })
        .expect("export consensus v2 safety snapshot");
        import_snapshot(SnapshotImportOptions {
            data_dir: restored_dir.clone(),
            snapshot_dir,
            node_id: None,
        })
        .expect("restore consensus v2 safety snapshot");
        let (restored_domain, restored_validators) =
            live_consensus_v2_context(&restored_dir).expect("restored context");
        assert_eq!(
            read_consensus_v2_safety_state(&restored_dir, &restored_domain, 1)
                .expect("restored safety state"),
            read_consensus_v2_safety_state(&data_dirs[0], &domain, 1).expect("source safety state")
        );
        read_consensus_v2_qc_graph(&restored_dir, &restored_domain, &restored_validators)
            .expect("restored QC graph verifies");
        std::fs::remove_dir_all(root).expect("cleanup finality test");
    }
}
