/-
  Hand-written Lean 4 model of FastSwapV1 Packet-P0 safety properties from
  `crates/fastswap_model/src/lib.rs` and `docs/specs/fastswap-v1-p0-model.md`.

  Proves:
  1. General BFT quorum arithmetic for all `n ≥ 4` (`q > 2f` and `2q > n + f`),
     and quorum intersection containing at least one honest validator for any
     two quorums of size `≥ q` within `{0, ..., n-1}` when `|Byz| ≤ f`.
  2. Honest validator state-machine invariants: reservation exclusivity for
     active prepared swaps, cancel tombstone irreversibility (never apply confirm
     after cancel tombstone, cancel terminal implies tombstone), decision-lock
     monotonicity, and no conflicting confirm/cancel commit votes by an honest
     validator.
  3. System-level quorum safety: under authentic commit votes, no swap can
     obtain both a `confirm_decision_qc` and a `cancel_decision_qc` (by BFT
     quorum intersection with an honest validator), and no two conflicting swaps
     can simultaneously hold un-terminated prepare quorums.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace FastSwapModel

/-- Fault tolerance `f = (n - 1) / 3` (`ModelConfig::fault_tolerance`). -/
def faultTolerance (n : Nat) : Nat := (n - 1) / 3

/-- Quorum threshold `q = (2 * n) / 3 + 1` (`ModelConfig::quorum`). -/
def quorum (n : Nat) : Nat := (2 * n) / 3 + 1

/-- General quorum arithmetic matching `crates/fastswap_model/src/lib.rs::invariant`. -/
theorem fastswap_quorum_arithmetic (n : Nat) (hn : n ≥ 4) :
    quorum n > 2 * faultTolerance n ∧
    2 * quorum n > n + faultTolerance n ∧
    quorum n ≤ n := by
  unfold quorum faultTolerance
  omega

private theorem nodup_subset_len {α : Type} [DecidableEq α]
    (s univ : List α) (hs : s.Nodup) (hsub : ∀ x ∈ s, x ∈ univ) :
    s.length ≤ univ.length := by
  induction s generalizing univ with
  | nil => simp
  | cons a tl ih =>
    rw [List.nodup_cons] at hs
    have ha_mem : a ∈ univ := hsub a List.mem_cons_self
    have hrest_sub : ∀ x ∈ tl, x ∈ univ.erase a := by
      intro x hx
      have hne : x ≠ a := fun heq => hs.1 (heq ▸ hx)
      exact (List.mem_erase_of_ne hne).mpr (hsub x (List.mem_cons_of_mem _ hx))
    have hlen_tl := ih (univ.erase a) hs.2 hrest_sub
    have herase : (univ.erase a).length + 1 = univ.length := by
      have := List.length_erase_of_mem ha_mem
      have hpos : univ.length > 0 := List.length_pos_of_mem ha_mem
      omega
    simp only [List.length_cons]
    omega

private theorem filter_split_length {α : Type} (p : α → Bool) (xs : List α) :
    (xs.filter p).length + (xs.filter (fun x => !p x)).length = xs.length := by
  induction xs with
  | nil => simp
  | cons a tl ih =>
    simp only [List.filter_cons, List.length_cons]
    cases hp : p a <;> simp [hp] <;> omega

private theorem nodup_append_disjoint {α : Type} (xs ys : List α)
    (hxs : xs.Nodup) (hys : ys.Nodup) (hdisj : ∀ x ∈ xs, x ∉ ys) :
    (xs ++ ys).Nodup := by
  induction xs with
  | nil => simpa using hys
  | cons a tl ih =>
    rw [List.nodup_cons] at hxs
    simp only [List.cons_append, List.nodup_cons, List.mem_append, not_or]
    refine ⟨⟨hxs.1, hdisj a List.mem_cons_self⟩, ih hxs.2 ?_⟩
    intro x hx
    exact hdisj x (List.mem_cons_of_mem _ hx)

/-- General BFT quorum intersection: given any duplicate-free committee `univ` of
    size `n ≥ 4`, any two duplicate-free quorums `q1, q2 ⊆ univ` of size `≥ quorum univ.length`,
    and any Byzantine set `byz` of size `≤ faultTolerance univ.length`,
    there exists an honest validator `v ∈ q1 ∩ q2` with `v ∉ byz`. -/
theorem fastswap_quorum_intersection_honest
    (univ q1 q2 byz : List Nat)
    (_huniv_nd : univ.Nodup)
    (hn : univ.length ≥ 4)
    (hq1_nd : q1.Nodup) (hq2_nd : q2.Nodup)
    (hq1_sub : ∀ v ∈ q1, v ∈ univ) (hq2_sub : ∀ v ∈ q2, v ∈ univ)
    (hq1_len : q1.length ≥ quorum univ.length)
    (hq2_len : q2.length ≥ quorum univ.length)
    (hbyz_len : byz.length ≤ faultTolerance univ.length) :
    ∃ v, v ∈ q1 ∧ v ∈ q2 ∧ v ∉ byz := by
  let inQ2 (v : Nat) : Bool := q2.contains v
  let inter := q1.filter inQ2
  let onlyQ1 := q1.filter (fun v => !inQ2 v)
  have hsplit := filter_split_length inQ2 q1
  have hdisj : (onlyQ1 ++ q2).Nodup := by
    refine nodup_append_disjoint onlyQ1 q2 (hq1_nd.filter _) hq2_nd ?_
    intro x hx1 hx2
    simp only [onlyQ1, List.mem_filter, Bool.not_eq_true', inQ2] at hx1
    have hc : q2.contains x = true := List.contains_iff_mem.mpr hx2
    rw [hc] at hx1
    exact Bool.noConfusion hx1.2
  have hunion_sub : ∀ x ∈ onlyQ1 ++ q2, x ∈ univ := by
    intro x hx
    rw [List.mem_append] at hx
    rcases hx with h1 | h2
    · exact hq1_sub x (List.mem_filter.mp h1).1
    · exact hq2_sub x h2
  have hunion_le : (onlyQ1 ++ q2).length ≤ univ.length :=
    nodup_subset_len (onlyQ1 ++ q2) univ hdisj hunion_sub
  rw [List.length_append] at hunion_le
  have harith := fastswap_quorum_arithmetic univ.length hn
  have hinter_gt : inter.length > byz.length := by
    have : inter.length + onlyQ1.length = q1.length := hsplit
    omega
  by_cases hall : ∃ v ∈ inter, v ∉ byz
  · rcases hall with ⟨v, hv_in, hv_not_byz⟩
    have hv1 : v ∈ q1 := (List.mem_filter.mp hv_in).1
    have hv2 : v ∈ q2 := List.contains_iff_mem.mp (List.mem_filter.mp hv_in).2
    exact ⟨v, hv1, hv2, hv_not_byz⟩
  · exfalso
    have hsub_byz : ∀ v ∈ inter, v ∈ byz := by
      intro v hv
      by_cases hb : v ∈ byz
      · exact hb
      · exact absurd ⟨v, hv, hb⟩ hall
    have hinter_nd : inter.Nodup := hq1_nd.filter _
    have hle := nodup_subset_len inter byz hinter_nd hsub_byz
    omega

/-- Decision type matching `crates/fastswap_model/src/lib.rs::Decision`. -/
inductive Decision where
  | confirm
  | cancel
  deriving DecidableEq, Repr

/-- Per-swap terminal outcome (`0 = none`, `1 = confirm`, `2 = cancel`). -/
inductive Terminal where
  | none
  | confirm
  | cancel
  deriving DecidableEq, Repr

/-- Per-validator durable state matching `ValidatorState` in `crates/fastswap_model/src/lib.rs`. -/
structure HonestValidator where
  reservation : Option Nat
  decisionLock : Nat → Option Decision
  terminal : Nat → Terminal
  tombstone : Nat → Bool
  preparedSwaps : List Nat
  commitVotes : List (Nat × Decision)

def HonestValidator.empty : HonestValidator := {
  reservation := none
  decisionLock := fun _ => none
  terminal := fun _ => .none
  tombstone := fun _ => false
  preparedSwaps := []
  commitVotes := []
}

/-- Honest validator safety invariants corresponding to `crates/fastswap_model/src/lib.rs::invariant`. -/
def HonestValidator.Safe (v : HonestValidator) : Prop :=
  -- (1) Never apply confirm after cancel tombstone
  (∀ s, v.tombstone s = true → v.terminal s ≠ .confirm) ∧
  -- (2) Cancel terminal implies tombstone
  (∀ s, v.terminal s = .cancel → v.tombstone s = true) ∧
  -- (3) Active non-terminal, non-tombstoned prepared swaps always hold the validator's reservation
  (∀ s, s ∈ v.preparedSwaps → v.terminal s = .none → v.tombstone s = false →
    v.reservation = some s) ∧
  -- (4) An honest validator never casts both confirm and cancel commit votes for the same swap
  (∀ s, (s, .confirm) ∈ v.commitVotes → (s, .cancel) ∉ v.commitVotes) ∧
  -- (5) Commit votes always match the validator's decision lock
  (∀ s d, (s, d) ∈ v.commitVotes → v.decisionLock s = some d)

/-- Honest `Prepare` step for swap `s`: requires no active reservation, non-terminal, no tombstone. -/
def honestPrepare (v : HonestValidator) (s : Nat) : Option HonestValidator :=
  if v.reservation.isNone && (v.terminal s == .none) && !v.tombstone s then
    some {
      v with
      reservation := some s
      preparedSwaps := s :: v.preparedSwaps
    }
  else
    none

/-- Honest `Commit` step for `(s, d)`: allowed only if unlocked or already locked on `d`. -/
def honestCommit (v : HonestValidator) (s : Nat) (d : Decision) : Option HonestValidator :=
  match v.decisionLock s with
  | none =>
    some {
      v with
      decisionLock := fun k => if k == s then some d else v.decisionLock k
      commitVotes := (s, d) :: v.commitVotes
    }
  | some locked =>
    if locked == d then
      some { v with commitVotes := (s, d) :: v.commitVotes }
    else
      none

/-- Honest `Apply` step for `(s, d)` matching `crates/fastswap_model/src/lib.rs:528-555`. -/
def honestApply (v : HonestValidator) (s : Nat) (d : Decision) : Option HonestValidator :=
  if v.terminal s != .none || v.tombstone s then
    none
  else
    match d with
    | .confirm =>
      match v.reservation with
      | some conflict =>
        if conflict == s then
          some {
            v with
            terminal := fun k => if k == s then .confirm else v.terminal k
            reservation := none
          }
        else
          -- Conflicting terminal Confirm supersedes a partial local reservation, tombstoning it
          some {
            v with
            terminal := fun k => if k == s then .confirm else if k == conflict then .cancel else v.terminal k
            tombstone := fun k => if k == conflict then true else v.tombstone k
            reservation := none
          }
      | none =>
        some {
          v with
          terminal := fun k => if k == s then .confirm else v.terminal k
        }
    | .cancel =>
      match v.reservation with
      | some r =>
        if r == s then
          some {
            v with
            tombstone := fun k => if k == s then true else v.tombstone k
            terminal := fun k => if k == s then .cancel else v.terminal k
            reservation := none
          }
        else
          none
      | none =>
        some {
          v with
          tombstone := fun k => if k == s then true else v.tombstone k
          terminal := fun k => if k == s then .cancel else v.terminal k
        }

theorem honestEmpty_safe : HonestValidator.empty.Safe := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s d h; simp [HonestValidator.empty] at h

theorem honestPrepare_preserves_safe (v v' : HonestValidator) (s : Nat)
    (hsafe : v.Safe) (h : honestPrepare v s = some v') :
    v'.Safe := by
  rcases hsafe with ⟨h1, h2, h3, h4, h5⟩
  unfold honestPrepare at h
  split at h
  · rename_i hcond
    injection h with hv'
    subst hv'
    simp only [Bool.and_eq_true, Option.isNone_iff_eq_none, beq_iff_eq, Bool.not_eq_true'] at hcond
    rcases hcond with ⟨⟨hresNone, _⟩, _⟩
    refine ⟨h1, h2, ?_, h4, h5⟩
    intro x hmx htx htxb
    simp only [List.mem_cons] at hmx
    rcases hmx with rfl | hpx
    · rfl
    · have hres := h3 x hpx htx htxb
      rw [hresNone] at hres; contradiction
  · contradiction

theorem honestCommit_preserves_safe (v v' : HonestValidator) (s : Nat) (d : Decision)
    (hsafe : v.Safe) (h : honestCommit v s d = some v') :
    v'.Safe := by
  rcases hsafe with ⟨h1, h2, h3, h4, h5⟩
  unfold honestCommit at h
  cases hlock : v.decisionLock s with
  | none =>
    rw [hlock] at h
    injection h with hv'
    subst hv'
    refine ⟨h1, h2, h3, ?_, ?_⟩
    · intro x hconf hcan
      simp only [List.mem_cons, Prod.mk.injEq] at hconf hcan
      rcases hconf with ⟨rfl, rfl⟩ | hconfOld
      · rcases hcan with ⟨_, hbad⟩ | hcanOld
        · contradiction
        · have := h5 x .cancel hcanOld
          rw [hlock] at this; contradiction
      · rcases hcan with ⟨rfl, rfl⟩ | hcanOld
        · have := h5 x .confirm hconfOld
          rw [hlock] at this; contradiction
        · exact h4 x hconfOld hcanOld
    · intro x dx hmem
      simp only [List.mem_cons, Prod.mk.injEq] at hmem
      rcases hmem with ⟨rfl, rfl⟩ | hold
      · simp
      · by_cases hx : x = s
        · subst hx
          have := h5 x dx hold
          rw [hlock] at this; contradiction
        · have hbeq : (x == s) = false := beq_false_of_ne hx
          simp [hbeq, h5 x dx hold]
  | some locked =>
    rw [hlock] at h
    dsimp only at h
    split at h
    · rename_i heq
      have hld : locked = d := beq_iff_eq.mp heq
      subst hld
      injection h with hv'
      subst hv'
      refine ⟨h1, h2, h3, ?_, ?_⟩
      · intro x hconf hcan
        simp only [List.mem_cons, Prod.mk.injEq] at hconf hcan
        rcases hconf with ⟨rfl, rfl⟩ | hconfOld
        · rcases hcan with ⟨_, hbad⟩ | hcanOld
          · contradiction
          · have := h5 x .cancel hcanOld
            rw [hlock] at this; contradiction
        · rcases hcan with ⟨rfl, rfl⟩ | hcanOld
          · have := h5 x .confirm hconfOld
            rw [hlock] at this; contradiction
          · exact h4 x hconfOld hcanOld
      · intro x dx hmem
        simp only [List.mem_cons, Prod.mk.injEq] at hmem
        rcases hmem with ⟨rfl, rfl⟩ | hold
        · exact hlock
        · exact h5 x dx hold
    · contradiction

theorem honestApply_preserves_safe (v v' : HonestValidator) (s : Nat) (d : Decision)
    (hsafe : v.Safe) (h : honestApply v s d = some v') :
    v'.Safe := by
  rcases hsafe with ⟨h1, h2, h3, h4, h5⟩
  unfold honestApply at h
  split at h
  · contradiction
  · rename_i hguard
    simp only [Bool.or_eq_true, bne_iff_ne, not_or] at hguard
    have htermNone : v.terminal s = .none := by
      cases ht : v.terminal s with
      | none => rfl
      | confirm => exact absurd (by simp [ht]) hguard.1
      | cancel => exact absurd (by simp [ht]) hguard.1
    have htombFalse : v.tombstone s = false := Bool.eq_false_iff.mpr hguard.2
    cases d with
    | confirm =>
      dsimp only at h
      cases hres : v.reservation with
      | none =>
        rw [hres] at h
        injection h with hv'
        subst hv'
        refine ⟨?_, ?_, ?_, h4, h5⟩
        · intro x htx
          by_cases hx : x = s
          · subst hx; rw [htombFalse] at htx; contradiction
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp [hbeq, h1 x htx]
        · intro x htx
          by_cases hx : x = s
          · subst hx; simp at htx
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
            exact h2 x htx
        · intro x hmx htx htxb
          by_cases hx : x = s
          · subst hx; simp at htx
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
            have hresX := h3 x hmx htx htxb
            rw [hres] at hresX; contradiction
      | some conflict =>
        rw [hres] at h
        dsimp only at h
        split at h
        · rename_i heq
          have hc : conflict = s := beq_iff_eq.mp heq
          subst hc
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5⟩
          · intro x htx
            by_cases hx : x = conflict
            · subst hx; rw [htombFalse] at htx; contradiction
            · have hbeq : (x == conflict) = false := beq_false_of_ne hx
              simp [hbeq, h1 x htx]
          · intro x htx
            by_cases hx : x = conflict
            · subst hx; simp at htx
            · have hbeq : (x == conflict) = false := beq_false_of_ne hx
              simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
              exact h2 x htx
          · intro x hmx htx htxb
            by_cases hx : x = conflict
            · subst hx; simp at htx
            · have hbeq : (x == conflict) = false := beq_false_of_ne hx
              simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
              have hresX := h3 x hmx htx htxb
              rw [hres] at hresX
              injection hresX with hxeq
              exact absurd hxeq.symm hx
        · rename_i hneq
          have hne : conflict ≠ s := fun heq => hneq (beq_iff_eq.mpr heq)
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5⟩
          · intro x htx
            by_cases hxs : x = s
            · subst hxs
              have hbeqC : (x == conflict) = false := beq_false_of_ne (Ne.symm hne)
              simp [hbeqC, htombFalse] at htx
            · have hbeqS : (x == s) = false := beq_false_of_ne hxs
              by_cases hxc : x = conflict
              · subst hxc; simp [hbeqS]
              · have hbeqC : (x == conflict) = false := beq_false_of_ne hxc
                simp only [hbeqC, Bool.false_eq_true, ↓reduceIte] at htx
                simp [hbeqS, hbeqC, h1 x htx]
          · intro x htx
            by_cases hxs : x = s
            · subst hxs; simp at htx
            · have hbeqS : (x == s) = false := beq_false_of_ne hxs
              by_cases hxc : x = conflict
              · subst hxc; simp
              · have hbeqC : (x == conflict) = false := beq_false_of_ne hxc
                simp only [hbeqS, hbeqC, Bool.false_eq_true, ↓reduceIte] at htx
                simp [hbeqC, h2 x htx]
          · intro x hmx htx htxb
            by_cases hxs : x = s
            · subst hxs; simp at htx
            · have hbeqS : (x == s) = false := beq_false_of_ne hxs
              by_cases hxc : x = conflict
              · subst hxc; simp [hbeqS] at htx
              · have hbeqC : (x == conflict) = false := beq_false_of_ne hxc
                simp only [hbeqS, hbeqC, Bool.false_eq_true, ↓reduceIte] at htx htxb
                have hresX := h3 x hmx htx htxb
                rw [hres] at hresX
                injection hresX with hxeq
                exact absurd hxeq.symm hxc
    | cancel =>
      dsimp only at h
      cases hres : v.reservation with
      | none =>
        rw [hres] at h
        injection h with hv'
        subst hv'
        refine ⟨?_, ?_, ?_, h4, h5⟩
        · intro x htx
          by_cases hx : x = s
          · subst hx; simp
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
            simp [hbeq, h1 x htx]
        · intro x htx
          by_cases hx : x = s
          · subst hx; simp
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
            simp [hbeq, h2 x htx]
        · intro x hmx htx htxb
          by_cases hx : x = s
          · subst hx; simp at htx
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx htxb
            have hresX := h3 x hmx htx htxb
            rw [hres] at hresX; contradiction
      | some r =>
        rw [hres] at h
        dsimp only at h
        split at h
        · rename_i heq
          have hr : r = s := beq_iff_eq.mp heq
          subst hr
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5⟩
          · intro x htx
            by_cases hx : x = r
            · subst hx; simp
            · have hbeq : (x == r) = false := beq_false_of_ne hx
              simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
              simp [hbeq, h1 x htx]
          · intro x htx
            by_cases hx : x = r
            · subst hx; simp
            · have hbeq : (x == r) = false := beq_false_of_ne hx
              simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx
              simp [hbeq, h2 x htx]
          · intro x hmx htx htxb
            by_cases hx : x = r
            · subst hx; simp at htx
            · have hbeq : (x == r) = false := beq_false_of_ne hx
              simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at htx htxb
              have hresX := h3 x hmx htx htxb
              rw [hres] at hresX
              injection hresX with hxeq
              exact absurd hxeq.symm hx
        · contradiction

/-- One honest validator step (`honestPrepare`, `honestCommit`, or `honestApply`). -/
inductive HonestStep : HonestValidator → HonestValidator → Prop where
  | prepare {v v' : HonestValidator} {s : Nat}
      (h : honestPrepare v s = some v') : HonestStep v v'
  | commit {v v' : HonestValidator} {s : Nat} {d : Decision}
      (h : honestCommit v s d = some v') : HonestStep v v'
  | apply {v v' : HonestValidator} {s : Nat} {d : Decision}
      (h : honestApply v s d = some v') : HonestStep v v'

/-- Reachable honest validator states starting from `HonestValidator.empty`. -/
inductive HonestReachable : HonestValidator → Prop where
  | init : HonestReachable HonestValidator.empty
  | step {v v' : HonestValidator}
      (hr : HonestReachable v) (hs : HonestStep v v') : HonestReachable v'

/-- Every reachable honest validator state satisfies `HonestValidator.Safe`. -/
theorem honestReachable_safe (v : HonestValidator) (hr : HonestReachable v) :
    v.Safe := by
  induction hr with
  | init => exact honestEmpty_safe
  | step _ hs ih =>
    cases hs with
    | prepare h => exact honestPrepare_preserves_safe _ _ _ ih h
    | commit h => exact honestCommit_preserves_safe _ _ _ _ ih h
    | apply h => exact honestApply_preserves_safe _ _ _ _ ih h

/-- System-level decision-QC exclusivity: with a duplicate-free committee `univ`
    of size `n ≥ 4` and `≤ f` Byzantine validators, if every honest validator
    state is `HonestReachable` and every honest vote in a QC was cast by that
    validator, then a swap CANNOT obtain both a `confirm` decision QC and a
    `cancel` decision QC. -/
theorem fastswap_no_conflicting_decision_qcs
    (univ qConfirm qCancel byz : List Nat)
    (stateOf : Nat → HonestValidator)
    (s : Nat)
    (huniv_nd : univ.Nodup)
    (hn : univ.length ≥ 4)
    (hq1_nd : qConfirm.Nodup) (hq2_nd : qCancel.Nodup)
    (hq1_sub : ∀ v ∈ qConfirm, v ∈ univ) (hq2_sub : ∀ v ∈ qCancel, v ∈ univ)
    (hq1_len : qConfirm.length ≥ quorum univ.length)
    (hq2_len : qCancel.length ≥ quorum univ.length)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (hReach : ∀ v, v ∉ byz → HonestReachable (stateOf v))
    (hAuthConfirm : ∀ v ∈ qConfirm, v ∉ byz → (s, .confirm) ∈ (stateOf v).commitVotes)
    (hAuthCancel : ∀ v ∈ qCancel, v ∉ byz → (s, .cancel) ∈ (stateOf v).commitVotes) :
    False := by
  rcases fastswap_quorum_intersection_honest univ qConfirm qCancel byz
    huniv_nd hn hq1_nd hq2_nd hq1_sub hq2_sub hq1_len hq2_len hbyz_len with
    ⟨v, hv1, hv2, hhonest⟩
  have hvSafe := honestReachable_safe (stateOf v) (hReach v hhonest)
  exact hvSafe.2.2.2.1 s (hAuthConfirm v hv1 hhonest) (hAuthCancel v hv2 hhonest)

/-- System-level conflicting-swap prepare exclusivity: with a duplicate-free
    committee `univ` of size `n ≥ 4` and `≤ f` Byzantine validators, under
    `HonestReachable`, two distinct swaps `s1 ≠ s2` cannot both gather a quorum
    of honest prepare votes that remain active (non-terminal and non-tombstoned). -/
theorem fastswap_no_simultaneous_active_prepare_qcs
    (univ q1 q2 byz : List Nat)
    (stateOf : Nat → HonestValidator)
    (s1 s2 : Nat) (hne : s1 ≠ s2)
    (huniv_nd : univ.Nodup)
    (hn : univ.length ≥ 4)
    (hq1_nd : q1.Nodup) (hq2_nd : q2.Nodup)
    (hq1_sub : ∀ v ∈ q1, v ∈ univ) (hq2_sub : ∀ v ∈ q2, v ∈ univ)
    (hq1_len : q1.length ≥ quorum univ.length)
    (hq2_len : q2.length ≥ quorum univ.length)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (hReach : ∀ v, v ∉ byz → HonestReachable (stateOf v))
    (hActive1 : ∀ v ∈ q1, v ∉ byz →
      s1 ∈ (stateOf v).preparedSwaps ∧ (stateOf v).terminal s1 = .none ∧ (stateOf v).tombstone s1 = false)
    (hActive2 : ∀ v ∈ q2, v ∉ byz →
      s2 ∈ (stateOf v).preparedSwaps ∧ (stateOf v).terminal s2 = .none ∧ (stateOf v).tombstone s2 = false) :
    False := by
  rcases fastswap_quorum_intersection_honest univ q1 q2 byz
    huniv_nd hn hq1_nd hq2_nd hq1_sub hq2_sub hq1_len hq2_len hbyz_len with
    ⟨v, hv1, hv2, hhonest⟩
  have hvSafe := honestReachable_safe (stateOf v) (hReach v hhonest)
  rcases hActive1 v hv1 hhonest with ⟨hp1, ht1, htb1⟩
  rcases hActive2 v hv2 hhonest with ⟨hp2, ht2, htb2⟩
  have hr1 := hvSafe.2.2.1 s1 hp1 ht1 htb1
  have hr2 := hvSafe.2.2.1 s2 hp2 ht2 htb2
  rw [hr1] at hr2
  injection hr2 with heq
  exact hne heq

end FastSwapModel
