import CobaltV2.Broadcast
import CobaltV2.Value

/-!
COB-12 to COB-16: from a proposal to a ratified amendment (4.5 of the paper).

All slots run in one world, with all their broadcasts, time stamps and value agreements.
`A` is the type of amendments. The digest of an amendment stands for the amendment, so that no
two have the same one. Slots count from 0 here, from 1 in the specification.
-/

namespace CobaltV2.Slots

variable {N A K : Type}

/-- One broadcast run (COB-12): a proposer, an amendment, a slot. `key` marks the addition of
a coin key, which needs no INIT (COB-9). -/
structure Ballot (N A : Type) where
  proposer : N
  key : Bool
  am : A
  slot : Nat

/-- What the start block and the formats fix. -/
structure Params (A K : Type) where
  /-- The digest of a value and a coin, as a number (COB-10). -/
  rank : K → A × Nat → Nat
  /-- The interval of the times in a CHECK, 15 seconds in the specification. -/
  step : Nat
  /-- The first time for which there is a CHECK (COB-21). -/
  first : Nat
  /-- The slot that the amendment names (COB-11). -/
  slotOf : A → Nat
  /-- The amendment that it names as the one before, `none` for the start block (COB-11). -/
  prev : A → Option A
  /-- It adds a coin key. Then ALLOW decides instead of the operator (COB-9, COB-13). -/
  isKey : A → Prop

inductive Msg (N A K : Type)
  /-- The operator says yes to exactly this amendment. -/
  | yes (a : A)
  /-- The sender has a share of the coin key that `a` adds, dealt to one of its own subsets
  (COB-9 (b)). When it may send this is said in `Coin.Dealt`. -/
  | allow (a : A)
  | bc (b : Ballot N A) (m : Broadcast.Msg Unit)
  | check (P : List (A × Nat)) (T : Nat)
  | accept (a : A) (k T : Nat)
  | val (k : Nat) (m : Value.Msg (A × Nat) K)
  | ratify (k : Nat) (x : A × Nat)

open Msg

/-- The validator has accepted a proposal of `a` for slot `k` by COB-7. -/
def Accepted (d : Msg N A K → Prop) (a : A) (k : Nat) : Prop :=
  ∃ b : Ballot N A, b.am = a ∧ b.slot = k ∧ d (bc b (.accept ()))

/-- Step 2 of COB-14: `q` members of every subset named `(a, k)` in their CHECK for `T`. -/
def Named (net : Net N) (i : N) (g : N → Msg N A K → Prop) (a : A) (k T : Nat) : Prop :=
  Strong (net.view i) g fun m => ∃ P, (a, k) ∈ P ∧ m = check P T

/-- Step 4 of COB-14: `(a, T)` is a valid value of slot `k`. -/
def Valid (net : Net N) (i : N) (g : N → Msg N A K → Prop) (a : A) (k T : Nat) : Prop :=
  Strong (net.view i) g (· = accept a k T)

def rule (net : Net N) (p : Params A K) : Rule N (Msg N A K) := fun i d g m =>
  match m with
  | yes _ => True
  | allow a => p.isKey a
  /- COB-13: support for slot `k` only after all slots below are ratified, only for a proposal
  that names this slot and the last amendment, and only with the operator's yes. For a coin key,
  weak support for ALLOW decides instead (COB-9 (c)). Once slot `k` is ratified, every other yes for it is void. -/
  | bc b m => Broadcast.rule net b.proposer (fun _ => b.key = true) i (fun x => d (bc b x))
        (fun j x => g j (bc b x)) m ∧
      (m = .support () → (∀ l, l < b.slot → ∃ x, d (ratify l x)) ∧
        p.slotOf b.am = b.slot ∧ (b.slot = 0 → p.prev b.am = none) ∧
        (∀ l, b.slot = l + 1 → ∃ x, d (ratify l x) ∧ p.prev b.am = some x.1) ∧
        (p.isKey b.am → Weak (net.view i) g (· = allow b.am)) ∧
        (¬ p.isKey b.am → d (yes b.am)) ∧ (b.key = true → p.isKey b.am) ∧
        ∀ y, d (ratify b.slot y) → y.1 = b.am)
  /- COB-14, step 1: a multiple of the interval, later than all before, and `P` holds the
  accepted proposals without a time. A skipped time may be made up for later in this order. -/
  | check P T => p.step ∣ T ∧ p.first ≤ T ∧ (∀ Q T', d (check Q T') → T' < T) ∧
      ∀ a k, (a, k) ∈ P ↔ Accepted d a k ∧ ∀ a' T', ¬ Valid net i g a' k T'
  /- Steps 2 and 3. -/
  | accept a k T => Named net i g a k T ∨ Weak (net.view i) g (· = accept a k T)
  /- COB-15: one run of COB-10 for each slot, on the valid values of step 4. -/
  | val k m => Value.rule net p.rank i (fun x => d (val k x)) (fun j x => g j (val k x)) m ∧
      ∀ x, m = .valid x → Valid net i g x.1 k x.2
  /- COB-12: one after another. -/
  | ratify k x => (∃ r, d (val k (.result x r))) ∧ (∀ y, ¬ d (ratify k y)) ∧
      ∀ l, l < k → ∃ y, d (ratify l y)

variable {net : Net N} {p : Params A K} {w : World N (Msg N A K)}

/-! ### What the steps say -/

theorem bc_run (hw : Reachable net (rule net p) w) (b : Ballot N A) :
    Reachable net (Broadcast.rule net b.proposer fun _ => b.key = true) (w.pull (bc b)) :=
  hw.pull (bc b) (fun _ _ h => by injection h) fun _ _ _ _ h => h.1

theorem val_run (hw : Reachable net (rule net p) w) (k : Nat) :
    Reachable net (Value.rule net p.rank) (w.pull (val k)) :=
  hw.pull (val k) (fun _ _ h => by injection h) fun _ _ _ _ h => h.1

/-- An honest validator sends one CHECK for each time. -/
theorem check_once (hw : Reachable net (rule net p) w) {i : N} {P Q : List (A × Nat)}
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

theorem check_accepted (hw : Reachable net (rule net p) w) {i : N} {P : List (A × Nat)}
    {T k : Nat} {a : A} (h : w.did i (check P T)) (hm : (a, k) ∈ P) :
    Accepted (w.did i) a k := by
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified h
  obtain ⟨b, h1, h2, h3⟩ := ((hr.2.2.2 a k).mp hm).1
  exact ⟨b, h1, h2, hle.did _ _ h3⟩

theorem ratify_facts (hw : Reachable net (rule net p) w) {i : N} {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) :
    (∃ r, w.did i (val k (.result x r))) ∧ ∀ l, l < k → ∃ y, w.did i (ratify l y) := by
  obtain ⟨v, _, hle, _, ⟨r, h1⟩, _, h2⟩ := hw.justified h
  exact ⟨⟨r, hle.did _ _ h1⟩, fun l hl => (h2 l hl).imp fun _ => hle.did _ _⟩

/-- What is ratified was a valid value of the validator itself. -/
theorem ratified_valid (hw : Reachable net (rule net p) w) {i : N} {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) : Valid net i (w.got i) x.1 k x.2 := by
  obtain ⟨⟨r, hr⟩, _⟩ := ratify_facts hw h
  have hv := Value.validity (val_run hw k) (w := w.pull (val k)) hr
  obtain ⟨v, _, hle, _, hrule⟩ := hw.justified (m := val k (.valid x)) hv
  exact (hrule.2 x rfl).later hle

/-- Linked validators ratify the same amendment with the same time for a slot. -/
theorem ratify_same (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j)
    {k : Nat} {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify k y)) :
    x = y := by
  obtain ⟨⟨r, hr⟩, _⟩ := ratify_facts hw hx
  obtain ⟨⟨r', hr'⟩, _⟩ := ratify_facts hw hy
  exact Value.consistency (val_run hw k) hij hr hr'

/-- One order (COB-15): if one of two linked validators has ratified `x` for slot `k`, the
other one ratifies nothing for that slot or a later one without ratifying `x` for slot `k`. -/
theorem one_order (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j)
    {k l : Nat} {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify l y))
    (hkl : k ≤ l) : w.did j (ratify k x) := by
  have h : ∃ z, w.did j (ratify k z) := by
    rcases Nat.lt_or_eq_of_le hkl with h | rfl
    · exact (ratify_facts hw hy).2 k h
    · exact ⟨y, hy⟩
  obtain ⟨z, hz⟩ := h
  exact ratify_same hw hij hx hz ▸ hz

/-- Behind an ACCEPT stands one in the group that had `q` CHECKs in every subset. -/
theorem accept_origin {G : N → Prop} (hG : net.Closed G) (hw : Reachable net (rule net p) w)
    {i : N} (hi : G i) {a : A} {k T : Nat} (h : w.did i (accept a k T)) :
    ∃ o v, net.Chain G i o ∧ Reachable net (rule net p) v ∧ v.Le w ∧
      Named net o (v.got o) a k T := by
  obtain ⟨o, v, hc, hv, hle, _, hb⟩ := hG.origin (Base := fun i _ g => Named net i g a k T)
    (fun _ _ _ hr => hr) hw hi h
  exact ⟨o, v, hc, hv, hle, hb⟩

theorem valid_origin {G : N → Prop} (hG : net.Closed G) (hw : Reachable net (rule net p) w)
    {i : N} (hi : G i) {a : A} {k T : Nat} (h : Valid net i (w.got i) a k T) :
    ∃ o v, net.Chain G i o ∧ Reachable net (rule net p) v ∧ v.Le w ∧
      Named net o (v.got o) a k T := by
  obtain ⟨b, m, ht, hb, rfl, hd⟩ := hG.weak_sender hw hi (Strong.weak h)
  obtain ⟨o, v, hc, rest⟩ := accept_origin hG hw hb hd
  exact ⟨o, v, .link hi ht hc, rest⟩

/-! ### Times rise with the slots (COB-15) -/

/-- A healthy validator accepts a proposal for a slot only after some healthy validator that it
reaches has ratified all slots below. -/
theorem accepted_after (hw : Reachable net (rule net p) w) {h : N} (hh : net.Healthy h)
    {a : A} {k l : Nat} (hacc : Accepted (w.did h) a k) (hl : l < k) :
    ∃ s x, net.Chain net.Healthy h s ∧ w.did s (ratify l x) := by
  obtain ⟨b, _, rfl, hd⟩ := hacc
  have hb := bc_run hw b
  obtain ⟨o, hc, hs⟩ := Broadcast.accept_origin Net.healthy_closed hb hh (w := w.pull (bc b)) hd
  obtain ⟨e, m, ht, he, rfl, hde⟩ := Net.healthy_closed.weak_sender hb hc.last (Strong.weak hs)
  have hsup := Broadcast.echo_supported hb hde
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified (m := bc b (.support ())) hsup
  obtain ⟨x, hx⟩ := (hr.2 rfl).1 l hl
  exact ⟨e, x, hc.trans (.link hc.last ht (.here he)), hle.did _ _ hx⟩

/-- The CHECKs behind the first ratification of slot `k` came before every CHECK of the same
healthy senders that names slot `k + 1`. -/
theorem first_stamp {c : N} (hw : Reachable net (rule net p) w) (k : Nat)
    (hF : ∃ s x, net.Reach c s ∧ net.Healthy s ∧ w.did s (ratify k x)) :
    ∃ s x o u, net.Reach c s ∧ net.Healthy s ∧ w.did s (ratify k x) ∧ net.Reach c o ∧
      net.Healthy o ∧ Reachable net (rule net p) u ∧ u.Le w ∧
      Named net o (u.got o) x.1 k x.2 ∧
      ∀ h, net.Reach c h → net.Healthy h → ∀ P T a, w.did h (check P T) → (a, k + 1) ∈ P →
        (∃ Q, u.did h (check Q x.2)) → x.2 < T := by
  induction hw with
  | start => obtain ⟨_, _, _, _, h⟩ := hF; exact h.elim
  | @step v w' hr hs ih =>
    have hvw := hs.le
    have hw' := Reachable.step hr hs
    by_cases hFv : ∃ s x, net.Reach c s ∧ net.Healthy s ∧ v.did s (ratify k x)
    · obtain ⟨s, x, o, u, h1, h2, h3, h4, h5, h6, h7, h8, h9⟩ := ih hFv
      refine ⟨s, x, o, u, h1, h2, hvw.did _ _ h3, h4, h5, h6, h7.trans hvw, h8, ?_⟩
      intro h hrh hh P T a hd hP hQ
      cases hs with
      | act i m _ ha =>
        rcases hd with hd | ⟨rfl, rfl⟩
        · exact h9 h hrh hh P T a hd hP hQ
        · obtain ⟨Q, hQ⟩ := hQ
          exact ha.2.2.1 Q _ (h7.did _ _ hQ)
      | deliver i j m _ => exact h9 h hrh hh P T a hd hP hQ
    · obtain ⟨s, x, hrs, hhs, hd⟩ := hF
      obtain ⟨o, u, hc, hu, hle, hn⟩ :=
        valid_origin Net.healthy_closed hw' hhs (ratified_valid hw' hd)
      refine ⟨s, x, o, u, hrs, hhs, hd, hc.reach_from Net.healthy_closed hrs, hc.last, hu, hle,
        hn, ?_⟩
      intro h hrh hh P T a hdc hP _
      have hold : v.did h (check P T) := by
        cases hs with
        | act i m _ ha =>
          rcases hd with hd | ⟨rfl, rfl⟩
          · exact (hFv ⟨s, x, hrs, hhs, hd⟩).elim
          · exact hdc.resolve_right fun e => by cases e.2
        | deliver i j m _ => exact hdc
      obtain ⟨s', x', hc', hd'⟩ :=
        accepted_after hr hh (check_accepted hr hold hP) (Nat.lt_succ_self k)
      exact (hFv ⟨s', x', hc'.reach_from Net.healthy_closed hrh, hc'.last, hd'⟩).elim

theorem times_rise_next {c : N} (hc : net.StronglyConnected c)
    (hw : Reachable net (rule net p) w) {i j : N} (hri : net.Reach c i)
    (hrj : net.Reach c j) (hi : net.Healthy i) (hj : net.Healthy j) {k : Nat} {x y : A × Nat}
    (hx : w.did i (ratify k x)) (hy : w.did j (ratify (k + 1) y)) : x.2 < y.2 := by
  obtain ⟨s, z, o, u, hrs, hs, hz, hro, ho, hu, hule, hn, hlast⟩ :=
    first_stamp hw k ⟨i, x, hri, hi, hx⟩
  have he : z = x := ratify_same hw (hc.linked hrs hri hs hi) hz hx
  subst he
  obtain ⟨o', v, hco', hv, hvle, hn'⟩ :=
    valid_origin Net.healthy_closed hw hj (ratified_valid hw hy)
  obtain ⟨S, hSo, hSo', _⟩ :=
    hc.linked hro (hco'.reach_from Net.healthy_closed hrj) ho hco'.last
  obtain ⟨h, hhS, hh, ⟨m, ⟨P, _, rfl⟩, hg⟩, m', ⟨P', hP', rfl⟩, hg'⟩ :=
    quorums_share_honest (net.sound o S hSo) (Net.healthy_closed.few o ho S hSo)
      (hn S hSo) (hn' S hSo')
  have hh := Classical.not_not.mp hh
  have hd := (hu.authentic hg).resolve_left hh.honest
  have hd' := hvle.did _ _ ((hv.authentic hg').resolve_left hh.honest)
  exact hlast h (.step hro ho.honest ⟨S, hSo, hhS⟩) hh P' _ _ hd' hP' ⟨P, hd⟩

/-- In a strongly connected network a later slot has a later time. -/
theorem times_rise {c : N} (hc : net.StronglyConnected c)
    (hw : Reachable net (rule net p) w) {i j : N} (hri : net.Reach c i)
    (hrj : net.Reach c j) (hi : net.Healthy i) (hj : net.Healthy j) {k l : Nat} (hkl : k < l)
    {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify l y)) : x.2 < y.2 := by
  induction l generalizing y with
  | zero => omega
  | succ l ih =>
    rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hkl) with h | rfl
    · obtain ⟨z, hz⟩ := (ratify_facts hw hy).2 l (Nat.lt_succ_self l)
      exact Nat.lt_trans (ih h hz) (times_rise_next hc hw hrj hrj hj hj hz hy)
    · exact times_rise_next hc hw hri hrj hi hj hx hy

/-! ### Democracy, over all steps -/

/-- What a healthy, weakly connected validator ratifies had the support of a majority of the
honest members of one of its own subsets, in view of all changes before it: `q - t` or more of
the supporters are healthy, and each of them had ratified the same as this validator for all
slots below. -/
theorem democracy {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) :
    ∃ b : Ballot N A, b.am = x.1 ∧ b.slot = k ∧ ∃ S ∈ net.view i,
      AtLeast (S.q - S.t) S.members (fun j => net.Healthy j ∧ w.did j (bc b (.support ())) ∧
        ∀ l, l < k → ∃ y, w.did i (ratify l y) ∧ w.did j (ratify l y)) ∧
      AtMost (S.members.length - S.q) S.members
        (fun j => ¬ net.liar j ∧ ¬ w.did j (bc b (.support ()))) ∧
      S.members.length - S.q < S.q - S.t := by
  obtain ⟨o, v, hco, hv, hle, hn⟩ :=
    valid_origin Net.healthy_closed hw hi (ratified_valid hw h)
  obtain ⟨e, m, hte, he, ⟨P, hP, rfl⟩, hd⟩ :=
    Net.healthy_closed.weak_sender hv hco.last (Strong.weak hn)
  obtain ⟨b, hb1, hb2, hacc⟩ := check_accepted hw (hle.did _ _ hd) hP
  have hrun := bc_run hw b
  obtain ⟨o', hcp, hs⟩ := Broadcast.accept_origin Net.healthy_closed hrun he (w := w.pull (bc b)) hacc
  obtain ⟨S, hSi, hSp, _⟩ := hc.linked hi (hco.trans (.link hco.last hte hcp))
  have hsound := net.sound i S hSi
  have hq := hs S hSp
  have key : ∀ j, ¬ net.liar j → (∃ m, m = Broadcast.Msg.echo () ∧ (w.pull (bc b)).got o' j m) →
      w.did j (bc b (.support ())) := by
    rintro j hj ⟨m, rfl, hg⟩
    exact Broadcast.echo_supported hrun ((hrun.authentic hg).resolve_left hj)
  refine ⟨b, hb1, hb2, S, hSi, (hq.split (Net.healthy_closed.few i hi S hSi)).mono ?_,
    hq.rest.mono (fun j _ hj hg => hj.2 (key j hj.1 hg)) (Nat.le_refl _), ?_⟩
  · rintro j hjS ⟨hg, hh⟩
    have hh := Classical.not_not.mp hh
    have hsup := key j hh.honest hg
    refine ⟨hh, hsup, fun l hl => ?_⟩
    obtain ⟨u, _, hule, _, hr⟩ := hw.justified (m := bc b (.support ())) hsup
    obtain ⟨y, hy⟩ := (hr.2 rfl).1 l (by omega)
    obtain ⟨z, hz⟩ := (ratify_facts hw h).2 l hl
    have hl' := hc.linked hi (.link hi ⟨S, hSi, hjS⟩ (.here hh))
    exact ⟨z, hz, ratify_same hw hl' hz (hule.did _ _ hy) ▸ hule.did _ _ hy⟩
  · have := hsound.overlap
    have := hsound.q_le
    omega

/-- The yes of each supporter was given in this very context: the amendment names its slot and
the amendment that this validator has ratified for the slot before. -/
theorem ratified_context {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {k : Nat} {x : A × Nat} (h : w.did i (ratify k x)) :
    p.slotOf x.1 = k ∧ (k = 0 → p.prev x.1 = none) ∧
      ∀ l, k = l + 1 → ∃ y, w.did i (ratify l y) ∧ p.prev x.1 = some y.1 := by
  obtain ⟨b, hb, rfl, S, hS, hsup, _⟩ := democracy hi hc hw h
  rw [← hb]
  obtain ⟨j, hjS, hj, hs, _⟩ := hsup.exists (by have := (net.sound i S hS).alive; omega)
  obtain ⟨u, _, hle, _, hr⟩ := hw.justified (m := bc b (.support ())) hs
  obtain ⟨_, h1, h2, h3, _⟩ := hr.2 rfl
  refine ⟨h1, h2, fun l hl => ?_⟩
  obtain ⟨y, hy, hp⟩ := h3 l hl
  obtain ⟨z, hz⟩ := (ratify_facts hw h).2 l (by omega)
  have he := ratify_same hw (hc.linked hi (.link hi ⟨S, hS, hjS⟩ (.here hj))) hz (hle.did _ _ hy)
  exact ⟨z, hz, he ▸ hp⟩

/-- No replay: a yes counts for one slot only. No amendment is ratified for two slots, also not
by two validators that are linked. -/
theorem no_replay {i j : N} (hi : net.Healthy i) (hci : net.WeaklyConnected i)
    (hj : net.Healthy j) (hcj : net.WeaklyConnected j) (hw : Reachable net (rule net p) w)
    {k l : Nat} {x y : A × Nat} (hx : w.did i (ratify k x)) (hy : w.did j (ratify l y))
    (he : x.1 = y.1) : k = l := by
  rw [← (ratified_context hi hci hw hx).1, he, (ratified_context hj hcj hw hy).1]

/-- Who supported an amendment had the yes of its operator to exactly this amendment, unless it
adds a coin key. -/
theorem supported_with_yes (hw : Reachable net (rule net p) w) {j : N} {b : Ballot N A}
    (h : w.did j (bc b (.support ()))) (hk : ¬ p.isKey b.am) : w.did j (yes b.am) := by
  obtain ⟨u, _, hle, _, hr⟩ := hw.justified h
  obtain ⟨_, _, _, _, _, h1, _⟩ := hr.2 rfl
  exact hle.did _ _ (h1 hk)

/-- The operators decide: a healthy, weakly connected validator ratifies an amendment that does
not add a coin key only if, in one of its own subsets, a majority of the honest members had the
yes of their operators to exactly this amendment: `q - t` or more had it, at most `n - q` had
not, and the first number is the larger one. -/
theorem operators_decide {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    (hw : Reachable net (rule net p) w) {k : Nat} {x : A × Nat} (h : w.did i (ratify k x))
    (hk : ¬ p.isKey x.1) :
    ∃ S ∈ net.view i,
      AtLeast (S.q - S.t) S.members (fun j => net.Healthy j ∧ w.did j (yes x.1)) ∧
      AtMost (S.members.length - S.q) S.members
        (fun j => ¬ net.liar j ∧ ¬ w.did j (yes x.1)) ∧
      S.members.length - S.q < S.q - S.t := by
  obtain ⟨b, hb, _, S, hS, hsup, hrest, hlt⟩ := democracy hi hc hw h
  rw [← hb] at hk ⊢
  exact ⟨S, hS, hsup.mono fun j _ hj => ⟨hj.1, supported_with_yes hw hj.2.1 hk⟩,
    hrest.mono (fun j _ hj => ⟨hj.1, fun hs => hj.2 (supported_with_yes hw hs hk)⟩)
      (Nat.le_refl _), hlt⟩

/-- Behind a coin key that a member of a closed group ratifies stands an ALLOW of a member that it
reaches through the group. -/
theorem key_vouched {G : N → Prop} (hG : net.Closed G) (hw : Reachable net (rule net p) w)
    {i : N} (hi : G i) {k : Nat} {x : A × Nat} (h : w.did i (ratify k x)) (hk : p.isKey x.1) :
    ∃ a, net.Chain G i a ∧ w.did a (allow x.1) := by
  obtain ⟨o, v, hco, hv, hle, hn⟩ := valid_origin hG hw hi (ratified_valid hw h)
  obtain ⟨e, m, hte, he, ⟨P, hP, rfl⟩, hd⟩ := hG.weak_sender hv hco.last (Strong.weak hn)
  obtain ⟨b, hb1, _, hacc⟩ := check_accepted hw (hle.did _ _ hd) hP
  have hrun := bc_run hw b
  obtain ⟨o', hcp, hs⟩ := Broadcast.accept_origin hG hrun he (w := w.pull (bc b)) hacc
  obtain ⟨f, m, htf, hf, rfl, hdf⟩ := hG.weak_sender hrun hcp.last (Strong.weak hs)
  have hsup := Broadcast.echo_supported hrun hdf
  obtain ⟨u, hu, hule, _, hr⟩ := hw.justified (m := bc b (.support ())) hsup
  obtain ⟨_, _, _, _, hallow, _⟩ := hr.2 rfl
  obtain ⟨a, m, hta, ha, rfl, hda⟩ := hG.weak_sender hu hf (hallow (hb1 ▸ hk))
  rw [← hb1]
  exact ⟨a, hco.trans (.link hco.last hte (hcp.trans (.link hcp.last htf (.link hf hta (.here ha))))),
    hule.did _ _ hda⟩

/-- The coin keys (COB-9) follow from the amendments of the slots below. Linked validators that
have ratified all of these have the same ones. -/
theorem same_below (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j)
    {k : Nat} (hi : ∀ l, l < k → ∃ x, w.did i (ratify l x))
    (hj : ∀ l, l < k → ∃ x, w.did j (ratify l x)) {l : Nat} (hl : l < k) (x : A × Nat) :
    w.did i (ratify l x) ↔ w.did j (ratify l x) := by
  obtain ⟨y, hy⟩ := hi l hl
  obtain ⟨z, hz⟩ := hj l hl
  have he := ratify_same hw hij hy hz
  subst he
  exact ⟨fun h => ratify_same hw hij h hz ▸ hz, fun h => ratify_same hw hij hy h ▸ hy⟩

/-! ### Nothing is missing (COB-16) -/

/-- What a validator has checked for the time `T`: in every subset `q` members sent a CHECK
for `T`, and for every pair in them it has ratified an amendment for that slot. -/
def Complete (net : Net N) (i : N) (w : World N (Msg N A K)) (T : Nat) : Prop :=
  Strong (net.view i) (w.got i) fun m =>
    ∃ P, (∀ a k, (a, k) ∈ P → ∃ x, w.did i (ratify k x)) ∧ m = check P T

/-- What is ratified has a time for which there is a CHECK. -/
theorem ratified_step (hw : Reachable net (rule net p) w) {i : N} (hi : net.Healthy i)
    {k : Nat} {x : A × Nat} (h : w.did i (ratify k x)) : p.step ∣ x.2 ∧ p.first ≤ x.2 := by
  obtain ⟨o, v, hco, hv, _, hn⟩ :=
    valid_origin Net.healthy_closed hw hi (ratified_valid hw h)
  obtain ⟨e, m, _, _, ⟨P, _, rfl⟩, hd⟩ :=
    Net.healthy_closed.weak_sender hv hco.last (Strong.weak hn)
  obtain ⟨_, _, _, _, hr⟩ := hv.justified hd
  exact ⟨hr.1, hr.2.1⟩

/-- Proposition 36, with the links that it needs: `i` is linked with `j` and with every healthy
validator that `j` reaches through healthy ones. -/
theorem nothing_missing_of_links {i j : N} (hij : net.Linked i j) (hj : net.Healthy j)
    (hl : ∀ o, net.Chain net.Healthy j o → net.Linked i o)
    {w' : World N (Msg N A K)} (hw : Reachable net (rule net p) w)
    (hw' : Reachable net (rule net p) w') (hle : w.Le w') {k : Nat} {x : A × Nat}
    (hT : Complete net i w x.2) (h : w'.did j (ratify k x)) : w.did i (ratify k x) := by
  obtain ⟨o, v, hco, hv, hvle, hn⟩ :=
    valid_origin Net.healthy_closed hw' hj (ratified_valid hw' h)
  obtain ⟨e, m, m', _, ⟨P, hP, rfl⟩, ⟨Q, hQ, rfl⟩, hd, hd'⟩ := (hl o hco).common hw hv hT hn
  have he := check_once hw' (hle.did _ _ hd) (hvle.did _ _ hd')
  subst he
  obtain ⟨y, hy⟩ := hP _ _ hQ
  exact ratify_same hw' hij (hle.did _ _ hy) h ▸ hy

/-- COB-16: complete up to `Z`, that is, for every multiple of the interval from the first
CHECK up to `Z`. -/
def CompleteUpTo (net : Net N) (p : Params A K) (i : N) (w : World N (Msg N A K)) (Z : Nat) : Prop :=
  ∀ T, p.step ∣ T → p.first ≤ T → T ≤ Z → Complete net i w T

/-- Nothing is missing (proposition 36): a healthy, weakly connected validator that is complete
up to `Z` has ratified every amendment that a healthy validator within its reach ratifies with
a time up to `Z`, now or at any later time. -/
theorem nothing_missing {i : N} (hi : net.Healthy i) (hc : net.WeaklyConnected i)
    {w' : World N (Msg N A K)} (hw : Reachable net (rule net p) w)
    (hw' : Reachable net (rule net p) w') (hle : w.Le w') {Z : Nat}
    (hZ : CompleteUpTo net p i w Z) {j : N} (hj : net.Chain net.Healthy i j) {k : Nat}
    {x : A × Nat} (h : w'.did j (ratify k x)) (hx : x.2 ≤ Z) : w.did i (ratify k x) :=
  nothing_missing_of_links (hc.linked hi hj) hj.last (fun _ ho => hc.linked hi (hj.trans ho))
    hw hw' hle (hZ _ (ratified_step hw' hj.last h).1 (ratified_step hw' hj.last h).2 hx) h

/-! ### Valid values reach all, and agreement (COB-14, COB-15) -/

/-- Free are the decisions of operators and proposers and the ticking of the clock. -/
def due : Msg N A K → Prop
  | yes _ => False
  | allow _ => False
  | bc _ m => Broadcast.due m
  | check _ _ => False
  | _ => True

/-- Proposition 31: in a strongly connected network a valid value of one healthy validator
becomes one of every unblocked validator. -/
theorem valid_reaches_all (r : Run net (rule net p) due) {c : N}
    (hc : net.StronglyConnected c) {i j : N} (hri : net.Reach c i) (hrj : net.Reach c j)
    (hi : net.Healthy i) (hj : net.Unblocked j) {a : A} {k T n : Nat}
    (h : Valid net i ((r.at_ n).got i) a k T) :
    ∃ n', (r.at_ n').did j (val k (.valid (a, T))) := by
  have sends : ∀ b, net.Reach c b → net.Unblocked b →
      ∃ n', (r.at_ n').did b (accept a k T) := by
    intro b hrb hb
    have hweak : ∃ n', Weak (net.view b) ((r.at_ n').got b) (· = accept a k T) := by
      by_cases hib : i = b
      · exact hib ▸ ⟨n, Strong.weak h⟩
      · exact r.strong_gives_weak (hc i b hri hrb hi hb.healthy hib) hb.works h
    obtain ⟨n', hn'⟩ := hweak
    exact r.acts b _ n' trivial hb.works fun m hm _ =>
      .inr (hn'.mono ((r.le hm).got b) fun _ hx => hx)
  obtain ⟨n', hn'⟩ := r.gets_strong hj (p := (· = accept a k T)) fun b htb hb => by
    obtain ⟨m, hd⟩ := sends b (.step hrj hj.healthy.honest htb) hb
    exact ⟨_, m, rfl, hd⟩
  refine r.acts j _ n' trivial hj.works fun m hm _ => ⟨trivial, ?_⟩
  intro x hx
  cases hx
  exact hn'.later (r.le hm)

end CobaltV2.Slots
