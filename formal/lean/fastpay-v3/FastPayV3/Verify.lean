import FastPayV3

/-! ### Kernel axiom audit

Every theorem in the package, by file. Each must depend only on Lean's standard axioms
(`propext`, `Classical.choice`, `Quot.sound`). Every theorem name is also listed in `lean-check.toml`. -/

-- Quorum: Quorum arithmetic and intersection (model)
#print axioms FastPayV3.expectedQuorum_bft_bound
#print axioms FastPayV3.expectedQuorum_6_eq_5
#print axioms FastPayV3.expectedQuorum_4_eq_3
#print axioms FastPayV3.nodup_subset_length_le
#print axioms FastPayV3.quorum_intersection_honest
#print axioms FastPayV3.hasDupValidatorIds_false_iff_nodup
#print axioms FastPayV3.verifyCertificateV3_validVoters
#print axioms FastPayV3.cross_lane_exclusivity
#print axioms FastPayV3.cross_lane_exclusivity_bft

-- Bugs: Counter-examples on the historical model (Bugs 1, 2, 3)
#print axioms FastPayV3.live_multisubset_reveal_deadlock_general
#print axioms FastPayV3.live_multisubset_reveal_deadlock_6v
#print axioms FastPayV3.live_cross_lock_cancellation_exploit
#print axioms FastPayV3.live_capacity_check_before_dedup_bug

-- FixedSpec: Outcome lemmas for the fixed model
#print axioms FastPayV3.mem_of_mem_dedupBy
#print axioms FastPayV3.eq_nil_of_dedupBy_eq_nil
#print axioms FastPayV3.recordRecoveryRevealFixed_frame
#print axioms FastPayV3.executeRecoveryDecisionFixed_cases

-- Conservation: Value conservation (model; also holds for the historical rules)
#print axioms FastPayV3.sumOwnedObjects_append
#print axioms FastPayV3.debitAccount_sum
#print axioms FastPayV3.creditAccount_sum
#print axioms FastPayV3.extractObject_sum
#print axioms FastPayV3.consumeInputs_sum
#print axioms FastPayV3.buildOutputsAux_sum
#print axioms FastPayV3.advanceObjectVersions_sum
#print axioms FastPayV3.wrapToOwned_conserves
#print axioms FastPayV3.applyOwnedTransfer_conserves
#print axioms FastPayV3.applyOwnedUnwrap_conserves
#print axioms FastPayV3.applyOwnedTransferCertV3At_conserves
#print axioms FastPayV3.applyOwnedTransferCertV3_conserves
#print axioms FastPayV3.applyOwnedUnwrapCertV3At_conserves
#print axioms FastPayV3.applyOwnedUnwrapCertV3_conserves
#print axioms FastPayV3.recordRecoveryRevealFixed_conserves
#print axioms FastPayV3.executeRecoveryDecisionFixed_conserves
#print axioms FastPayV3.stepFixed_conserves
#print axioms FastPayV3.traceFixed_conserves
#print axioms FastPayV3.recordRecoveryRevealLive_conserves
#print axioms FastPayV3.executeRecoveryDecisionLive_conserves

-- Safety: Fence invariants (model; also hold for the historical rules)
#print axioms FastPayV3.isRefFenced_iff
#print axioms FastPayV3.inputsOverlap_iff
#print axioms FastPayV3.ensureInputsUnfenced_ok_iff
#print axioms FastPayV3.fencesPairwiseDisjoint_append_one
#print axioms FastPayV3.extractObject_mem_and_subset
#print axioms FastPayV3.extractObject_preserves_nodup_and_removes
#print axioms FastPayV3.consumeInputs_spec
#print axioms FastPayV3.buildOutputsAux_fresh_and_nodup
#print axioms FastPayV3.advanceObjectVersions_preserves_ids
#print axioms FastPayV3.advanceObjectVersions_mono
#print axioms FastPayV3.eq_of_mem_nodup_id
#print axioms FastPayV3.consumeInputs_inputs_mem
#print axioms FastPayV3.applyOwnedTransferCertV3At_safety
#print axioms FastPayV3.applyOwnedUnwrapCertV3At_safety
#print axioms FastPayV3.stepFixed_safety
#print axioms FastPayV3.fenced_persistent_step
#print axioms FastPayV3.traceFixed_fences_append_only
#print axioms FastPayV3.traceFixed_safety
#print axioms FastPayV3.no_conflicting_fences_for_ref
#print axioms FastPayV3.fenced_blocks_transfer_cert
#print axioms FastPayV3.fenced_blocks_unwrap_cert
#print axioms FastPayV3.fenced_blocks_new_decision
#print axioms FastPayV3.confirmed_transfer_blocks_replay
#print axioms FastPayV3.cancelled_fence_advances_version

-- Liveness: Fixed model: deduplication, confirmation and cancellation liveness
#print axioms FastPayV3.fixed_reveal_idempotent_multisubset
#print axioms FastPayV3.revealBatchFixed_idempotent_tail
#print axioms FastPayV3.fixed_reveal_batch_multisubset_invariant
#print axioms FastPayV3.fixed_recovery_confirm_liveness
#print axioms FastPayV3.fixed_recovery_cancel_liveness
#print axioms FastPayV3.fixed_blocks_cross_lock_cancellation
#print axioms FastPayV3.fixed_6v_multisubset_succeeds
#print axioms FastPayV3.fixed_6v_cross_lock_blocked

-- Attestation: Fixed model: cancel attestations, a certified payment cannot be cancelled
#print axioms FastPayV3.verifyCancelAttestations_spec
#print axioms FastPayV3.cancel_attestations_exclude_conflicting_certificate
#print axioms FastPayV3.applyOwnedTransferCertV3At_fence
#print axioms FastPayV3.applyOwnedUnwrapCertV3At_fence
#print axioms FastPayV3.executeRecoveryDecisionFixed_new_cancel
#print axioms FastPayV3.certified_payment_cannot_be_cancelled
#print axioms FastPayV3.certified_payment_cannot_be_cancelled_bft
#print axioms FastPayV3.wrapToOwned_fences
#print axioms FastPayV3.stepFixed_preserves_cancelsRespect
#print axioms FastPayV3.traceFixed_certified_payment_never_cancelled
#print axioms FastPayV3.live_cross_lock_cancel_before_reveal_window
#print axioms FastPayV3.fixed_refuses_unattested_shadow_cancel
#print axioms FastPayV3.fixed_refuses_reviewer_cross_lock_cancel
#print axioms FastPayV3.honest_vote_attest_lock_is_satisfiable
