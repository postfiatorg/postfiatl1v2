/-!
# Quorum arithmetic

Taken unchanged from `formal/lean/fastpay-v3/FastPayV3/Quorum.lean`. A package here may not
depend on another one (`scripts/check-lean-formal-proofs`).
-/
namespace FastPayEpoch

abbrev ValidatorId := Nat

def expectedQuorum (validatorCount : Nat) : Nat :=
  if validatorCount = 0 then 0 else validatorCount - (validatorCount - 1) / 3

/-! ### BFT Quorum Arithmetic -/

/-- Rust quorum formula (`expected_quorum` in `fastpay_recovery_types.rs`)
    satisfies strict honest-quorum intersection `2q > n + f` whenever `n ≥ 3f + 1`. -/
theorem expectedQuorum_bft_bound (n f : Nat) (h : n ≥ 3 * f + 1) :
    2 * expectedQuorum n > n + f := by
  unfold expectedQuorum
  have hn : n ≠ 0 := by omega
  simp [hn]
  omega

/-- Concrete check for `n = 6, f = 1`: `expectedQuorum 6 = 5` and `2 * 5 > 6 + 1`. -/
theorem expectedQuorum_6_eq_5 : expectedQuorum 6 = 5 := by decide

/-- Concrete check for `n = 4, f = 1`: `expectedQuorum 4 = 3` and `2 * 3 > 4 + 1`. -/
theorem expectedQuorum_4_eq_3 : expectedQuorum 4 = 3 := by decide

/-! ### Self-Contained List Cardinality & Pigeonhole Lemmas (Zero Mathlib) -/

private theorem mem_erase_of_ne {α : Type} [DecidableEq α] {a b : α} {l : List α}
    (hb : b ∈ l) (hne : b ≠ a) : b ∈ l.erase a := by
  induction l with
  | nil => cases hb
  | cons x xs ih =>
    simp only [List.erase_cons]
    split
    · next h =>
      have hx : x = a := by simpa using h
      subst hx
      cases hb with
      | head => exact absurd rfl hne
      | tail _ hmem => exact hmem
    · next h =>
      cases hb with
      | head => exact List.Mem.head _
      | tail _ hmem => exact List.Mem.tail _ (ih hmem)

private theorem length_erase_of_mem {α : Type} [DecidableEq α] {a : α} {l : List α}
    (ha : a ∈ l) : (l.erase a).length + 1 = l.length := by
  induction l with
  | nil => cases ha
  | cons x xs ih =>
    simp only [List.erase_cons]
    split
    · simp
    · next h =>
      have hne : a ≠ x := by
        intro heq
        subst heq
        simp at h
      cases ha with
      | head => exact absurd rfl hne
      | tail _ hmem =>
        simp only [List.length_cons]
        have := ih hmem
        omega

/-- If `a` has no duplicates and every element of `a` belongs to `u`, then `a.length ≤ u.length`. -/
theorem nodup_subset_length_le {α : Type} [DecidableEq α] :
    ∀ {a u : List α}, a.Nodup → (∀ x, x ∈ a → x ∈ u) → a.length ≤ u.length
  | [], _, _, _ => Nat.zero_le _
  | x :: xs, u, hnodup, hsub => by
    rw [List.nodup_cons] at hnodup
    rcases hnodup with ⟨hxnot, hxs⟩
    have hxu : x ∈ u := hsub x (List.Mem.head _)
    have hsub' : ∀ y, y ∈ xs → y ∈ u.erase x := by
      intro y hy
      have hne : y ≠ x := fun h => hxnot (h ▸ hy)
      exact mem_erase_of_ne (hsub y (List.Mem.tail _ hy)) hne
    have ih := nodup_subset_length_le hxs hsub'
    have her := length_erase_of_mem hxu
    simp only [List.length_cons]
    omega

private theorem filter_length_add_not {α : Type} (p : α → Bool) :
    ∀ (l : List α), (l.filter p).length + (l.filter (fun x => !p x)).length = l.length
  | [] => rfl
  | x :: xs => by
    have ih := filter_length_add_not p xs
    cases hp : p x <;> simp [List.filter_cons, hp] <;> omega

private theorem nodup_filter {α : Type} (p : α → Bool) :
    ∀ {l : List α}, l.Nodup → (l.filter p).Nodup
  | [], _ => List.nodup_nil
  | x :: xs, h => by
    rw [List.nodup_cons] at h
    rcases h with ⟨hx, hxs⟩
    have ih := nodup_filter p hxs
    cases hp : p x
    · simp [List.filter_cons, hp, ih]
    · simp only [List.filter_cons, hp, ↓reduceIte, List.nodup_cons]
      refine ⟨?_, ih⟩
      intro hmem
      exact hx (List.mem_filter.mp hmem).1

private theorem nodup_append_of_disjoint {α : Type} :
    ∀ {a b : List α}, a.Nodup → b.Nodup → (∀ x, x ∈ a → x ∉ b) → (a ++ b).Nodup
  | [], _, _, hb, _ => hb
  | x :: xs, b, ha, hb, hdisj => by
    rw [List.nodup_cons] at ha
    rcases ha with ⟨hx, hxs⟩
    simp only [List.cons_append, List.nodup_cons]
    refine ⟨?_, nodup_append_of_disjoint hxs hb (fun y hy => hdisj y (List.Mem.tail _ hy))⟩
    intro hmem
    rw [List.mem_append] at hmem
    cases hmem with
    | inl h => exact hx h
    | inr h => exact hdisj x (List.Mem.head _) h

/-- Pigeonhole intersection: two duplicate-free subsets `v1, v2` of `committee` of size `≥ q`,
    where `2 * q > committee.length + f` and `byzantine.length ≤ f`, MUST share an honest
    validator `v ∈ committee` with `v ∈ v1`, `v ∈ v2`, and `v ∉ byzantine`. -/
theorem quorum_intersection_honest
    {committee byzantine v1 v2 : List ValidatorId} {q f : Nat}
    (hv1_nodup : v1.Nodup)
    (hv2_nodup : v2.Nodup)
    (hv1_sub : ∀ v, v ∈ v1 → v ∈ committee)
    (hv2_sub : ∀ v, v ∈ v2 → v ∈ committee)
    (hv1_len : v1.length ≥ q)
    (hv2_len : v2.length ≥ q)
    (hbyz_len : byzantine.length ≤ f)
    (hquorum : 2 * q > committee.length + f) :
    ∃ v, v ∈ committee ∧ v ∈ v1 ∧ v ∈ v2 ∧ v ∉ byzantine := by
  let inV2 : ValidatorId → Bool := fun x => v2.contains x
  let inter := v1.filter inV2
  let onlyV1 := v1.filter (fun x => !inV2 x)
  have hsplit := filter_length_add_not inV2 v1
  have honly_nodup : onlyV1.Nodup := nodup_filter (fun x => !inV2 x) hv1_nodup
  have hdisj : ∀ x, x ∈ onlyV1 → x ∉ v2 := by
    intro x hx hxv2
    have hx' := (List.mem_filter.mp hx).2
    have hcont : v2.contains x = true := List.contains_iff_mem.mpr hxv2
    simp [inV2, hcont] at hx'
    exact hx' hxv2
  have hunion_nodup : (onlyV1 ++ v2).Nodup :=
    nodup_append_of_disjoint honly_nodup hv2_nodup hdisj
  have hunion_sub : ∀ x, x ∈ onlyV1 ++ v2 → x ∈ committee := by
    intro x hx
    rw [List.mem_append] at hx
    cases hx with
    | inl h => exact hv1_sub x (List.mem_filter.mp h).1
    | inr h => exact hv2_sub x h
  have hunion_le : (onlyV1 ++ v2).length ≤ committee.length :=
    nodup_subset_length_le hunion_nodup hunion_sub
  rw [List.length_append] at hunion_le
  have hinter_gt : inter.length > byzantine.length := by
    change inter.length + onlyV1.length = v1.length at hsplit
    omega
  have hinter_nodup : inter.Nodup := nodup_filter inV2 hv1_nodup
  -- If every element of `inter` were in `byzantine`, `inter.length ≤ byzantine.length`, contradiction.
  by_cases hall : ∀ v, v ∈ inter → v ∈ byzantine
  · have hle := nodup_subset_length_le hinter_nodup hall
    omega
  · have hex : ∃ v, v ∈ inter ∧ v ∉ byzantine := by
      have hnotall : ¬ (inter.all (fun v => byzantine.contains v) = true) := by
        intro hallb
        apply hall
        intro v hv
        have := List.all_eq_true.mp hallb v hv
        exact List.contains_iff_mem.mp this
      have hnotall' : inter.all (fun v => byzantine.contains v) = false := by
        cases h : inter.all (fun v => byzantine.contains v)
        · rfl
        · exact absurd h hnotall
      rw [List.all_eq_false] at hnotall'
      rcases hnotall' with ⟨v, hv, hvb⟩
      refine ⟨v, hv, ?_⟩
      intro hmem
      have : byzantine.contains v = true := List.contains_iff_mem.mpr hmem
      simp [this] at hvb
      exact hvb hmem
    rcases hex with ⟨v, hv_inter, hv_honest⟩
    have hv_parts := List.mem_filter.mp hv_inter
    have hv1 : v ∈ v1 := hv_parts.1
    have hv2 : v ∈ v2 := List.contains_iff_mem.mp hv_parts.2
    exact ⟨v, hv1_sub v hv1, hv1, hv2, hv_honest⟩

/-- The formula of the text, `floor(2n/3) + 1` (section 2), is the one used here. -/
theorem quorum_formula (n : Nat) (h : n ≠ 0) : expectedQuorum n = 2 * n / 3 + 1 := by
  simp only [expectedQuorum, h, if_false]; omega

end FastPayEpoch
