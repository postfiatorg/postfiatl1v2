import NotStuck.Binary

/-!
# COB-10 is never stuck

The way out of any state: round after round, all of `U` confirm the same values, answer the
question of COB-8 (which is not stuck either), and either stop or go on with fewer values.
-/

namespace NotStuck.Val

open CobaltV2 CobaltV2.Value CobaltV2.Value.Msg

variable {N V K : Type}

/-- The messages that a validator with a result may still owe the others. -/
def owed : Msg V K → Prop
  | finish _ _ => True
  | stop _ (.finish _) => True
  | _ => False

/-- The rule of COB-10 as the text has it. Whoever has a result stops, up to the FINISH that it
owes. In step 2 a validator sends FINISH or CONT, not both. New valid values come only from the
healthy (`Known`), as COB-14 sees to. In a question, the rule of COB-8 as the text has it. -/
def vRule (net : Net N) (rank : K → V → Nat) (Known : V → Prop) : Rule N (Msg V K) :=
  fun i d g m => Value.rule net rank i d g m ∧ ((∀ A r, ¬ d (result A r)) ∨ owed m) ∧
    (∀ A, m = valid A → Known A) ∧
    (∀ C r, m = cont C r → (∀ A, ¬ d (finish A r)) ∨ GoodCont net i d g r) ∧
    ∀ r x, m = stop r x → (∀ v, ¬ d (stop r (.output v))) ∨ ∃ v, x = .finish v

variable {net : Net N} {rank : K → V → Nat} {Known : V → Prop} {H U : N → Prop}
  {w w' : World N (Msg V K)}

theorem toRule : ∀ i d g m, vRule net rank Known i d g m → Value.rule net rank i d g m :=
  fun _ _ _ _ h => h.1

/-- All healthy validators get the same coins, in the questions and for the ranks. -/
structure Coins (H : N → Prop) (w : World N (Msg V K)) : Prop where
  bits : ∀ r, Bin.Coin H (w.pull (stop r))
  ranks : ∀ i j A s B t r, H i → H j → w.did i (next A s r) → w.did j (next B t r) → s = t

theorem Coins.new {F : List (Msg V K)} (h : Coins H w) (hn : New U F w w')
    (h1 : ∀ r v s b q, stop r (.next v s b q) ∉ F) (h2 : ∀ A s r, next A s r ∉ F) :
    Coins H w' where
  bits r i j _ _ _ _ _ _ q hi hj a b := h.bits r i j _ _ _ _ _ _ q hi hj
    (hn.old a (h1 _ _ _ _ _)) (hn.old b (h1 _ _ _ _ _))
  ranks i j _ _ _ _ r hi hj a b := h.ranks i j _ _ _ _ r hi hj
    (hn.old a (h2 _ _ _)) (hn.old b (h2 _ _ _))

theorem values_later {v w : World N (Msg V K)} (hle : v.Le w) {i : N} {r : Nat} {A : V}
    (h : values net i (v.did i) (v.got i) r A) : values net i (w.did i) (w.got i) r A := by
  cases r with
  | zero => exact hle.did _ _ h
  | succ r => exact Strong.later h hle

theorem goodCont_later {v w : World N (Msg V K)} (hle : v.Le w) {i : N} {r : Nat}
    (h : GoodCont net i (v.did i) (v.got i) r) : GoodCont net i (w.did i) (w.got i) r := by
  obtain ⟨j, C, h1, h2, h3⟩ := h
  exact ⟨j, C, hle.got _ _ _ h1, h2, fun A hA => values_later hle (h3 A hA)⟩

/-- If the values of the round are not touched, they stay the same. -/
theorem values_new {F : List (Msg V K)} (hn : New U F w w') (hle : w.Le w') {i : N} {r : Nat}
    (hF : ∀ A, valid A ∉ F ∧ init A r ∉ F) (A : V) :
    values net i (w'.did i) (w'.got i) r A ↔ values net i (w.did i) (w.got i) r A := by
  refine ⟨fun h => ?_, values_later hle⟩
  cases r with
  | zero => exact hn.old h (hF A).1
  | succ r =>
    intro S hS
    refine (h S hS).mono ?_
    rintro j _ ⟨m, rfl, hg⟩
    exact ⟨_, rfl, (hn.got i j _ hg).resolve_right (hF A).2⟩

/-! ### One question at a time -/

/-- A continuation of the question of round `r` is one of the whole. -/
theorem lift (r : Nat) (hU : ∀ i, U i → (∀ A q, ¬ w.did i (result A q)) ∨
      ∃ v, w.did i (stop r (.output v))) {u : World N Binary.Msg}
    (h : Cont net U (Bin.sRule net False) (w.pull (stop r)) u) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ w'.pull (stop r) = u ∧
      (∀ i m, (∀ x, m ≠ stop r x) → w'.did i m → w.did i m) ∧
      (∀ i j m, (∀ x, m ≠ stop r x) → w'.got i j m → w.got i j m) := by
  have inj : ∀ a b : Binary.Msg, (stop r a : Msg V K) = stop r b → a = b := fun a b h => by
    injection h
  induction h with
  | refl => exact ⟨w, .refl, rfl, fun _ _ _ h => h, fun _ _ _ _ h => h⟩
  | @act u i m _ hi hr ih =>
    obtain ⟨w1, c, rfl, h1, h2⟩ := ih
    obtain ⟨hr1, hr2, hr3⟩ := hr
    have hnores : (∀ A q, ¬ w1.did i (result A q)) ∨ owed (stop r m : Msg V K) := by
      rcases hr2 with hno | ⟨v, rfl⟩
      · rcases hU i hi with h | ⟨v, h⟩
        · exact .inl fun A q hd => h A q (h1 i _ (by simp) hd)
        · exact (hno v (c.le.did _ _ h)).elim
      · exact .inr trivial
    refine ⟨w1.act i (stop r m), .act i _ c hi ⟨⟨hr1, fun e => ?_, fun e => ?_⟩, hnores,
      by simp, by simp, ?_⟩, ?_, ?_, fun j k x hx h => h2 j k x hx h⟩
    · exact (hr3 true e).elim
    · exact (hr3 false e).elim
    · intro q x e
      injection e with e1 e2
      subst e1; subst e2
      exact hr2
    · simp only [World.pull, World.act, World.mk.injEq, and_true]
      funext j y
      exact propext ⟨fun h => h.imp_right fun ⟨a, b⟩ => ⟨a, inj _ _ b⟩,
        fun h => h.imp_right fun ⟨a, b⟩ => ⟨a, b ▸ rfl⟩⟩
    · rintro j x hx (h | ⟨_, rfl⟩)
      · exact h1 j x hx h
      · exact (hx m rfl).elim
  | @deliver u i j m _ hi hj ht hd ih =>
    obtain ⟨w1, c, rfl, h1, h2⟩ := ih
    refine ⟨w1.deliver i j (stop r m), .deliver i j _ c hi hj ht hd, ?_,
      fun k x hx h => h1 k x hx h, ?_⟩
    · simp only [World.pull, World.deliver, World.mk.injEq, true_and]
      funext a b y
      exact propext ⟨fun h => h.imp_right fun ⟨p, q, e⟩ => ⟨p, q, inj _ _ e⟩,
        fun h => h.imp_right fun ⟨p, q, e⟩ => ⟨p, q, e ▸ rfl⟩⟩
    · rintro a b x hx (h | ⟨_, _, rfl⟩)
      · exact h2 a b x hx h
      · exact (hx m rfl).elim

theorem Coins.lifted (h : Coins H w) {r : Nat} (hb : Bin.Coin H (w'.pull (stop r)))
    (hold : ∀ i m, (∀ x, m ≠ stop r x) → w'.did i m → w.did i m) : Coins H w' where
  bits q := by
    by_cases hq : q = r
    · exact hq ▸ hb
    · intro i j _ _ _ _ _ _ p hi hj a b
      have ne : ∀ (m x : Binary.Msg), (stop q m : Msg V K) ≠ stop r x := fun m x e => by
        injection e with e _; exact hq e
      exact h.bits q i j _ _ _ _ _ _ p hi hj (hold _ _ (ne _) a) (hold _ _ (ne _) b)
  ranks i j _ _ _ _ p hi hj a b := h.ranks i j _ _ _ _ p hi hj
    (hold _ _ (by simp) a) (hold _ _ (by simp) b)

theorem values_lifted (hle : w.Le w') {r : Nat}
    (h1 : ∀ i m, (∀ x, m ≠ stop r x) → w'.did i m → w.did i m)
    (h2 : ∀ i j m, (∀ x, m ≠ stop r x) → w'.got i j m → w.got i j m) {i : N} (q : Nat) (A : V) :
    values net i (w'.did i) (w'.got i) q A ↔ values net i (w.did i) (w.got i) q A := by
  refine ⟨fun h => ?_, values_later hle⟩
  cases q with
  | zero => exact h1 _ _ (by simp) h
  | succ q =>
    intro S hS
    refine (h S hS).mono ?_
    rintro j _ ⟨m, rfl, hg⟩
    exact ⟨_, rfl, h2 _ _ _ (by simp) hg⟩

/-! ### What healthy validators have in common -/

theorem finish_from (hC : Core net H U) (hw : Reachable net (Value.rule net rank) w) {i : N}
    (hi : H i) {x : V} {r : Nat} (h : w.did i (finish x r)) :
    ∃ o v, H o ∧ v.Le w ∧ Reachable net (Value.rule net rank) v ∧
      Voted net o (v.did o) (v.got o) r ∧
      ∀ B, values net o (v.did o) (v.got o) r B ↔ B = x := by
  obtain ⟨o, v, hc, hv, hle, _, hb⟩ := hC.closedH.origin
    (Base := fun i d g => Voted net i d g r ∧ ∀ B, values net i d g r B ↔ B = x)
    (fun _ _ _ hr => hr.2.imp_right fun h => h.2) hw hi h
  exact ⟨o, v, hc.last, hle, hv, hb⟩

theorem finish_same (hC : Core net H U) (hw : Reachable net (Value.rule net rank) w) {i j : N}
    (hi : H i) (hj : H j) {x y : V} {r : Nat} (hx : w.did i (finish x r))
    (hy : w.did j (finish y r)) : x = y := by
  obtain ⟨o, v, ho, hle, hv, h1, h2⟩ := finish_from hC hw hi hx
  obtain ⟨o', v', ho', hle', hv', h1', h2'⟩ := finish_from hC hw hj hy
  obtain ⟨h, m, m', _, ⟨A, hA, rfl⟩, ⟨B, hB, rfl⟩, hd, hd'⟩ :=
    (hC.linked o o' ho ho').common hv hv' h1 h1'
  have := elect_once hw (hle.did _ _ hd) (hle'.did _ _ hd')
  rw [← (h2 A).mp hA, ← (h2' B).mp hB, this]

/-- Behind a choice for the next round stand two values or more. -/
theorem next_two (hC : Core net H U) (hw : Reachable net (Value.rule net rank) w) {i : N}
    (hi : H i) {A : V} {s : K} {r : Nat} (h : w.did i (next A s r)) :
    ∃ v : World N (Msg V K), v.Le w ∧ values net i (v.did i) (v.got i) r A ∧
      (∀ B, values net i (v.did i) (v.got i) r B → rank s A ≤ rank s B) ∧
      ∃ B C, B ≠ C ∧ values net i (v.did i) (v.got i) r B ∧
        values net i (v.did i) (v.got i) r C := by
  obtain ⟨v, hv, hle, _, _, _, ⟨C, hCv, hs⟩, hA, hmin⟩ := hw.justified h
  refine ⟨v, hle, hA, hmin, ?_⟩
  obtain ⟨o, m, ho, ⟨C', hCC, rfl⟩, hd⟩ := sender hC hv hi hs
  obtain ⟨u, _, _, _, hset, hwhy⟩ := hv.justified hd
  have two : ∃ B D, B ≠ D ∧ B ∈ C' ∧ D ∈ C' := by
    rcases hwhy with ⟨hvoted, hnot⟩ | ⟨_, D, _, ⟨a, b, hab, ha, hb⟩, hD⟩
    · obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset o)
      obtain ⟨_, _, _, ⟨B, hB, _⟩, _⟩ :=
        (hvoted S hS).exists (by have := (net.sound o S hS).alive; omega)
      apply Classical.byContradiction
      intro hno
      refine hnot ⟨B, fun D => ⟨fun hD => ?_, fun e => e ▸ hB⟩⟩
      exact Classical.byContradiction fun hne =>
        hno ⟨D, B, hne, (hset D).mpr hD, (hset B).mpr hB⟩
    · exact ⟨a, b, hab, (hset a).mpr (hD a ha), (hset b).mpr (hD b hb)⟩
  obtain ⟨B, D, hne, hB, hD⟩ := two
  exact ⟨B, D, hne, hCv B ((hCC B).mp hB), hCv D ((hCC D).mp hD)⟩

theorem max_rank (s : K) : ∀ B : List V, B ≠ [] → ∃ m ∈ B, ∀ A ∈ B, rank s A ≤ rank s m
  | [], h => (h rfl).elim
  | [a], _ => ⟨a, by simp, by simp⟩
  | a :: b :: l, _ => by
    obtain ⟨m, hm, h⟩ := max_rank s (b :: l) (by simp)
    by_cases hle : rank s a ≤ rank s m
    · refine ⟨m, List.mem_cons_of_mem _ hm, fun A hA => ?_⟩
      rcases List.mem_cons.mp hA with rfl | hA
      · exact hle
      · exact h A hA
    · refine ⟨a, List.mem_cons_self, fun A hA => ?_⟩
      rcases List.mem_cons.mp hA with rfl | hA
      · exact Nat.le_refl _
      · have := h A hA; omega

theorem min_rank (s : K) : ∀ B : List V, B ≠ [] → ∃ m ∈ B, ∀ A ∈ B, rank s m ≤ rank s A
  | [], h => (h rfl).elim
  | [a], _ => ⟨a, by simp, by simp⟩
  | a :: b :: l, _ => by
    obtain ⟨m, hm, h⟩ := min_rank s (b :: l) (by simp)
    by_cases hle : rank s m ≤ rank s a
    · refine ⟨m, List.mem_cons_of_mem _ hm, fun A hA => ?_⟩
      rcases List.mem_cons.mp hA with rfl | hA
      · exact hle
      · exact h A hA
    · refine ⟨a, List.mem_cons_self, fun A hA => ?_⟩
      rcases List.mem_cons.mp hA with rfl | hA
      · exact Nat.le_refl _
      · have := h A hA; omega

open Classical in
/-- Lemma 27: in every round the healthy validators confirm at least one value less. -/
theorem fewer (hC : Core net H U) (hinj : ∀ s A B, rank s A = rank s B → A = B)
    (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {B0 : List V}
    (h0 : ∀ i A, H i → w.did i (valid A) → A ∈ B0) (r : Nat) :
    ∃ B : List V, B.length ≤ B0.length - r ∧ (∀ A ∈ B, A ∈ B0) ∧
      ∀ i A, H i → values net i (w.did i) (w.got i) r A → A ∈ B := by
  induction r with
  | zero => exact ⟨B0, Nat.le_refl _, fun _ h => h, fun i A hi h => h0 i A hi h⟩
  | succ r ih =>
    obtain ⟨B, hlen, hsub, hB⟩ := ih
    -- everything in the next round comes from a choice in this one
    have from_ : ∀ i A, H i → values net i (w.did i) (w.got i) (r + 1) A →
        ∃ o D s, H o ∧ w.did o (next D s r) ∧
          (A = D ∨ (A ∈ B ∧ rank s A < rank s D)) := by
      intro i A hi h
      obtain ⟨j, _, hj, rfl, hd⟩ := sender hC hw hi h
      obtain ⟨o, v, hc, _, hle, _, hb⟩ := hC.closedH.origin
        (Base := fun i d g => (∃ s, d (next A s r)) ∨
          (values net i d g r A ∧ ∃ B s, d (next B s r) ∧ rank s A < rank s B))
        (fun _ _ _ hr => by
          rcases hr with h | h | h
          · exact .inl (.inl h)
          · exact .inr h
          · exact .inl (.inr h)) hw hj hd
      rcases hb with ⟨s, h⟩ | ⟨hv, D, s, h, hlt⟩
      · exact ⟨o, A, s, hc.last, hle.did _ _ h, .inl rfl⟩
      · exact ⟨o, D, s, hc.last, hle.did _ _ h, .inr ⟨hB o A hc.last (values_later hle hv), hlt⟩⟩
    by_cases hnone : ∃ o D s, H o ∧ w.did o (next D s r)
    · obtain ⟨o, D, s, ho, hd⟩ := hnone
      have inB : ∀ {o D s}, H o → w.did o (next D s r) → D ∈ B := by
        intro o D s ho hd
        obtain ⟨v, hle, hD, _⟩ := next_two hC hw ho hd
        exact hB o D ho (values_later hle hD)
      have hne : B ≠ [] := fun e => by have := inB ho hd; rw [e] at this; cases this
      obtain ⟨m, hm, hmax⟩ := max_rank (rank := rank) s B hne
      refine ⟨B.filter fun x => decide (x ≠ m), ?_, fun A hA => hsub A (List.mem_filter.mp hA).1,
        fun i A hi h => ?_⟩
      · have h1 := List.length_filter_lt_length_iff_exists
          (p := fun x => decide (x ≠ m)) (l := B) |>.mpr ⟨m, hm, by simp⟩
        omega
      · obtain ⟨o', D', s', ho', hd', hwhy⟩ := from_ i A hi h
        have hs : s' = s := hcoin.ranks o' o _ _ _ _ r ho' ho hd' hd
        subst hs
        refine List.mem_filter.mpr ⟨?_, by
          simp only [ne_eq, decide_eq_true_eq]
          rintro rfl
          rcases hwhy with rfl | ⟨_, hlt⟩
          · obtain ⟨v, hle, _, hmin, a, b, hab, ha, hb⟩ := next_two hC hw ho' hd'
            have h1 := hmax a (hB o' a ho' (values_later hle ha))
            have h2 := hmax b (hB o' b ho' (values_later hle hb))
            have h3 := hmin a ha
            have h4 := hmin b hb
            exact hab (hinj s' a b (by omega))
          · have := hmax D' (inB ho' hd')
            omega⟩
        rcases hwhy with rfl | ⟨hA, _⟩
        · exact inB ho' hd'
        · exact hA
    · refine ⟨[], Nat.zero_le _, by simp, fun i A hi h => ?_⟩
      obtain ⟨o, D, s, ho, hd, _⟩ := from_ i A hi h
      exact (hnone ⟨o, D, s, ho, hd⟩).elim

variable (hC : Core net H U) (all : List N) (hall : ∀ i, i ∈ all)
include hC all hall

/-! ### The end -/

/-- If a healthy validator has strong support for FINISH(A, r), and round `r` is the first one
that the questions answer with 1, all of `U` can get the result `A`. -/
theorem finish_all (hw : Reachable net (Value.rule net rank) w) {e : N} (he : H e) {A : V}
    {r : Nat} (hs : Strong (net.view e) (w.got e) (· = finish A r))
    (hyes : ∀ i, U i → w.did i (stop r (.output true)))
    (hno : ∀ i, U i → ∀ q, q < r → w.did i (stop q (.output false)))
    (hval : ∀ i, U i → w.did i (valid A)) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ ∀ i, U i → w'.did i (result A r) := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (vRule net rank Known) all hall [finish A r] w
  have hw1 := c1.reachable toRule hliar hw
  obtain ⟨b, _, hb, rfl, hdb⟩ := sender hC hw1 he (hs.later c1.le)
  have sent : ∀ i, U i → w1.did i (finish A r) := by
    intro i hi
    have hweak := amplify hC hw1 (m := finish A r)
      (fun a b ha hb ht hd => f1.arrives a b _ ha hb ht (by simp) hd) he hi (hs.later c1.le)
    by_cases h : ∃ B, w1.did i (finish B r)
    · obtain ⟨B, hB⟩ := h
      exact finish_same hC hw1 (hC.sub i hi) hb hB hdb ▸ hB
    · exact f1.acts i _ hi (by simp)
        ⟨⟨fun B hB => h ⟨B, hB⟩, .inr ⟨c1.le.did _ _ (hyes i hi), hweak⟩⟩, .inr trivial,
          by simp, by simp, by simp⟩
  obtain ⟨w2, c2, n2, f2⟩ := fill net U (vRule net rank Known) all hall [result A r] w1
  have hw2 := c2.reachable toRule hliar hw1
  have c12 := c1.trans c2
  refine ⟨w2, c12, fun i hi => ?_⟩
  have rule_ : Value.rule net rank i (w2.did i) (w2.got i) (result A r) :=
    ⟨c12.le.did _ _ (hval i hi), Strong.later (gather hC hi fun a ha ht =>
      ⟨_, rfl, f1.arrives i a _ hi (hC.works a ha) ht (by simp) (sent a ha)⟩) c2.le,
      c12.le.did _ _ (hyes i hi), fun q hq => c12.le.did _ _ (hno i hi q hq)⟩
  by_cases h : ∃ B q, w2.did i (result B q)
  · obtain ⟨B, q, hB⟩ := h
    have hstep := Reachable.step hw2 (Step.act i (result A r) (hliar i hi) rule_)
    have hl := hC.linked i i (hC.sub i hi) (hC.sub i hi)
    have hA : (w2.act i (result A r)).did i (result A r) := .inr ⟨rfl, rfl⟩
    have hB' : (w2.act i (result A r)).did i (result B q) := .inl hB
    have h1 := same_round hstep hl hA hB'
    have h2 := same_round hstep hl hB' hA
    have hq : q = r := by omega
    subst hq
    exact consistency hstep hl hB' hA ▸ hB
  · exact f2.acts i _ hi (by simp)
      ⟨rule_, .inl fun B q hB => h ⟨B, q, hB⟩, by simp, by simp, by simp⟩

/-- If a healthy validator has the result of a question, all of `U` can get it. -/
theorem answer_all (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {e : N}
    (he : H e) {r : Nat} {v : Bool} (h : w.did e (stop r (.output v)))
    (hU : ∀ i, U i → (∀ A q, ¬ w.did i (result A q)) ∨ ∃ v, w.did i (stop r (.output v))) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      (∀ i, U i → w'.did i (stop r (.output v))) ∧
      ∀ i A q, w'.did i (result A q) → w.did i (result A q) := by
  have hr := stop_run hw r
  obtain ⟨u, c, h1, h2⟩ := Bin.finish_all (inp := False) hC all hall hr (hcoin.bits r) he
    (Binary.output_strong hr h)
  obtain ⟨w', c', rfl, h3, _⟩ := lift (rank := rank) (Known := Known) r hU c
  exact ⟨w', c', hcoin.lifted h1 h3, h2, fun i A q => h3 i _ (by simp)⟩

/-- One result is enough. -/
theorem one_result (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {e : N}
    (he : H e) {A : V} {r : Nat} (h : w.did e (result A r)) (hA : Known A) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ ∀ i, U i → ∃ A r, w'.did i (result A r) := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  obtain ⟨_, hstrong, hyes, hno⟩ := result_facts hw h
  -- whoever has a result already has it for the same round
  have have_ : ∀ {w' : World N (Msg V K)}, Reachable net (Value.rule net rank) w' → w.Le w' →
      ∀ i, U i → (∀ B q, ¬ w'.did i (result B q)) ∨
        (w'.did i (valid A) ∧ ∀ q, q ≤ r → ∃ v, w'.did i (stop q (.output v))) := by
    intro w' hw' hle i hi
    by_cases h' : ∃ B q, w'.did i (result B q)
    · obtain ⟨B, q, hB⟩ := h'
      have hl := hC.linked i e (hC.sub i hi) he
      have h1 := same_round hw' hl hB (hle.did _ _ h)
      have h2 := same_round hw' hl.symm (hle.did _ _ h) hB
      have hq : q = r := by omega
      subst hq
      have hBA := consistency hw' hl hB (hle.did _ _ h)
      subst hBA
      obtain ⟨g1, _, g3, g4⟩ := result_facts hw' hB
      refine .inr ⟨g1, fun p hp => ?_⟩
      rcases Nat.lt_or_eq_of_le hp with hp | rfl
      · exact ⟨_, g4 p hp⟩
      · exact ⟨_, g3⟩
    · exact .inl fun B q hB => h' ⟨B, q, hB⟩
  have answers : ∀ n, n ≤ r → ∃ w', Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      ∀ q, q < n → ∀ i, U i → w'.did i (stop q (.output false)) := by
    intro n
    induction n with
    | zero => exact fun _ => ⟨w, .refl, hcoin, fun q hq => by omega⟩
    | succ n ih =>
      intro hn
      obtain ⟨w1, c1, hc1, h1⟩ := ih (by omega)
      have hw1 := c1.reachable toRule hliar hw
      obtain ⟨w2, c2, hc2, h2, _⟩ := answer_all (rank := rank) (Known := Known) hC all hall hw1 hc1
        he (c1.le.did _ _ (hno n (by omega)))
        (fun i hi => (have_ hw1 c1.le i hi).imp_right fun h => h.2 n (by omega))
      refine ⟨w2, c1.trans c2, hc2, fun q hq i hi => ?_⟩
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hq) with hq | rfl
      · exact c2.le.did _ _ (h1 q hq i hi)
      · exact h2 i hi
  obtain ⟨w1, c1, hc1, h1⟩ := answers r (Nat.le_refl _)
  have hw1 := c1.reachable toRule hliar hw
  obtain ⟨w2, c2, _, h2, _⟩ := answer_all (rank := rank) (Known := Known) hC all hall hw1 hc1
    he (c1.le.did _ _ hyes) (fun i hi => (have_ hw1 c1.le i hi).imp_right fun h => h.2 r (Nat.le_refl _))
  have hw2 := c2.reachable toRule hliar hw1
  obtain ⟨w3, c3, n3, f3⟩ := fill net U (vRule net rank Known) all hall [valid A] w2
  have hw3 := c3.reachable toRule hliar hw2
  have c13 := (c1.trans c2).trans c3
  have hvalid : ∀ i, U i → w3.did i (valid A) := by
    intro i hi
    rcases have_ hw3 c13.le i hi with hn | hn
    · exact f3.acts i _ hi (by simp) ⟨trivial, .inl hn, by rintro B ⟨⟩; exact hA, by simp, by simp⟩
    · exact hn.1
  obtain ⟨w4, c4, h4⟩ := finish_all (rank := rank) (Known := Known) hC all hall hw3 he
    (hstrong.later c13.le) (fun i hi => c3.le.did _ _ (h2 i hi))
    (fun i hi q hq => (c2.trans c3).le.did _ _ (h1 q hq i hi)) hvalid
  exact ⟨w4, c13.trans c4, fun i hi => ⟨A, r, h4 i hi⟩⟩

/-! ### One round -/

/-- All of `U` are in round `r`, nobody of `U` has a result, and all have the values `B0`. -/
structure InRound (net : Net N) (U : N → Prop) (B0 : List V) (w : World N (Msg V K)) (r : Nat) :
    Prop where
  vals : ∀ i, U i → ∃ A, values net i (w.did i) (w.got i) r A
  zeros : ∀ i, U i → ∀ q, q < r → w.did i (stop q (.output false))
  open_ : ∀ i, U i → ∀ A q, ¬ w.did i (result A q)
  valid_ : ∀ i, U i → ∀ A ∈ B0, w.did i (valid A)
  bound : ∀ i A, H i → w.did i (valid A) → A ∈ B0

omit hC all hall in
theorem InRound.new {B0 : List V} {r : Nat} {F : List (Msg V K)}
    (h : InRound (H := H) net U B0 w r) (hn : New U F w w') (hle : w.Le w')
    (h1 : ∀ A q, result A q ∉ F) (h2 : ∀ A, valid A ∉ F) :
    InRound (H := H) net U B0 w' r where
  vals i hi := (h.vals i hi).imp fun _ h => values_later hle h
  zeros i hi q hq := hle.did _ _ (h.zeros i hi q hq)
  open_ i hi A q hd := h.open_ i hi A q (hn.old hd (h1 A q))
  valid_ i hi A hA := hle.did _ _ (h.valid_ i hi A hA)
  bound i A hi hd := h.bound i A hi (hn.old hd (h2 A))

open Classical in
/-- Lemma 26: all of `U` confirm the same values. -/
theorem same_values (hinj : ∀ s A B, rank s A = rank s B → A = B)
    (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {B0 : List V} {r : Nat}
    (hr : InRound (H := H) net U B0 w r) :
    ∃ (w' : World N (Msg V K)) (L : List V), Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      InRound (H := H) net U B0 w' r ∧ (∀ A ∈ L, A ∈ B0) ∧
      ∀ i, U i → ∀ A, values net i (w'.did i) (w'.got i) r A ↔ A ∈ L := by
  cases r with
  | zero => exact ⟨w, B0, .refl, hcoin, hr, fun _ h => h, fun i hi A =>
      ⟨hr.bound i A (hC.sub i hi), hr.valid_ i hi A⟩⟩
  | succ r =>
    obtain ⟨w1, c1, n1, f1⟩ := fill net U (vRule net rank Known) all hall
      (B0.map fun A => init A (r + 1)) w
    have hw1 := c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw
    have hcoin1 := hcoin.new n1 (by simp) (by simp)
    have hr1 := hr.new n1 c1.le (by simp) (by simp)
    obtain ⟨B, _, hsub, hB⟩ := fewer hC hinj hw1 hcoin1 hr1.bound (r + 1)
    have mem : ∀ A ∈ B0, init A (r + 1) ∈ B0.map fun A => (init A (r + 1) : Msg V K) :=
      fun A hA => List.mem_map.mpr ⟨A, hA, rfl⟩
    have same : ∀ i j, U i → U j → ∀ A, values net i (w1.did i) (w1.got i) (r + 1) A →
        values net j (w1.did j) (w1.got j) (r + 1) A := by
      intro i j hi hj A h
      have hA := mem A (hsub A (hB i A (hC.sub i hi) h))
      refine gather hC hj fun a ha ht => ⟨_, rfl, f1.arrives j a _ hj (hC.works a ha) ht hA ?_⟩
      exact f1.acts a _ ha hA ⟨.inr (.inl (amplify hC hw1
        (fun x y hx hy ht hd => f1.arrives x y _ hx hy ht hA hd) (hC.sub i hi) ha h)),
        .inl (hr1.open_ a ha), by simp, by simp, by simp⟩
    refine ⟨w1, B0.filter fun A => decide (∃ i, U i ∧
      values net i (w1.did i) (w1.got i) (r + 1) A), c1, hcoin1, hr1,
      fun A hA => (List.mem_filter.mp hA).1, fun i hi A => ⟨fun h => ?_, fun h => ?_⟩⟩
    · exact List.mem_filter.mpr ⟨hsub A (hB i A (hC.sub i hi) h), by simpa using ⟨i, hi, h⟩⟩
    · obtain ⟨j, hj, h⟩ : ∃ i, U i ∧ values net i (w1.did i) (w1.got i) (r + 1) A := by
        simpa using (List.mem_filter.mp h).2
      exact same j i hj hi A h

/-- The first part of lemma 28: all of `U` answer the question of the round. -/
theorem votes (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {B0 : List V}
    {r : Nat} (hr : InRound (H := H) net U B0 w r) {L : List V}
    (hL : ∀ i, U i → ∀ A, values net i (w.did i) (w.got i) r A ↔ A ∈ L) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      InRound (H := H) net U B0 w' r ∧
      (∀ i, U i → ∀ A, values net i (w'.did i) (w'.got i) r A ↔ A ∈ L) ∧
      ((∃ e v, U e ∧ w'.did e (stop r (.output v))) ∨
        ∀ i, U i → ∃ v, w'.did i (stop r (.input v))) := by
  let F : List (Msg V K) := L.map (fun A => elect A r) ++ L.map (fun A => finish A r) ++
    [cont L r, stop r (.input true), stop r (.input false)]
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (vRule net rank Known) all hall F w
  have hw1 := c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw
  have hcoin1 := hcoin.new n1 (by simp [F]) (by simp [F])
  have hr1 := hr.new n1 c1.le (by simp [F]) (by simp [F])
  have hL1 : ∀ i, U i → ∀ A, values net i (w1.did i) (w1.got i) r A ↔ A ∈ L := fun i hi A =>
    (values_new n1 c1.le (by simp [F]) A).trans (hL i hi A)
  have me : ∀ A ∈ L, elect A r ∈ F := fun A hA => by simp [F, hA]
  have mf : ∀ A ∈ L, finish A r ∈ F := fun A hA => by simp [F, hA]
  have mc : cont L r ∈ F := by simp [F]
  have mi : ∀ v, stop r (.input v) ∈ F := fun v => by cases v <;> simp [F]
  have elects : ∀ i, U i → ∃ A ∈ L, w1.did i (elect A r) := by
    intro i hi
    by_cases h : ∃ A, w1.did i (elect A r)
    · obtain ⟨A, hA⟩ := h
      obtain ⟨v, _, hle, _, hv, _⟩ := hw1.justified hA
      exact ⟨A, (hL1 i hi A).mp (values_later hle hv), hA⟩
    · obtain ⟨A, hA⟩ := hr1.vals i hi
      have hAL := (hL1 i hi A).mp hA
      exact ⟨A, hAL, f1.acts i _ hi (me A hAL) ⟨⟨hA, fun B hB => h ⟨B, hB⟩⟩,
        .inl (hr1.open_ i hi), by simp, by simp, by simp⟩⟩
  have voted : ∀ i, U i → Voted net i (w1.did i) (w1.got i) r := fun i hi =>
    gather hC hi fun a ha ht => by
      obtain ⟨A, hA, hd⟩ := elects a ha
      exact ⟨_, ⟨A, (hL1 i hi A).mpr hA, rfl⟩, f1.arrives i a _ hi (hC.works a ha) ht (me A hA) hd⟩
  -- each one has sent FINISH, or CONT with two values or more
  have sent : ∀ i, U i → (∃ A, w1.did i (finish A r)) ∨
      (w1.did i (cont L r) ∧ ∃ A B, A ≠ B ∧ A ∈ L ∧ B ∈ L) := by
    intro i hi
    by_cases h : ∃ A, w1.did i (finish A r)
    · exact .inl h
    right
    have hnot : ¬ ∃ A, ∀ B, values net i (w1.did i) (w1.got i) r B ↔ B = A := by
      rintro ⟨A, hA⟩
      exact h ⟨A, f1.acts i _ hi (mf A ((hL1 i hi A).mp ((hA A).mpr rfl)))
        ⟨⟨fun B hB => h ⟨B, hB⟩, .inl ⟨voted i hi, hA⟩⟩, .inl (hr1.open_ i hi), by simp, by simp,
          by simp⟩⟩
    refine ⟨f1.acts i _ hi mc ⟨⟨fun A => (hL1 i hi A).symm, .inl ⟨voted i hi, hnot⟩⟩,
      .inl (hr1.open_ i hi), by simp, ?_, by simp⟩, ?_⟩
    · rintro C q ⟨⟩
      exact .inl fun A hA => h ⟨A, hA⟩
    · obtain ⟨A, hA⟩ := hr1.vals i hi
      apply Classical.byContradiction
      intro hno
      refine hnot ⟨A, fun B => ⟨fun hB => ?_, fun e => e ▸ hA⟩⟩
      exact Classical.byContradiction fun hne =>
        hno ⟨B, A, hne, (hL1 i hi B).mp hB, (hL1 i hi A).mp hA⟩
  refine ⟨w1, c1, hcoin1, hr1, hL1, ?_⟩
  by_cases hout : ∃ e v, U e ∧ w1.did e (stop r (.output v))
  · exact .inl hout
  refine .inr fun j hj => ?_
  by_cases hin : ∃ v, w1.did j (stop r (.input v))
  · exact hin
  have hopen : ∀ q x, ∀ v, (stop r (.input v) : Msg V K) = stop q x →
      (∀ v, ¬ w1.did j (stop q (.output v))) ∨ ∃ v, x = .finish v := by
    rintro q x v ⟨⟩
    exact .inl fun v h => hout ⟨j, v, hj, h⟩
  by_cases hf : ∀ a, U a → net.Trusts j a → ∃ A, w1.did a (finish A r)
  · -- all whom it listens to have sent the same FINISH
    obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset j)
    obtain ⟨a, haS, ha⟩ :=
      (hC.enough j hj S hS).exists (by have := (net.sound j S hS).alive; omega)
    obtain ⟨A, hA⟩ := hf a ha ⟨S, hS, haS⟩
    have hAL : A ∈ L := by
      obtain ⟨o, v, ho, hle, _, _, h2⟩ := finish_from hC hw1 (hC.sub a ha) hA
      obtain ⟨u, _, hule, _, _, hwhy⟩ := hw1.justified hA
      rcases hwhy with ⟨_, h⟩ | ⟨h, _⟩
      · exact (hL1 a ha A).mp (values_later hule ((h A).mpr rfl))
      · exact (hout ⟨a, true, ha, hule.did _ _ h⟩).elim
    refine ⟨true, f1.acts j _ hj (mi true) ⟨⟨fun v hv => hin ⟨v, hv⟩, fun _ => ⟨A, ?_⟩,
      by simp⟩, .inl (hr1.open_ j hj), by simp, by simp, fun q x => hopen q x true⟩⟩
    refine gather hC hj fun b hb ht => ?_
    obtain ⟨B, hB⟩ := hf b hb ht
    have := finish_same hC hw1 (hC.sub b hb) (hC.sub a ha) hB hA
    subst this
    exact ⟨_, rfl, f1.arrives j b _ hj (hC.works b hb) ht (mf B hAL) hB⟩
  · -- somebody whom it listens to has sent a CONT with two values
    simp only [Classical.not_forall] at hf
    obtain ⟨a, ha, ht, hn⟩ := hf
    obtain ⟨hd, A, B, hne, hA, hB⟩ := (sent a ha).resolve_left hn
    have good : GoodCont net j (w1.did j) (w1.got j) r :=
      ⟨a, L, f1.arrives j a _ hj (hC.works a ha) ht mc hd, ⟨A, B, hne, hA, hB⟩,
        fun D hD => (hL1 j hj D).mpr hD⟩
    have hcont : w1.did j (cont L r) := f1.acts j _ hj mc
      ⟨⟨fun D => (hL1 j hj D).symm, .inr good⟩, .inl (hr1.open_ j hj), by simp, by
        rintro C q ⟨⟩; exact .inr good, by simp⟩
    exact ⟨false, f1.acts j _ hj (mi false) ⟨⟨fun v hv => hin ⟨v, hv⟩, by simp,
      fun _ => ⟨good, L, hcont⟩⟩, .inl (hr1.open_ j hj), by simp, by simp,
      fun q x => hopen q x false⟩⟩

/-- The second part: the question of the round gets one answer. -/
theorem answered (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w)
    {B0 : List V} {r : Nat} (hr : InRound (H := H) net U B0 w r) {L : List V}
    (hL : ∀ i, U i → ∀ A, values net i (w.did i) (w.got i) r A ↔ A ∈ L)
    (h : (∃ e v, U e ∧ w.did e (stop r (.output v))) ∨
      ∀ i, U i → ∃ v, w.did i (stop r (.input v))) :
    ∃ w' v, Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      InRound (H := H) net U B0 w' r ∧
      (∀ i, U i → ∀ A, values net i (w'.did i) (w'.got i) r A ↔ A ∈ L) ∧
      ∀ i, U i → w'.did i (stop r (.output v)) := by
  have hbin := stop_run hw r
  obtain ⟨u, v, c, h1, h2⟩ : ∃ u v, Cont net U (Bin.sRule net False) (w.pull (stop r)) u ∧
      Bin.Coin H u ∧ ∀ i, U i → u.did i (.output v) := by
    rcases h with ⟨e, v, he, h⟩ | h
    · obtain ⟨u, c, h1, h2⟩ := Bin.finish_all (inp := False) hC all hall hbin (hcoin.bits r)
        (hC.sub e he) (Binary.output_strong hbin h)
      exact ⟨u, v, c, h1, h2⟩
    · obtain ⟨u, c, h1, h2⟩ := Bin.not_stuck (inp := False) hC all hall hbin (hcoin.bits r) h
      by_cases hU : ∃ e, U e
      · obtain ⟨e, he⟩ := hU
        obtain ⟨v, hv⟩ := h2 e he
        have hu := c.reachable Bin.toRule (fun i hi => hC.closedU.honest i hi) hbin
        refine ⟨u, v, c, h1, fun i hi => ?_⟩
        obtain ⟨v', hv'⟩ := h2 i hi
        exact Binary.consistency hu (hC.linked i e (hC.sub i hi) (hC.sub e he)) hv' hv ▸ hv'
      · exact ⟨u, true, c, h1, fun i hi => (hU ⟨i, hi⟩).elim⟩
  obtain ⟨w', c', rfl, h3, h4⟩ := lift (rank := rank) (Known := Known) r
    (fun i hi => .inl (hr.open_ i hi)) c
  refine ⟨w', v, c', hcoin.lifted h1 h3, ⟨fun i hi => ?_, fun i hi q hq => ?_,
    fun i hi A q hd => ?_, fun i hi A hA => ?_, fun i A hi hd => ?_⟩, fun i hi A => ?_, h2⟩
  · exact (hr.vals i hi).imp fun _ h => values_later c'.le h
  · exact c'.le.did _ _ (hr.zeros i hi q hq)
  · exact hr.open_ i hi A q (h3 i _ (by simp) hd)
  · exact c'.le.did _ _ (hr.valid_ i hi A hA)
  · exact hr.bound i A hi (h3 i _ (by simp) hd)
  · exact (values_lifted c'.le h3 h4 r A).trans (hL i hi A)

/-- After the answer 0 all of `U` reach the next round. -/
theorem goes_on [Inhabited K] (hinj : ∀ s A B, rank s A = rank s B → A = B)
    (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w) {B0 : List V} {r : Nat}
    (hr : InRound (H := H) net U B0 w r) {L : List V}
    (hL : ∀ i, U i → ∀ A, values net i (w.did i) (w.got i) r A ↔ A ∈ L)
    (hzero : ∀ i, U i → w.did i (stop r (.output false))) :
    ∃ w', Cont net U (vRule net rank Known) w w' ∧ Coins H w' ∧
      InRound (H := H) net U B0 w' (r + 1) := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  by_cases hU : ∃ e, U e
  case neg =>
    exact ⟨w, .refl, hcoin, fun i hi => (hU ⟨i, hi⟩).elim, fun i hi => (hU ⟨i, hi⟩).elim,
      fun i hi => (hU ⟨i, hi⟩).elim, fun i hi => (hU ⟨i, hi⟩).elim, hr.bound⟩
  obtain ⟨e, he⟩ := hU
  -- all send CONT with the same values
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (vRule net rank Known) all hall [cont L r] w
  have hw1 := c1.reachable toRule hliar hw
  have hcoin1 := hcoin.new n1 (by simp) (by simp)
  have hr1 := hr.new n1 c1.le (by simp) (by simp)
  have hL1 : ∀ i, U i → ∀ A, values net i (w1.did i) (w1.got i) r A ↔ A ∈ L := fun i hi A =>
    (values_new n1 c1.le (by simp) A).trans (hL i hi A)
  have send : ∀ i, U i → GoodCont net i (w1.did i) (w1.got i) r → w1.did i (cont L r) :=
    fun i hi h => f1.acts i _ hi (by simp) ⟨⟨fun A => (hL1 i hi A).symm, .inr h⟩,
      .inl (hr1.open_ i hi), by simp, by rintro C q ⟨⟩; exact .inr h, by simp⟩
  -- a CONT goes back along a chain of trust
  have back : (∃ A B, A ≠ B ∧ A ∈ L ∧ B ∈ L) → ∀ i o, net.Chain U i o →
      w1.did o (cont L r) → w1.did i (cont L r) := by
    intro htwo i o hch hod
    induction hch with
    | here _ => exact hod
    | @link i j o hi ht hc ih =>
      exact send i hi ⟨j, L, f1.arrives i j _ hi (hC.works j hc.first) ht (by simp) (ih hod),
        htwo, fun D hD => (hL1 i hi D).mpr hD⟩
  have conts : ∀ i, U i → w1.did i (cont L r) := by
    intro i hi
    have hbin := stop_run hw1 r
    obtain ⟨o, hch, ho⟩ := Binary.validity_in hC.closedU hbin hi (x := false)
      (c1.le.did _ _ (hzero i hi))
    obtain ⟨v, _, hle, _, _, _, hwhy⟩ := hw1.justified (m := stop r (.input false)) ho
    have good := goodCont_later hle (hwhy rfl).1
    have hoU := hch.last
    have hod := send o hoU good
    obtain ⟨_, C, _, ⟨A, B, hne, hA, hB⟩, hCv⟩ := good
    exact back ⟨A, B, hne, (hL1 o hoU A).mp (hCv A hA), (hL1 o hoU B).mp (hCv B hB)⟩ i o hch hod
  -- the coin of the round, and the value with the lowest rank
  obtain ⟨s, hs⟩ : ∃ s, ∀ i, H i → ∀ A s', w1.did i (next A s' r) → s' = s := by
    by_cases h : ∃ i A s, H i ∧ w1.did i (next A s r)
    · obtain ⟨i, A, s, hi, h⟩ := h
      exact ⟨s, fun j hj B s' h' => hcoin1.ranks j i _ _ _ _ r hj hi h' h⟩
    · exact ⟨default, fun i hi A s h' => (h ⟨i, A, s, hi, h'⟩).elim⟩
  have hLne : L ≠ [] := by
    obtain ⟨A, hA⟩ := hr1.vals e he
    intro h
    have := (hL1 e he A).mp hA
    rw [h] at this; cases this
  obtain ⟨m, hm, hmin⟩ := min_rank (rank := rank) s L hLne
  obtain ⟨w2, c2, n2, f2⟩ := fill net U (vRule net rank Known) all hall [next m s r] w1
  have hw2 := c2.reachable toRule hliar hw1
  have hs2 : ∀ i, H i → ∀ A s', w2.did i (next A s' r) → s' = s := by
    intro i hi A s' h
    rcases n2.did i _ h with h | ⟨_, h⟩
    · exact hs i hi A s' h
    · simp at h; exact h.2
  have hcoin2 : Coins H w2 := by
    refine ⟨fun q i j _ _ _ _ _ _ p hi hj a b => ?_, fun i j A x B y q hi hj a b => ?_⟩
    · exact hcoin1.bits q i j _ _ _ _ _ _ p hi hj (n2.old a (by simp)) (n2.old b (by simp))
    · by_cases hq : q = r
      · subst hq
        rw [hs2 i hi _ _ a, hs2 j hj _ _ b]
      · exact hcoin1.ranks i j _ _ _ _ q hi hj (n2.old a (by simp [hq])) (n2.old b (by simp [hq]))
  have hr2 := hr1.new n2 c2.le (by simp) (by simp)
  have hL2 : ∀ i, U i → ∀ A, values net i (w2.did i) (w2.got i) r A ↔ A ∈ L := fun i hi A =>
    (values_new n2 c2.le (by simp) A).trans (hL1 i hi A)
  have chosen : ∀ i, U i → ∃ A, w2.did i (next A s r) := by
    intro i hi
    by_cases h : ∃ A s', w2.did i (next A s' r)
    · obtain ⟨A, s', h⟩ := h
      exact ⟨A, hs2 i (hC.sub i hi) A s' h ▸ h⟩
    · refine ⟨m, f2.acts i _ hi (by simp) ⟨⟨fun B t hB => h ⟨B, t, hB⟩,
        (c1.trans c2).le.did _ _ (hzero i hi), ⟨L, fun B hB => (hL2 i hi B).mpr hB, ?_⟩,
        (hL2 i hi m).mpr hm, fun B hB => hmin B ((hL2 i hi B).mp hB)⟩,
        .inl (hr2.open_ i hi), by simp, by simp, by simp⟩⟩
      exact (gather hC hi (w := w1) fun a ha ht => ⟨_, ⟨L, fun _ => Iff.rfl, rfl⟩,
        f1.arrives i a _ hi (hC.works a ha) ht (by simp) (conts a ha)⟩).mono
          (fun j x h => c2.le.got _ _ _ h) fun _ h => h
  obtain ⟨w3, c3, n3, f3⟩ := fill net U (vRule net rank Known) all hall [init m (r + 1)] w2
  have hr3 := hr2.new n3 c3.le (by simp) (by simp)
  have inits : ∀ i, U i → w3.did i (init m (r + 1)) := by
    intro i hi
    obtain ⟨A, hA⟩ := chosen i hi
    refine f3.acts i _ hi (by simp) ⟨?_, .inl (hr3.open_ i hi), by simp, by simp, by simp⟩
    by_cases hAm : A = m
    · exact .inl ⟨s, c3.le.did _ _ (hAm ▸ hA)⟩
    · obtain ⟨v, hle, hv, _⟩ := next_two hC hw2 (hC.sub i hi) hA
      have hAL := (hL2 i hi A).mp (values_later hle hv)
      have hne : rank s m ≠ rank s A := fun h => hAm (hinj s m A h).symm
      exact .inr (.inr ⟨values_later c3.le ((hL2 i hi m).mpr hm), A, s, c3.le.did _ _ hA,
        Nat.lt_of_le_of_ne (hmin A hAL) hne⟩)
  refine ⟨w3, (c1.trans c2).trans c3, hcoin2.new n3 (by simp) (by simp), fun i hi => ⟨m, ?_⟩,
    fun i hi q hq => ?_, hr3.open_, hr3.valid_, hr3.bound⟩
  · exact gather hC hi fun a ha ht =>
      ⟨_, rfl, f3.arrives i a _ hi (hC.works a ha) ht (by simp) (inits a ha)⟩
  · rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hq) with hq | rfl
    · exact hr3.zeros i hi q hq
    · exact ((c1.trans c2).trans c3).le.did _ _ (hzero i hi)

/-- From any round all of `U` get a result: every round has fewer values, and none is left
after as many rounds as there were values. -/
theorem rounds_end [Inhabited K] (hinj : ∀ s A B, rank s A = rank s B → A = B) {B0 : List V} :
    ∀ d {w : World N (Msg V K)} {r : Nat}, B0.length ≤ r + d →
      Reachable net (Value.rule net rank) w → Coins H w → InRound (H := H) net U B0 w r →
      ∃ w', Cont net U (vRule net rank Known) w w' ∧ ∀ i, U i → ∃ A r, w'.did i (result A r) := by
  intro d
  induction d with
  | zero =>
    intro w r hd hw hcoin hr
    refine ⟨w, .refl, fun i hi => ?_⟩
    obtain ⟨B, hlen, _, hB⟩ := fewer hC hinj hw hcoin hr.bound r
    obtain ⟨A, hA⟩ := hr.vals i hi
    have := List.length_pos_of_mem (hB i A (hC.sub i hi) hA)
    omega
  | succ d ih =>
    intro w r hd hw hcoin hr
    have hliar := fun i (hi : U i) => hC.closedU.honest i hi
    obtain ⟨w1, L, c1, hc1, hr1, hsub, hL1⟩ :=
      same_values (Known := Known) hC all hall hinj hw hcoin hr
    have hw1 := c1.reachable toRule hliar hw
    obtain ⟨w2, c2, hc2, hr2, hL2, hv⟩ := votes (Known := Known) hC all hall hw1 hc1 hr1 hL1
    have hw2 := c2.reachable toRule hliar hw1
    obtain ⟨w3, v, c3, hc3, hr3, hL3, hout⟩ :=
      answered (Known := Known) hC all hall hw2 hc2 hr2 hL2 hv
    have hw3 := c3.reachable toRule hliar hw2
    have c13 := (c1.trans c2).trans c3
    cases v with
    | false =>
      obtain ⟨w4, c4, hc4, hr4⟩ := goes_on (Known := Known) hC all hall hinj hw3 hc3 hr3 hL3 hout
      obtain ⟨w5, c5, h⟩ := ih (by omega) (c4.reachable toRule hliar hw3) hc4 hr4
      exact ⟨w5, (c13.trans c4).trans c5, h⟩
    | true =>
      by_cases hU : ∃ e, U e
      case neg => exact ⟨w, .refl, fun i hi => (hU ⟨i, hi⟩).elim⟩
      obtain ⟨e, he⟩ := hU
      obtain ⟨o, hch, ho⟩ := Binary.validity_in hC.closedU (stop_run hw3 r) he (x := true)
        (hout e he)
      obtain ⟨x, hx, hle, _, _, hwhy, _⟩ := hw3.justified (m := stop r (.input true)) ho
      obtain ⟨A, hA⟩ := hwhy rfl
      have hA3 : Strong (net.view o) (w3.got o) (· = finish A r) := hA.later hle
      have hA0 : A ∈ B0 := by
        obtain ⟨b, _, hb, rfl, hd⟩ := sender hC hw3 (hC.sub o hch.last) hA3
        obtain ⟨p, y, hp, hley, _, _, h2⟩ := finish_from hC hw3 hb hd
        obtain ⟨B, _, hBsub, hB⟩ := fewer hC hinj hw3 hc3 hr3.bound r
        exact hBsub A (hB p A hp (values_later hley ((h2 A).mpr rfl)))
      obtain ⟨w4, c4, h⟩ := finish_all (Known := Known) hC all hall hw3 (hC.sub o hch.last) hA3 hout
        hr3.zeros (fun i hi => hr3.valid_ i hi A hA0)
      exact ⟨w4, c13.trans c4, fun i hi => ⟨A, r, h i hi⟩⟩

open Classical in
/-- **COB-10 is not stuck.** From every reachable state in which some healthy validator has a
valid value, the protocol can go on so that all of `U` get a result. -/
theorem not_stuck [Inhabited K] (hinj : ∀ s A B, rank s A = rank s B → A = B)
    (hw : Reachable net (Value.rule net rank) w) (hcoin : Coins H w)
    (hsome : ∃ i A, H i ∧ w.did i (valid A)) :
    ∃ w', Cont net U (vRule net rank fun A => ∃ i, H i ∧ w.did i (valid A)) w w' ∧
      ∀ i, U i → ∃ A r, w'.did i (result A r) := by
  by_cases hres : ∃ e A r, H e ∧ w.did e (result A r)
  · obtain ⟨e, A, r, he, h⟩ := hres
    exact one_result hC all hall hw hcoin he h ⟨e, he, (result_facts hw h).1⟩
  -- the finite list of all valid values so far
  obtain ⟨M, hM⟩ := did_finite hw
  obtain ⟨B0, hB0⟩ : ∃ B0 : List V, ∀ A, A ∈ B0 ↔ ∃ i, H i ∧ w.did i (valid A) := by
    refine ⟨(M.filterMap fun m => match m with | valid A => some A | _ => none).filter
      fun A => decide (∃ i, H i ∧ w.did i (valid A)), fun A => ?_⟩
    rw [List.mem_filter]
    refine ⟨fun h => by simpa using h.2, fun h => ⟨?_, by simpa using h⟩⟩
    obtain ⟨i, _, hd⟩ := h
    exact List.mem_filterMap.mpr ⟨_, hM i _ hd, rfl⟩
  obtain ⟨w1, c1, n1, f1⟩ := fill net U
    (vRule net rank fun A => ∃ i, H i ∧ w.did i (valid A)) all hall (B0.map valid) w
  have hopen : ∀ i, U i → ∀ A q, ¬ w1.did i (result A q) := fun i hi A q h =>
    hres ⟨i, A, q, hC.sub i hi, n1.old h (by simp)⟩
  have hvalid : ∀ i, U i → ∀ A ∈ B0, w1.did i (valid A) := fun i hi A hA =>
    f1.acts i _ hi (List.mem_map.mpr ⟨A, hA, rfl⟩) ⟨trivial, .inl (hopen i hi),
      by rintro B ⟨⟩; exact (hB0 A).mp hA, by simp, by simp⟩
  obtain ⟨w2, c2, h⟩ := rounds_end (Known := fun A => ∃ i, H i ∧ w.did i (valid A)) hC all hall
    hinj B0.length (B0 := B0) (r := 0) (Nat.le_add_left _ _)
    (c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw)
    (hcoin.new n1 (by simp) (by simp))
    ⟨fun i hi => by
      obtain ⟨j, A, hj, hA⟩ := hsome
      exact ⟨A, hvalid i hi A ((hB0 A).mpr ⟨j, hj, hA⟩)⟩, fun _ _ _ hq => by omega, hopen, hvalid,
      fun i A hi hd => by
        rcases n1.did i _ hd with h | ⟨_, h⟩
        · exact (hB0 A).mpr ⟨i, hi, h⟩
        · obtain ⟨B, hB, e⟩ := List.mem_map.mp h
          cases e; exact hB⟩
  exact ⟨w2, c1.trans c2, h⟩

end NotStuck.Val
