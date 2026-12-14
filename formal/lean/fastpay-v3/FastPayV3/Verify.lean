import FastPayV3

/-!
# FastPay recovery audit

docs/specs/fast-lanes-v1.md §§2.1–2.4, 5.2, 6.3–6.6 and 10.

* Recovery v2 deduplicates by order digest. Cancellation needs attestations
  and no overlapping reveal. Cross-lane exclusion relies on honest vote
  locks in one committee. The Live counterexamples concern the older rules.
* Permanent redemption checks a live certificate at expiry and records
  execution height. It requires inclusion at or after activation and close, funding and fence
  capacity. Collection protects current effects and live claims. Reusing an
  ID requires a mint floor above retired versions.
* Compact expansion preserves the signed preimage under canonical encoding.
  The authority, guard and fee lemmas are conditional on the selected profile.
  Paid duplicate rejection is separate from unpriced reveal idempotence.
  The default node wrapper does not automatically enable exact quorum or pricing.
  The differential trace covers native transfers, not all policy combinations.

docs/specs/transparent-transaction-envelope.md §§1 and 8 distinguish owned input versions from ordered account sequences.
The model starts after envelope decoding.

The entries below audit public results. The repository checker also
fingerprints private lemmas and restricts all declarations to the standard
axioms `propext`, `Classical.choice` and `Quot.sound`.
-/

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

-- CompactRecovery: Height-gated compact recovery, Option D epoch authority & guards, fee floor
#print axioms FastPayV3.compactRecoveryActive_requires_root_profile
#print axioms FastPayV3.compactRecoveryActive_mono
#print axioms FastPayV3.activeProfileCaps_pre_activation
#print axioms FastPayV3.activeProfileCaps_post_activation
#print axioms FastPayV3.expectedQuorum_7_eq_5
#print axioms FastPayV3.expectedQuorum_25_eq_17
#print axioms FastPayV3.compact_reveal_exact_25v_64inputs
#print axioms FastPayV3.compact_cancel_exact_25v_64inputs
#print axioms FastPayV3.compact_size_bound_25v_64inputs_le_131072
#print axioms FastPayV3.compact_cancel_30v_exceeds_131072
#print axioms FastPayV3.compact_expand_roundtrip
#print axioms FastPayV3.compact_expand_injective_on_canonical
#print axioms FastPayV3.expand_compact_roundtrip
#print axioms FastPayV3.compact_expand_preserves_signed_preimage
#print axioms FastPayV3.compact_and_legacy_produce_identical_ledger_step
#print axioms FastPayV3.compact_rejected_below_activation_or_non_root_profile
#print axioms FastPayV3.certified_fastpay_settles_across_everyday_key_rotation
#print axioms FastPayV3.uncertified_vote_rejected_after_epoch_supersede
#print axioms FastPayV3.fastpay_guard_blocks_everyday_spend_above_limit
#print axioms FastPayV3.fastpay_guard_enabled_requires_root_approval
#print axioms FastPayV3.change_object_preserves_root_owner
#print axioms FastPayV3.fastpayMinimumFeeAtoms_pos
#print axioms FastPayV3.fastpayMinimumFeeAtoms_mono_bytes
#print axioms FastPayV3.fastpayMinimumFeeAtoms_mono_outputs
#print axioms FastPayV3.fastpayMinimumFeeAtoms_mono_bytes_outputs
#print axioms FastPayV3.fastpayMinimumFeeAtoms_net_new_object_surcharge
#print axioms FastPayV3.fastpayMinimumFeeAtoms_regression_vectors

-- Redemption, active collection and differential replay
#print axioms FastPayV3.before_activation_late_filing_rejected
#print axioms FastPayV3.redemption_effects
#print axioms FastPayV3.redemption_no_double_spend
#print axioms FastPayV3.permanent_redemption
#print axioms FastPayV3.busy_block_collects
#print axioms FastPayV3.busy_block_protects_direct
#print axioms FastPayV3.prune_keeps_current_decision
#print axioms FastPayV3.prune_retirement
#print axioms FastPayV3.retired_not_current
#print axioms FastPayV3.prune_blocks_replay
#print axioms FastPayV3.prune_preserves_live_reveal
#print axioms FastPayV3.prune_preserves_live_claim
#print axioms FastPayV3.Conformance.accepted_trace_exact
#print axioms FastPayV3.redeemed_decision_replay_rejected
#print axioms FastPayV3.prune_no_double_spend

-- StateMachine
#print axioms FastPayV3.aboveInputs_strict
#print axioms FastPayV3.mintVersion_above_retained
#print axioms FastPayV3.mintVersion_above_retired
#print axioms FastPayV3.admitted_reveal_guards
