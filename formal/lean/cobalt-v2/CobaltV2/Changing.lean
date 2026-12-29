import CobaltV2.Blocks

/-!
COB-4: a new view for a new slot. The paper studies fixed views only, so this is our own part.

Here every validator may have another view for every slot. Everything that belongs to slot `k`
is counted with the views for slot `k`. CHECKs are counted with the view for the lowest slot that
the validator has not ratified yet. Who lies and who works does not change.

What the validators have to keep up when they change their views is `Stays`:

- in every slot, a group `G` of validators that cannot be misled from outside the group, and of
  which any two share a sound subset, and
- from one slot to the next, subsets that overlap enough (`Meets`). `meets_of_overlap` gives the
  number: with `n` members, `q = n - t` and the same `n` and `t` before and after, up to
  `n - 3t - 1` of them may be replaced at a time, two of six with `t = 1`.

The first point has a practical side. If two validators have one subset each and change it in
different slots, they share none in between. Either both change in the same slot, or each keeps
the old subset beside the new one until the other has changed too.

Then all theorems on order, times, full knowledge and blocks hold over the changes.
-/

namespace CobaltV2.Changing

open Slots Slots.Msg

variable {N A K : Type}

/-- The views for every slot. -/
structure Views (N : Type) where
  at_ : Nat → Net N
  same_liars : ∀ k, (at_ 0).liar = (at_ k).liar

def rule (V : Views N) (p : Params N A K) : Rule N (Msg N A K) := fun i d g m =>
  match m with
  | yes _ => True
  | allow e x k _ _ => (∃ B, BookAt p d k B ∧ B.Free e x) ∧ Asked (V.at_ k) p i g e x k ∧
      ∀ y S' a, d (allow e y k S' a) → y = x
  | bc b m => Broadcast.rule (V.at_ b.slot) b.proposer i
        (fun x => d (bc b x)) (fun j x => g j (bc b x)) m ∧
      (m = .support () → (∀ l, l < b.slot → ∃ x, d (ratify l x)) ∧
        p.slotOf b.am = b.slot ∧ (b.slot = 0 → p.prev b.am = none) ∧
        (∀ l, b.slot = l + 1 → ∃ x, d (ratify l x) ∧ p.prev b.am = some x.1) ∧
        KeyOk (V.at_ b.slot) p i d g b.slot (p.change b.am) ∧
        (¬ p.isKey b.am → d (yes b.am)) ∧
        ∀ y, d (ratify b.slot y) → y.1 = b.am)
  | check P T => p.step ∣ T ∧ p.first ≤ T ∧ (∀ Q T', d (check Q T') → T' < T) ∧
      ∀ a k, (a, k) ∈ P ↔ Accepted d a k ∧ ∀ a' T', ¬ Valid (V.at_ k) i g a' k T'
  | accept a k T => Named (V.at_ k) i g a k T ∨
      Weak ((V.at_ k).view i) g (· = accept a k T)
  | val k m => Value.rule (V.at_ k) p.rank i (fun x => d (val k x)) (fun j x => g j (val k x)) m ∧
      ∀ x, m = .valid x → Valid (V.at_ k) i g x.1 k x.2
  | ratify k x => (∃ r, d (val k (.result x r))) ∧ (∀ y, ¬ d (ratify k y)) ∧
      ∀ l, l < k → ∃ y, d (ratify l y)

/-- With the same views for all slots this is the rule of `Slots.lean`. -/
theorem rule_fixed (net : Net N) (p : Params N A K) :
    rule ⟨fun _ => net, fun _ => rfl⟩ p = Slots.rule net p := by
  funext i d g m
  cases m <;> rfl

/-- What can happen under changing views. -/
abbrev Run (V : Views N) (p : Params N A K) (w : World N (Msg N A K)) : Prop :=
  Reachable (V.at_ 0) (rule V p) w

variable {V : Views N} {p : Params N A K} {w : World N (Msg N A K)}

theorem at_slot (hw : Run V p w) (k : Nat) : Reachable (V.at_ k) (rule V p) w :=
  hw.same_liars (V.same_liars k)

theorem bc_run (hw : Run V p w) (b : Ballot N A) :
    Reachable (V.at_ b.slot) (Broadcast.rule (V.at_ b.slot) b.proposer)
      (w.pull (bc b)) :=
  (at_slot hw b.slot).pull (bc b) (fun _ _ h => by injection h) fun _ _ _ _ h => h.1

theorem val_run (hw : Run V p w) (k : Nat) :
    Reachable (V.at_ k) (Value.rule (V.at_ k) p.rank) (w.pull (val k)) :=
  (at_slot hw k).pull (val k) (fun _ _ h => by injection h) fun _ _ _ _ h => h.1

theorem check_once (hw : Run V p w) {i : N} {P Q : List (A × Nat)}
    {T : Nat} (hP : w.did i (check P T)) (hQ : w.did i (check Q T)) : P = Q := by
  have h := hw.once (kind := fun m => match m with | check _ T => some T | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk
      subst hk'
      exact Nat.lt_irrefl _ (hr.2.2.1 _ _ hd)) hP hQ rfl rfl
  injection h

theorem check_accepted (hw : Run V p w) {i : N} {P : List (A × Nat)}
    {T k : Nat} {a : A} (h : w.did i (check P T)) (hm : (a, k) ∈ P) :
    Accepted (w.did i) a k := by
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified h
  obtain ⟨b, h1, h2, h3⟩ := ((hr.2.2.2 a k).mp hm).1
  exact ⟨b, h1, h2, hle.did _ _ h3⟩

theorem ratify_facts (hw : Run V p w) {i : N} {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) :
    (∃ r, w.did i (val k (.result x r))) ∧ ∀ l, l < k → ∃ y, w.did i (ratify l y) := by
  obtain ⟨v, _, hle, _, ⟨r, h1⟩, _, h2⟩ := hw.justified h
  exact ⟨⟨r, hle.did _ _ h1⟩, fun l hl => (h2 l hl).imp fun _ => hle.did _ _⟩

theorem ratified_valid (hw : Run V p w) {i : N} {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) : Valid (V.at_ k) i (w.got i) x.1 k x.2 := by
  obtain ⟨⟨r, hr⟩, _⟩ := ratify_facts hw h
  have hv := Value.validity (val_run hw k) (w := w.pull (val k)) hr
  obtain ⟨v, _, hle, _, hrule⟩ := hw.justified (m := val k (.valid x)) hv
  exact (hrule.2 x rfl).later hle

/-- Validators that are linked in slot `k` ratify the same for it, whatever their views are for
other slots. -/
theorem ratify_same (hw : Run V p w) {k : Nat} {i j : N} (hij : (V.at_ k).Linked i j)
    {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify k y)) : x = y := by
  obtain ⟨⟨r, hr⟩, _⟩ := ratify_facts hw hx
  obtain ⟨⟨r', hr'⟩, _⟩ := ratify_facts hw hy
  exact Value.consistency (val_run hw k) hij hr hr'

/-- From one validator to the next, each linked in slot `k` with the one before, and each has ratified
that slot. -/
inductive Handed (V : Views N) (w : World N (Msg N A K)) (k : Nat) : N → N → Prop
  | here {i : N} : Handed V w k i i
  | next {i j l : N} {y : A × Nat} : Handed V w k i j → w.did j (ratify k y) →
      (V.at_ k).Linked j l → Handed V w k i l

/-- A newcomer that checks an old slot with its first view can not be misled there: if a line of
validators that ratified the slot leads from one of the first to the newcomer, each linked with the
next, then it ratifies what the first one did, or nothing. The first and the newcomer need not share
any subset. -/
theorem newcomer_not_misled (hw : Run V p w) {k : Nat} {i j : N} (h : Handed V w k i j)
    (hi : (V.at_ k).Linked i i) {x y : A × Nat} (hx : w.did i (ratify k x))
    (hy : w.did j (ratify k y)) : x = y := by
  induction h generalizing y with
  | here => exact ratify_same hw hi hx hy
  | next _ hj hl ih => exact (ih hj).trans (ratify_same hw hl hj hy)

/-- One order: what `Slots.one_order` says, for validators linked in slot `k`. -/
theorem one_order (hw : Run V p w) {k l : Nat} {i j : N} (hij : (V.at_ k).Linked i j)
    {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify l y))
    (hkl : k ≤ l) : w.did j (ratify k x) := by
  have h : ∃ z, w.did j (ratify k z) := by
    rcases Nat.lt_or_eq_of_le hkl with h | rfl
    · exact (ratify_facts hw hy).2 k h
    · exact ⟨y, hy⟩
  obtain ⟨z, hz⟩ := h
  exact ratify_same hw hij hx hz ▸ hz

theorem valid_origin {G : N → Prop} {k : Nat} (hG : (V.at_ k).Closed G) (hw : Run V p w)
    {i : N} (hi : G i) {a : A} {T : Nat} (h : Valid (V.at_ k) i (w.got i) a k T) :
    ∃ o v, G o ∧ Run V p v ∧ v.Le w ∧ Named (V.at_ k) o (v.got o) a k T := by
  have hk := at_slot hw k
  obtain ⟨b, m, _, hb, rfl, hd⟩ := hG.weak_sender hk hi (Strong.weak h)
  obtain ⟨o, v, hc, hv, hle, _, hn⟩ := hG.origin
    (Base := fun i _ g => Named (V.at_ k) i g a k T) (fun _ _ _ hr => hr) hk hb hd
  exact ⟨o, v, hc.last, hv.same_liars (V.same_liars k).symm, hle, hn⟩

/-! ### What has to stay -/

/-- `q` members of the one subset and `q` of the other always share a member of the group. -/
def Meets (G : N → Prop) (S S' : Sub N) : Prop :=
  ∀ P Q : N → Prop, AtLeast S.q S.members P → AtLeast S'.q S'.members Q → ∃ h, G h ∧ P h ∧ Q h

/-- Enough overlap in numbers: `U` holds the members of both subsets. -/
theorem meets_of_overlap {G : N → Prop} {S S' : Sub N} (U : List N)
    (hS : ∀ x ∈ S.members, x ∈ U) (hS' : ∀ x ∈ S'.members, x ∈ U)
    (hfew : AtMost S.t S.members fun x => ¬ G x) (hnum : U.length + S.t < S.q + S'.q) :
    Meets G S S' := by
  intro P Q hP hQ
  have hP' : AtLeast S.q U fun x => x ∈ S.members ∧ P x := by
    obtain ⟨l, hn, hm, hk⟩ := hP
    exact ⟨l, hn, fun x hx => ⟨hS x (hm x hx).1, hm x hx⟩, hk⟩
  have hQ' : AtLeast S'.q U Q := by
    obtain ⟨l, hn, hm, hk⟩ := hQ
    exact ⟨l, hn, fun x hx => ⟨hS' x (hm x hx).1, (hm x hx).2⟩, hk⟩
  obtain ⟨l, hn, hm, hk⟩ := hP'.overlap hQ'
  have hin : AtLeast (S.q + S'.q - U.length) S.members fun x => P x ∧ Q x :=
    ⟨l, hn, fun x hx => ⟨(hm x hx).2.1.1, (hm x hx).2.1.2, (hm x hx).2.2⟩, hk⟩
  obtain ⟨x, _, ⟨hp, hq⟩, hg⟩ := (hin.split hfew).exists (by omega)
  exact ⟨x, Classical.not_not.mp hg, hp, hq⟩

/-- Two of six may be replaced at a time, with `t = 1` and `q = 5`, also if one of the four that
stay lies. -/
theorem two_of_six {G : N → Prop} {a b c d e f g h : N}
    (hfew : AtMost 1 [a, b, c, d, e, f] fun x => ¬ G x) :
    Meets G ⟨[a, b, c, d, e, f], 1, 5⟩ ⟨[a, b, c, d, g, h], 1, 5⟩ :=
  meets_of_overlap [a, b, c, d, e, f, g, h]
    (by intro x hx; simp only [List.mem_cons] at hx ⊢; rcases hx with h | h | h | h | h | h | h <;>
      simp_all)
    (by intro x hx; simp only [List.mem_cons] at hx ⊢; rcases hx with h | h | h | h | h | h | h <;>
      simp_all)
    hfew (by simp)

/-- The group `G` stays together over all changes of views. -/
structure Stays (V : Views N) (G : N → Prop) : Prop where
  /-- In no slot can it be misled from outside. -/
  closed : ∀ k, (V.at_ k).Closed G
  /-- In every slot any two of it share a subset in which at most `t` members lie. -/
  linked : ∀ k i j, G i → G j → (V.at_ k).Linked i j
  /-- From one slot to the next, any two have subsets that overlap enough. -/
  across : ∀ k i j, G i → G j → ∃ S ∈ (V.at_ k).view i, ∃ S' ∈ (V.at_ (k + 1)).view j,
    Meets G S S'

/-- If nobody changes a view, a strongly connected network stays together: the healthy
validators within the reach of `c`. So the theorems here contain those for fixed views. -/
theorem stays_fixed {net : Net N} {c : N} (hc : net.StronglyConnected c) :
    Stays ⟨fun _ => net, fun _ => rfl⟩ fun i => net.Reach c i ∧ net.Healthy i := by
  have few : ∀ i, net.Reach c i ∧ net.Healthy i → ∀ S ∈ net.view i,
      AtMost S.t S.members fun x => ¬ (net.Reach c x ∧ net.Healthy x) := by
    intro i hi S hS l hn hm
    exact Net.healthy_closed.few i hi.2 S hS l hn fun x hx =>
      ⟨(hm x hx).1, fun hh => (hm x hx).2 ⟨.step hi.1 hi.2.honest ⟨S, hS, (hm x hx).1⟩, hh⟩⟩
  have hl : ∀ i j, net.Reach c i ∧ net.Healthy i → net.Reach c j ∧ net.Healthy j →
      net.Linked i j := fun i j hi hj => hc.linked hi.1 hj.1 hi.2 hj.2
  refine ⟨fun _ => ⟨fun i hi => hi.2.honest, few⟩, fun _ => hl, fun _ i j hi hj => ?_⟩
  obtain ⟨S, hSi, hSj, _⟩ := hl i j hi hj
  have hs := net.sound i S hSi
  exact ⟨S, hSi, S, hSj, meets_of_overlap S.members (fun _ h => h) (fun _ h => h)
    (few i hi S hSi) (by have := hs.overlap; omega)⟩

variable {G : N → Prop}

/-! ### Times still rise -/

theorem accepted_after (hG : Stays V G) (hw : Run V p w) {h : N} (hh : G h)
    {a : A} {k l : Nat} (hacc : Accepted (w.did h) a k) (hl : l < k) :
    ∃ s x, G s ∧ w.did s (ratify l x) := by
  obtain ⟨b, _, rfl, hd⟩ := hacc
  have hb := bc_run hw b
  obtain ⟨o, hc, hs⟩ := Broadcast.accept_origin (hG.closed _) hb hh (w := w.pull (bc b)) hd
  obtain ⟨e, m, _, he, rfl, hde⟩ := (hG.closed _).weak_sender hb hc.last (Strong.weak hs)
  have hsup := Broadcast.echo_supported hb hde
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified (m := bc b (.support ())) hsup
  obtain ⟨x, hx⟩ := (hr.2 rfl).1 l hl
  exact ⟨e, x, he, hle.did _ _ hx⟩

theorem first_stamp (hG : Stays V G) (hw : Run V p w) (k : Nat)
    (hF : ∃ s x, G s ∧ w.did s (ratify k x)) :
    ∃ s x o u, G s ∧ w.did s (ratify k x) ∧ G o ∧ Run V p u ∧ u.Le w ∧
      Named (V.at_ k) o (u.got o) x.1 k x.2 ∧
      ∀ h, G h → ∀ P T a, w.did h (check P T) → (a, k + 1) ∈ P →
        (∃ Q, u.did h (check Q x.2)) → x.2 < T := by
  unfold Run at hw
  induction hw with
  | start => obtain ⟨_, _, _, h⟩ := hF; exact h.elim
  | @step v w' hr hs ih =>
    have hvw := hs.le
    have hw' : Run V p w' := Reachable.step hr hs
    by_cases hFv : ∃ s x, G s ∧ v.did s (ratify k x)
    · obtain ⟨s, x, o, u, h1, h2, h3, h4, h5, h6, h7⟩ := ih hFv
      refine ⟨s, x, o, u, h1, hvw.did _ _ h2, h3, h4, h5.trans hvw, h6, ?_⟩
      intro h hh P T a hd hP hQ
      cases hs with
      | act i m _ ha =>
        rcases hd with hd | ⟨rfl, rfl⟩
        · exact h7 h hh P T a hd hP hQ
        · obtain ⟨Q, hQ⟩ := hQ
          exact ha.2.2.1 Q _ (h5.did _ _ hQ)
      | deliver i j m _ => exact h7 h hh P T a hd hP hQ
    · obtain ⟨s, x, hs', hd⟩ := hF
      obtain ⟨o, u, ho, hu, hle, hn⟩ :=
        valid_origin (hG.closed k) hw' hs' (ratified_valid hw' hd)
      refine ⟨s, x, o, u, hs', hd, ho, hu, hle, hn, ?_⟩
      intro h hh P T a hdc hP _
      have hold : v.did h (check P T) := by
        cases hs with
        | act i m _ ha =>
          rcases hd with hd | ⟨rfl, rfl⟩
          · exact (hFv ⟨s, x, hs', hd⟩).elim
          · exact hdc.resolve_right fun e => by cases e.2
        | deliver i j m _ => exact hdc
      obtain ⟨s', x', hs'', hd'⟩ :=
        accepted_after hG hr hh (check_accepted hr hold hP) (Nat.lt_succ_self k)
      exact (hFv ⟨s', x', hs'', hd'⟩).elim

/-- Times rise with the slots over changes of views. Only this needs the overlap from one slot
to the next. -/
theorem times_rise (hG : Stays V G) (hw : Run V p w) {i j : N} (hi : G i) (hj : G j)
    {k l : Nat} (hkl : k < l) {x y : A × Nat} (hx : w.did i (ratify k x))
    (hy : w.did j (ratify l y)) : x.2 < y.2 := by
  have next : ∀ {i j : N}, G i → G j → ∀ {k : Nat} {x y : A × Nat},
      w.did i (ratify k x) → w.did j (ratify (k + 1) y) → x.2 < y.2 := by
    intro i j hi hj k x y hx hy
    obtain ⟨s, z, o, u, hs, hz, ho, hu, hule, hn, hlast⟩ := first_stamp hG hw k ⟨i, x, hi, hx⟩
    have he : z = x := ratify_same hw (hG.linked k s i hs hi) hz hx
    subst he
    obtain ⟨o', v, ho', hv, hvle, hn'⟩ :=
      valid_origin (hG.closed (k + 1)) hw hj (ratified_valid hw hy)
    obtain ⟨S, hS, S', hS', hmeet⟩ := hG.across k o o' ho ho'
    obtain ⟨h, hh, ⟨m, ⟨P, _, rfl⟩, hg⟩, m', ⟨P', hP', rfl⟩, hg'⟩ :=
      hmeet _ _ (hn S hS) (hn' S' hS')
    have hhl := (hG.closed 0).honest h hh
    have hd := (hu.authentic hg).resolve_left hhl
    have hd' := hvle.did _ _ ((hv.authentic hg').resolve_left hhl)
    exact hlast h hh P' _ _ hd' hP' ⟨P, hd⟩
  induction l generalizing y with
  | zero => omega
  | succ l ih =>
    rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hkl) with h | rfl
    · obtain ⟨z, hz⟩ := (ratify_facts hw hy).2 l (Nat.lt_succ_self l)
      exact Nat.lt_trans (ih h hz) (next hj hj hz hy)
    · exact next hi hj hx hy

/-! ### Nothing is missing -/

/-- `m` is the lowest slot that `i` has not ratified yet. -/
def Lowest (w : World N (Msg N A K)) (i : N) (m : Nat) : Prop :=
  (∀ l, l < m → ∃ x, w.did i (ratify l x)) ∧ ∀ x, ¬ w.did i (ratify m x)

/-- Nothing is missing, over changes of views: `i` counts the CHECKs with its view for the
lowest slot `m` that it has not ratified. If it is complete for all times up to `Z` for which
CHECKs are needed, it has ratified all that anybody of the group ever ratifies with a time up to
`Z`. Views of different slots matter here only through `times_rise`. For a time without CHECKs
(COB-16, last sentences) it must be known that nobody of the group has it for slot `m`. -/
theorem nothing_missing (hG : Stays V G) {i : N} (hi : G i) {w' : World N (Msg N A K)}
    (hw : Run V p w) (hw' : Run V p w') (hle : w.Le w') {m : Nat} (hm : Lowest w i m) {Z : Nat}
    (hZ : ∀ T, p.step ∣ T → p.first ≤ T → T ≤ Z → Complete (V.at_ m) i w T ∨
      ∀ j y, G j → w'.did j (ratify m y) → y.2 ≠ T)
    {j : N} (hj : G j) {k : Nat} {x : A × Nat} (h : w'.did j (ratify k x)) (hx : x.2 ≤ Z) :
    w.did i (ratify k x) := by
  -- Slot `m` itself cannot have a time up to `Z`.
  have hopen : ∀ y, w'.did j (ratify m y) → ¬ y.2 ≤ Z := by
    intro y hy hyZ
    obtain ⟨o, v, ho, hv, hvle, hn⟩ :=
      valid_origin (hG.closed m) hw' hj (ratified_valid hw' hy)
    obtain ⟨e, _, _, he, ⟨Q0, _, rfl⟩, hd0⟩ :=
      (hG.closed m).weak_sender (at_slot hv m) ho (Strong.weak hn)
    obtain ⟨_, _, _, _, hr⟩ := hv.justified hd0
    rcases hZ y.2 hr.1 hr.2.1 hyZ with hT | hno
    · obtain ⟨e', _, _, _, ⟨P, hP, rfl⟩, ⟨Q, hQ, rfl⟩, hd, hd'⟩ :=
        (hG.linked m i o hi ho).common (at_slot hw m) (at_slot hv m) hT hn
      have := check_once hw' (hle.did _ _ hd) (hvle.did _ _ hd')
      subst this
      obtain ⟨z, hz⟩ := hP _ _ hQ
      exact hm.2 z hz
    · exact hno j y hj hy rfl
  have hkm : k < m := by
    apply Classical.byContradiction
    intro hge
    rcases Nat.lt_or_eq_of_le (Nat.le_of_not_lt hge) with h' | rfl
    · obtain ⟨y, hy⟩ := (ratify_facts hw' h).2 m h'
      have := times_rise hG hw' hj hj h' hy h
      exact hopen y hy (by omega)
    · exact hopen x h hx
  obtain ⟨y, hy⟩ := hm.1 k hkm
  exact ratify_same hw' (hG.linked k i j hi hj) (hle.did _ _ hy) h ▸ hy

/-! ### The blocks -/

open Blocks (Block Entry Listed Start InForce Kind)

/-- COB-17, with the views of COB-4. The other conditions are those of `Blocks.MayVote`. -/
structure MayVote (V : Views N) (p : Params N A K) (W D : Nat) (i : N) (w : World N (Msg N A K))
    (C : List (Block A)) (B : Block A) : Prop where
  low : B.X ≤ B.Z + W + D
  complete : ∃ m, Lowest w i m ∧ ∀ T, p.step ∣ T → p.first ≤ T → T ≤ B.Z →
    Complete (V.at_ m) i w T ∨
      ((∃ B' ∈ C, T ≤ B'.Z) ∧ ∀ k x, Listed C (k, x) → w.did i (ratify k x))
  same : ∀ k x, (k, x) ∈ B.list ↔ w.did i (ratify k x) ∧ x.2 ≤ B.Z ∧ ¬ Listed C (k, x)

/-- A chain in which a member of the group voted for every block after the start block. -/
inductive Voted (V : Views N) (p : Params N A K) (W D : Nat) (G : N → Prop)
    (w : World N (Msg N A K)) : List (Block A) → Prop
  | start {B : Block A} : Start p W B → Voted V p W D G w [B]
  | cons {C : List (Block A)} {B : Block A} (i : N) (v : World N (Msg N A K)) :
      Voted V p W D G w C → G i → Run V p v → v.Le w → MayVote V p W D i v C B →
      Voted V p W D G w (B :: C)

variable {W D : Nat}

theorem listed_ratified {C : List (Block A)} (hC : Voted V p W D G w C)
    {k : Nat} {x : A × Nat} (h : Listed C (k, x)) : ∃ i, G i ∧ w.did i (ratify k x) := by
  induction hC with
  | start hs =>
    obtain ⟨_, hB, he⟩ := h
    rw [List.mem_singleton.mp hB, hs.empty] at he
    cases he
  | cons i v _ hi _ hle hvote ih =>
    obtain ⟨B', hB, he⟩ := h
    rcases List.mem_cons.mp hB with rfl | hB
    · exact ⟨i, hi, hle.did _ _ ((hvote.same k x).mp he).1⟩
    · exact ih ⟨B', hB, he⟩

/-- A chain lists all that anybody of the group ever ratifies with a time up to the `Z` of one
of its blocks. -/
theorem covers (hG : Stays V G) {C : List (Block A)} (hC : Voted V p W D G w C)
    {w' : World N (Msg N A K)} (hw' : Run V p w') (hle : w.Le w') {B : Block A} (hB : B ∈ C) :
    ∀ {j : N}, G j → ∀ {k : Nat} {x : A × Nat}, w'.did j (ratify k x) → x.2 ≤ B.Z →
      Listed C (k, x) := by
  induction hC generalizing B with
  | start hs =>
    intro j hj k x h hx
    obtain ⟨o, v, ho, hv, _, hn⟩ :=
      valid_origin (hG.closed k) hw' hj (ratified_valid hw' h)
    obtain ⟨e, _, _, _, ⟨P, _, rfl⟩, hd⟩ :=
      (hG.closed k).weak_sender (at_slot hv k) ho (Strong.weak hn)
    obtain ⟨_, _, _, _, hr⟩ := hv.justified hd
    rw [List.mem_singleton.mp hB] at hx
    have := hs.first
    have := hs.high
    have := hr.2.1
    omega
  | @cons C B0 i v _ hi hv hvw hvote ih =>
    intro j hj k x h hx
    rcases List.mem_cons.mp hB with rfl | hB
    · obtain ⟨m, hm, hcomplete⟩ := hvote.complete
      have hd : v.did i (ratify k x) := by
        refine nothing_missing hG hi hv hw' (hvw.trans hle) hm (fun T h1 h2 h3 => ?_) hj h hx
        rcases hcomplete T h1 h2 h3 with hT | ⟨⟨B', hB', hT⟩, hknows⟩
        · exact .inl hT
        · refine .inr fun j' y hj' hy hyT => ?_
          exact hm.2 y (hknows m y (ih hB' hj' hy (by omega)))
      by_cases hold : Listed C (k, x)
      · obtain ⟨B', hB, he⟩ := hold
        exact ⟨B', List.mem_cons_of_mem _ hB, he⟩
      · exact ⟨_, List.mem_cons_self .., (hvote.same k x).mpr ⟨hd, hx, hold⟩⟩
    · obtain ⟨B1, h1, h2⟩ := ih hB hj h hx
      exact ⟨B1, List.mem_cons_of_mem _ h1, h2⟩

/-- No block misses a rule switch that is due, over changes of views. -/
theorem no_due_change_missed (hG : Stays V G) {C : List (Block A)} {B : Block A}
    (hC : Voted V p W D G w (B :: C)) (hB : B.X ≤ B.Z + W + D) {w' : World N (Msg N A K)}
    (hw' : Run V p w') (hle : w.Le w') {j : N} (hj : G j) {k : Nat} {x : A × Nat}
    (h : w'.did j (ratify k x)) (hdue : x.2 + W + D ≤ B.X) : Listed (B :: C) (k, x) :=
  covers hG hC hw' hle (List.mem_cons_self ..) hj h (by omega)

/-- The same rule switches in any two blocks, also competing ones, over changes of views. -/
theorem same_rules (hG : Stays V G) (hw : Run V p w) {kind : A → Kind}
    {C C' : List (Block A)} {B B' : Block A}
    (hC : Voted V p W D G w (B :: C)) (hC' : Voted V p W D G w (B' :: C'))
    (hB : B.X ≤ B.Z + W + D) (hB' : B'.X ≤ B'.Z + W + D)
    {X : Nat} (hX : X ≤ B.X) (hX' : X ≤ B'.X) {e : Entry A} (he : kind e.2.1 = .later) :
    InForce kind W D (B :: C) X e ↔ InForce kind W D (B' :: C') X e := by
  have key : ∀ {C C' : List (Block A)} {B B' : Block A},
      Voted V p W D G w (B :: C) → Voted V p W D G w (B' :: C') →
      B'.X ≤ B'.Z + W + D → X ≤ B'.X →
      InForce kind W D (B :: C) X e → InForce kind W D (B' :: C') X e := by
    intro C C' B B' hC hC' hB' hX' h
    obtain ⟨j, hj, hd⟩ := listed_ratified hC h.1
    exact ⟨no_due_change_missed hG hC' hB' hw (World.Le.refl _) hj hd
      (Nat.le_trans (h.2.1 he) hX'), h.2.1, fun h' => (by rw [he] at h'; cases h')⟩
  exact ⟨key hC hC' hB' hX', key hC' hC hB hX⟩

/-! ### Coin keys over changes of views (COB-9) -/

/-- Behind the support for a coin key in slot `k` stand `t + 1` members of a closed group that hold
shares and said so for this slot, in a subset that the supporter has in its view for slot `k`. So a
key that slot `k` adds needs nobody who stopped to vouch before slot `k`. -/
theorem support_has_holders {G : N → Prop} (hw : Run V p w) {f : N} {b : Ballot N A}
    (hG : (V.at_ b.slot).Closed G) (hf : G f) {e : N} {x : Nat}
    (hc : p.change b.am = .add e x) (h : w.did f (bc b (.support ()))) :
    ∃ S ∈ (V.at_ b.slot).view f,
      ∃ a, AtLeast (S.t + 1) S.members fun j => G j ∧ w.did j (allow e x b.slot S a) := by
  obtain ⟨v, hv, hle, _, hr⟩ := (at_slot hw b.slot).justified h
  obtain ⟨_, _, _, _, ⟨B, _, hadd, _⟩, _⟩ := hr.2 rfl
  obtain ⟨S, hS, a, hl⟩ := (hadd e x hc).2
  refine ⟨S, hS, a, ((hl.split (hG.few f hf S hS)).weaken (by omega)).mono ?_⟩
  rintro j _ ⟨hg, hj⟩
  have hj := Classical.not_not.mp hj
  exact ⟨hj, hle.did _ _ ((hv.authentic hg).resolve_left (hG.honest j hj))⟩

end CobaltV2.Changing
