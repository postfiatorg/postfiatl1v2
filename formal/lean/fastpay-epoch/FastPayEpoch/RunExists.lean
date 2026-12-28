import FastPayEpoch.EpochEnd

/-!
# Endless runs exist

So `closing_epoch_ends` does not speak about nothing. The schedule goes through all entries
and all validators again and again and does each time what is possible.
-/
namespace FastPayEpoch

/-! ### Counting -/

/-- Counts 0; 0 1; 0 1 2; and so on. -/
def rounds : Nat → Nat × Nat
  | 0 => (0, 0)
  | n + 1 => if (rounds n).1 < (rounds n).2 then ((rounds n).1 + 1, (rounds n).2)
      else (0, (rounds n).2 + 1)

theorem rounds_climb {n b : Nat} (h : rounds n = (0, b)) :
    ∀ c, c ≤ b → rounds (n + c) = (c, b) := by
  intro c
  induction c with
  | zero => exact fun _ => h
  | succ c ih =>
    intro hc
    have hr := ih (by omega)
    rw [show n + (c + 1) = (n + c) + 1 from rfl, rounds, hr]
    simp [show c < b by omega]

theorem rounds_start : ∀ b, ∃ n, b ≤ n ∧ rounds n = (0, b)
  | 0 => ⟨0, Nat.le_refl _, rfl⟩
  | b + 1 => by
    obtain ⟨n, hn, h⟩ := rounds_start b
    refine ⟨n + b + 1, by omega, ?_⟩
    rw [rounds, rounds_climb h b (Nat.le_refl _)]
    simp

/-- Every pair of numbers has a number. -/
def unpair (n : Nat) : Nat × Nat := ((rounds n).1, (rounds n).2 - (rounds n).1)

theorem unpair_onto (a b : Nat) : ∃ n, unpair n = (a, b) := by
  obtain ⟨n, _, h⟩ := rounds_start (a + b)
  refine ⟨n + a, ?_⟩
  rw [unpair, rounds_climb h a (by omega)]
  simp

theorem again (c n : Nat) : ∃ k ≥ n, (rounds k).1 = c := by
  obtain ⟨k, hk, h⟩ := rounds_start (c + n)
  exact ⟨k + c, by omega, by rw [rounds_climb h c (by omega)]⟩

def listOf : Nat → Nat → List Nat
  | 0, _ => []
  | k + 1, n => (unpair n).1 :: listOf k (unpair n).2

theorem listOf_onto : ∀ l : List Nat, ∃ n, listOf l.length n = l
  | [] => ⟨0, rfl⟩
  | a :: l => by
    obtain ⟨m, hm⟩ := listOf_onto l
    obtain ⟨n, hn⟩ := unpair_onto a m
    exact ⟨n, by simp [listOf, hn, hm]⟩

def numbers (n : Nat) : List Nat := listOf (unpair n).1 (unpair n).2

theorem numbers_onto (l : List Nat) : ∃ n, numbers n = l := by
  obtain ⟨m, hm⟩ := listOf_onto l
  obtain ⟨n, hn⟩ := unpair_onto l.length m
  exact ⟨n, by simp [numbers, hn, hm]⟩

def itemOf (n : Nat) : Item := match numbers n with
  | 0 :: e :: p :: k :: t :: b :: ins => .pay e ⟨p, k, t, ins, b⟩
  | [1, r] => .deposit r
  | [2, a] => .keyChange a
  | [3, v] => .endWord v
  | 4 :: rs => .handover rs
  | _ => .closing

theorem itemOf_onto (x : Item) : ∃ n, itemOf n = x := by
  have key : ∀ l, ∃ n, numbers n = l := numbers_onto
  cases x with
  | pay e o =>
    obtain ⟨p, k, t, ins, b⟩ := o
    obtain ⟨n, h⟩ := key (0 :: e :: p :: k :: t :: b :: ins)
    exact ⟨n, by simp [itemOf, h]⟩
  | deposit r => obtain ⟨n, h⟩ := key [1, r]; exact ⟨n, by simp [itemOf, h]⟩
  | keyChange a => obtain ⟨n, h⟩ := key [2, a]; exact ⟨n, by simp [itemOf, h]⟩
  | endWord v => obtain ⟨n, h⟩ := key [3, v]; exact ⟨n, by simp [itemOf, h]⟩
  | handover rs => obtain ⟨n, h⟩ := key (4 :: rs); exact ⟨n, by simp [itemOf, h]⟩
  | closing => obtain ⟨n, h⟩ := key []; exact ⟨n, by simp [itemOf, h]⟩

/-! ### The schedule -/

inductive Event where
  | append (x : Item)
  | learn (v : V)
  | say (v : V)

def eventOf (n : Nat) : Event := match unpair n with
  | (0, m) => .append (itemOf m)
  | (1, v) => .learn v
  | (_, v) => .say v

theorem eventOf_onto (x : Event) : ∃ n, eventOf n = x := by
  cases x with
  | append x =>
    obtain ⟨m, hm⟩ := itemOf_onto x
    obtain ⟨n, hn⟩ := unpair_onto 0 m
    exact ⟨n, by simp [eventOf, hn, hm]⟩
  | learn v => obtain ⟨n, hn⟩ := unpair_onto 1 v; exact ⟨n, by simp [eventOf, hn]⟩
  | say v => obtain ⟨n, hn⟩ := unpair_onto 2 v; exact ⟨n, by simp [eventOf, hn]⟩

open Classical in
/-- Do what is picked if it is possible, otherwise nothing. -/
noncomputable def doIt (P : Params) (w : World) : Event → World
  | .append x => if Valid P w x then { w with chain := x :: w.chain } else w
  | .learn v => if h : ∃ x, (x :: (w.loc v).vw) <:+ w.chain then
      { w with loc := upd w.loc v (recv (w.loc v) h.choose) } else w
  | .say v => if clos (w.loc v).vw = true ∧ (w.loc v).hand = [] then
      { w with endSaid := (v, (w.loc v).e) :: w.endSaid } else w

theorem doIt_step (P : Params) (w : World) (x : Event) :
    doIt P w x = w ∨ Step P w (doIt P w x) := by
  cases x with
  | append x =>
    simp only [doIt]; split
    · next h => exact .inr (.append x h)
    · exact .inl rfl
  | learn v =>
    simp only [doIt]; split
    · next h => exact .inr (.commit v _ h.choose_spec)
    · exact .inl rfl
  | say v =>
    simp only [doIt]; split
    · next h => exact .inr (.sayEnd v h.1 h.2)
    · exact .inl rfl

noncomputable def sched (P : Params) : Nat → World
  | 0 => World.init
  | n + 1 => doIt P (sched P n) (eventOf (rounds n).1)

theorem sched_steps (P : Params) {a b : Nat} (h : a ≤ b) : Steps P (sched P a) (sched P b) := by
  induction h with
  | refl => exact .refl
  | @step b _ ih =>
    rcases doIt_step P (sched P b) (eventOf (rounds b).1) with h | h
    · rw [sched, h]; exact ih
    · exact .tail ih h

theorem sched_picks (P : Params) (x : Event) (n : Nat) :
    ∃ k ≥ n, sched P (k + 1) = doIt P (sched P k) x := by
  obtain ⟨c, hc⟩ := eventOf_onto x
  obtain ⟨k, hk, h⟩ := again c n
  exact ⟨k, hk, by rw [sched, h, hc]⟩

noncomputable def fairRun (P : Params) : Run P where
  at_ := sched P
  start := rfl
  next n := doIt_step P _ _
  learns := by
    intro n v x _ hs
    obtain ⟨k, hk, h⟩ := sched_picks P (.learn v) n
    have s := sched_steps P hk
    have hx := hs.trans s.chain
    have hr : Reach P (sched P k) := Reach.init.steps (sched_steps P (Nat.zero_le k))
    by_cases long : ((sched P n).loc v).vw.length < ((sched P k).loc v).vw.length
    · exact ⟨k, hk, List.suffix_of_suffix_length_le hx ((inv hr).suf v)
        (by simp only [List.length_cons]; omega)⟩
    · have same : ((sched P n).loc v).vw = ((sched P k).loc v).vw :=
        (s.view v).eq_of_length (Nat.le_antisymm (s.view v).length_le (by omega))
      rw [same] at hx ⊢
      have ex : ∃ y, (y :: ((sched P k).loc v).vw) <:+ (sched P k).chain := ⟨x, hx⟩
      have he : x :: ((sched P k).loc v).vw = ex.choose :: ((sched P k).loc v).vw :=
        (List.suffix_of_suffix_length_le hx ex.choose_spec (by simp)).eq_of_length (by simp)
      refine ⟨k + 1, by omega, ?_⟩
      rw [h, he]
      simp only [doIt, dif_pos ex, upd_same, recv_vw]
      exact List.suffix_refl _
  says := by
    intro n v e _ ok
    obtain ⟨k, hk, h⟩ := sched_picks P (.say v) n
    obtain ⟨h1, h2, h3⟩ := ok k hk
    refine ⟨k + 1, by omega, ?_⟩
    rw [h]
    simp only [doIt, if_pos (And.intro h2 h3), h1]
    exact List.mem_cons_self
  enters := by
    intro n x _ ok
    apply Classical.byContradiction
    intro no
    have no : ∀ k ≥ n, (sched P (k + 1)).chain ≠ x :: (sched P k).chain :=
      fun k hk h => no ⟨k, hk, h⟩
    obtain ⟨k, hk, h⟩ := sched_picks P (.append x) n
    have val := ok k hk fun j hj _ => no j hj
    exact no k hk (by rw [h]; simp only [doIt, if_pos val])

/-- In this run, epochs close and end again and again. -/
theorem epochs_go_on (P : Params) (e : Nat) : ∃ n, ep ((fairRun P).at_ n).chain ≥ e := by
  induction e with
  | zero => exact ⟨0, Nat.zero_le _⟩
  | succ e ih =>
    obtain ⟨n, hn⟩ := ih
    obtain ⟨k, hk, h⟩ := sched_picks P (.append .closing) n
    have hc : (sched P (k + 1)).chain = .closing :: (sched P k).chain := by
      rw [h]; simp only [doIt, if_pos (show Valid P (sched P k) .closing from trivial)]
    obtain ⟨m, _, hm⟩ := closing_epoch_ends (fairRun P) (k + 1)
      (by show clos (sched P (k + 1)).chain = true; rw [hc]; rfl)
    have := ep_suffix (sched_steps P (by omega : n ≤ k + 1)).chain
    refine ⟨m, ?_⟩
    have h3 : ep ((fairRun P).at_ m).chain > ep (sched P (k + 1)).chain := hm
    have h4 : ep (sched P n).chain ≥ e := hn
    omega

end FastPayEpoch
