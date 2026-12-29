import CobaltV2.Blocks
import CobaltV2.Proofs

/-!
One complete way through all rules with six validators, one of which lies: from a proposal to an
amendment in force in a block. All six trust the subset of all six, with `t = 1` and `q = 5`, as
in COB-21. Validator 5 lies. Its messages arrive before all others, and it tells validator 0
something else than validator 1, and also contradicts itself.

This shows that the rules do not contradict each other, and that they lead to a result against a
liar with quorums that are not trivial.
-/

namespace CobaltV2.Example

open Slots Slots.Msg

/-- Two amendments: `false` is the one that the honest ones want, `true` that of the liar. -/
abbrev M := Slots.Msg (Fin 6) Bool Unit

def everybody : List (Fin 6) := [0, 1, 2, 3, 4, 5]

def S : Sub (Fin 6) := ⟨everybody, 1, 5⟩

def net : Net (Fin 6) where
  view _ := [S]
  liar i := i = 5
  works i := i ≠ 5
  some_subset _ := by simp
  sound _ T hT := by
    simp only [List.mem_singleton] at hT
    subst hT
    constructor <;> decide
  honest_of_works _ h := h

theorem one_liar {P : Fin 6 → Prop} (h : ∀ i, P i → i = 5) : AtMost 1 S.members P := by
  intro l hn hm
  match l, hn, hm with
  | [], _, _ => simp
  | [_], _, _ => simp
  | a :: b :: _, hn, hm =>
    have ha := h a (hm a (by simp)).2
    have hb := h b (hm b (by simp)).2
    simp [ha, hb] at hn

theorem healthy {i : Fin 6} (hi : i ≠ 5) : net.Healthy i := by
  have h : ∀ i, net.Unhealthy i → i = 5 := by
    intro i hi
    induction hi with
    | liar h => exact h
    | misled T l hT hn hm _ hlt ih =>
      simp only [net, List.mem_singleton] at hT
      subst hT
      have h1 := one_liar (P := fun i => i = 5) (fun _ h => h) l hn fun x hx => ⟨hm x hx, ih x hx⟩
      have h2 : S.spare = 1 := by decide
      omega
  exact fun hu => hi (h i hu)

theorem mem_everybody (i : Fin 6) : i ∈ everybody := by
  revert i; decide

theorem trusts (i j : Fin 6) : net.Trusts i j := ⟨S, by simp [net], mem_everybody j⟩

/-- The network is strongly connected, so the theorems about such networks apply to it. -/
theorem strongly_connected (c : Fin 6) : net.StronglyConnected c := by
  intro i j _ _ _ _ _
  refine ⟨S, by simp [net], by simp [net], one_liar fun _ h => h, ?_, by decide⟩
  exact ⟨[0, 1, 2, 3, 4], by decide,
    fun j hj => ⟨mem_everybody j, by rintro rfl; revert hj; decide⟩, by decide⟩

def params : Params (Fin 6) Bool Unit where
  rank _ _ := 0
  step := 15
  first := 15
  slotOf _ := 0
  prev _ := none
  change _ := .other
  keys := [(0, 1)]

abbrev R := Slots.rule net params

/-- The honest proposal: validator 0 proposes `false` for slot 0. It gets the time 15. -/
def b : Ballot (Fin 6) Bool := ⟨0, false, 0⟩

def x : Bool × Nat := (false, 15)

/-- The liar's own proposal, which it shows to validators 0 and 1 only. -/
def evil : Ballot (Fin 6) Bool := ⟨5, true, 0⟩

/-- What the liar makes arrive, and at whom. -/
def lies : List (Fin 6 × M) := [
  (0, bc evil (.init ())), (1, bc evil (.init ())),
  (0, bc evil (.ready ())), (2, bc evil (.echo ())),
  (0, check [(true, 0)] 15), (1, check [] 15), (2, check [(false, 0), (true, 7)] 15),
  (0, accept true 0 15), (1, accept false 0 30),
  (0, val 0 (.elect (true, 15) 0)), (1, val 0 (.elect x 0)),
  (0, val 0 (.finish (true, 15) 0)), (0, val 0 (.finish x 0)),
  (3, val 0 (.cont [x, (true, 15)] 0)),
  (0, val 0 (.stop 0 (.init false 0))), (1, val 0 (.stop 0 (.init true 0))),
  (0, val 0 (.stop 0 (.aux false 0))), (1, val 0 (.stop 0 (.conf (fun _ => true) 0))),
  (0, val 0 (.stop 0 (.finish false))), (1, val 0 (.stop 0 (.finish true)))]

/-- Who sends a message: every honest validator, but the INIT only its proposer. -/
def Sends (m : M) (i : Fin 6) : Prop := i ≠ 5 ∧ (m = bc b (.init ()) → i = 0)

/-- The honest validators have done all of `l`, and all of it has arrived at everybody, after
what the liar sent. -/
def world (l : List M) : World (Fin 6) M where
  did i m := Sends m i ∧ m ∈ l
  got i j m := (Sends m j ∧ m ∈ l) ∨ (j = 5 ∧ (i, m) ∈ lies)

/-! ### Many steps at once -/

theorem all_act {w : World (Fin 6) M} (m : M) (L : List (Fin 6)) (hn : L.Nodup)
    (hw : Reachable net R w)
    (hr : ∀ i ∈ L, ¬ net.liar i ∧ R i (w.did i) (w.got i) m) :
    Reachable net R ⟨fun i y => w.did i y ∨ (i ∈ L ∧ y = m), w.got⟩ := by
  induction L with
  | nil =>
    have : (⟨fun i y => w.did i y ∨ (i ∈ ([] : List (Fin 6)) ∧ y = m), w.got⟩ : World _ _) = w := by
      simp
    exact this.symm ▸ hw
  | cons a L ih =>
    have ha := List.nodup_cons.mp hn
    have h := ih ha.2 fun i hi => hr i (List.mem_cons_of_mem _ hi)
    obtain ⟨hl, hra⟩ := hr a (List.mem_cons_self ..)
    have hsame : (fun y => w.did a y ∨ (a ∈ L ∧ y = m)) = w.did a := by
      funext y; simp [ha.1]
    have h' := Reachable.step h (Step.act a m hl (by
      show R a (fun y => w.did a y ∨ (a ∈ L ∧ y = m)) (w.got a) m
      rw [hsame]; exact hra))
    refine cast (congrArg (Reachable net R) ?_) h'
    simp only [World.act, World.mk.injEq, and_true]
    funext i y
    refine propext ⟨?_, ?_⟩
    · rintro ((h | ⟨h, e⟩) | ⟨rfl, e⟩)
      · exact .inl h
      · exact .inr ⟨List.mem_cons_of_mem _ h, e⟩
      · exact .inr ⟨List.mem_cons_self .., e⟩
    · rintro (h | ⟨h, e⟩)
      · exact .inl (.inl h)
      · rcases List.mem_cons.mp h with rfl | h
        · exact .inr ⟨rfl, e⟩
        · exact .inl (.inr ⟨h, e⟩)

theorem all_arrive {w : World (Fin 6) M} (L : List (Fin 6 × Fin 6 × M))
    (hw : Reachable net R w) (hs : ∀ e ∈ L, net.liar e.2.1 ∨ w.did e.2.1 e.2.2) :
    Reachable net R ⟨w.did, fun i j y => w.got i j y ∨ (i, j, y) ∈ L⟩ := by
  induction L with
  | nil =>
    have : (⟨w.did, fun i j y => w.got i j y ∨ (i, j, y) ∈ ([] : List _)⟩ : World _ _) = w := by
      simp
    exact this.symm ▸ hw
  | cons e L ih =>
    have h := ih fun e he => hs e (List.mem_cons_of_mem _ he)
    have h' := Reachable.step h (Step.deliver e.1 e.2.1 e.2.2 (hs e (List.mem_cons_self ..)))
    refine cast (congrArg (Reachable net R) ?_) h'
    simp only [World.deliver, World.mk.injEq, true_and]
    funext i j y
    refine propext ⟨?_, ?_⟩
    · rintro ((h | h) | ⟨rfl, rfl, rfl⟩)
      · exact .inl h
      · exact .inr (List.mem_cons_of_mem _ h)
      · exact .inr (List.mem_cons_self ..)
    · rintro (h | h)
      · exact .inl (.inl h)
      · rcases List.mem_cons.mp h with rfl | h
        · exact .inr ⟨rfl, rfl, rfl⟩
        · exact .inl (.inr h)

theorem begin_with_lies : Reachable net R (world []) := by
  have h := all_arrive (w := World.start) (lies.map fun e => (e.1, 5, e.2)) .start (by
    intro e he
    obtain ⟨a, _, rfl⟩ := List.mem_map.mp he
    exact .inl rfl)
  refine cast (congrArg (Reachable net R) ?_) h
  simp only [world, World.start, World.mk.injEq]
  constructor
  · funext i y; simp
  · funext i j y
    refine propext ⟨?_, ?_⟩
    · rintro (h | h)
      · exact h.elim
      · obtain ⟨a, ha, he⟩ := List.mem_map.mp h
        cases he
        exact .inr ⟨rfl, ha⟩
    · rintro (h | ⟨rfl, h⟩)
      · simp at h
      · exact .inr (List.mem_map.mpr ⟨(i, y), h, rfl⟩)

/-- Everybody who sends `m` does so, and then it arrives everywhere. -/
theorem do_step {l : List M} (h : Reachable net R (world l)) (m : M)
    (hr : ∀ i, Sends m i → R i ((world l).did i) ((world l).got i) m) :
    Reachable net R (world (m :: l)) := by
  classical
  let L := everybody.filter fun i => decide (Sends m i)
  have hL : ∀ i, i ∈ L ↔ Sends m i := by
    intro i
    simp [L, mem_everybody]
  have h1 := all_act m L (nodup_filter (by decide) _) h fun i hi =>
    ⟨((hL i).mp hi).1, hr i ((hL i).mp hi)⟩
  have h2 := all_arrive (everybody.flatMap fun i => L.map fun j => (i, j, m)) h1 (by
    intro e he
    obtain ⟨i, _, he⟩ := List.mem_flatMap.mp he
    obtain ⟨j, hj, rfl⟩ := List.mem_map.mp he
    exact .inr (.inr ⟨hj, rfl⟩))
  refine cast (congrArg (Reachable net R) ?_) h2
  simp only [world, World.mk.injEq]
  constructor
  · funext i y
    refine propext ⟨?_, ?_⟩
    · rintro (⟨h, h'⟩ | ⟨h, rfl⟩)
      · exact ⟨h, List.mem_cons_of_mem _ h'⟩
      · exact ⟨(hL i).mp h, List.mem_cons_self ..⟩
    · rintro ⟨h, h'⟩
      rcases List.mem_cons.mp h' with rfl | h'
      · exact .inr ⟨(hL i).mpr h, rfl⟩
      · exact .inl ⟨h, h'⟩
  · funext i j y
    refine propext ⟨?_, ?_⟩
    · rintro ((⟨h, h'⟩ | h) | h)
      · exact .inl ⟨h, List.mem_cons_of_mem _ h'⟩
      · exact .inr h
      · obtain ⟨a, _, h⟩ := List.mem_flatMap.mp h
        obtain ⟨c, hc, he⟩ := List.mem_map.mp h
        cases he
        exact .inl ⟨(hL _).mp hc, List.mem_cons_self ..⟩
    · rintro (⟨h, h'⟩ | h)
      · rcases List.mem_cons.mp h' with rfl | h'
        · exact .inr (List.mem_flatMap.mpr ⟨i, mem_everybody i,
            List.mem_map.mpr ⟨j, (hL j).mpr h, rfl⟩⟩)
        · exact .inl (.inl ⟨h, h'⟩)
      · exact .inl (.inr h)

/-! ### Support -/

/-- What all honest ones sent has strong support, whatever the liar does. -/
theorem all_sent {M' : Type} {f : M' → M} {l : List M} {p : M' → Prop} (i : Fin 6) (m : M')
    (hp : p m) (hm : f m ∈ l) (hi : f m ≠ bc b (.init ())) :
    Strong (net.view i) (fun j y => (world l).got i j (f y)) p := by
  intro T hT
  simp only [net, List.mem_singleton] at hT
  subst hT
  refine ⟨[0, 1, 2, 3, 4], by decide, fun j hj => ⟨mem_everybody j, m, hp, .inl ⟨⟨?_, ?_⟩, hm⟩⟩,
    by decide⟩
  · rintro rfl; revert hj; decide
  · exact fun h => (hi h).elim

/-- What no honest one sent does not have strong support, whatever the liar does. -/
theorem none_sent {M' : Type} {f : M' → M} {l : List M} {p : M' → Prop} (i : Fin 6)
    (h : ∀ m, p m → f m ∉ l) :
    ¬ Strong (net.view i) (fun j y => (world l).got i j (f y)) p := by
  intro hs
  obtain ⟨j, _, ⟨m, hp, hg⟩, hj⟩ :=
    ((hs S (by simp [net])).split (one_liar (P := (· = 5)) fun _ h => h)).exists (by decide)
  rcases hg with hg | hg
  · exact h m hp hg.2
  · exact hj hg.1

/-! ### The way through -/

/-- All steps of the honest validators, the last one first. -/
def steps : List M := [
  ratify 0 x,
  val 0 (.result x 0),
  val 0 (.stop 0 (.output true)),
  val 0 (.stop 0 (.finish true)),
  val 0 (.stop 0 (.next true true false 0)),
  val 0 (.stop 0 (.conf id 0)),
  val 0 (.stop 0 (.aux true 0)),
  val 0 (.stop 0 (.init true 0)),
  val 0 (.stop 0 (.input true)),
  val 0 (.finish x 0),
  val 0 (.elect x 0),
  val 0 (.valid x),
  accept false 0 15,
  check [(false, 0)] 15,
  bc b (.accept ()),
  bc b (.ready ()),
  bc b (.echo ()),
  bc b (.init ()),
  bc b (.support ()),
  yes false]

theorem did_iff {l : List M} {i : Fin 6} {m : M} (hi : i ≠ 5) (hm : m ≠ bc b (.init ())) :
    (world l).did i m ↔ m ∈ l :=
  ⟨fun h => h.2, fun h => ⟨⟨hi, fun e => (hm e).elim⟩, h⟩⟩

theorem not_did {l : List M} {i : Fin 6} {m : M} (h : m ∉ l) : ¬ (world l).did i m :=
  fun hd => h hd.2

theorem all_steps : Reachable net R (world steps) := by
  have h := begin_with_lies
  have h := do_step h (yes false) fun _ _ => trivial
  have h := do_step h (bc b (.support ())) fun i hi => ⟨trivial, fun _ =>
    ⟨fun l hl => by simp [b] at hl, rfl, fun _ => rfl, fun l hl => by simp [b] at hl,
      ⟨_, ⟨fun _ => x, fun l hl => by simp [b] at hl, rfl⟩, (by intro _ _ h; cases h),
        (by intro _ _ h; cases h)⟩,
      fun _ => (did_iff hi.1 (by simp)).mpr (by simp [b]),
      fun y hy => (not_did (by simp) hy).elim⟩⟩
  have h := do_step h (bc b (.init ())) fun i hi =>
    ⟨⟨hi.2 rfl, fun _ => not_did (by simp)⟩, (by intro e; cases e)⟩
  have h := do_step h (bc b (.echo ())) fun i hi =>
    ⟨⟨(did_iff hi.1 (by simp)).mpr (by simp), fun _ => not_did (by simp),
      .inl (.inl ⟨⟨by simp [b], fun _ => rfl⟩, by simp⟩)⟩, (by intro e; cases e)⟩
  have h := do_step h (bc b (.ready ())) fun i _ =>
    ⟨⟨fun _ => not_did (by simp), .inl (all_sent i _ rfl (by simp) (by simp))⟩,
      (by intro e; cases e)⟩
  have h := do_step h (bc b (.accept ())) fun i _ =>
    ⟨all_sent i _ rfl (by simp) (by simp), (by intro e; cases e)⟩
  have h := do_step h (check [(false, 0)] 15) fun i hi =>
    ⟨by simp [params], by simp [params], fun _ _ hd => (not_did (by simp) hd).elim, fun a k => by
      constructor
      · intro hk
        simp only [List.mem_singleton, Prod.mk.injEq] at hk
        obtain ⟨rfl, rfl⟩ := hk
        exact ⟨⟨b, rfl, rfl, (did_iff hi.1 (by simp)).mpr (by simp)⟩,
          fun a T => none_sent (f := id) i (by rintro m rfl; simp)⟩
      · rintro ⟨⟨b', rfl, rfl, hb⟩, _⟩
        have hb := hb.2
        simp at hb
        simp [hb, b]⟩
  have h := do_step h (accept false 0 15) fun i _ =>
    .inl (all_sent (f := id) i _ ⟨_, List.mem_singleton.mpr rfl, rfl⟩ (by simp) (by simp))
  have h := do_step h (val 0 (.valid x)) fun i _ => ⟨trivial, fun y hy => by
    cases hy
    exact all_sent (f := id) i _ rfl (by simp [x]) (by simp)⟩
  have h := do_step h (val 0 (.elect x 0)) fun i hi =>
    ⟨⟨(did_iff hi.1 (by simp)).mpr (by simp), fun _ => not_did (by simp)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.finish x 0)) fun i hi =>
    ⟨⟨fun _ => not_did (by simp), .inl
      ⟨all_sent i _ ⟨x, (did_iff hi.1 (by simp)).mpr (by simp), rfl⟩ (by simp) (by simp),
        fun B => ⟨fun hB => by have := hB.2; simpa using this, fun hB => by
          subst hB; exact (did_iff hi.1 (by simp)).mpr (by simp)⟩⟩⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.input true))) fun i _ =>
    ⟨⟨fun _ => not_did (by simp), fun _ => ⟨x, all_sent i _ rfl (by simp) (by simp)⟩,
      (by intro e; cases e)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.init true 0))) fun i hi =>
    ⟨⟨.inl ((did_iff hi.1 (by simp)).mpr (by simp)), (by intro e; cases e), (by intro e; cases e)⟩,
      (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.aux true 0))) fun i _ =>
    ⟨⟨⟨all_sent i _ rfl (by simp) (by simp), fun _ => not_did (by simp)⟩,
      (by intro e; cases e), (by intro e; cases e)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.conf id 0))) fun i _ =>
    ⟨⟨⟨fun v => by
        cases v
        · exact ⟨fun h => (by cases h), fun h => (none_sent i (by rintro m rfl; simp) h).elim⟩
        · exact ⟨fun _ => all_sent i _ rfl (by simp) (by simp), fun _ => rfl⟩,
      fun _ => not_did (by simp),
      all_sent i _ ⟨true, all_sent i _ rfl (by simp) (by simp), rfl⟩ (by simp) (by simp)⟩,
      (by intro e; cases e), (by intro e; cases e)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.next true true false 0))) fun i hi =>
    ⟨⟨⟨⟨id, (did_iff hi.1 (by simp)).mpr (by simp)⟩, fun _ _ _ => not_did (by simp),
      all_sent i _ ⟨id, fun u hu => by
        cases u
        · cases hu
        · exact all_sent i _ rfl (by simp) (by simp), rfl⟩ (by simp) (by simp),
      by
        rw [if_neg (by simp)]
        exact ⟨all_sent i _ rfl (by simp) (by simp), none_sent i (by rintro m rfl; simp)⟩⟩,
      (by intro e; cases e), (by intro e; cases e)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.finish true))) fun i hi =>
    ⟨⟨⟨fun _ => not_did (by simp), .inl ⟨0, (did_iff hi.1 (by simp)).mpr (by simp)⟩⟩,
      (by intro e; cases e), (by intro e; cases e)⟩, (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.stop 0 (.output true))) fun i _ =>
    ⟨⟨all_sent i _ rfl (by simp) (by simp), (by intro e; cases e), (by intro e; cases e)⟩,
      (by intro y hy; cases hy)⟩
  have h := do_step h (val 0 (.result x 0)) fun i hi =>
    ⟨⟨(did_iff hi.1 (by simp)).mpr (by simp), all_sent i _ rfl (by simp) (by simp),
      (did_iff hi.1 (by simp)).mpr (by simp), fun _ hr => by omega⟩, (by intro y hy; cases hy)⟩
  exact do_step h (ratify 0 x) fun i hi =>
    ⟨⟨0, (did_iff hi.1 (by simp)).mpr (by simp)⟩, fun _ => not_did (by simp), fun _ hl => by omega⟩

/-- All five honest validators have ratified the amendment. -/
theorem all_ratify {i : Fin 6} (hi : i ≠ 5) : (world steps).did i (ratify 0 x) :=
  (did_iff hi (by simp)).mpr (by simp [steps])

/-- `W = 2` and `D = 15`. The start block has the time 2, so the first CHECK is for 15. -/
def start : Blocks.Block Bool := ⟨2, 0, []⟩

/-- A block with the time 32 lists the amendment and applies it. -/
def block : Blocks.Block Bool := ⟨32, 15, [(0, x)]⟩

/-- Every honest validator may vote for the block, so it can get a quorum of five. -/
theorem all_may_vote {i : Fin 6} (hi : i ≠ 5) :
    Blocks.MayVote net params 2 15 i (world steps) [start] block := by
  refine ⟨by simp [params, block], by simp [start, block], by simp [start, block], by simp [block], by simp [block],
    ?_, ?_, by simp [block]⟩
  · intro T _ hT hT'
    have : T = 15 := by
      simp [block] at hT'
      simp [params] at hT
      omega
    subst this
    refine .inl (all_sent (f := id) i _ ⟨[(false, 0)], fun a k hk => ⟨x, ?_⟩, rfl⟩
      (by simp [steps]) (by simp))
    simp only [List.mem_singleton, Prod.mk.injEq] at hk
    rw [hk.2]
    exact all_ratify hi
  · intro k y
    constructor
    · intro h
      simp only [block, List.mem_singleton, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      exact ⟨all_ratify hi, by simp [block, x], by simp [Blocks.Listed, start]⟩
    · rintro ⟨h, _, _⟩
      have h := h.2
      simp [steps] at h
      simp [block, h]

theorem voted : Blocks.Voted net params 2 15 0 (world steps) [block, start] :=
  .cons 1 _ (.start ⟨rfl, by simp [params, start], by simp [start], by simp [params, start],
    by simp [params, start]⟩) (.direct (trusts 0 1)) (healthy (by decide)) all_steps
    (World.Le.refl _) (all_may_vote (by decide))

/-- The rules lead to a ratified amendment that is in force in a block. -/
theorem in_force : Blocks.InForce (fun _ => .later) 2 15 [block, start] block.X (0, x) := by
  simp [Blocks.InForce, Blocks.Listed, block, x]

/-- The liar's amendment can not be ratified by anybody honest, now or later. -/
theorem liar_fails {w' : World (Fin 6) M} (hw' : Reachable net R w')
    (hle : (world steps).Le w') {i : Fin 6} (hi : i ≠ 5) (T : Nat) :
    ¬ w'.did i (ratify 0 (true, T)) := by
  intro h
  have := ratify_same hw' ((strongly_connected 0).linked (.direct (trusts 0 i))
    (.direct (trusts 0 1)) (healthy hi) (healthy (by decide))) h
    (hle.did _ _ (all_ratify (i := 1) (by decide)))
  cases this

end CobaltV2.Example
