use super::*;

fn proposal_and_qc(
    validators: &ConsensusV2ValidatorSet,
    keys: &[MlDsa65KeyPair],
    domain: &ConsensusV2Domain,
    round: ConsensusV2Round,
    block: &ConsensusV2BlockRef,
) -> (ConsensusV2Proposal, ConsensusV2QuorumCertificate) {
    let proposal = signed_proposal(domain, validators, keys, round, block.clone(), None, None);
    let qc = certify_consensus_v2_votes(
        domain,
        validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
        signed_votes(
            domain,
            validators,
            keys,
            round,
            ConsensusV2Phase::Prepare,
            Some(block.clone()),
        ),
    )
    .unwrap();
    (proposal, qc)
}

#[test]
fn every_phase_rejects_a_round_below_any_persisted_phase() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let old = ConsensusV2Round { height: 1, view: 0 };
    let newer = ConsensusV2Round { height: 1, view: 1 };
    let block = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .unwrap();
    let (proposal, old_qc) = proposal_and_qc(&validators, &keys, &domain, old, &block);
    let (_, new_qc) = proposal_and_qc(&validators, &keys, &domain, newer, &block);
    let mut graph = ConsensusV2QcGraph::default();
    graph
        .insert_verified(&domain, &validators, new_qc.clone())
        .unwrap();
    let initial = initial_consensus_v2_safety_state(&domain, 1).unwrap();
    let timeout = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        old,
        ConsensusV2Phase::Precommit,
        signed_timeout_votes(&domain, &validators, &keys, old, &[None, None, None]),
        &ConsensusV2QcGraph::default(),
        None,
    )
    .unwrap();
    let new_proposal = signed_proposal(
        &domain,
        &validators,
        &keys,
        newer,
        block,
        None,
        Some(timeout.certificate_id.clone()),
    );
    let prepared = authorize_consensus_v2_prepare_vote(
        &initial,
        &domain,
        &validators,
        &new_proposal,
        Some(&timeout),
        &graph,
        None,
    )
    .unwrap();
    let precommitted =
        authorize_consensus_v2_precommit_vote(&initial, &domain, &validators, &new_qc).unwrap();
    let timed_out =
        authorize_consensus_v2_timeout_vote(&initial, &domain, &validators, newer, None, &graph)
            .unwrap();
    for state in [prepared, precommitted, timed_out] {
        let serialized = serde_json::to_vec(&state).unwrap();
        let restarted: ConsensusV2SafetyState = serde_json::from_slice(&serialized).unwrap();
        assert!(authorize_consensus_v2_prepare_vote(
            &restarted,
            &domain,
            &validators,
            &proposal,
            None,
            &graph,
            None,
        )
        .is_err());
        assert!(
            authorize_consensus_v2_precommit_vote(&restarted, &domain, &validators, &old_qc,)
                .is_err()
        );
        assert!(authorize_consensus_v2_timeout_vote(
            &restarted,
            &domain,
            &validators,
            old,
            None,
            &graph,
        )
        .is_err());
        assert_eq!(serde_json::to_vec(&restarted).unwrap(), serialized);
    }
}

#[test]
fn same_view_phase_progression_and_historical_verification_remain_valid() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let block = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .unwrap();
    let (proposal, prepare_qc) = proposal_and_qc(&validators, &keys, &domain, round, &block);
    let mut graph = ConsensusV2QcGraph::default();
    graph
        .insert_verified(&domain, &validators, prepare_qc.clone())
        .unwrap();
    let initial = initial_consensus_v2_safety_state(&domain, 1).unwrap();

    // Forward progression prepare(r) -> precommit(r) -> timeout(r) succeeds.
    let prepared = authorize_consensus_v2_prepare_vote(
        &initial,
        &domain,
        &validators,
        &proposal,
        None,
        &graph,
        None,
    )
    .unwrap();
    let precommitted =
        authorize_consensus_v2_precommit_vote(&prepared, &domain, &validators, &prepare_qc)
            .expect("prepare(r) -> precommit(r) remains valid");
    assert_eq!(precommitted.highest_precommit_round, Some(round));
    // Backward progression precommit(r) -> prepare(r) is rejected (even if highest_prepare_round were absent).
    let precommitted_only =
        authorize_consensus_v2_precommit_vote(&initial, &domain, &validators, &prepare_qc).unwrap();
    let err = authorize_consensus_v2_prepare_vote(
        &precommitted_only,
        &domain,
        &validators,
        &proposal,
        None,
        &graph,
        None,
    )
    .expect_err("precommit(r) -> prepare(r) must be rejected");
    assert!(
        err.to_string().contains("durable cross-phase round"),
        "{err}"
    );

    let timed_out_after_precommit = authorize_consensus_v2_timeout_vote(
        &precommitted,
        &domain,
        &validators,
        round,
        precommitted.high_qc.as_ref(),
        &graph,
    )
    .expect("precommit(r) -> timeout(r) remains valid so stalled rounds stay live");
    assert_eq!(timed_out_after_precommit.highest_timeout_round, Some(round));

    // Forward progression prepare(r) -> timeout(r) succeeds, while timeout(r) -> precommit(r)
    // and timeout(r) -> prepare(r) are rejected by atomic view abort.
    let timed_out_after_prepare =
        authorize_consensus_v2_timeout_vote(&prepared, &domain, &validators, round, None, &graph)
            .expect("prepare(r) -> timeout(r) remains valid");
    assert_eq!(timed_out_after_prepare.highest_timeout_round, Some(round));
    let err = authorize_consensus_v2_precommit_vote(
        &timed_out_after_prepare,
        &domain,
        &validators,
        &prepare_qc,
    )
    .expect_err("timeout(r) -> precommit(r) must be rejected by atomic view abort");
    assert!(
        err.to_string().contains("durable cross-phase round"),
        "{err}"
    );

    let timed_out_only =
        authorize_consensus_v2_timeout_vote(&initial, &domain, &validators, round, None, &graph)
            .unwrap();
    let err = authorize_consensus_v2_prepare_vote(
        &timed_out_only,
        &domain,
        &validators,
        &proposal,
        None,
        &graph,
        None,
    )
    .expect_err("timeout(r) -> prepare(r) must be rejected by atomic view abort");
    assert!(
        err.to_string().contains("durable cross-phase round"),
        "{err}"
    );
    let err =
        authorize_consensus_v2_precommit_vote(&timed_out_only, &domain, &validators, &prepare_qc)
            .expect_err("timeout(r) -> precommit(r) must be rejected without prior prepare");
    assert!(
        err.to_string().contains("durable cross-phase round"),
        "{err}"
    );

    let precommit_qc = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Precommit,
        Some(block.clone()),
        signed_votes(
            &domain,
            &validators,
            &keys,
            round,
            ConsensusV2Phase::Precommit,
            Some(block.clone()),
        ),
    )
    .unwrap();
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
            None
        )
        .unwrap(),
        block,
    );
    let next_height = initial_consensus_v2_safety_state(&domain, 2).unwrap();
    assert!(next_height.highest_prepare_round.is_none());
    assert!(next_height.highest_precommit_round.is_none());
    assert!(next_height.highest_timeout_round.is_none());
}

#[test]
fn timeout_then_same_view_precommit_is_blocked_atomic_view_abort() {
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let r0 = ConsensusV2Round { height: 1, view: 0 };
    let r1 = ConsensusV2Round { height: 1, view: 1 };
    let block_a = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .unwrap();
    let block_b = consensus_v2_block_ref(
        &domain,
        1,
        "44".repeat(48),
        "55".repeat(48),
        "66".repeat(48),
    )
    .unwrap();
    let (proposal_a, prepare_qc_a) = proposal_and_qc(&validators, &keys, &domain, r0, &block_a);
    let mut graph = ConsensusV2QcGraph::default();
    graph
        .insert_verified(&domain, &validators, prepare_qc_a.clone())
        .unwrap();

    // Validator prepares block A at r0, then times out at r0 with high_qc = None.
    let initial = initial_consensus_v2_safety_state(&domain, 1).unwrap();
    let prepared = authorize_consensus_v2_prepare_vote(
        &initial,
        &domain,
        &validators,
        &proposal_a,
        None,
        &graph,
        None,
    )
    .unwrap();
    let timed_out =
        authorize_consensus_v2_timeout_vote(&prepared, &domain, &validators, r0, None, &graph)
            .unwrap();
    assert_eq!(timed_out.highest_timeout_round, Some(r0));
    assert!(timed_out.locked_qc.is_none());

    // Delayed prepare_qc for r0 arrives after timeout(r0, None): MUST be blocked.
    let err =
        authorize_consensus_v2_precommit_vote(&timed_out, &domain, &validators, &prepare_qc_a)
            .expect_err("timeout(r, None) -> precommit(r, prepare_qc) must be blocked");
    assert!(
        err.to_string().contains("durable cross-phase round"),
        "{err}"
    );

    // Because atomic view abort prevented a post-timeout lock at r0, the validator
    // remains unlocked and can immediately prepare and precommit a fresh block B at r1.
    let tc0 = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        r0,
        ConsensusV2Phase::Precommit,
        signed_timeout_votes(&domain, &validators, &keys, r0, &[None, None, None]),
        &graph,
        None,
    )
    .unwrap();
    let proposal_b = signed_proposal(
        &domain,
        &validators,
        &keys,
        r1,
        block_b.clone(),
        None,
        Some(tc0.certificate_id.clone()),
    );
    let prepared_r1 = authorize_consensus_v2_prepare_vote(
        &timed_out,
        &domain,
        &validators,
        &proposal_b,
        Some(&tc0),
        &graph,
        None,
    )
    .expect("unlocked validator advances to r1 cleanly");
    let (_, prepare_qc_b) = proposal_and_qc(&validators, &keys, &domain, r1, &block_b);
    let precommitted_r1 =
        authorize_consensus_v2_precommit_vote(&prepared_r1, &domain, &validators, &prepare_qc_b)
            .expect("validator precommits at r1");
    assert_eq!(precommitted_r1.highest_precommit_round, Some(r1));
}

#[test]
fn delayed_certificate_quorum_schedules_preserve_unique_commit_for_n4_and_n6() {
    // Exhaust all two-quorum memberships and fault sets for this specific
    // delayed-certificate schedule. This is a bounded state-machine model;
    // the node regression separately exercises signatures and disk state.
    let mut schedules = 0;
    for n in [4usize, 6] {
        let (validators, keys) = committee(n);
        let domain = domain(&validators);
        let q = validators.quorum;
        let f = (n - 1) / 3;
        let old = ConsensusV2Round { height: 1, view: 0 };
        let new = ConsensusV2Round { height: 1, view: 1 };
        let block_x = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "22".repeat(48),
            "33".repeat(48),
        )
        .unwrap();
        let block_y = consensus_v2_block_ref(
            &domain,
            1,
            "11".repeat(48),
            "44".repeat(48),
            "55".repeat(48),
        )
        .unwrap();
        let (proposal_x, qc_x) = proposal_and_qc(&validators, &keys, &domain, old, &block_x);
        let (proposal_y, qc_y) = proposal_and_qc(&validators, &keys, &domain, new, &block_y);
        let quorums: Vec<usize> = (0..1usize << n)
            .filter(|mask| mask.count_ones() as usize == q)
            .collect();
        let faults: Vec<usize> = (0..1usize << n)
            .filter(|mask| mask.count_ones() as usize <= f)
            .collect();
        for &x_signers in &quorums {
            for &y_signers in &quorums {
                for &faulty in &faults {
                    let initial = initial_consensus_v2_safety_state(&domain, 1).unwrap();
                    let mut states = vec![initial; n];
                    for (i, state) in states.iter_mut().enumerate() {
                        if x_signers & (1 << i) != 0 && faulty & (1 << i) == 0 {
                            *state =
                                apply_consensus_v2_prepare_vote_to_safety(state, &proposal_x, None)
                                    .unwrap();
                        }
                        if y_signers & (1 << i) != 0 && faulty & (1 << i) == 0 {
                            *state =
                                apply_consensus_v2_prepare_vote_to_safety(state, &proposal_y, None)
                                    .unwrap();
                        }
                    }
                    let mut old_precommits = faulty.count_ones() as usize;
                    for (i, state) in states.iter_mut().enumerate() {
                        if faulty & (1 << i) == 0 {
                            if let Ok(next) =
                                apply_consensus_v2_precommit_vote_to_safety(state, &qc_x)
                            {
                                old_precommits += 1;
                                *state = next;
                            }
                        }
                    }
                    assert!(
                        old_precommits < q,
                        "delayed X certificate reached a commit quorum"
                    );
                    let mut new_precommits = 0;
                    for (i, state) in states.iter_mut().enumerate() {
                        if y_signers & (1 << i) != 0 {
                            if faulty & (1 << i) == 0 {
                                *state = apply_consensus_v2_precommit_vote_to_safety(state, &qc_y)
                                    .unwrap();
                            }
                            new_precommits += 1;
                        }
                    }
                    assert_eq!(new_precommits, q);
                    schedules += 1;
                }
            }
        }
    }
    assert_eq!(schedules, 332);
}

#[test]
fn timeout_certificate_merges_distinct_signer_subset_prepare_qcs_for_same_block() {
    // Lean `bug1_every_quorum_deadlocks_highestTimeoutQc`: two prepare QCs for the same
    // (height, view, block) from signer subsets {v0,v1,v2} and {v0,v1,v3} have different
    // certificate IDs. An honest leader builds one QC per view, so two such QCs need one
    // faulty leader (within the fault budget) or a manual re-certification. When the
    // validators that time out hold both, the released rule refuses every timeout quorum
    // and the height cannot leave the view. From the merge activation height every quorum
    // certifies with the smaller certificate ID.
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let round = ConsensusV2Round { height: 1, view: 0 };
    let block = consensus_v2_block_ref(
        &domain,
        1,
        "aa".repeat(48),
        "bb".repeat(48),
        "cc".repeat(48),
    )
    .unwrap();
    let all_prepare_votes: Vec<ConsensusV2Vote> = validators
        .validators
        .iter()
        .zip(&keys)
        .map(|(validator, key)| {
            let mut vote = ConsensusV2Vote {
                schema: CONSENSUS_V2_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase: ConsensusV2Phase::Prepare,
                block: Some(block.clone()),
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
        .collect();
    let qc_subset_a = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
        vec![
            all_prepare_votes[0].clone(),
            all_prepare_votes[1].clone(),
            all_prepare_votes[2].clone(),
        ],
    )
    .unwrap();
    let qc_subset_b = certify_consensus_v2_votes(
        &domain,
        &validators,
        round,
        ConsensusV2Phase::Prepare,
        Some(block.clone()),
        vec![
            all_prepare_votes[0].clone(),
            all_prepare_votes[1].clone(),
            all_prepare_votes[3].clone(),
        ],
    )
    .unwrap();
    let ref_a = consensus_v2_qc_ref(&qc_subset_a).unwrap();
    let ref_b = consensus_v2_qc_ref(&qc_subset_b).unwrap();
    assert_eq!(ref_a.block, ref_b.block);
    assert_ne!(ref_a.certificate_id, ref_b.certificate_id);

    let mut graph = ConsensusV2QcGraph::default();
    graph
        .insert_verified(&domain, &validators, qc_subset_a)
        .unwrap();
    graph
        .insert_verified(&domain, &validators, qc_subset_b)
        .unwrap();

    // v0,v2 hold ref_a; v1,v3 hold ref_b.
    let per_validator_high_qcs = [
        Some(ref_a.clone()),
        Some(ref_b.clone()),
        Some(ref_a.clone()),
        Some(ref_b.clone()),
    ];
    let timeout_votes: Vec<ConsensusV2TimeoutVote> = validators
        .validators
        .iter()
        .zip(&keys)
        .enumerate()
        .map(|(index, (validator, key))| {
            let mut vote = ConsensusV2TimeoutVote {
                schema: CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
                domain: domain.clone(),
                round,
                phase: ConsensusV2Phase::Precommit,
                high_qc: per_validator_high_qcs[index].clone(),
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
        .collect();
    let expected_winner = if ref_a.certificate_id < ref_b.certificate_id {
        ref_a
    } else {
        ref_b
    };

    // Every 3-of-4 quorum AND the full 4-of-4 quorum must succeed with the same canonical high_qc.
    let quorums: [&[usize]; 5] = [
        &[0, 1, 2],
        &[0, 1, 3],
        &[0, 2, 3],
        &[1, 2, 3],
        &[0, 1, 2, 3],
    ];
    for subset in quorums {
        let votes: Vec<_> = subset.iter().map(|&i| timeout_votes[i].clone()).collect();
        assert!(certify_consensus_v2_timeouts(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Precommit,
            votes.clone(),
            &graph,
            None,
        )
        .is_err());
        let tc = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            round,
            ConsensusV2Phase::Precommit,
            votes,
            &graph,
            CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS,
        )
        .expect("same-block multi-subset QCs certify from the merge activation height");
        assert_eq!(tc.high_qc, Some(expected_winner.clone()));
    }
}

#[test]
fn highest_timeout_qc_is_order_independent_and_rejects_max_rank_block_conflict() {
    // Lean `bug1_highestTimeoutQc_order_dependent`: under the merged rule a strictly
    // higher-rank QC wins whichever validators hold the lower ones, and two distinct
    // blocks at the top rank are still refused. The released rule refuses the first
    // arrangement (it meets the two lower QCs first).
    let (validators, keys) = committee(4);
    let domain = domain(&validators);
    let r0 = ConsensusV2Round { height: 1, view: 0 };
    let r1 = ConsensusV2Round { height: 1, view: 1 };
    let block_a = consensus_v2_block_ref(
        &domain,
        1,
        "11".repeat(48),
        "22".repeat(48),
        "33".repeat(48),
    )
    .unwrap();
    let block_b = consensus_v2_block_ref(
        &domain,
        1,
        "44".repeat(48),
        "55".repeat(48),
        "66".repeat(48),
    )
    .unwrap();
    let (_, qc_low_a) = proposal_and_qc(&validators, &keys, &domain, r0, &block_a);
    let (_, qc_low_b) = proposal_and_qc(&validators, &keys, &domain, r0, &block_b);
    let (_, qc_high) = proposal_and_qc(&validators, &keys, &domain, r1, &block_a);
    let ref_low_a = consensus_v2_qc_ref(&qc_low_a).unwrap();
    let ref_low_b = consensus_v2_qc_ref(&qc_low_b).unwrap();
    let ref_high = consensus_v2_qc_ref(&qc_high).unwrap();

    let mut graph = ConsensusV2QcGraph::default();
    graph
        .insert_verified(&domain, &validators, qc_low_a)
        .unwrap();
    graph
        .insert_verified(&domain, &validators, qc_low_b)
        .unwrap();
    graph
        .insert_verified(&domain, &validators, qc_high)
        .unwrap();

    // Even when lower-rank QCs differ in block, the unique max-rank QC wins in any order.
    let votes_low_first = signed_timeout_votes(
        &domain,
        &validators,
        &keys,
        r1,
        &[
            Some(ref_low_a.clone()),
            Some(ref_low_b.clone()),
            Some(ref_high.clone()),
        ],
    );
    assert!(certify_consensus_v2_timeouts(
        &domain,
        &validators,
        r1,
        ConsensusV2Phase::Precommit,
        votes_low_first.clone(),
        &graph,
        None,
    )
    .is_err());
    let tc_low_first = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        r1,
        ConsensusV2Phase::Precommit,
        votes_low_first,
        &graph,
        CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS,
    )
    .expect("higher-rank QC overrides lower-rank pair regardless of order");
    assert_eq!(tc_low_first.high_qc, Some(ref_high.clone()));

    let votes_high_first = signed_timeout_votes(
        &domain,
        &validators,
        &keys,
        r1,
        &[
            Some(ref_high.clone()),
            Some(ref_low_a.clone()),
            Some(ref_low_b.clone()),
        ],
    );
    for activation in [None, CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS] {
        let tc_high_first = certify_consensus_v2_timeouts(
            &domain,
            &validators,
            r1,
            ConsensusV2Phase::Precommit,
            votes_high_first.clone(),
            &graph,
            activation,
        )
        .expect("higher-rank QC wins when listed first, under both rules");
        assert_eq!(tc_high_first.high_qc, Some(ref_high.clone()));
    }

    // Genuine distinct-block conflict AT the maximum rank MUST still error.
    let votes_conflict = signed_timeout_votes(
        &domain,
        &validators,
        &keys,
        r0,
        &[Some(ref_low_a), Some(ref_low_b), None],
    );
    for activation in [None, CONSENSUS_V2_TIMEOUT_QC_MERGE_FROM_GENESIS] {
        assert!(certify_consensus_v2_timeouts(
            &domain,
            &validators,
            r0,
            ConsensusV2Phase::Precommit,
            votes_conflict.clone(),
            &graph,
            activation,
        )
        .is_err());
    }
}
