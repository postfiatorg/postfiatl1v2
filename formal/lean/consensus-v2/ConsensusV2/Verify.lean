import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants
import ConsensusV2.Safety
import ConsensusV2.ViewChangeLiveness
import ConsensusV2.BugHunt

/-!
# Axiom Audit (`#print axioms`)

Every major theorem in the Post Fiat Consensus v2 verification suite is audited below.
Only standard Lean 4 kernel axioms (`propext`, `Quot.sound`, `Classical.choice`, or none)
are permitted; zero `sorryAx` and zero custom `axiom`s.
-/

-- 1. Universal Quorum Intersection Theorems
#print axioms ConsensusV2.bft_quorum_eq_n_sub_f
#print axioms ConsensusV2.bft_quorum_plus_f_eq_n
#print axioms ConsensusV2.bft_quorum_intersection_arith
#print axioms ConsensusV2.bft_three_f_plus_one
#print axioms ConsensusV2.quorum_intersection_size
#print axioms ConsensusV2.quorum_intersection_honest
#print axioms ConsensusV2.bft_quorum_intersection_honest

-- 2. Per-Validator Safety Invariants, Monotonicity & No-Equivocation
#print axioms ConsensusV2.initialSafetyState_invariant
#print axioms ConsensusV2.authorizeTimeoutVote_spec
#print axioms ConsensusV2.applyPrepareVote_spec
#print axioms ConsensusV2.applyPrecommitVote_spec
#print axioms ConsensusV2.authorizePrepareVote_preserves_invariant
#print axioms ConsensusV2.authorizePrecommitVote_preserves_invariant
#print axioms ConsensusV2.honest_prepare_unique
#print axioms ConsensusV2.honest_precommit_unique
#print axioms ConsensusV2.honest_timeout_unique
#print axioms ConsensusV2.honest_precommit_before_later_prepare
#print axioms ConsensusV2.honest_locked_qc_origin

-- 3. System-Level BFT Safety & Cross-View Agreement
#print axioms ConsensusV2.same_view_prepare_qc_unique
#print axioms ConsensusV2.same_view_precommit_qc_unique
#print axioms ConsensusV2.cross_view_no_conflicting_prepare_qc
#print axioms ConsensusV2.bft_precommit_qc_agreement
#print axioms ConsensusV2.bft_commit_agreement

-- 4. View-Change Liveness, Spent-View & Re-Proposal Guards
#print axioms ConsensusV2.pre_fix_reproposal_burns_vote_lock
#print axioms ConsensusV2.fixed_proposer_preserves_vote_lock_on_mismatch
#print axioms ConsensusV2.fixed_proposer_preserves_vote_lock_on_spent_view
#print axioms ConsensusV2.view_change_prepare_liveness_with_high_qc
#print axioms ConsensusV2.view_change_prepare_liveness_without_high_qc
#print axioms ConsensusV2.view_change_precommit_liveness
#print axioms ConsensusV2.tc_high_qc_agrees_with_same_round_lock

-- 5. Active Bug Hunt Counterexamples & Fix Proofs
#print axioms ConsensusV2.bug1_both_prepare_qcs_valid
#print axioms ConsensusV2.bug1_every_quorum_deadlocks_highestTimeoutQc
#print axioms ConsensusV2.bug1_fixed_succeeds_every_quorum
#print axioms ConsensusV2.bug1_highestTimeoutQc_order_dependent
#print axioms ConsensusV2.bug2_timeout_then_precommit_same_view_allowed
#print axioms ConsensusV2.bug2_timeout_then_precommit_stalls_next_view
#print axioms ConsensusV2.bug2_strict_timeout_blocks_post_timeout_precommit
