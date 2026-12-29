import CobaltV2.Count

/-!
Trust views and faults, COB-1 to COB-3 and section 2 of the paper.
Every validator has its own list of essential subsets. Nothing is assumed about
how the lists of different validators fit together.
-/

namespace CobaltV2

variable {N : Type}

/-- An essential subset with its two numbers (COB-1). -/
structure Sub (N : Type) where
  members : List N
  t : Nat
  q : Nat

/-- COB-2, equations (1) to (3) of the paper. -/
structure Sub.Sound (S : Sub N) : Prop where
  nodup : S.members.Nodup
  t_le : S.t ≤ S.members.length
  q_le : S.q ≤ S.members.length
  overlap : S.members.length + S.t < 2 * S.q
  alive : 2 * S.t < S.q

/-- The members that may at most be unhealthy or blocked in a healthy view. -/
def Sub.spare (S : Sub N) : Nat := min S.t (S.members.length - S.q)

/-- Who trusts whom, who lies and who works. All three are fixed during a run.
A validator that merely stopped is honest but does not work. -/
structure Net (N : Type) where
  view : N → List (Sub N)
  liar : N → Prop
  works : N → Prop
  /-- A view names at least one subset. With an empty list, "every subset" would hold for
  any message at once. -/
  some_subset : ∀ i, view i ≠ []
  /-- A validator accepts only sound numbers. -/
  sound : ∀ i, ∀ S ∈ view i, S.Sound
  honest_of_works : ∀ i, works i → ¬ liar i

namespace Net

variable (net : Net N)

/-- The trusted list of a validator. -/
def Trusts (i j : N) : Prop := ∃ S ∈ net.view i, j ∈ S.members

def Linked (i j : N) : Prop :=
  ∃ S ∈ net.view i, S ∈ net.view j ∧ AtMost S.t S.members net.liar

def FullyLinked (i j : N) : Prop :=
  ∃ S ∈ net.view i, S ∈ net.view j ∧ AtMost S.t S.members net.liar ∧
    AtLeast S.q S.members net.works ∧ S.t ≤ S.members.length - S.q

/-- The smallest set that holds the liars and everybody with too many of the
set in one subset. -/
inductive Unhealthy : N → Prop
  | liar {i : N} : net.liar i → Unhealthy i
  | misled {i : N} (S : Sub N) (l : List N) : S ∈ net.view i → l.Nodup →
      (∀ x ∈ l, x ∈ S.members) → (∀ x ∈ l, Unhealthy x) → S.spare < l.length → Unhealthy i

def Healthy (i : N) : Prop := ¬ net.Unhealthy i

/-- The same construction, started from everybody unhealthy or not working. -/
inductive Blocked : N → Prop
  | unhealthy {i : N} : net.Unhealthy i → Blocked i
  | stopped {i : N} : ¬ net.works i → Blocked i
  | held {i : N} (S : Sub N) (l : List N) : S ∈ net.view i → l.Nodup →
      (∀ x ∈ l, x ∈ S.members) → (∀ x ∈ l, Blocked x) → S.spare < l.length → Blocked i

def Unblocked (i : N) : Prop := ¬ net.Blocked i

/-- Whom a validator can reach: its trusted list, the trusted lists of the honest
ones among them, and so on. -/
inductive Reach : N → N → Prop
  | direct {i j : N} : net.Trusts i j → Reach i j
  | step {i j k : N} : Reach i j → ¬ net.liar j → net.Trusts j k → Reach i k

/-- Fully linked with every other healthy validator it can reach. -/
def WeaklyConnected (i : N) : Prop :=
  ∀ j, net.Reach i j → net.Healthy j → i ≠ j → net.FullyLinked i j

/-- All healthy validators it can reach are fully linked with each other. -/
def StronglyConnected (i : N) : Prop :=
  ∀ j k, net.Reach i j → net.Reach i k → net.Healthy j → net.Healthy k → j ≠ k →
    net.FullyLinked j k

variable {net}

theorem FullyLinked.linked {i j : N} (h : net.FullyLinked i j) : net.Linked i j := by
  obtain ⟨S, hi, hj, hl, _⟩ := h
  exact ⟨S, hi, hj, hl⟩

theorem Linked.symm {i j : N} (h : net.Linked i j) : net.Linked j i := by
  obtain ⟨S, hi, hj, hl⟩ := h
  exact ⟨S, hj, hi, hl⟩

theorem FullyLinked.symm {i j : N} (h : net.FullyLinked i j) : net.FullyLinked j i := by
  obtain ⟨S, hi, hj, hl⟩ := h
  exact ⟨S, hj, hi, hl⟩

theorem Healthy.honest {i : N} (h : net.Healthy i) : ¬ net.liar i :=
  fun hl => h (.liar hl)

theorem Unblocked.healthy {i : N} (h : net.Unblocked i) : net.Healthy i :=
  fun hu => h (.unhealthy hu)

theorem Unblocked.works {i : N} (h : net.Unblocked i) : net.works i :=
  Classical.byContradiction fun hw => h (.stopped hw)

theorem Healthy.few {i : N} (h : net.Healthy i) {S : Sub N} (hS : S ∈ net.view i) :
    AtMost S.spare S.members net.Unhealthy := by
  intro l hn hm
  apply Classical.byContradiction
  intro hk
  exact h (.misled S l hS hn (fun x hx => (hm x hx).1) (fun x hx => (hm x hx).2) (by omega))

theorem Unblocked.few {i : N} (h : net.Unblocked i) {S : Sub N} (hS : S ∈ net.view i) :
    AtMost S.spare S.members net.Blocked := by
  intro l hn hm
  apply Classical.byContradiction
  intro hk
  exact h (.held S l hS hn (fun x hx => (hm x hx).1) (fun x hx => (hm x hx).2) (by omega))

theorem Sub.spare_le_t (S : Sub N) : S.spare ≤ S.t := Nat.min_le_left ..

theorem Healthy.few_liars {i : N} (h : net.Healthy i) {S : Sub N} (hS : S ∈ net.view i) :
    AtMost S.t S.members net.liar :=
  (h.few hS).mono (fun _ _ hx => .liar hx) (Sub.spare_le_t S)

/-- In every subset of an unblocked validator, `q` members are unblocked. -/
theorem Unblocked.enough {i : N} (h : net.Unblocked i) {S : Sub N} (hS : S ∈ net.view i) :
    AtLeast S.q S.members net.Unblocked := by
  have hs := net.sound i S hS
  have hfew : AtMost S.spare S.members fun x => ¬ net.Unblocked x :=
    (h.few hS).mono (fun _ _ hx => Classical.not_not.mp hx) (Nat.le_refl _)
  refine (hfew.rest hs.nodup).weaken ?_
  have h1 : S.spare ≤ S.members.length - S.q := Nat.min_le_right ..
  have h2 := hs.q_le
  omega

theorem Healthy.linked_self {i : N} (h : net.Healthy i) : net.Linked i i := by
  obtain ⟨S, hS⟩ := List.exists_mem_of_ne_nil _ (net.some_subset i)
  exact ⟨S, hS, hS, h.few_liars hS⟩

theorem Reach.head {i j k : N} (hij : net.Trusts i j) (hj : ¬ net.liar j)
    (h : net.Reach j k) : net.Reach i k := by
  induction h with
  | direct h => exact .step (.direct hij) hj h
  | step _ hn ht ih => exact .step ih hn ht

theorem Reach.trans {i j k : N} (hij : net.Reach i j) (hj : ¬ net.liar j)
    (h : net.Reach j k) : net.Reach i k := by
  induction h with
  | direct h => exact .step hij hj h
  | step _ hn ht ih => exact .step ih hn ht

/-- In a strongly connected network any two healthy validators are linked, also each with
itself. -/
theorem StronglyConnected.linked {k i j : N} (hk : net.StronglyConnected k)
    (hri : net.Reach k i) (hrj : net.Reach k j) (hi : net.Healthy i) (hj : net.Healthy j) :
    net.Linked i j := by
  by_cases h : i = j
  · exact h ▸ hi.linked_self
  · exact (hk i j hri hrj hi hj h).linked

/-- A group whose members cannot be misled from outside the group: they are honest, and in
each of their subsets at most `t` members are outside. -/
structure Closed (net : Net N) (G : N → Prop) : Prop where
  honest : ∀ i, G i → ¬ net.liar i
  few : ∀ i, G i → ∀ S ∈ net.view i, AtMost S.t S.members fun x => ¬ G x

theorem healthy_closed : net.Closed net.Healthy where
  honest _ h := h.honest
  few _ h S hS := (h.few hS).mono (fun _ _ hx => Classical.not_not.mp hx) (Sub.spare_le_t S)

theorem unblocked_closed : net.Closed net.Unblocked where
  honest _ h := h.healthy.honest
  few _ h S hS := (h.few hS).mono (fun _ _ hx => Classical.not_not.mp hx) (Sub.spare_le_t S)

/-- A chain of trust inside a group: each one is on the trusted list of the one before. -/
inductive Chain (net : Net N) (G : N → Prop) : N → N → Prop
  | here {i : N} : G i → Chain net G i i
  | link {i j k : N} : G i → net.Trusts i j → Chain net G j k → Chain net G i k

theorem Chain.first {G : N → Prop} {i j : N} (h : net.Chain G i j) : G i := by
  cases h <;> assumption

theorem Chain.last {G : N → Prop} {i j : N} (h : net.Chain G i j) : G j := by
  induction h with
  | here h => exact h
  | link _ _ _ ih => exact ih

theorem Chain.trans {G : N → Prop} {i j k : N} (h : net.Chain G i j) (h' : net.Chain G j k) :
    net.Chain G i k := by
  induction h with
  | here _ => exact h'
  | link hi ht _ ih => exact .link hi ht (ih h')

theorem Chain.reach {G : N → Prop} (hG : net.Closed G) {i j : N} (h : net.Chain G i j) :
    j = i ∨ net.Reach i j := by
  induction h with
  | here _ => exact .inl rfl
  | link _ ht hc ih =>
    rcases ih with rfl | ih
    · exact .inr (.direct ht)
    · exact .inr (Reach.head ht (hG.honest _ hc.first) ih)

theorem WeaklyConnected.linked {i o : N} (hc : net.WeaklyConnected i) (hi : net.Healthy i)
    (h : net.Chain net.Healthy i o) : net.Linked i o := by
  by_cases he : i = o
  · exact he ▸ hi.linked_self
  · exact (hc o ((h.reach healthy_closed).resolve_left fun e => he e.symm) h.last he).linked

theorem Chain.reach_from {G : N → Prop} (hG : net.Closed G) {k i j : N}
    (hr : net.Reach k i) (h : net.Chain G i j) : net.Reach k j := by
  rcases h.reach hG with rfl | h'
  · exact hr
  · exact hr.trans (hG.honest _ h.first) h'

end Net

end CobaltV2
