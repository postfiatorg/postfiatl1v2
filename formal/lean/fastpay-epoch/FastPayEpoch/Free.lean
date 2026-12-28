import FastPayEpoch.Working

/-! # 7. A stuck coin comes free, and an honest order gets through -/
namespace FastPayEpoch

/-- **7a. All locks fall at the handover** (FPAY-28), together with the taking back. -/
theorem locks_fall (L : Loc) (r : Ref) (rs : List Ref) :
    (recv L (.handover rs)).lock r = none ∧ (recv L (.handover rs)).hand = [] := ⟨rfl, rfl⟩

/-- What an honest validator needs to vote for `o` in epoch `e`, apart from the lock. -/
def Fresh (P : Params) (L : Loc) (e : Nat) (o : Order) : Prop :=
  L.e = e ∧ clos L.vw = false ∧ P.good e o ∧ e ≤ o.last ∧ o.key = present o.payer L.vw ∧
  o.ins ≠ [] ∧ o.ins.Nodup ∧ Unspent P L.work o

theorem filter_split (l b : List V) :
    (l.filter (fun v => decide (v ∈ b))).length + (l.filter (fun v => decide (v ∉ b))).length
      = l.length := by
  induction l with
  | nil => rfl
  | cons x l ih =>
    by_cases h : x ∈ b
    · rw [List.filter_cons_of_pos (by simp [h]), List.filter_cons_of_neg (by simp [h])]
      simp only [List.length_cons]; omega
    · rw [List.filter_cons_of_neg (by simp [h]), List.filter_cons_of_pos (by simp [h])]
      simp only [List.length_cons]; omega

theorem Steps.cert {P : Params} {w w' : World} (s : Steps P w w') {e : Nat} {o : Order}
    (c : Cert P w e o) : Cert P w' e o := by
  induction s with
  | refl => exact c
  | tail _ s ih =>
    refine Cert.mono ?_ ?_ ih
    · intro x hx; cases s <;> first | exact hx | exact List.mem_cons_of_mem _ hx
    · intro x hx; cases s <;> first | exact hx | exact List.mem_cons_of_mem _ hx

theorem honest_members (P : Params) (e : Nat) :
    ∃ vs : List V, vs.Nodup ∧ vs.length = P.q e ∧ ∀ v ∈ vs, v ∈ P.com e ∧ v ∉ P.bad e := by
  let hs := (P.com e).filter (fun v => decide (v ∉ P.bad e))
  let bs := (P.com e).filter (fun v => decide (v ∈ P.bad e))
  have nh : hs.Nodup := (P.com_nodup e).filter _
  have lb : bs.length ≤ (P.bad e).length := nodup_subset_length_le ((P.com_nodup e).filter _)
    (fun v h => by simpa using (List.mem_filter.mp h).2)
  have tot : bs.length + hs.length = (P.com e).length := by
    exact filter_split (P.com e) (P.bad e)
  have hq : P.q e ≤ hs.length := by
    have h1 := P.bft e
    have h2 := P.bad_le e
    have h3 : (P.com e).length ≠ 0 := by omega
    simp only [Params.q, expectedQuorum, h3, if_false, beq_iff_eq]
    omega
  refine ⟨hs.take (P.q e), nh.sublist (List.take_sublist _ _), ?_, ?_⟩
  · rw [List.length_take]; omega
  · intro v hv
    have := List.mem_filter.mp (List.mem_of_mem_take hv)
    exact ⟨this.1, by simpa using this.2⟩

theorem all_vote {P : Params} {e : Nat} {o : Order} : ∀ (vs : List V) {w : World},
    Reach P w → vs.Nodup → o ∈ w.signed → (∀ v ∈ vs, v ∉ P.bad e ∧ Fresh P (w.loc v) e o) →
    (∀ c ∈ w.signed, e ≤ c.last → ∀ r ∈ c.ins, r ∈ o.ins → c = o) →
    ∃ w', Steps P w w' ∧ w'.signed = w.signed ∧ (∀ x ∈ w.votes, x ∈ w'.votes) ∧
      (∀ v ∈ vs, (v, e, o) ∈ w'.votes) ∧
      (∀ v, (w'.loc v).vw = (w.loc v).vw ∧ (w'.loc v).hand = (w.loc v).hand)
  | [], w, _, _, _, _, _ => ⟨w, .refl, rfl, fun _ h => h, (fun _ h => by cases h), fun _ => ⟨rfl, rfl⟩⟩
  | v :: vs, w, R, nd, sg, fr, one => by
    obtain ⟨hb, he, a1, a2, a3, a4, a5, a6, a7⟩ := fr v List.mem_cons_self
    have may : MayLock P w (w.loc v) o := by
      refine ⟨sg, a1, he ▸ a2, he ▸ a3, a4, a5, a6, a7, ?_⟩
      intro r hr
      cases hl : (w.loc v).lock r with
      | none => exact .inl rfl
      | some c =>
        obtain ⟨x, y, z⟩ := (inv2 R).lk v r c (he ▸ hb) hl
        exact .inr (by rw [one c x (he ▸ y) r z hr])
    let w1 : World := { w with
      loc := upd w.loc v ((w.loc v).locked o)
      votes := (v, (w.loc v).e, o) :: w.votes }
    have st : Step P w w1 := .vote v o may
    have same : ∀ u, (w1.loc u).vw = (w.loc u).vw ∧ (w1.loc u).hand = (w.loc u).hand := by
      intro u
      by_cases hu : u = v
      · subst hu; simp [w1, Loc.locked]
      · simp [w1, upd_ne _ _ hu]
    have nv := List.nodup_cons.mp nd
    obtain ⟨w', s, b1, b2, b3, b4⟩ := all_vote vs (R.step st) nv.2 sg
      (fun u hu => by
        obtain ⟨c1, c2⟩ := fr u (List.mem_cons_of_mem _ hu)
        have : u ≠ v := fun h => nv.1 (h ▸ hu)
        refine ⟨c1, ?_⟩
        show Fresh P (upd w.loc v ((w.loc v).locked o) u) e o
        rw [upd_ne _ _ this]; exact c2) one
    refine ⟨w', (Steps.tail .refl st).trans s, b1,
      fun x hx => b2 x (List.mem_cons_of_mem _ hx), ?_, ?_⟩
    · intro u hu
      rw [List.mem_cons] at hu
      rcases hu with hu | hu
      · subst hu; exact b2 _ (by simp [w1, he])
      · exact b3 u hu
    · intro u; exact ⟨(b4 u).1.trans (same u).1, (b4 u).2.trans (same u).2⟩

theorem all_carry {P : Params} {e : Nat} {o : Order} : ∀ (vs : List V) {w : World},
    vs.Nodup → Cert P w e o → (∀ v ∈ vs, Fresh P (w.loc v) e o) →
    ∃ w', Steps P w w' ∧ (∀ x ∈ w.rcpts, x ∈ w'.rcpts) ∧ (∀ v ∈ vs, (v, e, o) ∈ w'.rcpts)
  | [], w, _, _, _ => ⟨w, .refl, fun _ h => h, fun _ h => by cases h⟩
  | v :: vs, w, nd, ct, fr => by
    obtain ⟨he, a1, a2, a3, a4, a5, a6, a7⟩ := fr v List.mem_cons_self
    have ck : Checks P (w.loc v).vw o := by
      have he' : ep (w.loc v).vw = e := he
      exact ⟨he' ▸ a2, he' ▸ a3, a4 ▸ allowed_present _ _, a5, a6⟩
    let w1 : World := { w with
      loc := upd w.loc v { w.loc v with hand := o :: (w.loc v).hand }
      rcpts := (v, (w.loc v).e, o) :: w.rcpts }
    have st : Step P w w1 := .carry v o a1 (he ▸ ct) ck a7
    have nv := List.nodup_cons.mp nd
    obtain ⟨w', s, b1, b2⟩ := all_carry vs (w := w1) nv.2 ct (fun u hu => by
      have : u ≠ v := fun h => nv.1 (h ▸ hu)
      show Fresh P (upd w.loc v _ u) e o
      rw [upd_ne _ _ this]; exact fr u (List.mem_cons_of_mem _ hu))
    refine ⟨w', (Steps.tail .refl st).trans s, fun x hx => b1 x (List.mem_cons_of_mem _ hx), ?_⟩
    intro u hu
    rw [List.mem_cons] at hu
    rcases hu with hu | hu
    · subst hu; exact b1 _ (by simp [w1, he])
    · exact b2 u hu

/-- **7b. An honest order gets through** (SL theorems 5 and 6). In an epoch that every honest
member sees open, with the coins unspent and no other order of the owner that names these
coins and may still be voted, the order can be certified and settled by the honest members
alone. It does not matter how the coins were locked in earlier epochs, or by whom. -/
theorem honest_order_settles {P : Params} {w : World} (R : Reach P w) {e : Nat} {o : Order}
    (sg : o ∈ w.signed) (fr : ∀ v ∈ P.com e, v ∉ P.bad e → Fresh P (w.loc v) e o)
    (one : ∀ c ∈ w.signed, e ≤ c.last → ∀ r ∈ c.ins, r ∈ o.ins → c = o) :
    ∃ w', Steps P w w' ∧ Cert P w' e o ∧ Settled P w' e o := by
  obtain ⟨vs, nd, len, mem⟩ := honest_members P e
  obtain ⟨w1, s1, b1, _, b3, b4⟩ := all_vote vs R nd sg
    (fun v hv => ⟨(mem v hv).2, fr v (mem v hv).1 (mem v hv).2⟩) one
  have ct : Cert P w1 e o := ⟨b1 ▸ sg, vs, nd, len, fun v hv => ⟨(mem v hv).1, b3 v hv⟩⟩
  obtain ⟨w2, s2, _, c2⟩ := all_carry vs nd ct (fun v hv => by
    have := fr v (mem v hv).1 (mem v hv).2
    simpa [Fresh, Loc.work, Loc.e, (b4 v).1, (b4 v).2] using this)
  have ct2 : Cert P w2 e o := s2.cert ct
  exact ⟨w2, s1.trans s2, ct2, vs, nd, by omega, fun v hv => ⟨(mem v hv).1, c2 v hv⟩⟩

end FastPayEpoch
