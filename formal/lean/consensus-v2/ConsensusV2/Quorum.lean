import ConsensusV2.Types

/-!
# Universal Quorum Intersection Theorem

Replaces the brute-force `1..=20` Rust enumeration
(`model_consensus_v2_quorum_intersection` in `crates/ordering_fast/src/consensus_v2.rs:1038-1080`)
with a kernel-checked, universal proof for **all** `n, f, q : Nat`:

- Whenever `2 * q > n + f`, any two quorums `Q1, Q2 ⊆ V` (`|V| = n`, `|Q1| ≥ q`, `|Q2| ≥ q`,
  distinct elements) satisfy `|Q1 ∩ Q2| ≥ f + 1`.
- Consequently, for any Byzantine subset `Byz` with `|Byz| ≤ f`, there exists at least one
  **honest** validator `v ∈ Q1 ∩ Q2` with `v ∉ Byz`.
- Specialized to Post Fiat's exact formulas `f = (n - 1) / 3` (`bftFaultTolerance`) and
  `q = (2 * n) / 3 + 1` (`bftQuorumThreshold`), we prove `2 * q > n + f` and `q = n - f`
  for **every** `n ≥ 1` (and in particular `q = 2*f + 1` for `n = 3*f + 1`).
-/

namespace ConsensusV2

/-! ## Arithmetic Properties of Post Fiat's BFT Thresholds -/

/-- For every `n ≥ 1`, `(2 * n) / 3 + 1 = n - (n - 1) / 3`. -/
theorem bft_quorum_eq_n_sub_f (n : Nat) (hn : n ≥ 1) :
    bftQuorumThreshold n = n - bftFaultTolerance n := by
  unfold bftQuorumThreshold bftFaultTolerance
  omega

/-- For every `n ≥ 1`, `q + f = n` (guaranteeing liveness with up to `f` crashed validators). -/
theorem bft_quorum_plus_f_eq_n (n : Nat) (hn : n ≥ 1) :
    bftQuorumThreshold n + bftFaultTolerance n = n := by
  unfold bftQuorumThreshold bftFaultTolerance
  omega

/-- Universal BFT quorum intersection inequality for all `n ≥ 1`: `2 * q > n + f`. -/
theorem bft_quorum_intersection_arith (n : Nat) (hn : n ≥ 1) :
    2 * bftQuorumThreshold n > n + bftFaultTolerance n := by
  unfold bftQuorumThreshold bftFaultTolerance
  omega

/-- Standard `n = 3*f + 1` specialization: `q = 2*f + 1` and fault tolerance is `f`. -/
theorem bft_three_f_plus_one (f : Nat) :
    bftQuorumThreshold (3 * f + 1) = 2 * f + 1 ∧ bftFaultTolerance (3 * f + 1) = f := by
  unfold bftQuorumThreshold bftFaultTolerance
  omega

/-- For `n ≥ 1`, `bftQuorumThreshold n > bftFaultTolerance n`. -/
theorem bft_quorum_gt_f (n : Nat) (hn : n ≥ 1) :
    bftQuorumThreshold n > bftFaultTolerance n := by
  unfold bftQuorumThreshold bftFaultTolerance
  omega

/-! ## Pure List-Based Finite-Set Pigeonhole Lemmas (Zero Mathlib) -/

theorem length_filter_add_not {α : Type} (l : List α) (p : α → Bool) :
    (l.filter p).length + (l.filter (fun x => !p x)).length = l.length := by
  induction l with
  | nil => simp
  | cons a t ih =>
    cases hpa : p a <;> simp [List.filter, hpa] <;> omega

theorem nodup_filter {α : Type} {l : List α} (h : l.Nodup) (p : α → Bool) :
    (l.filter p).Nodup := by
  induction l with
  | nil => simp
  | cons a t ih =>
    rw [List.nodup_cons] at h
    rcases h with ⟨ha, ht⟩
    cases hpa : p a
    · simp [List.filter, hpa, ih ht]
    · simp only [List.filter, hpa, List.nodup_cons]
      refine ⟨?_, ih ht⟩
      intro hmem
      exact ha (List.mem_filter.mp hmem).1

theorem nodup_append_of_disjoint {α : Type} {a b : List α}
    (ha : a.Nodup) (hb : b.Nodup) (hdisj : ∀ x ∈ a, x ∉ b) :
    (a ++ b).Nodup := by
  induction a with
  | nil => simpa using hb
  | cons x xs ih =>
    rw [List.nodup_cons] at ha
    rcases ha with ⟨hx_not, hxs⟩
    simp only [List.cons_append, List.nodup_cons]
    refine ⟨?_, ih hxs (fun y hy => hdisj y (List.mem_cons_of_mem x hy))⟩
    intro hmem
    rw [List.mem_append] at hmem
    rcases hmem with h1 | h2
    · exact hx_not h1
    · exact hdisj x (List.mem_cons_self ..) h2

section ListCard

variable {α : Type} [DecidableEq α]

/-- Removing one occurrence of `x` from a list preserves membership of all `y ≠ x`. -/
theorem mem_erase_of_ne {l : List α} {x y : α} (hy : y ∈ l) (hne : y ≠ x) :
    y ∈ l.erase x := by
  induction l with
  | nil => cases hy
  | cons a t ih =>
    simp only [List.mem_cons] at hy
    by_cases hax : a = x
    · subst hax
      simp only [List.erase_cons_head]
      rcases hy with rfl | ht
      · exact absurd rfl hne
      · exact ht
    · have hbeq : (a == x) = false := beq_false_of_ne hax
      simp only [List.erase_cons, hbeq, Bool.false_eq_true, ↓reduceIte, List.mem_cons]
      rcases hy with rfl | ht
      · exact Or.inl rfl
      · exact Or.inr (ih ht)

theorem length_erase_of_mem {l : List α} {x : α} (hx : x ∈ l) :
    (l.erase x).length + 1 = l.length := by
  induction l with
  | nil => cases hx
  | cons a t ih =>
    by_cases hax : a = x
    · subst hax
      simp [List.erase_cons_head]
    · have hbeq : (a == x) = false := beq_false_of_ne hax
      simp only [List.erase_cons, hbeq, Bool.false_eq_true, ↓reduceIte, List.length_cons]
      simp only [List.mem_cons] at hx
      rcases hx with rfl | ht
      · exact absurd rfl hax
      · have := ih ht
        omega

/-- Pigeonhole / inclusion cardinality bound for duplicate-free lists. -/
theorem nodup_subset_length_le {a b : List α} (ha : a.Nodup) (hsub : ∀ x ∈ a, x ∈ b) :
    a.length ≤ b.length := by
  induction a generalizing b with
  | nil => simp
  | cons x xs ih =>
    rw [List.nodup_cons] at ha
    rcases ha with ⟨hx_not, hxs⟩
    have hx_in_b : x ∈ b := hsub x (List.mem_cons_self ..)
    have hxs_sub : ∀ y ∈ xs, y ∈ b.erase x := by
      intro y hy
      have hne : y ≠ x := fun h => hx_not (h ▸ hy)
      exact mem_erase_of_ne (hsub y (List.mem_cons_of_mem x hy)) hne
    have hle := ih hxs hxs_sub
    have her := length_erase_of_mem hx_in_b
    simp only [List.length_cons]
    omega

/-- Disjoint union cardinality bound: if `a` and `b` are duplicate-free, disjoint, and
    contained in `u`, then `a.length + b.length ≤ u.length`. -/
theorem nodup_disjoint_add_le {a b u : List α}
    (ha : a.Nodup) (hb : b.Nodup)
    (hdisj : ∀ x ∈ a, x ∉ b)
    (ha_sub : ∀ x ∈ a, x ∈ u)
    (hb_sub : ∀ x ∈ b, x ∈ u) :
    a.length + b.length ≤ u.length := by
  have happ_nodup : (a ++ b).Nodup := nodup_append_of_disjoint ha hb hdisj
  have happ_sub : ∀ x ∈ a ++ b, x ∈ u := by
    intro x hx
    rw [List.mem_append] at hx
    rcases hx with h | h
    · exact ha_sub x h
    · exact hb_sub x h
  have hle := nodup_subset_length_le happ_nodup happ_sub
  rw [List.length_append] at hle
  exact hle

/-- Inclusion-exclusion lower bound on the intersection of two subsets of `V`. -/
theorem intersection_length_ge {V Q1 Q2 : List α}
    (hQ1_nd : Q1.Nodup) (hQ2_nd : Q2.Nodup)
    (hQ1_sub : ∀ x ∈ Q1, x ∈ V) (hQ2_sub : ∀ x ∈ Q2, x ∈ V) :
    Q1.length + Q2.length ≤ V.length + (Q1.filter (fun x => decide (x ∈ Q2))).length := by
  have hsplit := length_filter_add_not Q1 (fun x => decide (x ∈ Q2))
  have honly_nd : (Q1.filter (fun x => !decide (x ∈ Q2))).Nodup := nodup_filter hQ1_nd _
  have hdisj : ∀ x ∈ Q1.filter (fun x => !decide (x ∈ Q2)), x ∉ Q2 := by
    intro x hx
    have h := (List.mem_filter.mp hx).2
    simp only [Bool.not_eq_true', decide_eq_false_iff_not] at h
    exact h
  have honly_sub : ∀ x ∈ Q1.filter (fun x => !decide (x ∈ Q2)), x ∈ V := by
    intro x hx
    exact hQ1_sub x (List.mem_filter.mp hx).1
  have hunion := nodup_disjoint_add_le honly_nd hQ2_nd hdisj honly_sub hQ2_sub
  omega

/-- If a duplicate-free list `A` has strictly more elements than `B`, then `A` contains
    an element not in `B`. -/
theorem exists_mem_not_mem_of_length_gt {A B : List α}
    (hA : A.Nodup) (hgt : B.length < A.length) :
    ∃ x ∈ A, x ∉ B := by
  induction A generalizing B with
  | nil => simp at hgt
  | cons a t ih =>
    by_cases ha : a ∈ B
    · rw [List.nodup_cons] at hA
      rcases hA with ⟨ha_not, ht_nd⟩
      have her := length_erase_of_mem ha
      have hgt' : (B.erase a).length < t.length := by
        simp only [List.length_cons] at hgt
        omega
      rcases ih ht_nd hgt' with ⟨x, hxt, hx_not_er⟩
      have hne : x ≠ a := fun h => ha_not (h ▸ hxt)
      have hx_not_B : x ∉ B := fun hxB => hx_not_er (mem_erase_of_ne hxB hne)
      exact ⟨x, List.mem_cons_of_mem a hxt, hx_not_B⟩
    · exact ⟨a, List.mem_cons_self .., ha⟩

end ListCard

/-! ## Universal Quorum Intersection Theorems -/

/-- **Universal Quorum Intersection Size Theorem:**
    For ANY committee `V` of size `n`, ANY fault bound `f`, and ANY quorum threshold `q`
    satisfying `2 * q > n + f`, any two duplicate-free quorums `Q1, Q2 ⊆ V` of size `≥ q`
    intersect in at least `f + 1` validators. -/
theorem quorum_intersection_size {V Q1 Q2 : List ValidatorId} {n f q : Nat}
    (hV_len : V.length = n)
    (hQ1_nd : Q1.Nodup) (hQ2_nd : Q2.Nodup)
    (hQ1_sub : ∀ x ∈ Q1, x ∈ V) (hQ2_sub : ∀ x ∈ Q2, x ∈ V)
    (hQ1_len : Q1.length ≥ q) (hQ2_len : Q2.length ≥ q)
    (hBft : 2 * q > n + f) :
    (Q1.filter (fun x => decide (x ∈ Q2))).length ≥ f + 1 := by
  have h := intersection_length_ge hQ1_nd hQ2_nd hQ1_sub hQ2_sub
  omega

/-- **Universal Honest Quorum Intersection Theorem:**
    Under `2 * q > n + f` and at most `f` Byzantine validators `Byz`, any two quorums
    `Q1, Q2 ⊆ V` contain at least one **honest** validator `v ∈ Q1 ∧ v ∈ Q2 ∧ v ∉ Byz`. -/
theorem quorum_intersection_honest {V Q1 Q2 Byz : List ValidatorId} {n f q : Nat}
    (hV_len : V.length = n)
    (hQ1_nd : Q1.Nodup) (hQ2_nd : Q2.Nodup)
    (hQ1_sub : ∀ x ∈ Q1, x ∈ V) (hQ2_sub : ∀ x ∈ Q2, x ∈ V)
    (hQ1_len : Q1.length ≥ q) (hQ2_len : Q2.length ≥ q)
    (hByz_len : Byz.length ≤ f)
    (hBft : 2 * q > n + f) :
    ∃ v : ValidatorId, v ∈ Q1 ∧ v ∈ Q2 ∧ v ∉ Byz := by
  let inter := Q1.filter (fun x => decide (x ∈ Q2))
  have hinter_nd : inter.Nodup := nodup_filter hQ1_nd _
  have hinter_ge : inter.length ≥ f + 1 :=
    quorum_intersection_size hV_len hQ1_nd hQ2_nd hQ1_sub hQ2_sub hQ1_len hQ2_len hBft
  have hgt : Byz.length < inter.length := by omega
  rcases exists_mem_not_mem_of_length_gt hinter_nd hgt with ⟨v, hv_in, hv_honest⟩
  have hv_f := List.mem_filter.mp hv_in
  exact ⟨v, hv_f.1, decide_eq_true_eq.mp hv_f.2, hv_honest⟩

/-- **Single-Quorum Honest Member Theorem:**
    Under `q > f` and `|Byz| ≤ f`, every single quorum `Q ⊆ V`
    contains at least one honest validator. -/
theorem quorum_has_honest {Q Byz : List ValidatorId} {f q : Nat}
    (hQ_nd : Q.Nodup) (hQ_len : Q.length ≥ q)
    (hByz_len : Byz.length ≤ f) (hqf : q > f) :
    ∃ v : ValidatorId, v ∈ Q ∧ v ∉ Byz := by
  have hgt : Byz.length < Q.length := by omega
  exact exists_mem_not_mem_of_length_gt hQ_nd hgt

/-- **Post Fiat BFT Quorum Intersection Corollary (ALL `n ≥ 1`):**
    Instantiates `quorum_intersection_honest` with Post Fiat's exact `bftQuorumThreshold n`
    and `bftFaultTolerance n` for arbitrary committee size `n ≥ 1` (superseding the `n ≤ 20`
    brute-force loop in `consensus_v2.rs`). -/
theorem bft_quorum_intersection_honest {V Q1 Q2 Byz : List ValidatorId}
    (hn : V.length ≥ 1)
    (hQ1_nd : Q1.Nodup) (hQ2_nd : Q2.Nodup)
    (hQ1_sub : ∀ x ∈ Q1, x ∈ V) (hQ2_sub : ∀ x ∈ Q2, x ∈ V)
    (hQ1_len : Q1.length ≥ bftQuorumThreshold V.length)
    (hQ2_len : Q2.length ≥ bftQuorumThreshold V.length)
    (hByz_len : Byz.length ≤ bftFaultTolerance V.length) :
    ∃ v : ValidatorId, v ∈ Q1 ∧ v ∈ Q2 ∧ v ∉ Byz :=
  quorum_intersection_honest rfl hQ1_nd hQ2_nd hQ1_sub hQ2_sub hQ1_len hQ2_len hByz_len
    (bft_quorum_intersection_arith V.length hn)

end ConsensusV2
