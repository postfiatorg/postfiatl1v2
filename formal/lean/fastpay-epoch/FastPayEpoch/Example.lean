import FastPayEpoch.Free

/-!
# A run of six validators, one faulty

The theorems would say nothing if no run reached their conditions. This run does what
section 6 of the text tells: two orders for one coin get three and two votes, the epoch
closes, five End words, the handover, and then one new order for the coin is settled.
-/
namespace FastPayEpoch

theorem catch_up {P : Params} (v : V) : ∀ (a : List Item) {w : World},
    (a ++ (w.loc v).vw) <:+ w.chain →
    Steps P w { w with loc := upd w.loc v (a.foldr (fun x L => recv L x) (w.loc v)) }
  | [], w, _ => by
    have : upd w.loc v (w.loc v) = w.loc := by funext u; simp only [upd]; split <;> simp [*]
    simp only [List.foldr_nil, this]
    exact .refl
  | x :: a, w, h => by
    have h' : (a ++ (w.loc v).vw) <:+ w.chain := (List.suffix_cons x _).trans h
    refine .tail (catch_up v a h') ?_
    have vw : ∀ a : List Item, (a.foldr (fun x L => recv L x) (w.loc v)).vw
        = a ++ (w.loc v).vw := by
      intro a
      induction a with
      | nil => rfl
      | cons y a ih => rw [List.foldr_cons, recv_vw, ih]; rfl
    have s := Step.commit (P := P)
      (w := { w with loc := upd w.loc v (a.foldr (fun x L => recv L x) (w.loc v)) }) v x
      (by simp only [upd_same, vw]; exact h)
    simp only [upd_same] at s
    have e : upd (upd w.loc v (a.foldr (fun x L => recv L x) (w.loc v))) v
        (recv (a.foldr (fun x L => recv L x) (w.loc v)) x)
        = upd w.loc v ((x :: a).foldr (fun x L => recv L x) (w.loc v)) := by
      funext u; simp only [upd, List.foldr_cons]; split <;> rfl
    rw [e] at s
    exact s

theorem all_catch_up {P : Params} (a l : List Item) : ∀ (vs : List V) {w : World}, vs.Nodup →
    w.chain = a ++ l → (∀ v ∈ vs, (w.loc v).vw = l) →
    ∃ g, Steps P w { w with loc := g } ∧
      (∀ v ∈ vs, g v = a.foldr (fun x L => recv L x) (w.loc v)) ∧ ∀ v ∉ vs, g v = w.loc v
  | [], w, _, _, _ => ⟨w.loc, .refl, (fun _ h => by cases h), fun _ _ => rfl⟩
  | v :: vs, w, nd, hc, hl => by
    have nv := List.nodup_cons.mp nd
    have s := catch_up (P := P) v a (w := w)
      (by rw [hl v List.mem_cons_self, hc]; exact List.suffix_refl _)
    obtain ⟨g, s2, h1, h2⟩ := all_catch_up a l vs
      (w := { w with loc := upd w.loc v (a.foldr (fun x L => recv L x) (w.loc v)) }) nv.2 hc
      (fun u hu => by
        have : u ≠ v := fun e => nv.1 (e ▸ hu)
        simp only [upd_ne _ _ this]; exact hl u (List.mem_cons_of_mem _ hu))
    refine ⟨g, s.trans s2, ?_, ?_⟩
    · intro u hu
      by_cases e : u = v
      · subst e; simpa using h2 u nv.1
      · simpa [upd_ne _ _ e] using h1 u ((List.mem_cons.mp hu).resolve_left e)
    · intro u hu
      have e : u ≠ v := fun e => hu (e ▸ List.mem_cons_self)
      simpa [upd_ne _ _ e] using h2 u (fun h => hu (List.mem_cons_of_mem _ h))

theorem reach_catch_up {P : Params} {w : World} (R : Reach P w) (a l : List Item)
    (vs : List V) (nd : vs.Nodup) (hc : w.chain = a ++ l) (hl : ∀ v ∈ vs, (w.loc v).vw = l) :
    ∃ g, Reach P { w with loc := g } ∧
      ∀ v ∈ vs, g v = a.foldr (fun x L => recv L x) (w.loc v) := by
  obtain ⟨g, s, h, _⟩ := all_catch_up a l vs nd hc hl
  exact ⟨g, R.steps s, h⟩

def six : Params where
  f := 1
  com _ := [0, 1, 2, 3, 4, 5]
  bad _ := [5]
  outs _ := []
  genesis r := r = 7
  good _ _ := True
  com_nodup _ := by decide
  bft _ := by decide
  bad_le _ := by decide

/-- Two orders for coin 7 in epoch 0, and one for epoch 1. -/
def oA : Order := ⟨0, 0, 0, [7], 1⟩
def oB : Order := ⟨0, 0, 0, [7], 2⟩
def oC : Order := ⟨0, 0, 1, [7], 3⟩

def signedWorld : World := { World.init with signed := [oC, oB, oA] }

theorem coin_there {l : List Item} (hp : ∀ e o, Item.pay e o ∉ l)
    (hh : ∀ rs, Item.handover rs ∈ l → rs = []) : ∀ r ∈ [7], made six l r ∧ ¬ used l r := by
  intro r hr
  refine ⟨.inl (by simpa using hr), ?_⟩
  rintro (⟨e, o, a, _⟩ | ⟨rs, a, b⟩)
  · exact hp e o a
  · rw [hh rs a] at b; cases b

theorem may {w : World} {v : V} {o : Order} (hl : w.loc v = World.init.loc v)
    (hs : o ∈ w.signed) (ho : o = oA ∨ o = oB) : MayLock six w (w.loc v) o := by
  rw [hl]
  refine ⟨hs, rfl, trivial, Nat.zero_le _, ?_, ?_, ?_, ?_, fun _ _ => .inl rfl⟩
  · rcases ho with rfl | rfl <;> rfl
  · rcases ho with rfl | rfl <;> decide
  · rcases ho with rfl | rfl <;> decide
  · rcases ho with rfl | rfl <;>
      exact coin_there (fun _ _ h => by cases h) (fun _ h => by cases h)

theorem locked_same (g : V → Loc) (v u : V) (o : Order) :
    (upd g v ((g v).locked o) u).vw = (g u).vw ∧
      (upd g v ((g v).locked o) u).hand = (g u).hand := by
  by_cases h : u = v
  · subst h; simp [Loc.locked]
  · simp [upd_ne _ _ h]

/-- Epoch 0 with a split vote, up to and including the closing. -/
theorem split_vote : ∃ w, Reach six w ∧ w.chain = [.closing] ∧ w.signed = [oC, oB, oA] ∧
    w.endSaid = [] ∧ (∀ v, (w.loc v).vw = [] ∧ (w.loc v).hand = []) ∧
    w.votes = [(4, 0, oB), (3, 0, oB), (2, 0, oA), (1, 0, oA), (0, 0, oA)] := by
  have r0 : Reach six signedWorld :=
    .step (.step (.step .init (.sign oA)) (.sign oB)) (.sign oC)
  have r1 := r0.step (.vote 0 oA (may rfl (by decide) (.inl rfl)))
  have r2 := r1.step (.vote 1 oA (may rfl (by decide) (.inl rfl)))
  have r3 := r2.step (.vote 2 oA (may rfl (by decide) (.inl rfl)))
  have r4 := r3.step (.vote 3 oB (may rfl (by decide) (.inr rfl)))
  have r5 := r4.step (.vote 4 oB (may rfl (by decide) (.inr rfl)))
  have r6 := r5.step (.append .closing trivial)
  refine ⟨_, r6, rfl, rfl, rfl, ?_, rfl⟩
  intro v
  constructor
  · simp only [(locked_same _ _ _ _).1]; rfl
  · simp only [(locked_same _ _ _ _).2]; rfl

def honest : List V := [0, 1, 2, 3, 4]

/-- The epoch is closing, every honest validator has seen it and has given its End word. -/
theorem all_said : ∃ w, Reach six w ∧ w.signed = [oC, oB, oA] ∧ w.chain = [.closing] ∧
    (∀ v ∈ honest, (w.loc v).vw = [.closing] ∧ (w.loc v).hand = []) ∧
    ∀ v ∈ honest, (v, 0) ∈ w.endSaid := by
  obtain ⟨w, r, hc, hs, _, hl, _⟩ := split_vote
  obtain ⟨g, r1, h1⟩ := reach_catch_up r [.closing] [] honest (by decide) hc
    (fun v _ => (hl v).1)
  have at1 : ∀ v ∈ honest, (g v).vw = [.closing] ∧ (g v).hand = [] := by
    intro v hv
    rw [h1 v hv]
    simp only [List.foldr_cons, List.foldr_nil, recv]
    exact ⟨by rw [(hl v).1], (hl v).2⟩
  have say : ∀ vs : List V, (∀ v ∈ vs, v ∈ honest) → ∃ w', Reach six w' ∧
      w'.signed = w.signed ∧ w'.chain = w.chain ∧ w'.loc = g ∧ ∀ v ∈ vs, (v, 0) ∈ w'.endSaid := by
    intro vs
    induction vs with
    | nil => intro _; exact ⟨_, r1, rfl, rfl, rfl, fun _ h => by cases h⟩
    | cons v vs ih =>
      intro hv
      obtain ⟨w', r', a, b, c, d⟩ := ih (fun u hu => hv u (List.mem_cons_of_mem _ hu))
      obtain ⟨x, y⟩ := at1 v (hv v List.mem_cons_self)
      have st := Step.sayEnd (P := six) (w := w') v (by rw [c, x]; rfl) (by rw [c, y])
      have e0 : (w'.loc v).e = 0 := by rw [c]; simp only [Loc.e, x]; rfl
      rw [e0] at st
      refine ⟨_, r'.step st, a, b, c, ?_⟩
      intro u hu
      rcases List.mem_cons.mp hu with hu | hu
      · subst hu; exact List.mem_cons_self
      · exact List.mem_cons_of_mem _ (d u hu)
  obtain ⟨w', r', a, b, c, d⟩ := say honest (fun _ h => h)
  exact ⟨w', r', a.trans hs, b.trans hc, fun v hv => by rw [c]; exact at1 v hv, d⟩

theorem put {w : World} (r : Reach six w) (x : Item) (h : Valid six w x) {c : List Item}
    (hc : w.chain = c) : ∃ w', Reach six w' ∧ w'.chain = x :: c ∧ w'.signed = w.signed ∧
      w'.loc = w.loc ∧ w'.endSaid = w.endSaid :=
  ⟨_, r.step (.append x h), congrArg (x :: ·) hc, rfl, rfl, rfl⟩

theorem put_ends {w : World} (r : Reach six w) (hc : w.chain = [.closing])
    (he : ∀ v ∈ honest, (v, 0) ∈ w.endSaid) : ∃ w', Reach six w' ∧
      w'.chain = [.endWord 4, .endWord 3, .endWord 2, .endWord 1, .endWord 0, .closing] ∧
      w'.signed = w.signed ∧ w'.loc = w.loc := by
  have ok : ∀ {w' : World} {c : List Item} (v : V), w'.chain = c → w'.endSaid = w.endSaid →
      clos c = true → ep c = 0 → v ∈ six.com 0 → v ∉ ends c → v ∈ honest →
      Valid six w' (.endWord v) := by
    intro w' c v h1 h2 h3 h4 h5 h6 h7
    subst h1
    exact ⟨h3, h4 ▸ h5, h6, by rw [h4, h2]; exact he v h7⟩
  obtain ⟨a, ra, ca, sa, la, ea⟩ := put r (.endWord 0)
    (ok 0 hc rfl rfl rfl (by decide) (by decide) (by decide)) hc
  obtain ⟨b, rb, cb, sb, lb, eb⟩ := put ra (.endWord 1)
    (ok 1 ca ea rfl rfl (by decide) (by decide) (by decide)) ca
  obtain ⟨c, rc, cc, sc, lc, ec⟩ := put rb (.endWord 2)
    (ok 2 cb (eb.trans ea) rfl rfl (by decide) (by decide) (by decide)) cb
  obtain ⟨d, rd, cd, sd, ld, ed⟩ := put rc (.endWord 3)
    (ok 3 cc (ec.trans (eb.trans ea)) rfl rfl (by decide) (by decide) (by decide)) cc
  obtain ⟨e, re, ce, se, le, _⟩ := put rd (.endWord 4)
    (ok 4 cd (ed.trans (ec.trans (eb.trans ea))) rfl rfl (by decide) (by decide) (by decide)) cd
  exact ⟨e, re, ce, se.trans (sd.trans (sc.trans (sb.trans sa))),
    le.trans (ld.trans (lc.trans (lb.trans la)))⟩

/-- The epoch ends, and every honest validator has seen it. -/
theorem epoch_one : ∃ w, Reach six w ∧ w.signed = [oC, oB, oA] ∧
    w.chain = [.handover [], .endWord 4, .endWord 3, .endWord 2, .endWord 1, .endWord 0,
      .closing] ∧ ∀ v ∈ honest, (w.loc v).vw = w.chain ∧ (w.loc v).hand = [] := by
  obtain ⟨w, r, hs, hc, hl, he⟩ := all_said
  obtain ⟨a, ra, ca, sa, la⟩ := put_ends r hc he
  have hv : Valid six a (.handover []) := by
    simp only [Valid, ca]
    exact ⟨⟨rfl, by decide⟩, fun _ h => by cases h⟩
  obtain ⟨b, rb, cb, sb, lb, _⟩ := put ra (.handover []) hv ca
  obtain ⟨g, r9, h1⟩ := reach_catch_up rb
    [.handover [], .endWord 4, .endWord 3, .endWord 2, .endWord 1, .endWord 0] [.closing]
    honest (by decide) cb (fun v hv => by rw [lb, la]; exact (hl v hv).1)
  refine ⟨_, r9, sb.trans (sa.trans hs), cb, ?_⟩
  intro v hv
  have h2 : (w.loc v).vw = [.closing] := (hl v hv).1
  show (g v).vw = b.chain ∧ (g v).hand = []
  rw [h1 v hv, cb, lb, la]
  simp only [List.foldr_cons, List.foldr_nil, recv, h2, and_self]

/-- **The stuck coin is paid in the next epoch**, with three and two old votes on it. -/
theorem stuck_coin_example : ∃ w, Reach six w ∧ Settled six w 1 oC := by
  obtain ⟨w, r, hs, hc, hl⟩ := epoch_one
  have mem : ∀ v ∈ six.com 1, v ∉ six.bad 1 → v ∈ honest := by decide
  obtain ⟨w', s, _, st⟩ := honest_order_settles r (e := 1) (o := oC) (by rw [hs]; decide)
    (fun v h1 h2 => by
      obtain ⟨a, b⟩ := hl v (mem v h1 h2)
      rw [hc] at a
      refine ⟨by simp only [Loc.e, a]; rfl, by rw [a]; rfl, trivial, by decide,
        by rw [a]; rfl, by decide, by decide, ?_⟩
      show ∀ q ∈ [7], _
      simp only [Loc.work, b, a, List.map_nil, List.nil_append]
      exact coin_there (by intro e o h; simp at h) (by intro rs h; simpa using h))
    (by
      rw [hs]
      intro c h1 h2
      have : c = oC ∨ c = oB ∨ c = oA := by simpa using h1
      rcases this with rfl | rfl | rfl
      · intros; rfl
      · exact absurd h2 (by decide)
      · exact absurd h2 (by decide))
  exact ⟨w', r.steps s, st⟩

end FastPayEpoch
