import CobaltV2.Agreement

/-!
COB-19: the proof of a slot, for validators that are new or were away.

A proof consists of messages that a validator checks with its own view, as if they were late.
Which other messages it has seen before does not matter.
-/

namespace CobaltV2.Slots

variable {N A K : Type}

open Msg

variable {net : Net N} {p : Params N A K} {w : World N (Msg N A K)}

/-- What `i` has received of the question of round `q` in the run for slot `k`. -/
def question (w : World N (Msg N A K)) (k q : Nat) : World N Binary.Msg :=
  (w.pull (val k)).pull (.stop q)

/-- The mail of `i` proves that `x` was ratified for slot `k`, decided in round `r`: strong
support for ACCEPT, for FINISH(0) in the questions before `r`, for FINISH(1) in question `r`, and
for FINISH(`x`, `r`). -/
structure Proof (net : Net N) (w : World N (Msg N A K)) (i : N) (k : Nat) (x : A × Nat)
    (r : Nat) : Prop where
  accept : Valid net i (w.got i) x.1 k x.2
  before : ∀ q, q < r → Strong (net.view i) ((question w k q).got i) (· = .finish false)
  last : Strong (net.view i) ((question w k r).got i) (· = .finish true)
  value : Strong (net.view i) ((w.pull (val k)).got i) (· = .finish x r)

theorem question_run (hw : Reachable net (rule net p) w) (k q : Nat) :
    Reachable net (Binary.rule net) (question w k q) :=
  Value.stop_run (val_run hw k) q

/-- Everybody who has ratified holds a proof. -/
theorem ratified_has_proof (hw : Reachable net (rule net p) w) {i : N} {k : Nat} {x : A × Nat}
    (h : w.did i (ratify k x)) : ∃ r, Proof net w i k x r := by
  obtain ⟨⟨r, hr⟩, _⟩ := ratify_facts hw h
  obtain ⟨_, h2, h3, h4⟩ := Value.result_facts (val_run hw k) hr
  exact ⟨r, ratified_valid hw h,
    fun q hq => Binary.output_strong (question_run hw k q) (h4 q hq),
    Binary.output_strong (question_run hw k r) h3, h2⟩

/-- Two proofs that linked validators hold for a slot are for the same amendment and time,
whoever handed them out and whatever views those had. -/
theorem proofs_agree (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j)
    {k r q : Nat} {x y : A × Nat} (hx : Proof net w i k x r) (hy : Proof net w j k y q) :
    x = y := by
  have never : ∀ {i j : N} {r q : Nat} {x y : A × Nat}, net.Linked i j → Proof net w i k x r →
      Proof net w j k y q → ¬ r < q := by
    intro i j r q x y hij hx hy hlt
    have hq := question_run hw k r
    obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ := hij.common hq hq hx.last (hy.before r hlt)
    cases Binary.finish_once hq hm hm'
  have h1 := never hij hx hy
  have h2 := never hij.symm hy hx
  have he : r = q := by omega
  subst he
  have hv := val_run hw k
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ := hij.common hv hv hx.value hy.value
  exact Value.finish_once hv hm hm'

/-- Whoever holds a proof agrees with every linked validator that has ratified the slot. -/
theorem proof_agrees (hw : Reachable net (rule net p) w) {i j : N} (hij : net.Linked i j)
    {k r : Nat} {x y : A × Nat} (hx : Proof net w i k x r) (hy : w.did j (ratify k y)) :
    x = y := by
  obtain ⟨q, hq⟩ := ratified_has_proof hw hy
  exact proofs_agree hw hij hx hq

theorem Proof.later {w' : World N (Msg N A K)} (hle : w.Le w') {i : N} {k r : Nat}
    {x : A × Nat} (h : Proof net w i k x r) : Proof net w' i k x r where
  accept := h.accept.later hle
  before q hq := (h.before q hq).mono (fun j _ => hle.got i j _) fun _ hm => hm
  last := h.last.mono (fun j _ => hle.got i j _) fun _ hm => hm
  value := h.value.mono (fun j _ => hle.got i j _) fun _ hm => hm

/-- A proof is enough: an honest validator that has ratified all slots below may go through the
rules with it, without having taken part in the slot, and ratifies what the proof says. -/
theorem proof_suffices (hw : Reachable net (rule net p) w) {i : N} (hi : ¬ net.liar i)
    {k r : Nat} {x : A × Nat} (h : Proof net w i k x r)
    (hbelow : ∀ l, l < k → ∃ y, w.did i (ratify l y)) (hnone : ∀ y, ¬ w.did i (ratify k y)) :
    ∃ w', Reachable net (rule net p) w' ∧ w.Le w' ∧ w'.did i (ratify k x) := by
  -- Worlds in which nothing else has happened than steps of the run for slot `k`.
  have go : ∀ {v : World N (Msg N A K)}, Reachable net (rule net p) v → w.Le v →
      (∀ y, ¬ v.did i (ratify k y)) → ∀ m : Value.Msg (A × Nat) K,
      rule net p i (v.did i) (v.got i) (val k m) →
      ∃ v', Reachable net (rule net p) v' ∧ v.Le v' ∧ v'.did i (val k m) ∧
        ∀ y, ¬ v'.did i (ratify k y) := by
    intro v hv _ hn m hr
    refine ⟨_, .step hv (.act i (val k m) hi hr), (Step.act i (val k m) hi hr).le,
      .inr ⟨rfl, rfl⟩, ?_⟩
    rintro y (hy | ⟨_, hy⟩)
    · exact hn y hy
    · cases hy
  obtain ⟨w1, hw1, hle1, hvalid, hn1⟩ := go hw (World.Le.refl _) hnone (.valid x)
    ⟨trivial, fun y hy => by cases hy; exact h.accept⟩
  have answers : ∀ n, n ≤ r → ∃ v, Reachable net (rule net p) v ∧ w1.Le v ∧
      (∀ q, q < n → v.did i (val k (.stop q (.output false)))) ∧
      ∀ y, ¬ v.did i (ratify k y) := by
    intro n
    induction n with
    | zero => exact fun _ => ⟨w1, hw1, World.Le.refl _, fun _ hq => by omega, hn1⟩
    | succ n ih =>
      intro hn
      obtain ⟨v, hv, hle, hq, hno⟩ := ih (by omega)
      obtain ⟨v', hv', hle', hd, hno'⟩ := go hv (hle1.trans hle) hno (.stop n (.output false))
        ⟨⟨(h.later (hle1.trans hle)).before n (by omega), (by intro e; cases e),
          (by intro e; cases e)⟩, by intro y hy; cases hy⟩
      refine ⟨v', hv', hle.trans hle', fun q hqn => ?_, hno'⟩
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hqn) with h' | rfl
      · exact hle'.did _ _ (hq q h')
      · exact hd
  obtain ⟨w2, hw2, hle2, hno, hn2⟩ := answers r (Nat.le_refl _)
  have hle02 := hle1.trans hle2
  obtain ⟨w3, hw3, hle3, hyes, hn3⟩ := go hw2 hle02 hn2 (.stop r (.output true))
    ⟨⟨(h.later hle02).last, (by intro e; cases e), (by intro e; cases e)⟩,
      by intro y hy; cases hy⟩
  have hle03 := hle02.trans hle3
  obtain ⟨w4, hw4, hle4, hres, hn4⟩ := go hw3 hle03 hn3 (.result x r)
    ⟨⟨(hle2.trans hle3).did _ _ hvalid, (h.later hle03).value, hyes,
      fun q hq => hle3.did _ _ (hno q hq)⟩, by intro y hy; cases hy⟩
  have hle04 := hle03.trans hle4
  have hr : rule net p i (w4.did i) (w4.got i) (ratify k x) :=
    ⟨⟨r, hres⟩, hn4, fun l hl => (hbelow l hl).imp fun _ => hle04.did _ _⟩
  exact ⟨_, .step hw4 (.act i (ratify k x) hi hr),
    hle04.trans (Step.act i (ratify k x) hi hr).le, .inr ⟨rfl, rfl⟩⟩

/-- The steps in which a validator uses a coin. -/
def IsCoinStep : Msg N A K → Prop
  | val _ (.stop _ (.next ..)) => True
  | val _ (.next ..) => True
  | _ => False

/-- Who can hand out a proof. In a strongly connected network, a healthy working validator that
has ratified has in the end itself sent every message of its proof, provided that linked
validators get the same coins. Without "healthy" this is false: a validator that was misled may
have sent another FINISH, and it sends only one. -/
theorem ratifier_signs {due' : Msg N A K → Prop}
    (hdue : ∀ m, due m → ¬ IsCoinStep m → due' m) (r : Run net (rule net p) due') {c : N} (hc : net.StronglyConnected c)
    (hcoin : ∀ n k q, Binary.CoinAgrees net (question (r.at_ n) k q)) {i : N}
    (hri : net.Reach c i) (hi : net.Healthy i) (hiw : net.works i) {k n : Nat} {x : A × Nat}
    (h : (r.at_ n).did i (ratify k x)) :
    ∃ s, Proof net (r.at_ n) i k x s ∧ (∃ n', (r.at_ n').did i (accept x.1 k x.2)) ∧
      (∀ q, q < s → ∃ n', (r.at_ n').did i (val k (.stop q (.finish false)))) ∧
      (∃ n', (r.at_ n').did i (val k (.stop s (.finish true)))) ∧
      ∃ n', (r.at_ n').did i (val k (.finish x s)) := by
  obtain ⟨s, hp⟩ := ratified_has_proof (r.reachable n) h
  obtain ⟨⟨s', hs'⟩, _⟩ := ratify_facts (r.reachable n) h
  have bit : ∀ (q : Nat) (v : Bool),
      Strong (net.view i) ((question (r.at_ n) k q).got i) (· = .finish v) →
      ∃ n', (r.at_ n').did i (val k (.stop q (.finish v))) := by
    intro q v hs
    refine r.acts i _ n (hdue _ trivial id) hiw fun m hm hnot => ?_
    have hq := question_run (r.reachable m) k q
    have hs' : Strong (net.view i) ((question (r.at_ m) k q).got i) (· = .finish v) :=
      hs.mono (fun j _ => (r.le hm).got i j _) fun _ h => h
    obtain ⟨b, _, htb, hb, rfl, hd⟩ :=
      Net.healthy_closed.weak_sender hq hi (Strong.weak hs')
    exact ⟨⟨⟨fun u hu => hnot (Binary.finish_same hc hq (hcoin m k q)
        (.step hri hi.honest htb) hri hb hi hd hu ▸ hu), .inr (Strong.weak hs')⟩,
      (by intro e; cases e), (by intro e; cases e)⟩, by intro y hy; cases hy⟩
  refine ⟨s, hp, ?_, fun q hq => bit q false (hp.before q hq), bit s true hp.last, ?_⟩
  · exact r.acts i _ n (hdue _ trivial id) hiw fun m hm _ => .inr (Strong.weak (hp.accept.later (r.le hm)))
  · have hyes : ∃ n', (r.at_ n').did i (val k (.stop s (.output true))) := by
      refine r.acts i _ n (hdue _ trivial id) hiw fun m hm _ =>
        ⟨⟨(hp.later (r.le hm)).last, (by intro e; cases e), (by intro e; cases e)⟩,
          by intro y hy; cases hy⟩
    obtain ⟨n1, h1⟩ := hyes
    refine r.acts i _ (max n n1) (hdue _ trivial id) hiw fun m hm hnot => ?_
    have hv := val_run (r.reachable m) k
    have hs' := (hp.later (r.le (by omega : n ≤ m))).value
    obtain ⟨b, _, htb, hb, rfl, hd⟩ :=
      Net.healthy_closed.weak_sender hv hi (Strong.weak hs')
    exact ⟨⟨fun u hu => hnot (Value.finish_same hc hv (.step hri hi.honest htb) hri hb hi hd hu
        ▸ hu), .inr ⟨(r.le (by omega : n1 ≤ m)).did _ _ h1, Strong.weak hs'⟩⟩,
      by intro y hy; cases hy⟩

end CobaltV2.Slots
