import MarketPolicy.Backing
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open market_policy

theorem umax : U128.max = 340282366920938463463374607431768211455 := by scalar_tac

/-- Safe mode at the same inputs as the legacy example: 0 atoms of room (the exact figure is 1). -/
theorem safe_reports_zero : ∃ c, compute_backing_capacity_with_rounding 100000000#u128
    999999999999999999#u128 100000000#u128 1000000000000000000#u128 .VaultSafeV1 = ok (.Ok c) ∧
    c.verified_capacity_remaining_atoms.val = 0 := by
  have h1 := mul_div_ceil_exact 999999999999999999#u128 100000000#u128 1000000000000000000#u128
  simp [umax] at h1
  obtain ⟨r, hr, hv⟩ := h1
  have h2 := mul_div_floor_exact (core.num.U128.saturating_sub 100000000#u128 r) 1000000000000000000#u128 100000000#u128
  simp [umax, saturating_sub_val, hv] at h2
  obtain ⟨q, hq, hqv⟩ := h2
  refine ⟨_, by simp [compute_backing_capacity_with_rounding, RequirementRounding.requirement, hr, hq, lift,
    core.result.Result.Insts.CoreOpsTry.branch]; rfl, by simpa using hqv⟩

/-- Legacy mode, same inputs: 10^10 atoms of room reported. -/
theorem legacy_reports_1e10 : ∃ c, compute_backing_capacity_with_rounding 100000000#u128
    999999999999999999#u128 100000000#u128 1000000000000000000#u128 .Legacy = ok (.Ok c) ∧
    c.verified_capacity_remaining_atoms.val = 10000000000 := by
  have h1 := mul_div_floor_exact 999999999999999999#u128 100000000#u128 1000000000000000000#u128
  simp [umax] at h1
  obtain ⟨r, hr, hv⟩ := h1
  have h2 := mul_div_floor_exact (core.num.U128.saturating_sub 100000000#u128 r) 1000000000000000000#u128 100000000#u128
  simp [umax, saturating_sub_val, hv] at h2
  obtain ⟨q, hq, hqv⟩ := h2
  refine ⟨_, by simp [compute_backing_capacity_with_rounding, RequirementRounding.requirement, hr, hq, lift,
    core.result.Result.Insts.CoreOpsTry.branch]; rfl, by simpa using hqv⟩

/-- ... and minting 2 of them is refused by the invariant. -/
theorem legacy_two_refused : post_mint_backing_invariant_holds_with_unit_scale 100000000#u128
    1000000000000000001#u128 100000000#u128 1000000000000000000#u128 = ok (.Ok false) := by
  rw [invariant_exact]; simp [umax]

/-- Not vacuous. Safe mode with real room: $2.00 against 1.0 unit at a $1.00 floor leaves exactly 1.0 unit. -/
theorem safe_reports_one_unit : ∃ c, compute_backing_capacity_with_rounding 200000000#u128
    1000000000000000000#u128 100000000#u128 1000000000000000000#u128 .VaultSafeV1 = ok (.Ok c) ∧
    c.verified_capacity_remaining_atoms.val = 1000000000000000000 := by
  have h1 := mul_div_ceil_exact 1000000000000000000#u128 100000000#u128 1000000000000000000#u128
  simp [umax] at h1
  obtain ⟨r, hr, hv⟩ := h1
  have h2 := mul_div_floor_exact (core.num.U128.saturating_sub 200000000#u128 r) 1000000000000000000#u128 100000000#u128
  simp [umax, saturating_sub_val, hv] at h2
  obtain ⟨q, hq, hqv⟩ := h2
  refine ⟨_, by simp [compute_backing_capacity_with_rounding, RequirementRounding.requirement, hr, hq, lift,
    core.result.Result.Insts.CoreOpsTry.branch]; rfl, by simpa using hqv⟩
end postfiat_execution
