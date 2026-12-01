//! The merged timeout-QC rule, its activation gate, and the scenarios it fixes.
//!
//! `released_highest_timeout_qc_at_cade001b2` below is a verbatim copy of
//! `highest_timeout_qc` as released at commit `cade001b2`. The tests compare
//! both rules against it so that a later edit to either rule shows up here.

use super::*;

const CONFLICT: &str = "consensus v2 timeout votes contain conflicting QCs at one numeric rank";

/// Verbatim copy of `highest_timeout_qc` at commit `cade001b2` (main before
/// this change). Do not edit.
fn released_highest_timeout_qc_at_cade001b2(
    votes: &[ConsensusV2TimeoutVote],
) -> Result<Option<ConsensusV2QcRef>, OrderingError> {
    let mut highest = None::<ConsensusV2QcRef>;
    for reference in votes.iter().filter_map(|vote| vote.high_qc.as_ref()) {
        match highest.as_ref() {
            None => highest = Some(reference.clone()),
            Some(current) if qc_rank(reference) > qc_rank(current) => {
                highest = Some(reference.clone());
            }
            Some(current) if qc_rank(reference) == qc_rank(current) && reference != current => {
                return Err(OrderingError::new(
                    "consensus v2 timeout votes contain conflicting QCs at one numeric rank",
                ));
            }
            Some(_) => {}
        }
    }
    Ok(highest)
}

fn unsigned_timeout_vote(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    index: usize,
    high_qc: Option<ConsensusV2QcRef>,
) -> ConsensusV2TimeoutVote {
    let validator = &validators.validators[index % validators.validators.len()];
    ConsensusV2TimeoutVote {
        schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
        domain: domain.clone(),
        round: ConsensusV2Round { height: 1, view: 9 },
        phase: ConsensusV2Phase::Precommit,
        high_qc,
        validator: validator.validator_id.clone(),
        signature: empty_signature(validator),
    }
}

/// Deterministic linear congruential generator; no new dependency.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

fn block(domain: &ConsensusV2Domain, payload: &str) -> ConsensusV2BlockRef {
    consensus_v2_block_ref(
        domain,
        1,
        "aa".repeat(48),
        payload.repeat(48),
        "cc".repeat(48),
    )
    .unwrap()
}

fn signed_phase_votes(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: &ConsensusV2BlockRef,
    signers: &[usize],
) -> Vec<ConsensusV2Vote> {
    signers
        .iter()
        .map(|&index| {
            let validator = &validators.validators[index];
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase,
                block: Some(block.clone()),
                validator: validator.validator_id.clone(),
                signature: empty_signature(validator),
            };
            let message = consensus_v2_vote_signing_bytes(&vote).unwrap();
            vote.signature.signature_hex = bytes_to_hex(
                &ml_dsa_65_sign_with_context(
                    &keys[index].private_key,
                    &message,
                    CONSENSUS_V2_VOTE_CONTEXT,
                )
                .unwrap(),
            );
            vote
        })
        .collect()
}

fn qc(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    round: ConsensusV2Round,
    phase: ConsensusV2Phase,
    block: &ConsensusV2BlockRef,
    signers: &[usize],
) -> ConsensusV2QuorumCertificate {
    certify_consensus_v2_votes(
        domain,
        validators,
        round,
        phase,
        Some(block.clone()),
        signed_phase_votes(domain, validators, keys, round, phase, block, signers),
    )
    .unwrap()
}

fn signed_timeout_vote(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    index: usize,
    round: ConsensusV2Round,
    high_qc: Option<ConsensusV2QcRef>,
) -> ConsensusV2TimeoutVote {
    let validator = &validators.validators[index];
    let mut vote = ConsensusV2TimeoutVote {
        schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
        domain: domain.clone(),
        round,
        phase: ConsensusV2Phase::Precommit,
        high_qc,
        validator: validator.validator_id.clone(),
        signature: empty_signature(validator),
    };
    let message = consensus_v2_timeout_vote_signing_bytes(&vote).unwrap();
    vote.signature.signature_hex = bytes_to_hex(
        &ml_dsa_65_sign_with_context(
            &keys[index].private_key,
            &message,
            CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
        )
        .unwrap(),
    );
    vote
}

#[test]
fn rule_switches_exactly_at_the_activation_height() {
    use ConsensusV2TimeoutQcRule::{MergeSameBlock, Strict};
    assert_eq!(ConsensusV2TimeoutQcRule::at_height(None, 1), Strict);
    assert_eq!(ConsensusV2TimeoutQcRule::at_height(None, u64::MAX), Strict);
    assert_eq!(ConsensusV2TimeoutQcRule::at_height(Some(10), 9), Strict);
    assert_eq!(
        ConsensusV2TimeoutQcRule::at_height(Some(10), 10),
        MergeSameBlock
    );
    assert_eq!(
        ConsensusV2TimeoutQcRule::at_height(Some(10), 11),
        MergeSameBlock
    );
    assert_eq!(
        ConsensusV2TimeoutQcRule::at_height(CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS, 1),
        MergeSameBlock
    );
}

/// Random vote sets: 1 to 7 votes, each with no QC or a QC at one of three
/// views, three blocks and three signer subsets.
///
/// 1. `Strict` equals the released function on every input, accepted or
///    refused, error text included. This is what keeps replay below the
///    activation height byte-identical.
/// 2. Whenever the released function accepts, `MergeSameBlock` returns the
///    same QC.
/// 3. `MergeSameBlock` does not depend on vote order, and matches its
///    specification: no QC means no high QC; otherwise refusal exactly when
///    the top rank holds two blocks, else the smallest certificate ID at the
///    top rank.
#[test]
fn strict_rule_equals_release_and_merge_rule_extends_it_on_random_vote_sets() {
    let (validators, _keys) = committee(4);
    let domain = domain(&validators);
    let blocks = ["11", "22", "33"].map(|payload| block(&domain, payload));
    let mut rng = Lcg(0x5eed);
    let (mut release_accepts, mut only_merge_accepts, mut both_refuse) = (0usize, 0usize, 0usize);
    for _ in 0..200_000 {
        let count = 1 + (rng.next() % 7) as usize;
        let votes = (0..count)
            .map(|index| {
                let high_qc = (!rng.next().is_multiple_of(5)).then(|| {
                    let view = rng.next() % 3;
                    let block = blocks[(rng.next() % 3) as usize].clone();
                    let subset = rng.next() % 3;
                    ConsensusV2QcRef {
                        // One ID per (view, block, signer subset), like the real hash.
                        certificate_id: format!("{view}-{}-{subset}", &block.block_id[..8]),
                        round: ConsensusV2Round { height: 1, view },
                        phase: ConsensusV2Phase::Prepare,
                        block,
                    }
                });
                unsigned_timeout_vote(&domain, &validators, index, high_qc)
            })
            .collect::<Vec<_>>();
        let released = released_highest_timeout_qc_at_cade001b2(&votes).map_err(|e| e.to_string());
        let strict =
            highest_timeout_qc(&votes, ConsensusV2TimeoutQcRule::Strict).map_err(|e| e.to_string());
        let merged = highest_timeout_qc(&votes, ConsensusV2TimeoutQcRule::MergeSameBlock)
            .map_err(|e| e.to_string());
        assert_eq!(
            strict, released,
            "strict rule differs from release: {votes:?}"
        );
        match (&released, &merged) {
            (Ok(released), merged) => {
                assert_eq!(merged.as_ref(), Ok(released), "merge differs: {votes:?}");
                release_accepts += 1;
            }
            (Err(_), Ok(_)) => only_merge_accepts += 1,
            (Err(_), Err(error)) => {
                assert_eq!(error, CONFLICT);
                both_refuse += 1;
            }
        }
        let mut reversed = votes.clone();
        reversed.reverse();
        let rotated = votes[1..]
            .iter()
            .chain(&votes[..1])
            .cloned()
            .collect::<Vec<_>>();
        for permutation in [reversed, rotated] {
            assert_eq!(
                highest_timeout_qc(&permutation, ConsensusV2TimeoutQcRule::MergeSameBlock)
                    .map_err(|e| e.to_string()),
                merged
            );
        }
        let reported = votes
            .iter()
            .filter_map(|vote| vote.high_qc.clone())
            .collect::<Vec<_>>();
        let top_rank = reported.iter().map(qc_rank).max();
        let top = reported
            .iter()
            .filter(|reference| Some(qc_rank(reference)) == top_rank)
            .collect::<Vec<_>>();
        let top_blocks = top
            .iter()
            .map(|reference| reference.block.block_id.clone())
            .collect::<BTreeSet<_>>();
        match &merged {
            Err(_) => assert!(top_blocks.len() >= 2),
            Ok(None) => assert!(reported.is_empty()),
            Ok(Some(chosen)) => {
                assert_eq!(top_blocks.len(), 1);
                assert!(top.contains(&chosen));
                assert!(top
                    .iter()
                    .all(|reference| reference.certificate_id >= chosen.certificate_id));
            }
        }
    }
    eprintln!(
        "release accepts {release_accepts}, only merge accepts {only_merge_accepts}, both refuse {both_refuse}"
    );
    assert!(release_accepts > 0 && only_merge_accepts > 0 && both_refuse > 0);
}

/// The fault the merged rule fixes, within the fault budget (f = 1 of 4):
/// a faulty view-0 leader (validator 0) aggregates two prepare QCs for its
/// own block from different signer subsets, hands QC_a to validators 1 and 2
/// and QC_b to validator 3, and goes silent. The three honest timeout votes
/// are the only timeout quorum.
///
/// With the released rule (no activation, or a height below it) every
/// attempt to certify them fails, so the height can never leave view 0. With
/// the merged rule they certify, and the view-1 proposal that carries the
/// chosen QC verifies.
#[test]
fn faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let block = block(&domain, "bb");
    let prepare = ConsensusV2Phase::Prepare;
    let qc_a = qc(
        &domain,
        &validators,
        &keys,
        round,
        prepare,
        &block,
        &[0, 1, 2],
    );
    let qc_b = qc(
        &domain,
        &validators,
        &keys,
        round,
        prepare,
        &block,
        &[0, 1, 3],
    );
    let mut graph = ConsensusV2QcGraph::default();
    let ref_a = graph.insert_verified(&domain, &validators, qc_a).unwrap();
    let ref_b = graph.insert_verified(&domain, &validators, qc_b).unwrap();
    assert_eq!(ref_a.block, ref_b.block);
    assert_ne!(ref_a.certificate_id, ref_b.certificate_id);
    let votes = vec![
        signed_timeout_vote(&domain, &validators, &keys, 1, round, Some(ref_a.clone())),
        signed_timeout_vote(&domain, &validators, &keys, 2, round, Some(ref_a.clone())),
        signed_timeout_vote(&domain, &validators, &keys, 3, round, Some(ref_b.clone())),
    ];
    assert_merge_needed_and_view_one_proceeds(
        &domain,
        &validators,
        &keys,
        &graph,
        votes,
        &block,
        [ref_a, ref_b],
    );
}

/// The same fault with n = 6 (f = 1, quorum 5): QC_a = {0,1,2,3,4} and
/// QC_b = {0,1,2,3,5}; faulty validator 0 withholds; honest validators 1 to 5
/// time out holding a, a, a, a, b.
#[test]
fn faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n6() {
    let (validators, keys) = committee(6);
    let domain = domain(&validators);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let block = block(&domain, "bb");
    let prepare = ConsensusV2Phase::Prepare;
    let qc_a = qc(
        &domain,
        &validators,
        &keys,
        round,
        prepare,
        &block,
        &[0, 1, 2, 3, 4],
    );
    let qc_b = qc(
        &domain,
        &validators,
        &keys,
        round,
        prepare,
        &block,
        &[0, 1, 2, 3, 5],
    );
    let mut graph = ConsensusV2QcGraph::default();
    let ref_a = graph.insert_verified(&domain, &validators, qc_a).unwrap();
    let ref_b = graph.insert_verified(&domain, &validators, qc_b).unwrap();
    let votes = (1..6)
        .map(|index| {
            let reference = if index == 5 { &ref_b } else { &ref_a };
            signed_timeout_vote(
                &domain,
                &validators,
                &keys,
                index,
                round,
                Some(reference.clone()),
            )
        })
        .collect();
    assert_merge_needed_and_view_one_proceeds(
        &domain,
        &validators,
        &keys,
        &graph,
        votes,
        &block,
        [ref_a, ref_b],
    );
}

fn assert_merge_needed_and_view_one_proceeds(
    domain: &ConsensusV2Domain,
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    graph: &ConsensusV2QcGraph,
    votes: Vec<ConsensusV2TimeoutVote>,
    block: &ConsensusV2BlockRef,
    refs: [ConsensusV2QcRef; 2],
) {
    let round = ConsensusV2Round { height: 1, view: 0 };
    let precommit = ConsensusV2Phase::Precommit;
    // Released rule: no activation, or the certificate's height (1) is below it.
    for before_activation in [None, Some(2)] {
        let error = certify_consensus_v2_timeouts(
            domain,
            validators,
            round,
            precommit,
            votes.clone(),
            graph,
            before_activation,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), CONFLICT);
    }
    let certificate =
        certify_consensus_v2_timeouts(domain, validators, round, precommit, votes, graph, Some(1))
            .expect("honest timeout quorum must certify from activation on");
    let smallest = refs
        .into_iter()
        .min_by(|left, right| left.certificate_id.cmp(&right.certificate_id))
        .unwrap();
    assert_eq!(certificate.high_qc, Some(smallest.clone()));
    // A node still applying the released rule refuses this certificate (it
    // stalls; it does not accept anything else).
    for before_activation in [None, Some(2)] {
        assert_eq!(
            verify_consensus_v2_timeout_certificate(
                domain,
                validators,
                &certificate,
                graph,
                before_activation,
            )
            .unwrap_err()
            .to_string(),
            CONFLICT
        );
    }
    let view_one = ConsensusV2Round { height: 1, view: 1 };
    let proposal = signed_proposal(
        domain,
        validators,
        keys,
        view_one,
        block.clone(),
        Some(smallest),
        Some(certificate.certificate_id.clone()),
    );
    verify_consensus_v2_proposal(
        domain,
        validators,
        &proposal,
        Some(&certificate),
        graph,
        Some(1),
    )
    .expect("view-1 re-proposal verifies from activation on");
    assert!(verify_consensus_v2_proposal(
        domain,
        validators,
        &proposal,
        Some(&certificate),
        graph,
        None,
    )
    .is_err());
}

/// A certificate the released rule accepts verifies identically before and
/// after activation, with the same high QC.
#[test]
fn certificates_the_release_accepts_are_unchanged_by_activation() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let r0 = ConsensusV2Round { height: 1, view: 0 };
    let r1 = ConsensusV2Round { height: 1, view: 1 };
    let block = block(&domain, "bb");
    let prepare = ConsensusV2Phase::Prepare;
    let low = qc(&domain, &validators, &keys, r0, prepare, &block, &[0, 1, 2]);
    let high = qc(&domain, &validators, &keys, r1, prepare, &block, &[0, 1, 2]);
    let mut graph = ConsensusV2QcGraph::default();
    let low = graph.insert_verified(&domain, &validators, low).unwrap();
    let high = graph.insert_verified(&domain, &validators, high).unwrap();
    let round = ConsensusV2Round { height: 1, view: 2 };
    let votes = vec![
        signed_timeout_vote(&domain, &validators, &keys, 0, round, Some(high.clone())),
        signed_timeout_vote(&domain, &validators, &keys, 1, round, Some(low)),
        signed_timeout_vote(&domain, &validators, &keys, 2, round, None),
    ];
    let certificates = [None, Some(2), Some(1)].map(|activation| {
        certify_consensus_v2_timeouts(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Precommit,
            votes.clone(),
            &graph,
            activation,
        )
        .unwrap()
    });
    assert_eq!(certificates[0], certificates[1]);
    assert_eq!(certificates[0], certificates[2]);
    assert_eq!(certificates[0].high_qc, Some(high));
    for activation in [None, Some(2), Some(1)] {
        verify_consensus_v2_timeout_certificate(
            &domain,
            &validators,
            &certificates[0],
            &graph,
            activation,
        )
        .unwrap();
    }
}

/// Known cost, not changed here (issue #375): a validator may
/// sign a timeout vote with no QC and then precommit at the same view once
/// the delayed prepare QC arrives. If f + 1 validators do that, the view-0
/// timeout certificate carries no QC, the fresh view-1 block is refused by
/// the validators locked at view 0, and view 1 fails. This test drives that
/// schedule to its end: the view-1 timeout votes of the locked validators
/// carry their QC, every timeout quorum includes one of them, and view 2
/// re-proposes the locked block and commits it. One extra view, no deadlock.
/// It holds under both rules (the certificates here hold at most one QC).
#[test]
fn timeout_then_same_view_precommit_costs_one_view_then_commits_n4() {
    for activation in [None, Some(1)] {
        timeout_then_same_view_precommit_recovers(activation);
    }
}

fn timeout_then_same_view_precommit_recovers(activation: Option<u64>) {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let q = validators.quorum;
    let precommit = ConsensusV2Phase::Precommit;
    let prepare = ConsensusV2Phase::Prepare;
    let r0 = ConsensusV2Round { height: 1, view: 0 };
    let r1 = ConsensusV2Round { height: 1, view: 1 };
    let r2 = ConsensusV2Round { height: 1, view: 2 };
    let block_a = block(&domain, "a1");
    let block_b = block(&domain, "b2");
    let mut states =
        vec![initial_consensus_v2_safety_state(&domain, 1).unwrap(); validators.validators.len()];
    let mut graph = ConsensusV2QcGraph::default();

    // View 0: everyone prepares A. The prepare QC forms but reaches nobody
    // before the view-0 timer fires.
    let proposal_a0 = signed_proposal(&domain, &validators, &keys, r0, block_a.clone(), None, None);
    for state in &mut states {
        *state = authorize_consensus_v2_prepare_vote(
            state,
            &domain,
            &validators,
            &proposal_a0,
            None,
            &graph,
            activation,
        )
        .unwrap();
    }
    let qc_a0 = qc(
        &domain,
        &validators,
        &keys,
        r0,
        prepare,
        &block_a,
        &[0, 1, 2],
    );
    // Validators 0, 1 and 2 time out at view 0 carrying no QC.
    let mut view0_timeouts = Vec::new();
    for (index, state) in states.iter_mut().enumerate().take(3) {
        *state = authorize_consensus_v2_timeout_vote(state, &domain, &validators, r0, None, &graph)
            .unwrap();
        view0_timeouts.push(signed_timeout_vote(
            &domain,
            &validators,
            &keys,
            index,
            r0,
            None,
        ));
    }
    let tc0 = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        r0,
        precommit,
        view0_timeouts,
        &graph,
        activation,
    )
    .unwrap();
    assert_eq!(tc0.high_qc, None);
    // The delayed QC then reaches validators 0 and 1. The released safety
    // rules let them precommit at the view they already timed out in, so they
    // lock on A at view 0. Only 2 of the 3 needed precommits exist: A does
    // not commit at view 0.
    graph
        .insert_verified(&domain, &validators, qc_a0.clone())
        .unwrap();
    let ref_a0 = consensus_v2_qc_ref(&qc_a0).unwrap();
    for state in states.iter_mut().take(2) {
        *state = authorize_consensus_v2_precommit_vote(state, &domain, &validators, &qc_a0)
            .expect("precommit after a same-view timeout is allowed");
        assert_eq!(state.locked_qc.as_ref(), Some(&ref_a0));
    }

    // View 1: the leader proposes a fresh block B on the QC-less
    // certificate. The locked validators refuse it; 2 votes < quorum 3.
    let proposal_b1 = signed_proposal(
        &domain,
        &validators,
        &keys,
        r1,
        block_b,
        None,
        Some(tc0.certificate_id.clone()),
    );
    let mut view1_prepares = 0;
    for (index, state) in states.iter_mut().enumerate() {
        match authorize_consensus_v2_prepare_vote(
            state,
            &domain,
            &validators,
            &proposal_b1,
            Some(&tc0),
            &graph,
            activation,
        ) {
            Ok(next) => {
                assert!(index >= 2, "validator {index} is locked on A");
                *state = next;
                view1_prepares += 1;
            }
            Err(error) => {
                assert!(index < 2);
                assert!(error.to_string().contains("conflicts with durable lock"));
            }
        }
    }
    assert!(view1_prepares < q, "view 1 cannot form a prepare QC for B");

    // View 1 times out. Each validator reports its high QC; the locked ones
    // report QC(A, view 0). Every 3-of-4 timeout quorum contains one of them,
    // so every possible view-1 certificate carries QC(A, view 0).
    let mut view1_timeouts = Vec::new();
    for (index, state) in states.iter_mut().enumerate() {
        let high_qc = state.high_qc.clone();
        *state = authorize_consensus_v2_timeout_vote(
            state,
            &domain,
            &validators,
            r1,
            high_qc.as_ref(),
            &graph,
        )
        .unwrap();
        view1_timeouts.push(signed_timeout_vote(
            &domain,
            &validators,
            &keys,
            index,
            r1,
            high_qc,
        ));
    }
    let quorums: [&[usize]; 5] = [
        &[0, 1, 2],
        &[0, 1, 3],
        &[0, 2, 3],
        &[1, 2, 3],
        &[0, 1, 2, 3],
    ];
    let mut tc1 = None;
    for quorum in quorums {
        let certificate = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            r1,
            precommit,
            quorum.iter().map(|&i| view1_timeouts[i].clone()).collect(),
            &graph,
            activation,
        )
        .unwrap();
        assert_eq!(certificate.high_qc, Some(ref_a0.clone()));
        tc1.get_or_insert(certificate);
    }
    let tc1 = tc1.unwrap();

    // View 2: the leader must re-propose A with QC(A, view 0). Every
    // validator accepts, precommits, and A commits at view 2.
    let proposal_a2 = signed_proposal(
        &domain,
        &validators,
        &keys,
        r2,
        block_a.clone(),
        Some(ref_a0),
        Some(tc1.certificate_id.clone()),
    );
    let all = [0, 1, 2, 3];
    for state in &mut states {
        *state = authorize_consensus_v2_prepare_vote(
            state,
            &domain,
            &validators,
            &proposal_a2,
            Some(&tc1),
            &graph,
            activation,
        )
        .expect("every validator accepts the re-proposal at view 2");
    }
    let prepare_a2 = qc(&domain, &validators, &keys, r2, prepare, &block_a, &all);
    for state in &mut states {
        *state = authorize_consensus_v2_precommit_vote(state, &domain, &validators, &prepare_a2)
            .unwrap();
    }
    let precommit_a2 = qc(&domain, &validators, &keys, r2, precommit, &block_a, &all);
    let commit = ConsensusV2Commit {
        schema: CONSENSUS_V2_COMMIT_SCHEMA.to_string(),
        proposal: proposal_a2,
        prior_qcs: vec![qc_a0],
        timeout_certificate: Some(tc1),
        prepare_qc: prepare_a2,
        precommit_qc: precommit_a2,
    };
    assert_eq!(
        verify_consensus_v2_commit(
            &domain,
            &validators,
            &commit,
            &ConsensusV2QcGraph::default(),
            activation,
        )
        .unwrap(),
        block_a
    );
}
