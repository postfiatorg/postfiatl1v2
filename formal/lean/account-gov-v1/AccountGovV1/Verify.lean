import AccountGovV1.Conformance
import AccountGovV1.Types
import AccountGovV1.StateMachine
import AccountGovV1.Safety

/-!
# Axiom Audit (`#print axioms`)

Verifies that the headline theorems in `AccountGovV1` depend ONLY on Lean's
standard foundational axioms (`propext`, `Classical.choice`, `Quot.sound`) —
zero `sorryAx`, zero custom `axiom`, zero `Lean.ofReduceBool` / `Lean.trustCompiler`.
(The repository gate `scripts/check-lean-formal-proofs` additionally audits all
user theorems and all package declarations.)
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

end AccountGovV1.Verify
