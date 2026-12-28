import CobaltV2.Value

/-!
# Continuations

"Not stuck" means: from this state the protocol can go on in such a way that everybody gets a
result. A continuation here is narrow. Only validators of a group `U` act, each by the rule of
the protocol. Only messages that a working validator has really sent arrive, and only at those
who listen to it. No liar does anything in it, and nobody else is needed.
-/

namespace NotStuck

open CobaltV2

variable {N M : Type}

/-- What the proofs need from a network. `H` cannot be misled, `U` can also not be held up. -/
structure Core (net : Net N) (H U : N → Prop) : Prop where
  closedH : net.Closed H
  closedU : net.Closed U
  sub : ∀ i, U i → H i
  works : ∀ i, U i → net.works i
  linked : ∀ i j, H i → H j → net.Linked i j
  full : ∀ i j, H i → H j → i ≠ j → net.FullyLinked i j
  enough : ∀ i, U i → ∀ S ∈ net.view i, AtLeast S.q S.members U

/-- A strongly connected network of the paper is such a network, with the healthy and the
unblocked validators that `c` reaches. -/
theorem core_of_stronglyConnected {net : Net N} {c : N} (hc : net.StronglyConnected c) :
    Core net (fun i => net.Reach c i ∧ net.Healthy i)
      (fun i => net.Reach c i ∧ net.Unblocked i) where
  closedH := by
    refine ⟨fun i h => h.2.honest, fun i h S hS => ?_⟩
    refine ((h.2.few hS).mono (fun x hx hn => ?_) (Net.Sub.spare_le_t S))
    exact Classical.byContradiction fun hu =>
      hn ⟨.step h.1 h.2.honest ⟨S, hS, hx⟩, hu⟩
  closedU := by
    refine ⟨fun i h => h.2.healthy.honest, fun i h S hS => ?_⟩
    refine ((h.2.few hS).mono (fun x hx hn => ?_) (Net.Sub.spare_le_t S))
    exact Classical.byContradiction fun hu =>
      hn ⟨.step h.1 h.2.healthy.honest ⟨S, hS, hx⟩, hu⟩
  sub _ h := ⟨h.1, h.2.healthy⟩
  works _ h := h.2.works
  linked _ _ h h' := hc.linked h.1 h'.1 h.2 h'.2
  full i j h h' hne := hc i j h.1 h'.1 h.2 h'.2 hne
  enough i h S hS := (h.2.enough hS).mono fun _ hx hu =>
    ⟨.step h.1 h.2.healthy.honest ⟨S, hS, hx⟩, hu⟩

inductive Cont (net : Net N) (U : N → Prop) (rule : Rule N M) (w : World N M) :
    World N M → Prop
  | refl : Cont net U rule w w
  | act {v : World N M} (i : N) (m : M) : Cont net U rule w v → U i →
      rule i (v.did i) (v.got i) m → Cont net U rule w (v.act i m)
  | deliver {v : World N M} (i j : N) (m : M) : Cont net U rule w v → U i → net.works j →
      net.Trusts i j → v.did j m → Cont net U rule w (v.deliver i j m)

variable {net : Net N} {H U : N → Prop} {rule rule' : Rule N M} {u v w : World N M}

theorem Cont.trans (h : Cont net U rule u v) (h' : Cont net U rule v w) :
    Cont net U rule u w := by
  induction h' with
  | refl => exact h
  | act i m _ hu hr ih => exact .act i m ih hu hr
  | deliver i j m _ hu hw ht hd ih => exact .deliver i j m ih hu hw ht hd

theorem Cont.weaken (hr : ∀ i d g m, rule i d g m → rule' i d g m)
    (h : Cont net U rule u v) : Cont net U rule' u v := by
  induction h with
  | refl => exact .refl
  | act i m _ hu h ih => exact .act i m ih hu (hr _ _ _ _ h)
  | deliver i j m _ hu hw ht hd ih => exact .deliver i j m ih hu hw ht hd

theorem Cont.le (h : Cont net U rule u v) : u.Le v := by
  induction h with
  | refl => exact .refl _
  | act i m _ _ _ ih => exact ih.trans ⟨fun _ _ h => .inl h, fun _ _ _ h => h⟩
  | deliver i j m _ _ _ _ _ ih => exact ih.trans ⟨fun _ _ h => h, fun _ _ _ h => .inl h⟩

/-- A continuation is a run of the protocol. -/
theorem Cont.reachable (hr : ∀ i d g m, rule i d g m → rule' i d g m)
    (hU : ∀ i, U i → ¬ net.liar i) (h : Cont net U rule u v) (hu : Reachable net rule' u) :
    Reachable net rule' v := by
  induction h with
  | refl => exact hu
  | act i m _ hi h ih => exact .step ih (.act i m (hU i hi) (hr _ _ _ _ h))
  | deliver i j m _ _ _ _ hd ih => exact .step ih (.deliver i j m (.inr hd))

/-- What is new is on the list `F`, and only `U` has done something. -/
structure New (U : N → Prop) (F : List M) (v w : World N M) : Prop where
  did : ∀ i m, w.did i m → v.did i m ∨ (U i ∧ m ∈ F)
  got : ∀ i j m, w.got i j m → v.got i j m ∨ m ∈ F

theorem New.old {F : List M} (h : New U F v w) {i : N} {m : M} (hd : w.did i m)
    (hm : m ∉ F) : v.did i m := (h.did i m hd).resolve_right fun x => hm x.2

theorem countP_lt {α : Type} {p q : α → Prop} [DecidablePred p] [DecidablePred q] {l : List α} (h : ∀ x, q x → p x)
    (hx : ∃ x ∈ l, p x ∧ ¬ q x) :
    l.countP (fun x => decide (q x)) < l.countP (fun x => decide (p x)) := by
  induction l with
  | nil => obtain ⟨_, h, _⟩ := hx; cases h
  | cons a l ih =>
    have hle : l.countP (fun x => decide (q x)) ≤ l.countP (fun x => decide (p x)) :=
      List.countP_mono_left fun x _ hx => by simpa using h x (by simpa using hx)
    obtain ⟨x, hm, hp, hq⟩ := hx
    rcases List.mem_cons.mp hm with rfl | hm
    · simp only [List.countP_cons, hp, hq, decide_true, decide_false, if_true]
      simp only [Bool.false_eq_true, if_false]
      omega
    · have := ih ⟨x, hm, hp, hq⟩
      by_cases ha : q a
      · simp only [List.countP_cons, ha, h a ha, decide_true, if_true]; omega
      · simp only [List.countP_cons, ha, decide_false, Bool.false_eq_true, if_false]
        split <;> omega

/-- Everything on the list `F` is done: what `U` may do is done, and what is sent has arrived. -/
structure Full (net : Net N) (U : N → Prop) (rule : Rule N M) (F : List M) (w : World N M) :
    Prop where
  acts : ∀ i m, U i → m ∈ F → rule i (w.did i) (w.got i) m → w.did i m
  arrives : ∀ i j m, U i → net.works j → net.Trusts i j → m ∈ F → w.did j m → w.got i j m

open Classical in
/-- A finite network can do everything on a finite list. -/
theorem fill (net : Net N) (U : N → Prop) (rule : Rule N M) (all : List N)
    (hall : ∀ i, i ∈ all) (F : List M) (w : World N M) :
    ∃ w', Cont net U rule w w' ∧ New U F w w' ∧ Full net U rule F w' := by
  let acts : List (N × M) := all.flatMap fun i => F.map fun m => (i, m)
  let mails : List (N × N × M) :=
    all.flatMap fun i => all.flatMap fun j => F.map fun m => (i, j, m)
  have ha : ∀ i m, m ∈ F → (i, m) ∈ acts := fun i m hm =>
    List.mem_flatMap.mpr ⟨i, hall i, List.mem_map.mpr ⟨m, hm, rfl⟩⟩
  have hb : ∀ i j m, m ∈ F → (i, j, m) ∈ mails := fun i j m hm =>
    List.mem_flatMap.mpr ⟨i, hall i, List.mem_flatMap.mpr
      ⟨j, hall j, List.mem_map.mpr ⟨m, hm, rfl⟩⟩⟩
  have key : ∀ k (w : World N M),
      acts.countP (fun x => decide (¬ w.did x.1 x.2)) +
        mails.countP (fun x => decide (¬ w.got x.1 x.2.1 x.2.2)) ≤ k →
      ∃ w', Cont net U rule w w' ∧ New U F w w' ∧ Full net U rule F w' := by
    intro k
    induction k with
    | zero =>
      intro w hk
      have h1 := List.countP_eq_zero.mp (Nat.eq_zero_of_le_zero (Nat.le_trans (Nat.le_add_right _ _) hk))
      have h2 := List.countP_eq_zero.mp (Nat.eq_zero_of_le_zero (Nat.le_trans (Nat.le_add_left _ _) hk))
      refine ⟨w, .refl, ⟨fun _ _ h => .inl h, fun _ _ _ h => .inl h⟩, ⟨?_, ?_⟩⟩
      · intro i m _ hm _
        simpa using h1 _ (ha i m hm)
      · intro i j m _ _ _ hm _
        simpa using h2 _ (hb i j m hm)
    | succ k ih =>
      intro w hk
      by_cases h1 : ∃ i m, U i ∧ m ∈ F ∧ rule i (w.did i) (w.got i) m ∧ ¬ w.did i m
      · obtain ⟨i, m, hi, hm, hr, hn⟩ := h1
        have hlt : acts.countP (fun x => decide (¬ (w.act i m).did x.1 x.2)) <
            acts.countP (fun x => decide (¬ w.did x.1 x.2)) :=
          countP_lt (p := fun x : N × M => ¬ w.did x.1 x.2)
            (q := fun x : N × M => ¬ (w.act i m).did x.1 x.2)
            (fun x hx h => hx (.inl h)) ⟨(i, m), ha i m hm, hn, fun h => h (.inr ⟨rfl, rfl⟩)⟩
        obtain ⟨w', c, n, f⟩ := ih (w.act i m) (by
          have : mails.countP (fun x => decide (¬ (w.act i m).got x.1 x.2.1 x.2.2)) =
            mails.countP (fun x => decide (¬ w.got x.1 x.2.1 x.2.2)) := rfl
          omega)
        refine ⟨w', (Cont.act i m .refl hi hr).trans c, ⟨fun j x h => ?_, n.got⟩, f⟩
        rcases n.did j x h with (h | ⟨rfl, rfl⟩) | h
        · exact .inl h
        · exact .inr ⟨hi, hm⟩
        · exact .inr h
      by_cases h2 : ∃ i j m, U i ∧ net.works j ∧ net.Trusts i j ∧ m ∈ F ∧ w.did j m ∧
          ¬ w.got i j m
      · obtain ⟨i, j, m, hi, hj, ht, hm, hd, hn⟩ := h2
        have hlt : mails.countP (fun x => decide (¬ (w.deliver i j m).got x.1 x.2.1 x.2.2)) <
            mails.countP (fun x => decide (¬ w.got x.1 x.2.1 x.2.2)) :=
          countP_lt (p := fun x : N × N × M => ¬ w.got x.1 x.2.1 x.2.2)
            (q := fun x : N × N × M => ¬ (w.deliver i j m).got x.1 x.2.1 x.2.2)
            (fun x hx h => hx (.inl h))
            ⟨(i, j, m), hb i j m hm, hn, fun h => h (.inr ⟨rfl, rfl, rfl⟩)⟩
        obtain ⟨w', c, n, f⟩ := ih (w.deliver i j m) (by
          have : acts.countP (fun x => decide (¬ (w.deliver i j m).did x.1 x.2)) =
            acts.countP (fun x => decide (¬ w.did x.1 x.2)) := rfl
          omega)
        refine ⟨w', (Cont.deliver i j m .refl hi hj ht hd).trans c,
          ⟨n.did, fun a b x h => ?_⟩, f⟩
        rcases n.got a b x h with (h | ⟨_, _, rfl⟩) | h
        · exact .inl h
        · exact .inr hm
        · exact .inr h
      · refine ⟨w, .refl, ⟨fun _ _ h => .inl h, fun _ _ _ h => .inl h⟩, ⟨?_, ?_⟩⟩
        · intro i m hi hm hr
          exact Classical.byContradiction fun hn => h1 ⟨i, m, hi, hm, hr, hn⟩
        · intro i j m hi hj ht hm hd
          exact Classical.byContradiction fun hn => h2 ⟨i, j, m, hi, hj, ht, hm, hd, hn⟩
  exact key _ w (Nat.le_refl _)

/-- Lemma 1 in a state where the message `m` has arrived everywhere. -/
theorem amplify (hC : Core net H U) (hw : Reachable net rule w) {m : M}
    (harr : ∀ i j, U i → net.works j → net.Trusts i j → w.did j m → w.got i j m)
    {i j : N} (hi : H i) (hj : U j) (hs : Strong (net.view i) (w.got i) (· = m)) :
    Weak (net.view j) (w.got j) (· = m) := by
  by_cases hij : i = j
  · exact hij ▸ Strong.weak hs
  · obtain ⟨S, hS, hl⟩ := fully_linked_senders hw (hC.full i j hi (hC.sub j hj) hij) hs
    exact ⟨S, hS, hl.mono fun h hh ⟨hwk, x, hx, hd⟩ =>
      ⟨x, hx, harr j h hj hwk ⟨S, hS, hh⟩ (hx ▸ hd) |> fun g => hx ▸ g⟩⟩

/-- If all of `U` have sent something of the kind `p` and it has arrived, there is strong
support. -/
theorem gather (hC : Core net H U) {p : M → Prop} {j : N} (hj : U j)
    (h : ∀ a, U a → net.Trusts j a → ∃ m, p m ∧ w.got j a m) :
    Strong (net.view j) (w.got j) p := fun S hS =>
  (hC.enough j hj S hS).mono fun a ha hu => h a hu ⟨S, hS, ha⟩

/-- Strong support in `H` means that somebody in `H` sent such a message. -/
theorem sender (hC : Core net H U) (hw : Reachable net rule w) {i : N} (hi : H i)
    {p : M → Prop} (hs : Strong (net.view i) (w.got i) p) :
    ∃ j m, H j ∧ p m ∧ w.did j m := by
  obtain ⟨j, m, _, hj, hp, hd⟩ := hC.closedH.weak_sender hw hi (Strong.weak hs)
  exact ⟨j, m, hj, hp, hd⟩

/-- An honest world is finite at any time. -/
theorem did_finite (hw : Reachable net rule w) : ∃ L : List M, ∀ i m, w.did i m → m ∈ L := by
  induction hw with
  | start => exact ⟨[], fun _ _ h => h.elim⟩
  | step _ hs ih =>
    obtain ⟨L, hL⟩ := ih
    cases hs with
    | act a x _ _ =>
      refine ⟨x :: L, fun i m h => ?_⟩
      rcases h with h | ⟨_, rfl⟩
      · exact List.mem_cons_of_mem _ (hL i m h)
      · exact List.mem_cons_self ..
    | deliver _ _ _ _ => exact ⟨L, hL⟩

end NotStuck
