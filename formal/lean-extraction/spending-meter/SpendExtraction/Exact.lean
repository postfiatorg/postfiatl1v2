import SpendExtraction.Funs
import AccountGovV1.Types

/-!
One debit. `AccountGovV1` is `formal/lean/account-gov-v1`, imported unedited. `SpendingMeter.after_debit` is the
translated Rust.
-/

open Aeneas Aeneas.Std Result
namespace postfiat_types
open root_accounts

/-- Read a Rust meter as the hand-written model's meter. -/
def abs (m : SpendingMeter) : AccountGovV1.SpendingMeter :=
  { limit := m.limit.map (·.val), window := m.window.val, used := m.used.val }

/-- What is carried over from the current window. -/
def prior (m : SpendingMeter) (h w : U64) : Nat :=
  if m.window.val = (h.val - 1) / w.val then m.used.val else 0

/-- Every meter, height, width and debit: `after_debit` refuses a bad height, then a `u128` overflow, and otherwise
    does what the model does. It never panics. The overflow case is the one the model leaves out. -/
theorem after_debit_exact (m : SpendingMeter) (h w : U64) (d : U128) :
    if h.val = 0 ∨ w.val = 0 ∨ (h.val - 1) / w.val < m.window.val then
      SpendingMeter.after_debit m h w d = ok (.Err (toStr "bad_guard_height"))
    else if U128.max < prior m h w + d.val then
      SpendingMeter.after_debit m h w d = ok (.Err (toStr "guard_meter_overflow"))
    else match (abs m).afterDebit h.val w.val d.val with
      | .error _ => SpendingMeter.after_debit m h w d = ok (.Err (toStr "guard_limit_exceeded"))
      | .ok n => ∃ r, SpendingMeter.after_debit m h w d = ok (.Ok r) ∧ abs r = n := by
  have hs := U64.checked_sub_bv_spec h 1#u64
  cases ha : U64.checked_sub h 1#u64 with
  | none =>
    rw [ha] at hs
    have h0 : h.val = 0 := by simp at hs; scalar_tac
    simp [h0, SpendingMeter.after_debit, ha, lift, core.option.Option.and_then, core.option.Option.ok_or,
      core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
  | some a =>
    rw [ha] at hs
    obtain ⟨h1, hav, _⟩ := hs
    have h0 : ¬ h.val = 0 := by scalar_tac
    have hav' : a.val = h.val - 1 := by simpa using hav
    have hd := U64.checked_div_bv_spec a w
    cases hb : U64.checked_div a w with
    | none =>
      rw [hb] at hd
      simp only at hd
      simp [hd, SpendingMeter.after_debit, ha, hb, lift, core.option.Option.and_then, core.option.Option.ok_or,
        SpendingMeter.after_debit.closure.Insts.CoreOpsFunctionFnOnceTupleU64OptionU64.call_once,
        core.result.Result.Insts.CoreOpsTry.branch,
        core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
    | some win =>
      rw [hb] at hd
      obtain ⟨hw, hwv, _⟩ := hd
      rw [hav'] at hwv
      by_cases hback : win.val < m.window.val
      · simp [h0, hw, ← hwv, hback, SpendingMeter.after_debit, ha, hb, lift, core.option.Option.and_then,
          core.option.Option.ok_or,
          SpendingMeter.after_debit.closure.Insts.CoreOpsFunctionFnOnceTupleU64OptionU64.call_once,
          core.result.Result.Insts.CoreOpsTry.branch]
      · obtain ⟨p, hp, hpv⟩ : ∃ p : U128, (if m.window = win then (ok m.used : Result U128) else ok 0#u128) = ok p
            ∧ p.val = prior m h w := by
          by_cases he : m.window = win
          · exact ⟨m.used, by simp [he], by simp [prior, ← hwv, he]⟩
          · have : ¬ m.window.val = win.val := by scalar_tac
            exact ⟨0#u128, by simp [he], by simp [prior, ← hwv, this]⟩
        have hadd := U128.checked_add_bv_spec p d
        cases hc : U128.checked_add p d with
        | none =>
          rw [hc] at hadd
          have hov : U128.max < prior m h w + d.val := by rw [← hpv]; simpa using hadd
          simp [h0, hw, ← hwv, hback, hov, SpendingMeter.after_debit, ha, hb, hp, hc, lift,
            core.option.Option.and_then, core.option.Option.ok_or,
            SpendingMeter.after_debit.closure.Insts.CoreOpsFunctionFnOnceTupleU64OptionU64.call_once,
            core.result.Result.Insts.CoreOpsTry.branch,
            core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
        | some u =>
          rw [hc] at hadd
          obtain ⟨hle, huv, _⟩ := hadd
          have hov : ¬ U128.max < prior m h w + d.val := by rw [← hpv]; omega
          have hrun : SpendingMeter.after_debit m h w d =
              (do let b ← core.option.Option.is_some_and
                    SpendingMeter.after_debit.closure_1.Insts.CoreOpsFunctionFnOnceTupleU64Bool m.limit u
                  if b then
                    if d != 0#u128 then ok (.Err (toStr "guard_limit_exceeded"))
                    else ok (.Ok { m with window := win, used := u })
                  else ok (.Ok { m with window := win, used := u })) := by
            simp [SpendingMeter.after_debit, ha, hb, hback, hp, hc, lift,
              core.option.Option.and_then, core.option.Option.ok_or,
              SpendingMeter.after_debit.closure.Insts.CoreOpsFunctionFnOnceTupleU64OptionU64.call_once,
              core.result.Result.Insts.CoreOpsTry.branch]
          have hguard : ¬ (h.val = 0 ∨ w.val = 0 ∨ (h.val - 1) / w.val < m.window.val) := by
            rw [← hwv]; simp [h0, hw, hback]
          simp only [hguard, hov, ite_false]
          rw [hrun]
          have hu : u.val = prior m h w + d.val := by rw [huv, hpv]
          have hd0 : d = 0#u128 ↔ d.val = 0 := by constructor <;> intro hh <;> scalar_tac
          have hnlt : ¬ (h.val - 1) / w.val < m.window.val := by rw [← hwv]; exact hback
          have hused : (if m.window.val = (h.val - 1) / w.val then m.used.val else 0) + d.val = u.val := by
            rw [hu]; rfl
          cases hl : m.limit with
          | none =>
            simp [abs, hl, AccountGovV1.SpendingMeter.afterDebit, core.option.Option.is_some_and, h0, hw, hnlt,
              hused, hwv]
          | some L =>
            by_cases hx : L.val < u.val <;> by_cases hz : d.val = 0
            all_goals
              first
              | (have hz' := hd0.mpr hz
                 simp [hz] at hused
                 simp [abs, hl, AccountGovV1.SpendingMeter.afterDebit, core.option.Option.is_some_and, h0, hw, hnlt,
                   hused, hwv, hx, hz', lift,
                   SpendingMeter.after_debit.closure_1.Insts.CoreOpsFunctionFnOnceTupleU64Bool.call_once])
              | simp [abs, hl, AccountGovV1.SpendingMeter.afterDebit, core.option.Option.is_some_and, h0, hw, hnlt,
                  hused, hwv, hx, hz, lift,
                  SpendingMeter.after_debit.closure_1.Insts.CoreOpsFunctionFnOnceTupleU64Bool.call_once]

end postfiat_types
