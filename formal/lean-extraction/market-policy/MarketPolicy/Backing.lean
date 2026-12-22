import MarketPolicy.MulDiv
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open market_policy

theorem saturating_sub_val (x y : U128) : (core.num.U128.saturating_sub x y).val = x.val - y.val := by
  show (BitVec.ofNat 128 (Max.max 0 (x.val - y.val))).toNat = _
  have : x.val < 2 ^ 128 := by scalar_tac
  rw [BitVec.toNat_ofNat, Nat.mod_eq_of_lt (by omega)]; omega

/-- The real invariant check, for every input: exact comparison, or `Overflow` if either product
does not fit in `u128`. It never panics. -/
theorem invariant_exact (a s f u : U128) :
    post_mint_backing_invariant_holds_with_unit_scale a s f u =
      if U128.max < a.val * u.val ∨ U128.max < s.val * f.val then ok (.Err .Overflow)
      else ok (.Ok (decide (s.val * f.val ≤ a.val * u.val))) := by
  have h1 := U128.checked_mul_bv_spec a u
  have h2 := U128.checked_mul_bv_spec s f
  cases c1 : U128.checked_mul a u with
  | none =>
    rw [c1] at h1; simp only at h1
    simp [post_mint_backing_invariant_holds_with_unit_scale, c1, lift, core.option.Option.ok_or,
      core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual, h1]
  | some p =>
    rw [c1] at h1; obtain ⟨l1, v1, _⟩ := h1
    have n1 : ¬ U128.max < a.val * u.val := by omega
    cases c2 : U128.checked_mul s f with
    | none =>
      rw [c2] at h2; simp only at h2
      simp [post_mint_backing_invariant_holds_with_unit_scale, c1, c2, lift, core.option.Option.ok_or,
        core.result.Result.Insts.CoreOpsTry.branch,
        core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual, h2]
    | some q =>
      rw [c2] at h2; obtain ⟨l2, v2, _⟩ := h2
      have n2 : ¬ U128.max < s.val * f.val := by omega
      simp only [n1, n2, or_self, ite_false]
      simp [post_mint_backing_invariant_holds_with_unit_scale, c1, c2, lift, core.option.Option.ok_or,
        core.result.Result.Insts.CoreOpsTry.branch, ← v1, ← v2]

/-- The public wrapper is the same check at the default unit scale of 10^18. -/
theorem invariant_default_scale (a s f : U128) :
    post_mint_backing_invariant_holds a s f =
      post_mint_backing_invariant_holds_with_unit_scale a s f DEFAULT_UNIT_SCALE := rfl

/-- What `VaultSafeV1` reports, when it reports anything. -/
theorem capacity_values (a s f u : U128) (c : BackingCapacity)
    (h : compute_backing_capacity_with_rounding a s f u .VaultSafeV1 = ok (.Ok c)) :
    f.val ≠ 0 ∧ u.val ≠ 0 ∧ s.val * f.val ≤ c.backing_required_usd_e8.val * u.val ∧
    c.verified_capacity_remaining_atoms.val * f.val ≤
      (a.val - c.backing_required_usd_e8.val) * u.val := by
  by_cases hf : f.val = 0
  · have : f = 0#u128 := by scalar_tac
    simp [compute_backing_capacity_with_rounding, this] at h
  have hf' : ¬ f = 0#u128 := by scalar_tac
  by_cases hu : u.val = 0
  · have : u = 0#u128 := by scalar_tac
    simp [compute_backing_capacity_with_rounding, this, hf'] at h
  have hu' : ¬ u = 0#u128 := by scalar_tac
  have hc := mul_div_ceil_exact s f u
  simp only [hu, ite_false] at hc
  by_cases o1 : U128.max < s.val * f.val
  · simp only [o1, ite_true] at hc
    simp [compute_backing_capacity_with_rounding, hf', hu', RequirementRounding.requirement, hc,
      core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual] at h
  simp only [o1, ite_false] at hc
  obtain ⟨req, hr, hrv⟩ := hc
  have hd := mul_div_floor_exact (core.num.U128.saturating_sub a req) u f
  simp only [hf, ite_false, saturating_sub_val] at hd
  by_cases o2 : U128.max < (a.val - req.val) * u.val
  · simp only [o2, ite_true] at hd
    simp [compute_backing_capacity_with_rounding, hf', hu', RequirementRounding.requirement, hr, hd, lift,
      core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual] at h
  simp only [o2, ite_false] at hd
  obtain ⟨at', ha, hav⟩ := hd
  simp [compute_backing_capacity_with_rounding, hf', hu', RequirementRounding.requirement, hr, ha, lift,
    core.result.Result.Insts.CoreOpsTry.branch] at h
  subst h
  refine ⟨hf, hu, ?_, ?_⟩
  · show s.val * f.val ≤ req.val * u.val
    rw [hrv]
    have e := Nat.div_add_mod (s.val * f.val) u.val
    have l := Nat.mod_lt (s.val * f.val) (Nat.pos_of_ne_zero hu)
    split
    · nlinarith
    · nlinarith
  · show at'.val * f.val ≤ (a.val - req.val) * u.val
    rw [hav]; exact Nat.div_mul_le_self _ _

/-- **Main result, on the translated Rust.** If the vault-safe capacity function reports room for
`c` atoms, minting any non-zero amount up to `c` is never refused by the real invariant check as
under-backed: it answers `true`, or `Overflow` when `a * u` does not fit in `u128`. -/
theorem capacity_never_breaks_backing (a s f u s' : U128) (c : BackingCapacity)
    (h : compute_backing_capacity_with_rounding a s f u .VaultSafeV1 = ok (.Ok c))
    (hlo : s.val < s'.val) (hhi : s'.val ≤ s.val + c.verified_capacity_remaining_atoms.val) :
    post_mint_backing_invariant_holds_with_unit_scale a s' f u =
      if U128.max < a.val * u.val then ok (.Err .Overflow) else ok (.Ok true) := by
  obtain ⟨hf, hu, h1, h2⟩ := capacity_values a s f u c h
  have hpos : 0 < c.verified_capacity_remaining_atoms.val := by omega
  have hroom : c.backing_required_usd_e8.val < a.val := by
    by_contra hn
    have : a.val - c.backing_required_usd_e8.val = 0 := by omega
    rw [this, Nat.zero_mul] at h2
    have := Nat.mul_pos hpos (Nat.pos_of_ne_zero hf)
    omega
  have key : s'.val * f.val ≤ a.val * u.val := by
    have e : (a.val - c.backing_required_usd_e8.val) * u.val + c.backing_required_usd_e8.val * u.val
        = a.val * u.val := by rw [← Nat.add_mul]; congr 1; omega
    have m : s'.val * f.val ≤ (s.val + c.verified_capacity_remaining_atoms.val) * f.val :=
      Nat.mul_le_mul_right _ hhi
    rw [Nat.add_mul] at m
    omega
  rw [invariant_exact]
  by_cases o : U128.max < a.val * u.val
  · simp [o]
  · have : ¬ U128.max < s'.val * f.val := by omega
    simp [o, this, key]

end postfiat_execution
