/-!
Counting members of a finite group, without any library.

`AtLeast k L P`: there are `k` different entries of `L` with `P`.
`AtMost k L P`: there are no `k + 1` different ones.
-/

namespace CobaltV2

open Classical

variable {N : Type}

def AtLeast (k : Nat) (L : List N) (P : N → Prop) : Prop :=
  ∃ l : List N, l.Nodup ∧ (∀ x ∈ l, x ∈ L ∧ P x) ∧ k ≤ l.length

def AtMost (k : Nat) (L : List N) (P : N → Prop) : Prop :=
  ∀ l : List N, l.Nodup → (∀ x ∈ l, x ∈ L ∧ P x) → l.length ≤ k

theorem length_le_of_subset {l m : List N} (hl : l.Nodup) (h : ∀ x ∈ l, x ∈ m) :
    l.length ≤ m.length := by
  induction l generalizing m with
  | nil => exact Nat.zero_le _
  | cons a l ih =>
    have ha : a ∈ m := h a (List.mem_cons_self ..)
    have hnot : a ∉ l := (List.nodup_cons.mp hl).1
    have hsub : ∀ x ∈ l, x ∈ m.erase a := by
      intro x hx
      have hne : x ≠ a := fun e => hnot (e ▸ hx)
      exact (List.mem_erase_of_ne hne).mpr (h x (List.mem_cons_of_mem _ hx))
    have hlen := ih (List.nodup_cons.mp hl).2 hsub
    have he := List.length_erase_of_mem ha
    have hpos : 0 < m.length := List.length_pos_of_mem ha
    simp only [List.length_cons]
    omega

theorem length_filter_split (l : List N) (p : N → Bool) :
    (l.filter p).length + (l.filter fun x => !p x).length = l.length := by
  induction l with
  | nil => rfl
  | cons a l ih =>
    cases h : p a <;> simp [h] at ih ⊢ <;> omega

theorem nodup_filter {l : List N} (h : l.Nodup) (p : N → Bool) : (l.filter p).Nodup :=
  List.Pairwise.filter _ h

theorem AtLeast.mono {k : Nat} {L : List N} {P Q : N → Prop}
    (h : AtLeast k L P) (hPQ : ∀ x ∈ L, P x → Q x) : AtLeast k L Q := by
  obtain ⟨l, hn, hm, hk⟩ := h
  exact ⟨l, hn, fun x hx => ⟨(hm x hx).1, hPQ x (hm x hx).1 (hm x hx).2⟩, hk⟩

theorem AtLeast.weaken {j k : Nat} {L : List N} {P : N → Prop}
    (h : AtLeast k L P) (hjk : j ≤ k) : AtLeast j L P := by
  obtain ⟨l, hn, hm, hk⟩ := h
  exact ⟨l, hn, hm, Nat.le_trans hjk hk⟩

theorem AtMost.mono {j k : Nat} {L : List N} {P Q : N → Prop}
    (h : AtMost k L P) (hQP : ∀ x ∈ L, Q x → P x) (hjk : k ≤ j) : AtMost j L Q := by
  intro l hn hm
  exact Nat.le_trans
    (h l hn fun x hx => ⟨(hm x hx).1, hQP x (hm x hx).1 (hm x hx).2⟩) hjk

theorem not_atMost {k : Nat} {L : List N} {P : N → Prop} (h : ¬ AtMost k L P) :
    AtLeast (k + 1) L P := by
  unfold AtMost at h
  simp only [Classical.not_forall] at h
  obtain ⟨l, hn, hm, hk⟩ := h
  exact ⟨l, hn, hm, by omega⟩

theorem atMost_of_not_atLeast {k : Nat} {L : List N} {P : N → Prop}
    (h : ¬ AtLeast (k + 1) L P) : AtMost k L P := by
  intro l hn hm
  apply Classical.byContradiction
  intro hk
  exact h ⟨l, hn, hm, by omega⟩

/-- One with `P`, as soon as there are more than can have `Q` that all have `P` or `Q`. -/
theorem AtLeast.split {k t : Nat} {L : List N} {P Q : N → Prop}
    (h : AtLeast k L P) (hQ : AtMost t L Q) :
    AtLeast (k - t) L fun x => P x ∧ ¬ Q x := by
  obtain ⟨l, hn, hm, hk⟩ := h
  refine ⟨l.filter fun x => !decide (Q x), nodup_filter hn _, ?_, ?_⟩
  · intro x hx
    have hx' := List.mem_filter.mp hx
    exact ⟨(hm x hx'.1).1, (hm x hx'.1).2, by simpa using hx'.2⟩
  · have hq := hQ (l.filter fun x => decide (Q x)) (nodup_filter hn _) (by
      intro x hx
      have hx' := List.mem_filter.mp hx
      exact ⟨(hm x hx'.1).1, by simpa using hx'.2⟩)
    have := length_filter_split l fun x => decide (Q x)
    omega

theorem AtLeast.exists {k : Nat} {L : List N} {P : N → Prop}
    (h : AtLeast k L P) (hk : 0 < k) : ∃ x ∈ L, P x := by
  obtain ⟨l, _, hm, hlen⟩ := h
  cases l with
  | nil => simp at hlen; omega
  | cons a l => exact ⟨a, hm a (List.mem_cons_self ..)⟩

/-- Two groups of `a` and `b` members out of `L` share `a + b - |L|` members. -/
theorem AtLeast.overlap {a b : Nat} {L : List N} {P Q : N → Prop}
    (hP : AtLeast a L P) (hQ : AtLeast b L Q) :
    AtLeast (a + b - L.length) L fun x => P x ∧ Q x := by
  obtain ⟨l, hn, hm, ha⟩ := hP
  obtain ⟨m, hn', hm', hb⟩ := hQ
  refine ⟨l.filter fun x => decide (x ∈ m), nodup_filter hn _, ?_, ?_⟩
  · intro x hx
    have hx' := List.mem_filter.mp hx
    exact ⟨(hm x hx'.1).1, (hm x hx'.1).2, (hm' x (by simpa using hx'.2)).2⟩
  · have hrest : ((l.filter fun x => !decide (x ∈ m)) ++ m).length ≤ L.length := by
      apply length_le_of_subset
      · refine List.pairwise_append.mpr ⟨nodup_filter hn _, hn', ?_⟩
        intro x hx y hy hxy
        have hx' := List.mem_filter.mp hx
        exact (by simpa using hx'.2 : ¬ x ∈ m) (hxy ▸ hy)
      · intro x hx
        rcases List.mem_append.mp hx with hx | hx
        · exact (hm x (List.mem_filter.mp hx).1).1
        · exact (hm' x hx).1
    have hs := length_filter_split l fun x => decide (x ∈ m)
    simp only [List.length_append] at hrest
    omega

/-- If `k` members of `L` have `P`, at most `|L| - k` do not. -/
theorem AtLeast.rest {k : Nat} {L : List N} {P : N → Prop}
    (h : AtLeast k L P) : AtMost (L.length - k) L fun x => ¬ P x := by
  intro l hn hm
  have hboth := h.overlap (Q := fun x => ¬ P x) ⟨l, hn, hm, Nat.le_refl _⟩
  apply Classical.byContradiction
  intro hk
  obtain ⟨x, _, hx⟩ := hboth.exists (by omega)
  exact hx.2 hx.1

/-- If at most `k` of the different entries of `L` lack `P`, the others have it. -/
theorem AtMost.rest {k : Nat} {L : List N} {P : N → Prop} (hL : L.Nodup)
    (h : AtMost k L fun x => ¬ P x) : AtLeast (L.length - k) L P := by
  have hall : AtLeast L.length L fun _ => True :=
    ⟨L, hL, fun x hx => ⟨hx, trivial⟩, Nat.le_refl _⟩
  exact (hall.split h).mono fun x _ hx => Classical.not_not.mp hx.2

end CobaltV2
