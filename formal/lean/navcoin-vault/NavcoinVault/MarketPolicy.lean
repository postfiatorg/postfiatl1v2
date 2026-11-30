import NavcoinVault.Arithmetic

/-!
# Post Fiat NAVCoin `market_policy.rs` Solvency, Capacity & Rounding Theorems

Formalizes `crates/execution/src/market_policy.rs` (lines 413–818) and the
primary-market subscribe/redeem pricing formulas from
`crates/execution/src/nav_vault_asset_execution.rs` (lines 195–252, 4422–4513,
4833–4854, 5263–5284, 5474–5495).

Key proven results:
1. `computeNavFloor_satisfies_backing_invariant`:
   `compute_nav_floor_with_unit_scale` ALWAYS yields a `nav_floor_usd_e8`
   satisfying `post_mint_backing_invariant_holds_with_unit_scale`.
2. **REAL BUG PROVEN** (`computeBackingCapacity_floor_violates_invariant_default_scale`
   and `computeBackingCapacity_floor_violates_invariant_general`):
   Because `compute_backing_capacity_with_unit_scale` (`market_policy.rs:471`)
   computes `backing_required_usd_e8 = mul_div_floor(supply, nav_floor, unit_scale)`
   using FLOOR instead of CEIL, minting `delta ≤ verified_capacity_remaining_atoms`
   CAN violate `post_mint_backing_invariant_holds` — even at `DEFAULT_UNIT_SCALE = 10^18`
   and `$1.00` NAV floor, overshooting by nearly `10^10` atoms!
3. **EXACT SLACK BOUND & PROVABLY SOUND FIXES**:
   - `computeBackingCapacity_floor_bounded_overshoot`: the overshoot of the
     current Rust implementation is strictly less than 1 `usd_e8` unit (`< (A+1)*U`).
   - `computeBackingCapacity_floor_exact_when_divisible`: when `unit_scale ∣ supply * nav_floor`,
     the invariant holds exactly.
   - `computeBackingCapacityCeil_preserves_invariant`: replacing `mul_div_floor` with
     `mul_div_ceil` at `market_policy.rs:471` unconditionally preserves
     `post_mint_backing_invariant_holds`.
   - `computeBackingCapacityExact_sound_and_maximal`: `(A * U - S * F) / F` is both
     sound and exact/maximal.
4. **PRIMARY MARKET VAULT-FAVORABLE ROUNDING & SPLIT-REDEMPTION EXPLOIT**:
   - `primary_roundtrip_single_order_vault_favorable`: single-order subscribe-then-redeem
     of `amount` atoms at identical NAV and `issue_bps ≥ redeem_bps` can never extract profit.
   - **REAL BUG PROVEN** (`primary_split_redemption_par_extracts_profit` &
     `primary_split_redemption_drains_principal_reserve_even_with_spread`):
     because `pftl_uniswap_v2_base_value` (`nav_vault_asset_execution.rs:4505`) uses CEIL
     on BOTH subscribe and redeem, splitting a redemption into `k` small orders can:
     (a) directly extract profit at allowed par multipliers (`issue = redeem = 10_000`), and
     (b) drain `settlement_reserve_atoms` (principal NAV reserve) into spread even when
         `redeem_multiplier_bps < 10_000`!
   - `primary_split_redemption_fixed_with_floor_base_value`: using `mulDivFloor` for
     redemption `base_value` makes ANY finite split redemption vault-favorable for both
     settlement payout AND principal reserve accounting.
-/

namespace NavcoinVault

/-! ## Data Structures Matching `market_policy.rs` -/

structure NavFloor where
  navPerUnitUsdE8 : Nat
  navFloorUsdE8 : Nat
  deriving Repr, DecidableEq

structure BackingCapacity where
  backingRequiredUsdE8 : Nat
  verifiedCapacityRemainingUsdE8 : Nat
  verifiedCapacityRemainingAtoms : Nat
  deriving Repr, DecidableEq

structure ReserveDeployLimits where
  availableAlignmentReserveUsdE8 : Nat
  venuePolicyCapUsdE8 : Nat
  depthLimitedCapUsdE8 : Nat
  cooldownLimitedCapUsdE8 : Nat
  deriving Repr, DecidableEq

structure ReserveDeployCap where
  responseCapUsdE8 : Nat
  reserveDeployCapUsdE8 : Nat
  deriving Repr, DecidableEq

structure MintCapLimits where
  policyMaxMintAtoms : Nat
  venueBidDepthAtoms : Nat
  cooldownMintAtoms : Nat
  deriving Repr, DecidableEq

structure MintCap where
  marketResponseMintAtoms : Nat
  mintCapAtoms : Nat
  deriving Repr, DecidableEq

/-! ## Exact Definitions Matching `market_policy.rs:413-818` -/

/-- Exact `compute_nav_floor_with_unit_scale` (`market_policy.rs:426-446`). -/
def computeNavFloorWithUnitScale
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms floorFactorBps unitScale : Nat) :
    Option NavFloor := do
  let _ ← checkBps floorFactorBps
  if validGlobalSupplyAtoms == 0 || unitScale == 0 then
    none
  else
    let navPerUnit ← mulDivFloor verifiedNetAssetsUsdE8 unitScale validGlobalSupplyAtoms
    let navFloor ← mulDivFloor navPerUnit floorFactorBps BPS
    some { navPerUnitUsdE8 := navPerUnit, navFloorUsdE8 := navFloor }

/-- Exact `compute_nav_floor` (`market_policy.rs:413-424`). -/
def computeNavFloor
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms floorFactorBps : Nat) :
    Option NavFloor :=
  computeNavFloorWithUnitScale
    verifiedNetAssetsUsdE8 validGlobalSupplyAtoms floorFactorBps DEFAULT_UNIT_SCALE

/-- Exact `compute_backing_capacity_with_unit_scale` (`market_policy.rs:461-484`).
    NOTE: line 471 uses `mul_div_floor` for `backing_required_usd_e8`! -/
def computeBackingCapacityWithUnitScale
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms navFloorUsdE8 unitScale : Nat) :
    Option BackingCapacity := do
  if navFloorUsdE8 == 0 || unitScale == 0 then
    none
  else
    let backingRequired ← mulDivFloor validGlobalSupplyAtoms navFloorUsdE8 unitScale
    let remUsd := verifiedNetAssetsUsdE8 - backingRequired
    let remAtoms ← mulDivFloor remUsd unitScale navFloorUsdE8
    some {
      backingRequiredUsdE8 := backingRequired
      verifiedCapacityRemainingUsdE8 := remUsd
      verifiedCapacityRemainingAtoms := remAtoms
    }

/-- Exact `compute_backing_capacity` (`market_policy.rs:448-459`). -/
def computeBackingCapacity
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms navFloorUsdE8 : Nat) :
    Option BackingCapacity :=
  computeBackingCapacityWithUnitScale
    verifiedNetAssetsUsdE8 validGlobalSupplyAtoms navFloorUsdE8 DEFAULT_UNIT_SCALE

/-- Fixed version using `mulDivCeil` for `backing_required_usd_e8`. -/
def computeBackingCapacityCeilWithUnitScale
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms navFloorUsdE8 unitScale : Nat) :
    Option BackingCapacity := do
  if navFloorUsdE8 == 0 || unitScale == 0 then
    none
  else
    let backingRequired ← mulDivCeil validGlobalSupplyAtoms navFloorUsdE8 unitScale
    let remUsd := verifiedNetAssetsUsdE8 - backingRequired
    let remAtoms ← mulDivFloor remUsd unitScale navFloorUsdE8
    some {
      backingRequiredUsdE8 := backingRequired
      verifiedCapacityRemainingUsdE8 := remUsd
      verifiedCapacityRemainingAtoms := remAtoms
    }

/-- Exact maximal capacity `(A * U - S * F) / F`. -/
def computeBackingCapacityExactAtoms
    (verifiedNetAssetsUsdE8 validGlobalSupplyAtoms navFloorUsdE8 unitScale : Nat) :
    Option Nat :=
  if navFloorUsdE8 == 0 || unitScale == 0 then
    none
  else
    let lhs := verifiedNetAssetsUsdE8 * unitScale
    let rhs := validGlobalSupplyAtoms * navFloorUsdE8
    some ((lhs - rhs) / navFloorUsdE8)

/-- Exact `post_mint_backing_invariant_holds_with_unit_scale` (`market_policy.rs:499-512`). -/
def postMintBackingInvariantHoldsWithUnitScale
    (verifiedNetAssetsAfterUsdE8 validGlobalSupplyAfterAtoms navFloorUsdE8 unitScale : Nat) :
    Bool :=
  decide (verifiedNetAssetsAfterUsdE8 * unitScale ≥ validGlobalSupplyAfterAtoms * navFloorUsdE8)

/-- Exact `post_mint_backing_invariant_holds` (`market_policy.rs:486-497`). -/
def postMintBackingInvariantHolds
    (verifiedNetAssetsAfterUsdE8 validGlobalSupplyAfterAtoms navFloorUsdE8 : Nat) :
    Bool :=
  postMintBackingInvariantHoldsWithUnitScale
    verifiedNetAssetsAfterUsdE8 validGlobalSupplyAfterAtoms navFloorUsdE8 DEFAULT_UNIT_SCALE

/-- Exact `compute_discount_boundary` (`market_policy.rs:514-520`). -/
def computeDiscountBoundary (navFloorUsdE8 discountTriggerBps : Nat) : Option Nat := do
  let _ ← checkBps discountTriggerBps
  mulDivFloor navFloorUsdE8 (BPS - discountTriggerBps) BPS

/-- Exact `compute_premium_boundary` (`market_policy.rs:522-528`). -/
def computePremiumBoundary (navFloorUsdE8 premiumTriggerBps : Nat) : Option Nat := do
  let _ ← checkBps premiumTriggerBps
  mulDivFloor navFloorUsdE8 (BPS + premiumTriggerBps) BPS

/-- Exact `compute_reserve_deploy_cap` (`market_policy.rs:778-796`). -/
def computeReserveDeployCap
    (fundedAlignmentReserveUsdE8 discountResponseBps : Nat)
    (limits : ReserveDeployLimits) : Option ReserveDeployCap := do
  let _ ← checkBps discountResponseBps
  let responseCap ← mulDivFloor fundedAlignmentReserveUsdE8 discountResponseBps BPS
  let cap :=
    min
      (min
        (min (min limits.availableAlignmentReserveUsdE8 limits.venuePolicyCapUsdE8) responseCap)
        limits.depthLimitedCapUsdE8)
      limits.cooldownLimitedCapUsdE8
  some { responseCapUsdE8 := responseCap, reserveDeployCapUsdE8 := cap }

/-- Exact `compute_mint_cap` (`market_policy.rs:798-817`). -/
def computeMintCap
    (validGlobalSupplyAtoms premiumResponseBps verifiedCapacityRemainingAtoms : Nat)
    (limits : MintCapLimits) : Option MintCap := do
  let _ ← checkBps premiumResponseBps
  let marketResponse ← mulDivFloor validGlobalSupplyAtoms premiumResponseBps BPS
  let cap :=
    min
      (min
        (min (min limits.policyMaxMintAtoms verifiedCapacityRemainingAtoms) marketResponse)
        limits.venueBidDepthAtoms)
      limits.cooldownMintAtoms
  some { marketResponseMintAtoms := marketResponse, mintCapAtoms := cap }

/-! ## Solvency Theorems for `computeNavFloor` and `computeBackingCapacity` -/

/-- Theorem 1: `compute_nav_floor_with_unit_scale` ALWAYS produces a `nav_floor`
    satisfying `post_mint_backing_invariant_holds_with_unit_scale` and `navFloor ≤ navPerUnit`. -/
theorem computeNavFloor_satisfies_backing_invariant
    {netAssets supply floorFactorBps unitScale : Nat} {nf : NavFloor}
    (h : computeNavFloorWithUnitScale netAssets supply floorFactorBps unitScale = some nf) :
    nf.navFloorUsdE8 ≤ nf.navPerUnitUsdE8 ∧
    postMintBackingInvariantHoldsWithUnitScale netAssets supply nf.navFloorUsdE8 unitScale = true := by
  unfold computeNavFloorWithUnitScale checkBps at h
  by_cases hbps : floorFactorBps ≤ BPS
  · simp only [hbps, ↓reduceIte, bind, Option.bind] at h
    by_cases hz : (supply == 0 || unitScale == 0) = true
    · simp [hz] at h
    · simp only [hz, Bool.false_eq_true, ↓reduceIte] at h
      have hsupply_pos : supply > 0 := by
        cases supply with
        | zero => simp at hz
        | succ _ => omega
      have hunit_pos : unitScale > 0 := by
        cases unitScale with
        | zero => simp at hz
        | succ _ => omega
      have hne_s : (supply == 0) = false := by
        cases hs : (supply == 0)
        · rfl
        · have : supply = 0 := by simpa using hs
          omega
      have hne_bps : (BPS == 0) = false := by decide
      simp only [mulDivFloor, hne_s, hne_bps, Bool.false_eq_true, ↓reduceIte,
        Option.some.injEq] at h
      subst h
      dsimp only
      have hbps_pos : BPS > 0 := by decide
      have hfloor_le : mulDivFloorNat (mulDivFloorNat netAssets unitScale supply) floorFactorBps BPS ≤
          mulDivFloorNat netAssets unitScale supply := by
        have h1 := (mulDivFloorNat_spec (mulDivFloorNat netAssets unitScale supply) floorFactorBps BPS hbps_pos).1
        have h2 : mulDivFloorNat netAssets unitScale supply * floorFactorBps ≤
            mulDivFloorNat netAssets unitScale supply * BPS :=
          Nat.mul_le_mul_left _ hbps
        have h3 : mulDivFloorNat (mulDivFloorNat netAssets unitScale supply) floorFactorBps BPS * BPS ≤
            mulDivFloorNat netAssets unitScale supply * BPS := Nat.le_trans h1 h2
        exact Nat.le_of_mul_le_mul_right h3 hbps_pos
      have hnav_spec := (mulDivFloorNat_spec netAssets unitScale supply hsupply_pos).1
      have hprod_le : supply * mulDivFloorNat (mulDivFloorNat netAssets unitScale supply) floorFactorBps BPS ≤
          netAssets * unitScale := by
        have hstep1 : supply * mulDivFloorNat (mulDivFloorNat netAssets unitScale supply) floorFactorBps BPS ≤
            supply * mulDivFloorNat netAssets unitScale supply :=
          Nat.mul_le_mul_left supply hfloor_le
        rw [Nat.mul_comm supply (mulDivFloorNat netAssets unitScale supply)] at hstep1
        exact Nat.le_trans hstep1 hnav_spec
      refine ⟨hfloor_le, ?_⟩
      unfold postMintBackingInvariantHoldsWithUnitScale
      simp [hprod_le]
  · simp [hbps] at h

/-- Theorem 2 (REAL BUG COUNTEREXAMPLE at `DEFAULT_UNIT_SCALE = 10^18`, `$1.00` NAV floor):
    `compute_backing_capacity` (`market_policy.rs:470-478`) uses `mul_div_floor` for
    `backing_required_usd_e8`. Starting from a valid state (`A = $1.00`, `S = 10^18 - 1`,
    `nav_floor = $1.00`), it reports `verified_capacity_remaining_atoms = 10_000_000_000`,
    even though minting just `2` atoms (or `10_000_000_000` atoms) VIOLATES
    `post_mint_backing_invariant_holds`! -/
theorem computeBackingCapacity_floor_violates_invariant_default_scale :
    let A := 100_000_000
    let S := DEFAULT_UNIT_SCALE - 1
    let F := 100_000_000
    postMintBackingInvariantHolds A S F = true ∧
    ∃ cap,
      computeBackingCapacity A S F = some cap ∧
      cap.backingRequiredUsdE8 = 99_999_999 ∧
      cap.verifiedCapacityRemainingUsdE8 = 1 ∧
      cap.verifiedCapacityRemainingAtoms = 10_000_000_000 ∧
      postMintBackingInvariantHolds A (S + cap.verifiedCapacityRemainingAtoms) F = false ∧
      postMintBackingInvariantHolds A (S + 2) F = false := by
  refine ⟨by decide, ⟨99_999_999, 1, 10_000_000_000⟩, ?_⟩
  refine ⟨by decide, rfl, rfl, rfl, by decide, by decide⟩

/-- Theorem 3 (General structural characterization of when `mul_div_floor` breaks the invariant):
    Whenever `U > 0`, `0 < F ≤ U`, `A * U ≥ S * F`, `(S * F) % U ≠ 0`, and
    `A * U < S * F + U` (i.e. less than 1 `usd_e8` of true slack), the floor-based
    `computeBackingCapacityWithUnitScale` ALWAYS reports a `verifiedCapacityRemainingAtoms`
    whose mint violates `postMintBackingInvariantHoldsWithUnitScale`! -/
theorem computeBackingCapacity_floor_violates_invariant_general
    {A S F U : Nat} {cap : BackingCapacity}
    (hF : F > 0) (hU : U > 0) (hFU : F ≤ U)
    (hinit : A * U ≥ S * F)
    (hrem : (S * F) % U ≠ 0)
    (hcap : computeBackingCapacityWithUnitScale A S F U = some cap) :
    cap.verifiedCapacityRemainingAtoms > 0 ∧
    (A * U < S * F + (U / F) * F →
      postMintBackingInvariantHoldsWithUnitScale A (S + cap.verifiedCapacityRemainingAtoms) F U = false) := by
  unfold computeBackingCapacityWithUnitScale at hcap
  have hF0 : (F == 0) = false := by
    cases hf : (F == 0)
    · rfl
    · have : F = 0 := by simpa using hf
      omega
  have hU0 : (U == 0) = false := by
    cases hu : (U == 0)
    · rfl
    · have : U = 0 := by simpa using hu
      omega
  simp only [hF0, hU0, Bool.or_false, Bool.false_eq_true, ↓reduceIte, bind, Option.bind,
    mulDivFloor, Option.some.injEq] at hcap
  subst hcap
  dsimp only
  have hdiv := Nat.div_add_mod (S * F) U
  have hmod_lt := Nat.mod_lt (S * F) hU
  have hreq_lt : mulDivFloorNat S F U < A := by
    unfold mulDivFloorNat
    have hnot : ¬ (A ≤ (S * F) / U) := by
      intro h1
      have h2 : A * U ≤ ((S * F) / U) * U := Nat.mul_le_mul_right U h1
      rw [Nat.mul_comm U ((S * F) / U)] at hdiv
      omega
    exact Nat.lt_of_not_ge hnot
  have hremUsd_pos : A - mulDivFloorNat S F U ≥ 1 := by omega
  have hremAtoms_ge : mulDivFloorNat (A - mulDivFloorNat S F U) U F ≥ U / F := by
    have hmono := mulDivFloorNat_mono_left (y := U) (z := F) hremUsd_pos
    simpa [mulDivFloorNat] using hmono
  have hUF_pos : U / F ≥ 1 := by
    have h1 : 1 * F ≤ U := by omega
    exact (Nat.le_div_iff_mul_le hF).2 h1
  constructor
  · omega
  · intro hslack
    unfold postMintBackingInvariantHoldsWithUnitScale
    have hgt : (S + mulDivFloorNat (A - mulDivFloorNat S F U) U F) * F > A * U := by
      have hmul : (U / F) * F ≤ mulDivFloorNat (A - mulDivFloorNat S F U) U F * F :=
        Nat.mul_le_mul_right F hremAtoms_ge
      rw [Nat.add_mul]
      omega
    simp only [decide_eq_false_iff_not]
    omega

/-- Theorem 4 (Exactness when divisible): If `unit_scale ∣ supply * nav_floor`,
    the current `computeBackingCapacityWithUnitScale` preserves `postMintBackingInvariantHoldsWithUnitScale`. -/
theorem computeBackingCapacity_floor_exact_when_divisible
    {A S F U delta : Nat} {cap : BackingCapacity}
    (hcap : computeBackingCapacityWithUnitScale A S F U = some cap)
    (hinit : postMintBackingInvariantHoldsWithUnitScale A S F U = true)
    (hdiv : (S * F) % U = 0)
    (hdelta : delta ≤ cap.verifiedCapacityRemainingAtoms) :
    postMintBackingInvariantHoldsWithUnitScale A (S + delta) F U = true := by
  unfold computeBackingCapacityWithUnitScale at hcap
  by_cases hz : (F == 0 || U == 0) = true
  · simp [hz] at hcap
  · simp only [hz, Bool.false_eq_true, ↓reduceIte, bind, Option.bind] at hcap
    have hF : F > 0 := by
      cases F with
      | zero => simp at hz
      | succ _ => omega
    have hU : U > 0 := by
      cases U with
      | zero => simp at hz
      | succ _ => omega
    have hF0 : (F == 0) = false := beq_false_of_ne (by omega)
    have hU0 : (U == 0) = false := beq_false_of_ne (by omega)
    simp only [mulDivFloor, hF0, hU0, Bool.false_eq_true, ↓reduceIte,
      Option.some.injEq] at hcap
    subst hcap
    dsimp only at hdelta
    unfold postMintBackingInvariantHoldsWithUnitScale at hinit ⊢
    have hinit' : A * U ≥ S * F := by simpa using hinit
    have hreq_eq : mulDivFloorNat S F U * U = S * F := by
      unfold mulDivFloorNat
      have hd := Nat.div_add_mod (S * F) U
      rw [hdiv, Nat.add_zero, Nat.mul_comm] at hd
      exact hd
    have hreq_le : mulDivFloorNat S F U ≤ A := by
      apply Nat.le_of_mul_le_mul_right _ hU
      omega
    have hdelta_mul : delta * F ≤ (A - mulDivFloorNat S F U) * U := by
      have h1 : delta * F ≤ mulDivFloorNat (A - mulDivFloorNat S F U) U F * F :=
        Nat.mul_le_mul_right F hdelta
      have h2 := (mulDivFloorNat_spec (A - mulDivFloorNat S F U) U F hF).1
      exact Nat.le_trans h1 h2
    have hsub_mul : (A - mulDivFloorNat S F U) * U + mulDivFloorNat S F U * U = A * U := by
      rw [← Nat.add_mul, Nat.sub_add_cancel hreq_le]
    have hgoal : (S + delta) * F ≤ A * U := by
      rw [Nat.add_mul]
      omega
    simp [hgoal]

/-- Theorem 5 (Tight Overshoot Bound of Current Rust Code):
    Even when `U ∤ S * F`, the overshoot from `mul_div_floor` in
    `compute_backing_capacity_with_unit_scale` is ALWAYS strictly less than `1` `usd_e8` unit:
    `(S + delta) * F < (A + 1) * U`. -/
theorem computeBackingCapacity_floor_bounded_overshoot
    {A S F U delta : Nat} {cap : BackingCapacity}
    (hcap : computeBackingCapacityWithUnitScale A S F U = some cap)
    (hinit : postMintBackingInvariantHoldsWithUnitScale A S F U = true)
    (hdelta : delta ≤ cap.verifiedCapacityRemainingAtoms) :
    (S + delta) * F < (A + 1) * U := by
  unfold computeBackingCapacityWithUnitScale at hcap
  by_cases hz : (F == 0 || U == 0) = true
  · simp [hz] at hcap
  · simp only [hz, Bool.false_eq_true, ↓reduceIte, bind, Option.bind] at hcap
    have hF : F > 0 := by
      cases F with
      | zero => simp at hz
      | succ _ => omega
    have hU : U > 0 := by
      cases U with
      | zero => simp at hz
      | succ _ => omega
    have hF0 : (F == 0) = false := beq_false_of_ne (by omega)
    have hU0 : (U == 0) = false := beq_false_of_ne (by omega)
    simp only [mulDivFloor, hF0, hU0, Bool.false_eq_true, ↓reduceIte,
      Option.some.injEq] at hcap
    subst hcap
    dsimp only at hdelta
    unfold postMintBackingInvariantHoldsWithUnitScale at hinit
    have hinit' : A * U ≥ S * F := by simpa using hinit
    have ⟨hreq_le_prod, hprod_lt⟩ := mulDivFloorNat_spec S F U hU
    have hreq_le_A : mulDivFloorNat S F U ≤ A := by
      apply Nat.le_of_mul_le_mul_right _ hU
      omega
    have hdelta_mul : delta * F ≤ (A - mulDivFloorNat S F U) * U := by
      have h1 : delta * F ≤ mulDivFloorNat (A - mulDivFloorNat S F U) U F * F :=
        Nat.mul_le_mul_right F hdelta
      have h2 := (mulDivFloorNat_spec (A - mulDivFloorNat S F U) U F hF).1
      exact Nat.le_trans h1 h2
    have hsub_mul : (A - mulDivFloorNat S F U) * U + mulDivFloorNat S F U * U = A * U := by
      rw [← Nat.add_mul, Nat.sub_add_cancel hreq_le_A]
    rw [Nat.add_mul, Nat.one_mul] at hprod_lt
    rw [Nat.add_mul, Nat.add_mul, Nat.one_mul]
    omega

/-- Theorem 6 (PROVABLY SOUND FIX — `mul_div_ceil`):
    Replacing `mul_div_floor` with `mul_div_ceil` for `backing_required_usd_e8`
    unconditionally preserves `postMintBackingInvariantHoldsWithUnitScale` for ALL inputs! -/
theorem computeBackingCapacityCeil_preserves_invariant
    {A S F U delta : Nat} {cap : BackingCapacity}
    (hcap : computeBackingCapacityCeilWithUnitScale A S F U = some cap)
    (hinit : postMintBackingInvariantHoldsWithUnitScale A S F U = true)
    (hdelta : delta ≤ cap.verifiedCapacityRemainingAtoms) :
    postMintBackingInvariantHoldsWithUnitScale A (S + delta) F U = true := by
  unfold computeBackingCapacityCeilWithUnitScale at hcap
  by_cases hz : (F == 0 || U == 0) = true
  · simp [hz] at hcap
  · simp only [hz, Bool.false_eq_true, ↓reduceIte, bind, Option.bind] at hcap
    have hF : F > 0 := by
      cases F with
      | zero => simp at hz
      | succ _ => omega
    have hU : U > 0 := by
      cases U with
      | zero => simp at hz
      | succ _ => omega
    have hF0 : (F == 0) = false := beq_false_of_ne (by omega)
    have hU0 : (U == 0) = false := beq_false_of_ne (by omega)
    simp only [mulDivCeil, mulDivFloor, hF0, hU0, Bool.false_eq_true, ↓reduceIte,
      Option.some.injEq] at hcap
    subst hcap
    dsimp only at hdelta
    unfold postMintBackingInvariantHoldsWithUnitScale at hinit ⊢
    have hinit' : A * U ≥ S * F := by simpa using hinit
    have hceil_ge : S * F ≤ mulDivCeilNat S F U * U := (mulDivCeilNat_spec S F U hU).1
    by_cases hle : mulDivCeilNat S F U ≤ A
    · have hdelta_mul : delta * F ≤ (A - mulDivCeilNat S F U) * U := by
        have h1 : delta * F ≤ mulDivFloorNat (A - mulDivCeilNat S F U) U F * F :=
          Nat.mul_le_mul_right F hdelta
        have h2 := (mulDivFloorNat_spec (A - mulDivCeilNat S F U) U F hF).1
        exact Nat.le_trans h1 h2
      have hsub_mul : (A - mulDivCeilNat S F U) * U + mulDivCeilNat S F U * U = A * U := by
        rw [← Nat.add_mul, Nat.sub_add_cancel hle]
      have hgoal : (S + delta) * F ≤ A * U := by
        rw [Nat.add_mul]
        omega
      simp [hgoal]
    · have hzero : A - mulDivCeilNat S F U = 0 := by omega
      rw [hzero] at hdelta
      simp only [mulDivFloorNat, Nat.zero_mul, Nat.zero_div] at hdelta
      have hd0 : delta = 0 := by omega
      subst hd0
      simp [hinit']

/-- Theorem 7 (EXACT SOUND AND MAXIMAL CAPACITY):
    `exactRemAtoms = (A * U - S * F) / F` is both sound and maximal for
    `postMintBackingInvariantHoldsWithUnitScale`. -/
theorem computeBackingCapacityExact_sound_and_maximal
    {A S F U exactCap : Nat}
    (hcap : computeBackingCapacityExactAtoms A S F U = some exactCap)
    (hinit : postMintBackingInvariantHoldsWithUnitScale A S F U = true) :
    (∀ delta, delta ≤ exactCap →
      postMintBackingInvariantHoldsWithUnitScale A (S + delta) F U = true) ∧
    (∀ delta, delta > exactCap →
      postMintBackingInvariantHoldsWithUnitScale A (S + delta) F U = false) := by
  unfold computeBackingCapacityExactAtoms at hcap
  by_cases hz : (F == 0 || U == 0) = true
  · simp [hz] at hcap
  · simp only [hz, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hcap
    subst hcap
    have hF : F > 0 := by
      cases F with
      | zero => simp at hz
      | succ _ => omega
    unfold postMintBackingInvariantHoldsWithUnitScale at hinit ⊢
    have hinit' : A * U ≥ S * F := by simpa using hinit
    have hdiv := Nat.div_add_mod (A * U - S * F) F
    have hmod := Nat.mod_lt (A * U - S * F) hF
    constructor
    · intro delta hle
      have hmul : delta * F ≤ ((A * U - S * F) / F) * F := Nat.mul_le_mul_right F hle
      rw [Nat.mul_comm F ((A * U - S * F) / F)] at hdiv
      have hgoal : (S + delta) * F ≤ A * U := by
        rw [Nat.add_mul]; omega
      simp [hgoal]
    · intro delta hgt
      have hge : (A * U - S * F) / F + 1 ≤ delta := by omega
      have hmul : ((A * U - S * F) / F + 1) * F ≤ delta * F := Nat.mul_le_mul_right F hge
      rw [Nat.add_mul, Nat.one_mul] at hmul
      rw [Nat.mul_comm F ((A * U - S * F) / F)] at hdiv
      have hfail : (S + delta) * F > A * U := by
        rw [Nat.add_mul]; omega
      simp only [decide_eq_false_iff_not]
      omega

/-! ## Boundary & Cap Monotonicity Theorems (`market_policy.rs:514-528, 778-817`) -/

theorem computeDiscountBoundary_le_navFloor
    {navFloor triggerBps b : Nat}
    (h : computeDiscountBoundary navFloor triggerBps = some b) :
    b ≤ navFloor := by
  unfold computeDiscountBoundary checkBps at h
  by_cases hbps : triggerBps ≤ BPS
  · simp only [hbps, ↓reduceIte, bind, Option.bind, mulDivFloor] at h
    have hne : (BPS == 0) = false := by decide
    simp only [hne, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
    subst h
    have hpos : BPS > 0 := by decide
    have h1 := (mulDivFloorNat_spec navFloor (BPS - triggerBps) BPS hpos).1
    have h2 : navFloor * (BPS - triggerBps) ≤ navFloor * BPS := Nat.mul_le_mul_left navFloor (by omega)
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hpos
  · simp [hbps] at h

theorem computePremiumBoundary_ge_navFloor
    {navFloor triggerBps b : Nat}
    (h : computePremiumBoundary navFloor triggerBps = some b) :
    navFloor ≤ b := by
  unfold computePremiumBoundary checkBps at h
  by_cases hbps : triggerBps ≤ BPS
  · simp only [hbps, ↓reduceIte, bind, Option.bind, mulDivFloor] at h
    have hne : (BPS == 0) = false := by decide
    simp only [hne, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
    subst h
    have hpos : BPS > 0 := by decide
    unfold mulDivFloorNat
    have h1 : navFloor * BPS ≤ navFloor * (BPS + triggerBps) := Nat.mul_le_mul_left navFloor (by omega)
    exact (Nat.le_div_iff_mul_le hpos).2 h1
  · simp [hbps] at h

theorem computeMintCap_bounded_by_all_limits
    {supply premiumBps remAtoms : Nat} {limits : MintCapLimits} {mc : MintCap}
    (h : computeMintCap supply premiumBps remAtoms limits = some mc) :
    mc.mintCapAtoms ≤ limits.policyMaxMintAtoms ∧
    mc.mintCapAtoms ≤ remAtoms ∧
    mc.mintCapAtoms ≤ mc.marketResponseMintAtoms ∧
    mc.mintCapAtoms ≤ limits.venueBidDepthAtoms ∧
    mc.mintCapAtoms ≤ limits.cooldownMintAtoms := by
  unfold computeMintCap checkBps at h
  by_cases hbps : premiumBps ≤ BPS
  · simp only [hbps, ↓reduceIte, bind, Option.bind, mulDivFloor] at h
    have hne : (BPS == 0) = false := by decide
    simp only [hne, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
    subst h
    dsimp only
    omega
  · simp [hbps] at h

theorem computeReserveDeployCap_bounded_by_all_limits
    {funded discountBps : Nat} {limits : ReserveDeployLimits} {rc : ReserveDeployCap}
    (h : computeReserveDeployCap funded discountBps limits = some rc) :
    rc.reserveDeployCapUsdE8 ≤ limits.availableAlignmentReserveUsdE8 ∧
    rc.reserveDeployCapUsdE8 ≤ limits.venuePolicyCapUsdE8 ∧
    rc.reserveDeployCapUsdE8 ≤ rc.responseCapUsdE8 ∧
    rc.reserveDeployCapUsdE8 ≤ limits.depthLimitedCapUsdE8 ∧
    rc.reserveDeployCapUsdE8 ≤ limits.cooldownLimitedCapUsdE8 ∧
    rc.responseCapUsdE8 ≤ funded := by
  unfold computeReserveDeployCap checkBps at h
  by_cases hbps : discountBps ≤ BPS
  · simp only [hbps, ↓reduceIte, bind, Option.bind, mulDivFloor] at h
    have hne : (BPS == 0) = false := by decide
    simp only [hne, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at h
    subst h
    dsimp only
    have hpos : BPS > 0 := by decide
    have hresp : mulDivFloorNat funded discountBps BPS ≤ funded := by
      have h1 := (mulDivFloorNat_spec funded discountBps BPS hpos).1
      have h2 : funded * discountBps ≤ funded * BPS := Nat.mul_le_mul_left funded hbps
      exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hpos
    omega
  · simp [hbps] at h

/-! ## Primary Market Subscribe/Redeem Vault-Favorable Rounding & Split-Redemption Analysis

Models `pftl_uniswap_v2_base_value` (`nav_vault_asset_execution.rs:4475-4513`),
`apply_pftl_uniswap_primary_subscribe_v2` (`4833-4854`), and
`apply_pftl_uniswap_primary_redeem` (`5474-5495`).
-/

/-- `pftl_uniswap_v2_base_value` (`nav_vault_asset_execution.rs:4505`) calls
    `required_vault_bridge_settlement_atoms`, which rounds UP (`ceil`). -/
def baseValueCeil (navAmountAtoms navPerUnit denom : Nat) : Nat :=
  mulDivCeilNat navAmountAtoms navPerUnit denom

/-- Fixed base value for redemptions using `floor` instead of `ceil`. -/
def baseValueFloor (navAmountAtoms navPerUnit denom : Nat) : Nat :=
  mulDivFloorNat navAmountAtoms navPerUnit denom

/-- `settlement_due = checked_mul_div_ceil(base_value, issue_multiplier_bps, 10_000)`
    (`nav_vault_asset_execution.rs:4835-4839`). -/
def subscribeSettlementDue (baseValue issueMultiplierBps : Nat) : Nat :=
  mulDivCeilNat baseValue issueMultiplierBps BPS

/-- `settlement_output = checked_mul_div_floor(base_value, redeem_multiplier_bps, 10_000)`
    (`nav_vault_asset_execution.rs:5476-5480`). -/
def redeemSettlementOutput (baseValue redeemMultiplierBps : Nat) : Nat :=
  mulDivFloorNat baseValue redeemMultiplierBps BPS

/-- Theorem 8 (Single-Order Vault-Favorable Rounding):
    A 1-for-1 subscribe-then-redeem roundtrip of the SAME `amount` atoms at identical
    NAV and `redeemMultiplierBps ≤ issueMultiplierBps` can NEVER extract profit from the vault. -/
theorem primary_roundtrip_single_order_vault_favorable
    (amount navPerUnit denom issueMultiplierBps redeemMultiplierBps : Nat)
    (hmult : redeemMultiplierBps ≤ issueMultiplierBps) :
    let bv := baseValueCeil amount navPerUnit denom
    redeemSettlementOutput bv redeemMultiplierBps ≤
    subscribeSettlementDue bv issueMultiplierBps := by
  dsimp only
  unfold redeemSettlementOutput subscribeSettlementDue
  have h1 : mulDivFloorNat (baseValueCeil amount navPerUnit denom) redeemMultiplierBps BPS ≤
      mulDivFloorNat (baseValueCeil amount navPerUnit denom) issueMultiplierBps BPS :=
    mulDivFloorNat_mono_right hmult
  have h2 := (mulDivFloor_le_mulDivCeil (baseValueCeil amount navPerUnit denom) issueMultiplierBps BPS).1
  exact Nat.le_trans h1 h2

/-- Theorem 9 (REAL BUG — Split-Redemption Profit Extraction at Allowed Par Multipliers):
    `PftlUniswapPrimaryMarketPolicyV2::validate()` (`market_nav_asset_types.rs:2430-2438`)
    explicitly allows `issue_multiplier_bps = 10_000`, `redeem_multiplier_bps = 10_000`,
    and `min_order_atoms = 1`. Because `apply_pftl_uniswap_primary_redeem` (`nav_vault_asset_execution.rs:5475`)
    uses `pftl_uniswap_v2_base_value` (CEIL), subscribing `100` atoms at `nav_per_unit = 1_000_001`
    (precision 6, `denom = 1_000_000`) costs `101` settlement atoms, while redeeming `1` atom
    `100` times pays `200` settlement atoms (`+99` atoms extracted directly from reserve)! -/
theorem primary_split_redemption_par_extracts_profit :
    let navPerUnit := 1_000_001
    let denom := 1_000_000
    let subCost := subscribeSettlementDue (baseValueCeil 100 navPerUnit denom) BPS
    let singleRedeemPayout := redeemSettlementOutput (baseValueCeil 1 navPerUnit denom) BPS
    subCost = 101 ∧
    singleRedeemPayout = 2 ∧
    100 * singleRedeemPayout > subCost := by
  decide

/-- Theorem 10 (REAL BUG — Principal Reserve Drain Even With Nonzero Spread):
    Even with a ±50 bps spread (`issue = 10_050`, `redeem = 9_950`), `apply_pftl_uniswap_primary_redeem`
    subtracts `base_value` (CEIL) from `route.settlement_reserve_atoms` (`nav_vault_asset_execution.rs:5540`)
    and routes `spread = base_value - settlement_output` out of principal reserve!
    Subscribing `100` atoms adds `base_value(100) = 101` to `settlement_reserve_atoms`, whereas
    `100` redemptions of `1` atom subtract `100 * base_value(1) = 200` from `settlement_reserve_atoms`
    — draining `99` atoms of principal NAV reserve into spread! -/
theorem primary_split_redemption_drains_principal_reserve_even_with_spread :
    let navPerUnit := 1_000_001
    let denom := 1_000_000
    let reserveCredited := baseValueCeil 100 navPerUnit denom
    let reserveDebitedPerAtom := baseValueCeil 1 navPerUnit denom
    reserveCredited = 101 ∧
    reserveDebitedPerAtom = 2 ∧
    100 * reserveDebitedPerAtom > reserveCredited := by
  decide

/-- Theorem 11 (PROVABLY SOUND FIX — Floor Base Value for Redemptions):
    If redemptions compute `base_value` with `baseValueFloor` (`mulDivFloorNat`) instead of
    `baseValueCeil`, then for ANY finite partition `parts` summing to `amount`, with
    `redeemMultiplierBps ≤ BPS ≤ issueMultiplierBps` and `denom > 0`:
    1. Total principal reserve debited across all split redemptions ≤ reserve credited on subscribe;
    2. Total settlement paid across all split redemptions ≤ settlement charged on subscribe! -/
theorem primary_split_redemption_fixed_with_floor_base_value
    (parts : List Nat) (navPerUnit denom issueMultiplierBps redeemMultiplierBps : Nat)
    (hdenom : denom > 0)
    (hredeem : redeemMultiplierBps ≤ BPS)
    (hissue : BPS ≤ issueMultiplierBps) :
    let totalReserveDebited := (parts.map (fun a => baseValueFloor a navPerUnit denom)).sum
    let totalPayout := (parts.map (fun a =>
      redeemSettlementOutput (baseValueFloor a navPerUnit denom) redeemMultiplierBps)).sum
    let reserveCredited := baseValueCeil parts.sum navPerUnit denom
    let subscribeCost := subscribeSettlementDue reserveCredited issueMultiplierBps
    totalReserveDebited ≤ reserveCredited ∧ totalPayout ≤ subscribeCost := by
  dsimp only
  have hbps_pos : BPS > 0 := by decide
  have hres_floor : (parts.map (fun a => baseValueFloor a navPerUnit denom)).sum ≤
      baseValueFloor parts.sum navPerUnit denom :=
    mulDivFloorNat_list_sum_le parts navPerUnit denom hdenom
  have hfloor_le_ceil : baseValueFloor parts.sum navPerUnit denom ≤
      baseValueCeil parts.sum navPerUnit denom :=
    (mulDivFloor_le_mulDivCeil parts.sum navPerUnit denom).1
  have hres_le : (parts.map (fun a => baseValueFloor a navPerUnit denom)).sum ≤
      baseValueCeil parts.sum navPerUnit denom :=
    Nat.le_trans hres_floor hfloor_le_ceil
  have hpayout_le_res :
      (parts.map (fun a =>
        redeemSettlementOutput (baseValueFloor a navPerUnit denom) redeemMultiplierBps)).sum ≤
      (parts.map (fun a => baseValueFloor a navPerUnit denom)).sum := by
    clear hres_floor hfloor_le_ceil hres_le
    induction parts with
    | nil => simp
    | cons x xs ih =>
      simp only [List.map_cons, List.sum_cons]
      have hx : redeemSettlementOutput (baseValueFloor x navPerUnit denom) redeemMultiplierBps ≤
          baseValueFloor x navPerUnit denom := by
        unfold redeemSettlementOutput
        have h1 := (mulDivFloorNat_spec (baseValueFloor x navPerUnit denom) redeemMultiplierBps BPS hbps_pos).1
        have h2 : baseValueFloor x navPerUnit denom * redeemMultiplierBps ≤
            baseValueFloor x navPerUnit denom * BPS :=
          Nat.mul_le_mul_left _ hredeem
        exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hbps_pos
      exact Nat.add_le_add hx ih
  have hres_le_sub : baseValueCeil parts.sum navPerUnit denom ≤
      subscribeSettlementDue (baseValueCeil parts.sum navPerUnit denom) issueMultiplierBps := by
    unfold subscribeSettlementDue
    have h1 := (mulDivCeilNat_spec (baseValueCeil parts.sum navPerUnit denom) issueMultiplierBps BPS hbps_pos).1
    have h2 : baseValueCeil parts.sum navPerUnit denom * BPS ≤
        baseValueCeil parts.sum navPerUnit denom * issueMultiplierBps :=
      Nat.mul_le_mul_left _ hissue
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans h2 h1) hbps_pos
  exact ⟨hres_le, Nat.le_trans hpayout_le_res (Nat.le_trans hres_le hres_le_sub)⟩

end NavcoinVault
