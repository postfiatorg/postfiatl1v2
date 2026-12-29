import CobaltV2.Binary

/-!
COB-10: agreement on one of several values (4.4 of the paper), one run.

`V` is the type of values and `K` that of coins. Every validator may get any coin, so no
theorem here rests on it. `rank s A` stands for the digest of `A` and `s`.
-/

namespace CobaltV2.Value

variable {N V K : Type}

inductive Msg (V K : Type)
  /-- `A` becomes one of the validator's valid values. COB-14 decides when. -/
  | valid (A : V)
  | elect (A : V) (r : Nat)
  | finish (A : V) (r : Nat)
  | cont (C : List V) (r : Nat)
  /-- The run of COB-8 that asks whether to stop in round `r`. -/
  | stop (r : Nat) (m : Binary.Msg)
  /-- Step 5: with the coin `s` of round `r`, `A` is the value to go on with. -/
  | next (A : V) (s : K) (r : Nat)
  | init (A : V) (r : Nat)
  | result (A : V) (r : Nat)

open Msg

/-- `values` in round `r`. -/
def values (net : Net N) (i : N) (d : Msg V K → Prop) (g : N → Msg V K → Prop) :
    Nat → V → Prop
  | 0, A => d (valid A)
  | r + 1, A => Strong (net.view i) g (· = init A (r + 1))

/-- A CONT that the validator can check: two values or more, all of them in `values`. -/
def GoodCont (net : Net N) (i : N) (d : Msg V K → Prop) (g : N → Msg V K → Prop) (r : Nat) :
    Prop :=
  ∃ j C, g j (cont C r) ∧ (∃ A B, A ≠ B ∧ A ∈ C ∧ B ∈ C) ∧ ∀ A ∈ C, values net i d g r A

/-- Step 2: enough votes that name something in `values`. -/
def Voted (net : Net N) (i : N) (d : Msg V K → Prop) (g : N → Msg V K → Prop) (r : Nat) :
    Prop :=
  Strong (net.view i) g fun m => ∃ A, values net i d g r A ∧ m = elect A r

def rule (net : Net N) (rank : K → V → Nat) : Rule N (Msg V K) := fun i d g m => match m with
  | valid _ => True
  | elect A r => values net i d g r A ∧ ∀ B, ¬ d (elect B r)
  | finish A r => (∀ B, ¬ d (finish B r)) ∧
      ((Voted net i d g r ∧ ∀ B, values net i d g r B ↔ B = A) ∨
        (d (stop r (.output true)) ∧ Weak (net.view i) g (· = finish A r)))
  | cont C r => (∀ A, A ∈ C ↔ values net i d g r A) ∧
      ((Voted net i d g r ∧ ¬ ∃ A, ∀ B, values net i d g r B ↔ B = A) ∨ GoodCont net i d g r)
  | stop r m => Binary.rule net i (fun x => d (stop r x)) (fun j x => g j (stop r x)) m ∧
      (m = .input true → ∃ A, Strong (net.view i) g (· = finish A r)) ∧
      (m = .input false → GoodCont net i d g r ∧ ∃ C, d (cont C r))
  | next A s r => (∀ B t, ¬ d (next B t r)) ∧ d (stop r (.output false)) ∧
      (∃ C : List V, (∀ B ∈ C, values net i d g r B) ∧
        Strong (net.view i) g fun m => ∃ C', (∀ B, B ∈ C' ↔ B ∈ C) ∧ m = cont C' r) ∧
      values net i d g r A ∧ ∀ B, values net i d g r B → rank s A ≤ rank s B
  | init _ 0 => False
  | init A (r + 1) => (∃ s, d (next A s r)) ∨ Weak (net.view i) g (· = init A (r + 1)) ∨
      (values net i d g r A ∧ ∃ B s, d (next B s r) ∧ rank s A < rank s B)
  /- The last condition carries consistency: the first round with the answer 1 decides, also for
  a validator that has already begun a later round. -/
  | result A r => d (valid A) ∧ Strong (net.view i) g (· = finish A r) ∧
      d (stop r (.output true)) ∧ ∀ r', r' < r → d (stop r' (.output false))

variable {net : Net N} {rank : K → V → Nat} {w : World N (Msg V K)}

theorem finish_once (hw : Reachable net (rule net rank) w) {i : N} {x y : V} {r : Nat}
    (hx : w.did i (finish x r)) (hy : w.did i (finish y r)) : x = y := by
  have h := hw.once (kind := fun m => match m with | finish _ r => some r | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk
      subst hk'
      exact hr.1 _ hd) hx hy rfl rfl
  injection h

/-- The question of each round is a run of COB-8. -/
theorem stop_run (hw : Reachable net (rule net rank) w) (r : Nat) :
    Reachable net (Binary.rule net) (w.pull (stop r)) :=
  hw.pull (stop r) (fun _ _ h => by injection h) fun _ _ _ _ h => h.1

theorem result_facts (hw : Reachable net (rule net rank) w) {i : N} {A : V} {r : Nat}
    (h : w.did i (result A r)) :
    w.did i (valid A) ∧ Strong (net.view i) (w.got i) (· = finish A r) ∧
      w.did i (stop r (.output true)) ∧ ∀ r', r' < r → w.did i (stop r' (.output false)) := by
  obtain ⟨v, _, hle, _, h1, h2, h3, h4⟩ := hw.justified h
  exact ⟨hle.did _ _ h1, h2.later hle, hle.did _ _ h3, fun r' hr => hle.did _ _ (h4 r' hr)⟩

theorem same_round (hw : Reachable net (rule net rank) w) {i j : N} (hij : net.Linked i j)
    {A B : V} {r r' : Nat} (hi : w.did i (result A r)) (hj : w.did j (result B r')) :
    ¬ r < r' := by
  intro hlt
  have h1 := (result_facts hw hi).2.2.1
  have h0 := (result_facts hw hj).2.2.2 r hlt
  have := Binary.consistency (stop_run hw r) hij (x := true) (y := false) h1 h0
  cases this

/-- Consistency (proposition 25): linked validators never get different results. -/
theorem consistency (hw : Reachable net (rule net rank) w) {i j : N} (hij : net.Linked i j)
    {A B : V} {r r' : Nat} (hi : w.did i (result A r)) (hj : w.did j (result B r')) :
    A = B := by
  have h1 := same_round hw hij hi hj
  have h2 := same_round hw hij.symm hj hi
  have he : r = r' := by omega
  subst he
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ :=
    hij.common hw hw (result_facts hw hi).2.1 (result_facts hw hj).2.1
  exact finish_once hw hm hm'

/-- Validity (theorem 30): every result is one of the validator's own valid values. -/
theorem validity (hw : Reachable net (rule net rank) w) {i : N} {A : V} {r : Nat}
    (h : w.did i (result A r)) : w.did i (valid A) :=
  (result_facts hw h).1

theorem elect_once (hw : Reachable net (rule net rank) w) {i : N} {x y : V} {r : Nat}
    (hx : w.did i (elect x r)) (hy : w.did i (elect y r)) : x = y := by
  have h := hw.once (kind := fun m => match m with | elect _ r => some r | _ => none)
    (by
      intro i d g m m' k hr hk hd hk'
      cases m <;> simp at hk
      cases m' <;> simp at hk'
      subst hk
      subst hk'
      exact hr.2 _ hd) hx hy rfl rfl
  injection h

/-- In a strongly connected network all healthy validators send the same FINISH in a round (in
lemma 28). -/
theorem finish_same {c : N} (hc : net.StronglyConnected c)
    (hw : Reachable net (rule net rank) w) {i j : N} (hri : net.Reach c i)
    (hrj : net.Reach c j) (hi : net.Healthy i) (hj : net.Healthy j) {x y : V} {r : Nat}
    (hx : w.did i (finish x r)) (hy : w.did j (finish y r)) : x = y := by
  have origin : ∀ {a : N} {z : V}, net.Reach c a → net.Healthy a → w.did a (finish z r) →
      ∃ o, net.Reach c o ∧ net.Healthy o ∧ Strong (net.view o) (w.got o) (· = elect z r) := by
    intro a z hra ha h
    obtain ⟨o, v, hco, _, hle, _, hv, hone⟩ := Net.healthy_closed.origin
      (Base := fun i d g => Voted net i d g r ∧ ∀ B, values net i d g r B ↔ B = z)
      (fun _ _ _ hr => hr.2.imp_right fun h => h.2) hw ha h
    refine ⟨o, hco.reach_from Net.healthy_closed hra, hco.last, hv.mono (hle.got o) ?_⟩
    rintro m ⟨B, hB, rfl⟩
    rw [(hone B).mp hB]
  obtain ⟨a, hra, ha, hsa⟩ := origin hri hi hx
  obtain ⟨b, hrb, hb, hsb⟩ := origin hrj hj hy
  obtain ⟨h, m, m', _, rfl, rfl, hm, hm'⟩ :=
    (hc.linked hra hrb ha hb).common hw hw hsa hsb
  exact elect_once hw hm hm'

end CobaltV2.Value
