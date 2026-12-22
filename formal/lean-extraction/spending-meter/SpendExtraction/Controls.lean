import SpendExtraction.Limit

/-! Worked examples: every outcome of `after_debit` occurs, so no case of the theorem is empty. -/

namespace postfiat_types
open Aeneas Aeneas.Std Result root_accounts

/-- A meter with a limit of 100 and 60 already used in window 0. -/
def used60 : SpendingMeter := { limit := some 100#u64, window := 0#u64, used := 60#u128 }

/-- With windows 10 blocks wide, block 10 is still in window 0, and 40 more reaches the limit. -/
example : ∃ r, used60.after_debit 10#u64 10#u64 40#u128 = ok (.Ok r) ∧ r.used.val = 100 := by
  have h := after_debit_exact used60 10#u64 10#u64 40#u128
  simp [used60, prior, abs, AccountGovV1.SpendingMeter.afterDebit] at h ⊢
  rw [ite_eq_right (by scalar_tac)] at h
  obtain ⟨r, h1, _, _, h2⟩ := h
  exact ⟨r, h1, h2⟩

/-- One atom more is refused. -/
example : used60.after_debit 10#u64 10#u64 41#u128 = ok (.Err (toStr "guard_limit_exceeded")) := by
  have h := after_debit_exact used60 10#u64 10#u64 41#u128
  simp [used60, prior, abs, AccountGovV1.SpendingMeter.afterDebit] at h ⊢
  rwa [ite_eq_right (by scalar_tac)] at h

/-- Block 11 opens window 1, and the count starts again from zero. -/
example : ∃ r, used60.after_debit 11#u64 10#u64 100#u128 = ok (.Ok r) ∧ r.used.val = 100 := by
  have h := after_debit_exact used60 11#u64 10#u64 100#u128
  simp [used60, prior, abs, AccountGovV1.SpendingMeter.afterDebit] at h ⊢
  rw [ite_eq_right (by scalar_tac)] at h
  obtain ⟨r, h1, _, _, h2⟩ := h
  exact ⟨r, h1, h2⟩

/-- Height 0 is refused. -/
example : used60.after_debit 0#u64 10#u64 1#u128 = ok (.Err (toStr "bad_guard_height")) := by
  simpa using after_debit_exact used60 0#u64 10#u64 1#u128

/-- With no limit set, one atom past `u128::MAX` is refused by the Rust and accepted by the model. -/
example : (SpendingMeter.mk none 0#u64 340282366920938463463374607431768211455#u128).after_debit 1#u64 1#u64 1#u128
      = ok (.Err (toStr "guard_meter_overflow")) ∧
    ((abs (SpendingMeter.mk none 0#u64 340282366920938463463374607431768211455#u128)).afterDebit 1 1 1).isOk := by
  have h := after_debit_exact (SpendingMeter.mk none 0#u64 340282366920938463463374607431768211455#u128) 1#u64 1#u64 1#u128
  simp [prior, abs, AccountGovV1.SpendingMeter.afterDebit] at h ⊢
  rw [ite_eq_left (by scalar_tac)] at h
  exact ⟨h, rfl⟩

end postfiat_types
