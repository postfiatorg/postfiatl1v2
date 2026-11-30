import FastPayV3

/-! ### Kernel Axiom Audit
    Every major theorem must depend ONLY on Lean 4's standard axioms
    (`propext`, `Classical.choice`, `Quot.sound`) — no unproven placeholders or custom axioms. -/

-- Quorum Intersection & Cross-Lane Exclusivity
#print axioms FastPayV3.expectedQuorum_bft_bound
#print axioms FastPayV3.quorum_intersection_honest
#print axioms FastPayV3.cross_lane_exclusivity
#print axioms FastPayV3.cross_lane_exclusivity_bft

-- Formal Bug Counterexamples (LIVE Rust Code)
#print axioms FastPayV3.live_multisubset_reveal_deadlock_6v
#print axioms FastPayV3.live_multisubset_reveal_deadlock_general
#print axioms FastPayV3.live_cross_lock_cancellation_exploit
#print axioms FastPayV3.live_capacity_check_before_dedup_bug

-- Value Conservation
#print axioms FastPayV3.wrapToOwned_conserves
#print axioms FastPayV3.applyOwnedTransfer_conserves
#print axioms FastPayV3.applyOwnedUnwrap_conserves
#print axioms FastPayV3.applyOwnedTransferCertV3_conserves
#print axioms FastPayV3.applyOwnedUnwrapCertV3_conserves
#print axioms FastPayV3.recordRecoveryRevealFixed_conserves
#print axioms FastPayV3.executeRecoveryDecisionFixed_conserves
#print axioms FastPayV3.stepFixed_conserves
#print axioms FastPayV3.traceFixed_conserves

-- Safety, Fence Exclusivity, Version Monotonicity, No Double-Spend
#print axioms FastPayV3.stepFixed_safety
#print axioms FastPayV3.fenced_persistent_step
#print axioms FastPayV3.traceFixed_safety
#print axioms FastPayV3.no_conflicting_fences_for_ref
#print axioms FastPayV3.fenced_blocks_transfer_cert
#print axioms FastPayV3.fenced_blocks_unwrap_cert
#print axioms FastPayV3.fenced_blocks_new_decision
#print axioms FastPayV3.confirmed_transfer_blocks_replay
#print axioms FastPayV3.cancelled_fence_advances_version

-- Recovery Liveness & Defense (FIXED Protocol)
#print axioms FastPayV3.fixed_reveal_idempotent_multisubset
#print axioms FastPayV3.fixed_reveal_batch_multisubset_invariant
#print axioms FastPayV3.fixed_recovery_confirm_liveness
#print axioms FastPayV3.fixed_recovery_cancel_liveness
#print axioms FastPayV3.fixed_blocks_cross_lock_cancellation
#print axioms FastPayV3.fixed_6v_multisubset_succeeds
#print axioms FastPayV3.fixed_6v_cross_lock_blocked
