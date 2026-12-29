import FastPayEpoch.Free

/-!
# A closing epoch ends ("The end does come", section 6)

This is about endless runs. The assumptions are those of A4 and of the rules, for the
validators that are honest in the epoch: they learn the committed history, they give the
End word when it is due, and an entry that one of them has to put into a block and that
stays valid is entered in the end. The last one is what `carried_out_gets_in` proves of the
queue. Faulty members may do or omit anything. `RunExists.lean` shows that such runs exist.
-/
namespace FastPayEpoch

/-- What an honest validator has to bring into a block: a certificate on its list, its End
word, and the handover itself. -/
def Held (P : Params) (w : World) (x : Item) : Prop :=
  (∃ v o, v ∉ P.bad (w.loc v).e ∧ o ∈ (w.loc v).hand ∧ x = .pay (w.loc v).e o) ∨
  (∃ v e, v ∉ P.bad e ∧ (v, e) ∈ w.endSaid ∧ x = .endWord v) ∨ x = .handover []

structure Run (P : Params) where
  at_ : Nat → World
  start : at_ 0 = World.init
  next : ∀ n, at_ (n + 1) = at_ n ∨ Step P (at_ n) (at_ (n + 1))
  /-- A validator that is honest in the running epoch learns the next committed entry in the
  end. It may have been faulty or behind before: a member hands in Ready only once it holds the
  full ledger (FPAY-24). -/
  learns : ∀ n v x, v ∉ P.bad (ep (at_ n).chain) →
    (x :: ((at_ n).loc v).vw) <:+ (at_ n).chain →
    ∃ k ≥ n, (x :: ((at_ n).loc v).vw) <:+ ((at_ k).loc v).vw
  /-- An honest validator that may give its End word, and goes on being allowed to, gives it
  in the end. -/
  says : ∀ n v e, v ∉ P.bad e → (∀ k ≥ n, ((at_ k).loc v).e = e ∧
    clos ((at_ k).loc v).vw = true ∧ ((at_ k).loc v).hand = []) → ∃ k ≥ n, (v, e) ∈ (at_ k).endSaid
  /-- An entry that an honest validator holds, and that stays valid until it is entered, is
  entered in the end. -/
  enters : ∀ n x, Held P (at_ n) x →
    (∀ k ≥ n, (∀ j, n ≤ j → j < k → (at_ (j + 1)).chain ≠ x :: (at_ j).chain) →
      Valid P (at_ k) x) →
    ∃ k ≥ n, (at_ (k + 1)).chain = x :: (at_ k).chain

variable {P : Params}

namespace Run
variable (r : Run P)

theorem steps {a b : Nat} (h : a ≤ b) : Steps P (r.at_ a) (r.at_ b) := by
  induction h with
  | refl => exact .refl
  | step _ ih =>
    rcases r.next _ with h | h
    · rw [h]; exact ih
    · exact .tail ih h

theorem reach (n : Nat) : Reach P (r.at_ n) := by
  have := r.steps (Nat.zero_le n)
  rw [r.start] at this
  exact Reach.init.steps this

end Run

theorem ep_cons_ne {x : Item} {l : List Item} (h : ep (x :: l) = ep l) :
    ∀ rs, x ≠ .handover rs := by
  intro rs hx; subst hx; simp [ep, bump] at h

theorem clos_same_epoch {m l : List Item} (c : clos l = true) (e : ep (m ++ l) = ep l) :
    clos (m ++ l) = true := by
  induction m with
  | nil => exact c
  | cons x m ih =>
    have h1 := ep_append m l
    have e' : ep (m ++ l) + bump x = ep l := e
    have ih := ih (by omega)
    cases x with
    | handover rs => simp only [bump] at e'; omega
    | closing => rfl
    | _ => simpa [clos] using ih

theorem ends_same_epoch {m l : List Item} {v : V} (h : v ∈ ends l) (e : ep (m ++ l) = ep l) :
    v ∈ ends (m ++ l) := by
  induction m with
  | nil => exact h
  | cons x m ih =>
    have h1 := ep_append m l
    have e' : ep (m ++ l) + bump x = ep l := e
    have ih := ih (by omega)
    cases x with
    | handover rs => simp only [bump] at e'; omega
    | endWord u => simp only [List.cons_append, ends]; exact List.mem_cons_of_mem _ ih
    | _ => simpa [ends] using ih

theorem votesMono {w w' : World} (s : Steps P w w') : ∀ x ∈ w.endSaid, x ∈ w'.endSaid := by
  induction s with
  | refl => exact fun _ h => h
  | tail _ s ih =>
    intro x hx
    have := ih x hx
    cases s <;> first | exact this | exact List.mem_cons_of_mem _ this

theorem Step.view {w w' : World} (s : Step P w w') (v : V) :
    (w.loc v).vw <:+ (w'.loc v).vw := by
  cases s with
  | commit u x h =>
    by_cases hu : v = u
    · subst hu; simp only [upd_same, recv_vw]; exact List.suffix_cons _ _
    · simp only [upd_ne _ _ hu]; exact List.suffix_refl _
  | lock u o h | vote u o h =>
    by_cases hu : v = u
    · subst hu; simp only [upd_same, Loc.locked]; exact List.suffix_refl _
    · simp only [upd_ne _ _ hu]; exact List.suffix_refl _
  | carry u o hc c ck co =>
    by_cases hu : v = u
    · subst hu; simp only [upd_same]; exact List.suffix_refl _
    · simp only [upd_ne _ _ hu]; exact List.suffix_refl _
  | badLoc u lock hand h =>
    by_cases hu : v = u
    · subst hu; simp only [upd_same]; exact List.suffix_refl _
    · simp only [upd_ne _ _ hu]; exact List.suffix_refl _
  | _ => exact List.suffix_refl _

theorem Steps.view {w w' : World} (s : Steps P w w') (v : V) :
    (w.loc v).vw <:+ (w'.loc v).vw := by
  induction s with
  | refl => exact List.suffix_refl _
  | tail _ s ih => exact ih.trans (s.view v)

/-- While an honest validator sees the epoch closing, its list only gets shorter: what is on
it later was on it before, in the same order. -/
theorem Step.hand_shrinks {w w' : World} (s : Step P w w') (v : V)
    (hv : v ∉ P.bad (w.loc v).e) (c : clos (w.loc v).vw = true) :
    ((w'.loc v).hand).Sublist (w.loc v).hand := by
  cases s with
  | commit u x h =>
    by_cases hu : v = u
    · subst hu
      simp only [upd_same]
      cases x with
      | handover rs => exact List.nil_sublist _
      | pay e o => exact List.filter_sublist
      | _ => exact List.Sublist.refl _
    · simp only [upd_ne _ _ hu]; exact List.Sublist.refl _
  | lock u o h | vote u o h =>
    by_cases hu : v = u
    · subst hu; simp only [upd_same, Loc.locked]; exact List.Sublist.refl _
    · simp only [upd_ne _ _ hu]; exact List.Sublist.refl _
  | carry u o hc cc ck co =>
    by_cases hu : v = u
    · subst hu; rw [hc] at c; cases c
    · simp only [upd_ne _ _ hu]; exact List.Sublist.refl _
  | badLoc u lock hand h =>
    by_cases hu : v = u
    · subst hu; exact absurd h hv
    · simp only [upd_ne _ _ hu]; exact List.Sublist.refl _
  | _ => exact List.Sublist.refl _

/-- The oldest certificate of an honest list is valid for the committed history, also if the
validator lags behind, until somebody has entered it. -/
theorem oldest_valid_or_in {w : World} (h : Reach P w) (v : V) (hv : v ∉ P.bad (w.loc v).e)
    (e : (w.loc v).e = ep w.chain) {a : List Order} {o : Order}
    (hh : (w.loc v).hand = a ++ [o]) :
    Item.pay (w.loc v).e o ∈ w.chain ∨ Valid P w (.pay (w.loc v).e o) := by
  by_cases inn : Item.pay (w.loc v).e o ∈ w.chain
  · exact .inl inn
  right
  have mem : o ∈ (w.loc v).hand := by rw [hh]; simp
  have I := inv h
  have ct := I.handCert v o hv mem
  have ck := (inv2 h).chk v o hv mem
  have un := parents_come_first h v hv hh
  rw [List.map_nil, List.nil_append] at un
  obtain ⟨m, hm⟩ := I.suf v
  have em : ep (m ++ (w.loc v).vw) = ep (w.loc v).vw := by rw [hm]; exact e.symm
  refine ⟨e, ct, ?_, ?_⟩
  · have := ck.same_epoch em
    rwa [hm] at this
  · intro q hq
    obtain ⟨hmade, hused⟩ := un q hq
    refine ⟨made_mono (fun x hx => (I.suf v).subset hx) hmade, fun now => ?_⟩
    rw [← hm] at now
    obtain ⟨e', o', h1, h2, h3⟩ := coin_leaves_only_by_certificate h hm.symm em now hused
    have hin : Item.pay e' o' ∈ w.chain := by rw [← hm]; exact List.mem_append.mpr (.inl h1)
    have hle : e' ≤ ep w.chain := I.tag.le hin
    have hge : ¬ e' < ep (w.loc v).vw := by
      intro lt
      have tg := I.tag
      rw [← hm] at tg hin
      exact hused (.inl ⟨e', o', tg.back hin lt, h2⟩)
    have ee : e' = (w.loc v).e := by
      have : (w.loc v).e = ep (w.loc v).vw := rfl
      omega
    rw [ee] at h3 hin
    have := I.oneCert h3 ct h2 hq
    rw [this] at hin
    exact inn hin

variable (r : Run P)

/-- A validator that is honest in the running epoch catches up with any part of the history. -/
theorem Run.catches_up {e : Nat} (v : V) (hv : v ∉ P.bad e) {n m : Nat}
    (stay : ∀ k ≥ n, ep (r.at_ k).chain = e) (hm : m ≥ n) :
    ∀ (d k : Nat), k ≥ m → (r.at_ m).chain.length ≤ ((r.at_ k).loc v).vw.length + d →
      ∃ j ≥ k, (r.at_ m).chain <:+ ((r.at_ j).loc v).vw := by
  intro d
  induction d with
  | zero =>
    intro k hk len
    exact ⟨k, Nat.le_refl _, List.suffix_of_suffix_length_le (r.steps hk).chain
      ((inv (r.reach k)).suf v) (by omega)⟩
  | succ d ih =>
    intro k hk len
    by_cases done : (r.at_ m).chain.length ≤ ((r.at_ k).loc v).vw.length
    · exact ⟨k, Nat.le_refl _, List.suffix_of_suffix_length_le (r.steps hk).chain
        ((inv (r.reach k)).suf v) done⟩
    obtain ⟨b, hb⟩ := (inv (r.reach k)).suf v
    have lc := (r.steps hk).chain.length_le
    rcases List.eq_nil_or_concat b with rfl | ⟨b', y, rfl⟩
    · rw [← hb] at lc; simp at lc; omega
    obtain ⟨j, hj, hj2⟩ := r.learns k v y (by rw [stay k (by omega)]; exact hv)
      ⟨b', by rw [← hb]; simp⟩
    have := hj2.length_le
    simp only [List.length_cons] at this
    obtain ⟨i, hi, rest⟩ := ih j (by omega) (by omega)
    exact ⟨i, by omega, rest⟩

theorem Run.catches {e : Nat} (v : V) (hv : v ∉ P.bad e) {n m : Nat}
    (stay : ∀ k ≥ n, ep (r.at_ k).chain = e) (hm : m ≥ n) :
    ∃ j ≥ m, (r.at_ m).chain <:+ ((r.at_ j).loc v).vw :=
  r.catches_up v hv stay hm _ m (Nat.le_refl _) (Nat.le_add_left _ _)

/-- A payment that the validator has seen in a block is no longer on its list. -/
theorem paid_not_on_list {w : World} (h : Reach P w) (v : V) (hv : v ∉ P.bad (w.loc v).e)
    {o : Order} (hp : Item.pay (w.loc v).e o ∈ (w.loc v).vw) : o ∉ (w.loc v).hand := by
  intro mem
  obtain ⟨a, b, hh⟩ := List.append_of_mem mem
  have un := parents_come_first h v hv hh
  have ck := (inv2 h).chk v o hv mem
  obtain ⟨q, hq⟩ := List.exists_mem_of_ne_nil _ ck.2.2.2.1
  exact (un q hq).2 (.inl ⟨_, o, List.mem_append.mpr (.inr hp), hq⟩)

/-- A sequence of numbers that never grows stands still in the end. -/
theorem settles_down (g : Nat → Nat) (n : Nat) (mono : ∀ a b, n ≤ a → a ≤ b → g b ≤ g a) :
    ∃ m ≥ n, ∀ k ≥ m, g k = g m := by
  have key : ∀ c m, m ≥ n → g m ≤ c → ∃ m' ≥ n, ∀ k ≥ m', g k = g m' := by
    intro c
    induction c with
    | zero =>
      intro m hm h0
      refine ⟨m, hm, fun k hk => ?_⟩
      have := mono m k hm hk
      omega
    | succ c ih =>
      intro m hm hc
      by_cases h : ∀ k ≥ m, g k = g m
      · exact ⟨m, hm, h⟩
      · simp only [Classical.not_forall] at h
        obtain ⟨k, hk, hne⟩ := h
        have := mono m k hm hk
        exact ih k (by omega) (by omega)
  exact key _ n (Nat.le_refl _) (Nat.le_refl _)

/-- Of an epoch that stays closing for ever: every honest validator gets its End word into
the history. -/
theorem Run.end_word_gets_in {e n : Nat} (stay : ∀ k ≥ n, ep (r.at_ k).chain = e)
    (cl : clos (r.at_ n).chain = true) (v : V) (hc : v ∈ P.com e) (hv : v ∉ P.bad e) :
    ∃ k ≥ n, v ∈ ends (r.at_ k).chain := by
  obtain ⟨n1, h1, up⟩ := r.catches v hv stay (Nat.le_refl n)
  -- from now on the validator is in the epoch and sees it closing
  have sees : ∀ k ≥ n1, (r.at_ n).chain <:+ ((r.at_ k).loc v).vw := fun k hk =>
    up.trans ((r.steps hk).view v)
  have ev : ∀ k ≥ n1, ((r.at_ k).loc v).e = e := by
    intro k hk
    have a := ep_suffix (sees k hk)
    have b := ep_suffix ((inv (r.reach k)).suf v)
    rw [stay n (Nat.le_refl _)] at a
    rw [stay k (by omega)] at b
    exact Nat.le_antisymm b a
  have cv : ∀ k ≥ n1, clos ((r.at_ k).loc v).vw = true := by
    intro k hk
    obtain ⟨m, hm⟩ := sees k hk
    have h2 : ep ((r.at_ k).loc v).vw = e := ev k hk
    rw [← hm] at h2 ⊢
    exact clos_same_epoch cl (h2.trans (stay n (Nat.le_refl _)).symm)
  have hon : ∀ k ≥ n1, v ∉ P.bad ((r.at_ k).loc v).e := fun k hk => by rw [ev k hk]; exact hv
  -- its list only gets shorter, so in the end it stays the same
  have shrink : ∀ a b, n1 ≤ a → a ≤ b →
      (((r.at_ b).loc v).hand).Sublist ((r.at_ a).loc v).hand := by
    intro a b ha hab
    induction hab with
    | refl => exact List.Sublist.refl _
    | @step b hb ih =>
      have hb' : n1 ≤ b := Nat.le_trans ha hb
      rcases r.next b with h | h
      · rw [h]; exact ih
      · exact (h.hand_shrinks v (hon b hb') (cv b hb')).trans ih
  obtain ⟨n2, h2, same⟩ := settles_down (fun k => ((r.at_ k).loc v).hand.length) n1
    fun a b ha hab => (shrink a b ha hab).length_le
  have fixed : ∀ k ≥ n2, ((r.at_ k).loc v).hand = ((r.at_ n2).loc v).hand := fun k hk =>
    (shrink n2 k h2 hk).eq_of_length (same k hk)
  -- so it is empty: the oldest certificate would get in and leave the list
  have empty : ((r.at_ n2).loc v).hand = [] := by
    rcases List.eq_nil_or_concat ((r.at_ n2).loc v).hand with h | ⟨a, o, h⟩
    · exact h
    exfalso
    have hh : ∀ k ≥ n2, ((r.at_ k).loc v).hand = a ++ [o] := fun k hk =>
      (fixed k hk).trans (by simpa using h)
    have never : ∀ k ≥ n2, Item.pay e o ∉ (r.at_ k).chain := by
      intro k hk inn
      obtain ⟨j, hj, hs⟩ := r.catches v hv stay (by omega : k ≥ n)
      have hp : Item.pay ((r.at_ j).loc v).e o ∈ ((r.at_ j).loc v).vw := by
        rw [ev j (by omega)]; exact hs.subset inn
      exact paid_not_on_list (r.reach j) v (hon j (by omega)) hp
        (by rw [hh j (by omega)]; simp)
    obtain ⟨k, hk, hin⟩ := r.enters n2 (.pay e o)
      (.inl ⟨v, o, hon n2 h2, by rw [hh n2 (Nat.le_refl _)]; simp, by rw [ev n2 h2]⟩) (by
        intro k hk _
        have := oldest_valid_or_in (r.reach k) v (hon k (by omega))
          (by rw [ev k (by omega), stay k (by omega)]) (hh k hk)
        rw [ev k (by omega)] at this
        exact this.resolve_left (never k hk))
    exact never (k + 1) (by omega) (by rw [hin]; exact List.mem_cons_self)
  -- the End word is given and gets in
  obtain ⟨n3, h3, said⟩ := r.says n2 v e hv fun k hk =>
    ⟨ev k (by omega), cv k (by omega), (fixed k hk).trans empty⟩
  apply Classical.byContradiction
  intro no
  have no : ∀ k ≥ n, v ∉ ends (r.at_ k).chain := fun k hk hin => no ⟨k, hk, hin⟩
  obtain ⟨k, hk, hin⟩ := r.enters n3 (.endWord v) (.inr (.inl ⟨v, e, hv, said, rfl⟩)) (by
    intro k hk _
    have he := stay k (by omega)
    refine ⟨?_, by rw [he]; exact hc, no k (by omega), ?_⟩
    · obtain ⟨m, hm⟩ := (r.steps (by omega : n ≤ k)).chain
      rw [← hm] at he ⊢
      exact clos_same_epoch cl (he.trans (stay n (Nat.le_refl _)).symm)
    · rw [he]; exact votesMono (r.steps hk) _ said)
  exact no (k + 1) (by omega) (by rw [hin]; exact List.mem_cons_self)

/-- **8. A closing epoch ends** (FPAY-25 to 27, "The end does come"): whatever the faulty
members do or omit, a history that is closing reaches the next epoch. -/
theorem closing_epoch_ends (n : Nat) (cl : clos (r.at_ n).chain = true) :
    ∃ k ≥ n, ep (r.at_ k).chain > ep (r.at_ n).chain := by
  apply Classical.byContradiction
  intro no
  have stay : ∀ k ≥ n, ep (r.at_ k).chain = ep (r.at_ n).chain := by
    intro k hk
    have := ep_suffix (r.steps hk).chain
    have : ¬ ep (r.at_ k).chain > ep (r.at_ n).chain := fun h => no ⟨k, hk, h⟩
    omega
  obtain ⟨vs, nd, len, mem⟩ := honest_members P (ep (r.at_ n).chain)
  -- all End words of the honest members stand in the history at one time
  have keep : ∀ (v : V) (a b : Nat), n ≤ a → a ≤ b → v ∈ ends (r.at_ a).chain →
      v ∈ ends (r.at_ b).chain := by
    intro v a b ha hab hin
    obtain ⟨m, hm⟩ := (r.steps hab).chain
    have := stay b (by omega)
    rw [← hm] at this ⊢
    exact ends_same_epoch hin (this.trans (stay a ha).symm)
  have all : ∀ l : List V, (∀ v ∈ l, v ∈ vs) →
      ∃ k ≥ n, ∀ v ∈ l, v ∈ ends (r.at_ k).chain := by
    intro l
    induction l with
    | nil => exact fun _ => ⟨n, Nat.le_refl _, fun _ h => by cases h⟩
    | cons v l ih =>
      intro h
      obtain ⟨a, ha, h1⟩ := ih fun u hu => h u (List.mem_cons_of_mem _ hu)
      have hv := mem v (h v List.mem_cons_self)
      obtain ⟨b, hb, h2⟩ := r.end_word_gets_in stay cl v hv.1 hv.2
      refine ⟨max a b, by omega, fun u hu => ?_⟩
      rcases List.mem_cons.mp hu with rfl | hu
      · exact keep _ b _ hb (Nat.le_max_right ..) h2
      · exact keep _ a _ ha (Nat.le_max_left ..) (h1 u hu)
  obtain ⟨m, hm, words⟩ := all vs fun _ h => h
  obtain ⟨k, hk, hin⟩ := r.enters m (.handover []) (.inr (.inr rfl)) (by
    intro k hk _
    refine ⟨⟨?_, ?_⟩, fun _ h => by cases h⟩
    · obtain ⟨a, ha⟩ := (r.steps (by omega : n ≤ k)).chain
      have := stay k (by omega)
      rw [← ha] at this ⊢
      exact clos_same_epoch cl this
    · rw [stay k (by omega), ← len]
      exact nodup_subset_length_le nd fun v hv => keep v m k hm hk (words v hv))
  have h1 := stay (k + 1) (by omega)
  have h2 := stay k (by omega)
  rw [hin] at h1
  simp only [ep, bump] at h1
  omega

end FastPayEpoch
