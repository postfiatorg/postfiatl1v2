import NotStuck.Continue

/-!
# COB-8 is never stuck

From every state that the protocol can reach there is a continuation in which every validator
of `U` gets a result. The coin of a round must be the same for everybody (COB-9). Coins that
nobody has drawn yet may fall as they like, and here they fall well. So a bad coin costs time and
never the way out.
-/

namespace NotStuck.Bin

open CobaltV2 CobaltV2.Binary CobaltV2.Binary.Msg

variable {N : Type}

/-- The rule of COB-8 as the text has it: whoever has a result stops. It may only still send the
FINISH that it owes. `inp` says whether inputs may be given in the continuation. -/
def sRule (net : Net N) (inp : Prop) : Rule N Msg := fun i d g m =>
  Binary.rule net i d g m ∧ ((∀ v, ¬ d (output v)) ∨ ∃ v, m = finish v) ∧
    ∀ v, m = input v → inp

/-- COB-9: all healthy validators get the same coin in a round. -/
def Coin (H : N → Prop) (w : World N Msg) : Prop :=
  ∀ i j v s b v' s' b' r, H i → H j → w.did i (next v s b r) → w.did j (next v' s' b' r) → s = s'

variable {net : Net N} {H U : N → Prop} {w w' : World N Msg} {inp : Prop}

theorem toRule : ∀ i d g m, sRule net inp i d g m → Binary.rule net i d g m :=
  fun _ _ _ _ h => h.1

theorem conf_once (hw : Reachable net (Binary.rule net) w) {i : N} {C D : Bool → Bool} {r : Nat}
    (hx : w.did i (conf C r)) (hy : w.did i (conf D r)) : C = D := by
  have h := hw.once (kind := fun m => match m with | conf _ r => some r | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk; subst hk'
      exact hr.2.1 _ hd) hx hy rfl rfl
  injection h

theorem values_later {v w : World N Msg} (hle : v.Le w) {i : N} {r : Nat} {x : Bool}
    (h : values net i (v.got i) r x) : values net i (w.got i) r x := Strong.later h hle

/-- A CONF of an honest validator names a bit. -/
theorem conf_some (hw : Reachable net (Binary.rule net) w) {i : N} {C : Bool → Bool} {r : Nat}
    (h : w.did i (conf C r)) : ∃ v, C v = true := by
  obtain ⟨v, _, _, _, h1, _, h3⟩ := hw.justified h
  obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset i)
  obtain ⟨_, _, _, ⟨x, hx, _⟩, _⟩ :=
    (h3 S hS).exists (by have := (net.sound i S hS).alive; omega)
  exact ⟨x, (h1 x).mpr hx⟩

theorem conf_values (hw : Reachable net (Binary.rule net) w) {i : N} {C : Bool → Bool} {r : Nat}
    (h : w.did i (conf C r)) {v : Bool} (hv : C v = true) : values net i (w.got i) r v := by
  obtain ⟨u, _, hle, _, h1, _⟩ := hw.justified h
  exact values_later hle ((h1 v).mp hv)

/-- If a healthy validator ends a round with a single bit that equals the coin, every healthy
one goes on with this bit (lemmas 15 and 21, one round). -/
theorem next_same (hC : Core net H U) (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w)
    {i j : N} (hi : H i) (hj : H j) {u x s : Bool} {b : Bool} {r : Nat}
    (hu : w.did i (next u u false r)) (hx : w.did j (next x s b r)) : x = u := by
  have hs : u = s := hcoin i j _ _ _ _ _ _ r hi hj hu hx
  obtain ⟨v, hv, hle, _, _, _, h1, h2⟩ := hw.justified hu
  obtain ⟨v', hv', hle', _, _, _, h1', h2'⟩ := hw.justified hx
  cases b with
  | true => exact h2'.2.trans hs.symm
  | false =>
    apply Classical.byContradiction
    intro hne
    obtain ⟨h, m, m', _, ⟨C, hC1, rfl⟩, ⟨C', hC2, rfl⟩, hd, hd'⟩ :=
      (hC.linked i j hi hj).common hv hv' h1 h1'
    have he := conf_once hw (hle.did _ _ hd) (hle'.did _ _ hd')
    subst he
    obtain ⟨y, hy⟩ := conf_some hv hd
    have ha := hC1 y hy
    have hb := hC2 y hy
    have hxu : x = !u := by cases x <;> cases u <;> simp at hne ⊢
    subst hxu
    simp only [Bool.not_not] at h2'
    cases hyu : decide (y = u) with
    | true => exact h2'.2 (of_decide_eq_true hyu ▸ hb)
    | false =>
      have : y = !u := by
        have := of_decide_eq_false hyu
        cases y <;> cases u <;> simp at this ⊢
      exact h2.2 (this ▸ ha)

/-- Lemma 21: from then on everybody healthy keeps this bit. -/
theorem est_same (hC : Core net H U) (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w)
    {i : N} (hi : H i) {u : Bool} {r : Nat} (hu : w.did i (next u u false r)) :
    ∀ d {j : N}, H j → ∀ x, est (w.did j) x (r + d + 1) → x = u := by
  intro d
  induction d with
  | zero =>
    rintro j hj x ⟨s, b, h⟩
    exact next_same hC hw hcoin hi hj hu h
  | succ d ih =>
    rintro j hj x ⟨s, b, h⟩
    obtain ⟨o, hc, ho⟩ := confirmed_from_estimate hC.closedH hw hj (estimate_confirmed hw h)
    exact ih hc.last x ho

theorem decided_same (hC : Core net H U) (hw : Reachable net (Binary.rule net) w)
    (hcoin : Coin H w) {i j : N} (hi : H i) (hj : H j) {u x : Bool} {r r' : Nat}
    (hu : w.did i (next u u false r)) (hx : w.did j (next x x false r')) : x = u := by
  rcases Nat.lt_trichotomy r r' with h | rfl | h
  · obtain ⟨o, hc, ho⟩ := confirmed_from_estimate hC.closedH hw hj (estimate_confirmed hw hx)
    obtain ⟨d, rfl⟩ : ∃ d, r' = r + d + 1 := ⟨r' - r - 1, by omega⟩
    exact est_same hC hw hcoin hi hu d hc.last x ho
  · exact next_same hC hw hcoin hi hj hu hx
  · obtain ⟨o, hc, ho⟩ := confirmed_from_estimate hC.closedH hw hi (estimate_confirmed hw hu)
    obtain ⟨d, rfl⟩ : ∃ d, r = r' + d + 1 := ⟨r - r' - 1, by omega⟩
    exact (est_same hC hw hcoin hj hx d hc.last u ho).symm

theorem finish_from (hC : Core net H U) (hw : Reachable net (Binary.rule net) w) {i : N}
    (hi : H i) {x : Bool} (h : w.did i (finish x)) :
    ∃ o r, H o ∧ w.did o (next x x false r) := by
  obtain ⟨o, v, hc, _, hle, _, r, hb⟩ := hC.closedH.origin
    (Base := fun _ d _ => ∃ r, d (next x x false r)) (fun _ _ _ hr => hr.2) hw hi h
  exact ⟨o, r, hc.last, hle.did _ _ hb⟩

/-- All healthy validators send the same FINISH. -/
theorem finish_same (hC : Core net H U) (hw : Reachable net (Binary.rule net) w)
    (hcoin : Coin H w) {i j : N} (hi : H i) (hj : H j) {x y : Bool}
    (hx : w.did i (finish x)) (hy : w.did j (finish y)) : x = y := by
  obtain ⟨o, r, ho, h⟩ := finish_from hC hw hi hx
  obtain ⟨o', r', ho', h'⟩ := finish_from hC hw hj hy
  exact decided_same hC hw hcoin ho' ho h' h

theorem Coin.new {F : List Msg} (h : Coin H w) (hn : New U F w w')
    (hF : ∀ v s b r, next v s b r ∉ F) : Coin H w' :=
  fun i j _ _ _ _ _ _ r hi hj a b =>
    h i j _ _ _ _ _ _ r hi hj (hn.old a (hF _ _ _ _)) (hn.old b (hF _ _ _ _))

variable (hC : Core net H U) (all : List N) (hall : ∀ i, i ∈ all)
include hC all hall

/-- One result is enough: if a healthy validator has strong support for FINISH(v), then all of
`U` can get the result `v`. -/
theorem finish_all (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w) {e : N}
    (he : H e) {v : Bool} (hs : Strong (net.view e) (w.got e) (· = finish v)) :
    ∃ w', Cont net U (sRule net inp) w w' ∧ Coin H w' ∧ ∀ i, U i → w'.did i (output v) := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (sRule net inp) all hall [finish v] w
  have hw1 := c1.reachable toRule hliar hw
  have hcoin1 := hcoin.new n1 (by simp)
  obtain ⟨b, _, hb, rfl, hdb⟩ := sender hC hw1 he (hs.later c1.le)
  have sent : ∀ i, U i → w1.did i (finish v) := by
    intro i hi
    have hweak := amplify hC hw1 (m := finish v)
      (fun a b ha hb ht hd => f1.arrives a b _ ha hb ht (by simp) hd) he hi (hs.later c1.le)
    by_cases h : ∃ u, w1.did i (finish u)
    · obtain ⟨u, hu⟩ := h
      exact finish_same hC hw1 hcoin1 (hC.sub i hi) hb hu hdb ▸ hu
    · exact f1.acts i _ hi (by simp)
        ⟨⟨fun u hu => h ⟨u, hu⟩, .inr hweak⟩, .inr ⟨v, rfl⟩, fun _ h => by cases h⟩
  obtain ⟨w2, c2, n2, f2⟩ := fill net U (sRule net inp) all hall [output v] w1
  have hw2 := c2.reachable toRule hliar hw1
  refine ⟨w2, c1.trans c2, hcoin1.new n2 (by simp), fun i hi => ?_⟩
  have hstrong : Strong (net.view i) (w2.got i) (· = finish v) :=
    Strong.later (gather hC hi fun a ha ht =>
      ⟨_, rfl, f1.arrives i a _ hi (hC.works a ha) ht (by simp) (sent a ha)⟩) c2.le
  by_cases h : ∃ u, w2.did i (output u)
  · obtain ⟨u, hu⟩ := h
    obtain ⟨_, m, m', _, rfl, rfl, hm, hm'⟩ :=
      (hC.linked i i (hC.sub i hi) (hC.sub i hi)).common hw2 hw2 (output_strong hw2 hu) hstrong
    exact finish_once hw2 hm hm' ▸ hu
  · exact f2.acts i _ hi (by simp)
      ⟨hstrong, .inl fun u hu => h ⟨u, hu⟩, fun _ h => by cases h⟩

/-- Everybody of `U` has begun round `r`, and nobody of `U` has a result. -/
structure InRound (U : N → Prop) (w : World N Msg) (r : Nat) : Prop where
  est : ∀ i, U i → ∃ v, est (w.did i) v r
  open_ : ∀ i, U i → ∀ v, ¬ w.did i (output v)

/-- The end of a round before the coin: all of `U` have confirmed the same bits. -/
structure Ready (net : Net N) (U : N → Prop) (w : World N Msg) (r : Nat) (val : Bool → Prop) :
    Prop where
  vals : ∀ i, U i → ∀ v, values net i (w.got i) r v ↔ val v
  some_ : ∀ i, U i → ∃ v, val v
  conf_ : ∀ i, U i → ∃ C, w.did i (conf C r)
  confs : ∀ i, U i → Strong (net.view i) (w.got i) fun m =>
    ∃ C, (∀ u, C u = true → values net i (w.got i) r u) ∧ m = conf C r

omit hC all hall in
theorem fun_mem (C : Bool → Bool) : C ∈ [fun _ => true, fun _ => false, id, not] := by
  have h : ∀ D : Bool → Bool, C true = D true → C false = D false → C = D := fun D h1 h2 => by
    funext b; cases b <;> assumption
  cases h1 : C true <;> cases h2 : C false
  · rw [h (fun _ => false) h1 h2]; simp
  · rw [h not h1 h2]; simp
  · rw [h id h1 h2]; simp
  · rw [h (fun _ => true) h1 h2]; simp

/-- The messages of round `r` before the coin. -/
def msgs (r : Nat) : List Msg :=
  [init true r, init false r, aux true r, aux false r] ++
    [fun _ => true, fun _ => false, id, not].map fun C => conf C r

/-- Lemmas 13, 14, 16 and 18: a round always comes as far as the coin. -/
theorem to_coin (hw : Reachable net (Binary.rule net) w) {r : Nat} (hr : InRound U w r) :
    ∃ w' val, Cont net U (sRule net inp) w w' ∧ New U (msgs r) w w' ∧ InRound U w' r ∧
      Ready net U w' r val := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (sRule net inp) all hall (msgs r) w
  have hw1 := c1.reachable toRule hliar hw
  have mi : ∀ v, init v r ∈ msgs r := fun v => by cases v <;> simp [msgs]
  have ma : ∀ v, aux v r ∈ msgs r := fun v => by cases v <;> simp [msgs]
  have mc : ∀ C, conf C r ∈ msgs r := fun C =>
    List.mem_append.mpr (.inr (List.mem_map.mpr ⟨C, fun_mem C, rfl⟩))
  have mo : ∀ v, output v ∉ msgs r := fun v => by simp [msgs]
  have hopen : ∀ i, U i → ∀ v, ¬ w1.did i (output v) := fun i hi v h =>
    hr.open_ i hi v (n1.old h (mo v))
  have hest : ∀ i, U i → ∃ v, est (w1.did i) v r := fun i hi =>
    (hr.est i hi).imp fun _ h => est_later c1.le h
  have act : ∀ i m, U i → m ∈ msgs r → (∀ v, m ≠ input v) →
      Binary.rule net i (w1.did i) (w1.got i) m → w1.did i m := fun i m hi hm hn h =>
    f1.acts i m hi hm ⟨h, .inl (hopen i hi), fun v e => (hn v e).elim⟩
  have arr : ∀ m, m ∈ msgs r → ∀ i j, U i → net.works j → net.Trusts i j → w1.did j m →
      w1.got i j m := fun m hm i j hi hj ht hd => f1.arrives i j m hi hj ht hm hd
  -- the estimates have been sent
  have sent : ∀ i, U i → ∃ v, w1.did i (init v r) := fun i hi => by
    obtain ⟨v, hv⟩ := hest i hi
    exact ⟨v, act i _ hi (mi v) (by simp) (.inl hv)⟩
  -- lemma 13: what one has confirmed, all have
  have spread : ∀ v, (∀ i, U i → w1.did i (init v r)) → ∀ i, U i →
      values net i (w1.got i) r v := fun v h i hi =>
    gather hC hi fun a ha ht => ⟨_, rfl, arr _ (mi v) i a hi (hC.works a ha) ht (h a ha)⟩
  have same : ∀ v i, U i → values net i (w1.got i) r v → ∀ j, U j →
      values net j (w1.got j) r v := fun v i hi h =>
    spread v fun j hj => act j _ hj (mi v) (by simp)
      (.inr (amplify hC hw1 (arr _ (mi v)) (hC.sub i hi) hj h))
  -- lemma 14: somebody's bit is confirmed
  have one : ∃ v, ∀ i, U i → w1.did i (init v r) := by
    apply Classical.byContradiction
    intro hno
    have hno : ∀ v, ∃ i, U i ∧ ¬ w1.did i (init v r) := by
      intro v
      apply Classical.byContradiction
      intro h
      exact hno ⟨v, fun i hi => Classical.byContradiction fun hd => h ⟨i, hi, hd⟩⟩
    obtain ⟨a, ha, hna⟩ := hno true
    obtain ⟨b, hb, hnb⟩ := hno false
    have nwa : ¬ Weak (net.view a) (w1.got a) (· = init true r) := fun h =>
      hna (act a _ ha (mi true) (by simp) (.inr h))
    have nwb : ¬ Weak (net.view b) (w1.got b) (· = init false r) := fun h =>
      hnb (act b _ hb (mi false) (by simp) (.inr h))
    obtain ⟨S, hSa, hSb, _⟩ := hC.linked a b (hC.sub a ha) (hC.sub b hb)
    have hfew : AtMost S.t S.members fun x => U x ∧ w1.did x (init true r) :=
      atMost_of_not_atLeast fun h => nwa ⟨S, hSa, h.mono fun x hx ⟨hu, hd⟩ =>
        ⟨_, rfl, arr _ (mi true) a x ha (hC.works x hu) ⟨S, hSa, hx⟩ hd⟩⟩
    have hrest := (hC.enough a ha S hSa).split hfew
    refine nwb ⟨S, hSb, (hrest.weaken (by have := (net.sound a S hSa).alive; omega)).mono ?_⟩
    rintro x hx ⟨hu, hn⟩
    obtain ⟨v, hv⟩ := sent x hu
    cases v with
    | true => exact (hn ⟨hu, hv⟩).elim
    | false => exact ⟨_, rfl, arr _ (mi false) b x hb (hC.works x hu) ⟨S, hSb, hx⟩ hv⟩
  obtain ⟨v0, hv0⟩ := one
  let val : Bool → Prop := fun v => ∃ i, U i ∧ values net i (w1.got i) r v
  have hval : ∀ i, U i → ∀ v, values net i (w1.got i) r v ↔ val v := fun i hi v =>
    ⟨fun h => ⟨i, hi, h⟩, fun ⟨j, hj, h⟩ => same v j hj h i hi⟩
  have hsome : ∀ i, U i → ∃ v, val v := fun i hi => ⟨v0, i, hi, spread v0 hv0 i hi⟩
  -- lemma 16
  have auxs : ∀ i, U i → ∃ v, val v ∧ w1.did i (aux v r) := by
    intro i hi
    by_cases h : ∃ u, w1.did i (aux u r)
    · obtain ⟨u, hu⟩ := h
      obtain ⟨x, _, hle, _, hx, _⟩ := hw1.justified hu
      exact ⟨u, (hval i hi u).mp (values_later hle hx), hu⟩
    · obtain ⟨v, hv⟩ := hsome i hi
      exact ⟨v, hv, act i _ hi (ma v) (by simp) ⟨(hval i hi v).mpr hv, fun u hu => h ⟨u, hu⟩⟩⟩
  have confd : ∀ i, U i → ∃ C, w1.did i (conf C r) := by
    intro i hi
    by_cases h : ∃ D, w1.did i (conf D r)
    · exact h
    · classical
      refine ⟨fun v => decide (val v), act i _ hi (mc _) (by simp)
        ⟨fun v => ?_, fun D hD => h ⟨D, hD⟩, gather hC hi fun a ha ht => ?_⟩⟩
      · rw [hval i hi v]; simp
      · obtain ⟨v, hv, hd⟩ := auxs a ha
        exact ⟨_, ⟨v, (hval i hi v).mpr hv, rfl⟩, arr _ (ma v) i a hi (hC.works a ha) ht hd⟩
  refine ⟨w1, val, c1, n1, ⟨hest, hopen⟩, hval, hsome, confd, fun i hi =>
    gather hC hi fun a ha ht => ?_⟩
  obtain ⟨C, hd⟩ := confd a ha
  exact ⟨_, ⟨C, fun u hu => (hval i hi u).mpr ((hval a ha u).mp (conf_values hw1 hd hu)), rfl⟩,
    arr _ (mc C) i a hi (hC.works a ha) ht hd⟩

/-- The coin `s` falls, unless it has fallen already, and everybody of `U` who has not done so
takes it and goes on with `v`. -/
theorem take_coin (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w) {r : Nat}
    (hr : InRound U w r) {val : Bool → Prop} (hd : Ready net U w r val) (v s b : Bool)
    (hs : ∀ i, H i → ∀ v s' b, w.did i (next v s' b r) → s' = s)
    (hb : if b = true then (∀ u, val u) ∧ v = s else val v ∧ ¬ val (!v)) :
    ∃ w', Cont net U (sRule net inp) w w' ∧ Reachable net (Binary.rule net) w' ∧ Coin H w' ∧
      InRound U w' (r + 1) ∧ New U [next v s b r] w w' ∧
      ∀ i, U i → (∃ v' s' b', w.did i (next v' s' b' r)) ∨ w'.did i (next v s b r) := by
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (sRule net inp) all hall [next v s b r] w
  have hw1 := c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw
  have coinOf : ∀ i, H i → ∀ v s' b, w1.did i (next v s' b r) → s' = s := by
    intro i hi v s' b h
    rcases n1.did i _ h with h | ⟨_, h⟩
    · exact hs i hi v s' b h
    · simp at h; exact h.2.1
  have hcoin1 : Coin H w1 := by
    intro i j v x b v' x' b' q hi hj h h'
    by_cases hq : q = r
    · subst hq
      rw [coinOf i hi _ _ _ h, coinOf j hj _ _ _ h']
    · have old : ∀ k v x b, w1.did k (next v x b q) → w.did k (next v x b q) :=
        fun k v x b h => n1.old h (by simp [hq])
      exact hcoin i j _ _ _ _ _ _ q hi hj (old _ _ _ _ h) (old _ _ _ _ h')
  have hopen : ∀ i, U i → ∀ v, ¬ w1.did i (output v) := fun i hi v h =>
    hr.open_ i hi v (n1.old h (by simp))
  have vals : ∀ i, U i → ∀ v, values net i (w1.got i) r v ↔ val v := by
    intro i hi v
    rw [← hd.vals i hi v]
    refine ⟨fun h S hS => (h S hS).mono ?_, fun h => values_later c1.le h⟩
    rintro j _ ⟨m, rfl, hg⟩
    exact ⟨_, rfl, (n1.got i j _ hg).resolve_right (by simp)⟩
  have goes : ∀ i, U i →
      (∃ v' s' b', w.did i (next v' s' b' r)) ∨ w1.did i (next v s b r) := by
    intro i hi
    by_cases hno : ∃ u t c, w1.did i (next u t c r)
    · obtain ⟨u, t, c, h⟩ := hno
      rcases n1.did i _ h with h | ⟨_, h'⟩
      · exact .inl ⟨u, t, c, h⟩
      · exact .inr ((List.mem_singleton.mp h') ▸ h)
    right
    refine f1.acts i _ hi (by simp) ⟨⟨?_, fun u t c h => hno ⟨u, t, c, h⟩, ?_, ?_⟩,
      .inl (hopen i hi), fun _ h => by cases h⟩
    · obtain ⟨C, hC⟩ := hd.conf_ i hi
      exact ⟨C, c1.le.did _ _ hC⟩
    · refine (hd.confs i hi).mono (fun j m h => c1.le.got _ _ _ h) ?_
      rintro m ⟨C, hC, rfl⟩
      exact ⟨C, fun u hu => values_later c1.le (hC u hu), rfl⟩
    · cases b with
      | true => simpa [vals i hi] using hb
      | false => simpa [vals i hi] using hb
  refine ⟨w1, c1, hw1, hcoin1, ⟨fun i hi => ?_, hopen⟩, n1, goes⟩
  rcases goes i hi with ⟨v', s', b', h⟩ | h
  · exact ⟨v', s', b', c1.le.did _ _ h⟩
  · exact ⟨v, s, b, h⟩

/-- If in a round without a coin so far only one bit is confirmed, and the coin falls on it,
all of `U` get a result. -/
theorem single_ends (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w) {r : Nat}
    (hr : InRound U w r) {val : Bool → Prop} (hd : Ready net U w r val)
    (hfresh : ∀ i v s b, ¬ w.did i (next v s b r)) {v : Bool} (hv : val v) (hn : ¬ val (!v)) :
    ∃ w', Cont net U (sRule net inp) w w' ∧ Coin H w' ∧ ∀ i, U i → ∃ v, w'.did i (output v) := by
  rcases (Classical.em (∃ e, U e)).symm with hU | hU
  · exact ⟨w, .refl, hcoin, fun i hi => (hU ⟨i, hi⟩).elim⟩
  obtain ⟨e, he⟩ := hU
  obtain ⟨w1, c1, hw1, hcoin1, hr1, _, hall1⟩ := take_coin (inp := inp) hC all hall hw hcoin hr hd
    v v false (fun i _ v s b h => (hfresh i v s b h).elim) (by simpa using ⟨hv, hn⟩)
  have h1 : ∀ i, U i → w1.did i (next v v false r) := fun i hi =>
    (hall1 i hi).resolve_left fun ⟨_, _, _, h⟩ => hfresh _ _ _ _ h
  obtain ⟨w2, c2, n2, f2⟩ := fill net U (sRule net inp) all hall [finish v] w1
  have hw2 := c2.reachable toRule (fun i hi => hC.closedU.honest i hi) hw1
  have hcoin2 := hcoin1.new n2 (by simp)
  have h2 : ∀ i, U i → w2.did i (finish v) := by
    intro i hi
    by_cases h : ∃ u, w2.did i (finish u)
    · obtain ⟨u, hu⟩ := h
      obtain ⟨o, q, ho, hoq⟩ := finish_from hC hw2 (hC.sub i hi) hu
      exact decided_same hC hw2 hcoin2 (hC.sub i hi) ho (c2.le.did _ _ (h1 i hi)) hoq ▸ hu
    · exact f2.acts i _ hi (by simp) ⟨⟨fun u hu => h ⟨u, hu⟩,
        .inl ⟨r, c2.le.did _ _ (h1 i hi)⟩⟩, .inr ⟨v, rfl⟩, fun _ h => by cases h⟩
  obtain ⟨w3, c3, hcoin3, h3⟩ := finish_all (inp := inp) hC all hall hw2 hcoin2 (hC.sub e he)
    (v := v) (gather hC he fun a ha ht =>
      ⟨_, rfl, f2.arrives e a _ he (hC.works a ha) ht (by simp) (h2 a ha)⟩)
  exact ⟨w3, (c1.trans c2).trans c3, hcoin3, fun i hi => ⟨v, h3 i hi⟩⟩

omit hC all hall in
theorem msgs_next {r q : Nat} {v s b : Bool} : next v s b q ∉ msgs r := by simp [msgs]

/-- From a round that nobody has ended yet, all of `U` get a result. -/
theorem fresh_ends (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w) {r : Nat}
    (hr : InRound U w r) (hfresh : ∀ i v s b q, w.did i (next v s b q) → q < r) :
    ∃ w', Cont net U (sRule net inp) w w' ∧ Coin H w' ∧ ∀ i, U i → ∃ v, w'.did i (output v) := by
  have hliar := fun i (hi : U i) => hC.closedU.honest i hi
  rcases (Classical.em (∃ e, U e)).symm with hU | hU
  · exact ⟨w, .refl, hcoin, fun i hi => (hU ⟨i, hi⟩).elim⟩
  obtain ⟨e, he⟩ := hU
  obtain ⟨w1, val, c1, n1, hr1, hd1⟩ := to_coin (inp := inp) hC all hall hw hr
  have hw1 := c1.reachable toRule hliar hw
  have hcoin1 := hcoin.new n1 fun _ _ _ _ => msgs_next
  have hfresh1 : ∀ i v s b q, w1.did i (next v s b q) → q < r := fun i v s b q h =>
    hfresh i v s b q (n1.old h msgs_next)
  have hno : ∀ i v s b, ¬ w1.did i (next v s b r) := fun i v s b h =>
    Nat.lt_irrefl _ (hfresh1 i v s b r h)
  obtain ⟨v, hv⟩ := hd1.some_ e he
  rcases (Classical.em (val (!v))).symm with hboth | hboth
  · obtain ⟨w2, c2, h⟩ := single_ends (inp := inp) hC all hall hw1 hcoin1 hr1 hd1 hno hv hboth
    exact ⟨w2, c1.trans c2, h⟩
  -- both bits are confirmed: the coin gives all the same estimate, and the next round decides
  have hvals : ∀ u, val u := fun u => by cases u <;> cases v <;> simp_all
  obtain ⟨w2, c2, hw2, hcoin2, hr2, n2, _⟩ := take_coin (inp := inp) hC all hall hw1 hcoin1 hr1 hd1
    true true true (fun i _ v s b h => (hno i v s b h).elim) (by simpa using hvals)
  obtain ⟨w3, val3, c3, n3, hr3, hd3⟩ := to_coin (inp := inp) hC all hall hw2 hr2
  have hw3 := c3.reachable toRule hliar hw2
  have back : ∀ i v s b q, w3.did i (next v s b q) → q < r ∨ (v = true ∧ q = r) := by
    intro i v s b q h
    rcases n2.did i _ (n3.old h msgs_next) with h | ⟨_, h⟩
    · exact .inl (hfresh1 i v s b q h)
    · simp at h; exact .inr ⟨h.1, h.2.2.2⟩
  have only : ∀ u, val3 u → u = true := by
    intro u hu
    obtain ⟨o, _, s, b, ho⟩ := confirmed_from_estimate hC.closedH hw3 (hC.sub e he)
      ((hd3.vals e he u).mpr hu)
    exact ((back o u s b r ho).resolve_left (Nat.lt_irrefl _)).1
  obtain ⟨u, hu⟩ := hd3.some_ e he
  have := only u hu
  subst this
  obtain ⟨w4, c4, h⟩ := single_ends (inp := inp) hC all hall hw3
    (hcoin2.new n3 fun _ _ _ _ => msgs_next) hr3 hd3
    (fun i v s b h => by have := back i v s b _ h; omega) hu (fun h => by cases only _ h)
  exact ⟨w4, ((c1.trans c2).trans c3).trans c4, h⟩

/-- Everybody of `U` can go on to any later round. -/
theorem rounds_go_on (R : Nat) : ∀ d {w : World N Msg} {r : Nat}, r + d = R →
    Reachable net (Binary.rule net) w → Coin H w → InRound U w r →
    (∀ i v s b q, w.did i (next v s b q) → q < R) →
    ∃ w', Cont net U (sRule net inp) w w' ∧ Coin H w' ∧ InRound U w' R ∧
      ∀ i v s b q, w'.did i (next v s b q) → q < R := by
  intro d
  induction d with
  | zero => rintro w r rfl hw hcoin hr hf; exact ⟨w, .refl, hcoin, hr, hf⟩
  | succ d ih =>
    intro w r hR hw hcoin hr hf
    rcases (Classical.em (∃ e, U e)).symm with hU | hU
    · exact ⟨w, .refl, hcoin, ⟨fun i hi => (hU ⟨i, hi⟩).elim, fun i hi => (hU ⟨i, hi⟩).elim⟩, hf⟩
    obtain ⟨e, he⟩ := hU
    obtain ⟨w1, val, c1, n1, hr1, hd1⟩ := to_coin (inp := inp) hC all hall hw hr
    have hw1 := c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw
    have hcoin1 := hcoin.new n1 fun _ _ _ _ => msgs_next
    obtain ⟨s, hs⟩ : ∃ s, ∀ i, H i → ∀ v s' b, w1.did i (next v s' b r) → s' = s := by
      by_cases h : ∃ i v s b, H i ∧ w1.did i (next v s b r)
      · obtain ⟨i, v, s, b, hi, h⟩ := h
        exact ⟨s, fun j hj v' s' b' h' => hcoin1 j i _ _ _ _ _ _ r hj hi h' h⟩
      · exact ⟨true, fun i hi v s b h' => (h ⟨i, v, s, b, hi, h'⟩).elim⟩
    obtain ⟨v, b, hb⟩ : ∃ v b, if b = true then (∀ u, val u) ∧ v = s
        else val v ∧ ¬ val (!v) := by
      obtain ⟨v, hv⟩ := hd1.some_ e he
      by_cases h : val (!v)
      · have hall : ∀ u, val u := fun u => by cases u <;> cases v <;> simp_all
        exact ⟨s, true, by simpa using hall⟩
      · exact ⟨v, false, by simpa using ⟨hv, h⟩⟩
    obtain ⟨w2, c2, hw2, hcoin2, hr2, n2, _⟩ :=
      take_coin (inp := inp) hC all hall hw1 hcoin1 hr1 hd1 v s b hs hb
    obtain ⟨w3, c3, h⟩ := ih (by omega) hw2 hcoin2 hr2 (by
      intro i v s b q h
      rcases n2.did i _ h with h | ⟨_, h⟩
      · exact hf i v s b q (n1.old h msgs_next)
      · simp at h; omega)
    exact ⟨w3, (c1.trans c2).trans c3, h⟩

/-- **COB-8 is not stuck.** From every reachable state in which all of `U` have given their
input, the protocol can go on so that all of them get a result. -/
theorem not_stuck (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w)
    (hin : ∀ i, U i → ∃ v, w.did i (input v)) :
    ∃ w', Cont net U (sRule net inp) w w' ∧ Coin H w' ∧ ∀ i, U i → ∃ v, w'.did i (output v) := by
  by_cases hout : ∃ e v, H e ∧ w.did e (output v)
  · obtain ⟨e, v, he, h⟩ := hout
    obtain ⟨w', c, h1, h2⟩ := finish_all (inp := inp) hC all hall hw hcoin he (output_strong hw h)
    exact ⟨w', c, h1, fun i hi => ⟨v, h2 i hi⟩⟩
  obtain ⟨L, hL⟩ := did_finite hw
  -- a round that nobody has reached
  obtain ⟨R, hR⟩ : ∃ R, ∀ m ∈ L, ∀ v s b q, m = next v s b q → q < R := by
    clear hL
    induction L with
    | nil => exact ⟨0, fun _ h => by cases h⟩
    | cons m L ih =>
      obtain ⟨R, hR⟩ := ih
      cases m with
      | next v s b q =>
        refine ⟨max R (q + 1), fun m hm v' s' b' q' he => ?_⟩
        rcases List.mem_cons.mp hm with rfl | hm
        · injection he; omega
        · have := hR m hm _ _ _ _ he; omega
      | _ =>
        refine ⟨R, fun m hm v' s' b' q' he => ?_⟩
        rcases List.mem_cons.mp hm with rfl | hm
        · cases he
        · exact hR m hm _ _ _ _ he
  obtain ⟨w1, c1, hcoin1, hr1, hf1⟩ := rounds_go_on (inp := inp) hC all hall R R (Nat.zero_add R)
    hw hcoin ⟨hin, fun i hi v h => hout ⟨i, v, hC.sub i hi, h⟩⟩
    (fun i v s b q h => hR _ (hL i _ h) _ _ _ _ rfl)
  obtain ⟨w2, c2, h⟩ := fresh_ends (inp := inp) hC all hall
    (c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw) hcoin1 hr1 hf1
  exact ⟨w2, c1.trans c2, h⟩

/-- The same from every reachable state, if inputs may still be given: who has none yet puts one
in, unless there is a result already. -/
theorem not_stuck_any (hw : Reachable net (Binary.rule net) w) (hcoin : Coin H w) :
    ∃ w', Cont net U (sRule net True) w w' ∧ Coin H w' ∧ ∀ i, U i → ∃ v, w'.did i (output v) := by
  by_cases hout : ∃ e v, H e ∧ w.did e (output v)
  · obtain ⟨e, v, he, h⟩ := hout
    obtain ⟨w', c, h1, h2⟩ :=
      finish_all (inp := True) hC all hall hw hcoin he (output_strong hw h)
    exact ⟨w', c, h1, fun i hi => ⟨v, h2 i hi⟩⟩
  obtain ⟨w1, c1, n1, f1⟩ := fill net U (sRule net True) all hall [input true] w
  obtain ⟨w2, c2, h⟩ := not_stuck (inp := True) hC all hall
    (c1.reachable toRule (fun i hi => hC.closedU.honest i hi) hw) (hcoin.new n1 (by simp))
    (fun i hi => by
      by_cases h : ∃ v, w1.did i (input v)
      · exact h
      · exact ⟨true, f1.acts i _ hi (by simp) ⟨fun u hu => h ⟨u, hu⟩,
          .inl fun v hv => hout ⟨i, v, hC.sub i hi, n1.old hv (by simp)⟩, fun _ _ => trivial⟩⟩)
  exact ⟨w2, c1.trans c2, h⟩

end NotStuck.Bin
