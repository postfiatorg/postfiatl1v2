/-!
# The XRP Ledger protocol can get stuck

After Chase and MacBrough, "Analysis of the XRP Ledger Consensus Protocol",
arXiv 1802.07242: section 3, algorithms 1 to 3, and example 9 with figure 6.

A ledger is the list of its transaction sets, newest first. So its parent is the tail, its
sequence number is the length, and its ancestors are the suffixes. The ledger `[]` is the
last one that everybody has fully validated.

What deliberation decides is left open: a node may build any child of its working ledger.
That allows more than algorithm 1 does.
-/

namespace NotStuck.Xrp

abbrev Ledger := List Nat

/-- What one node knows (algorithms 1 and 3). -/
structure Node where
  /-- The working ledger. -/
  work : Ledger
  /-- `smax`: the largest sequence number that the node has validated. -/
  smax : Nat
  /-- `lastVals`: the most recent validation received from each node. -/
  last : Nat → Option Ledger

structure World where
  node : Nat → Node
  /-- All validations that a node has broadcast. -/
  sent : Nat → List Ledger

def below (l : Ledger) : Option Ledger → Bool
  | some m => decide (l <:+ m)
  | none => false

def short (s : Nat) : Option Ledger → Bool
  | some m => decide (m.length < s)
  | none => false

/-- Equation (2): the trusted nodes whose most recent validation is for `l` or a ledger that
descends from it. -/
def support (unl : List Nat) (n : Node) (l : Ledger) : Nat :=
  unl.countP fun j => below l (n.last j)

/-- Equation (3): the trusted nodes whose most recent validation is for a sequence number lower
than `s` or lower than the largest that the node itself has validated. -/
def uncommitted (unl : List Nat) (n : Node) (s : Nat) : Nat :=
  unl.countP fun j => short (max s n.smax) (n.last j)

/-- Lines 10 to 17 of algorithm 3: the walk goes from `l` to its child `c`. `known` are the
ledgers that the node knows, and `φ` is 1 if the first hash is the larger one. The child with
the most support must lead every other child by more than the uncommitted support. If it is the
only child, its own support must exceed the uncommitted support. -/
def Goes (unl : List Nat) (n : Node) (known : Ledger → Prop) (φ : Ledger → Ledger → Nat)
    (l c : Ledger) : Prop :=
  known c ∧ (∃ x, c = x :: l) ∧
    (∀ d, known d → (∃ y, d = y :: l) → d ≠ c →
      support unl n d + uncommitted unl n (l.length + 1) < support unl n c + φ c d) ∧
    ((∀ d, known d → (∃ y, d = y :: l) → d = c) →
      uncommitted unl n (l.length + 1) < support unl n c)

inductive Walk (unl : List Nat) (n : Node) (known : Ledger → Prop)
    (φ : Ledger → Ledger → Nat) : Ledger → Ledger → Prop
  | stop {l : Ledger} : (¬ ∃ c, Goes unl n known φ l c) → Walk unl n known φ l l
  | go {l c r : Ledger} : Goes unl n known φ l c → Walk unl n known φ c r →
      Walk unl n known φ l r

/-- Lines 8 to 21 of algorithm 3: `r` is what the walk finds. The paper starts at the last
common ancestor of the ledgers in `lastVals`, rippled at the root of its tree. Any common
ancestor is allowed here. -/
def Preferred (unl : List Nat) (n : Node) (known : Ledger → Prop) (φ : Ledger → Ledger → Nat)
    (r : Ledger) : Prop :=
  (∀ j ∈ unl, ∀ m, n.last j = some m → ∀ l, l <:+ m → known l) ∧
  ∃ s, (∀ j ∈ unl, ∀ m, n.last j = some m → s <:+ m) ∧ Walk unl n known φ s r

def set {β : Type} (f : Nat → β) (i : Nat) (b : β) : Nat → β := fun j => if j = i then b else f j

@[simp] theorem set_same {β : Type} (f : Nat → β) (i : Nat) (b : β) : set f i b i = b := by
  simp [set]

theorem set_ne {β : Type} (f : Nat → β) {i j : Nat} (b : β) (h : j ≠ i) : set f i b j = f j := by
  simp [set, h]

/-- What may happen. `unl i` is the list of node `i`. No node lies. -/
inductive Step (unl : Nat → List Nat) (φ : Ledger → Ledger → Nat) (w : World) : World → Prop
  /-- Deliberation ends with the set `x`. The node only sends a validation if the sequence
  number is higher than all it has validated (algorithm 1, lines 20 to 24). -/
  | build (i x : Nat) : Step unl φ w
      { node := set w.node i { w.node i with
          work := x :: (w.node i).work
          smax := max (w.node i).smax ((w.node i).work.length + 1) }
        sent := if (w.node i).smax < (w.node i).work.length + 1 then
            set w.sent i ((x :: (w.node i).work) :: w.sent i) else w.sent }
  /-- A validation arrives. It counts if it is the first one of this node or newer than the
  one before. -/
  | receive (i j : Nat) (m : Ledger) : j ∈ unl i → m ∈ w.sent j →
      (∀ m', (w.node i).last j = some m' → m'.length < m.length) → Step unl φ w
      { w with node := set w.node i { w.node i with last := set (w.node i).last j (some m) } }
  /-- The node leaves its working ledger for the preferred one, unless that is the working
  ledger or an ancestor of it (algorithm 1, line 16; algorithm 3, lines 22 to 26). -/
  | switch (i : Nat) (known : Ledger → Prop) (r : Ledger) :
      Preferred (unl i) (w.node i) known φ r → ¬ r <:+ (w.node i).work → Step unl φ w
      { w with node := set w.node i { w.node i with work := r } }

inductive Steps (unl : Nat → List Nat) (φ : Ledger → Ledger → Nat) (w : World) : World → Prop
  | refl : Steps unl φ w w
  | step {v v' : World} : Steps unl φ w v → Step unl φ v v' → Steps unl φ w v'

theorem Steps.trans {unl : Nat → List Nat} {φ : Ledger → Ledger → Nat} {a b c : World}
    (h : Steps unl φ a b) (h' : Steps unl φ b c) : Steps unl φ a c := by
  induction h' with
  | refl => exact h
  | step _ s ih => exact .step ih s

/-- Nobody has validated anything yet. -/
def start : World := ⟨fun _ => ⟨[], 0, fun _ => none⟩, fun _ => []⟩

/-- 80 percent, rounded up. -/
def quorum (n : Nat) : Nat := (4 * n + 4) / 5

/-- Algorithm 2: a quorum of the trusted nodes has validated `m`. Which of these validations
have arrived is not asked, so this is true at least as early as in the paper. -/
def FullyValidated (unl : List Nat) (w : World) (m : Ledger) : Prop :=
  quorum unl.length ≤ unl.countP fun j => decide (m ∈ w.sent j)

/-! ### Example 9 -/

/-- 102 nodes, 0 to 101 (in the paper 1 to 102). The first 51 listen to 0 to 100, the others
to 1 to 101. -/
def unl (i : Nat) : List Nat := if i < 51 then List.range 101 else List.range' 1 101

/-- The branch of a node. -/
def side (a b : Ledger) (j : Nat) : Ledger := if j < 51 then a else b

/-- The state of figure 6: two ledgers with the same parent `p`. The first 51 nodes work on and
have last validated descendants of the first one, the others of the second one, and everybody
has heard so from everybody it listens to. -/
structure Split (p : Ledger) (x y : Nat) (w : World) : Prop where
  work : ∀ i, i < 102 → side (x :: p) (y :: p) i <:+ (w.node i).work
  sent : ∀ j, j < 102 → ∀ m ∈ w.sent j, m <:+ p ∨ side (x :: p) (y :: p) j <:+ m
  last : ∀ i, i < 102 → ∀ j ∈ unl i, ∃ m, (w.node i).last j = some m ∧ side (x :: p) (y :: p) j <:+ m

theorem mem_unl {i j : Nat} (h : 1 ≤ j) (h' : j ≤ 100) : j ∈ unl i := by
  unfold unl; split
  · exact List.mem_range.mpr (by omega)
  · exact List.mem_range'_1.mpr (by omega)

theorem unl_lt {i j : Nat} (h : j ∈ unl i) : j < 102 := by
  unfold unl at h; split at h
  · have := List.mem_range.mp h; omega
  · have := List.mem_range'_1.mp h; omega

theorem count_small (i : Nat) : (unl i).countP (fun j => decide (j < 51)) =
    if i < 51 then 51 else 50 := by
  unfold unl; split <;> decide

theorem count_large (i : Nat) : (unl i).countP (fun j => decide (¬ j < 51)) =
    if i < 51 then 50 else 51 := by
  unfold unl; split <;> decide

theorem unl_length (i : Nat) : (unl i).length = 101 := by
  unfold unl; split <;> simp

theorem fork {p l : Ledger} {x y : Nat} (h : x ≠ y) (ha : (x :: p) <:+ l)
    (hb : (y :: p) <:+ l) : False := by
  have := (List.suffix_of_suffix_length_le ha hb (by simp)).eq_of_length (by simp)
  injection this with h1 _
  exact h h1

theorem parent {p : Ledger} (x : Nat) : p <:+ x :: p := List.suffix_cons x p

variable {p : Ledger} {x y : Nat} {w : World}

/-- Seen from node `i`, at least 51 of the nodes it listens to stand behind its own branch. -/
theorem own_support (hs : Split p x y w) {i : Nat} (hn : i < 102) :
    51 ≤ support (unl i) (w.node i) (side (x :: p) (y :: p) i) := by
  unfold support
  by_cases hi : i < 51
  · have h := count_small i
    simp only [hi, if_true] at h
    rw [← h]
    refine List.countP_mono_left fun j hj hlt => ?_
    obtain ⟨m, hm, hsub⟩ := hs.last i hn j hj
    have hlt : j < 51 := by simpa using hlt
    simp only [side, hlt, if_true] at hsub
    simp [below, hm, side, hi, hsub]
  · have h := count_large i
    simp only [hi, if_false] at h
    rw [← h]
    refine List.countP_mono_left fun j hj hlt => ?_
    obtain ⟨m, hm, hsub⟩ := hs.last i hn j hj
    have hlt : ¬ j < 51 := by simpa using hlt
    simp only [side, hlt, if_false] at hsub
    simp [below, hm, side, hi, hsub]

/-- And at most 50 behind any other child of `p`. -/
theorem other_support (hs : Split p x y w) {i : Nat} (hn : i < 102) (z : Nat)
    (hz : z :: p ≠ side (x :: p) (y :: p) i) :
    support (unl i) (w.node i) (z :: p) ≤ 50 := by
  unfold support
  by_cases hi : i < 51
  · have h := count_large i
    simp only [hi, if_true] at h
    rw [← h]
    refine List.countP_mono_left fun j hj hb => ?_
    obtain ⟨m, hm, hsub⟩ := hs.last i hn j hj
    simp only [below, hm, decide_eq_true_eq] at hb
    simp only [decide_eq_true_eq]
    intro hlt
    simp only [side, hlt, if_true] at hsub
    simp only [side, hi, if_true] at hz
    exact fork (fun e => hz (by rw [e])) hsub hb
  · have h := count_small i
    simp only [hi, if_false] at h
    rw [← h]
    refine List.countP_mono_left fun j hj hb => ?_
    obtain ⟨m, hm, hsub⟩ := hs.last i hn j hj
    simp only [below, hm, decide_eq_true_eq] at hb
    simp only [decide_eq_true_eq]
    apply Classical.byContradiction
    intro hlt
    simp only [side, hlt, if_false] at hsub
    simp only [side, hi, if_false] at hz
    exact fork (fun e => hz (by rw [e])) hsub hb

theorem below_side (a b : Nat) (j : Nat) : p <:+ side (a :: p) (b :: p) j := by
  unfold side; split <;> exact parent _

/-- The walk of algorithm 3 stops at an ancestor of the fork or stays on the own branch. -/
theorem walk_stays (hs : Split p x y w) {i : Nat} (hn : i < 102) {known : Ledger → Prop}
    {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1)
    (hk : ∀ j ∈ unl i, ∀ m, (w.node i).last j = some m → ∀ l, l <:+ m → known l)
    {s r : Ledger} (hwalk : Walk (unl i) (w.node i) known φ s r)
    (hstart : s <:+ p ∨ side (x :: p) (y :: p) i <:+ s) :
    r <:+ p ∨ side (x :: p) (y :: p) i <:+ r := by
  induction hwalk with
  | stop _ => exact hstart
  | @go l c r hgo _ ih =>
    apply ih
    obtain ⟨_, ⟨z, rfl⟩, hlead, _⟩ := hgo
    rcases hstart with hl | hl
    · rcases Nat.lt_or_ge l.length p.length with hlt | hge
      · -- all the support goes through the ledgers up to `p`
        left
        obtain ⟨t, ht⟩ := hl
        rcases List.eq_nil_or_concat t with rfl | ⟨t', d, rfl⟩
        · subst ht; simp at hlt
        have hd : (d :: l) <:+ p := ⟨t', by rw [← ht]; simp⟩
        by_cases he : z = d
        · exact he ▸ hd
        exfalso
        have hkn : known (d :: l) := by
          obtain ⟨m, hm, hsub⟩ := hs.last i hn 1 (mem_unl (by omega) (by omega))
          exact hk 1 (mem_unl (by omega) (by omega)) m hm _
            (hd.trans ((below_side x y 1).trans hsub))
        have hle := hlead _ hkn ⟨d, rfl⟩ (fun e => he (by injection e with e _; exact e.symm))
        have hzero : support (unl i) (w.node i) (z :: l) = 0 := by
          unfold support
          refine List.countP_eq_zero.mpr fun j hj hb => ?_
          obtain ⟨m, hm, hsub⟩ := hs.last i hn j hj
          simp only [below, hm, decide_eq_true_eq] at hb
          exact fork he hb (hd.trans ((below_side x y j).trans hsub))
        have hown : 51 ≤ support (unl i) (w.node i) (d :: l) := by
          refine Nat.le_trans (own_support hs hn) ?_
          unfold support
          refine List.countP_mono_left fun j hj hb => ?_
          obtain ⟨m, hm, _⟩ := hs.last i hn j hj
          simp only [below, hm, decide_eq_true_eq] at hb ⊢
          exact hd.trans ((below_side x y i).trans hb)
        have := hφ (z :: l) (d :: l)
        omega
      · -- at the fork 51 stand against at most 50, and the hash is worth one
        have he : l = p := hl.eq_of_length (Nat.le_antisymm hl.length_le hge)
        subst he
        by_cases hz : z :: l = side (x :: l) (y :: l) i
        · exact .inr (hz ▸ List.suffix_refl _)
        exfalso
        have hin : i < 51 ∨ ¬ i < 51 := Classical.em _
        have hkn : known (side (x :: l) (y :: l) i) := by
          rcases hin with hi | hi
          · obtain ⟨m, hm, hsub⟩ := hs.last i hn 1 (mem_unl (by omega) (by omega))
            refine hk 1 (mem_unl (by omega) (by omega)) m hm _ ?_
            simpa [side, hi] using hsub
          · obtain ⟨m, hm, hsub⟩ := hs.last i hn 60 (mem_unl (by omega) (by omega))
            refine hk 60 (mem_unl (by omega) (by omega)) m hm _ ?_
            simpa [side, hi] using hsub
        have hchild : ∃ d, side (x :: l) (y :: l) i = d :: l := by
          unfold side; split
          · exact ⟨x, rfl⟩
          · exact ⟨y, rfl⟩
        have hle := hlead _ hkn hchild (fun e => hz e.symm)
        have h1 := own_support hs hn
        have h2 := other_support hs hn z hz
        have := hφ (z :: l) (side (x :: l) (y :: l) i)
        omega
    · exact .inr (hl.trans (List.suffix_cons z l))

theorem preferred_stays (hxy : x ≠ y) (hs : Split p x y w) {i : Nat} (hn : i < 102) {known : Ledger → Prop}
    {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1) {r : Ledger}
    (h : Preferred (unl i) (w.node i) known φ r) :
    r <:+ p ∨ side (x :: p) (y :: p) i <:+ r := by
  obtain ⟨hk, s, hs1, hwalk⟩ := h
  refine walk_stays hs hn hφ hk hwalk (.inl ?_)
  obtain ⟨m, hm, hsub⟩ := hs.last i hn 1 (mem_unl (by omega) (by omega))
  obtain ⟨m', hm', hsub'⟩ := hs.last i hn 60 (mem_unl (by omega) (by omega))
  have h1 := hs1 1 (mem_unl (by omega) (by omega)) m hm
  have h2 := hs1 60 (mem_unl (by omega) (by omega)) m' hm'
  have e1 : side (x :: p) (y :: p) 1 = x :: p := rfl
  have e2 : side (x :: p) (y :: p) 60 = y :: p := rfl
  rw [e1] at hsub
  rw [e2] at hsub'
  rcases Nat.lt_or_ge p.length s.length with hlt | hle
  · exact (fork hxy (List.suffix_of_suffix_length_le hsub h1 (by simpa using hlt) |>.trans h2)
      hsub').elim
  · exact List.suffix_of_suffix_length_le h1 ((parent x).trans hsub) hle

theorem split_step (hxy : x ≠ y) {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1)
    (hs : Split p x y w) {w' : World} (h : Step unl φ w w') : Split p x y w' := by
  cases h with
  | build i z =>
    have hnew := fun h => (hs.work i h).trans (List.suffix_cons z _)
    refine ⟨fun k hn => ?_, fun j hn m hm => ?_, fun k hn j hj => ?_⟩
    · by_cases hk : k = i
      · subst hk; simpa using hnew hn
      · simpa [set_ne _ _ hk] using hs.work k hn
    · dsimp only at hm
      split at hm
      · by_cases hj : j = i
        · subst hj
          rw [set_same, List.mem_cons] at hm
          rcases hm with rfl | hm
          · exact .inr (hnew hn)
          · exact hs.sent j hn m hm
        · rw [set_ne _ _ hj] at hm; exact hs.sent j hn m hm
      · exact hs.sent j hn m hm
    · by_cases hk : k = i
      · subst hk; simpa using hs.last k hn j hj
      · simpa [set_ne _ _ hk] using hs.last k hn j hj
  | receive i j m hj hm hnew =>
    refine ⟨fun k hn => ?_, hs.sent, fun k hn u hu => ?_⟩
    · by_cases hk : k = i
      · subst hk; simpa using hs.work k hn
      · simpa [set_ne _ _ hk] using hs.work k hn
    · by_cases hk : k = i
      · subst hk
        by_cases hu' : u = j
        · subst hu'
          refine ⟨m, by simp, ?_⟩
          obtain ⟨m', hm', hsub⟩ := hs.last k hn u hu
          have hlen := hnew m' hm'
          rcases hs.sent u (unl_lt hu) m hm with h | h
          · have h1 := h.length_le
            have h2 : (side (x :: p) (y :: p) u).length = p.length + 1 := by
              unfold side; split <;> rfl
            have h3 := hsub.length_le
            omega
          · exact h
        · simpa [set_ne _ _ hu'] using hs.last k hn u hu
      · simpa [set_ne _ _ hk] using hs.last k hn u hu
  | switch i known r hpref hnot =>
    refine ⟨fun k hn => ?_, hs.sent, fun k hn u hu => ?_⟩
    · by_cases hk : k = i
      · subst hk
        simp only [set_same]
        exact (preferred_stays hxy hs hn hφ hpref).resolve_left fun h =>
          hnot (h.trans ((below_side x y k).trans (hs.work k hn)))
      · simpa [set_ne _ _ hk] using hs.work k hn
    · by_cases hk : k = i
      · subst hk; simpa using hs.last k hn u hu
      · simpa [set_ne _ _ hk] using hs.last k hn u hu

theorem split_forever (hxy : x ≠ y) {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1)
    (hs : Split p x y w) {w' : World} (h : Steps unl φ w w') : Split p x y w' := by
  induction h with
  | refl => exact hs
  | step _ s ih => exact split_step hxy hφ ih s

/-- **Nobody ever switches** (example 9): whatever happens after the split, every node works on
a ledger of the branch on which it began. -/
theorem never_switches (hxy : x ≠ y) {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1)
    (hs : Split p x y w) {w' : World} (h : Steps unl φ w w') {i : Nat} (hn : i < 102) :
    side (x :: p) (y :: p) i <:+ (w'.node i).work :=
  (split_forever hxy hφ hs h).work i hn

/-- **No new ledger is ever fully validated.** At most 51 of 101 validations ever stand behind a
ledger that is not older than the fork, and 81 are needed. -/
theorem never_validated (hxy : x ≠ y) {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1)
    (hs : Split p x y w) {w' : World} (h : Steps unl φ w w') (i : Nat) {m : Ledger}
    (hm : ¬ m <:+ p) : ¬ FullyValidated (unl i) w' m := by
  have hs' := split_forever hxy hφ hs h
  intro hf
  unfold FullyValidated at hf
  rw [unl_length] at hf
  have hq : quorum 101 = 81 := by decide
  rw [hq] at hf
  have hcases : (unl i).countP (fun j => decide (m ∈ w'.sent j)) ≤ 51 := by
    by_cases ha : (x :: p) <:+ m
    · refine Nat.le_trans (List.countP_mono_left (q := fun j => decide (j < 51))
        fun j hu hj => ?_) (by rw [count_small]; split <;> omega)
      simp only [decide_eq_true_eq] at hj ⊢
      apply Classical.byContradiction
      intro hlt
      have := (hs'.sent j (unl_lt hu) m hj).resolve_left hm
      simp only [side, hlt, if_false] at this
      exact fork hxy ha this
    · refine Nat.le_trans (List.countP_mono_left (q := fun j => decide (¬ j < 51))
        fun j hu hj => ?_) (by rw [count_large]; split <;> omega)
      simp only [decide_eq_true_eq] at hj ⊢
      intro hlt
      have := (hs'.sent j (unl_lt hu) m hj).resolve_left hm
      simp only [side, hlt, if_true] at this
      exact ha this
  omega

/-! ### The split can be reached -/

theorem all_build {φ : Ledger → Ledger → Nat} : ∀ n, ∃ w, Steps unl φ start w ∧
    (∀ i, w.node i = if i < n then ⟨side [0] [1] i, 1, fun _ => none⟩ else ⟨[], 0, fun _ => none⟩) ∧
    ∀ i, w.sent i = if i < n then [side [0] [1] i] else []
  | 0 => ⟨start, .refl, fun _ => by simp [start], fun _ => by simp [start]⟩
  | n + 1 => by
    obtain ⟨w, hw, h1, h2⟩ := all_build n
    have hn := h1 n
    have hn2 := h2 n
    simp only [Nat.lt_irrefl, if_false] at hn hn2
    refine ⟨_, .step hw (.build n (if n < 51 then 0 else 1)), fun i => ?_, fun i => ?_⟩
    · dsimp only
      by_cases hi : i = n
      · subst hi
        simp only [set_same, hn, Nat.lt_succ_self, if_true]
        unfold side; split <;> simp
      · rw [set_ne _ _ hi, h1 i]
        simp only [show (i < n + 1) = (i < n) from propext ⟨by omega, by omega⟩]
    · simp only [hn, List.length_nil]
      by_cases hi : i = n
      · subst hi
        simp only [set_same, hn2, Nat.lt_succ_self, if_true]
        unfold side; split <;> simp
      · simp only [Nat.zero_lt_succ, Nat.zero_add, Nat.zero_lt_one, if_true]
        rw [set_ne _ _ hi, h2 i]
        simp only [show (i < n + 1) = (i < n) from propext ⟨by omega, by omega⟩]

/-- One node hears from a list of nodes. -/
theorem hears {φ : Ledger → Ledger → Nat} (i : Nat) : ∀ (l : List Nat) (w : World),
    (∀ j ∈ l, j ∈ unl i ∧ side [0] [1] j ∈ w.sent j) →
    (∀ j m, (w.node i).last j = some m → m = side [0] [1] j) →
    ∃ w', Steps unl φ w w' ∧ w'.sent = w.sent ∧ (∀ k, k ≠ i → w'.node k = w.node k) ∧
      (w'.node i).work = (w.node i).work ∧
      (∀ j ∈ l, (w'.node i).last j = some (side [0] [1] j)) ∧
      (∀ j m, (w'.node i).last j = some m → m = side [0] [1] j) ∧
      (∀ j, (w.node i).last j ≠ none → (w'.node i).last j ≠ none)
  | [], w, _, h => ⟨w, .refl, rfl, fun _ _ => rfl, rfl, (fun _ h => by cases h), h, fun _ h => h⟩
  | j :: l, w, hl, h => by
    obtain ⟨w1, s1, e1, e2, e3, e4, e5, e6⟩ := hears i l w
      (fun k hk => hl k (List.mem_cons_of_mem _ hk)) h
    by_cases hnone : (w1.node i).last j = none
    · have hj := hl j List.mem_cons_self
      refine ⟨_, .step s1 (.receive i j _ hj.1 (e1 ▸ hj.2) (fun m' hm' => by
        rw [hnone] at hm'; cases hm')), e1, fun k hk => ?_, ?_, fun k hk => ?_, fun k m hm => ?_,
        fun k hk => ?_⟩
      · rw [← e2 k hk]; exact set_ne _ _ hk
      · simpa using e3
      · by_cases hkj : k = j
        · subst hkj; simp
        · simpa [set_ne _ _ hkj] using e4 k ((List.mem_cons.mp hk).resolve_left hkj)
      · by_cases hkj : k = j
        · subst hkj; simpa using hm.symm
        · exact e5 k m (by simpa [set_ne _ _ hkj] using hm)
      · by_cases hkj : k = j
        · subst hkj; simp
        · simpa [set_ne _ _ hkj] using e6 k hk
    · refine ⟨w1, s1, e1, e2, e3, fun k hk => ?_, e5, e6⟩
      rcases List.mem_cons.mp hk with rfl | hk
      · obtain ⟨m, hm⟩ := Option.ne_none_iff_exists'.mp hnone
        rw [hm, e5 k m hm]
      · exact e4 k hk

theorem all_hear {φ : Ledger → Ledger → Nat} (w : World) (hw : ∀ j, j < 102 →
    side [0] [1] j ∈ w.sent j) : ∀ n, (∀ i j m, (w.node i).last j = some m → m = side [0] [1] j) →
    ∃ w', Steps unl φ w w' ∧ w'.sent = w.sent ∧ (∀ i, (w'.node i).work = (w.node i).work) ∧
      (∀ i j m, (w'.node i).last j = some m → m = side [0] [1] j) ∧
      ∀ i, i < n → ∀ j ∈ unl i, (w'.node i).last j = some (side [0] [1] j)
  | 0, h => ⟨w, .refl, rfl, fun _ => rfl, h, fun _ h => by omega⟩
  | n + 1, h => by
    obtain ⟨w1, s1, e1, e2, e3, e4⟩ := all_hear (φ := φ) w hw n h
    obtain ⟨w2, s2, f1, f2, f3, f4, f5, _⟩ := hears (φ := φ) n (unl n) w1
      (fun j hj => ⟨hj, e1 ▸ hw j (unl_lt hj)⟩) (e3 n)
    refine ⟨w2, s1.trans s2, f1.trans e1, fun i => ?_, fun i j m hm => ?_, fun i hi j hj => ?_⟩
    · by_cases h : i = n
      · subst h; rw [f3, e2]
      · rw [f2 i h, e2]
    · by_cases h : i = n
      · subst h; exact f5 j m hm
      · exact e3 i j m (f2 i h ▸ hm)
    · by_cases h : i = n
      · subst h; exact f4 j hj
      · rw [f2 i h]; exact e4 i (by omega) j hj

/-- **The state of figure 6 can be reached** without a lie, from the start where everybody
agrees: deliberation gives the two groups different sets, and all validations arrive. -/
theorem split_reached {φ : Ledger → Ledger → Nat} :
    ∃ w, Steps unl φ start w ∧ Split [] 0 1 w := by
  obtain ⟨w, s, h1, h2⟩ := all_build (φ := φ) 102
  obtain ⟨w', s', e1, e2, _, e4⟩ := all_hear (φ := φ) w
    (fun j hj => by rw [h2, if_pos hj]; exact List.mem_cons_self) 102 (fun i j m hm => by
      rw [h1] at hm; split at hm <;> cases hm)
  refine ⟨w', s.trans s', fun i hi => ?_, fun j hj m hm => ?_, fun i hi j hj => ?_⟩
  · rw [e2, h1, if_pos hi]; exact List.suffix_refl _
  · rw [e1, h2, if_pos hj, List.mem_singleton] at hm
    exact .inr (hm ▸ List.suffix_refl _)
  · exact ⟨_, e4 i hi j hj, List.suffix_refl _⟩

/-- **Example 9.** From the start a state can be reached without a lie, after which no node ever
switches its branch and no new ledger is ever fully validated by anybody. -/
theorem xrp_can_get_stuck {φ : Ledger → Ledger → Nat} (hφ : ∀ a b, φ a b ≤ 1) :
    ∃ w, Steps unl φ start w ∧ ∀ w', Steps unl φ w w' → ∀ i, i < 102 →
      side [0] [1] i <:+ (w'.node i).work ∧ ∀ m, m ≠ [] → ¬ FullyValidated (unl i) w' m := by
  obtain ⟨w, hw, hs⟩ := split_reached (φ := φ)
  exact ⟨w, hw, fun w' h i hi => ⟨never_switches (by decide) hφ hs h hi, fun m hm =>
    never_validated (by decide) hφ hs h i fun hsub => hm (List.suffix_nil.mp hsub)⟩⟩

/-- The network is not at rest in this state: every node can go on building ledgers. -/
theorem goes_on (unl : Nat → List Nat) (φ : Ledger → Ledger → Nat) (w : World) (i x : Nat) :
    ∃ w', Step unl φ w w' ∧ (w'.node i).work = x :: (w.node i).work :=
  ⟨_, .build i x, by simp⟩

/-! ### The rule does let nodes switch

A check of the model: with one list for all, a node on the weaker branch leaves it. -/

/-- Five nodes that all listen to each other. Three have validated `[0]`, two `[1]`. Node 4 has
validated `[1]` itself. -/
def five : Node := ⟨[1], 1, fun j => if j < 3 then some [0] else some [1]⟩

theorem five_switches : Preferred (List.range 5) five (fun l => l = [] ∨ l = [0] ∨ l = [1])
    (fun _ _ => 0) [0] ∧ ¬ [0] <:+ five.work := by
  refine ⟨⟨?_, [], fun _ _ _ _ => List.nil_suffix, .go (c := [0]) ⟨by simp, ⟨0, rfl⟩, ?_, ?_⟩
    (.stop ?_)⟩, by decide⟩
  · intro j _ m hm l hl
    have hm : m = [0] ∨ m = [1] := by
      simp only [five] at hm
      split at hm <;> injection hm with hm <;> simp [← hm]
    rcases hm with rfl | rfl
    · rcases List.suffix_cons_iff.mp hl with h | h
      · exact .inr (.inl h)
      · exact .inl (List.suffix_nil.mp h)
    · rcases List.suffix_cons_iff.mp hl with h | h
      · exact .inr (.inr h)
      · exact .inl (List.suffix_nil.mp h)
  · rintro d (rfl | rfl | rfl) ⟨y, hy⟩ hne
    · cases hy
    · exact absurd rfl hne
    · decide
  · intro h
    exact absurd (h [1] (by simp) ⟨1, rfl⟩) (by decide)
  · rintro ⟨c, hk, ⟨z, rfl⟩, _⟩
    rcases hk with h | h | h <;> simp at h

end NotStuck.Xrp
