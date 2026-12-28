import CobaltV2.Slots

/-!
COB-20 with the paragraph "How often" of Appendix A: how many messages of one sender count.

Of most types a receiver counts one for each run or round. An honest validator sends no second
one: `echo_once`, `ready_once`, `elect_once`, `finish_once`, `conf_once`, `check_once` and
`aux_once` below. Of the CONT messages of one round it counts only sets that fit together, where
one contains the other. Here it is shown that no message of an honest sender is lost by this.
-/

namespace CobaltV2

variable {N : Type} {net : Net N}

theorem Binary.aux_once {w : World N Binary.Msg} (hw : Reachable net (Binary.rule net) w)
    {i : N} {x y : Bool} {r : Nat} (hx : w.did i (.aux x r)) (hy : w.did i (.aux y r)) :
    x = y := by
  have h := hw.once (kind := fun m => match m with | .aux _ r => some r | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk
      subst hk'
      exact hr.2 _ hd) hx hy rfl rfl
  injection h

namespace Floods

variable {V K : Type}

/-- One of the two sets contains the other. -/
def Fits (C D : List V) : Prop := (∀ A ∈ C, A ∈ D) ∨ ∀ A ∈ D, A ∈ C

theorem Fits.symm {C D : List V} (h : Fits C D) : Fits D C := Or.symm h

/-- `values` only grows. -/
theorem values_grow {v w : World N (Value.Msg V K)} (hle : v.Le w) {i : N} {r : Nat} {A : V}
    (h : Value.values net i (v.did i) (v.got i) r A) :
    Value.values net i (w.did i) (w.got i) r A := by
  cases r with
  | zero => exact hle.did _ _ h
  | succ r => exact h.later hle

/-- Any two CONT sets that an honest validator sends in a round fit together. -/
theorem honest_conts_fit {rank : K → V → Nat} {w : World N (Value.Msg V K)}
    (hw : Reachable net (Value.rule net rank) w) {i : N} {C D : List V} {r : Nat}
    (hC : w.did i (.cont C r)) (hD : w.did i (.cont D r)) : Fits C D := by
  have inside : ∀ {v : World N (Value.Msg V K)}, Reachable net (Value.rule net rank) v →
      ∀ {E : List V}, v.did i (.cont E r) →
      ∀ A ∈ E, Value.values net i (v.did i) (v.got i) r A := by
    intro v hv E hE A hA
    obtain ⟨u, _, hle, _, hr⟩ := hv.justified hE
    exact values_grow hle ((hr.1 A).mp hA)
  induction hw with
  | start => exact hC.elim
  | step hv hs ih =>
    cases hs with
    | act a m _ hr =>
      rcases hC with hC | ⟨rfl, rfl⟩
      · rcases hD with hD | ⟨rfl, rfl⟩
        · exact ih hC hD
        · exact .inl fun A hA => (hr.1 A).mpr (inside hv hC A hA)
      · rcases hD with hD | ⟨_, hD⟩
        · exact .inr fun A hA => (hr.1 A).mpr (inside hv hD A hA)
        · cases hD
          exact .inl fun _ h => h
    | deliver _ _ _ _ => exact ih hC hD

/-- The same inside a slot, where COB-10 runs together with everything else. -/
theorem honest_conts_fit_in_slot {A : Type} {p : Slots.Params N A K}
    {w : World N (Slots.Msg N A K)} (hw : Reachable net (Slots.rule net p) w) {i : N} {k r : Nat}
    {C D : List (A × Nat)} (hC : w.did i (.val k (.cont C r)))
    (hD : w.did i (.val k (.cont D r))) : Fits C D :=
  honest_conts_fit (Slots.val_run hw k) hC hD

/-- After a restart a validator may have lost mail and know fewer values. It then sends a CONT
only if its set contains the last one it sent. By this rule alone all its sets fit together. -/
theorem restart_fits {sent : Nat → List V} (h : ∀ n, ∀ A ∈ sent n, A ∈ sent (n + 1))
    (m n : Nat) : Fits (sent m) (sent n) := by
  have grow : ∀ a c, ∀ A ∈ sent a, A ∈ sent (a + c) := by
    intro a c
    induction c with
    | zero => exact fun _ h => h
    | succ c ih => exact fun A hA => h _ A (ih A hA)
  rcases Nat.le_total m n with hmn | hmn
  · exact .inl (by have := grow m (n - m); rwa [show m + (n - m) = n by omega] at this)
  · exact .inr (by have := grow n (m - n); rwa [show n + (m - n) = m by omega] at this)

open Classical in
/-- What a receiver counts of the CONT sets of one sender in one round, in the order in which
they arrive: a set counts if it fits with every set counted before. The last one stands first. -/
noncomputable def counted : List (List V) → List (List V)
  | [] => []
  | C :: L => if ∀ D ∈ counted L, Fits C D then C :: counted L else counted L

/-- No message of an honest sender is lost: if all sets that arrive fit together, all of them
count, in whatever order and however often they arrive. -/
theorem all_count (L : List (List V)) (h : ∀ C ∈ L, ∀ D ∈ L, Fits C D) : counted L = L := by
  induction L with
  | nil => rfl
  | cons C L ih =>
    have hL := ih fun D hD E hE => h D (List.mem_cons_of_mem _ hD) E (List.mem_cons_of_mem _ hE)
    rw [counted, hL]
    exact if_pos fun D hD => h C (List.mem_cons_self ..) D (List.mem_cons_of_mem _ hD)

/-- What arrives from an honest validator all counts. -/
theorem honest_all_count {rank : K → V → Nat} {w : World N (Value.Msg V K)}
    (hw : Reachable net (Value.rule net rank) w) {i j : N} (hj : ¬ net.liar j) {r : Nat}
    (L : List (List V)) (hL : ∀ C ∈ L, w.got i j (.cont C r)) : counted L = L :=
  all_count L fun C hC D hD => honest_conts_fit hw
    ((hw.authentic (hL C hC)).resolve_left hj) ((hw.authentic (hL D hD)).resolve_left hj)

theorem counted_sub (L : List (List V)) : ∀ C ∈ counted L, C ∈ L := by
  induction L with
  | nil => exact fun _ h => h
  | cons D L ih =>
    intro C hC
    simp only [counted] at hC
    split at hC
    · rcases List.mem_cons.mp hC with rfl | hC
      · exact List.mem_cons_self ..
      · exact List.mem_cons_of_mem _ (ih C hC)
    · exact List.mem_cons_of_mem _ (ih C hC)

/-- Also of a liar only sets that fit together count. -/
theorem counted_fit (L : List (List V)) : ∀ C ∈ counted L, ∀ D ∈ counted L, Fits C D := by
  induction L with
  | nil => exact fun _ h => nomatch h
  | cons E L ih =>
    simp only [counted]
    split
    · next hE =>
      intro C hC D hD
      rcases List.mem_cons.mp hC with h1 | h1
      · rcases List.mem_cons.mp hD with h2 | h2
        · rw [h1, h2]
          exact .inl fun _ h => h
        · rw [h1]
          exact hE D h2
      · rcases List.mem_cons.mp hD with h2 | h2
        · rw [h2]
          exact (hE C h1).symm
        · exact ih C h1 D h2
    · exact ih

end Floods

end CobaltV2
