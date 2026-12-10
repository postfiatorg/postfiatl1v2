#![cfg(all(unix, feature = "new-devnet-accounts"))]

mod registrations {
    include!("../../types/test_support/validator_registrations.rs");
}

use postfiat_crypto_provider::{bytes_to_hex, hex_to_bytes, signature};
use postfiat_execution::genesis_hash;
use postfiat_mempool_dag::{build_heartbeat_batch, MempoolBatchDomain};
use postfiat_node::{
    assemble_consensus_v2_commit, block_proposer, certify_and_persist_consensus_v2_votes,
    consensus_v2_context_for_height, create_consensus_v2_precommit_vote,
    create_consensus_v2_prepare_vote, create_consensus_v2_proposal_for_block,
    init_chain_from_genesis_file, propose_batch, read_consensus_v2_safety_state,
    read_stored_consensus_v2_qc, try_verify_profile_precommit_target_from_prepare_lock,
    validate_profile_vote_target, verified_consensus_v2_commit_cache_hits,
    verify_consensus_v2_commit_for_block, write_consensus_v2_block_certificate_file,
    BatchProposalOptions, BlockProposerOptions, GenesisFaucetKeyTarget, InitFromGenesisFileOptions,
    ValidatorKeyFile, ValidatorKeyRecord, VerifiedBlockCertificateFile, VALIDATOR_KEYS_FILE,
};
use postfiat_ordering_fast::consensus_v2_qc_ref;
use postfiat_types::{root_accounts, ConsensusV2Phase, Genesis};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

struct ProfileFleet {
    _root: tempfile::TempDir,
    dir: PathBuf,
    genesis: Genesis,
    validator_dirs: Vec<PathBuf>,
    key_files: Vec<PathBuf>,
}

impl ProfileFleet {
    fn new(chain_id: &str, count: usize) -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().to_path_buf();
        let mut genesis = Genesis::new_with_validator_count(chain_id, count as u32);
        genesis.root_account_hash = Some(root_accounts::ChainHash::Sha3_384);
        genesis.ledger_engine_activation_height = Some(1);
        genesis.ledger_engine_row_version = Some(1);
        genesis.ordered_history_v2_activation_height = Some(1);
        genesis.replicated_state_v2_activation_height = Some(0);
        genesis.heartbeat_block_activation_height = Some(1);
        let (_, members) = registrations::register(&mut genesis).expect("register profile");
        let genesis_file = dir.join("genesis.json");
        fs::write(&genesis_file, serde_json::to_vec(&genesis).unwrap()).unwrap();
        let faucet = dir.join("faucet-public.json");
        let public = signature::keygen(root_accounts::ROOT).unwrap().public_key;
        fs::write(
            &faucet,
            serde_json::json!({"public_key_hex": bytes_to_hex(&public)}).to_string(),
        )
        .unwrap();

        let mut validator_dirs = Vec::with_capacity(count);
        let mut key_files = Vec::with_capacity(count);
        for (i, (active, _, _)) in members.into_iter().enumerate() {
            let id = format!("validator-{i}");
            let data = dir.join(&id);
            init_chain_from_genesis_file(
                InitFromGenesisFileOptions {
                    data_dir: data.clone(),
                    node_id: id.clone(),
                    genesis_file: genesis_file.clone(),
                },
                GenesisFaucetKeyTarget::PublicAccountFile(faucet.clone()),
            )
            .expect("init profile validator");
            let key_path = data.join(VALIDATOR_KEYS_FILE);
            let writer = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&key_path)
                .unwrap();
            serde_json::to_writer(
                writer,
                &ValidatorKeyFile {
                    validators: vec![ValidatorKeyRecord {
                        node_id: id,
                        algorithm_id: active.scheme.algorithm_id().into(),
                        public_key_hex: bytes_to_hex(&active.public_key),
                        private_key_hex: bytes_to_hex(&active.private_key),
                    }],
                },
            )
            .unwrap();
            validator_dirs.push(data);
            key_files.push(key_path);
        }
        Self {
            _root: root,
            dir,
            genesis,
            validator_dirs,
            key_files,
        }
    }

    fn heartbeat_batch(&self, height: u64, name: &str) -> PathBuf {
        let domain = MempoolBatchDomain {
            chain_id: self.genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&self.genesis),
            protocol_version: self.genesis.protocol_version,
            root_accounts: true,
            account_verification_units: self.genesis.account_verification_units,
            fastpay_compact_filings: false,
        };
        let batch = build_heartbeat_batch(&domain, height)
            .expect("heartbeat batch")
            .batch;
        let path = self.dir.join(name);
        fs::write(&path, serde_json::to_vec(&batch).unwrap()).unwrap();
        path
    }

    fn proposer_index(&self, height: u64, view: u64) -> usize {
        let proposer = block_proposer(BlockProposerOptions {
            data_dir: self.validator_dirs[0].clone(),
            block_height: height,
            view,
        })
        .expect("block proposer")
        .proposer;
        proposer
            .strip_prefix("validator-")
            .unwrap()
            .parse::<usize>()
            .unwrap()
    }
}

fn flip_first_hex_nibble(hex: &mut String) {
    let replacement = if hex.starts_with('0') { "1" } else { "0" };
    hex.replace_range(0..1, replacement);
}

#[test]
fn profile_precommit_fast_path_hits_after_prepare_and_falls_back_when_prepare_missed() {
    let fleet = ProfileFleet::new("wave4b-profile-precommit-fastpath", 4);
    let batch_file = fleet.heartbeat_batch(1, "h1-heartbeat.batch.json");
    let proposer_idx = fleet.proposer_index(1, 0);
    let proposer_id = format!("validator-{proposer_idx}");
    let proposal_file = fleet.dir.join("h1.proposal.json");
    let block_proposal = propose_batch(BatchProposalOptions {
        data_dir: fleet.validator_dirs[proposer_idx].clone(),
        verify_block_log: false,
        batch_kind: Some("transparent".into()),
        batch_file: batch_file.clone(),
        proposal_file: proposal_file.clone(),
        view: Some(0),
        timeout_certificate_file: None,
        key_file: Some(fleet.key_files[proposer_idx].clone()),
        validator_id: Some(proposer_id.clone()),
    })
    .expect("propose heartbeat");
    let v2_proposal = create_consensus_v2_proposal_for_block(
        &fleet.validator_dirs[proposer_idx],
        &block_proposal,
        None,
        &fleet.key_files[proposer_idx],
    )
    .expect("v2 proposal");

    // Validators 0, 1, 2 prepare (quorum = 3); validator 3 intentionally misses Prepare.
    let prepared_indices: Vec<usize> = (0..4)
        .filter(|&idx| idx == proposer_idx || idx != (proposer_idx + 3) % 4)
        .collect();
    let missed_idx = (proposer_idx + 3) % 4;
    let missed_id = format!("validator-{missed_idx}");

    let mut prepare_votes = Vec::new();
    for &idx in &prepared_indices {
        let id = format!("validator-{idx}");
        validate_profile_vote_target(
            &fleet.validator_dirs[idx],
            &id,
            &batch_file,
            &proposal_file,
            None,
            1,
        )
        .expect("prepare validate_profile_vote_target");
        let vote = create_consensus_v2_prepare_vote(
            &fleet.validator_dirs[idx],
            &v2_proposal,
            None,
            &fleet.key_files[idx],
            &id,
        )
        .expect("prepare vote");
        prepare_votes.push(vote);
    }

    let prepare_qc = certify_and_persist_consensus_v2_votes(
        &fleet.validator_dirs[proposer_idx],
        v2_proposal.round,
        ConsensusV2Phase::Prepare,
        Some(v2_proposal.block.clone()),
        prepare_votes,
    )
    .expect("prepare QC");

    // 1. A validator that already prepared hits the Precommit fast path without batch re-execution!
    let prepared_peer_idx = *prepared_indices
        .iter()
        .find(|&&idx| idx != proposer_idx)
        .unwrap();
    let prepared_peer_id = format!("validator-{prepared_peer_idx}");
    let fast_hit = try_verify_profile_precommit_target_from_prepare_lock(
        &fleet.validator_dirs[prepared_peer_idx],
        &prepared_peer_id,
        "transparent",
        &block_proposal,
        &v2_proposal,
        &prepare_qc,
        None,
        1,
        0,
    )
    .expect("fast path check")
    .expect("prepared validator must hit profile precommit fast path");
    assert_eq!(
        fast_hit.proposal_rebuild_compare_ms, 0.0,
        "fast path must skip full batch re-execution"
    );

    // 2. If the proposal differs (even slightly, e.g. tampered state_root), fast path MUST miss
    //    and return Ok(None) so caller falls back to full validation (and rejects).
    let mut wrong_proposal = block_proposal.clone();
    flip_first_hex_nibble(&mut wrong_proposal.state_root);
    let fast_miss_mismatch = try_verify_profile_precommit_target_from_prepare_lock(
        &fleet.validator_dirs[prepared_peer_idx],
        &prepared_peer_id,
        "transparent",
        &wrong_proposal,
        &v2_proposal,
        &prepare_qc,
        None,
        1,
        0,
    )
    .expect("mismatch check returns Ok(None)");
    assert!(
        fast_miss_mismatch.is_none(),
        "fast path must return None when proposal hash differs from local prepare lock"
    );

    // 3. A validator that MISSED Prepare returns Ok(None) from fast path, then succeeds via
    //    validate_profile_vote_target fallback (liveness preserved!).
    let fast_miss_unprepared = try_verify_profile_precommit_target_from_prepare_lock(
        &fleet.validator_dirs[missed_idx],
        &missed_id,
        "transparent",
        &block_proposal,
        &v2_proposal,
        &prepare_qc,
        None,
        1,
        0,
    )
    .expect("unprepared fast path check");
    assert!(
        fast_miss_unprepared.is_none(),
        "validator without local prepare lock must fall back to full validation"
    );
    validate_profile_vote_target(
        &fleet.validator_dirs[missed_idx],
        &missed_id,
        &batch_file,
        &proposal_file,
        None,
        1,
    )
    .expect("fallback full validation succeeds for validator that missed prepare");

    // 4. Remote validator precommit vote persists prepare_qc on disk atomically BEFORE safety state!
    let (domain, _) = consensus_v2_context_for_height(&fleet.validator_dirs[prepared_peer_idx], 1)
        .expect("v2 context");
    let qc_ref = consensus_v2_qc_ref(&prepare_qc).expect("qc ref");
    assert!(
        read_stored_consensus_v2_qc(&fleet.validator_dirs[prepared_peer_idx], &domain, &qc_ref)
            .expect("read before precommit")
            .is_none(),
        "remote peer did not have prepare_qc persisted yet"
    );

    let mut precommit_votes = Vec::new();
    for idx in 0..4 {
        let id = format!("validator-{idx}");
        let vote = create_consensus_v2_precommit_vote(
            &fleet.validator_dirs[idx],
            &prepare_qc,
            &fleet.key_files[idx],
            &id,
        )
        .expect("precommit vote");
        precommit_votes.push(vote);
    }

    assert_eq!(
        read_stored_consensus_v2_qc(&fleet.validator_dirs[prepared_peer_idx], &domain, &qc_ref)
            .expect("read after precommit"),
        Some(prepare_qc.clone()),
        "create_consensus_v2_precommit_vote must persist prepare_qc on remote validator"
    );
    let safety =
        read_consensus_v2_safety_state(&fleet.validator_dirs[prepared_peer_idx], &domain, 1)
            .expect("safety state");
    assert_eq!(safety.highest_precommit_round, Some(v2_proposal.round));

    // 5. Commit assembly + deduplicated verify_consensus_v2_commit_for_block + tamper rejection.
    let precommit_qc = certify_and_persist_consensus_v2_votes(
        &fleet.validator_dirs[proposer_idx],
        v2_proposal.round,
        ConsensusV2Phase::Precommit,
        Some(v2_proposal.block.clone()),
        precommit_votes,
    )
    .expect("precommit QC");

    let commit = assemble_consensus_v2_commit(
        &fleet.validator_dirs[proposer_idx],
        &block_proposal,
        v2_proposal,
        None,
        prepare_qc,
        precommit_qc,
    )
    .expect("assemble commit");

    // Repeated calls must observably hit the view-0 verified commit cache.
    let hits_before = verified_consensus_v2_commit_cache_hits();
    verify_consensus_v2_commit_for_block(
        &fleet.validator_dirs[proposer_idx],
        &block_proposal,
        &commit,
    )
    .expect("cached verify succeeds");
    let hits_after = verified_consensus_v2_commit_cache_hits();
    assert!(
        hits_after > hits_before,
        "repeated view-0 verify_consensus_v2_commit_for_block must hit the in-process cache ({hits_before} -> {hits_after})"
    );

    // Any 1-byte tamper in commit MUST miss cache and be cryptographically rejected!
    let mut tampered_commit = commit.clone();
    match &mut tampered_commit.precommit_qc.votes {
        postfiat_types::CertificateVotes::Compact { vote_set } => {
            vote_set.votes[0].signature[0] ^= 0x01;
        }
        postfiat_types::CertificateVotes::Legacy { votes } => {
            flip_first_hex_nibble(&mut votes[0].signature.signature_hex);
        }
        postfiat_types::CertificateVotes::Precommit { .. } => unreachable!(),
    }
    assert!(
        verify_consensus_v2_commit_for_block(
            &fleet.validator_dirs[proposer_idx],
            &block_proposal,
            &tampered_commit,
        )
        .is_err(),
        "1-byte tampered precommit signature must miss cache and fail verification"
    );
    assert_eq!(
        verified_consensus_v2_commit_cache_hits(),
        hits_after,
        "tampered commit must not count as a cache hit"
    );

    // Tampered block_proposal MUST still be rejected even when commit itself is in cache!
    assert!(
        verify_consensus_v2_commit_for_block(
            &fleet.validator_dirs[proposer_idx],
            &wrong_proposal,
            &commit,
        )
        .is_err(),
        "mismatched block proposal must always fail even when commit is cached"
    );
    assert_eq!(
        verified_consensus_v2_commit_cache_hits(),
        hits_after,
        "mismatched block proposal must fail before cache hit"
    );

    // 6. VerifiedBlockCertificateFile::from_profile_commit works cleanly with deduplicated commit verify.
    let verified_cert = VerifiedBlockCertificateFile::from_profile_commit(
        &fleet.validator_dirs[proposer_idx],
        &block_proposal,
        commit,
    )
    .expect("from_profile_commit");
    let cert_path = fleet.dir.join("h1.certificate.json");
    write_consensus_v2_block_certificate_file(
        &cert_path,
        verified_cert.as_block_certificate_file(),
    )
    .expect("write certificate");
    assert!(Path::new(&cert_path).is_file());
    // Ensure hex_to_bytes stays referenced if needed; avoid unused import warnings.
    assert!(
        !hex_to_bytes(&verified_cert.as_block_certificate_file().certificate_id)
            .unwrap()
            .is_empty()
    );
}
