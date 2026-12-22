import MarketPolicy.Generated
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open market_policy

/-- `mul_div_floor`, for every input: zero divisor, overflowing product, or the exact floor. -/
theorem mul_div_floor_exact (x y z : U128) :
    if z.val = 0 then mul_div_floor x y z = ok (.Err .DivisionByZero)
    else if U128.max < x.val * y.val then mul_div_floor x y z = ok (.Err .Overflow)
    else ∃ q : U128, mul_div_floor x y z = ok (.Ok q) ∧ q.val = x.val * y.val / z.val := by
  by_cases hz : z.val = 0
  · have : z = 0#u128 := by scalar_tac
    simp [mul_div_floor, this]
  · have hz' : ¬ z = 0#u128 := by scalar_tac
    have hm := U128.checked_mul_bv_spec x y
    cases hc : U128.checked_mul x y with
    | none =>
      rw [hc] at hm
      simp only at hm
      simp [hz, hm, mul_div_floor, hz', hc, lift, core.option.Option.ok_or,
        core.result.Result.Insts.CoreOpsTry.branch,
        core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
    | some p =>
      rw [hc] at hm
      obtain ⟨hle, hp, _⟩ := hm
      have hnot : ¬ U128.max < x.val * y.val := by omega
      obtain ⟨q, hq, hqv⟩ := UScalar.div_spec p hz
      refine by
        simp only [hz, hnot, ite_false]
        exact ⟨q, by simp [mul_div_floor, hz', hc, lift, core.option.Option.ok_or,
          core.result.Result.Insts.CoreOpsTry.branch, hq], by rw [hqv, hp]⟩

theorem rem_ok (p z : U128) (hz : ¬ z.val = 0) : ∃ r : U128, p % z = ok r ∧ r.val = p.val % z.val := by
  refine ⟨⟨p.bv.umod z.bv⟩, ?_, ?_⟩
  · show UScalar.rem p z = _
    simp [UScalar.rem, hz]
  · show (p.bv.umod z.bv).toNat = _
    simp

/-- `mul_div_ceil`, for every input. Its final `checked_add` can never overflow. -/
theorem mul_div_ceil_exact (x y z : U128) :
    if z.val = 0 then mul_div_ceil x y z = ok (.Err .DivisionByZero)
    else if U128.max < x.val * y.val then mul_div_ceil x y z = ok (.Err .Overflow)
    else ∃ q : U128, mul_div_ceil x y z = ok (.Ok q) ∧
      q.val = x.val * y.val / z.val + (if x.val * y.val % z.val = 0 then 0 else 1) := by
  by_cases hz : z.val = 0
  · have : z = 0#u128 := by scalar_tac
    simp [mul_div_ceil, this]
  · have hz' : ¬ z = 0#u128 := by scalar_tac
    have hm := U128.checked_mul_bv_spec x y
    cases hc : U128.checked_mul x y with
    | none =>
      rw [hc] at hm
      simp only at hm
      simp [hz, hm, mul_div_ceil, hz', hc, lift, core.option.Option.ok_or,
        core.result.Result.Insts.CoreOpsTry.branch,
        core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
    | some p =>
      rw [hc] at hm
      obtain ⟨hle, hp, _⟩ := hm
      have hnot : ¬ U128.max < x.val * y.val := by omega
      obtain ⟨q, hq, hqv⟩ := UScalar.div_spec p hz
      obtain ⟨r, hr, hrv⟩ := rem_ok p z hz
      simp only [hz, hnot, ite_false]
      by_cases h0 : r = 0#u128
      · have h0v : x.val * y.val % z.val = 0 := by rw [← hp, ← hrv, h0]; rfl
        exact ⟨q, by simp [mul_div_ceil, hz', hc, lift, core.option.Option.ok_or,
          core.result.Result.Insts.CoreOpsTry.branch, hq, hr, h0], by rw [hqv, hp]; simp [h0v]⟩
      · have h0v : ¬ x.val * y.val % z.val = 0 := by
          rw [← hp, ← hrv]; intro h; exact h0 (by scalar_tac)
        have hz2 : 2 ≤ z.val := by
          rcases Nat.lt_or_ge z.val 2 with h | h
          · exact absurd (by rw [show z.val = 1 by omega]; exact Nat.mod_one _) h0v
          · exact h
        have hqb : q.val + 1 ≤ U128.max := by
          have h1 : p.val / z.val ≤ p.val / 2 := Nat.div_le_div_left hz2 (by omega)
          have h2 : p.val ≤ U128.max := by omega
          have h3 : U128.max = 340282366920938463463374607431768211455 := by scalar_tac
          omega
        have ha := U128.checked_add_bv_spec q 1#u128
        cases hs : U128.checked_add q 1#u128 with
        | none => rw [hs] at ha; simp at ha; omega
        | some s =>
          rw [hs] at ha
          obtain ⟨_, hsv, _⟩ := ha
          exact ⟨s, by simp [mul_div_ceil, hz', hc, lift, core.option.Option.ok_or,
            core.result.Result.Insts.CoreOpsTry.branch, hq, hr, h0, hs],
            by simp [h0v, hsv, hqv, hp]⟩

end postfiat_execution
