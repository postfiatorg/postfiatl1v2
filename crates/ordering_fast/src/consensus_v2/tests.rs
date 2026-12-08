use super::*;
use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, MlDsa65KeyPair,
};
use postfiat_types::ConsensusV2Signature;

mod round_monotonicity;
mod timeout_qc_merge;

fn committee(count: usize) -> (ConsensusV2ValidatorSet, Vec<MlDsa65KeyPair>) {
    let keys = (0..count)
        .map(|index| ml_dsa_65_keygen_from_seed(&[index as u8 + 1; 32]))
        .collect::<Vec<_>>();
    let validators = keys
        .iter()
        .enumerate()
        .map(|(index, key)| ConsensusV2Validator {
            validator_id: format!("validator-{index}"),
            public_key_hex: bytes_to_hex(&key.public_key),
        })
        .collect::<Vec<_>>();
    (
        ConsensusV2ValidatorSet::try_new(validators).expect("validator set"),
        keys,
    )
}

fn domain(validators: &ConsensusV2ValidatorSet) -> ConsensusV2Domain {
    consensus_v2_domain(
        "postfiat-consensus-v2-test",
        "ab".repeat(48),
        2,
        7,
        validators,
    )
}

#[test]
fn r7_legacy_signature_shape_refuses_a_foreign_algorithm_identifier() {
    let (validators, _) = committee(4);
    let mut signature = empty_signature(&validators.validators[0]);
    validate_signature_shape(&signature).unwrap();
    signature.algorithm_id = "ML-DSA-87".into();
    assert_eq!(
        validate_signature_shape(&signature)
            .unwrap_err()
            .to_string(),
        "consensus v2 signature algorithm mismatch"
    );
}

#[test]
fn consensus_v2_proposal_rejects_exhausted_timeout_view_without_overflow() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let timeout_round = ConsensusV2Round {
        height: 9,
        view: u64::MAX,
    };
    let timeout = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        timeout_round,
        ConsensusV2Phase::Precommit,
        signed_timeout_votes(&domain, &validators, &keys, timeout_round, &[]),
        &ConsensusV2QcGraph::default(),
        None,
    )
    .expect("quorum-signed maximal-view timeout certificate");
    let block = consensus_v2_block_ref(
        &domain,
        9,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .expect("block reference");
    let proposal = signed_proposal(
        &domain,
        &validators,
        &keys,
        ConsensusV2Round { height: 9, view: 1 },
        block,
        None,
        Some(timeout.certificate_id.clone()),
    );
    let error = verify_consensus_v2_proposal(
        &domain,
        &validators,
        &proposal,
        Some(&timeout),
        &ConsensusV2QcGraph::default(),
        None,
    )
    .expect_err("an exhausted timeout view has no successor");
    assert!(error.to_string().contains("target mismatch"), "{error}");
}

#[test]
fn consensus_v2_max_view_timeout_property_rejects_all_successor_proposals() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let round = ConsensusV2Round {
        height: 9,
        view: u64::MAX,
    };
    let timeout = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        signed_timeout_votes(&domain, &validators, &keys, round, &[]),
        &ConsensusV2QcGraph::default(),
        None,
    )
    .expect("maximum-view timeout");
    let block = consensus_v2_block_ref(
        &domain,
        9,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .expect("block");
    for view in [0, 1, u64::MAX - 1, u64::MAX] {
        let proposal = signed_proposal(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 9, view },
            block.clone(),
            None,
            Some(timeout.certificate_id.clone()),
        );
        let result = verify_consensus_v2_proposal(
            &domain,
            &validators,
            &proposal,
            Some(&timeout),
            &ConsensusV2QcGraph::default(),
            None,
        );
        assert!(result.is_err(), "view {view} cannot succeed exhausted view");
    }
}

#[test]
fn consensus_v2_commit_must_bind_the_exact_bridge_exit_root() {
    let (validators, _) = committee(6);
    let domain = domain(&validators);
    let parent = "11".repeat(48);
    let payload = "22".repeat(48);
    let state = "33".repeat(48);
    let committed_exit_root = "44".repeat(48);
    let fabricated_exit_root = "55".repeat(48);

    let legacy = consensus_v2_block_ref(&domain, 9, parent.clone(), payload.clone(), state.clone())
        .expect("legacy block ref");
    assert!(
        verify_consensus_v2_bridge_exit_root(&legacy, &committed_exit_root).is_err(),
        "a legacy finality artifact must not prove any withdrawal packet or exit root"
    );

    let bound = consensus_v2_block_ref_with_bridge_exit_root(
        &domain,
        9,
        parent,
        payload,
        state,
        committed_exit_root.clone(),
    )
    .expect("exit-root-bound block ref");
    verify_consensus_v2_bridge_exit_root(&bound, &committed_exit_root)
        .expect("committed exit root must verify");
    assert!(
        verify_consensus_v2_bridge_exit_root(&bound, &fabricated_exit_root).is_err(),
        "a fabricated withdrawal root must not verify under the same finality artifact"
    );
}

#[test]
fn consensus_v2_signatures_bind_the_exact_pftl_uniswap_receipt_root() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let committed_root = "66".repeat(48);
    let fabricated_root = "77".repeat(48);
    let block = consensus_v2_block_ref_with_commitment_roots(
        &domain,
        9,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
        None,
        committed_root,
    )
    .expect("receipt-root-bound block");
    let round = ConsensusV2Round { height: 9, view: 0 };
    let proposal = signed_proposal(
        &domain,
        &validators,
        &keys,
        round,
        block.clone(),
        None,
        None,
    );
    verify_consensus_v2_proposal(
        &domain,
        &validators,
        &proposal,
        None,
        &ConsensusV2QcGraph::default(),
        None,
    )
    .expect("root-bound proposal");

    let mut tampered = proposal;
    tampered.block.pftl_uniswap_receipt_root = Some(fabricated_root);
    assert!(
        verify_consensus_v2_proposal(
            &domain,
            &validators,
            &tampered,
            None,
            &ConsensusV2QcGraph::default(),
            None,
        )
        .is_err(),
        "mutating the finalized receipt root must invalidate the proposal signature"
    );
}

fn empty_signature(validator: &ConsensusV2Validator) -> ConsensusV2Signature {
    ConsensusV2Signature {
        algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
        signer: validator.validator_id.clone(),
        public_key_hex: validator.public_key_hex.clone(),
        signature_hex: "00".to_string(),
    }
}

fn signed_proposal(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    block: ConsensusV2BlockRef,
    valid_qc: Option<ConsensusV2QcRef>,
    timeout_certificate_id: Option<String>,
) -> ConsensusV2Proposal {
    let proposer =
        leader_for_view(&validators.validator_ids(), round.height, round.view).expect("leader");
    let index = validators
        .validators
        .iter()
        .position(|validator| validator.validator_id == proposer)
        .expect("proposer index");
    let mut proposal = ConsensusV2Proposal {
        schema: CONSENSUS_V2_PROPOSAL_SCHEMA.to_string(),
        domain: domain.clone(),
        round,
        block,
        valid_qc,
        timeout_certificate_id,
        proposer: proposer.clone(),
        signature: empty_signature(&validators.validators[index]).into(),
    };
    let message = consensus_v2_proposal_signing_bytes(&proposal).expect("proposal bytes");
    proposal.signature.legacy_mut().unwrap().signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &keys[index].private_key,
            &message,
            CONSENSUS_V2_PROPOSAL_CONTEXT,
        )
        .expect("proposal sign"),
    );
    proposal
}

fn signed_votes(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: Option<ConsensusV2BlockRef>,
) -> Vec<ConsensusV2Vote> {
    validators
        .validators
        .iter()
        .zip(keys)
        .take(validators.quorum)
        .map(|(validator, key)| {
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase,
                block: block.clone(),
                validator: validator.validator_id.clone(),
                signature: empty_signature(validator),
            };
            let message = consensus_v2_vote_signing_bytes(&vote).expect("vote bytes");
            vote.signature.signature_hex = bytes_to_hex(
                &ml_dsa_65_sign_with_context(&key.private_key, &message, CONSENSUS_V2_VOTE_CONTEXT)
                    .expect("vote sign"),
            );
            vote
        })
        .collect()
}

fn signed_timeout_votes(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    high_qcs: &[Option<ConsensusV2QcRef>],
) -> Vec<ConsensusV2TimeoutVote> {
    validators
        .validators
        .iter()
        .zip(keys)
        .take(validators.quorum)
        .enumerate()
        .map(|(index, (validator, key))| {
            let mut vote = ConsensusV2TimeoutVote {
                schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase: ConsensusV2Phase::Precommit,
                high_qc: high_qcs.get(index).cloned().unwrap_or(None),
                validator: validator.validator_id.clone(),
                signature: empty_signature(validator),
            };
            let message =
                consensus_v2_timeout_vote_signing_bytes(&vote).expect("timeout vote bytes");
            vote.signature.signature_hex = bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &key.private_key,
                    &message,
                    CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                )
                .expect("timeout vote sign"),
            );
            vote
        })
        .collect()
}

#[test]
fn canonical_v2_artifacts_bind_domain_committee_round_block_phase_and_signer() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let block = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .expect("block");
    let round = ConsensusV2Round { height: 1, view: 0 };
    let proposal = signed_proposal(
        &domain,
        &validators,
        &keys,
        round,
        block.clone(),
        None,
        None,
    );
    verify_consensus_v2_proposal(
        &domain,
        &validators,
        &proposal,
        None,
        &ConsensusV2QcGraph::default(),
        None,
    )
    .expect("proposal verify");
    let votes = signed_votes(
        &domain,
        &validators,
        &keys,
        round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
    );
    let prepare_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
        votes,
    )
    .expect("prepare QC");
    verify_consensus_v2_qc(&domain, &validators, &prepare_qc).expect("QC verify");

    let mut wrong_domain = domain.clone();
    wrong_domain.committee_epoch += 1;
    assert!(verify_consensus_v2_qc(&wrong_domain, &validators, &prepare_qc).is_err());
    let mut wrong_phase = prepare_qc.clone();
    wrong_phase.phase = ConsensusV2Phase::Precommit;
    assert!(verify_consensus_v2_qc(&domain, &validators, &wrong_phase).is_err());
}

#[test]
fn typed_timeout_qc_ranking_uses_numeric_round_and_resolves_every_reference() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let block = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .expect("block");
    let mut graph = ConsensusV2QcGraph::default();
    let low_round = ConsensusV2Round { height: 1, view: 9 };
    let high_round = ConsensusV2Round {
        height: 1,
        view: 10,
    };
    let low_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        low_round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            low_round,
            ConsensusV2Phase::Prepare,
            Some(block.clone()),
        ),
    )
    .expect("low QC");
    let high_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        high_round,
        ConsensusV2Phase::Prepare,
        Some(block),
        signed_votes(
            &domain,
            &validators,
            &keys,
            high_round,
            ConsensusV2Phase::Prepare,
            Some(low_qc.block.clone().expect("block")),
        ),
    )
    .expect("high QC");
    let low_ref = graph
        .insert_verified(&domain, &validators, low_qc)
        .expect("insert low QC");
    let high_ref = graph
        .insert_verified(&domain, &validators, high_qc)
        .expect("insert high QC");
    assert_ne!(low_ref.certificate_id, high_ref.certificate_id);
    let timeout_round = ConsensusV2Round {
        height: 1,
        view: 10,
    };
    let votes = signed_timeout_votes(
        &domain,
        &validators,
        &keys,
        timeout_round,
        &[
            Some(low_ref),
            Some(high_ref.clone()),
            Some(high_ref.clone()),
        ],
    );
    let certificate = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        timeout_round,
        ConsensusV2Phase::Precommit,
        votes,
        &graph,
        None,
    )
    .expect("timeout certificate");
    assert_eq!(certificate.high_qc, Some(high_ref));
}

#[test]
fn durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let block_a = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "aa".repeat(48),
        "33".repeat(48),
    )
    .expect("block A");
    let block_b = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "bb".repeat(48),
        "44".repeat(48),
    )
    .expect("block B");
    let prepare_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block_a.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Prepare,
            Some(block_a.clone()),
        ),
    )
    .expect("prepare QC");
    assert!(consensus_v2_commit_from_precommit_qc(&domain, &validators, &prepare_qc).is_err());
    let initial = initial_consensus_v2_safety_state(&domain, 1).expect("safety state");
    let locked = authorize_consensus_v2_precommit_vote(&initial, &domain, &validators, &prepare_qc)
        .expect("durable lock");
    let conflicting = signed_proposal(
        &domain,
        &validators,
        &keys,
        ConsensusV2Round { height: 1, view: 1 },
        block_b,
        None,
        Some("55".repeat(48)),
    );
    assert!(apply_consensus_v2_prepare_vote_to_safety(&locked, &conflicting).is_err());

    let precommit_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        Some(block_a.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Precommit,
            Some(block_a.clone()),
        ),
    )
    .expect("precommit QC");
    assert_eq!(
        consensus_v2_commit_from_precommit_qc(&domain, &validators, &precommit_qc).expect("commit"),
        block_a.clone()
    );
    let proposal = signed_proposal(
        &domain,
        &validators,
        &keys,
        round,
        block_a.clone(),
        None,
        None,
    );
    let commit = ConsensusV2Commit {
        schema: CONSENSUS_V2_COMMIT_SCHEMA.to_string(),
        proposal,
        prior_qcs: Vec::new(),
        timeout_certificate: None,
        prepare_qc,
        precommit_qc,
    };
    assert_eq!(
        verify_consensus_v2_commit(
            &domain,
            &validators,
            &commit,
            &ConsensusV2QcGraph::default(),
            None,
        )
        .expect("self-contained commit verifies"),
        block_a
    );
    let mut prepare_only = commit.clone();
    prepare_only.precommit_qc = prepare_only.prepare_qc.clone();
    assert!(verify_consensus_v2_commit(
        &domain,
        &validators,
        &prepare_only,
        &ConsensusV2QcGraph::default(),
        None,
    )
    .is_err());
}

#[test]
fn exhaustive_quorum_model_covers_n4_and_n6() {
    let n4 = model_consensus_v2_quorum_intersection(4).expect("n=4 model");
    assert_eq!(n4.fault_tolerance, 1);
    assert_eq!(n4.quorum, 3);
    assert_eq!(n4.minimum_intersection, 2);
    assert_eq!(n4.minimum_honest_intersection, 1);

    let n6 = model_consensus_v2_quorum_intersection(6).expect("n=6 model");
    assert_eq!(n6.fault_tolerance, 1);
    assert_eq!(n6.quorum, 5);
    assert_eq!(n6.minimum_intersection, 4);
    assert_eq!(n6.minimum_honest_intersection, 3);
}

#[test]
fn failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks() {
    for validator_count in [4, 6] {
        let (validators, keys) = committee(validator_count);
        let domain = domain(&validators);
        let graph = ConsensusV2QcGraph::default();
        let failed_round = ConsensusV2Round { height: 1, view: 0 };
        let timeout_votes = signed_timeout_votes(
            &domain,
            &validators,
            &keys,
            failed_round,
            &vec![None; validators.quorum],
        );
        let timeout = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            failed_round,
            ConsensusV2Phase::Precommit,
            timeout_votes,
            &graph,
            None,
        )
        .expect("failed-proposer timeout certificate");

        let recovery_round = ConsensusV2Round { height: 1, view: 1 };
        let block = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "22".repeat(48),
            "33".repeat(48),
        )
        .expect("recovery block");
        let proposal = signed_proposal(
            &domain,
            &validators,
            &keys,
            recovery_round,
            block.clone(),
            None,
            Some(timeout.certificate_id.clone()),
        );
        let initial = initial_consensus_v2_safety_state(&domain, 1).expect("initial state");
        let prepared = authorize_consensus_v2_prepare_vote(
            &initial,
            &domain,
            &validators,
            &proposal,
            Some(&timeout),
            &graph,
            None,
        )
        .expect("authorize recovery prepare");
        let prepare_qc = certify_consensus_v2_votes(
            &domain,
            &validators,
            recovery_round,
            ConsensusV2Phase::Prepare,
            Some(block.clone()),
            signed_votes(
                &domain,
                &validators,
                &keys,
                recovery_round,
                ConsensusV2Phase::Prepare,
                Some(block.clone()),
            ),
        )
        .expect("recovery prepare QC");
        let precommitted =
            authorize_consensus_v2_precommit_vote(&prepared, &domain, &validators, &prepare_qc)
                .expect("authorize recovery precommit");
        let persisted = serde_json::to_vec(&precommitted).expect("persist safety state");
        let restarted: ConsensusV2SafetyState =
            serde_json::from_slice(&persisted).expect("restart safety state");
        assert_eq!(restarted, precommitted);
        assert!(authorize_consensus_v2_precommit_vote(
            &restarted,
            &domain,
            &validators,
            &prepare_qc,
        )
        .is_err());

        let precommit_qc = certify_consensus_v2_votes(
            &domain,
            &validators,
            recovery_round,
            ConsensusV2Phase::Precommit,
            Some(block.clone()),
            signed_votes(
                &domain,
                &validators,
                &keys,
                recovery_round,
                ConsensusV2Phase::Precommit,
                Some(block.clone()),
            ),
        )
        .expect("recovery precommit QC");
        assert_eq!(
            consensus_v2_commit_from_precommit_qc(&domain, &validators, &precommit_qc)
                .expect("recovery commit"),
            block
        );
    }
}

#[test]
fn adversarial_delay_loss_duplication_reorder_partition_byzantine_and_restart_are_safe_n4_n6() {
    for validator_count in [4, 6] {
        let (validators, keys) = committee(validator_count);
        let domain = domain(&validators);
        let round = ConsensusV2Round { height: 1, view: 0 };
        let block_a = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "aa".repeat(48),
            "33".repeat(48),
        )
        .expect("block A");
        let block_b = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "bb".repeat(48),
            "44".repeat(48),
        )
        .expect("block B");
        let proposal_a = signed_proposal(
            &domain,
            &validators,
            &keys,
            round,
            block_a.clone(),
            None,
            None,
        );

        // Network reorder is canonicalized, while duplicate delivery and every
        // under-quorum loss/partition fail closed without a certificate.
        let ordered_votes = signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Prepare,
            Some(block_a.clone()),
        );
        let ordered_qc = certify_consensus_v2_votes(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Prepare,
            Some(block_a.clone()),
            ordered_votes.clone(),
        )
        .expect("ordered QC");
        let mut reordered_votes = ordered_votes.clone();
        reordered_votes.reverse();
        let reordered_qc = certify_consensus_v2_votes(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Prepare,
            Some(block_a.clone()),
            reordered_votes,
        )
        .expect("reordered QC");
        assert_eq!(ordered_qc, reordered_qc);
        let mut duplicated_votes = ordered_votes.clone();
        duplicated_votes.push(ordered_votes[0].clone());
        assert!(certify_consensus_v2_votes(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Prepare,
            Some(block_a.clone()),
            duplicated_votes,
        )
        .is_err());
        for partition in [
            ordered_votes[..validators.quorum - 1].to_vec(),
            ordered_votes[validators.quorum - 1..].to_vec(),
        ] {
            assert!(certify_consensus_v2_votes(
                &domain,
                &validators,
                round,
                ConsensusV2Phase::Prepare,
                Some(block_a.clone()),
                partition,
            )
            .is_err());
        }

        // Even with one Byzantine equivocator, a conflicting later-view block
        // cannot cite the locked prepare QC. Restart preserves the honest lock.
        let mut graph = ConsensusV2QcGraph::default();
        let high_qc = graph
            .insert_verified(&domain, &validators, ordered_qc.clone())
            .expect("insert prepare QC");
        let initial = initial_consensus_v2_safety_state(&domain, 1).expect("initial safety");
        let prepared = authorize_consensus_v2_prepare_vote(
            &initial,
            &domain,
            &validators,
            &proposal_a,
            None,
            &graph,
            None,
        )
        .expect("prepare safety");
        let locked =
            authorize_consensus_v2_precommit_vote(&prepared, &domain, &validators, &ordered_qc)
                .expect("precommit lock");
        let restarted: ConsensusV2SafetyState =
            serde_json::from_slice(&serde_json::to_vec(&locked).expect("serialize durable lock"))
                .expect("restart durable lock");
        let timeout_votes = signed_timeout_votes(
            &domain,
            &validators,
            &keys,
            round,
            &vec![Some(high_qc.clone()); validators.quorum],
        );
        let mut delayed_reordered_timeouts = timeout_votes;
        delayed_reordered_timeouts.reverse();
        let timeout = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Precommit,
            delayed_reordered_timeouts,
            &graph,
            None,
        )
        .expect("delayed/reordered timeout quorum");
        let conflicting = signed_proposal(
            &domain,
            &validators,
            &keys,
            ConsensusV2Round { height: 1, view: 1 },
            block_b,
            Some(high_qc),
            Some(timeout.certificate_id.clone()),
        );
        assert!(verify_consensus_v2_proposal(
            &domain,
            &validators,
            &conflicting,
            Some(&timeout),
            &graph,
            None,
        )
        .is_err());
        assert!(authorize_consensus_v2_prepare_vote(
            &restarted,
            &domain,
            &validators,
            &conflicting,
            Some(&timeout),
            &graph,
            None,
        )
        .is_err());
    }
}

#[test]
fn compact_quorum_uses_the_height_and_the_certifying_key() {
    let (mut validators, mut keys) = committee(4);
    validators.compact_vote_activation_height = Some(10);
    let domain_value = domain(&validators);
    for height in [9, 10] {
        let round = ConsensusV2Round { height, view: 0 };
        let phase = ConsensusV2Phase::Prepare;
        let votes = signed_votes(&domain_value, &validators, &keys, round, phase, None);
        let qc = certify_consensus_v2_votes(&domain_value, &validators, round, phase, None, votes)
            .unwrap();
        let wire = serde_json::to_value(&qc).unwrap();
        assert_eq!(wire.get("votes").is_some(), height < 10);
        assert_eq!(wire.get("vote_set").is_some(), height >= 10);
        let decoded = serde_json::from_value(wire.clone()).unwrap();
        verify_consensus_v2_qc(&domain_value, &validators, &decoded).unwrap();
        let mut opposite = validators.clone();
        opposite.compact_vote_activation_height = if height == 9 { Some(1) } else { None };
        assert!(verify_consensus_v2_qc(&domain_value, &opposite, &decoded).is_err());
        if height == 10 {
            let mut changed = wire;
            let mut set = postfiat_types::compact_vote::CompactVoteSet::from_base64(
                changed["vote_set"].as_str().unwrap(),
            )
            .unwrap();
            set.votes[2].signer_position = 3;
            changed["vote_set"] = set.to_base64().unwrap().into();
            let changed = serde_json::from_value(changed).unwrap();
            let err = verify_consensus_v2_qc(&domain_value, &validators, &changed).unwrap_err();
            assert!(err.to_string().contains("signature verification"), "{err}");
            let graph = ConsensusV2QcGraph::default();
            let timeout_votes = signed_timeout_votes(&domain_value, &validators, &keys, round, &[]);
            let tc = certify_consensus_v2_timeouts(
                &domain_value,
                &validators,
                round,
                ConsensusV2Phase::Precommit,
                timeout_votes,
                &graph,
                None,
            )
            .unwrap();
            let mut records = validators.validators.clone();
            keys[0] = ml_dsa_65_keygen_from_seed(&[99; 32]);
            records[0].public_key_hex = bytes_to_hex(&keys[0].public_key);
            let mut rotated = ConsensusV2ValidatorSet::try_new(records).unwrap();
            rotated.compact_vote_activation_height = Some(10);
            let after = domain(&rotated);
            assert!(verify_consensus_v2_qc(&after, &rotated, &decoded).is_err());
            assert!(
                verify_consensus_v2_timeout_certificate(&after, &rotated, &tc, &graph, None)
                    .is_err()
            );
            verify_consensus_v2_timeout_certificate(&domain_value, &validators, &tc, &graph, None)
                .unwrap();
            let next = ConsensusV2Round {
                height: round.height + 1,
                view: 0,
            };
            let new_votes = signed_votes(&after, &rotated, &keys, next, phase, None);
            let new_qc =
                certify_consensus_v2_votes(&after, &rotated, next, phase, None, new_votes).unwrap();
            verify_consensus_v2_qc(&after, &rotated, &new_qc).unwrap();
            assert!(verify_consensus_v2_qc(&domain_value, &validators, &new_qc).is_err());
            verify_consensus_v2_qc(&domain_value, &validators, &decoded).unwrap();
        }
    }
}

#[test]
fn compact_qc_and_timeout_ids_match_section_4_6() {
    use postfiat_crypto_provider::signature::SignatureScheme;
    use postfiat_types::compact_vote::{CompactVote, CompactVoteSet};
    let root = std::array::from_fn(|i| i as u8);
    let set = CompactVoteSet {
        kind: Kind::Prepare,
        committee_root: root,
        committee_size: 4,
        votes: [0u16, 1, 3]
            .into_iter()
            .map(|p| CompactVote {
                signer_position: p,
                scheme: SignatureScheme::MlDsa65,
                signature: (0..3309).map(|i| (i + p) as u8).collect(),
            })
            .collect(),
    };
    let domain = ConsensusV2Domain {
        schema: CONSENSUS_V2_DOMAIN_SCHEMA.into(),
        chain_id: "postfiat-compact-vote-vector".into(),
        genesis_hash: "a".repeat(96),
        protocol_version: 1,
        committee_epoch: 1,
        committee_root: bytes_to_hex(&root),
    };
    let block = ConsensusV2BlockRef {
        height: 3,
        block_id: "c".repeat(96),
        parent_block_id: "d".repeat(96),
        payload_hash: "e".repeat(96),
        state_root: "f".repeat(96),
        bridge_exit_root: None,
        pftl_uniswap_receipt_root: None,
        external_lane_export_root: None,
        time_and_late_votes_root: None,
    };
    let round = ConsensusV2Round { height: 3, view: 0 };
    let validators = (0..4).map(|i| format!("validator-{i}")).collect::<Vec<_>>();
    let mut qc = ConsensusV2QuorumCertificate {
        schema: CONSENSUS_V2_QC_SCHEMA.into(),
        domain: domain.clone(),
        round,
        phase: ConsensusV2Phase::Prepare,
        block: Some(block),
        validators: validators.clone(),
        quorum: 3,
        votes: CertificateVotes::Compact {
            vote_set: set.clone(),
        },
        certificate_id: String::new(),
    };
    qc.certificate_id = consensus_v2_qc_id(&qc).unwrap();
    assert_eq!(qc.certificate_id,"1d595a73f042c9acaa1d92a4773807bc98b99335c6d4eed2493be9a1b7cc029bd4e2febd295bb14ab956a53819ca2720");
    let high = Some(consensus_v2_qc_ref(&qc).unwrap());
    let tc = ConsensusV2TimeoutCertificate {
        schema: CONSENSUS_V2_TC_SCHEMA.into(),
        domain,
        round,
        phase: ConsensusV2Phase::Precommit,
        high_qc: high.clone(),
        validators,
        quorum: 3,
        votes: TimeoutVotes::Compact {
            vote_set: CompactVoteSet {
                kind: Kind::TimeoutCertificate,
                ..set
            },
            vote_high_qcs: vec![high.clone(), None, high],
        },
        certificate_id: String::new(),
    };
    assert_eq!(consensus_v2_tc_id(&tc).unwrap(),"a8b3d8df05d38bb48d335c0d757ad50dc2572747c9391df79ed18939e495d7bf42dd597e184b67bbaa958e1854b34ab7");
}

#[test]
fn compact_view_change_preserves_the_signed_high_qc() {
    let (mut validators, keys) = committee(4);
    validators.compact_vote_activation_height = Some(9);
    let d = domain(&validators);
    let round = ConsensusV2Round { height: 9, view: 0 };
    let block =
        consensus_v2_block_ref(&d, 9, "1".repeat(96), "2".repeat(96), "3".repeat(96)).unwrap();
    let phase = ConsensusV2Phase::Prepare;
    let votes = signed_votes(&d, &validators, &keys, round, phase, Some(block.clone()));
    let qc = certify_consensus_v2_votes(&d, &validators, round, phase, Some(block.clone()), votes)
        .unwrap();
    let mut graph = ConsensusV2QcGraph::default();
    let high = graph.insert_verified(&d, &validators, qc).unwrap();
    let high_qcs = [None, Some(high.clone()), Some(high.clone())];
    let timeouts = signed_timeout_votes(&d, &validators, &keys, round, &high_qcs);
    let tc = certify_consensus_v2_timeouts(
        &d,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        timeouts,
        &graph,
        None,
    )
    .unwrap();
    let wire = serde_json::to_value(&tc).unwrap();
    assert_eq!(
        wire["vote_high_qcs"],
        serde_json::to_value(high_qcs).unwrap()
    );
    let decoded = serde_json::from_value(wire.clone()).unwrap();
    verify_consensus_v2_timeout_certificate(&d, &validators, &decoded, &graph, None).unwrap();
    let mut reordered = wire;
    reordered["vote_high_qcs"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(verify_consensus_v2_timeout_certificate(
        &d,
        &validators,
        &serde_json::from_value(reordered).unwrap(),
        &graph,
        None
    )
    .is_err());
    let next = ConsensusV2Round { height: 9, view: 1 };
    let mut proposal = signed_proposal(
        &d,
        &validators,
        &keys,
        next,
        block,
        Some(high),
        Some(tc.certificate_id.clone()),
    );
    let signature = proposal.signature.legacy_mut().unwrap().clone();
    validators
        .set_proposal_signature(&mut proposal, signature)
        .unwrap();
    let mut different_slot = proposal.clone();
    if let ProposalSignature::Compact { signature_set } = &mut different_slot.signature {
        signature_set.kind = postfiat_types::compact_vote::CompactVoteSetKind::Prepare;
    }
    assert!(serde_json::to_value(&different_slot).is_err());
    let mut different_root = proposal.clone();
    different_root.domain.committee_root = "ff".repeat(48);
    assert!(serde_json::to_value(&different_root).is_err());
    let mut wire = serde_json::to_value(&proposal).unwrap();
    assert!(wire.get("signature").is_none());
    let parsed = serde_json::from_value(wire.clone()).unwrap();
    verify_consensus_v2_proposal(&d, &validators, &parsed, Some(&tc), &graph, None).unwrap();
    wire["signature"] = serde_json::to_value(empty_signature(&validators.validators[0])).unwrap();
    assert!(serde_json::from_value::<ConsensusV2Proposal>(wire).is_err());
}

const SLOT_MISMATCH: &str = "compact vote slot or committee mismatch";
const SCHEME_MISMATCH: &str = "compact signature scheme differs from committee";
const NOT_ASCENDING: &str = "duplicate or out of order";
const OUTSIDE_COMMITTEE: &str = "is outside a committee of";
const ABOVE_COMMITTEE: &str = "is outside 1..=";
const SHORT_SIGNATURE: &str = "ML-DSA-65 signature is 3308 bytes, not 3309";
const COMPACT_HEIGHT: u64 = 5;

type CompactSet = postfiat_types::compact_vote::CompactVoteSet;
type SetChange = fn(&mut CompactSet);
type SetRefusal = (&'static str, SetChange, &'static str);
type Refusal<T> = (&'static str, Box<dyn Fn(&mut T)>, &'static str);

/// Gives the first vote another scheme's tag and a signature of that scheme's
/// length, so the codec accepts the set and only the committee's scheme refuses it.
fn retag(set: &mut CompactSet, scheme: SignatureScheme) {
    set.votes[0].scheme = scheme;
    set.votes[0].signature.resize(scheme.signature_len(), 0);
}

/// Changes to a valid compact set that every slot must refuse before a key is
/// resolved or a signature is checked.
fn compact_slot_refusals() -> Vec<SetRefusal> {
    vec![
        (
            "another slot kind",
            |set| {
                set.kind = if set.kind == Kind::Prepare {
                    Kind::Precommit
                } else {
                    Kind::Prepare
                }
            },
            SLOT_MISMATCH,
        ),
        (
            "another committee root",
            |set| set.committee_root[0] ^= 1,
            SLOT_MISMATCH,
        ),
        (
            "a larger committee size",
            |set| set.committee_size += 1,
            SLOT_MISMATCH,
        ),
        (
            "a signer position outside the committee",
            |set| {
                let last = set.votes.len() - 1;
                set.votes[last].signer_position = set.committee_size;
            },
            OUTSIDE_COMMITTEE,
        ),
        (
            "a signature shorter than its tag's length",
            |set| {
                set.votes[0].signature.pop();
            },
            SHORT_SIGNATURE,
        ),
        (
            "an ML-DSA-87 tag",
            |set| retag(set, SignatureScheme::MlDsa87),
            SCHEME_MISMATCH,
        ),
        (
            "an SLH-DSA-SHA2-256s tag",
            |set| retag(set, SignatureScheme::SlhDsaSha2_256s),
            SCHEME_MISMATCH,
        ),
        (
            "an SLH-DSA-SHAKE-256s tag",
            |set| retag(set, SignatureScheme::SlhDsaShake256s),
            SCHEME_MISMATCH,
        ),
    ]
}

/// The slot refusals plus those of a set that carries a quorum of votes.
/// `below_quorum` is the verifier's own vote-count refusal, which runs first.
fn compact_quorum_refusals(below_quorum: &'static str) -> Vec<SetRefusal> {
    let mut rows = compact_slot_refusals();
    rows.extend([
        (
            "fewer votes than the quorum",
            (|set| {
                set.votes.pop();
            }) as SetChange,
            below_quorum,
        ),
        (
            "more votes than the committee",
            |set| {
                while set.votes.len() <= usize::from(set.committee_size) {
                    set.votes.push(set.votes[0].clone());
                }
            },
            ABOVE_COMMITTEE,
        ),
        (
            "positions out of order",
            |set| set.votes.swap(0, 1),
            NOT_ASCENDING,
        ),
        (
            "a repeated position",
            |set| set.votes[1].signer_position = set.votes[0].signer_position,
            NOT_ASCENDING,
        ),
    ]);
    rows
}

/// Lifts rows on a compact set to rows on the artifact that carries it.
fn on_set<T: 'static>(
    rows: Vec<SetRefusal>,
    set: fn(&mut T) -> &mut CompactSet,
) -> Vec<Refusal<T>> {
    rows.into_iter()
        .map(|(row, change, reason)| refusal(row, move |artifact| change(set(artifact)), reason))
        .collect()
}

fn refusal<T>(
    row: &'static str,
    change: impl Fn(&mut T) + 'static,
    reason: &'static str,
) -> Refusal<T> {
    (row, Box::new(change), reason)
}

fn qc_votes(qc: &mut ConsensusV2QuorumCertificate) -> &mut CompactSet {
    match &mut qc.votes {
        CertificateVotes::Compact { vote_set } => vote_set,
        _ => panic!("expected a compact QC"),
    }
}

fn tc_votes(tc: &mut ConsensusV2TimeoutCertificate) -> &mut CompactSet {
    match &mut tc.votes {
        TimeoutVotes::Compact { vote_set, .. } => vote_set,
        TimeoutVotes::Legacy { .. } => panic!("expected a compact TC"),
    }
}

fn tc_high_qcs(tc: &mut ConsensusV2TimeoutCertificate) -> &mut Vec<Option<ConsensusV2QcRef>> {
    match &mut tc.votes {
        TimeoutVotes::Compact { vote_high_qcs, .. } => vote_high_qcs,
        TimeoutVotes::Legacy { .. } => panic!("expected a compact TC"),
    }
}

fn proposal_votes(proposal: &mut ConsensusV2Proposal) -> &mut CompactSet {
    match &mut proposal.signature {
        ProposalSignature::Compact { signature_set } => signature_set,
        ProposalSignature::Legacy { .. } => panic!("expected a compact proposal signature"),
    }
}

/// Checks that `valid` verifies, then that each row's single change is refused
/// with its own reason before any signature is verified.
fn assert_refused_before_any_signature<T: Clone>(
    valid: &T,
    rows: Vec<Refusal<T>>,
    verify: impl Fn(&T) -> Result<(), OrderingError>,
) {
    postfiat_crypto_provider::take_signature_verifications();
    verify(valid).unwrap();
    assert!(
        postfiat_crypto_provider::take_signature_verifications() > 0,
        "the valid artifact is verified by its signatures"
    );
    for (row, change, reason) in rows {
        let mut changed = valid.clone();
        change(&mut changed);
        let err = verify(&changed).expect_err(row).to_string();
        assert!(
            err.contains(reason),
            "{row}: refused with `{err}`, expected `{reason}`"
        );
        assert_eq!(
            postfiat_crypto_provider::take_signature_verifications(),
            0,
            "{row}: refused only after a signature was verified"
        );
    }
}

fn compact_committee() -> (
    ConsensusV2ValidatorSet,
    Vec<MlDsa65KeyPair>,
    ConsensusV2Domain,
) {
    let (mut validators, keys) = committee(4);
    validators.compact_vote_activation_height = Some(1);
    let domain = domain(&validators);
    (validators, keys, domain)
}

#[test]
fn compact_quorum_certificate_refuses_a_bad_vote_set_before_any_signature() {
    let (validators, keys, d) = compact_committee();
    let round = ConsensusV2Round {
        height: COMPACT_HEIGHT,
        view: 0,
    };
    let phase = ConsensusV2Phase::Prepare;
    let votes = signed_votes(&d, &validators, &keys, round, phase, None);
    let valid =
        certify_consensus_v2_votes(&d, &validators, round, phase, None, votes.clone()).unwrap();
    let committee_mismatch = "consensus v2 QC committee mismatch";
    type Qc = ConsensusV2QuorumCertificate;
    let mut rows = on_set(compact_quorum_refusals(committee_mismatch), qc_votes);
    rows.extend([
        refusal(
            "another quorum field",
            |qc: &mut Qc| qc.quorum += 1,
            committee_mismatch,
        ),
        refusal(
            "another validator list",
            |qc: &mut Qc| qc.validators.swap(0, 1),
            committee_mismatch,
        ),
        refusal(
            "legacy votes at a compact height",
            move |qc: &mut Qc| {
                qc.votes = CertificateVotes::Legacy {
                    votes: votes.clone(),
                }
            },
            "certificate format differs from activation height",
        ),
    ]);
    assert_refused_before_any_signature(&valid, rows, |qc| {
        verify_consensus_v2_qc(&d, &validators, qc)
    });
}

#[test]
fn compact_timeout_certificate_refuses_a_bad_vote_set_before_any_signature() {
    let (validators, keys, d) = compact_committee();
    let round = ConsensusV2Round {
        height: COMPACT_HEIGHT,
        view: 0,
    };
    let graph = ConsensusV2QcGraph::default();
    let timeouts = signed_timeout_votes(&d, &validators, &keys, round, &[]);
    let valid = certify_consensus_v2_timeouts(
        &d,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        timeouts.clone(),
        &graph,
        None,
    )
    .unwrap();
    type Tc = ConsensusV2TimeoutCertificate;
    let valid_high_qcs = tc_high_qcs(&mut valid.clone()).clone();
    let high_qcs = |change: fn(&mut Vec<Option<ConsensusV2QcRef>>)| {
        let mut list = valid_high_qcs.clone();
        change(&mut list);
        move |tc: &mut Tc| tc_high_qcs(tc).clone_from(&list)
    };
    let unknown_qc = ConsensusV2QcRef {
        certificate_id: "e".repeat(96),
        round,
        phase: ConsensusV2Phase::Prepare,
        block: consensus_v2_block_ref(
            &d,
            COMPACT_HEIGHT,
            "1".repeat(96),
            "2".repeat(96),
            "3".repeat(96),
        )
        .unwrap(),
    };
    let committee_mismatch = "consensus v2 TC committee mismatch";
    let high_qc_count = "compact timeout high QC count mismatch";
    let mut rows = on_set(compact_quorum_refusals(committee_mismatch), tc_votes);
    rows.extend([
        refusal(
            "another quorum field",
            |tc: &mut Tc| tc.quorum += 1,
            committee_mismatch,
        ),
        refusal(
            "another validator list",
            |tc: &mut Tc| tc.validators.swap(0, 1),
            committee_mismatch,
        ),
        refusal(
            "legacy votes at a compact height",
            move |tc: &mut Tc| {
                tc.votes = TimeoutVotes::Legacy {
                    votes: timeouts.clone(),
                }
            },
            "certificate format differs from activation height",
        ),
        refusal(
            "one high QC more than votes",
            high_qcs(|list| list.push(None)),
            high_qc_count,
        ),
        refusal(
            "one high QC fewer than votes",
            high_qcs(|list| {
                list.pop();
            }),
            high_qc_count,
        ),
        refusal(
            "a high QC the graph does not hold",
            move |tc: &mut Tc| tc_high_qcs(tc)[0] = Some(unknown_qc.clone()),
            "consensus v2 QC reference is unresolved",
        ),
    ]);
    assert_refused_before_any_signature(&valid, rows, |tc| {
        verify_consensus_v2_timeout_certificate(&d, &validators, tc, &graph, None)
    });
}

#[test]
fn compact_proposal_refuses_a_bad_signature_set_before_the_signature() {
    let (validators, keys, d) = compact_committee();
    let round = ConsensusV2Round {
        height: COMPACT_HEIGHT,
        view: 0,
    };
    let block = consensus_v2_block_ref(
        &d,
        COMPACT_HEIGHT,
        "1".repeat(96),
        "2".repeat(96),
        "3".repeat(96),
    )
    .unwrap();
    let mut valid = signed_proposal(&d, &validators, &keys, round, block, None, None);
    let signature = valid.signature.legacy_mut().unwrap().clone();
    validators
        .set_proposal_signature(&mut valid, signature.clone())
        .unwrap();
    let mut set_rows = compact_slot_refusals();
    set_rows.extend([
        (
            "a second vote",
            (|set| {
                let mut vote = set.votes[0].clone();
                vote.signer_position = (vote.signer_position + 1) % set.committee_size;
                set.votes.push(vote);
            }) as SetChange,
            "a proposal signature holds one vote",
        ),
        (
            "the position of a validator other than the leader",
            |set| {
                set.votes[0].signer_position =
                    (set.votes[0].signer_position + 1) % set.committee_size
            },
            "consensus v2 signature identity mismatch",
        ),
    ]);
    let mut rows = on_set(set_rows, proposal_votes);
    rows.push(refusal(
        "a legacy signature at a compact height",
        move |proposal: &mut ConsensusV2Proposal| proposal.signature = signature.clone().into(),
        "proposal format differs from activation height",
    ));
    let graph = ConsensusV2QcGraph::default();
    assert_refused_before_any_signature(&valid, rows, |proposal| {
        verify_consensus_v2_proposal(&d, &validators, proposal, None, &graph, None)
    });
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn profile_compact_quorum_uses_tagged_votes_from_the_selected_roster() {
    use postfiat_crypto_provider::signature::{keygen_from_seed, sign};
    let scheme = SignatureScheme::MlDsa87;
    let keys: Vec<_> = (1..=6)
        .map(|i| keygen_from_seed(scheme, &[i; 32]).unwrap())
        .collect();
    let members: Vec<_> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| ConsensusV2Validator {
            validator_id: format!("v{i}"),
            public_key_hex: bytes_to_hex(&key.public_key),
        })
        .collect();
    assert!(ConsensusV2ValidatorSet::try_new(members.clone()).is_err());
    assert!(ConsensusV2ValidatorSet::for_profile(
        members.clone(),
        SignatureScheme::MlDsa65,
        [1; 48]
    )
    .is_err());
    let set = ConsensusV2ValidatorSet::for_profile(members, scheme, [1; 48]).unwrap();
    let domain = domain(&set);
    let round = ConsensusV2Round { height: 1, view: 0 };
    for phase in [ConsensusV2Phase::Prepare, ConsensusV2Phase::Precommit] {
        let votes: Vec<_> = set
            .validators
            .iter()
            .zip(&keys)
            .take(set.quorum)
            .map(|(member, key)| {
                let mut signature = empty_signature(member);
                signature.algorithm_id = scheme.algorithm_id().into();
                let mut vote = ConsensusV2Vote {
                    schema: CONSENSUS_V2_VOTE_SCHEMA.into(),
                    domain: domain.clone(),
                    round,
                    phase,
                    block: None,
                    validator: member.validator_id.clone(),
                    signature,
                };
                let message = consensus_v2_vote_signing_bytes(&vote).unwrap();
                assert_eq!(message.last(), Some(&2));
                vote.signature.signature_hex = bytes_to_hex(
                    &sign(
                        scheme,
                        &key.private_key,
                        CONSENSUS_V2_VOTE_CONTEXT,
                        &message,
                    )
                    .unwrap(),
                );
                vote
            })
            .collect();
        let mut wrong = votes[0].clone();
        wrong.signature.algorithm_id = SignatureScheme::MlDsa65.algorithm_id().into();
        assert!(verify_consensus_v2_vote(&domain, &set, &wrong).is_err());
        let qc = certify_consensus_v2_votes(&domain, &set, round, phase, None, votes).unwrap();
        verify_consensus_v2_qc(&domain, &set, &qc).unwrap();
        let CertificateVotes::Compact { vote_set } = &qc.votes else {
            panic!("expected compact QC")
        };
        assert!(vote_set.votes.iter().all(|v| v.scheme == scheme));
        assert_eq!(vote_set.encode().unwrap().len(), 23214);
    }
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn profile_compact_quorum_refuses_a_vote_tagged_with_another_scheme() {
    use postfiat_crypto_provider::signature::{keygen_from_seed, sign};
    let scheme = SignatureScheme::MlDsa87;
    let keys: Vec<_> = (1..=6)
        .map(|i| keygen_from_seed(scheme, &[i; 32]).unwrap())
        .collect();
    let members = keys
        .iter()
        .enumerate()
        .map(|(i, key)| ConsensusV2Validator {
            validator_id: format!("v{i}"),
            public_key_hex: bytes_to_hex(&key.public_key),
        })
        .collect();
    let set = ConsensusV2ValidatorSet::for_profile(members, scheme, [1; 48]).unwrap();
    let domain = domain(&set);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let phase = ConsensusV2Phase::Prepare;
    let votes: Vec<_> = set
        .validators
        .iter()
        .zip(&keys)
        .take(set.quorum)
        .map(|(member, key)| {
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.into(),
                domain: domain.clone(),
                round,
                phase,
                block: None,
                validator: member.validator_id.clone(),
                signature: empty_signature(member),
            };
            vote.signature.algorithm_id = scheme.algorithm_id().into();
            let message = consensus_v2_vote_signing_bytes(&vote).unwrap();
            vote.signature.signature_hex = bytes_to_hex(
                &sign(
                    scheme,
                    &key.private_key,
                    CONSENSUS_V2_VOTE_CONTEXT,
                    &message,
                )
                .unwrap(),
            );
            vote
        })
        .collect();
    let qc = certify_consensus_v2_votes(&domain, &set, round, phase, None, votes).unwrap();
    verify_consensus_v2_qc(&domain, &set, &qc).unwrap();
    // A well-formed vote of another scheme: its tag and signature length
    // agree, so only the tag check against the committee's scheme refuses it
    // (the per-vote algorithm check would refuse it later, with its own text).
    let mut tagged = qc.clone();
    let CertificateVotes::Compact { vote_set } = &mut tagged.votes else {
        panic!("expected compact QC")
    };
    vote_set.votes[0].scheme = SignatureScheme::MlDsa65;
    vote_set.votes[0].signature = vec![0; SignatureScheme::MlDsa65.signature_len()];
    assert_eq!(
        verify_consensus_v2_qc(&domain, &set, &tagged)
            .unwrap_err()
            .to_string(),
        "compact signature scheme differs from committee"
    );
}
