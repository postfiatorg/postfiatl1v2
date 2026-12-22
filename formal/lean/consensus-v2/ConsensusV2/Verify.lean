import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.Governance
import ConsensusV2.StateMachine
import ConsensusV2.TimeoutQc
import ConsensusV2.Invariants
import ConsensusV2.Safety
import ConsensusV2.CompactVotes
import ConsensusV2.Conformance
import ConsensusV2.ViewChangeLiveness
import ConsensusV2.BugHunt

/-!
# Consensus v2 agreement and recovery audit

docs/architecture/finality.md “One Consensus v2 height” and “Safety argument
and verification boundary”, docs/specs/mempool-and-ordering-v1.md §§4.3–4.7, 6–7.

* Fresh Prepare, Precommit and Timeout must all exceed the timeout mark.
  A verified TC at or above a lone lock with no elected QC or a lower one
  can justify the exact next proposal. It does not erase the durable lock.
* At one height, authentic traces and 2q > n + f make every later TC
  intersect a committed quorum honestly. See timeout_covers_precommit and
  cross_view_no_conflicting_prepare_qc. This excludes the lone-lock case
  for a commit. The proof assumes neither Cobalt handoff nor network progress.
* Strict applies without a merge height or below it. From that height,
  MergeSameBlock chooses the least certificate ID at the maximum rank
  and rejects competing blocks there. Both rules agree whenever Strict succeeds.
  Compact agreement uses aligned targets. The V2 results below check the
  profile byte and decoder caps separately from V1 activation equivalence.

The entries below audit public results. The repository checker also
fingerprints private lemmas and restricts all declarations to the standard
axioms `propext`, `Classical.choice` and `Quot.sound`.
-/

-- Types.lean: Round and rank order basics
#print axioms ConsensusV2.Round.le_refl
#print axioms ConsensusV2.Round.le_trans
#print axioms ConsensusV2.Round.le_antisymm
#print axioms ConsensusV2.Round.lt_irrefl
#print axioms ConsensusV2.Round.lt_trans
#print axioms ConsensusV2.Round.lt_of_lt_of_le
#print axioms ConsensusV2.Round.lt_of_le_of_lt
#print axioms ConsensusV2.Round.le_of_lt
#print axioms ConsensusV2.Round.not_lt
#print axioms ConsensusV2.Round.not_le
#print axioms ConsensusV2.Round.le_total
#print axioms ConsensusV2.Round.lt_or_eq_of_le
#print axioms ConsensusV2.Round.same_height_lt_iff
#print axioms ConsensusV2.Round.same_height_le_iff
#print axioms ConsensusV2.qcRankLe_refl
#print axioms ConsensusV2.qcRankLe_of_lt
#print axioms ConsensusV2.qcRankLe_trans
#print axioms ConsensusV2.qcRankLe_not_lt

-- Quorum.lean: Quorum intersection (general, all n)
#print axioms ConsensusV2.bft_quorum_eq_n_sub_f
#print axioms ConsensusV2.bft_quorum_plus_f_eq_n
#print axioms ConsensusV2.bft_quorum_intersection_arith
#print axioms ConsensusV2.bft_three_f_plus_one
#print axioms ConsensusV2.bft_quorum_gt_f
#print axioms ConsensusV2.length_filter_add_not
#print axioms ConsensusV2.nodup_filter
#print axioms ConsensusV2.nodup_append_of_disjoint
#print axioms ConsensusV2.mem_erase_of_ne
#print axioms ConsensusV2.length_erase_of_mem
#print axioms ConsensusV2.nodup_subset_length_le
#print axioms ConsensusV2.nodup_disjoint_add_le
#print axioms ConsensusV2.intersection_length_ge
#print axioms ConsensusV2.exists_mem_not_mem_of_length_gt
#print axioms ConsensusV2.quorum_intersection_size
#print axioms ConsensusV2.quorum_intersection_honest
#print axioms ConsensusV2.quorum_has_honest
#print axioms ConsensusV2.bft_quorum_intersection_honest
#print axioms ConsensusV2.governance_limits
#print axioms ConsensusV2.governance_honest_overlap
#print axioms ConsensusV2.handoff_honest_overlap
#print axioms ConsensusV2.cover_budget
#print axioms ConsensusV2.handoff_examples

-- StateMachine.lean: State-machine helpers
#print axioms ConsensusV2.isStrictlyAscending_tail
#print axioms ConsensusV2.isStrictlyAscending_lt_of_mem
#print axioms ConsensusV2.nodup_of_isStrictlyAscending

-- TimeoutQc.lean: Timeout-QC rules: general theorems
#print axioms ConsensusV2.phase_eq_iff_toNat
#print axioms ConsensusV2.round_eq_iff
#print axioms ConsensusV2.qcRankLt_iff
#print axioms ConsensusV2.qcRankEq_iff
#print axioms ConsensusV2.qcRankLe_iff
#print axioms ConsensusV2.qcRankEq_refl
#print axioms ConsensusV2.qcRankEq_symm
#print axioms ConsensusV2.qcRankEq_trans
#print axioms ConsensusV2.qcRankEq_of_le_of_le
#print axioms ConsensusV2.qcRankLe_of_le_of_eq
#print axioms ConsensusV2.qcRankLe_of_eq
#print axioms ConsensusV2.qcRankLe_of_not_lt
#print axioms ConsensusV2.qcRankLe_of_lt_of_le
#print axioms ConsensusV2.not_qcRankEq_of_lt_of_le
#print axioms ConsensusV2.qcRankEq_of_le_of_le_of_eq
#print axioms ConsensusV2.qcRef_eq_of_rank_cert_block
#print axioms ConsensusV2.mem_reportedQcs
#print axioms ConsensusV2.highestTimeoutQcFixed_def
#print axioms ConsensusV2.highestTimeoutQc_def
#print axioms ConsensusV2.maxRankRef_none_iff
#print axioms ConsensusV2.maxRankRef_spec
#print axioms ConsensusV2.mergeStep_error
#print axioms ConsensusV2.mergeGo_error
#print axioms ConsensusV2.mergeGo_ok_spec
#print axioms ConsensusV2.mergeGo_ok_of_single_block
#print axioms ConsensusV2.highestTimeoutQcFixed_some_spec
#print axioms ConsensusV2.highestTimeoutQcFixed_none_iff
#print axioms ConsensusV2.highestTimeoutQcFixed_error_msg
#print axioms ConsensusV2.highestTimeoutQcFixed_ok_of_single_block
#print axioms ConsensusV2.highestTimeoutQcFixed_error_iff
#print axioms ConsensusV2.highestTimeoutQcFixed_eq_of_same_reported
#print axioms ConsensusV2.highestTimeoutQcFixed_perm
#print axioms ConsensusV2.strictGo_ok_spec
#print axioms ConsensusV2.highestTimeoutQcFixed_extends_strict
#print axioms ConsensusV2.highestTimeoutQcAtHeight_extends_strict
#print axioms ConsensusV2.highestTimeoutQcAtHeight_repairs_iff
#print axioms ConsensusV2.verifyTimeoutCertificate_highQc
#print axioms ConsensusV2.tc_high_qc_dominates_reported
#print axioms ConsensusV2.tc_high_qc_none_iff

-- Invariants.lean: Per-validator safety invariants (general)
#print axioms ConsensusV2.OptionRoundLe.refl
#print axioms ConsensusV2.OptionRoundLe.trans
#print axioms ConsensusV2.OptionQcRankLe.refl
#print axioms ConsensusV2.OptionQcRankLe.trans
#print axioms ConsensusV2.LockedQcMonotone.refl
#print axioms ConsensusV2.LockedQcMonotone.trans
#print axioms ConsensusV2.StateMonotone.refl
#print axioms ConsensusV2.StateMonotone.trans
#print axioms ConsensusV2.updateHighQc_ge_left
#print axioms ConsensusV2.updateHighQc_ge_right
#print axioms ConsensusV2.updateHighQc_prop
#print axioms ConsensusV2.requireMonotoneRound_ok_iff
#print axioms ConsensusV2.initialSafetyState_invariant
#print axioms ConsensusV2.authorizeTimeoutVote_spec
#print axioms ConsensusV2.applyPrepareVote_spec
#print axioms ConsensusV2.applyPrecommitVote_spec
#print axioms ConsensusV2.verifyProposal_validQc_spec
#print axioms ConsensusV2.authorizePrepareVote_preserves_invariant
#print axioms ConsensusV2.authorizePrecommitVote_preserves_invariant
#print axioms ConsensusV2.HonestStep.preserves
#print axioms ConsensusV2.trace_monotone_le
#print axioms ConsensusV2.trace_post_monotone_lt
#print axioms ConsensusV2.honest_prepare_unique
#print axioms ConsensusV2.honest_precommit_unique
#print axioms ConsensusV2.honest_timeout_unique
#print axioms ConsensusV2.honest_precommit_before_later_prepare
#print axioms ConsensusV2.honest_locked_qc_origin

-- Safety.lean: BFT safety with up to f Byzantine validators (general)
#print axioms ConsensusV2.checkQcVotes_spec
#print axioms ConsensusV2.verifyQC_spec
#print axioms ConsensusV2.same_view_prepare_qc_unique
#print axioms ConsensusV2.same_view_precommit_qc_unique
#print axioms ConsensusV2.timeout_covers_precommit
#print axioms ConsensusV2.cross_view_no_conflicting_prepare_qc
#print axioms ConsensusV2.precommit_qc_implies_prepare_qc
#print axioms ConsensusV2.bft_precommit_qc_agreement
#print axioms ConsensusV2.commitFromPrecommitQC_spec
#print axioms ConsensusV2.bft_commit_agreement
#print axioms ConsensusV2.verifyCommit_implies_commitFromPrecommitQC
#print axioms ConsensusV2.bft_verifyCommit_agreement
#print axioms ConsensusV2.systemExecution_nonvacuous_commit_f0
#print axioms ConsensusV2.systemExecution_nonvacuous_commit_f1

-- ViewChangeLiveness.lean: Proposer guards and single-validator view-change lemmas
#print axioms ConsensusV2.pre_fix_reproposal_burns_vote_lock
#print axioms ConsensusV2.fixed_proposer_preserves_vote_lock_on_mismatch
#print axioms ConsensusV2.fixed_proposer_preserves_vote_lock_on_spent_view
#print axioms ConsensusV2.prepare_vote_ok_if_lock_dominated
#print axioms ConsensusV2.prepare_vote_ok_if_unlocked
#print axioms ConsensusV2.precommit_vote_ok_after_prepare
#print axioms ConsensusV2.tc_high_qc_agrees_with_same_round_lock
#print axioms ConsensusV2.prepare_vote_ok_if_tc_reports_lock
#print axioms ConsensusV2.highestTimeoutQcFixed_ok_of_authentic_prepare_qcs
#print axioms ConsensusV2.verifyTimeoutCertificate_ok_of_authentic_votes

-- CompactVotes.lean: Compact vote codec, pre-verification refusals, activation equivalence, and BFT safety
#print axioms ConsensusV2.CompactVoteSetKind.fromTag_tag
#print axioms ConsensusV2.CompactVoteSetKind.tag_of_fromTag_eq_some
#print axioms ConsensusV2.SignatureScheme.fromTag_tag
#print axioms ConsensusV2.SignatureScheme.tag_of_fromTag_eq_some
#print axioms ConsensusV2.SignatureScheme.signatureLen_lt_u16
#print axioms ConsensusV2.u16FromBeBytes_toBeBytes
#print axioms ConsensusV2.u16ToBeBytes_fromBeBytes
#print axioms ConsensusV2.CompactVoteSet.encodedLen_eq
#print axioms ConsensusV2.CompactVoteSet.decode_encode_eq
#print axioms ConsensusV2.CompactVoteSet.encode_decode_eq
#print axioms ConsensusV2.CompactVoteSet.validate_spec
#print axioms ConsensusV2.CompactCommittee.checkCompact_spec
#print axioms ConsensusV2.compact_rejects_wrong_committee_root
#print axioms ConsensusV2.compact_rejects_duplicate_or_oob_position
#print axioms ConsensusV2.compact_rejects_duplicate_position
#print axioms ConsensusV2.compact_rejects_mismatched_scheme
#print axioms ConsensusV2.compact_rejects_wrong_kind
#print axioms ConsensusV2.compact_rejects_wrong_committee_size
#print axioms ConsensusV2.compact_rejects_below_quorum
#print axioms ConsensusV2.compact_rejects_wrong_signature_len
#print axioms ConsensusV2.compact_rejects_proposal_wrong_count
#print axioms ConsensusV2.compact_roundtrip_eq
#print axioms ConsensusV2.compact_activation_equivalence
#print axioms ConsensusV2.compact_activation_pre_gate
#print axioms ConsensusV2.compact_activation_rejects_legacy_after_gate
#print axioms ConsensusV2.verifyCompactCommit_implies_commitFromHeightGatedPrecommitQC
#print axioms ConsensusV2.bft_precommit_agreement_compact
#print axioms ConsensusV2.bft_commit_agreement_compact

-- BugHunt.lean: Findings 1 and 2 (examples on fixed inputs)
#print axioms ConsensusV2.bug1_both_prepare_qcs_valid
#print axioms ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc
#print axioms ConsensusV2.bug1_fixed_succeeds_every_quorum
#print axioms ConsensusV2.bug1_highestTimeoutQc_order_dependent
#print axioms ConsensusV2.timeout_blocks_signing
#print axioms ConsensusV2.bug2_timeout_blocks_precommit_and_allows_next_view
#print axioms ConsensusV2.restored_lone_lock_accepts_verified_timeout

-- Conformance.lean
#print axioms ConsensusV2.Conformance.guard_never_replaces_conflict
#print axioms ConsensusV2.Conformance.mark_without_file_refuses_retry
#print axioms ConsensusV2.Conformance.accepted_trace_exact

-- CompactVotes
#print axioms ConsensusV2.CompactVoteSet.decodeV2_encodeV2
#print axioms ConsensusV2.CompactVoteSet.decodeV2_cap
