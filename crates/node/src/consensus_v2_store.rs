use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use postfiat_ordering_fast::{
    authorize_consensus_v2_precommit_vote, authorize_consensus_v2_prepare_vote,
    authorize_consensus_v2_timeout_vote, consensus_v2_domain, consensus_v2_qc_ref,
    initial_consensus_v2_safety_state, verify_consensus_v2_qc, verify_consensus_v2_timeout_vote,
    ConsensusV2QcGraph, ConsensusV2Validator, ConsensusV2ValidatorSet,
};
use postfiat_types::{
    ConsensusV2Domain, ConsensusV2Phase, ConsensusV2Proposal, ConsensusV2QcRef,
    ConsensusV2QuorumCertificate, ConsensusV2Round, ConsensusV2SafetyState,
    ConsensusV2TimeoutCertificate, ConsensusV2TimeoutVote, CONSENSUS_V2_SAFETY_STATE_SCHEMA,
};

use crate::{
    active_validator_pubkeys_in, atomic_write, genesis_hash, validator_set_state_for_block,
    NodeStore,
};

#[doc(hidden)]
pub const CONSENSUS_V2_SAFETY_DIR: &str = "consensus-v2-safety";
#[doc(hidden)]
pub const CONSENSUS_V2_QC_DIR: &str = "consensus-v2-qcs";

/// Verification of delayed evidence uses the committee for its signed height.
pub fn consensus_v2_context_for_height(
    data_dir: &Path,
    height: u64,
) -> io::Result<(ConsensusV2Domain, ConsensusV2ValidatorSet)> {
    let genesis = NodeStore::new(data_dir).read_genesis()?;
    crate::consensus_artifacts::vote_context_at(data_dir, &genesis, height)
}

pub fn live_consensus_v2_context(
    data_dir: &Path,
) -> io::Result<(ConsensusV2Domain, ConsensusV2ValidatorSet)> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let committed_height = match store.read_chain_tip() {
        Ok(tip) => {
            if tip.chain_id != genesis.chain_id
                || tip.genesis_hash != genesis_hash(&genesis)
                || tip.protocol_version != genesis.protocol_version
            {
                return Err(invalid_data(
                    "consensus v2 chain tip does not match local genesis",
                ));
            }
            tip.height
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => store
            .read_blocks()?
            .blocks
            .last()
            .map_or(0, |block| block.header.height),
        Err(error) => return Err(error),
    };
    // The committee of the next block: registry updates due at
    // `committed_height + 1` are applied, as block replay and the voter do.
    let next_height = committed_height
        .checked_add(1)
        .ok_or_else(|| invalid_data("consensus v2 next height overflow"))?;
    if genesis.compact_votes_at(next_height) {
        return crate::consensus_artifacts::vote_context_at(data_dir, &genesis, next_height);
    }
    let (governance, registry) = validator_set_state_for_block(&store, &genesis, next_height)?;
    let committee_epoch = 1u64
        .checked_add(
            governance
                .validator_registry_updates
                .iter()
                .filter(|update| update.activation_height <= committed_height)
                .count() as u64,
        )
        .ok_or_else(|| invalid_data("consensus v2 committee epoch overflow"))?;
    // The governed active set with its registered keys, as block replay
    // derives it (`block_replay_wallet.rs`), not the genesis names: a removed,
    // suspended, admitted or rotated validator is reflected from the height
    // its registry update activates.
    let validators = active_validator_pubkeys_in(&registry, &governance)?
        .into_iter()
        .map(|(validator_id, public_key_hex)| ConsensusV2Validator {
            validator_id,
            public_key_hex,
        })
        .collect::<Vec<_>>();
    let mut validators = ConsensusV2ValidatorSet::try_new(validators)
        .map_err(|error| invalid_data(format!("consensus v2 validator set: {error}")))?;
    validators.compact_vote_activation_height = genesis.compact_vote_activation_height;
    let live_genesis_hash = genesis_hash(&genesis);
    let domain = consensus_v2_domain(
        genesis.chain_id,
        live_genesis_hash,
        genesis.protocol_version,
        committee_epoch,
        &validators,
    );
    Ok((domain, validators))
}

/// A live signer uses the next-block committee. Reject a mismatched height
/// before recording authorization or sending bytes to the signer.
pub(crate) fn signing_context_for_height(
    data_dir: &Path,
    height: u64,
) -> io::Result<(ConsensusV2Domain, ConsensusV2ValidatorSet)> {
    let (domain, set) = live_consensus_v2_context(data_dir)?;
    if set.compact_vote_activation_height.is_some() {
        let (expected, _) = consensus_v2_context_for_height(data_dir, height)?;
        if domain != expected {
            return Err(invalid_data(
                "signing committee differs from committee at vote height",
            ));
        }
    }
    Ok((domain, set))
}

/// The chain's timeout-QC merge activation height (genesis field, else the
/// earliest governance amendment), read from `data_dir`. Every consensus v2
/// timeout certificate, proposal and commit check on a live or replayed chain
/// passes this to `postfiat_ordering_fast`, so a node applies the released
/// rule below the height and the merge rule from it on.
pub fn live_consensus_v2_timeout_qc_merge_activation_height(
    data_dir: &Path,
) -> io::Result<Option<u64>> {
    let store = NodeStore::new(data_dir);
    Ok(
        postfiat_types::consensus_v2_timeout_qc_merge_activation_height(
            &store.read_genesis()?,
            &store.read_governance()?,
        ),
    )
}

/// The highest prepare, precommit and timeout rounds the consensus-v2
/// safety files in `data_dir` record for `chain_id` and `genesis_hash`, for
/// `consensus-signer-export`.
pub fn recorded_consensus_v2_rounds(
    data_dir: &Path,
    chain_id: &str,
    genesis_hash: &str,
) -> io::Result<[Option<ConsensusV2Round>; 3]> {
    let directory = data_dir.join(CONSENSUS_V2_SAFETY_DIR);
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok([None; 3]),
        Err(error) => return Err(error),
    };
    let mut highest: [Option<ConsensusV2Round>; 3] = [None; 3];
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".json") || name.ends_with(".timeout-vote.json") {
            continue;
        }
        let state: ConsensusV2SafetyState = serde_json::from_slice(&std::fs::read(entry.path())?)
            .map_err(|error| {
            invalid_data(format!("consensus v2 safety state `{name}`: {error}"))
        })?;
        if state.domain.chain_id != chain_id || state.domain.genesis_hash != genesis_hash {
            continue;
        }
        for (slot, round) in highest.iter_mut().zip([
            state.highest_prepare_round,
            state.highest_precommit_round,
            state.highest_timeout_round,
        ]) {
            if let Some(round) = round {
                if slot.is_none_or(|seen| (round.height, round.view) > (seen.height, seen.view)) {
                    *slot = Some(round);
                }
            }
        }
    }
    Ok(highest)
}

pub fn read_consensus_v2_safety_state(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    height: u64,
) -> io::Result<ConsensusV2SafetyState> {
    let path = consensus_v2_safety_path(data_dir, domain, height);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let state: ConsensusV2SafetyState =
                serde_json::from_slice(&bytes).map_err(|error| {
                    invalid_data(format!(
                        "consensus v2 safety state `{}` parse failed: {error}",
                        path.display()
                    ))
                })?;
            validate_live_safety_state(&state, domain, height)?;
            Ok(state)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Compatibility with v2 safety state written before artifacts were
            // namespaced by committee domain.  The embedded domain remains the
            // authority, so a stale/mismatched legacy file still fails closed.
            let legacy_path = legacy_consensus_v2_safety_path(data_dir, height);
            match std::fs::read(&legacy_path) {
                Ok(bytes) => {
                    let state: ConsensusV2SafetyState =
                        serde_json::from_slice(&bytes).map_err(|error| {
                            invalid_data(format!(
                                "consensus v2 safety state `{}` parse failed: {error}",
                                legacy_path.display()
                            ))
                        })?;
                    validate_live_safety_state(&state, domain, height)?;
                    Ok(state)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    initial_consensus_v2_safety_state(domain, height).map_err(|error| {
                        invalid_data(format!("consensus v2 initial safety state: {error}"))
                    })
                }
                Err(error) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

/// Verify a complete proposal and persist the resulting prepare-vote safety
/// state before the caller is allowed to emit a signature.
pub fn persist_consensus_v2_prepare_authorization(
    data_dir: &Path,
    proposal: &ConsensusV2Proposal,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
    qc_graph: &ConsensusV2QcGraph,
) -> io::Result<ConsensusV2SafetyState> {
    persist_consensus_v2_prepare_authorization_with(
        data_dir,
        proposal,
        timeout_certificate,
        qc_graph,
        |_, _, next| Ok(next.clone()),
    )
}

/// Keep the per-height safety guard held through the caller's signature
/// construction so another phase cannot advance the round floor first.
pub(crate) fn persist_consensus_v2_prepare_authorization_with<T>(
    data_dir: &Path,
    proposal: &ConsensusV2Proposal,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
    qc_graph: &ConsensusV2QcGraph,
    after_persist: impl FnOnce(
        &ConsensusV2Domain,
        &ConsensusV2ValidatorSet,
        &ConsensusV2SafetyState,
    ) -> io::Result<T>,
) -> io::Result<T> {
    let (domain, validators) = signing_context_for_height(data_dir, proposal.round.height)?;
    let merge_activation = live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?;
    if proposal.domain != domain {
        return Err(invalid_data(
            "consensus v2 proposal does not use live domain",
        ));
    }
    with_safety_guard(data_dir, proposal.round.height, || {
        let current = read_consensus_v2_safety_state(data_dir, &domain, proposal.round.height)?;
        let next = authorize_consensus_v2_prepare_vote(
            &current,
            &domain,
            &validators,
            proposal,
            timeout_certificate,
            qc_graph,
            merge_activation,
        )
        .map_err(|error| invalid_data(format!("consensus v2 prepare authorization: {error}")))?;
        write_consensus_v2_safety_state(data_dir, &next)?;
        crate::crash_injection::cut(
            "C1a",
            data_dir,
            Some(proposal.round.height),
            Some(proposal.round.view),
        );
        after_persist(&domain, &validators, &next)
    })
}

/// Verify a prepare QC and persist the lock/high-QC/precommit round before the
/// caller is allowed to emit a precommit signature.
pub fn persist_consensus_v2_precommit_authorization(
    data_dir: &Path,
    prepare_qc: &ConsensusV2QuorumCertificate,
) -> io::Result<ConsensusV2SafetyState> {
    persist_consensus_v2_precommit_authorization_with(data_dir, prepare_qc, |_, _, next| {
        Ok(next.clone())
    })
}

/// Keep the per-height safety guard held through the caller's signature
/// construction so another phase cannot advance the round floor first.
pub(crate) fn persist_consensus_v2_precommit_authorization_with<T>(
    data_dir: &Path,
    prepare_qc: &ConsensusV2QuorumCertificate,
    after_persist: impl FnOnce(
        &ConsensusV2Domain,
        &ConsensusV2ValidatorSet,
        &ConsensusV2SafetyState,
    ) -> io::Result<T>,
) -> io::Result<T> {
    let (domain, validators) = signing_context_for_height(data_dir, prepare_qc.round.height)?;
    if prepare_qc.domain != domain {
        return Err(invalid_data(
            "consensus v2 prepare QC does not use live domain",
        ));
    }
    with_safety_guard(data_dir, prepare_qc.round.height, || {
        let current = read_consensus_v2_safety_state(data_dir, &domain, prepare_qc.round.height)?;
        let next =
            authorize_consensus_v2_precommit_vote(&current, &domain, &validators, prepare_qc)
                .map_err(|error| {
                    invalid_data(format!("consensus v2 precommit authorization: {error}"))
                })?;
        // Persist the already-verified prepare QC before writing safety state
        // that references it (fast no-op if the identical QC is already on disk).
        write_verified_consensus_v2_qc_locked(data_dir, prepare_qc)?;
        write_consensus_v2_safety_state(data_dir, &next)?;
        crate::crash_injection::cut(
            "C3a",
            data_dir,
            Some(prepare_qc.round.height),
            Some(prepare_qc.round.view),
        );
        after_persist(&domain, &validators, &next)
    })
}

/// Persist a QC that the caller has ALREADY cryptographically verified against
/// the live `(domain, validators)` for `certificate.round.height`, while
/// already holding `with_safety_guard(data_dir, certificate.round.height, ...)`.
fn write_verified_consensus_v2_qc_locked(
    data_dir: &Path,
    certificate: &ConsensusV2QuorumCertificate,
) -> io::Result<ConsensusV2QcRef> {
    let reference = consensus_v2_qc_ref(certificate)
        .map_err(|error| invalid_data(format!("consensus v2 QC reference: {error}")))?;
    let path = consensus_v2_qc_path(data_dir, &certificate.domain, &certificate.certificate_id);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let existing: ConsensusV2QuorumCertificate =
                serde_json::from_slice(&bytes).map_err(|error| {
                    invalid_data(format!(
                        "consensus v2 QC `{}` parse failed: {error}",
                        path.display()
                    ))
                })?;
            if existing != *certificate {
                return Err(invalid_data(
                    "consensus v2 QC ID already contains different certificate",
                ));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut bytes = serde_json::to_vec_pretty(certificate).map_err(invalid_data)?;
            bytes.push(b'\n');
            atomic_write(&path, bytes)?;
        }
        Err(error) => return Err(error),
    }
    Ok(reference)
}

/// Persist a QC that the caller has ALREADY cryptographically verified against
/// the live `(domain, validators)` for `certificate.round.height`.
pub(crate) fn write_verified_consensus_v2_qc(
    data_dir: &Path,
    certificate: &ConsensusV2QuorumCertificate,
) -> io::Result<ConsensusV2QcRef> {
    with_safety_guard(data_dir, certificate.round.height, || {
        write_verified_consensus_v2_qc_locked(data_dir, certificate)
    })
}

/// Persist a verified QC before it may be referenced by a later-view artifact.
/// Existing IDs are immutable: a conflicting replacement fails closed.
pub fn persist_consensus_v2_qc(
    data_dir: &Path,
    certificate: &ConsensusV2QuorumCertificate,
) -> io::Result<ConsensusV2QcRef> {
    let genesis = NodeStore::new(data_dir).read_genesis()?;
    let (domain, validators) =
        crate::consensus_artifacts::vote_context_at(data_dir, &genesis, certificate.round.height)?;
    if certificate.domain != domain {
        return Err(invalid_data("consensus v2 QC does not use live domain"));
    }
    // A QC is self-contained: its committee, target, signatures, quorum and
    // canonical ID can be verified without rebuilding unrelated historical
    // QCs. Cross-QC references are resolved when proposals, timeouts and
    // commits are verified. Re-reading the complete append-only graph here
    // made every new QC persistence operation grow linearly with chain
    // height without adding a safety check for this certificate.
    verify_consensus_v2_qc(&domain, &validators, certificate)
        .map_err(|error| invalid_data(format!("consensus v2 QC: {error}")))?;
    write_verified_consensus_v2_qc(data_dir, certificate)
}

fn is_valid_consensus_v2_qc_id(certificate_id: &str) -> bool {
    certificate_id.len() == 96
        && certificate_id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_consensus_v2_qc_id(certificate_id: &str) -> io::Result<()> {
    if !is_valid_consensus_v2_qc_id(certificate_id) {
        return Err(invalid_data(format!(
            "consensus v2 QC reference has invalid certificate ID `{certificate_id}`"
        )));
    }
    Ok(())
}

/// A compact QC must be valid even when read from a durable sidecar.
pub(crate) fn check_historical_qc(
    data_dir: &Path,
    qc: &ConsensusV2QuorumCertificate,
) -> io::Result<()> {
    let genesis = NodeStore::new(data_dir).read_genesis()?;
    if genesis.compact_vote_activation_height.is_some() || qc.votes.legacy().is_none() {
        let (domain, validators) =
            crate::consensus_artifacts::vote_context_at(data_dir, &genesis, qc.round.height)?;
        verify_consensus_v2_qc(&domain, &validators, qc).map_err(invalid_data)?;
    }
    Ok(())
}

/// Read the QC named by the reference, checking compact evidence against its historical registry.
pub fn read_stored_consensus_v2_qc(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    reference: &ConsensusV2QcRef,
) -> io::Result<Option<ConsensusV2QuorumCertificate>> {
    validate_consensus_v2_qc_id(&reference.certificate_id)?;
    let expected_path = consensus_v2_qc_path(data_dir, domain, &reference.certificate_id);
    match std::fs::read(&expected_path) {
        Ok(bytes) => {
            let certificate: ConsensusV2QuorumCertificate = serde_json::from_slice(&bytes)
                .map_err(|error| {
                    invalid_data(format!(
                        "consensus v2 QC `{}` parse failed: {error}",
                        expected_path.display()
                    ))
                })?;
            if certificate.domain != *domain
                || certificate.certificate_id != reference.certificate_id
                || consensus_v2_qc_ref(&certificate).ok().as_ref() != Some(reference)
            {
                return Err(invalid_data(format!(
                    "consensus v2 QC `{}` does not match referenced certificate",
                    expected_path.display()
                )));
            }
            check_historical_qc(data_dir, &certificate)?;
            return Ok(Some(certificate));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let legacy_path = legacy_consensus_v2_qc_path(data_dir, &reference.certificate_id);
    match std::fs::read(&legacy_path) {
        Ok(bytes) => {
            let certificate: ConsensusV2QuorumCertificate = serde_json::from_slice(&bytes)
                .map_err(|error| {
                    invalid_data(format!(
                        "consensus v2 QC `{}` parse failed: {error}",
                        legacy_path.display()
                    ))
                })?;
            if certificate.certificate_id != reference.certificate_id {
                return Err(invalid_data(format!(
                    "consensus v2 QC path `{}` does not match certificate ID",
                    legacy_path.display()
                )));
            }
            if certificate.domain != *domain {
                return Ok(None);
            }
            if consensus_v2_qc_ref(&certificate).ok().as_ref() != Some(reference) {
                return Err(invalid_data(format!(
                    "consensus v2 QC `{}` does not match referenced certificate",
                    legacy_path.display()
                )));
            }
            check_historical_qc(data_dir, &certificate)?;
            Ok(Some(certificate))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Each distinct QC required by `certificate`, in vote order, resolved
/// in `graph`. The timeout certificate file carries them.
pub fn consensus_v2_timeout_certificate_high_qcs(
    graph: &ConsensusV2QcGraph,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    certificate: &ConsensusV2TimeoutCertificate,
) -> Result<Vec<ConsensusV2QuorumCertificate>, postfiat_ordering_fast::OrderingError> {
    let mut qcs = Vec::new();
    for reference in certificate.required_qcs() {
        let qc = graph.resolve_verified(domain, validators, reference)?;
        if !qcs.contains(qc) {
            qcs.push(qc.clone());
        }
    }
    Ok(qcs)
}

/// Adds to `graph` the full QCs a timeout vote or certificate at `round`
/// carries (unsigned hints). A carried QC is used only if it is a prepare QC
/// of the same height from no later view, one of the `named` (signed)
/// references, and verifies. Any other is ignored, logged once under
/// `context`, and the graph is used as it is. Returns the QCs added, which
/// the caller persists only after the vote or certificate verifies.
pub fn add_carried_consensus_v2_qcs(
    graph: &mut ConsensusV2QcGraph,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    round: ConsensusV2Round,
    named: &[&ConsensusV2QcRef],
    carried: &[ConsensusV2QuorumCertificate],
    context: &str,
) -> Vec<ConsensusV2QuorumCertificate> {
    let mut added = Vec::new();
    let mut ignored = 0usize;
    for certificate in carried {
        let Some(reference) = consensus_v2_qc_ref(certificate).ok().filter(|reference| {
            named.contains(&reference)
                && reference.phase == ConsensusV2Phase::Prepare
                && reference.round.height == round.height
                && reference.round.view <= round.view
        }) else {
            ignored += 1;
            continue;
        };
        if graph
            .resolve_verified(domain, validators, &reference)
            .is_ok()
        {
            continue;
        }
        match graph.insert_verified(domain, validators, certificate.clone()) {
            Ok(_) => added.push(certificate.clone()),
            Err(_) => ignored += 1,
        }
    }
    if ignored > 0 {
        eprintln!(
            "WARN {context}: ignored {ignored} carried consensus v2 QC(s) that it does not name or that do not verify"
        );
    }
    added
}

/// Persists the QCs `add_carried_consensus_v2_qcs` added, once the vote or
/// certificate that carried them verified. Holding a verified QC changes no
/// safety record (lock and high QC move only on authorization).
pub fn persist_carried_consensus_v2_qcs(
    data_dir: &Path,
    added: &[ConsensusV2QuorumCertificate],
) -> io::Result<()> {
    for certificate in added {
        persist_consensus_v2_qc(data_dir, certificate)?;
    }
    Ok(())
}

/// Load and cryptographically verify only the stored QCs named by `references`.
///
/// Stored QC files are content-addressed by 96-char hex `certificate_id`, so
/// resolving a height's timeout or view-change references is O(1) in chain
/// height instead of re-reading and re-verifying every QC since block 1.
/// Every loaded file is still checked for path/domain/ID match and verified
/// through `ConsensusV2QcGraph::insert_verified`, so any tampered stored file
/// fails closed. Missing files are omitted so callers may still supply carried
/// QCs (and fail closed if a required reference remains unresolved).
pub fn read_consensus_v2_qc_graph_for_refs<'a>(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    references: impl IntoIterator<Item = &'a ConsensusV2QcRef>,
) -> io::Result<ConsensusV2QcGraph> {
    let mut graph = ConsensusV2QcGraph::default();
    let mut seen = BTreeSet::new();
    let mut unique_ids = Vec::new();
    // A single height's view-change artifacts can legitimately name at most
    // one high QC per validator plus `timeout_certificate.high_qc` and
    // `proposal.valid_qc`. Validate and bound distinct IDs before touching disk.
    let max_refs = validators.validators.len().saturating_add(2);
    for reference in references {
        validate_consensus_v2_qc_id(&reference.certificate_id)?;
        if seen.insert(reference.certificate_id.as_str()) {
            if unique_ids.len() >= max_refs {
                return Err(invalid_data(format!(
                    "consensus v2 QC reference count exceeds bound ({max_refs})"
                )));
            }
            unique_ids.push(reference.certificate_id.as_str());
        }
    }
    for certificate_id in unique_ids {
        let expected_path = consensus_v2_qc_path(data_dir, domain, certificate_id);
        match std::fs::read(&expected_path) {
            Ok(bytes) => {
                let certificate: ConsensusV2QuorumCertificate = serde_json::from_slice(&bytes)
                    .map_err(|error| {
                        invalid_data(format!(
                            "consensus v2 QC `{}` parse failed: {error}",
                            expected_path.display()
                        ))
                    })?;
                if certificate.domain != *domain {
                    return Err(invalid_data(format!(
                        "consensus v2 QC path `{}` does not match live domain",
                        expected_path.display()
                    )));
                }
                if certificate.certificate_id != certificate_id {
                    return Err(invalid_data(format!(
                        "consensus v2 QC path `{}` does not match certificate ID",
                        expected_path.display()
                    )));
                }
                graph
                    .insert_verified(domain, validators, certificate)
                    .map_err(|error| invalid_data(format!("consensus v2 persisted QC: {error}")))?;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let legacy_path = legacy_consensus_v2_qc_path(data_dir, certificate_id);
        match std::fs::read(&legacy_path) {
            Ok(bytes) => {
                let certificate: ConsensusV2QuorumCertificate = serde_json::from_slice(&bytes)
                    .map_err(|error| {
                        invalid_data(format!(
                            "consensus v2 QC `{}` parse failed: {error}",
                            legacy_path.display()
                        ))
                    })?;
                if certificate.certificate_id != certificate_id {
                    return Err(invalid_data(format!(
                        "consensus v2 QC path `{}` does not match certificate ID",
                        legacy_path.display()
                    )));
                }
                if certificate.domain != *domain {
                    continue;
                }
                graph
                    .insert_verified(domain, validators, certificate)
                    .map_err(|error| invalid_data(format!("consensus v2 persisted QC: {error}")))?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(graph)
}

/// Load and verify only the stored QCs referenced by `certificate` and its votes.
pub fn read_consensus_v2_qc_graph_for_timeout_certificate(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    certificate: &ConsensusV2TimeoutCertificate,
) -> io::Result<ConsensusV2QcGraph> {
    let references = certificate.high_qc.iter().chain(certificate.required_qcs());
    read_consensus_v2_qc_graph_for_refs(data_dir, domain, validators, references)
}

/// Load and verify only the stored QCs referenced by a proposal and its
/// optional timeout certificate. View-zero proposals cannot carry timeout
/// evidence or a valid-round QC and return an empty graph.
pub fn read_consensus_v2_qc_graph_for_proposal(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    view: u64,
    valid_qc: Option<&ConsensusV2QcRef>,
    timeout_certificate: Option<&ConsensusV2TimeoutCertificate>,
) -> io::Result<ConsensusV2QcGraph> {
    if view == 0 {
        return Ok(ConsensusV2QcGraph::default());
    }
    let references = valid_qc
        .into_iter()
        .chain(timeout_certificate.and_then(|certificate| certificate.high_qc.as_ref()))
        .chain(
            timeout_certificate
                .into_iter()
                .flat_map(|certificate| certificate.required_qcs()),
        );
    read_consensus_v2_qc_graph_for_refs(data_dir, domain, validators, references)
}

/// View-zero proposals cannot carry timeout evidence or a valid-round QC, so
/// their verification has no historical QC dependency. Nonzero views retain
/// complete graph reconstruction and signature verification.
pub fn read_consensus_v2_qc_graph_for_view(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    view: u64,
) -> io::Result<ConsensusV2QcGraph> {
    if view == 0 {
        Ok(ConsensusV2QcGraph::default())
    } else {
        read_consensus_v2_qc_graph(data_dir, domain, validators)
    }
}

pub fn read_consensus_v2_qc_graph(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
) -> io::Result<ConsensusV2QcGraph> {
    let qc_dir = data_dir.join(CONSENSUS_V2_QC_DIR);
    let mut paths = match std::fs::read_dir(&qc_dir) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    paths.sort();
    let mut graph = ConsensusV2QcGraph::default();
    for path in paths {
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let bytes = std::fs::read(&path)?;
        let certificate: ConsensusV2QuorumCertificate =
            serde_json::from_slice(&bytes).map_err(|error| {
                invalid_data(format!(
                    "consensus v2 QC `{}` parse failed: {error}",
                    path.display()
                ))
            })?;
        let expected_path =
            consensus_v2_qc_path(data_dir, &certificate.domain, &certificate.certificate_id);
        let legacy_path = legacy_consensus_v2_qc_path(data_dir, &certificate.certificate_id);
        if path != expected_path && path != legacy_path {
            return Err(invalid_data(format!(
                "consensus v2 QC path `{}` does not match certificate ID",
                path.display()
            )));
        }
        if certificate.domain != *domain {
            // QCs from prior committee epochs remain durable audit evidence but
            // are not part of the live epoch's lock graph.
            continue;
        }
        graph
            .insert_verified(domain, validators, certificate)
            .map_err(|error| invalid_data(format!("consensus v2 persisted QC: {error}")))?;
    }
    Ok(graph)
}

/// Advance and persist the timeout high-water mark before timeout signing.
pub fn persist_consensus_v2_timeout_authorization(
    data_dir: &Path,
    round: ConsensusV2Round,
    high_qc: Option<&ConsensusV2QcRef>,
) -> io::Result<ConsensusV2SafetyState> {
    let high_qc = high_qc.cloned();
    persist_consensus_v2_timeout_authorization_selected_with(
        data_dir,
        round,
        move |_| high_qc,
        |_, _, _, _, next| Ok(next.clone()),
    )
}

/// The validator's timeout vote at `round`: the one it already signed there,
/// or a newly authorized and signed one. Both happen under the per-height
/// safety guard. A validator signs at most one timeout vote per (height,
/// view); asking again returns that same signed vote, so a recovery that lost
/// its votes can collect them again, and nothing new is ever signed for a
/// round it already timed out.
pub(crate) fn consensus_v2_timeout_vote_once(
    data_dir: &Path,
    round: ConsensusV2Round,
    validator_id: &str,
    sign: impl FnOnce(
        &ConsensusV2Domain,
        &ConsensusV2ValidatorSet,
        &ConsensusV2QcGraph,
        Option<&ConsensusV2QcRef>,
        &ConsensusV2SafetyState,
    ) -> io::Result<ConsensusV2TimeoutVote>,
) -> io::Result<ConsensusV2TimeoutVote> {
    let (domain, validators) = signing_context_for_height(data_dir, round.height)?;
    with_safety_guard(data_dir, round.height, || {
        let vote_path = consensus_v2_timeout_vote_path(data_dir, &domain, round);
        match std::fs::read(&vote_path) {
            Ok(bytes) => {
                let stored: ConsensusV2TimeoutVote =
                    serde_json::from_slice(&bytes).map_err(|error| {
                        invalid_data(format!(
                            "consensus v2 stored timeout vote `{}` parse failed: {error}",
                            vote_path.display()
                        ))
                    })?;
                let current = read_consensus_v2_safety_state(data_dir, &domain, round.height)?;
                if stored.domain != domain
                    || stored.round != round
                    || stored.validator != validator_id
                    || current
                        .highest_timeout_round
                        .is_none_or(|highest| highest < round)
                {
                    return Err(invalid_data(format!(
                        "consensus v2 stored timeout vote `{}` does not match this validator's safety record",
                        vote_path.display()
                    )));
                }
                let graph = read_consensus_v2_qc_graph_for_refs(
                    data_dir,
                    &domain,
                    &validators,
                    stored.high_qc.as_ref(),
                )?;
                verify_consensus_v2_timeout_vote(&domain, &validators, &stored, &graph).map_err(
                    |error| invalid_data(format!("consensus v2 stored timeout vote: {error}")),
                )?;
                return Ok(stored);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let current = read_consensus_v2_safety_state(data_dir, &domain, round.height)?;
        let high_qc = current.high_qc.clone();
        let graph =
            read_consensus_v2_qc_graph_for_refs(data_dir, &domain, &validators, high_qc.as_ref())?;
        let next = authorize_consensus_v2_timeout_vote(
            &current,
            &domain,
            &validators,
            round,
            high_qc.as_ref(),
            &graph,
        )
        .map_err(|error| invalid_data(format!("consensus v2 timeout authorization: {error}")))?;
        write_consensus_v2_safety_state(data_dir, &next)?;
        let vote = sign(&domain, &validators, &graph, high_qc.as_ref(), &next)?;
        let mut bytes = serde_json::to_vec_pretty(&vote).map_err(invalid_data)?;
        bytes.push(b'\n');
        atomic_write(vote_path, bytes)?;
        Ok(vote)
    })
}

fn consensus_v2_timeout_vote_path(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    round: ConsensusV2Round,
) -> PathBuf {
    data_dir.join(CONSENSUS_V2_SAFETY_DIR).join(format!(
        "{}-height-{}-view-{}.timeout-vote.json",
        consensus_v2_artifact_prefix(domain),
        round.height,
        round.view
    ))
}

fn persist_consensus_v2_timeout_authorization_selected_with<T>(
    data_dir: &Path,
    round: ConsensusV2Round,
    select_high_qc: impl FnOnce(&ConsensusV2SafetyState) -> Option<ConsensusV2QcRef>,
    after_persist: impl FnOnce(
        &ConsensusV2Domain,
        &ConsensusV2ValidatorSet,
        &ConsensusV2QcGraph,
        Option<&ConsensusV2QcRef>,
        &ConsensusV2SafetyState,
    ) -> io::Result<T>,
) -> io::Result<T> {
    let (domain, validators) = signing_context_for_height(data_dir, round.height)?;
    with_safety_guard(data_dir, round.height, || {
        let current = read_consensus_v2_safety_state(data_dir, &domain, round.height)?;
        let high_qc = select_high_qc(&current);
        let graph =
            read_consensus_v2_qc_graph_for_refs(data_dir, &domain, &validators, high_qc.as_ref())?;
        let next = authorize_consensus_v2_timeout_vote(
            &current,
            &domain,
            &validators,
            round,
            high_qc.as_ref(),
            &graph,
        )
        .map_err(|error| invalid_data(format!("consensus v2 timeout authorization: {error}")))?;
        write_consensus_v2_safety_state(data_dir, &next)?;
        after_persist(&domain, &validators, &graph, high_qc.as_ref(), &next)
    })
}

fn write_consensus_v2_safety_state(
    data_dir: &Path,
    state: &ConsensusV2SafetyState,
) -> io::Result<()> {
    validate_live_safety_state(state, &state.domain, state.current_height)?;
    let path = consensus_v2_safety_path(data_dir, &state.domain, state.current_height);
    let mut bytes = serde_json::to_vec_pretty(state).map_err(invalid_data)?;
    bytes.push(b'\n');
    atomic_write(path, bytes)
}

fn validate_live_safety_state(
    state: &ConsensusV2SafetyState,
    domain: &ConsensusV2Domain,
    height: u64,
) -> io::Result<()> {
    if state.schema != CONSENSUS_V2_SAFETY_STATE_SCHEMA
        || state.domain != *domain
        || state.current_height != height
    {
        return Err(invalid_data(
            "consensus v2 safety state schema, domain, or height mismatch",
        ));
    }
    Ok(())
}

fn consensus_v2_artifact_prefix(domain: &ConsensusV2Domain) -> String {
    format!("epoch-{}-{}", domain.committee_epoch, domain.committee_root)
}

// Keep the delivery cache separate from the unbounded safety notes.
pub(crate) const KEPT: &str = "consensus-v2-kept-votes";

/// Read the watermark and the corresponding published bytes as one snapshot.
/// Never let a reader observe the interval between the note and rename.
pub fn kept_vote_bytes(
    dir: &Path,
    domain: &ConsensusV2Domain,
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    proposer_collects: bool,
) -> io::Result<Option<Vec<u8>>> {
    with_safety_guard(dir, round.height, || {
        let state = read_consensus_v2_safety_state(dir, domain, round.height)?;
        let prior = match phase {
            ConsensusV2Phase::Prepare => state.highest_prepare_round,
            ConsensusV2Phase::Precommit => state.highest_precommit_round,
        };
        let path = kept_vote_path(dir, domain, round, phase);
        if prior.is_some_and(|r| r >= round) && (proposer_collects || path.exists()) {
            std::fs::read(path).map(Some)
        } else {
            Ok(None)
        }
    })
}

pub fn kept_vote_path(
    dir: &Path,
    domain: &ConsensusV2Domain,
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
) -> PathBuf {
    dir.join(KEPT).join(format!(
        "{}.{}.{}.{phase:?}.vote",
        round.height,
        consensus_v2_artifact_prefix(domain),
        round.view
    ))
}

pub(crate) fn prune_kept_votes(dir: &Path, height: u64, genesis: &postfiat_types::Genesis) {
    if genesis.validator_profile.is_none() {
        return;
    }
    let Ok(files) = std::fs::read_dir(dir.join(KEPT)) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        if (name.ends_with(".vote") || name.ends_with(".vote.tmp"))
            && name
                .split('.')
                .next()
                .and_then(|h| h.parse::<u64>().ok())
                .is_some_and(|h| h < height)
        {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

fn consensus_v2_safety_path(data_dir: &Path, domain: &ConsensusV2Domain, height: u64) -> PathBuf {
    data_dir.join(CONSENSUS_V2_SAFETY_DIR).join(format!(
        "{}-height-{height}.json",
        consensus_v2_artifact_prefix(domain)
    ))
}

fn legacy_consensus_v2_safety_path(data_dir: &Path, height: u64) -> PathBuf {
    data_dir
        .join(CONSENSUS_V2_SAFETY_DIR)
        .join(format!("height-{height}.json"))
}

fn consensus_v2_qc_path(
    data_dir: &Path,
    domain: &ConsensusV2Domain,
    certificate_id: &str,
) -> PathBuf {
    data_dir.join(CONSENSUS_V2_QC_DIR).join(format!(
        "{}-{certificate_id}.json",
        consensus_v2_artifact_prefix(domain)
    ))
}

fn legacy_consensus_v2_qc_path(data_dir: &Path, certificate_id: &str) -> PathBuf {
    data_dir
        .join(CONSENSUS_V2_QC_DIR)
        .join(format!("{certificate_id}.json"))
}

fn with_safety_guard<T>(
    data_dir: &Path,
    height: u64,
    action: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let safety_dir = data_dir.join(CONSENSUS_V2_SAFETY_DIR);
    std::fs::create_dir_all(&safety_dir)?;
    let guard_path = safety_dir.join(format!("height-{height}.guard"));
    let guard = open_guard(&guard_path)?;
    guard.lock()?;
    action()
}

fn open_guard(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{
        bytes_to_hex, hex_to_bytes, ml_dsa_65_sign_with_context, ML_DSA_65_ALGORITHM,
    };
    use postfiat_ordering_fast::{
        certify_consensus_v2_timeouts, certify_consensus_v2_votes, consensus_v2_block_ref,
        consensus_v2_proposal_signing_bytes, consensus_v2_timeout_vote_signing_bytes,
        consensus_v2_vote_signing_bytes, leader_for_view, CONSENSUS_V2_PROPOSAL_CONTEXT,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, CONSENSUS_V2_VOTE_CONTEXT,
    };
    use postfiat_types::{
        ConsensusV2Phase, ConsensusV2Proposal, ConsensusV2Round, ConsensusV2Signature,
        ConsensusV2Vote, CONSENSUS_V2_PROPOSAL_SCHEMA, CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA,
        CONSENSUS_V2_VOTE_SCHEMA,
    };
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use crate::{
        init, init_consensus_v2, write_consensus_v2_topology, InitConsensusV2Options, InitOptions,
        TopologyConsensusV2Options, ValidatorKeyFile, VALIDATOR_KEYS_FILE,
    };

    fn unique_data_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "postfiat-consensus-v2-safety-store-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ))
    }

    #[test]
    fn consensus_v2_genesis_and_topology_share_exact_activation_domain() {
        let data_dir = unique_data_dir();
        let topology_file = data_dir.with_extension("topology.json");
        let status = init_consensus_v2(InitConsensusV2Options {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-consensus-v2-activation-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
            activation_height: 7,
            storage_activation_height: Some(1),
        })
        .expect("init consensus v2 activation chain");
        let genesis = NodeStore::new(&data_dir)
            .read_genesis()
            .expect("read v2 genesis");
        assert_eq!(genesis.consensus_v2_activation_height, Some(7));
        assert_eq!(genesis.ordered_history_v2_activation_height, Some(1));
        let topology = write_consensus_v2_topology(TopologyConsensusV2Options {
            chain_id: genesis.chain_id.clone(),
            validators: 4,
            base_port: postfiat_network::DEFAULT_BASE_PORT,
            rpc_base_port: None,
            hosts: None,
            output_file: topology_file.clone(),
            activation_height: 7,
            storage_activation_height: Some(1),
        })
        .expect("write consensus v2 topology");
        assert_eq!(topology.chain_id, status.chain_id);
        assert_eq!(topology.genesis_hash, status.genesis_hash);
        assert_eq!(topology.protocol_version, status.protocol_version);

        std::fs::remove_dir_all(data_dir).expect("cleanup consensus v2 activation chain");
        std::fs::remove_file(topology_file).expect("cleanup consensus v2 topology");
    }

    #[test]
    fn prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote() {
        let data_dir = unique_data_dir();
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-consensus-v2-store-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("init consensus v2 store");
        let (domain, validators) = live_consensus_v2_context(&data_dir).expect("live context");
        let round = ConsensusV2Round { height: 1, view: 0 };
        let block = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "22".repeat(48),
            "33".repeat(48),
        )
        .expect("block reference");
        let proposer = leader_for_view(&validators.validator_ids(), 1, 0).expect("leader");
        let key_file: ValidatorKeyFile = serde_json::from_slice(
            &std::fs::read(data_dir.join(VALIDATOR_KEYS_FILE)).expect("read validator keys"),
        )
        .expect("parse validator keys");
        let key = key_file
            .validators
            .iter()
            .find(|record| record.node_id == proposer)
            .expect("proposer key");
        let mut proposal = ConsensusV2Proposal {
            schema: CONSENSUS_V2_PROPOSAL_SCHEMA.to_string(),
            domain: domain.clone(),
            round,
            block,
            valid_qc: None,
            timeout_certificate_id: None,
            proposer: proposer.clone(),
            signature: ConsensusV2Signature {
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                signer: proposer,
                public_key_hex: key.public_key_hex.clone(),
                signature_hex: "00".to_string(),
            }
            .into(),
        };
        let signing_bytes =
            consensus_v2_proposal_signing_bytes(&proposal).expect("proposal signing bytes");
        proposal.signature.legacy_mut().unwrap().signature_hex = bytes_to_hex(
            &ml_dsa_65_sign_with_context(
                &hex_to_bytes(&key.private_key_hex).expect("private key"),
                &signing_bytes,
                CONSENSUS_V2_PROPOSAL_CONTEXT,
            )
            .expect("proposal signature"),
        );

        let (callback_started_tx, callback_started_rx) = mpsc::channel();
        let (contender_attempting_tx, contender_attempting_rx) = mpsc::channel();
        let (contender_entered_tx, contender_entered_rx) = mpsc::channel();
        let contender_data_dir = data_dir.clone();
        let contender = thread::spawn(move || {
            callback_started_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("signing callback starts");
            contender_attempting_tx
                .send(())
                .expect("announce competing authorization");
            with_safety_guard(&contender_data_dir, 1, || {
                contender_entered_tx
                    .send(())
                    .expect("announce acquired safety guard");
                Ok(())
            })
        });
        let persisted = persist_consensus_v2_prepare_authorization_with(
            &data_dir,
            &proposal,
            None,
            &ConsensusV2QcGraph::default(),
            |_, _, next| {
                callback_started_tx
                    .send(())
                    .expect("announce signing callback");
                contender_attempting_rx
                    .recv_timeout(Duration::from_secs(1))
                    .expect("competing authorization attempts safety guard");
                assert_eq!(
                    contender_entered_rx.recv_timeout(Duration::from_millis(100)),
                    Err(mpsc::RecvTimeoutError::Timeout),
                    "another authorization entered while signature construction held the guard"
                );
                Ok(next.clone())
            },
        )
        .expect("persist prepare authorization");
        contender
            .join()
            .expect("competing authorization thread")
            .expect("competing authorization acquires released guard");
        contender_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("competing authorization enters after signature construction");
        assert_eq!(persisted.highest_prepare_round, Some(round));
        let restarted =
            read_consensus_v2_safety_state(&data_dir, &domain, 1).expect("restart read");
        assert_eq!(restarted, persisted);
        let duplicate = persist_consensus_v2_prepare_authorization(
            &data_dir,
            &proposal,
            None,
            &ConsensusV2QcGraph::default(),
        )
        .expect_err("duplicate vote after restart must fail closed");
        assert!(duplicate.to_string().contains("round monotonicity"));

        let prepare_votes = validators
            .validators
            .iter()
            .take(validators.quorum)
            .map(|validator| {
                let record = key_file
                    .validators
                    .iter()
                    .find(|record| record.node_id == validator.validator_id)
                    .expect("prepare voter key");
                let mut vote = ConsensusV2Vote {
                    schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                    domain: domain.clone(),
                    round,
                    phase: ConsensusV2Phase::Prepare,
                    block: Some(proposal.block.clone()),
                    validator: validator.validator_id.clone(),
                    signature: ConsensusV2Signature {
                        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                        signer: validator.validator_id.clone(),
                        public_key_hex: validator.public_key_hex.clone(),
                        signature_hex: "00".to_string(),
                    },
                };
                let signing_bytes =
                    consensus_v2_vote_signing_bytes(&vote).expect("vote signing bytes");
                vote.signature.signature_hex = bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &hex_to_bytes(&record.private_key_hex).expect("voter private key"),
                        &signing_bytes,
                        CONSENSUS_V2_VOTE_CONTEXT,
                    )
                    .expect("prepare vote signature"),
                );
                vote
            })
            .collect::<Vec<_>>();
        let prepare_qc = certify_consensus_v2_votes(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Prepare,
            Some(proposal.block.clone()),
            prepare_votes,
        )
        .expect("prepare QC");
        let mut tampered_qc = prepare_qc.clone();
        tampered_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            .replace_range(0..2, "00");
        if tampered_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            == prepare_qc.votes.legacy().unwrap()[0]
                .signature
                .signature_hex
        {
            tampered_qc.votes.legacy_mut().unwrap()[0]
                .signature
                .signature_hex
                .replace_range(0..2, "ff");
        }
        let tampered_error = persist_consensus_v2_qc(&data_dir, &tampered_qc)
            .expect_err("direct QC persistence must reject a tampered signature");
        assert!(tampered_error.to_string().contains("consensus v2 QC"));
        let persisted_qc =
            persist_consensus_v2_qc(&data_dir, &prepare_qc).expect("persist verified prepare QC");
        let view_zero_graph =
            read_consensus_v2_qc_graph_for_view(&data_dir, &domain, &validators, 0)
                .expect("view-zero dependency-free graph");
        assert!(view_zero_graph
            .resolve_verified(&domain, &validators, &persisted_qc)
            .is_err());
        let nonzero_graph = read_consensus_v2_qc_graph_for_view(&data_dir, &domain, &validators, 1)
            .expect("nonzero view verified graph");
        nonzero_graph
            .resolve_verified(&domain, &validators, &persisted_qc)
            .expect("nonzero view resolves persisted dependency");
        let reloaded_graph = read_consensus_v2_qc_graph(&data_dir, &domain, &validators)
            .expect("reload verified QC graph");
        reloaded_graph
            .resolve_verified(&domain, &validators, &persisted_qc)
            .expect("resolve persisted prepare QC after restart");
        let locked = persist_consensus_v2_precommit_authorization(&data_dir, &prepare_qc)
            .expect("persist precommit authorization");
        assert_eq!(
            locked.locked_qc.as_ref().map(|qc| qc.block.clone()),
            Some(proposal.block.clone())
        );
        let restarted_locked =
            read_consensus_v2_safety_state(&data_dir, &domain, 1).expect("restart locked state");
        assert_eq!(restarted_locked, locked);
        let duplicate_precommit =
            persist_consensus_v2_precommit_authorization(&data_dir, &prepare_qc)
                .expect_err("duplicate precommit after restart must fail closed");
        assert!(duplicate_precommit
            .to_string()
            .contains("newer non-nil prepare QC"));
        let timeout_state =
            persist_consensus_v2_timeout_authorization(&data_dir, round, Some(&persisted_qc))
                .expect("persist timeout authorization");
        assert_eq!(timeout_state.highest_timeout_round, Some(round));
        assert!(timeout_state.last_signed_timeout_digest.is_some());
        let duplicate_timeout =
            persist_consensus_v2_timeout_authorization(&data_dir, round, Some(&persisted_qc))
                .expect_err("duplicate timeout after restart must fail closed");
        assert!(duplicate_timeout
            .to_string()
            .contains("timeout vote would violate durable round monotonicity"));

        std::fs::remove_dir_all(data_dir).expect("cleanup consensus v2 store");
    }

    fn carried_qc_test_chain() -> (
        PathBuf,
        ConsensusV2Domain,
        ConsensusV2ValidatorSet,
        ValidatorKeyFile,
    ) {
        let data_dir = unique_data_dir();
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-consensus-v2-store-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 4,
        })
        .expect("init consensus v2 store");
        let (domain, validators) = live_consensus_v2_context(&data_dir).expect("live context");
        let keys = serde_json::from_slice(
            &std::fs::read(data_dir.join(VALIDATOR_KEYS_FILE)).expect("read validator keys"),
        )
        .expect("parse validator keys");
        (data_dir, domain, validators, keys)
    }

    fn test_signature(
        keys: &ValidatorKeyFile,
        validator: &ConsensusV2Validator,
        message: &[u8],
        context: &[u8],
    ) -> ConsensusV2Signature {
        let record = keys
            .validators
            .iter()
            .find(|record| record.node_id == validator.validator_id)
            .expect("validator key");
        ConsensusV2Signature {
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            signer: validator.validator_id.clone(),
            public_key_hex: validator.public_key_hex.clone(),
            signature_hex: bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &hex_to_bytes(&record.private_key_hex).expect("private key"),
                    message,
                    context,
                )
                .expect("signature"),
            ),
        }
    }

    /// A QC on a test block at `height`, signed by a quorum.
    fn test_qc(
        domain: &ConsensusV2Domain,
        validators: &ConsensusV2ValidatorSet,
        keys: &ValidatorKeyFile,
        round: ConsensusV2Round,
        phase: ConsensusV2Phase,
    ) -> ConsensusV2QuorumCertificate {
        let block = consensus_v2_block_ref(
            domain,
            round.height,
            "11".repeat(48),
            "22".repeat(48),
            "33".repeat(48),
        )
        .expect("block reference");
        let votes = validators
            .validators
            .iter()
            .take(validators.quorum)
            .map(|validator| {
                let mut vote = ConsensusV2Vote {
                    schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                    domain: domain.clone(),
                    round,
                    phase,
                    block: Some(block.clone()),
                    validator: validator.validator_id.clone(),
                    signature: test_signature(keys, validator, b"", CONSENSUS_V2_VOTE_CONTEXT),
                };
                let message = consensus_v2_vote_signing_bytes(&vote).expect("vote signing bytes");
                vote.signature =
                    test_signature(keys, validator, &message, CONSENSUS_V2_VOTE_CONTEXT);
                vote
            })
            .collect();
        certify_consensus_v2_votes(domain, validators, round, phase, Some(block), votes)
            .expect("QC")
    }

    #[test]
    fn add_carried_consensus_v2_qcs_ignores_an_unnamed_precommit_other_height_or_later_view_qc() {
        let (data_dir, domain, validators, keys) = carried_qc_test_chain();
        let qc = |height, view, phase| {
            test_qc(
                &domain,
                &validators,
                &keys,
                ConsensusV2Round { height, view },
                phase,
            )
        };
        let round = ConsensusV2Round { height: 1, view: 2 };
        let named = qc(1, 1, ConsensusV2Phase::Prepare);
        let ignored = [
            (
                qc(1, 0, ConsensusV2Phase::Prepare),
                "a valid QC that is not named",
            ),
            (qc(1, 1, ConsensusV2Phase::Precommit), "a precommit QC"),
            (
                qc(2, 1, ConsensusV2Phase::Prepare),
                "a QC of another height",
            ),
            (qc(1, 3, ConsensusV2Phase::Prepare), "a QC of a later view"),
        ];
        // Every QC but the unnamed one is named, so only its own defect rejects it.
        let references = std::iter::once(&named)
            .chain(ignored.iter().skip(1).map(|(qc, _)| qc))
            .map(|qc| consensus_v2_qc_ref(qc).expect("QC reference"))
            .collect::<Vec<_>>();
        let references = references.iter().collect::<Vec<_>>();
        for (carried, case) in &ignored {
            let mut graph = ConsensusV2QcGraph::default();
            let added = add_carried_consensus_v2_qcs(
                &mut graph,
                &domain,
                &validators,
                round,
                &references,
                std::slice::from_ref(carried),
                "test",
            );
            assert!(added.is_empty(), "{case}");
            let reference = consensus_v2_qc_ref(carried).expect("QC reference");
            assert!(
                graph
                    .resolve_verified(&domain, &validators, &reference)
                    .is_err(),
                "{case}"
            );
        }
        let mut graph = ConsensusV2QcGraph::default();
        let added = add_carried_consensus_v2_qcs(
            &mut graph,
            &domain,
            &validators,
            round,
            &references,
            std::slice::from_ref(&named),
            "test",
        );
        assert_eq!(added, vec![named]);
        assert!(graph
            .resolve_verified(&domain, &validators, references[0])
            .is_ok());
        std::fs::remove_dir_all(data_dir).expect("cleanup carried QC chain");
    }

    #[test]
    fn a_timeout_certificate_carries_each_distinct_qc_its_votes_name() {
        check_timeout_ancestry(None);
    }

    #[test]
    fn compact_timeout_relay_only_needs_the_elected_qc() {
        check_timeout_ancestry(Some(1));
    }

    fn check_timeout_ancestry(compact_height: Option<u64>) {
        let (data_dir, domain, mut validators, keys) = carried_qc_test_chain();
        validators.compact_vote_activation_height = compact_height;
        let first = test_qc(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 1, view: 0 },
            ConsensusV2Phase::Prepare,
        );
        let second = test_qc(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 1, view: 1 },
            ConsensusV2Phase::Prepare,
        );
        let mut graph = ConsensusV2QcGraph::default();
        graph
            .insert_verified(&domain, &validators, first.clone())
            .expect("first QC");
        graph
            .insert_verified(&domain, &validators, second.clone())
            .expect("second QC");
        let round = ConsensusV2Round { height: 1, view: 2 };
        let votes = validators
            .validators
            .iter()
            .zip([&first, &second, &first, &second])
            .map(|(validator, qc)| {
                let mut vote = ConsensusV2TimeoutVote {
                    schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
                    domain: domain.clone(),
                    round,
                    phase: ConsensusV2Phase::Precommit,
                    high_qc: Some(consensus_v2_qc_ref(qc).expect("QC reference")),
                    validator: validator.validator_id.clone(),
                    signature: test_signature(
                        &keys,
                        validator,
                        b"",
                        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                    ),
                };
                let message =
                    consensus_v2_timeout_vote_signing_bytes(&vote).expect("timeout signing bytes");
                vote.signature = test_signature(
                    &keys,
                    validator,
                    &message,
                    CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                );
                vote
            })
            .collect();
        let certificate = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Precommit,
            votes,
            &graph,
            None,
        )
        .expect("timeout certificate");
        let carried =
            consensus_v2_timeout_certificate_high_qcs(&graph, &domain, &validators, &certificate)
                .expect("carried QCs");
        if compact_height.is_some() {
            assert_eq!(carried, vec![second.clone()]);
            assert!(!certificate.permits_ancestry(&[]));
            assert!(!certificate.permits_ancestry(std::slice::from_ref(&first)));
            assert!(!certificate.permits_ancestry(&[first, second]));
        } else {
            assert_eq!(carried, vec![first, second]);
        }
        assert!(certificate.permits_ancestry(&carried));
        let mut receiver = ConsensusV2QcGraph::default();
        for qc in carried {
            receiver.insert_verified(&domain, &validators, qc).unwrap();
        }
        postfiat_ordering_fast::verify_consensus_v2_timeout_certificate(
            &domain,
            &validators,
            &certificate,
            &receiver,
            None,
        )
        .expect("a fresh receiver can verify with the carried ancestry alone");
        std::fs::remove_dir_all(data_dir).expect("cleanup carried QC chain");
    }

    #[test]
    fn targeted_qc_graph_loader_ignores_thousands_of_unrelated_history_files() {
        let (data_dir, domain, validators, keys) = carried_qc_test_chain();
        let target_qc = test_qc(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round {
                height: 3000,
                view: 0,
            },
            ConsensusV2Phase::Prepare,
        );
        let target_ref = persist_consensus_v2_qc(&data_dir, &target_qc).expect("persist target QC");

        // Populate 3,000 unrelated historical QC files (including invalid JSON
        // so any full-directory scan would fail immediately).
        let qc_dir = data_dir.join(CONSENSUS_V2_QC_DIR);
        for index in 1..=3000u64 {
            let fake_id = format!("{index:096x}");
            std::fs::write(
                consensus_v2_qc_path(&data_dir, &domain, &fake_id),
                b"{\"unrelated\":",
            )
            .expect("write unrelated historical QC");
        }
        assert!(qc_dir.exists());

        // Dead-proposer skip (no high QC) loads zero files.
        let empty = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::empty(),
        )
        .expect("empty refs must succeed without scanning directory");
        assert!(empty
            .resolve_verified(&domain, &validators, &target_ref)
            .is_err());

        // Locked view change loads and verifies only the referenced QC.
        let started = std::time::Instant::now();
        let targeted = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&target_ref),
        )
        .expect("targeted load must ignore unrelated historical files");
        let elapsed = started.elapsed();
        assert_eq!(
            targeted
                .resolve_verified(&domain, &validators, &target_ref)
                .expect("resolve referenced QC"),
            &target_qc
        );
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "targeted single-QC load took unexpectedly long: {elapsed:?}"
        );

        // Timeout authorization using the referenced QC also ignores unrelated history.
        let state = persist_consensus_v2_timeout_authorization(
            &data_dir,
            ConsensusV2Round {
                height: 3000,
                view: 0,
            },
            Some(&target_ref),
        )
        .expect("timeout authorization with targeted QC graph");
        assert_eq!(
            state.highest_timeout_round,
            Some(ConsensusV2Round {
                height: 3000,
                view: 0,
            })
        );

        std::fs::remove_dir_all(data_dir).expect("cleanup targeted QC test");
    }

    #[test]
    fn targeted_qc_graph_loader_fails_closed_on_tampered_swapped_corrupt_and_invalid_qcs() {
        let (data_dir, domain, validators, keys) = carried_qc_test_chain();
        let qc_one = test_qc(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 1, view: 0 },
            ConsensusV2Phase::Prepare,
        );
        let qc_two = test_qc(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 2, view: 0 },
            ConsensusV2Phase::Prepare,
        );
        let ref_one = persist_consensus_v2_qc(&data_dir, &qc_one).expect("persist qc_one");
        let expected_path = consensus_v2_qc_path(&data_dir, &domain, &ref_one.certificate_id);
        let legacy_path = legacy_consensus_v2_qc_path(&data_dir, &ref_one.certificate_id);
        let original_bytes = std::fs::read(&expected_path).expect("read persisted qc_one");

        // 1. Path traversal / non-hex certificate ID fails closed before touching disk.
        let mut bad_ref = ref_one.clone();
        bad_ref.certificate_id = "../../etc/passwd".to_string();
        let invalid_id_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&bad_ref),
        )
        .expect_err("path traversal certificate ID must fail closed");
        assert_eq!(invalid_id_err.kind(), io::ErrorKind::InvalidData);
        let stored_invalid_err = read_stored_consensus_v2_qc(&data_dir, &domain, &bad_ref)
            .expect_err("read_stored_consensus_v2_qc must reject invalid certificate ID");
        assert_eq!(stored_invalid_err.kind(), io::ErrorKind::InvalidData);

        // 2. Excess distinct references exceed bound before disk I/O.
        let excess_refs = (0..validators.validators.len() + 3)
            .map(|index| {
                let mut reference = ref_one.clone();
                reference.certificate_id = format!("{index:096x}");
                reference
            })
            .collect::<Vec<_>>();
        let bound_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            excess_refs.iter(),
        )
        .expect_err("excess distinct QC references must fail closed");
        assert!(
            bound_err.to_string().contains("exceeds bound"),
            "{bound_err}"
        );

        // 3. 1-byte signature tamper fails closed even if an intact legacy copy exists.
        std::fs::write(&legacy_path, &original_bytes).expect("write intact legacy copy");
        let mut tampered_qc = qc_one.clone();
        tampered_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            .replace_range(0..2, "00");
        if tampered_qc.votes.legacy_mut().unwrap()[0]
            .signature
            .signature_hex
            == qc_one.votes.legacy().unwrap()[0].signature.signature_hex
        {
            tampered_qc.votes.legacy_mut().unwrap()[0]
                .signature
                .signature_hex
                .replace_range(0..2, "ff");
        }
        std::fs::write(
            &expected_path,
            serde_json::to_vec_pretty(&tampered_qc).expect("serialize tampered qc"),
        )
        .expect("overwrite with tampered signature");
        let sig_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&ref_one),
        )
        .expect_err("tampered expected QC must fail closed without falling back to legacy");
        assert!(
            sig_err.to_string().contains("consensus v2 persisted QC"),
            "{sig_err}"
        );
        let timeout_err = persist_consensus_v2_timeout_authorization(
            &data_dir,
            ConsensusV2Round { height: 1, view: 0 },
            Some(&ref_one),
        )
        .expect_err("timeout authorization must fail closed on tampered stored QC");
        assert!(
            timeout_err
                .to_string()
                .contains("consensus v2 persisted QC"),
            "{timeout_err}"
        );

        // 4. Swapped QC file (valid QC for another ID placed at expected_path) fails closed.
        std::fs::write(
            &expected_path,
            serde_json::to_vec_pretty(&qc_two).expect("serialize qc_two"),
        )
        .expect("write swapped QC");
        let swap_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&ref_one),
        )
        .expect_err("swapped QC file must fail closed");
        assert!(
            swap_err
                .to_string()
                .contains("does not match certificate ID"),
            "{swap_err}"
        );
        let stored_swap_err = read_stored_consensus_v2_qc(&data_dir, &domain, &ref_one)
            .expect_err("read_stored_consensus_v2_qc must fail closed on swapped file");
        assert_eq!(stored_swap_err.kind(), io::ErrorKind::InvalidData);

        // 5. Corrupt JSON fails closed.
        std::fs::write(&expected_path, b"{").expect("write corrupt json");
        let parse_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&ref_one),
        )
        .expect_err("corrupt referenced QC must fail closed");
        assert!(
            parse_err.to_string().contains("parse failed"),
            "{parse_err}"
        );

        // 6. When expected_path is absent, intact legacy_path resolves and tampered legacy_path fails closed.
        std::fs::remove_file(&expected_path).expect("remove expected_path");
        let legacy_graph = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&ref_one),
        )
        .expect("intact legacy QC should resolve when expected path is absent");
        assert_eq!(
            legacy_graph
                .resolve_verified(&domain, &validators, &ref_one)
                .expect("resolve legacy QC"),
            &qc_one
        );
        std::fs::write(
            &legacy_path,
            serde_json::to_vec_pretty(&tampered_qc).expect("serialize tampered legacy qc"),
        )
        .expect("tamper legacy qc");
        let legacy_tamper_err = read_consensus_v2_qc_graph_for_refs(
            &data_dir,
            &domain,
            &validators,
            std::iter::once(&ref_one),
        )
        .expect_err("tampered legacy QC must fail closed");
        assert!(
            legacy_tamper_err
                .to_string()
                .contains("consensus v2 persisted QC"),
            "{legacy_tamper_err}"
        );

        std::fs::remove_dir_all(data_dir).expect("cleanup tamper test");
    }

    #[test]
    fn timeout_then_same_view_precommit_refusal_preserves_persisted_state() {
        let (data_dir, domain, validators, keys) = carried_qc_test_chain();
        let round = ConsensusV2Round { height: 1, view: 0 };
        let prepare_qc = test_qc(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Prepare,
        );
        persist_consensus_v2_qc(&data_dir, &prepare_qc).expect("persist valid prepare QC");

        // Persist a timeout at round (1, 0) with no high_qc, then reload from disk.
        let timed_out = persist_consensus_v2_timeout_authorization(&data_dir, round, None)
            .expect("persist timeout authorization");
        let reloaded_before = read_consensus_v2_safety_state(&data_dir, &domain, 1)
            .expect("reload safety state after timeout");
        assert_eq!(reloaded_before, timed_out);
        assert_eq!(reloaded_before.highest_timeout_round, Some(round));
        assert!(reloaded_before.highest_precommit_round.is_none());
        assert!(reloaded_before.locked_qc.is_none());

        // Attempting a same-view precommit with a valid prepare QC must fail closed
        // and leave persisted lock and signing marks completely unchanged.
        let err = persist_consensus_v2_precommit_authorization(&data_dir, &prepare_qc)
            .expect_err("same-view precommit after persisted timeout must be rejected");
        assert!(
            err.to_string().contains("durable cross-phase round"),
            "{err}"
        );
        let reloaded_after = read_consensus_v2_safety_state(&data_dir, &domain, 1)
            .expect("reload safety state after rejected precommit");
        assert_eq!(reloaded_after, reloaded_before);
        assert!(reloaded_after.locked_qc.is_none());
        assert!(reloaded_after.highest_precommit_round.is_none());

        std::fs::remove_dir_all(data_dir).expect("cleanup timeout-precommit store test");
    }
}
