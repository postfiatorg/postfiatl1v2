import CobaltV2.Support

/-!
COB-8: binary agreement (4.3 of the paper), one run.

The coin is not assumed to be anything: every validator may get any bit in any round, also a
different one from its neighbour. So no theorem here rests on the coin.

A validator that has its result may go on sending. The specification lets it stop. The theorems
hold for both.
-/

namespace CobaltV2.Binary

variable {N : Type}

inductive Msg
  /-- The validator puts in its bit. -/
  | input (v : Bool)
  | init (v : Bool) (r : Nat)
  | aux (v : Bool) (r : Nat)
  | conf (C : Bool → Bool) (r : Nat)
  /-- Step 6 of round `r`: the validator takes the coin `s`, and `v` is its estimate for the
  next round. `both` says whether `values` held both bits. -/
  | next (v s both : Bool) (r : Nat)
  | finish (v : Bool)
  | output (v : Bool)

open Msg

/-- The bits confirmed in round `r` (step 3). -/
def values (net : Net N) (i : N) (g : N → Msg → Prop) (r : Nat) (v : Bool) : Prop :=
  Strong (net.view i) g (· = init v r)

/-- The validator has the estimate `v` in round `r`. -/
def est (d : Msg → Prop) (v : Bool) : Nat → Prop
  | 0 => d (input v)
  | r + 1 => ∃ s both, d (next v s both r)

def rule (net : Net N) : Rule N Msg := fun i d g m => match m with
  | input _ => ∀ u, ¬ d (input u)
  | init v r => est d v r ∨ Weak (net.view i) g (· = init v r)
  | aux v r => values net i g r v ∧ ∀ u, ¬ d (aux u r)
  | conf C r => (∀ v, C v = true ↔ values net i g r v) ∧ (∀ D, ¬ d (conf D r)) ∧
      Strong (net.view i) g fun m => ∃ v, values net i g r v ∧ m = aux v r
  | next v s both r => (∃ C, d (conf C r)) ∧ (∀ u t b, ¬ d (next u t b r)) ∧
      (Strong (net.view i) g fun m =>
        ∃ C, (∀ u, C u = true → values net i g r u) ∧ m = conf C r) ∧
      if both then (∀ u, values net i g r u) ∧ v = s
      else values net i g r v ∧ ¬ values net i g r (!v)
  | finish v => (∀ u, ¬ d (finish u)) ∧
      ((∃ r, d (next v v false r)) ∨ Weak (net.view i) g (· = finish v))
  | output v => Strong (net.view i) g (· = finish v)

variable {net : Net N} {w : World N Msg}

theorem finish_once (hw : Reachable net (rule net) w) {i : N} {x y : Bool}
    (hx : w.did i (finish x)) (hy : w.did i (finish y)) : x = y := by
  have h := hw.once (kind := fun m => match m with | finish _ => some () | _ => none)
    (by
      intro i d g m m' _ hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      exact hr.1 _ hd) hx hy rfl rfl
  injection h

theorem output_strong (hw : Reachable net (rule net) w) {i : N} {x : Bool}
    (h : w.did i (output x)) : Strong (net.view i) (w.got i) (· = finish x) := by
  obtain ⟨v, _, hle, _, hr⟩ := hw.justified h
  exact Strong.later hr hle

/-- Consistency (proposition 11): linked validators never get different results. -/
theorem consistency (hw : Reachable net (rule net) w) {i j : N} (hij : net.Linked i j)
    {x y : Bool} (hx : w.did i (output x)) (hy : w.did j (output y)) : x = y := by
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ :=
    hij.common hw hw (output_strong hw hx) (output_strong hw hy)
  exact finish_once hw hm hm'

theorem est_later {v w : World N Msg} (hle : v.Le w) {i : N} {x : Bool} {r : Nat}
    (h : est (v.did i) x r) : est (w.did i) x r := by
  cases r with
  | zero => exact hle.did _ _ h
  | succ r =>
    obtain ⟨s, b, h⟩ := h
    exact ⟨s, b, hle.did _ _ h⟩

/-- Lemma 12: a bit that a member of a closed group confirms was the estimate of one in the
group, along a chain of trust inside the group. -/
theorem confirmed_from_estimate {G : N → Prop} (hG : net.Closed G)
    (hw : Reachable net (rule net) w) {i : N} (hi : G i) {x : Bool} {r : Nat}
    (h : values net i (w.got i) r x) : ∃ o, net.Chain G i o ∧ est (w.did o) x r := by
  obtain ⟨j, m, ht, hj, rfl, hd⟩ := hG.weak_sender hw hi (Strong.weak h)
  obtain ⟨o, v, hc, _, hle, _, hb⟩ := hG.origin (Base := fun _ d _ => est d x r)
    (fun _ _ _ hr => hr) hw hj hd
  exact ⟨o, .link hi ht hc, est_later hle hb⟩

/-- An estimate was confirmed in the round before. -/
theorem estimate_confirmed (hw : Reachable net (rule net) w) {i : N} {x s b : Bool} {r : Nat}
    (h : w.did i (next x s b r)) :
    values net i (w.got i) r x := by
  obtain ⟨v, _, hle, _, _, _, _, hr⟩ := hw.justified h
  cases b with
  | true => exact Strong.later (hr.1 x) hle
  | false => exact Strong.later hr.1 hle

/-- An estimate of any round goes back to an input inside the group. -/
theorem estimate_from_input {G : N → Prop} (hG : net.Closed G)
    (hw : Reachable net (rule net) w) (r : Nat) {i : N} (hi : G i) {x : Bool}
    (h : est (w.did i) x r) : ∃ o, net.Chain G i o ∧ w.did o (input x) := by
  induction r generalizing i with
  | zero => exact ⟨i, .here hi, h⟩
  | succ r ih =>
    obtain ⟨s, b, h⟩ := h
    obtain ⟨o, hc, ho⟩ := confirmed_from_estimate hG hw hi (estimate_confirmed hw h)
    obtain ⟨o', hc', ho'⟩ := ih hc.last ho
    exact ⟨o', hc.trans hc', ho'⟩

theorem validity_in {G : N → Prop} (hG : net.Closed G) (hw : Reachable net (rule net) w)
    {i : N} (hi : G i) {x : Bool} (h : w.did i (output x)) :
    ∃ o, net.Chain G i o ∧ w.did o (input x) := by
  obtain ⟨j, m, ht, hj, rfl, hd⟩ :=
    hG.weak_sender hw hi (Strong.weak (output_strong hw h))
  obtain ⟨o, v, hc, _, hle, _, r, hb⟩ := hG.origin
    (Base := fun _ d _ => ∃ r, d (next x x false r)) (fun _ _ _ hr => hr.2) hw hj hd
  obtain ⟨o', hc', ho'⟩ := estimate_from_input hG hw (r + 1) hc.last ⟨_, _, hle.did _ _ hb⟩
  exact ⟨o', .link hi ht (hc.trans hc'), ho'⟩

/-- Validity (proposition 22, the strong form): the result of an unblocked validator was put in
by an unblocked one that it reaches through a chain of unblocked ones. -/
theorem validity (hw : Reachable net (rule net) w) {i : N} (hi : net.Unblocked i) {x : Bool}
    (h : w.did i (output x)) : ∃ o, net.Chain net.Unblocked i o ∧ w.did o (input x) :=
  validity_in Net.unblocked_closed hw hi h

/-- The same for a healthy validator, which may have stopped since. -/
theorem validity_healthy (hw : Reachable net (rule net) w) {i : N} (hi : net.Healthy i)
    {x : Bool} (h : w.did i (output x)) :
    ∃ o, net.Chain net.Healthy i o ∧ w.did o (input x) :=
  validity_in Net.healthy_closed hw hi h

/-! ### All healthy validators send the same FINISH -/

/-- What the paper asks of the coin for this: linked validators get the same (4.1). -/
def CoinAgrees (net : Net N) (w : World N Msg) : Prop :=
  ∀ i j, net.Linked i j → ∀ v u s t b b' r, w.did i (next v s b r) → w.did j (next u t b' r) →
    s = t

theorem conf_once (hw : Reachable net (rule net) w) {i : N} {C D : Bool → Bool} {r : Nat}
    (hC : w.did i (conf C r)) (hD : w.did i (conf D r)) : C = D := by
  have h := hw.once (kind := fun m => match m with | conf _ r => some r | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk
      subst hk'
      exact hr.2.1 _ hd) hC hD rfl rfl
  injection h

/-- Lemma 17: linked validators do not leave a round with a single bit each and different
ones. -/
theorem single_same (hw : Reachable net (rule net) w) {i j : N} (hij : net.Linked i j)
    {v u s t : Bool} {r : Nat} (hi : w.did i (next v s false r))
    (hj : w.did j (next u t false r)) : v = u := by
  have single : ∀ {a : N} {x y : Bool}, w.did a (next x y false r) →
      Strong (net.view a) (w.got a) fun m => ∃ C, (∀ z, C z = true → z = x) ∧ m = conf C r := by
    intro a x y h
    obtain ⟨v', _, hle, _, _, _, hs, hx, hnx⟩ := hw.justified h
    refine hs.mono (hle.got a) ?_
    rintro m ⟨C, hC, rfl⟩
    refine ⟨C, fun z hz => ?_, rfl⟩
    cases z <;> cases x <;> first | rfl | exact (hnx (hC _ hz)).elim
  obtain ⟨h, m, m', _, ⟨C, hC, rfl⟩, ⟨D, hD, rfl⟩, hd, hd'⟩ :=
    hij.common hw hw (single hi) (single hj)
  have he := conf_once hw hd hd'
  subst he
  obtain ⟨u', _, _, _, hr⟩ := hw.justified hd
  obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset h)
  obtain ⟨_, _, m, ⟨z, hz, _⟩, _⟩ :=
    (hr.2.2 S hS).exists (by have := (net.sound h S hS).alive; omega)
  have hCz := (hr.1 z).mpr hz
  rw [← hC z hCz, ← hD z hCz]

/-- Lemma 21: once a healthy validator has left a round with the single bit `s` and the coin
`s`, every healthy one has the estimate `s` in all later rounds. -/
theorem locked {c : N} (hc : net.StronglyConnected c) (hw : Reachable net (rule net) w)
    (hcoin : CoinAgrees net w) {i : N} (hri : net.Reach c i) (hi : net.Healthy i) {s : Bool}
    {r : Nat} (h : w.did i (next s s false r)) (e : Nat) :
    ∀ j, net.Reach c j → net.Healthy j → ∀ x, est (w.did j) x (r + 1 + e) → x = s := by
  induction e with
  | zero =>
    rintro j hrj hj x ⟨t, b, hx⟩
    have hij := hc.linked hri hrj hi hj
    cases b with
    | false => exact (single_same hw hij h hx).symm
    | true =>
      obtain ⟨_, _, _, _, _, _, _, _, hxt⟩ := hw.justified hx
      rw [hxt]
      exact (hcoin i j hij _ _ _ _ _ _ _ h hx).symm
  | succ e ih =>
    rintro j hrj hj x ⟨t, b, hx⟩
    obtain ⟨o, hco, ho⟩ :=
      confirmed_from_estimate Net.healthy_closed hw hj (estimate_confirmed hw hx)
    exact ih o (hco.reach_from Net.healthy_closed hrj) hco.last x ho

theorem finish_origin {G : N → Prop} (hG : net.Closed G) (hw : Reachable net (rule net) w)
    {i : N} (hi : G i) {x : Bool} (h : w.did i (finish x)) :
    ∃ o r, net.Chain G i o ∧ w.did o (next x x false r) := by
  obtain ⟨o, v, hc, _, hle, _, r, hb⟩ := hG.origin
    (Base := fun _ d _ => ∃ r, d (next x x false r)) (fun _ _ _ hr => hr.2) hw hi h
  exact ⟨o, r, hc, hle.did _ _ hb⟩

/-- In a strongly connected network all healthy validators send the same FINISH, if linked ones
get the same coins. -/
theorem finish_same {c : N} (hc : net.StronglyConnected c) (hw : Reachable net (rule net) w)
    (hcoin : CoinAgrees net w) {i j : N} (hri : net.Reach c i) (hrj : net.Reach c j)
    (hi : net.Healthy i) (hj : net.Healthy j) {x y : Bool} (hx : w.did i (finish x))
    (hy : w.did j (finish y)) : x = y := by
  obtain ⟨a, r, hca, ha⟩ := finish_origin Net.healthy_closed hw hi hx
  obtain ⟨b, q, hcb, hb⟩ := finish_origin Net.healthy_closed hw hj hy
  have hra := hca.reach_from Net.healthy_closed hri
  have hrb := hcb.reach_from Net.healthy_closed hrj
  rcases Nat.lt_trichotomy r q with h | rfl | h
  · exact (locked hc hw hcoin hra hca.last ha (q - r) b hrb hcb.last y (by
      rw [show r + 1 + (q - r) = q + 1 by omega]
      exact ⟨y, false, hb⟩)).symm
  · exact single_same hw (hc.linked hra hrb hca.last hcb.last) ha hb
  · exact locked hc hw hcoin hrb hcb.last hb (r - q) a hra hca.last x (by
      rw [show q + 1 + (r - q) = r + 1 by omega]
      exact ⟨x, false, ha⟩)

end CobaltV2.Binary
