import AccountGovV1.Conformance
import AccountGovV1.Types
import AccountGovV1.StateMachine
import AccountGovV1.Safety

/-!
# Option D authorization audit

docs/specs/transparent-transaction-envelope.md §2 “Which key signs” and
§7 “Lean 4 and executable checks” separate root controls from everyday
spends. Check consent and independent keys on appointment, then current
epoch, next sequence and meter on spend. Valid traces preserve disjoint
epoch intervals. Revoked or mismatched epochs cannot authorize spending.

Signature validity is an input. The first appointment here is ML-DSA-87.
Guard edits and deposit witnesses extend the account projection, outside
ordinary transfers. The trace starts after appointment and compares guard,
meter and direct-deposit results, not envelope bytes or fee claims.

The entries below audit public results. The repository checker also
fingerprints private lemmas and restricts all declarations to the standard
axioms `propext`, `Classical.choice` and `Quot.sound`.
-/

namespace AccountGovV1.Verify

#print axioms AccountGovV1.Conformance.accepted_trace_exact

-- Structural Invariant & History Preservation
#print axioms AccountGovV1.initAccount_valid
#print axioms AccountGovV1.step_preserves_valid
#print axioms AccountGovV1.steps_preserves_valid

-- Epoch Monotonicity & Revocation / Rotation Exclusivity
#print axioms AccountGovV1.epoch_monotone_step
#print axioms AccountGovV1.epoch_monotone_steps
#print axioms AccountGovV1.epoch_strictly_monotone
#print axioms AccountGovV1.guard_edit_epoch_strictly_monotone
#print axioms AccountGovV1.revoked_epoch_cannot_authorize_tx
#print axioms AccountGovV1.superseded_epoch_permanently_invalid
#print axioms AccountGovV1.revocation_and_rotation_mutually_exclusive
#print axioms AccountGovV1.single_active_everyday_key_per_account

-- Root-Only Authority for Appointment, Guard Edits & Revocation
#print axioms AccountGovV1.appoint_requires_valid_root_signature_and_consent
#print axioms AccountGovV1.everyday_key_cannot_self_appoint
#print axioms AccountGovV1.fastpay_guard_edit_requires_root_authority
#print axioms AccountGovV1.everyday_key_cannot_edit_fastpay_guard
#print axioms AccountGovV1.revoke_requires_root_authority
#print axioms AccountGovV1.fastpay_guard_edit_effective_limit_spec

-- SpendingMeter Window Accounting & Cap Enforcement
#print axioms AccountGovV1.spending_meter_enforces_window_cap
#print axioms AccountGovV1.spending_meter_window_monotone
#print axioms AccountGovV1.spending_meter_rejects_invalid_height_or_rollback
#print axioms AccountGovV1.spending_meter_resets_on_new_window
#print axioms AccountGovV1.spending_meter_zero_debit_allowed
#print axioms AccountGovV1.checkEverydaySpend_enforces_window_cap

-- R1 Wrap-Boundary Deposit Witness & Direct Deposit Exclusivity
#print axioms AccountGovV1.guarded_deposit_requires_root_witness
#print axioms AccountGovV1.guarded_deposit_without_root_fails_closed
#print axioms AccountGovV1.unguarded_deposit_rejects_spurious_root_tail
#print axioms AccountGovV1.deposit_witness_dual_vs_recovery_exclusive

-- Sequence Monotonicity, Replay Impossibility & Root Address Immutability
#print axioms AccountGovV1.sequences_monotone_step
#print axioms AccountGovV1.sequences_monotone_steps
#print axioms AccountGovV1.sequence_monotonicity_prevents_replay
#print axioms AccountGovV1.root_address_binding_immutable_step
#print axioms AccountGovV1.root_address_binding_immutable

-- Epoch history helpers
#print axioms AccountGovV1.closeTail_length
#print axioms AccountGovV1.closeTail_append_singleton
#print axioms AccountGovV1.closeTail_of_allClosed
#print axioms AccountGovV1.allClosedBefore_mono
#print axioms AccountGovV1.allBoundsBefore_mono
#print axioms AccountGovV1.epochNumbers_closeTail
#print axioms AccountGovV1.epochNumbers_append_singleton
#print axioms AccountGovV1.keyEpoch_contains_shrink
#print axioms AccountGovV1.mem_closeTail_cases
#print axioms AccountGovV1.disjoint_closeTail
#print axioms AccountGovV1.disjoint_append_singleton
#print axioms AccountGovV1.filter_eq_nil_of_all_false
#print axioms AccountGovV1.disjoint_activeEpochsAt_le_one
#print axioms AccountGovV1.allClosed_openEpochs_nil
#print axioms AccountGovV1.openEpochs_append_singleton_open
#print axioms AccountGovV1.closeTail_allClosed_of_valid
#print axioms AccountGovV1.allBoundsBefore_closeTail_append

-- Root verification and action postconditions
#print axioms AccountGovV1.verifyRootEnvelope_ok_iff
#print axioms AccountGovV1.applyAppointEverydayKey_ok
#print axioms AccountGovV1.applyRevokeEverydayKey_ok
#print axioms AccountGovV1.applyEditFastPayGuard_ok
#print axioms AccountGovV1.applyCheckEverydaySpend_ok
#print axioms AccountGovV1.applyVerifyDepositWitness_ok
#print axioms AccountGovV1.applyVerifyDirectDeposit_ok

-- Meter postconditions
#print axioms AccountGovV1.spending_afterDebit_ok
#print axioms AccountGovV1.spending_afterDebit_preserves_limit

end AccountGovV1.Verify
