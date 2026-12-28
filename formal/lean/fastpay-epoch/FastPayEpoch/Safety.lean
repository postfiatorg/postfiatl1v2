import FastPayEpoch.World

namespace FastPayEpoch

/-! ### Small facts -/

theorem two_quorums (P : Params) (e : Nat) {a b : List V} (na : a.Nodup) (nb : b.Nodup)
    (la : a.length ≥ P.q e) (lb : b.length ≥ P.q e)
    (sa : ∀ v ∈ a, v ∈ P.com e) (sb : ∀ v ∈ b, v ∈ P.com e) :
    ∃ v, v ∈ a ∧ v ∈ b ∧ v ∉ P.bad e := by
  have hq : 2 * P.q e > (P.com e).length + P.f := expectedQuorum_bft_bound _ _ (P.bft e)
  obtain ⟨v, _, h1, h2, h3⟩ :=
    quorum_intersection_honest na nb sa sb la lb (P.bad_le e) hq
  exact ⟨v, h1, h2, h3⟩

theorem ep_append (a l : List Item) : ep l ≤ ep (a ++ l) := by
  induction a with
  | nil => exact Nat.le_refl _
  | cons x a ih => simp only [List.cons_append, ep]; omega

theorem ep_suffix {l m : List Item} (h : l <:+ m) : ep l ≤ ep m := by
  obtain ⟨a, rfl⟩ := h
  exact ep_append a l

/-- Every payment in the history carries the epoch in which it was entered. -/
def Tagged : List Item → Prop
  | [] => True
  | x :: l => (∀ e o, x = .pay e o → e = ep l) ∧ Tagged l

theorem Tagged.suffix {l m : List Item} (h : l <:+ m) (t : Tagged m) : Tagged l := by
  obtain ⟨a, rfl⟩ := h
  induction a with
  | nil => exact t
  | cons x a ih => exact ih t.2

theorem Tagged.le {l : List Item} (t : Tagged l) {e : Nat} {o : Order}
    (h : Item.pay e o ∈ l) : e ≤ ep l := by
  induction l with
  | nil => cases h
  | cons x l ih =>
    rw [List.mem_cons] at h
    simp only [ep]
    rcases h with h | h
    · have := t.1 e o h.symm
      omega
    · have := ih t.2 h
      omega

/-- A payment of an epoch that a view has already left stands in that view. -/
theorem Tagged.back {a l : List Item} (t : Tagged (a ++ l)) {e : Nat} {o : Order}
    (h : Item.pay e o ∈ a ++ l) (lt : e < ep l) : Item.pay e o ∈ l := by
  induction a with
  | nil => exact h
  | cons x a ih =>
    rw [List.cons_append, List.mem_cons] at h
    rcases h with h | h
    · have h1 : e = ep (a ++ l) := t.1 e o h.symm
      have h2 := ep_append a l
      omega
    · exact ih t.2 h

/-- The certificates of a hand-in list can be carried out one after another. -/
def WF (P : Params) (e : Nat) (vw : List Item) : List Order → Prop
  | [] => True
  | o :: h => Unspent P (h.map (.pay e) ++ vw) o ∧ WF P e vw h

theorem made_mono {P : Params} {l m : List Item} (h : ∀ x ∈ l, x ∈ m) {r : Ref}
    (d : made P l r) : made P m r := by
  rcases d with d | d | ⟨e, o, a, b⟩
  · exact .inl d
  · exact .inr (.inl (h _ d))
  · exact .inr (.inr ⟨e, o, h _ a, b⟩)

theorem WF.other {P : Params} {e : Nat} {vw : List Item} {x : Item}
    (hx : ∀ e o, x ≠ .pay e o) (hy : ∀ rs, x ≠ .handover rs) : ∀ {h : List Order}, WF P e vw h → WF P e (x :: vw) h
  | [], _ => trivial
  | o :: h, w => by
    refine ⟨?_, WF.other hx hy w.2⟩
    intro r hr
    obtain ⟨m, u⟩ := w.1 r hr
    refine ⟨made_mono ?_ m, ?_⟩
    · intro y hy
      rw [List.mem_append] at hy ⊢
      exact hy.imp id (List.mem_cons_of_mem _)
    · rintro (⟨e', o', a, b⟩ | ⟨rs, a, b⟩)
      · rw [List.mem_append, List.mem_cons] at a
        rcases a with a | a | a
        · exact u (.inl ⟨e', o', List.mem_append.mpr (.inl a), b⟩)
        · exact hx _ _ a.symm
        · exact u (.inl ⟨e', o', List.mem_append.mpr (.inr a), b⟩)
      · rw [List.mem_append, List.mem_cons] at a
        rcases a with a | a | a
        · exact u (.inr ⟨rs, List.mem_append.mpr (.inl a), b⟩)
        · exact hy _ a.symm
        · exact u (.inr ⟨rs, List.mem_append.mpr (.inr a), b⟩)

/-- A block entry for `c` leaves the rest of the list executable, in the same order. -/
theorem WF.pay {P : Params} {e : Nat} {vw : List Item} {c : Order} :
    ∀ {h : List Order}, (∀ o ∈ h, ∀ r, r ∈ o.ins → r ∈ c.ins → o = c) → WF P e vw h →
      WF P e (.pay e c :: vw) (h.filter (fun y => decide (y ≠ c)))
  | [], _, _ => trivial
  | o :: h, nc, w => by
    have ih := WF.pay (fun o' ho => nc o' (List.mem_cons_of_mem _ ho)) w.2
    by_cases eq : o = c
    · rw [List.filter_cons_of_neg (by simp [eq])]
      exact ih
    · rw [List.filter_cons_of_pos (by simp [eq])]
      refine ⟨?_, ih⟩
      intro r hr
      obtain ⟨m, u⟩ := w.1 r hr
      constructor
      · refine made_mono ?_ m
        intro y hy
        rw [List.mem_append] at hy
        rw [List.mem_append, List.mem_cons]
        rcases hy with hy | hy
        · obtain ⟨z, hz, rfl⟩ := List.mem_map.mp hy
          by_cases hzc : z = c
          · exact .inr (.inl (by rw [hzc]))
          · exact .inl (List.mem_map.mpr ⟨z, List.mem_filter.mpr ⟨hz, by simp [hzc]⟩, rfl⟩)
        · exact .inr (.inr hy)
      · rintro (⟨e', o', a, b⟩ | ⟨rs, a, b⟩)
        · rw [List.mem_append, List.mem_cons] at a
          rcases a with a | a | a
          · obtain ⟨z, hz, hzz⟩ := List.mem_map.mp a
            exact u (.inl ⟨e', o', List.mem_append.mpr
              (.inl (List.mem_map.mpr ⟨z, (List.mem_filter.mp hz).1, hzz⟩)), b⟩)
          · injection a with _ a
            subst a
            exact eq (nc o (List.mem_cons_self) r hr b)
          · exact u (.inl ⟨e', o', List.mem_append.mpr (.inr a), b⟩)
        · rw [List.mem_append, List.mem_cons] at a
          rcases a with a | a | a
          · obtain ⟨_, _, hzz⟩ := List.mem_map.mp a; cases hzz
          · cases a
          · exact u (.inr ⟨rs, List.mem_append.mpr (.inr a), b⟩)

theorem Cert.mono {P : Params} {w w' : World} {e : Nat} {o : Order}
    (hs : ∀ x ∈ w.signed, x ∈ w'.signed) (hv : ∀ x ∈ w.votes, x ∈ w'.votes)
    (c : Cert P w e o) : Cert P w' e o := by
  obtain ⟨s, vs, a, b, d⟩ := c
  exact ⟨hs _ s, vs, a, b, fun v h => ⟨(d v h).1, hv _ (d v h).2⟩⟩

/-! ### The invariant -/

structure Inv (P : Params) (w : World) : Prop where
  suf : ∀ v, (w.loc v).vw <:+ w.chain
  tag : Tagged w.chain
  voteLe : ∀ v e o, v ∉ P.bad e → (v, e, o) ∈ w.votes → e ≤ (w.loc v).e
  voteLock : ∀ v o, v ∉ P.bad (w.loc v).e → (v, (w.loc v).e, o) ∈ w.votes →
    ∀ r ∈ o.ins, (w.loc v).lock r = some o
  voteOne : ∀ v e o o' r, v ∉ P.bad e → (v, e, o) ∈ w.votes → (v, e, o') ∈ w.votes →
    r ∈ o.ins → r ∈ o'.ins → o = o'
  rcLe : ∀ v e o, v ∉ P.bad e → (v, e, o) ∈ w.rcpts → e ≤ (w.loc v).e
  rcIn : ∀ v o, v ∉ P.bad (w.loc v).e → (v, (w.loc v).e, o) ∈ w.rcpts →
    o ∈ (w.loc v).hand ∨ Item.pay (w.loc v).e o ∈ (w.loc v).vw
  endLe : ∀ v e, v ∉ P.bad e → (v, e) ∈ w.endSaid → e ≤ (w.loc v).e
  endNow : ∀ v, v ∉ P.bad (w.loc v).e → (v, (w.loc v).e) ∈ w.endSaid →
    clos (w.loc v).vw = true ∧ (w.loc v).hand = []
  endAll : ∀ v e o, v ∉ P.bad e → (v, e) ∈ w.endSaid → (v, e, o) ∈ w.rcpts →
    Item.pay e o ∈ w.chain
  handCert : ∀ v o, v ∉ P.bad (w.loc v).e → o ∈ (w.loc v).hand → Cert P w (w.loc v).e o
  handWF : ∀ v, v ∉ P.bad (w.loc v).e → WF P (w.loc v).e (w.loc v).vw (w.loc v).hand
  chainCert : ∀ e o, Item.pay e o ∈ w.chain → Cert P w e o
  endsOk : (ends w.chain).Nodup ∧
    ∀ v ∈ ends w.chain, v ∈ P.com (ep w.chain) ∧ (v, ep w.chain) ∈ w.endSaid
  done : ∀ e, e < ep w.chain → ∃ vs : List V, vs.Nodup ∧ vs.length ≥ P.q e ∧
    ∀ v ∈ vs, v ∈ P.com e ∧ (v, e) ∈ w.endSaid

/-- **No coin has two certificates in one epoch** (FPAY-9), from the invariant. -/
theorem Inv.oneCert {P : Params} {w : World} (I : Inv P w) {e : Nat} {o o' : Order} {r : Ref}
    (c : Cert P w e o) (c' : Cert P w e o') (h : r ∈ o.ins) (h' : r ∈ o'.ins) : o = o' := by
  obtain ⟨_, a, na, la, ma⟩ := c
  obtain ⟨_, b, nb, lb, mb⟩ := c'
  obtain ⟨v, va, vb, hv⟩ := two_quorums P e na nb (by omega) (by omega)
    (fun v h => (ma v h).1) (fun v h => (mb v h).1)
  exact I.voteOne v e o o' r hv (ma v va).2 (mb v vb).2 h h'

theorem inv_init (P : Params) : Inv P World.init where
  suf _ := List.suffix_refl _
  tag := trivial
  voteLe _ _ _ _ h := by cases h
  voteLock _ _ _ h := by cases h
  voteOne _ _ _ _ _ _ h := by cases h
  rcLe _ _ _ _ h := by cases h
  rcIn _ _ _ h := by cases h
  endLe _ _ _ h := by cases h
  endNow _ _ h := by cases h
  endAll _ _ _ _ h := by cases h
  handCert _ _ _ h := by cases h
  handWF _ _ := trivial
  chainCert _ _ h := by cases h
  endsOk := ⟨List.nodup_nil, fun _ h => by cases h⟩
  done _ h := by cases h

@[simp] theorem upd_same (g : V → Loc) (v : V) (L : Loc) : upd g v L v = L := by simp [upd]
theorem upd_ne (g : V → Loc) {v u : V} (L : Loc) (h : u ≠ v) : upd g v L u = g u := by
  simp [upd, h]

theorem recv_vw (L : Loc) (x : Item) : (recv L x).vw = x :: L.vw := by
  cases x <;> rfl

theorem inv_commit {P : Params} {w : World} (I : Inv P w) (v : V) (x : Item)
    (h : (x :: (w.loc v).vw) <:+ w.chain) :
    Inv P { w with loc := upd w.loc v (recv (w.loc v) x) } := by
  have he : (recv (w.loc v) x).e = (w.loc v).e + bump x := by
    simp only [Loc.e, recv_vw, ep]
  have tg : ∀ e o, x = .pay e o → e = (w.loc v).e := fun e o hx => (I.tag.suffix h).1 e o hx
  have xin : x ∈ w.chain := h.subset List.mem_cons_self
  have cert : ∀ {e o}, Cert P w e o →
      Cert P { w with loc := upd w.loc v (recv (w.loc v) x) } e o := fun c => c
  refine { I with suf := ?_, voteLe := ?_, voteLock := ?_, rcLe := ?_, rcIn := ?_, endLe := ?_,
                  endNow := ?_, handCert := ?_, handWF := ?_ }
  · intro u
    by_cases hu : u = v
    · subst hu; simpa [recv_vw] using h
    · simpa [upd_ne _ _ hu] using I.suf u
  · intro u e o hb hm
    have := I.voteLe u e o hb hm
    by_cases hu : u = v
    · subst hu; simp only [upd_same, he]; omega
    · simpa [upd_ne _ _ hu] using this
  · intro u o
    by_cases hu : u = v
    · subst hu
      simp only [upd_same]
      intro hb hm r hr
      cases x with
      | handover rs =>
        have h1 := I.voteLe u _ o hb hm
        rw [he] at h1
        simp only [bump] at h1
        omega
      | _ =>
        simp only [he, bump, Nat.add_zero] at hb hm
        exact I.voteLock u o hb hm r hr
    · simpa [upd_ne _ _ hu] using I.voteLock u o
  · intro u e o hb hm
    have := I.rcLe u e o hb hm
    by_cases hu : u = v
    · subst hu; simp only [upd_same, he]; omega
    · simpa [upd_ne _ _ hu] using this
  · intro u o
    by_cases hu : u = v
    · subst hu
      simp only [upd_same]
      intro hb hm
      cases x with
      | handover rs =>
        have h1 := I.rcLe u _ o hb hm
        rw [he] at h1
        simp only [bump] at h1
        omega
      | pay e c =>
        have hec := tg e c rfl
        simp only [he, bump, Nat.add_zero] at hb hm ⊢
        rcases I.rcIn u o hb hm with k | k
        · by_cases hoc : o = c
          · right; rw [recv_vw, hoc, hec]; exact List.mem_cons_self
          · left; exact List.mem_filter.mpr ⟨k, by simp [hoc]⟩
        · right; rw [recv_vw]; exact List.mem_cons_of_mem _ k
      | _ =>
        simp only [he, bump, Nat.add_zero] at hb hm ⊢
        rcases I.rcIn u o hb hm with k | k
        · exact .inl k
        · right; rw [recv_vw]; exact List.mem_cons_of_mem _ k
    · simpa [upd_ne _ _ hu] using I.rcIn u o
  · intro u e hb hm
    have := I.endLe u e hb hm
    by_cases hu : u = v
    · subst hu; simp only [upd_same, he]; omega
    · simpa [upd_ne _ _ hu] using this
  · intro u
    by_cases hu : u = v
    · subst hu
      simp only [upd_same]
      intro hb hm
      cases x with
      | handover rs =>
        have h1 := I.endLe u _ hb hm
        rw [he] at h1
        simp only [bump] at h1
        omega
      | closing =>
        simp only [he, bump, Nat.add_zero] at hb hm
        exact ⟨by simp [recv, clos], (I.endNow u hb hm).2⟩
      | pay e c =>
        simp only [he, bump, Nat.add_zero] at hb hm
        obtain ⟨a, b⟩ := I.endNow u hb hm
        exact ⟨by simpa [recv, clos] using a, by simp [recv, b]⟩
      | _ =>
        simp only [he, bump, Nat.add_zero] at hb hm
        obtain ⟨a, b⟩ := I.endNow u hb hm
        exact ⟨by simpa [recv, clos] using a, b⟩
    · simpa [upd_ne _ _ hu] using I.endNow u
  · intro u o
    by_cases hu : u = v
    · subst hu
      simp only [upd_same]
      intro hb hm
      cases x with
      | handover rs => cases hm
      | pay e c =>
        simp only [he, bump, Nat.add_zero] at hb ⊢
        exact cert (I.handCert u o hb (List.mem_filter.mp hm).1)
      | _ =>
        simp only [he, bump, Nat.add_zero] at hb ⊢
        exact cert (I.handCert u o hb hm)
    · simpa [upd_ne _ _ hu] using fun a b => cert (I.handCert u o a b)
  · intro u
    by_cases hu : u = v
    · subst hu
      simp only [upd_same]
      intro hb
      cases x with
      | handover rs => trivial
      | pay e c =>
        have hec := tg e c rfl
        simp only [he, bump, Nat.add_zero] at hb ⊢
        have := WF.pay (P := P) (e := (w.loc u).e) (vw := (w.loc u).vw) (c := c)
          (h := (w.loc u).hand)
          (fun o ho r h1 h2 => I.oneCert (I.handCert u o hb ho)
            (hec ▸ I.chainCert e c xin) h1 h2) (I.handWF u hb)
        rw [← hec] at this ⊢
        exact this
      | _ =>
        simp only [he, bump, Nat.add_zero] at hb ⊢
        exact (I.handWF u hb).other (by intro _ _ h; cases h) (by intro _ h; cases h)
    · simpa [upd_ne _ _ hu] using I.handWF u

theorem inv_append {P : Params} {w : World} (I : Inv P w) (x : Item) (h : Valid P w x) :
    Inv P { w with chain := x :: w.chain } := by
  have cert : ∀ {e o}, Cert P w e o → Cert P { w with chain := x :: w.chain } e o := fun c => c
  refine { I with suf := ?_, tag := ?_, endAll := ?_, chainCert := ?_, endsOk := ?_, done := ?_ }
  · intro v; exact (I.suf v).trans (List.suffix_cons _ _)
  · refine ⟨?_, I.tag⟩
    intro e o hx; subst hx; exact h.1
  · intro v e o a b c; exact List.mem_cons_of_mem _ (I.endAll v e o a b c)
  · intro e o hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · subst hm; exact cert h.2.1
    · exact cert (I.chainCert e o hm)
  · cases x with
    | endWord v =>
      obtain ⟨_, a, b, c⟩ := h
      refine ⟨List.nodup_cons.mpr ⟨b, I.endsOk.1⟩, ?_⟩
      intro u hu
      simp only [ends, List.mem_cons] at hu
      simp only [ep, bump, Nat.add_zero]
      rcases hu with hu | hu
      · subst hu; exact ⟨a, c⟩
      · exact I.endsOk.2 u hu
    | handover rs => exact ⟨List.nodup_nil, fun _ h => by cases h⟩
    | _ => simpa [ends, ep, bump] using I.endsOk
  · intro e he
    cases x with
    | handover rs =>
      simp only [ep, bump] at he
      by_cases hl : e < ep w.chain
      · exact I.done e hl
      · have : e = ep w.chain := by omega
        subst this
        exact ⟨ends w.chain, I.endsOk.1, h.1.2, I.endsOk.2⟩
    | _ => simp only [ep, bump, Nat.add_zero] at he; exact I.done e he

theorem inv_locked {P : Params} {w : World} (I : Inv P w) (v : V) (o : Order)
    (h : MayLock P w (w.loc v) o) :
    Inv P { w with loc := upd w.loc v ((w.loc v).locked o) } := by
  have cert : ∀ {e c}, Cert P w e c →
      Cert P { w with loc := upd w.loc v ((w.loc v).locked o) } e c := fun c => c
  have same : ∀ u, (upd w.loc v ((w.loc v).locked o) u).vw = (w.loc u).vw ∧
      (upd w.loc v ((w.loc v).locked o) u).hand = (w.loc u).hand := by
    intro u
    by_cases hu : u = v
    · subst hu; simp [Loc.locked]
    · simp [upd_ne _ _ hu]
  have se : ∀ u, (upd w.loc v ((w.loc v).locked o) u).e = (w.loc u).e := by
    intro u; simp only [Loc.e, (same u).1]
  refine { I with suf := ?_, voteLe := ?_, voteLock := ?_, rcLe := ?_, rcIn := ?_, endLe := ?_,
                  endNow := ?_, handCert := ?_, handWF := ?_ }
  · intro u; simpa [(same u).1] using I.suf u
  · intro u; simpa [se u] using I.voteLe u
  · intro u c
    simp only [se u]
    intro hb hm r hr
    have k := I.voteLock u c hb hm r hr
    by_cases hu : u = v
    · subst hu
      simp only [upd_same, Loc.locked]
      split
      · next hro =>
        rcases h.2.2.2.2.2.2.2.2 r hro with z | z
        · rw [k] at z; cases z
        · rw [← z, k]
      · exact k
    · simpa [upd_ne _ _ hu] using k
  · intro u; simpa [se u] using I.rcLe u
  · intro u; simpa [se u, (same u).1, (same u).2] using I.rcIn u
  · intro u; simpa [se u] using I.endLe u
  · intro u; simpa [se u, (same u).1, (same u).2] using I.endNow u
  · intro u c
    simp only [se u, (same u).2]
    exact fun a b => cert (I.handCert u c a b)
  · intro u; simpa [se u, (same u).1, (same u).2] using I.handWF u

theorem inv_votes {P : Params} {w : World} (I : Inv P w) (v : V) (e : Nat) (o : Order)
    (le : v ∉ P.bad e → e ≤ (w.loc v).e)
    (lk : v ∉ P.bad e → e = (w.loc v).e → ∀ r ∈ o.ins, (w.loc v).lock r = some o)
    (one : v ∉ P.bad e → ∀ c r, (v, e, c) ∈ w.votes → r ∈ c.ins → r ∈ o.ins → c = o) :
    Inv P { w with votes := (v, e, o) :: w.votes } := by
  have cert : ∀ {e' c}, Cert P w e' c →
      Cert P { w with votes := (v, e, o) :: w.votes } e' c :=
    fun c => Cert.mono (w := w) (fun _ h => h) (fun _ h => List.mem_cons_of_mem _ h) c
  refine { I with voteLe := ?_, voteLock := ?_, voteOne := ?_, handCert := ?_, chainCert := ?_ }
  · intro u e' c hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with b _; subst a; subst b; exact le hb
    · exact I.voteLe u e' c hb hm
  · intro u c hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with b d; subst a; subst d
      exact lk (b ▸ hb) b.symm
    · exact I.voteLock u c hb hm
  · intro u e' c c' r hb h1 h2 r1 r2
    rw [List.mem_cons] at h1 h2
    rcases h1 with h1 | h1 <;> rcases h2 with h2 | h2
    · injection h1 with _ a; injection a with _ a
      injection h2 with _ b; injection b with _ b
      rw [a, b]
    · injection h1 with a b; injection b with b d; subst a; subst b; subst d
      exact (one hb c' r h2 r2 r1).symm
    · injection h2 with a b; injection b with b d; subst a; subst b; subst d
      exact one hb c r h1 r1 r2
    · exact I.voteOne u e' c c' r hb h1 h2 r1 r2
  · intro u c a b; exact cert (I.handCert u c a b)
  · intro e' c a; exact cert (I.chainCert e' c a)

theorem inv_carry {P : Params} {w : World} (I : Inv P w) (v : V) (o : Order)
    (hc : clos (w.loc v).vw = false) (c : Cert P w (w.loc v).e o)
    (coins : Unspent P (w.loc v).work o) :
    Inv P { w with
      loc := upd w.loc v { w.loc v with hand := o :: (w.loc v).hand }
      rcpts := (v, (w.loc v).e, o) :: w.rcpts } := by
  have se : ∀ u, (upd w.loc v { w.loc v with hand := o :: (w.loc v).hand } u).vw
      = (w.loc u).vw := by
    intro u
    by_cases hu : u = v
    · subst hu; simp
    · simp [upd_ne _ _ hu]
  have ee : ∀ u, (upd w.loc v { w.loc v with hand := o :: (w.loc v).hand } u).e
      = (w.loc u).e := by
    intro u; simp only [Loc.e, se u]
  have cert : ∀ {e' c}, Cert P w e' c → Cert P { w with
      loc := upd w.loc v { w.loc v with hand := o :: (w.loc v).hand }
      rcpts := (v, (w.loc v).e, o) :: w.rcpts } e' c := fun c => c
  refine { I with suf := ?_, voteLe := ?_, voteLock := ?_, rcLe := ?_, rcIn := ?_, endLe := ?_,
                  endNow := ?_, endAll := ?_, handCert := ?_, handWF := ?_ }
  · intro u; simpa [se u] using I.suf u
  · intro u; simpa [ee u] using I.voteLe u
  · intro u x
    simp only [ee u]
    intro a b r hr
    have := I.voteLock u x a b r hr
    by_cases hu : u = v
    · subst hu; simpa using this
    · simpa [upd_ne _ _ hu] using this
  · intro u e x hb hm
    simp only [ee u]
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with b _; subst a; omega
    · exact I.rcLe u e x hb hm
  · intro u x
    simp only [ee u, se u]
    intro hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with _ b; subst a; subst b
      left; simp
    · rcases I.rcIn u x hb hm with k | k
      · left
        by_cases hu : u = v
        · subst hu; simp [k]
        · simpa [upd_ne _ _ hu] using k
      · exact .inr k
  · intro u; simpa [ee u] using I.endLe u
  · intro u
    simp only [ee u, se u]
    intro hb hm
    obtain ⟨a, b⟩ := I.endNow u hb hm
    by_cases hu : u = v
    · subst hu; rw [hc] at a; cases a
    · exact ⟨a, by simpa [upd_ne _ _ hu] using b⟩
  · intro u e x hb h1 h2
    rw [List.mem_cons] at h2
    rcases h2 with h2 | h2
    · injection h2 with a b; injection b with b d; subst a; subst b
      have := (I.endNow u hb h1).1
      rw [hc] at this; cases this
    · exact I.endAll u e x hb h1 h2
  · intro u x
    simp only [ee u]
    intro hb hm
    by_cases hu : u = v
    · subst hu
      simp only [upd_same, List.mem_cons] at hm
      rcases hm with hm | hm
      · subst hm; exact cert c
      · exact cert (I.handCert u x hb hm)
    · rw [upd_ne _ _ hu] at hm; exact cert (I.handCert u x hb hm)
  · intro u
    simp only [ee u, se u]
    intro hb
    by_cases hu : u = v
    · subst hu; simp only [upd_same]; exact ⟨coins, I.handWF u hb⟩
    · rw [upd_ne _ _ hu]; exact I.handWF u hb

theorem inv_rcpt {P : Params} {w : World} (I : Inv P w) (v : V) (e : Nat) (o : Order)
    (ok : v ∉ P.bad e → e = (w.loc v).e ∧ Item.pay e o ∈ (w.loc v).vw) :
    Inv P { w with rcpts := (v, e, o) :: w.rcpts } := by
  refine { I with rcLe := ?_, rcIn := ?_, endAll := ?_, handCert := I.handCert,
                  chainCert := I.chainCert }
  · intro u e' x hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with b _; subst a; subst b
      exact Nat.le_of_eq (ok hb).1
    · exact I.rcLe u e' x hb hm
  · intro u x hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; injection b with b d; subst a; subst d
      right; rw [b]; exact (ok (b ▸ hb)).2
    · exact I.rcIn u x hb hm
  · intro u e' x hb h1 h2
    rw [List.mem_cons] at h2
    rcases h2 with h2 | h2
    · injection h2 with a b; injection b with b d; subst a; subst b; subst d
      exact (I.suf u).subset (ok hb).2
    · exact I.endAll u e' x hb h1 h2

theorem inv_end {P : Params} {w : World} (I : Inv P w) (v : V) (e : Nat)
    (ok : v ∉ P.bad e → e = (w.loc v).e ∧ clos (w.loc v).vw = true ∧ (w.loc v).hand = []) :
    Inv P { w with endSaid := (v, e) :: w.endSaid } := by
  refine { I with endLe := ?_, endNow := ?_, endAll := ?_, endsOk := ?_, done := ?_,
                  handCert := I.handCert, chainCert := I.chainCert }
  · intro u e' hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; subst a; subst b; exact Nat.le_of_eq (ok hb).1
    · exact I.endLe u e' hb hm
  · intro u hb hm
    rw [List.mem_cons] at hm
    rcases hm with hm | hm
    · injection hm with a b; subst a; exact (ok (b ▸ hb)).2
    · exact I.endNow u hb hm
  · intro u e' x hb h1 h2
    rw [List.mem_cons] at h1
    rcases h1 with h1 | h1
    · injection h1 with a b; subst a; subst b
      obtain ⟨k1, _, k3⟩ := ok hb
      subst k1
      rcases I.rcIn u x hb h2 with k | k
      · rw [k3] at k; cases k
      · exact (I.suf u).subset k
    · exact I.endAll u e' x hb h1 h2
  · exact ⟨I.endsOk.1, fun u hu =>
      ⟨(I.endsOk.2 u hu).1, List.mem_cons_of_mem _ (I.endsOk.2 u hu).2⟩⟩
  · intro e' he
    obtain ⟨vs, a, b, c⟩ := I.done e' he
    exact ⟨vs, a, b, fun u hu => ⟨(c u hu).1, List.mem_cons_of_mem _ (c u hu).2⟩⟩

theorem inv_badLoc {P : Params} {w : World} (I : Inv P w) (v : V) (lock : Ref → Option Order)
    (hand : List Order) (h : v ∈ P.bad (w.loc v).e) :
    Inv P { w with loc := upd w.loc v { vw := (w.loc v).vw, lock := lock, hand := hand } } := by
  have se : ∀ u, (upd w.loc v { vw := (w.loc v).vw, lock := lock, hand := hand } u).vw
      = (w.loc u).vw := by
    intro u
    by_cases hu : u = v
    · subst hu; simp
    · simp [upd_ne _ _ hu]
  have ee : ∀ u, (upd w.loc v { vw := (w.loc v).vw, lock := lock, hand := hand } u).e
      = (w.loc u).e := by
    intro u; simp only [Loc.e, se u]
  have ne : ∀ {u}, u ∉ P.bad (w.loc u).e → u ≠ v := by
    intro u hb hu; subst hu; exact hb h
  have cert : ∀ {e' c}, Cert P w e' c → Cert P { w with
      loc := upd w.loc v { vw := (w.loc v).vw, lock := lock, hand := hand } } e' c := fun c => c
  refine { I with suf := ?_, voteLe := ?_, voteLock := ?_, rcLe := ?_, rcIn := ?_, endLe := ?_,
                  endNow := ?_, handCert := ?_, handWF := ?_ }
  · intro u; simpa [se u] using I.suf u
  · intro u; simpa [ee u] using I.voteLe u
  · intro u x; simp only [ee u]; intro hb; rw [upd_ne _ _ (ne hb)]; exact I.voteLock u x hb
  · intro u; simpa [ee u] using I.rcLe u
  · intro u x; simp only [ee u]; intro hb; rw [upd_ne _ _ (ne hb)]; exact I.rcIn u x hb
  · intro u; simpa [ee u] using I.endLe u
  · intro u; simp only [ee u]; intro hb; rw [upd_ne _ _ (ne hb)]; exact I.endNow u hb
  · intro u x; simp only [ee u]; intro hb; rw [upd_ne _ _ (ne hb)]
    exact fun hm => cert (I.handCert u x hb hm)
  · intro u; simp only [ee u]; intro hb; rw [upd_ne _ _ (ne hb)]; exact I.handWF u hb

theorem inv_step {P : Params} {w w' : World} (I : Inv P w) (s : Step P w w') : Inv P w' := by
  cases s with
  | sign o =>
    have cert : ∀ {e c}, Cert P w e c → Cert P { w with signed := o :: w.signed } e c :=
      fun c => c.mono (fun _ h => List.mem_cons_of_mem _ h) (fun _ h => h)
    exact { I with handCert := fun v c a b => cert (I.handCert v c a b)
                   chainCert := fun e c a => cert (I.chainCert e c a) }
  | append x h => exact inv_append I x h
  | commit v x h => exact inv_commit I v x h
  | lock v o h => exact inv_locked I v o h
  | vote v o h =>
    have J := inv_locked I v o h
    have ev : (upd w.loc v ((w.loc v).locked o) v).e = (w.loc v).e := by
      simp [Loc.e, Loc.locked]
    refine inv_votes J v (w.loc v).e o (fun _ => Nat.le_of_eq ev.symm) ?_ ?_
    · intro _ _ r hr
      simp [Loc.locked, hr]
    · intro hb c r hm hr hro
      have k := I.voteLock v c hb hm r hr
      rcases h.2.2.2.2.2.2.2.2 r hro with z | z
      · rw [k] at z; cases z
      · rw [k] at z; injection z
  | carry v o hc cert chk coins => exact inv_carry I v o hc cert coins
  | again v o h => exact inv_rcpt I v _ o (fun _ => ⟨rfl, h⟩)
  | sayEnd v hc hh => exact inv_end I v _ (fun _ => ⟨rfl, hc, hh⟩)
  | badVote v e o h =>
    exact inv_votes I v e o (fun k => absurd h k) (fun k => absurd h k) (fun k => absurd h k)
  | badRcpt v e o h => exact inv_rcpt I v e o (fun k => absurd h k)
  | badEnd v e h => exact inv_end I v e (fun k => absurd h k)
  | badLoc v lock hand h => exact inv_badLoc I v lock hand h

theorem inv {P : Params} {w : World} (h : Reach P w) : Inv P w := by
  induction h with
  | init => exact inv_init P
  | step _ s ih => exact inv_step ih s

/-! ### The promises -/

/-- Every entry was valid for the coins when it was entered. -/
def Clean (P : Params) : List Item → Prop
  | [] => True
  | x :: l => (∀ e o, x = .pay e o → Unspent P l o) ∧
      (∀ rs, x = .handover rs → ∀ r ∈ rs, made P l r ∧ ¬ used l r) ∧ Clean P l

theorem clean {P : Params} {w : World} (h : Reach P w) : Clean P w.chain := by
  induction h with
  | init => trivial
  | step _ s ih =>
    cases s with
    | append x h =>
      refine ⟨?_, ?_, ih⟩
      · intro e o hx; subst hx; exact h.2.2.2
      · intro rs hx; subst hx; exact h.2
    | _ => exact ih

/-- **No coin is spent twice, in all epochs together** (FPAY-5, 20): when a payment is
entered, no earlier payment has spent its coins and no root key has taken them back. -/
theorem no_coin_spent_twice {P : Params} {w : World} (h : Reach P w) {a l : List Item}
    {e : Nat} {o : Order} (s : w.chain = a ++ .pay e o :: l) :
    ∀ r ∈ o.ins, made P l r ∧ ¬ used l r := by
  have c := clean h
  rw [s] at c
  clear s
  induction a with
  | nil => exact c.1 e o rfl
  | cons x a ih => exact ih c.2.2

/-- **Within an epoch a coin leaves the ledger only through a certificate** (FPAY-5). -/
theorem coin_leaves_only_by_certificate {P : Params} {w : World} (h : Reach P w)
    {a l : List Item} (s : w.chain = a ++ l) (same : ep (a ++ l) = ep l) {r : Ref}
    (now : used (a ++ l) r) (old : ¬ used l r) :
    ∃ e o, Item.pay e o ∈ a ∧ r ∈ o.ins ∧ Cert P w e o := by
  rcases now with ⟨e, o, m, hr⟩ | ⟨rs, m, hr⟩
  · rw [List.mem_append] at m
    rcases m with m | m
    · exact ⟨e, o, m, hr, (inv h).chainCert e o (by rw [s]; exact List.mem_append.mpr (.inl m))⟩
    · exact absurd (.inl ⟨e, o, m, hr⟩) old
  · rw [List.mem_append] at m
    rcases m with m | m
    · obtain ⟨b, c, rfl⟩ := List.append_of_mem m
      have h1 : ep (b ++ (.handover rs :: (c ++ l))) = ep l := by simpa using same
      have h2 := ep_append b (.handover rs :: (c ++ l))
      have h3 := ep_append c l
      simp only [ep, bump] at h2
      omega
    · exact absurd (.inr ⟨rs, m, hr⟩) old

/-- **1. No coin has two certificates in one epoch** (FPAY-7, 9). The orders may name
different keys, and the validators may have seen different parts of the history. -/
theorem no_two_certificates {P : Params} {w : World} (h : Reach P w) {e : Nat}
    {o o' : Order} {r : Ref} (c : Cert P w e o) (c' : Cert P w e o')
    (hr : r ∈ o.ins) (hr' : r ∈ o'.ins) : o = o' :=
  (inv h).oneCert c c' hr hr'

/-- **2. A settled payment survives the end of its epoch** (FPAY-15, 26 to 28): once the
history has left the epoch, the payment stands in it. -/
theorem settled_survives {P : Params} {w : World} (h : Reach P w) {e : Nat} {o : Order}
    (s : Settled P w e o) (left_ : e < ep w.chain) : Item.pay e o ∈ w.chain := by
  have I := inv h
  obtain ⟨a, na, la, ma⟩ := s
  obtain ⟨b, nb, lb, mb⟩ := I.done e left_
  obtain ⟨v, va, vb, hv⟩ := two_quorums P e na nb la lb
    (fun v h => (ma v h).1) (fun v h => (mb v h).1)
  exact I.endAll v e o hv (mb v vb).2 (ma v va).2

end FastPayEpoch
