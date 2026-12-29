import FastPayEpoch.Keys

/-! # 4. Payments on received coins, and the taking back at a handover -/
namespace FastPayEpoch

inductive Steps (P : Params) (w : World) : World → Prop
  | refl : Steps P w w
  | tail {w' w'' : World} (h : Steps P w w') (s : Step P w' w'') : Steps P w w''

theorem Steps.trans {P : Params} {a b c : World} (h : Steps P a b) (k : Steps P b c) :
    Steps P a c := by
  induction k with
  | refl => exact h
  | tail _ s ih => exact .tail ih s

theorem Reach.steps {P : Params} {w w' : World} (h : Reach P w) (s : Steps P w w') :
    Reach P w' := by
  induction s with
  | refl => exact h
  | tail _ s ih => exact .step ih s

theorem Step.chain {P : Params} {w w' : World} (s : Step P w w') : w.chain <:+ w'.chain := by
  cases s with
  | append x h => exact List.suffix_cons _ _
  | _ => exact List.suffix_refl _

theorem Steps.chain {P : Params} {w w' : World} (s : Steps P w w') : w.chain <:+ w'.chain := by
  induction s with
  | refl => exact List.suffix_refl _
  | tail _ s ih => exact ih.trans s.chain

theorem WF.split {P : Params} {e : Nat} {vw : List Item} {o : Order} {b : List Order} :
    ∀ {a : List Order}, WF P e vw (a ++ o :: b) → Unspent P (b.map (.pay e) ++ vw) o
  | [], h => h.1
  | _ :: _, h => WF.split h.2

/-- All checks except the coins go on holding while the epoch runs. -/
theorem Checks.same_epoch {P : Params} {m l : List Item} {o : Order} (h : Checks P l o)
    (e : ep (m ++ l) = ep l) : Checks P (m ++ l) o := by
  obtain ⟨a, b, c, d⟩ := h
  exact ⟨e ▸ a, e ▸ b, allowed_same_epoch c e, d⟩

/-- Everything on an honest hand-in list has passed the checks; every honest lock
belongs to an order its owner signed for this epoch or a later one. -/
structure Inv2 (P : Params) (w : World) : Prop where
  chk : ∀ v o, v ∉ P.bad (w.loc v).e → o ∈ (w.loc v).hand → Checks P (w.loc v).vw o
  lk : ∀ v r o, v ∉ P.bad (w.loc v).e → (w.loc v).lock r = some o →
    o ∈ w.signed ∧ (w.loc v).e ≤ o.last ∧ r ∈ o.ins

theorem inv2_other {P : Params} {w w' : World} (I : Inv2 P w)
    (hl : w'.loc = w.loc) (hs : ∀ o ∈ w.signed, o ∈ w'.signed) : Inv2 P w' := by
  constructor
  · intro v o; rw [hl]; exact I.chk v o
  · intro v r o; rw [hl]; intro a b
    obtain ⟨x, y⟩ := I.lk v r o a b
    exact ⟨hs _ x, y⟩

theorem inv2_locked {P : Params} {w w' : World} (I : Inv2 P w) (v : V) (o : Order)
    (h : MayLock P w (w.loc v) o) (hl : w'.loc = upd w.loc v ((w.loc v).locked o))
    (hs : w'.signed = w.signed) : Inv2 P w' := by
  constructor
  · intro u c; rw [hl]
    by_cases hu : u = v
    · subst hu; simpa [Loc.locked, Loc.e] using I.chk u c
    · rw [upd_ne _ _ hu]; exact I.chk u c
  · intro u r c; rw [hl, hs]
    by_cases hu : u = v
    · subst hu
      simp only [upd_same, Loc.locked, Loc.e]
      intro a b
      split at b
      · next hr => injection b with b; subst b; exact ⟨h.1, h.2.2.2.1, hr⟩
      · exact I.lk u r c a b
    · rw [upd_ne _ _ hu]; exact I.lk u r c

theorem inv2_step {P : Params} {w w' : World} (I : Inv2 P w) (s : Step P w w') : Inv2 P w' := by
  cases s with
  | sign o => exact inv2_other I rfl (fun _ h => List.mem_cons_of_mem _ h)
  | append x h => exact inv2_other I rfl (fun _ h => h)
  | commit v x h =>
    constructor
    · intro u o
      by_cases hu : u = v
      · subst hu
        simp only [upd_same]
        cases x with
        | handover rs => intro _ hm; cases hm
        | pay e c =>
          intro hb hm
          have hb : u ∉ P.bad (w.loc u).e := by simpa [recv, Loc.e, ep, bump] using hb
          exact (I.chk u o hb (List.mem_filter.mp hm).1).same_epoch (m := [.pay e c]) rfl
        | deposit r =>
          intro hb hm
          have hb : u ∉ P.bad (w.loc u).e := by simpa [recv, Loc.e, ep, bump] using hb
          exact (I.chk u o hb hm).same_epoch (m := [.deposit r]) rfl
        | keyChange a =>
          intro hb hm
          have hb : u ∉ P.bad (w.loc u).e := by simpa [recv, Loc.e, ep, bump] using hb
          exact (I.chk u o hb hm).same_epoch (m := [.keyChange a]) rfl
        | closing =>
          intro hb hm
          have hb : u ∉ P.bad (w.loc u).e := by simpa [recv, Loc.e, ep, bump] using hb
          exact (I.chk u o hb hm).same_epoch (m := [.closing]) rfl
        | endWord a =>
          intro hb hm
          have hb : u ∉ P.bad (w.loc u).e := by simpa [recv, Loc.e, ep, bump] using hb
          exact (I.chk u o hb hm).same_epoch (m := [.endWord a]) rfl
      · simp only [upd_ne _ _ hu]; exact I.chk u o
    · intro u r o
      by_cases hu : u = v
      · subst hu
        simp only [upd_same]
        cases x with
        | handover rs => intro _ hm; cases hm
        | _ => simpa [recv, Loc.e, ep, bump] using I.lk u r o
      · simp only [upd_ne _ _ hu]; exact I.lk u r o
  | lock v o h => exact inv2_locked I v o h rfl rfl
  | vote v o h => exact inv2_locked I v o h rfl rfl
  | carry v o hc cert ck coins =>
    constructor
    · intro u c
      by_cases hu : u = v
      · subst hu
        simp only [upd_same, List.mem_cons]
        rintro hb (hm | hm)
        · subst hm; exact ck
        · exact I.chk u c hb hm
      · simp only [upd_ne _ _ hu]; exact I.chk u c
    · intro u r c
      by_cases hu : u = v
      · subst hu; simpa [Loc.e] using I.lk u r c
      · simp only [upd_ne _ _ hu]; exact I.lk u r c
  | again v o h => exact inv2_other I rfl (fun _ h => h)
  | sayEnd v hc hh => exact inv2_other I rfl (fun _ h => h)
  | badVote v e o h => exact inv2_other I rfl (fun _ h => h)
  | badRcpt v e o h => exact inv2_other I rfl (fun _ h => h)
  | badEnd v e h => exact inv2_other I rfl (fun _ h => h)
  | badLoc v lock hand h =>
    constructor
    · intro u o
      by_cases hu : u = v
      · subst hu; simp only [upd_same]; exact fun hb => absurd h hb
      · simp only [upd_ne _ _ hu]; exact I.chk u o
    · intro u r o
      by_cases hu : u = v
      · subst hu; simp only [upd_same]; exact fun hb => absurd h hb
      · simp only [upd_ne _ _ hu]; exact I.lk u r o

theorem inv2 {P : Params} {w : World} (h : Reach P w) : Inv2 P w := by
  induction h with
  | init => exact ⟨fun _ _ _ h => (by cases h), fun _ _ _ _ h => (by cases h)⟩
  | step _ s ih => exact inv2_step ih s

/-- **4a. The working state always exists** (FPAY-12, 17, 22): on top of whatever blocks an
honest validator has applied, its certificates can be carried out one after another. This
includes payments on coins that no block holds. -/
theorem working_state_exists {P : Params} {w : World} (h : Reach P w) (v : V)
    (hv : v ∉ P.bad (w.loc v).e) : WF P (w.loc v).e (w.loc v).vw (w.loc v).hand :=
  (inv h).handWF v hv

/-- **4b. Parents come first**: the coins of a carried-out payment stand in the committed
history or were made by an older entry of the same list, and nothing before it spent them. -/
theorem parents_come_first {P : Params} {w : World} (h : Reach P w) (v : V)
    (hv : v ∉ P.bad (w.loc v).e) {a b : List Order} {o : Order}
    (hh : (w.loc v).hand = a ++ o :: b) :
    Unspent P (b.map (.pay (w.loc v).e) ++ (w.loc v).vw) o :=
  WF.split (hh ▸ working_state_exists h v hv)

/-- A coin made by a carried-out payment is there to be spent at once. -/
theorem received_coin_is_there {P : Params} {L : Loc} {o : Order} {r : Ref}
    (ho : o ∈ L.hand) (hr : r ∈ P.outs o) : made P L.work r :=
  .inr (.inr ⟨L.e, o, List.mem_append.mpr (.inl (List.mem_map.mpr ⟨o, ho, rfl⟩)), hr⟩)

/-- **4c. The oldest certificate on an honest list can always stand in the next block.** -/
theorem oldest_can_stand {P : Params} {w : World} (h : Reach P w) (v : V)
    (hv : v ∉ P.bad (w.loc v).e) (up : (w.loc v).vw = w.chain) {a : List Order} {o : Order}
    (hh : (w.loc v).hand = a ++ [o]) : Valid P w (.pay (w.loc v).e o) := by
  have mem : o ∈ (w.loc v).hand := by rw [hh]; simp
  refine ⟨by rw [Loc.e, up], ?_, ?_, ?_⟩
  · exact (inv h).handCert v o hv mem
  · have := (inv2 h).chk v o hv mem
    rwa [up] at this
  · have := parents_come_first h v hv hh
    rwa [List.map_nil, List.nil_append, up] at this

/-- **4d. Only unsettled payments are taken back** (FPAY-28). When an honest validator commits
the handover, a certificate still on its list is not settled, and never becomes settled. -/
theorem takes_back_only_unsettled {P : Params} {w w' : World} (h : Reach P w) (v : V)
    (hv : v ∉ P.bad (w.loc v).e) {o : Order} (ho : o ∈ (w.loc v).hand)
    {rs : List Ref} (hand : (Item.handover rs :: (w.loc v).vw) <:+ w.chain) (s : Steps P w w') :
    ¬ Settled P w' (w.loc v).e o := by
  intro st
  have suf : (Item.handover rs :: (w.loc v).vw) <:+ w'.chain := hand.trans s.chain
  have lt : (w.loc v).e < ep (Item.handover rs :: (w.loc v).vw) := by
    simp [ep, bump, Loc.e]
  have R := h.steps s
  have inn := settled_survives R st (Nat.lt_of_lt_of_le lt (ep_suffix suf))
  have tg := (inv R).tag
  obtain ⟨m, hm⟩ := suf
  rw [← hm] at inn tg
  have inn := tg.back inn lt
  rw [List.mem_cons] at inn
  rcases inn with inn | inn
  · cases inn
  obtain ⟨a, b, hab⟩ := List.append_of_mem ho
  have un := parents_come_first h v hv hab
  obtain ⟨_, _, _, ne, _⟩ := (inv2 h).chk v o hv ho
  obtain ⟨r, _, hr⟩ := List.exists_cons_of_ne_nil ne
  have hr : r ∈ o.ins := by rw [hr]; exact List.mem_cons_self
  exact (un r hr).2 (.inl ⟨_, o, List.mem_append.mpr (.inr inn), hr⟩)

/-- **4e. The same payments give the same coins**, in whatever order they were applied. -/
theorem same_payments_same_coins {P : Params} {l m : List Item} (h : ∀ x, x ∈ l ↔ x ∈ m)
    (r : Ref) : (made P l r ↔ made P m r) ∧ (used l r ↔ used m r) := by
  refine ⟨⟨made_mono fun x => (h x).1, made_mono fun x => (h x).2⟩, ?_, ?_⟩
  · rintro (⟨e, o, a, b⟩ | ⟨rs, a, b⟩)
    · exact .inl ⟨e, o, (h _).1 a, b⟩
    · exact .inr ⟨rs, (h _).1 a, b⟩
  · rintro (⟨e, o, a, b⟩ | ⟨rs, a, b⟩)
    · exact .inl ⟨e, o, (h _).2 a, b⟩
    · exact .inr ⟨rs, (h _).2 a, b⟩

end FastPayEpoch
