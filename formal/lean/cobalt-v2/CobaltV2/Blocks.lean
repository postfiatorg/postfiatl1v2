import CobaltV2.Slots

/-!
COB-15, COB-17 and COB-21: from ratified amendments into the blocks.

A block has a time `X` and names a time `Z` up to which the changes are known. `W` is the wait
for finding out and `D` the one for installing. How blocks are agreed on is not part of Cobalt.
Only one thing is needed from it: behind every block stands the vote of at least one healthy
validator of the network. Nothing is assumed about which chain a block belongs to, so the
theorems also cover blocks that compete with each other.
-/

namespace CobaltV2.Blocks

open Slots Slots.Msg

variable {N A K : Type}

/-- An amendment with its slot and its time. -/
abbrev Entry (A : Type) := Nat × (A × Nat)

structure Block (A : Type) where
  X : Nat
  Z : Nat
  list : List (Entry A)

/-- Some block of the chain lists it. The newest block stands first. -/
def Listed (C : List (Block A)) (e : Entry A) : Prop := ∃ B ∈ C, e ∈ B.list

/-- When a change takes effect (COB-15). -/
inductive Kind
  /-- A validator or a setting: in the block that lists it. -/
  | atOnce
  /-- A rule switch: from `T + W + D` on. -/
  | later
  /-- A coin key: from the next slot on, not through blocks. See `Slots.same_below`. -/
  | key

/-- The changes in force at the time `X` for somebody who has read the chain `C`. -/
def InForce (kind : A → Kind) (W D : Nat) (C : List (Block A)) (X : Nat) (e : Entry A) : Prop :=
  Listed C e ∧ (kind e.2.1 = .later → e.2.2 + W + D ≤ X)

/-- The block that starts Cobalt (COB-21): it lists nothing, its `Z` is the last multiple of the
interval up to `X - W`, and the first CHECK is for the first multiple after `X`. -/
structure Start (p : Params A K) (W : Nat) (B : Block A) : Prop where
  empty : B.list = []
  multiple : p.step ∣ B.Z
  high : B.Z + W ≤ B.X
  last : B.X < B.Z + W + p.step
  first : B.X < p.first

/-- When a validator votes for the block `B` on top of the chain `C`. -/
structure MayVote (net : Net N) (p : Params A K) (W D : Nat) (i : N) (w : World N (Msg N A K))
    (C : List (Block A)) (B : Block A) : Prop where
  multiple : p.step ∣ B.Z
  rises : ∀ B' ∈ C, B'.Z ≤ B.Z
  low : B.X ≤ B.Z + W + D
  high : B.Z + W ≤ B.X
  /-- Complete up to `Z` (COB-16). Times up to the `Z` of an earlier block need no CHECKs, once
  the validator has ratified everything that the blocks list. -/
  complete : ∀ T, p.step ∣ T → p.first ≤ T → T ≤ B.Z → Complete net i w T ∨
    ((∃ B' ∈ C, T ≤ B'.Z) ∧ ∀ k x, Listed C (k, x) → w.did i (ratify k x))
  /-- It has the same list: what it has ratified up to `Z` and no earlier block lists. -/
  same : ∀ k x, (k, x) ∈ B.list ↔ w.did i (ratify k x) ∧ x.2 ≤ B.Z ∧ ¬ Listed C (k, x)
  /-- In the order of the slots. -/
  order : B.list.Pairwise fun e f => e.1 < f.1

/-- A chain from the start block on, in which a healthy validator within the reach of `c` voted
for every later block. -/
inductive Voted (net : Net N) (p : Params A K) (W D : Nat) (c : N) (w : World N (Msg N A K)) :
    List (Block A) → Prop
  | start {B : Block A} : Start p W B → Voted net p W D c w [B]
  | cons {C : List (Block A)} {B : Block A} (i : N) (v : World N (Msg N A K)) :
      Voted net p W D c w C → net.Reach c i → net.Healthy i →
      Reachable net (rule net p) v → v.Le w → MayVote net p W D i v C B →
      Voted net p W D c w (B :: C)

variable {net : Net N} {p : Params A K} {W D : Nat} {c : N} {w : World N (Msg N A K)}

/-- What is listed was ratified by a healthy voter. -/
theorem listed_ratified {C : List (Block A)} (hC : Voted net p W D c w C)
    {k : Nat} {x : A × Nat} (h : Listed C (k, x)) :
    ∃ i, net.Reach c i ∧ net.Healthy i ∧ w.did i (ratify k x) := by
  induction hC with
  | start hs =>
    obtain ⟨_, hB, he⟩ := h
    rw [List.mem_singleton.mp hB, hs.empty] at he
    cases he
  | cons i v _ hri hi _ hle hvote ih =>
    obtain ⟨B', hB, he⟩ := h
    rcases List.mem_cons.mp hB with rfl | hB
    · exact ⟨i, hri, hi, hle.did _ _ ((hvote.same k x).mp he).1⟩
    · exact ih ⟨B', hB, he⟩

/-- What a chain lists has a time up to the `Z` of a block in it. -/
theorem listed_covered {C : List (Block A)} (hC : Voted net p W D c w C)
    {k : Nat} {x : A × Nat} (h : Listed C (k, x)) : ∃ B ∈ C, x.2 ≤ B.Z := by
  induction hC with
  | start hs =>
    obtain ⟨_, hB, he⟩ := h
    rw [List.mem_singleton.mp hB, hs.empty] at he
    cases he
  | @cons C B i v _ _ _ _ _ hvote ih =>
    obtain ⟨B', hB, he⟩ := h
    rcases List.mem_cons.mp hB with rfl | hB
    · exact ⟨_, List.mem_cons_self .., ((hvote.same k x).mp he).2.1⟩
    · obtain ⟨B1, h1, h2⟩ := ih ⟨B', hB, he⟩
      exact ⟨B1, List.mem_cons_of_mem _ h1, h2⟩

/-- A chain lists everything that ever gets a time up to the `Z` of one of its blocks. "Ever"
includes any time after the block. The argument is by a second reader for the times that need no
CHECKs. -/
theorem covers (hc : net.StronglyConnected c) {C : List (Block A)}
    (hC : Voted net p W D c w C) {w' : World N (Msg N A K)}
    (hw' : Reachable net (rule net p) w') (hle : w.Le w') {j : N}
    (hrj : net.Reach c j) (hj : net.Healthy j) {k : Nat} {x : A × Nat}
    (h : w'.did j (ratify k x)) {B : Block A} (hB : B ∈ C) (hx : x.2 ≤ B.Z) :
    Listed C (k, x) := by
  have ht := ratified_step hw' hj h
  induction hC generalizing B with
  | start hs =>
    rw [List.mem_singleton.mp hB] at hx
    have := hs.first
    have := hs.high
    omega
  | @cons C B0 i v _ hri hi hv hvw hvote ih =>
    have old : ∀ B' ∈ C, x.2 ≤ B'.Z → Listed (B0 :: C) (k, x) := by
      intro B' hB' hx'
      obtain ⟨B1, h1, h2⟩ := ih hB' hx'
      exact ⟨B1, List.mem_cons_of_mem _ h1, h2⟩
    rcases List.mem_cons.mp hB with rfl | hB
    · rcases hvote.complete x.2 ht.1 ht.2 hx with hT | ⟨⟨B', hB', hx'⟩, _⟩
      · have hd : v.did i (ratify k x) :=
          nothing_missing_of_links (hc.linked hri hrj hi hj) hj
            (fun o ho => hc.linked hri (ho.reach_from Net.healthy_closed hrj) hi ho.last)
            hv hw' (hvw.trans hle) hT h
        by_cases hold : Listed C (k, x)
        · obtain ⟨B', hB, he⟩ := hold
          exact ⟨B', List.mem_cons_of_mem _ hB, he⟩
        · exact ⟨_, List.mem_cons_self .., (hvote.same k x).mpr ⟨hd, hx, hold⟩⟩
      · exact old B' hB' hx'
    · exact old B hB hx

/-- No block misses a rule switch that is due: if any healthy validator of a strongly connected
network ever ratifies an amendment with a time `T` and `T + W + D ≤ X`, then the voted block
with the time `X` or a block before it lists the amendment. -/
theorem no_due_change_missed (hc : net.StronglyConnected c) {C : List (Block A)} {B : Block A}
    (hC : Voted net p W D c w (B :: C)) (hB : B.X ≤ B.Z + W + D) {w' : World N (Msg N A K)}
    (hw' : Reachable net (rule net p) w') (hle : w.Le w') {j : N}
    (hrj : net.Reach c j) (hj : net.Healthy j) {k : Nat} {x : A × Nat}
    (h : w'.did j (ratify k x)) (hdue : x.2 + W + D ≤ B.X) : Listed (B :: C) (k, x) :=
  covers hc hC hw' hle hrj hj h (List.mem_cons_self ..) (by omega)

/-- For every voted block the condition on `X` holds, and for the start block if the interval is
not longer than `D`. -/
theorem head_low (hD : p.step ≤ D) {C : List (Block A)} {B : Block A}
    (hC : Voted net p W D c w (B :: C)) : B.X ≤ B.Z + W + D := by
  cases hC with
  | start hs => have := hs.last; omega
  | cons _ _ _ _ _ _ _ hvote => exact hvote.low

theorem head_high {C : List (Block A)} {B : Block A} (hC : Voted net p W D c w (B :: C)) :
    B.Z + W ≤ B.X := by
  cases hC with
  | start hs => exact hs.high
  | cons _ _ _ _ _ _ _ hvote => exact hvote.high

/-- The same rule switches in every block: for two blocks of any two chains, also competing
ones, those in force at a time that neither of the two has passed are the same. -/
theorem same_rules (hD : p.step ≤ D) (hc : net.StronglyConnected c)
    (hw : Reachable net (rule net p) w) {kind : A → Kind}
    {C C' : List (Block A)} {B B' : Block A}
    (hC : Voted net p W D c w (B :: C)) (hC' : Voted net p W D c w (B' :: C'))
    {X : Nat} (hX : X ≤ B.X) (hX' : X ≤ B'.X) {e : Entry A} (he : kind e.2.1 = .later) :
    InForce kind W D (B :: C) X e ↔ InForce kind W D (B' :: C') X e := by
  have key : ∀ {C C' : List (Block A)} {B B' : Block A},
      Voted net p W D c w (B :: C) → Voted net p W D c w (B' :: C') →
      X ≤ B'.X → InForce kind W D (B :: C) X e → InForce kind W D (B' :: C') X e := by
    intro C C' B B' hC hC' hX' h
    obtain ⟨j, hrj, hj, hd⟩ := listed_ratified hC h.1
    exact ⟨no_due_change_missed hc hC' (head_low hD hC') hw (World.Le.refl _) hrj hj hd
      (Nat.le_trans (h.2 he) hX'), h.2⟩
  exact ⟨key hC hC' hX', key hC' hC hX⟩

/-- A slot has one amendment and one time in all blocks, also in competing ones. -/
theorem one_per_slot (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C C' : List (Block A)} (hC : Voted net p W D c w C) (hC' : Voted net p W D c w C')
    {k : Nat} {x y : A × Nat} (hx : Listed C (k, x)) (hy : Listed C' (k, y)) : x = y := by
  obtain ⟨i, hri, hi, hd⟩ := listed_ratified hC hx
  obtain ⟨j, hrj, hj, hd'⟩ := listed_ratified hC' hy
  exact ratify_same hw (hc.linked hri hrj hi hj) hd hd'

/-- If a chain lists the amendment of a slot, it lists those of all slots below. -/
theorem listed_below (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C : List (Block A)} (hC : Voted net p W D c w C) {k l : Nat} {x y : A × Nat}
    (hkl : k < l) {i : N} (hri : net.Reach c i) (hi : net.Healthy i)
    (hx : w.did i (ratify k x)) (hy : Listed C (l, y)) : Listed C (k, x) := by
  obtain ⟨j, hrj, hj, hd⟩ := listed_ratified hC hy
  obtain ⟨B, hB, hyB⟩ := listed_covered hC hy
  have := times_rise hc hw hri hrj hi hj hkl hx hd
  exact covers hc hC hw (World.Le.refl _) hri hi hx hB (by omega)

/-- Amendments of one kind take effect in the order of their slots: once the later one is in
force, the earlier one is too. This is about validators, settings and rule switches. Coin keys
count from the next slot on, see `Slots.same_below`. -/
theorem effect_in_order (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {kind : A → Kind} {C : List (Block A)} (hC : Voted net p W D c w C) {k l X : Nat}
    {x y : A × Nat} (hkl : k < l) (hkind : kind x.1 = kind y.1) {i : N} (hri : net.Reach c i)
    (hi : net.Healthy i) (hx : w.did i (ratify k x)) (hy : InForce kind W D C X (l, y)) :
    InForce kind W D C X (k, x) := by
  refine ⟨listed_below hc hw hC hkl hri hi hx hy.1, fun h => ?_⟩
  obtain ⟨j, hrj, hj, hd⟩ := listed_ratified hC hy.1
  have h1 := times_rise hc hw hri hrj hi hj hkl hx hd
  have h2 := hy.2 (hkind ▸ h)
  simp only at h2 ⊢
  omega

/-- What a block lists has a higher slot than anything that a block before it lists. So nothing
is listed twice. -/
theorem slots_rise (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C : List (Block A)} {B : Block A} (hC : Voted net p W D c w C) {i : N}
    {v : World N (Msg N A K)} (hri : net.Reach c i) (hi : net.Healthy i) (hle : v.Le w)
    (hvote : MayVote net p W D i v C B) {e f : Entry A} (he : Listed C e) (hf : f ∈ B.list) :
    e.1 < f.1 := by
  obtain ⟨k, x⟩ := e
  obtain ⟨l, y⟩ := f
  have hy := (hvote.same l y).mp hf
  have hdy := hle.did _ _ hy.1
  apply Classical.byContradiction
  intro hlt
  apply hy.2.2
  rcases Nat.lt_or_eq_of_le (Nat.le_of_not_lt hlt) with h | h
  · exact listed_below hc hw hC h hri hi hdy he
  · obtain ⟨j, hrj, hj, hd⟩ := listed_ratified hC he
    simp only at h
    subst h
    exact ratify_same hw (hc.linked hrj hri hj hi) hd hdy ▸ he

/-- No change takes effect before `T + W`. -/
theorem not_before_wait {i : N} {C : List (Block A)} {B : Block A}
    (hvote : MayVote net p W D i w C B) {e : Entry A} (he : e ∈ B.list) :
    e.2.2 + W ≤ B.X := by
  have h1 := ((hvote.same e.1 e.2).mp he).2.1
  have h2 := hvote.high
  omega

/-- Everybody healthy who votes for a block has itself ratified everything that the block and
the blocks before it list. -/
theorem voter_knows (hc : net.StronglyConnected c) (hw : Reachable net (rule net p) w)
    {C : List (Block A)} {B : Block A} (hC : Voted net p W D c w C)
    {i : N} {v : World N (Msg N A K)} (hri : net.Reach c i) (hi : net.Healthy i)
    (hv : Reachable net (rule net p) v) (hle : v.Le w) (hvote : MayVote net p W D i v C B)
    {k : Nat} {x : A × Nat} (h : Listed (B :: C) (k, x)) : v.did i (ratify k x) := by
  obtain ⟨B', hB, he⟩ := h
  rcases List.mem_cons.mp hB with rfl | hB
  · exact ((hvote.same k x).mp he).1
  · have hl : Listed C (k, x) := ⟨B', hB, he⟩
    obtain ⟨j, hrj, hj, hd⟩ := listed_ratified hC hl
    obtain ⟨B1, hB1, hx⟩ := listed_covered hC hl
    have ht := ratified_step hw hj hd
    rcases hvote.complete x.2 ht.1 ht.2 (Nat.le_trans hx (hvote.rises B1 hB1)) with hT | ⟨_, hk⟩
    · exact nothing_missing_of_links (hc.linked hri hrj hi hj) hj
        (fun o ho => hc.linked hri (ho.reach_from Net.healthy_closed hrj) hi ho.last)
        hv hw hle hT hd
    · exact hk k x hl

/-- The rules leave a way on, from the start block and from every later one: up to the time
`Z + W + D`, a healthy validator that has ratified what the blocks list may vote for a next block
with the same `Z` and an empty list. For the start block, `head_low` gives such times. -/
theorem can_go_on (hc : net.StronglyConnected c) {C : List (Block A)} {B : Block A}
    (hC : Voted net p W D c w (B :: C)) {i : N} {v : World N (Msg N A K)} (hri : net.Reach c i) (hi : net.Healthy i)
    (hv : Reachable net (rule net p) v) (hle : w.Le v)
    (hknows : ∀ k x, Listed (B :: C) (k, x) → v.did i (ratify k x)) {X : Nat}
    (hX : B.X ≤ X) (hX' : X ≤ B.Z + W + D) :
    MayVote net p W D i v (B :: C) ⟨X, B.Z, []⟩ where
  multiple := by
    cases hC with
    | start hs => exact hs.multiple
    | cons _ _ _ _ _ _ _ hvote => exact hvote.multiple
  rises B' hB' := by
    rcases List.mem_cons.mp hB' with rfl | h
    · exact Nat.le_refl _
    · cases hC with
      | start _ => cases h
      | cons _ _ _ _ _ _ _ hvote => exact hvote.rises B' h
  low := hX'
  high := by
    have := head_high hC
    show B.Z + W ≤ X
    omega
  complete T _ _ hT := .inr ⟨⟨B, List.mem_cons_self .., hT⟩, hknows⟩
  same k x := by
    constructor
    · intro h; cases h
    · rintro ⟨hd, hx, hn⟩
      exact (hn (covers hc hC hv hle hri hi hd (List.mem_cons_self ..) hx)).elim
  order := .nil

/-- Right after the start block there is time for a next block, if the interval is shorter than
`D`. -/
theorem start_leaves_time {B : Block A} (hs : Start p W B) (hD : p.step ≤ D) :
    B.X + 1 ≤ B.Z + W + D := by
  have := hs.last
  omega

end CobaltV2.Blocks
