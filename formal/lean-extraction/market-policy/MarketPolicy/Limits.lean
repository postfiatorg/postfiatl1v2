import MarketPolicy.Backing
open Aeneas Aeneas.Std Result
namespace postfiat_execution
open market_policy

theorem bps_val : BPS.val = 10000 := by simp [BPS]

theorem min_val (x y : U128) : (core.cmp.impls.OrdU128.min x y).val = min x.val y.val := by
  unfold core.cmp.impls.OrdU128.min
  split <;> scalar_tac

/-- `check_bps` accepts exactly the values up to 10,000. -/
theorem check_bps_exact (v : U128) :
    check_bps v = if 10000 < v.val then ok (.Err .InvalidBps) else ok (.Ok ()) := by
  have h : (v > BPS) ↔ 10000 < v.val := by
    rw [← bps_val]; exact Iff.rfl
  simp only [check_bps, h]

/-- `compute_nav_floor_with_unit_scale`, for every input. -/
theorem nav_floor_exact (a s b u : U128) :
    if 10000 < b.val then compute_nav_floor_with_unit_scale a s b u = ok (.Err .InvalidBps)
    else if s.val = 0 ∨ u.val = 0 then
      compute_nav_floor_with_unit_scale a s b u = ok (.Err .DivisionByZero)
    else if U128.max < a.val * u.val ∨ U128.max < a.val * u.val / s.val * b.val then
      compute_nav_floor_with_unit_scale a s b u = ok (.Err .Overflow)
    else ∃ n : NavFloor, compute_nav_floor_with_unit_scale a s b u = ok (.Ok n) ∧
      n.nav_per_unit_usd_e8.val = a.val * u.val / s.val ∧
      n.nav_floor_usd_e8.val = a.val * u.val / s.val * b.val / 10000 := by
  have hc := check_bps_exact b
  by_cases hb : 10000 < b.val
  · simp [hb, hc, compute_nav_floor_with_unit_scale, core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
  · simp only [hb, ite_false] at hc ⊢
    by_cases hs : s.val = 0
    · have hs' : s = 0#u128 := by scalar_tac
      simp [hs', hc, compute_nav_floor_with_unit_scale,
        core.result.Result.Insts.CoreOpsTry.branch]
    · have hs' : ¬ s = 0#u128 := by scalar_tac
      by_cases hu : u.val = 0
      · have hu' : u = 0#u128 := by scalar_tac
        simp [hs', hu', hc, compute_nav_floor_with_unit_scale,
          core.result.Result.Insts.CoreOpsTry.branch]
      · have hu' : ¬ u = 0#u128 := by scalar_tac
        simp only [hs, hu, or_self, ite_false]
        have h1 := mul_div_floor_exact a u s
        simp only [hs, ite_false] at h1
        by_cases o1 : U128.max < a.val * u.val
        · simp only [o1, ite_true, true_or] at h1 ⊢
          simp [hs', hu', hc, h1, compute_nav_floor_with_unit_scale,
            core.result.Result.Insts.CoreOpsTry.branch,
            core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
        · simp only [o1, ite_false, false_or] at h1 ⊢
          obtain ⟨q, hq, hqv⟩ := h1
          have h2 := mul_div_floor_exact q b BPS
          rw [bps_val, hqv] at h2
          simp only [show ¬ (10000 : Nat) = 0 by omega, ite_false] at h2
          by_cases o2 : U128.max < a.val * u.val / s.val * b.val
          · simp only [o2, ite_true] at h2 ⊢
            simp [hs', hu', hc, hq, h2, compute_nav_floor_with_unit_scale,
              core.result.Result.Insts.CoreOpsTry.branch,
              core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
          · simp only [o2, ite_false] at h2 ⊢
            obtain ⟨r, hr, hrv⟩ := h2
            exact ⟨⟨q, r⟩, by simp [hs', hu', hc, hq, hr, compute_nav_floor_with_unit_scale,
              core.result.Result.Insts.CoreOpsTry.branch], hqv, hrv⟩

/-- `compute_mint_cap`, for every input: the cap is the smallest of its five limits. -/
theorem mint_cap_exact (s p c : U128) (l : MintCapLimits) :
    if 10000 < p.val then compute_mint_cap s p c l = ok (.Err .InvalidBps)
    else if U128.max < s.val * p.val then compute_mint_cap s p c l = ok (.Err .Overflow)
    else ∃ m : MintCap, compute_mint_cap s p c l = ok (.Ok m) ∧
      m.market_response_mint_atoms.val = s.val * p.val / 10000 ∧
      m.mint_cap_atoms.val = min (min (min (min l.policy_max_mint_atoms.val c.val)
        (s.val * p.val / 10000)) l.venue_bid_depth_atoms.val) l.cooldown_mint_atoms.val := by
  have hc := check_bps_exact p
  by_cases hb : 10000 < p.val
  · simp [hb, hc, compute_mint_cap, core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
  · simp only [hb, ite_false] at hc ⊢
    have h1 := mul_div_floor_exact s p BPS
    rw [bps_val] at h1
    simp only [show ¬ (10000 : Nat) = 0 by omega, ite_false] at h1
    by_cases o1 : U128.max < s.val * p.val
    · simp only [o1, ite_true] at h1 ⊢
      simp [hc, h1, compute_mint_cap, core.result.Result.Insts.CoreOpsTry.branch,
        core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
    · simp only [o1, ite_false] at h1 ⊢
      obtain ⟨q, hq, hqv⟩ := h1
      exact ⟨⟨q, core.cmp.impls.OrdU128.min (core.cmp.impls.OrdU128.min
          (core.cmp.impls.OrdU128.min (core.cmp.impls.OrdU128.min l.policy_max_mint_atoms c) q)
          l.venue_bid_depth_atoms) l.cooldown_mint_atoms⟩,
        by simp [hc, hq, compute_mint_cap, lift, core.result.Result.Insts.CoreOpsTry.branch],
        hqv, by simp only [min_val, hqv]⟩

/-- **End to end.** Feed the vault-safe capacity into the mint cap: minting any non-zero amount up
to the cap is never refused by the real invariant check as under-backed. -/
theorem mint_cap_never_breaks_backing (a s f u p s' : U128) (l : MintCapLimits)
    (c : BackingCapacity) (m : MintCap)
    (h : compute_backing_capacity_with_rounding a s f u .VaultSafeV1 = ok (.Ok c))
    (hm : compute_mint_cap s p c.verified_capacity_remaining_atoms l = ok (.Ok m))
    (hlo : s.val < s'.val) (hhi : s'.val ≤ s.val + m.mint_cap_atoms.val) :
    post_mint_backing_invariant_holds_with_unit_scale a s' f u =
      if U128.max < a.val * u.val then ok (.Err .Overflow) else ok (.Ok true) := by
  have e := mint_cap_exact s p c.verified_capacity_remaining_atoms l
  rw [hm] at e
  split at e
  · simp at e
  · split at e
    · simp at e
    · obtain ⟨m', hm', _, hv⟩ := e
      have : m = m' := by simpa using hm'
      subst this
      exact capacity_never_breaks_backing a s f u s' c h hlo (by omega)

end postfiat_execution
