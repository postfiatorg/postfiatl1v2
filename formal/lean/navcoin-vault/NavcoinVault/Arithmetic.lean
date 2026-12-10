/-!
# Post Fiat NAVCoin `market_policy.rs` Arithmetic & Rounding Primitives

Hand-written Lean 4 models of the arithmetic primitives in
`crates/execution/src/market_policy.rs`:
- `mul_div_floor`
- `mul_div_ceil`
- `integer_sqrt_floor` (binary search)
- `integer_sqrt_ceil`

Values are unbounded `Nat`. The Rust functions work on `u128` and fail on
overflow; the models return `none` only for a zero divisor, so overflow is not
modelled. There is no mechanical link to the Rust source. See `README.md`.

Zero external dependencies (pure Lean 4 core).
-/

namespace NavcoinVault

/-- Basis points denominator (`market_policy.rs`). -/
def BPS : Nat := 10_000

/-- Default 18-decimal unit scale (`market_policy.rs`). -/
def DEFAULT_UNIT_SCALE : Nat := 1_000_000_000_000_000_000

/-- Upper bound for `u128` values (`2^128`). -/
def U128_BOUND : Nat := 2 ^ 128

/-- `u128::MAX = 2^128 - 1`. -/
def U128_MAX : Nat := U128_BOUND - 1

/-- Check `value ≤ BPS` (`market_policy.rs`). -/
def checkBps (value : Nat) : Option Unit :=
  if value ≤ BPS then some () else none

/-- Total natural-number `mul_div_floor` (for `z > 0`). -/
def mulDivFloorNat (x y z : Nat) : Nat :=
  (x * y) / z

/-- Total natural-number `mul_div_ceil` (for `z > 0`). -/
def mulDivCeilNat (x y z : Nat) : Nat :=
  let product := x * y
  let q := product / z
  if product % z == 0 then q else q + 1

/-- Model of `mul_div_floor` (`market_policy.rs`), returning `none` on `z = 0`. -/
def mulDivFloor (x y z : Nat) : Option Nat :=
  if z == 0 then none else some (mulDivFloorNat x y z)

/-- Model of `mul_div_ceil` (`market_policy.rs`), returning `none` on `z = 0`. -/
def mulDivCeil (x y z : Nat) : Option Nat :=
  if z == 0 then none else some (mulDivCeilNat x y z)

/-! ## `mulDivFloor` and `mulDivCeil` Specifications -/

theorem mulDivFloorNat_spec (x y z : Nat) (hz : z > 0) :
    mulDivFloorNat x y z * z ≤ x * y ∧ x * y < (mulDivFloorNat x y z + 1) * z := by
  unfold mulDivFloorNat
  have hdiv := Nat.div_add_mod (x * y) z
  have hmod := Nat.mod_lt (x * y) hz
  constructor
  · rw [Nat.mul_comm]
    omega
  · rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm ((x * y) / z) z]
    omega

theorem mulDivFloor_some_spec {x y z q : Nat} (h : mulDivFloor x y z = some q) :
    z > 0 ∧ q * z ≤ x * y ∧ x * y < (q + 1) * z := by
  unfold mulDivFloor at h
  by_cases hz : z == 0
  · simp [hz] at h
  · simp [hz] at h
    have hz' : z > 0 := by
      have : z ≠ 0 := by simpa using hz
      omega
    subst h
    exact ⟨hz', mulDivFloorNat_spec x y z hz'⟩

theorem mulDivCeilNat_eq_div_add (x y z : Nat) (hz : z > 0) :
    mulDivCeilNat x y z = (x * y + z - 1) / z := by
  unfold mulDivCeilNat
  have hdiv := Nat.div_add_mod (x * y) z
  have hmod := Nat.mod_lt (x * y) hz
  by_cases hm : (x * y) % z == 0
  · simp [hm]
    have hm0 : (x * y) % z = 0 := by simpa using hm
    have hmul : x * y = z * ((x * y) / z) := by omega
    have heq : x * y + z - 1 = (z - 1) + ((x * y) / z) * z := by
      rw [Nat.mul_comm ((x * y) / z) z]; omega
    rw [heq, Nat.add_mul_div_right _ _ hz]
    have hlt : (z - 1) / z = 0 := Nat.div_eq_of_lt (by omega)
    omega
  · simp [hm]
    have hmne : (x * y) % z ≠ 0 := by simpa using hm
    have heq : x * y + z - 1 = ((x * y) % z - 1) + ((x * y) / z + 1) * z := by
      rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm ((x * y) / z) z]
      omega
    rw [heq, Nat.add_mul_div_right _ _ hz]
    have hlt : ((x * y) % z - 1) / z = 0 := Nat.div_eq_of_lt (by omega)
    omega

theorem mulDivCeilNat_spec (x y z : Nat) (hz : z > 0) :
    x * y ≤ mulDivCeilNat x y z * z ∧
    (x * y > 0 → (mulDivCeilNat x y z - 1) * z < x * y) := by
  unfold mulDivCeilNat
  have hdiv := Nat.div_add_mod (x * y) z
  have hmod := Nat.mod_lt (x * y) hz
  by_cases hm : (x * y) % z == 0
  · simp only [hm, ↓reduceIte]
    have hm0 : (x * y) % z = 0 := by simpa using hm
    constructor
    · rw [Nat.mul_comm ((x * y) / z) z]; omega
    · intro hpos
      have hqpos : (x * y) / z > 0 := by
        cases hq : (x * y) / z with
        | zero =>
          rw [hq, Nat.mul_zero, hm0] at hdiv
          omega
        | succ k => omega
      have hsub : ((x * y) / z - 1) * z + z = ((x * y) / z) * z := by
        rw [← Nat.add_one_mul, Nat.sub_add_cancel hqpos]
      rw [Nat.mul_comm z ((x * y) / z)] at hdiv
      omega
  · simp only [hm, ↓reduceIte, Bool.false_eq_true]
    constructor
    · rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm ((x * y) / z) z]
      omega
    · intro _
      simp only [Nat.add_sub_cancel]
      rw [Nat.mul_comm ((x * y) / z) z]
      have hmne : (x * y) % z ≠ 0 := by simpa using hm
      omega

theorem mulDivCeil_some_spec {x y z q : Nat} (h : mulDivCeil x y z = some q) :
    z > 0 ∧ x * y ≤ q * z ∧ (x * y > 0 → (q - 1) * z < x * y) := by
  unfold mulDivCeil at h
  by_cases hz : z == 0
  · simp [hz] at h
  · simp [hz] at h
    have hz' : z > 0 := by
      have : z ≠ 0 := by simpa using hz
      omega
    subst h
    exact ⟨hz', mulDivCeilNat_spec x y z hz'⟩

theorem mulDivFloor_le_mulDivCeil (x y z : Nat) :
    mulDivFloorNat x y z ≤ mulDivCeilNat x y z ∧
    mulDivCeilNat x y z ≤ mulDivFloorNat x y z + 1 := by
  unfold mulDivFloorNat mulDivCeilNat
  by_cases hm : (x * y) % z == 0 <;> simp [hm]

theorem mulDivFloorNat_mono_left {x1 x2 y z : Nat} (h : x1 ≤ x2) :
    mulDivFloorNat x1 y z ≤ mulDivFloorNat x2 y z := by
  unfold mulDivFloorNat
  exact Nat.div_le_div_right (Nat.mul_le_mul_right y h)

theorem mulDivFloorNat_mono_right {x y1 y2 z : Nat} (h : y1 ≤ y2) :
    mulDivFloorNat x y1 z ≤ mulDivFloorNat x y2 z := by
  unfold mulDivFloorNat
  exact Nat.div_le_div_right (Nat.mul_le_mul_left x h)

theorem mulDivCeilNat_mono_left {x1 x2 y z : Nat} (h : x1 ≤ x2) (hz : z > 0) :
    mulDivCeilNat x1 y z ≤ mulDivCeilNat x2 y z := by
  rw [mulDivCeilNat_eq_div_add x1 y z hz, mulDivCeilNat_eq_div_add x2 y z hz]
  apply Nat.div_le_div_right
  have hm : x1 * y ≤ x2 * y := Nat.mul_le_mul_right y h
  omega

theorem mulDivCeilNat_mono_right {x y1 y2 z : Nat} (h : y1 ≤ y2) (hz : z > 0) :
    mulDivCeilNat x y1 z ≤ mulDivCeilNat x y2 z := by
  rw [mulDivCeilNat_eq_div_add x y1 z hz, mulDivCeilNat_eq_div_add x y2 z hz]
  apply Nat.div_le_div_right
  have hm : x * y1 ≤ x * y2 := Nat.mul_le_mul_left x h
  omega

/-- Floor division is super-additive: splitting a quantity never increases total floored output. -/
theorem mulDivFloorNat_superadditive (a b p d : Nat) (hd : d > 0) :
    mulDivFloorNat a p d + mulDivFloorNat b p d ≤ mulDivFloorNat (a + b) p d := by
  have ha := (mulDivFloorNat_spec a p d hd).1
  have hb := (mulDivFloorNat_spec b p d hd).1
  have hsum : (mulDivFloorNat a p d + mulDivFloorNat b p d) * d ≤ (a + b) * p := by
    rw [Nat.add_mul, Nat.add_mul]
    exact Nat.add_le_add ha hb
  unfold mulDivFloorNat
  exact (Nat.le_div_iff_mul_le hd).2 hsum

/-- List version of super-additivity for `mulDivFloorNat`. -/
theorem mulDivFloorNat_list_sum_le (parts : List Nat) (p d : Nat) (hd : d > 0) :
    (parts.map (fun a => mulDivFloorNat a p d)).sum ≤ mulDivFloorNat parts.sum p d := by
  induction parts with
  | nil =>
    simp [mulDivFloorNat]
  | cons x xs ih =>
    simp only [List.map_cons, List.sum_cons]
    have h1 := Nat.add_le_add_left ih (mulDivFloorNat x p d)
    have h2 := mulDivFloorNat_superadditive x xs.sum p d hd
    exact Nat.le_trans h1 h2

/-- Ceiling division is sub-additive: splitting a quantity can only increase or preserve total ceiled output. -/
theorem mulDivCeilNat_subadditive (a b p d : Nat) (hd : d > 0) :
    mulDivCeilNat (a + b) p d ≤ mulDivCeilNat a p d + mulDivCeilNat b p d := by
  have ha := (mulDivCeilNat_spec a p d hd).1
  have hb := (mulDivCeilNat_spec b p d hd).1
  have hsum : (a + b) * p ≤ (mulDivCeilNat a p d + mulDivCeilNat b p d) * d := by
    rw [Nat.add_mul, Nat.add_mul]
    exact Nat.add_le_add ha hb
  rw [mulDivCeilNat_eq_div_add (a + b) p d hd]
  have hdiv : ((a + b) * p + d - 1) / d ≤ (mulDivCeilNat a p d + mulDivCeilNat b p d) := by
    have hle : (a + b) * p + d - 1 < (mulDivCeilNat a p d + mulDivCeilNat b p d + 1) * d := by
      rw [Nat.add_mul (mulDivCeilNat a p d + mulDivCeilNat b p d) 1 d, Nat.one_mul]
      omega
    have hlt := (Nat.div_lt_iff_lt_mul hd).2 hle
    omega
  exact hdiv

/-! ## `integer_sqrt_floor` and `integer_sqrt_ceil` (`market_policy.rs`) -/

/-- Model of the binary-search loop of `integer_sqrt_floor` (`market_policy.rs`). -/
def integerSqrtFloorLoop (value low high : Nat) : Nat :=
  if h : low < high then
    let mid := low + ((high - low + 1) / 2)
    if mid ≤ value / mid then
      integerSqrtFloorLoop value mid high
    else
      integerSqrtFloorLoop value low (mid - 1)
  else
    low
termination_by high - low
decreasing_by
  · omega
  · omega

/-- Model of `integer_sqrt_floor` (`market_policy.rs`). -/
def integerSqrtFloor (value : Nat) : Nat :=
  if value < 2 then
    value
  else
    integerSqrtFloorLoop value 1 (2 ^ 64)

/-- Model of `integer_sqrt_ceil` (`market_policy.rs`). -/
def integerSqrtCeil (value : Nat) : Nat :=
  let f := integerSqrtFloor value
  if f * f == value then f else f + 1

private theorem mid_le_div_iff {value mid : Nat} (hmid : mid > 0) :
    mid ≤ value / mid ↔ mid * mid ≤ value := by
  exact Nat.le_div_iff_mul_le hmid

private theorem integerSqrtFloorLoop_spec (value low high : Nat)
    (hlow_pos : low > 0)
    (hlow_le_high : low ≤ high)
    (hlow_sq : low * low ≤ value)
    (hhigh_sq : value < (high + 1) * (high + 1)) :
    let r := integerSqrtFloorLoop value low high
    r * r ≤ value ∧ value < (r + 1) * (r + 1) := by
  unfold integerSqrtFloorLoop
  split
  · rename_i hlt
    dsimp only
    let mid := low + (high - low + 1) / 2
    have hmid_gt_low : low < mid := by omega
    have hmid_le_high : mid ≤ high := by omega
    have hmid_pos : mid > 0 := by omega
    split
    · rename_i hcond
      have hmid_sq : mid * mid ≤ value := (mid_le_div_iff hmid_pos).1 hcond
      exact integerSqrtFloorLoop_spec value mid high hmid_pos hmid_le_high hmid_sq hhigh_sq
    · rename_i hcond
      have hnot_sq : ¬ (mid * mid ≤ value) := by
        intro hsq
        exact hcond ((mid_le_div_iff hmid_pos).2 hsq)
      have hmid_gt : value < mid * mid := Nat.lt_of_not_ge hnot_sq
      have hpred_eq : mid - 1 + 1 = mid := by omega
      have hhigh_sq' : value < (mid - 1 + 1) * (mid - 1 + 1) := by
        rw [hpred_eq]; exact hmid_gt
      have hlow_le' : low ≤ mid - 1 := by omega
      exact integerSqrtFloorLoop_spec value low (mid - 1) hlow_pos hlow_le' hlow_sq hhigh_sq'
  · rename_i hnotlt
    have heq : low = high := by omega
    subst heq
    exact ⟨hlow_sq, hhigh_sq⟩
termination_by high - low
decreasing_by
  · omega
  · omega

/-- Tight specification for `integerSqrtFloor` on all `u128` inputs (`value < 2^128`). -/
theorem integerSqrtFloor_spec (value : Nat) (hbound : value < U128_BOUND) :
    let r := integerSqrtFloor value
    r * r ≤ value ∧ value < (r + 1) * (r + 1) := by
  unfold integerSqrtFloor
  split
  · rename_i hlt
    match value with
    | 0 => decide
    | 1 => decide
    | _ + 2 => omega
  · rename_i hge
    have hlow_sq : 1 * 1 ≤ value := by omega
    have hhigh_sq : value < (2 ^ 64 + 1) * (2 ^ 64 + 1) := by
      have hpow : U128_BOUND = 2 ^ 64 * 2 ^ 64 := by decide
      have hlt2 : 2 ^ 64 * 2 ^ 64 < (2 ^ 64 + 1) * (2 ^ 64 + 1) := by decide
      omega
    exact integerSqrtFloorLoop_spec value 1 (2 ^ 64) (by omega) (by decide) hlow_sq hhigh_sq

/-- Tight specification for `integerSqrtCeil` on all `u128` inputs (`value < 2^128`). -/
theorem integerSqrtCeil_spec (value : Nat) (hbound : value < U128_BOUND) :
    let c := integerSqrtCeil value
    (value = 0 → c = 0) ∧
    (value > 0 → (c - 1) * (c - 1) < value ∧ value ≤ c * c) := by
  have ⟨hf_le, hf_gt⟩ := integerSqrtFloor_spec value hbound
  unfold integerSqrtCeil
  dsimp only
  split
  · rename_i heq
    have hsq : integerSqrtFloor value * integerSqrtFloor value = value := by simpa using heq
    constructor
    · intro hv0
      subst hv0
      have h0 := Nat.mul_eq_zero.1 hsq
      rcases h0 with h | h <;> exact h
    · intro hpos
      have hfpos : integerSqrtFloor value > 0 := by
        cases hf : integerSqrtFloor value with
        | zero =>
          rw [hf, Nat.zero_mul] at hsq
          omega
        | succ k => omega
      constructor
      · have hlt : (integerSqrtFloor value - 1) * (integerSqrtFloor value - 1) <
            integerSqrtFloor value * integerSqrtFloor value := by
          have h1 : integerSqrtFloor value - 1 < integerSqrtFloor value := by omega
          exact Nat.mul_lt_mul_of_lt_of_le h1 (Nat.le_of_lt h1) hfpos
        omega
      · omega
  · rename_i hne
    have hneq : integerSqrtFloor value * integerSqrtFloor value ≠ value := by simpa using hne
    constructor
    · intro hv0
      subst hv0
      have : integerSqrtFloor 0 * integerSqrtFloor 0 = 0 := by omega
      exact absurd this hneq
    · intro _
      constructor
      · simp only [Nat.add_sub_cancel]
        omega
      · omega

theorem integerSqrtFloor_le_ceil (value : Nat) :
    integerSqrtFloor value ≤ integerSqrtCeil value ∧
    integerSqrtCeil value ≤ integerSqrtFloor value + 1 := by
  unfold integerSqrtCeil
  dsimp only
  split <;> omega

end NavcoinVault
