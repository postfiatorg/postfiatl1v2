/-
  Hand-written Lean 4 model of FastSwapV1 Packet-P0 safety properties from
  `crates/fastswap_model/src/lib.rs` (including the `honest_can_prepare`
  consumed-input guard from `postfiatorg/postfiatl1v2#461`) and
  `docs/specs/fastswap-v1-p0-model.md`.

  Proves:
  1. General BFT quorum arithmetic for all `n ≥ 4` (`q > 2f` and `2q > n + f`),
     and quorum intersection containing at least one honest validator for any
     two quorums of size `≥ q` within any duplicate-free committee `univ` of
     size `n ≥ 4` when `|Byz| ≤ f`.
  2. Honest validator state-machine invariants over `HonestReachable`:
     reservation exclusivity for active prepared swaps, cancel tombstone
     irreversibility, cancel terminal implies tombstone, decision-lock
     monotonicity, single-decision commit votes, and consumed-input tracking
     for the `#461` prepare guard.
  3. System-level quorum safety over `SystemReachable` (arbitrary `n ≥ 4`,
     unbounded depth):
     - `fastswap_effects_requires_confirm` (`EffectsWithoutConfirm`): no swap
       can form an `effects_qc` without a `confirm_decision_qc`.
     - `fastswap_reachable_no_conflicting_decision_qcs`
       (`ConflictingDecisionCertificates`): no swap can obtain both a
       `confirm_decision_qc` and a `cancel_decision_qc`.
     - `fastswap_no_conflicting_effects_qcs` (`ConflictingObjectConsumed`):
       with the `#461` prepare guard, no two distinct conflicting swaps can
       both gather an `effects_qc` over any reachable execution.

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

/-- Per-validator durable state matching `ValidatorState` in `crates/fastswap_model/src/lib.rs`,
    extended with `confirmedSwaps` to track applied confirmed swaps for the `#461` guard. -/
structure HonestValidator where
  reservation : Option Nat
  decisionLock : Nat → Option Decision
  terminal : Nat → Terminal
  tombstone : Nat → Bool
  preparedSwaps : List Nat
  commitVotes : List (Nat × Decision)
  confirmedSwaps : List Nat

def HonestValidator.empty : HonestValidator := {
  reservation := none
  decisionLock := fun _ => none
  terminal := fun _ => .none
  tombstone := fun _ => false
  preparedSwaps := []
  commitVotes := []
  confirmedSwaps := []
}

/-- Honest validator safety invariants corresponding to `crates/fastswap_model/src/lib.rs::invariant`,
    together with the local tracking invariants needed for `#461` consumed-input safety. -/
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
  (∀ s d, (s, d) ∈ v.commitVotes → v.decisionLock s = some d) ∧
  -- (6) `confirmedSwaps` tracks exactly the swaps with `terminal = .confirm`
  (∀ s, s ∈ v.confirmedSwaps ↔ v.terminal s = .confirm) ∧
  -- (7) Any reserved swap has not yet reached a terminal state
  (∀ s, v.reservation = some s → v.terminal s = .none) ∧
  -- (8) Every previously prepared swap is still reserved, cancelled, or superseded after a confirm
  (∀ s, s ∈ v.preparedSwaps →
    v.reservation = some s ∨ v.terminal s = .cancel ∨ ∃ k, v.terminal k = .confirm)

/-- Honest `Prepare` step for swap `s`: requires no active reservation, non-terminal,
    no tombstone, and no confirmed conflicting swap already applied
    (`input_consumed` guard from `postfiatorg/postfiatl1v2#461`). -/
def honestPrepare (v : HonestValidator) (s : Nat) : Option HonestValidator :=
  let inputConsumed := v.confirmedSwaps.any (fun other => other != s)
  if v.reservation.isNone && (v.terminal s == .none) && !v.tombstone s && !inputConsumed then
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
            confirmedSwaps := s :: v.confirmedSwaps
            reservation := none
          }
        else
          -- Conflicting terminal Confirm supersedes a partial local reservation, tombstoning it
          some {
            v with
            terminal := fun k => if k == s then .confirm else if k == conflict then .cancel else v.terminal k
            tombstone := fun k => if k == conflict then true else v.tombstone k
            confirmedSwaps := s :: v.confirmedSwaps
            reservation := none
          }
      | none =>
        some {
          v with
          terminal := fun k => if k == s then .confirm else v.terminal k
          confirmedSwaps := s :: v.confirmedSwaps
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
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h
  · intro s d h; simp [HonestValidator.empty] at h
  · intro s; simp [HonestValidator.empty]
  · intro s h; simp [HonestValidator.empty] at h
  · intro s h; simp [HonestValidator.empty] at h

theorem honestPrepare_preserves_safe (v v' : HonestValidator) (s : Nat)
    (hsafe : v.Safe) (h : honestPrepare v s = some v') :
    v'.Safe := by
  rcases hsafe with ⟨h1, h2, h3, h4, h5, h6, h7, h8⟩
  unfold honestPrepare at h
  dsimp only at h
  split at h
  · rename_i hcond
    injection h with hv'
    subst hv'
    simp only [Bool.and_eq_true, Option.isNone_iff_eq_none, beq_iff_eq, Bool.not_eq_true'] at hcond
    rcases hcond with ⟨⟨⟨hresNone, htermS⟩, _⟩, _⟩
    refine ⟨h1, h2, ?_, h4, h5, h6, ?_, ?_⟩
    · intro x hmx htx htxb
      simp only [List.mem_cons] at hmx
      rcases hmx with rfl | hpx
      · rfl
      · have hres := h3 x hpx htx htxb
        rw [hresNone] at hres; contradiction
    · intro x hx
      injection hx with hxs
      subst hxs
      exact htermS
    · intro x hmx
      simp only [List.mem_cons] at hmx
      rcases hmx with rfl | hpx
      · exact Or.inl rfl
      · rcases h8 x hpx with hres | hcan | hconf
        · rw [hresNone] at hres; contradiction
        · exact Or.inr (Or.inl hcan)
        · exact Or.inr (Or.inr hconf)
  · contradiction

theorem honestCommit_preserves_safe (v v' : HonestValidator) (s : Nat) (d : Decision)
    (hsafe : v.Safe) (h : honestCommit v s d = some v') :
    v'.Safe := by
  rcases hsafe with ⟨h1, h2, h3, h4, h5, h6, h7, h8⟩
  unfold honestCommit at h
  cases hlock : v.decisionLock s with
  | none =>
    rw [hlock] at h
    injection h with hv'
    subst hv'
    refine ⟨h1, h2, h3, ?_, ?_, h6, h7, h8⟩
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
      refine ⟨h1, h2, h3, ?_, ?_, h6, h7, h8⟩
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
  rcases hsafe with ⟨h1, h2, h3, h4, h5, h6, h7, h8⟩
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
        refine ⟨?_, ?_, ?_, h4, h5, ?_, ?_, ?_⟩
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
        · intro x
          by_cases hx : x = s
          · subst hx; simp
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp [hx, hbeq, h6 x]
        · intro x hx; contradiction
        · intro x _
          exact Or.inr (Or.inr ⟨s, by simp⟩)
      | some conflict =>
        rw [hres] at h
        dsimp only at h
        split at h
        · rename_i heq
          have hc : conflict = s := beq_iff_eq.mp heq
          subst hc
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5, ?_, ?_, ?_⟩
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
          · intro x
            by_cases hx : x = conflict
            · subst hx; simp
            · have hbeq : (x == conflict) = false := beq_false_of_ne hx
              simp [hx, hbeq, h6 x]
          · intro x hx; contradiction
          · intro x _
            exact Or.inr (Or.inr ⟨conflict, by simp⟩)
        · rename_i hneq
          have hne : conflict ≠ s := fun heq => hneq (beq_iff_eq.mpr heq)
          have hconflictNone : v.terminal conflict = .none := h7 conflict hres
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5, ?_, ?_, ?_⟩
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
          · intro x
            by_cases hxs : x = s
            · subst hxs; simp
            · have hbeqS : (x == s) = false := beq_false_of_ne hxs
              by_cases hxc : x = conflict
              · subst hxc
                have hnotMem : x ∉ v.confirmedSwaps := by
                  intro hm
                  have := (h6 x).mp hm
                  rw [hconflictNone] at this; contradiction
                simp [hxs, hbeqS, hnotMem]
              · have hbeqC : (x == conflict) = false := beq_false_of_ne hxc
                simp [hxs, hbeqS, hbeqC, h6 x]
          · intro x hx; contradiction
          · intro x _
            exact Or.inr (Or.inr ⟨s, by simp⟩)
    | cancel =>
      dsimp only at h
      cases hres : v.reservation with
      | none =>
        rw [hres] at h
        injection h with hv'
        subst hv'
        refine ⟨?_, ?_, ?_, h4, h5, ?_, ?_, ?_⟩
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
        · intro x
          by_cases hx : x = s
          · subst hx
            have hnotMem : x ∉ v.confirmedSwaps := by
              intro hm
              have := (h6 x).mp hm
              rw [htermNone] at this; contradiction
            simp [hnotMem]
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            simp [hbeq, h6 x]
        · intro x hx; contradiction
        · intro x hmx
          by_cases hx : x = s
          · subst hx; exact Or.inr (Or.inl (by simp))
          · have hbeq : (x == s) = false := beq_false_of_ne hx
            rcases h8 x hmx with hrx | hcan | ⟨k, hk⟩
            · rw [hres] at hrx; contradiction
            · exact Or.inr (Or.inl (by simp [hbeq, hcan]))
            · have hks : k ≠ s := fun heq => by subst heq; rw [htermNone] at hk; contradiction
              have hbeqK : (k == s) = false := beq_false_of_ne hks
              exact Or.inr (Or.inr ⟨k, by simp [hbeqK, hk]⟩)
      | some r =>
        rw [hres] at h
        dsimp only at h
        split at h
        · rename_i heq
          have hr : r = s := beq_iff_eq.mp heq
          subst hr
          injection h with hv'
          subst hv'
          refine ⟨?_, ?_, ?_, h4, h5, ?_, ?_, ?_⟩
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
          · intro x
            by_cases hx : x = r
            · subst hx
              have hnotMem : x ∉ v.confirmedSwaps := by
                intro hm
                have := (h6 x).mp hm
                rw [htermNone] at this; contradiction
              simp [hnotMem]
            · have hbeq : (x == r) = false := beq_false_of_ne hx
              simp [hbeq, h6 x]
          · intro x hx; contradiction
          · intro x hmx
            by_cases hx : x = r
            · subst hx; exact Or.inr (Or.inl (by simp))
            · have hbeq : (x == r) = false := beq_false_of_ne hx
              rcases h8 x hmx with hrx | hcan | ⟨k, hk⟩
              · rw [hres] at hrx
                injection hrx with hxeq
                exact absurd hxeq.symm hx
              · exact Or.inr (Or.inl (by simp [hbeq, hcan]))
              · have hkr : k ≠ r := fun heq => by subst heq; rw [htermNone] at hk; contradiction
                have hbeqK : (k == r) = false := beq_false_of_ne hkr
                exact Or.inr (Or.inr ⟨k, by simp [hbeqK, hk]⟩)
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

/-! ### System-level state machine for effects finality and `ConflictingObjectConsumed` -/

/-- Global FastSwap system state modelling per-validator durable state, vote sets,
    lock QCs, decision QCs, and terminal effects/cancel QCs from
    `crates/fastswap_model/src/lib.rs` (including the `#461` prepare guard). -/
structure SystemState where
  validators : Nat → HonestValidator
  prepareVotes : Nat → List Nat
  lockQc : Nat → Bool
  confirmCommitVotes : Nat → List Nat
  cancelCommitVotes : Nat → List Nat
  confirmDecisionQc : Nat → Bool
  cancelDecisionQc : Nat → Bool
  effectsVotes : Nat → List Nat
  cancelApplyVotes : Nat → List Nat
  effectsQc : Nat → Bool
  cancelApplyQc : Nat → Bool

def SystemState.init : SystemState := {
  validators := fun _ => HonestValidator.empty
  prepareVotes := fun _ => []
  lockQc := fun _ => false
  confirmCommitVotes := fun _ => []
  cancelCommitVotes := fun _ => []
  confirmDecisionQc := fun _ => false
  cancelDecisionQc := fun _ => false
  effectsVotes := fun _ => []
  cancelApplyVotes := fun _ => []
  effectsQc := fun _ => false
  cancelApplyQc := fun _ => false
}

/-- Helper predicate: `q` is a valid quorum of validators from `univ` all present in `votes`. -/
def HasQuorum (univ votes : List Nat) : Prop :=
  ∃ q : List Nat,
    q.Nodup ∧
    (∀ v ∈ q, v ∈ univ ∧ v ∈ votes) ∧
    q.length ≥ quorum univ.length

/-- Single global step of the FastSwap system with committee `univ` and Byzantine set `byz`.
    Honest validators follow `honestPrepare` (with `#461`), `honestCommit` (requiring `lockQc`
    for `Confirm`), and `honestApply` (requiring the matching decision QC). Byzantine validators
    may cast arbitrary prepare, commit, and terminal votes. -/
inductive SystemStep (univ byz : List Nat) : SystemState → SystemState → Prop where
  | honestPrepareStep {sys : SystemState} {v s : Nat} {v' : HonestValidator}
      (hHonest : v ∉ byz)
      (hStep : honestPrepare (sys.validators v) s = some v') :
      SystemStep univ byz sys {
        sys with
        validators := fun u => if u == v then v' else sys.validators u
        prepareVotes := fun k => if k == s then v :: sys.prepareVotes k else sys.prepareVotes k
      }
  | byzPrepareStep {sys : SystemState} {v s : Nat}
      (hByz : v ∈ byz) :
      SystemStep univ byz sys {
        sys with
        prepareVotes := fun k => if k == s then v :: sys.prepareVotes k else sys.prepareVotes k
      }
  | formLockQc {sys : SystemState} {s : Nat}
      (hQ : HasQuorum univ (sys.prepareVotes s)) :
      SystemStep univ byz sys {
        sys with
        lockQc := fun k => if k == s then true else sys.lockQc k
      }
  | honestCommitConfirm {sys : SystemState} {v s : Nat} {v' : HonestValidator}
      (hHonest : v ∉ byz)
      (hLock : sys.lockQc s = true)
      (hStep : honestCommit (sys.validators v) s .confirm = some v') :
      SystemStep univ byz sys {
        sys with
        validators := fun u => if u == v then v' else sys.validators u
        confirmCommitVotes := fun k => if k == s then v :: sys.confirmCommitVotes k else sys.confirmCommitVotes k
      }
  | honestCommitCancel {sys : SystemState} {v s : Nat} {v' : HonestValidator}
      (hHonest : v ∉ byz)
      (hStep : honestCommit (sys.validators v) s .cancel = some v') :
      SystemStep univ byz sys {
        sys with
        validators := fun u => if u == v then v' else sys.validators u
        cancelCommitVotes := fun k => if k == s then v :: sys.cancelCommitVotes k else sys.cancelCommitVotes k
      }
  | byzCommitConfirm {sys : SystemState} {v s : Nat}
      (hByz : v ∈ byz) :
      SystemStep univ byz sys {
        sys with
        confirmCommitVotes := fun k => if k == s then v :: sys.confirmCommitVotes k else sys.confirmCommitVotes k
      }
  | byzCommitCancel {sys : SystemState} {v s : Nat}
      (hByz : v ∈ byz) :
      SystemStep univ byz sys {
        sys with
        cancelCommitVotes := fun k => if k == s then v :: sys.cancelCommitVotes k else sys.cancelCommitVotes k
      }
  | formConfirmDecisionQc {sys : SystemState} {s : Nat}
      (hQ : HasQuorum univ (sys.confirmCommitVotes s)) :
      SystemStep univ byz sys {
        sys with
        confirmDecisionQc := fun k => if k == s then true else sys.confirmDecisionQc k
      }
  | formCancelDecisionQc {sys : SystemState} {s : Nat}
      (hQ : HasQuorum univ (sys.cancelCommitVotes s)) :
      SystemStep univ byz sys {
        sys with
        cancelDecisionQc := fun k => if k == s then true else sys.cancelDecisionQc k
      }
  | honestApplyConfirm {sys : SystemState} {v s : Nat} {v' : HonestValidator}
      (hHonest : v ∉ byz)
      (hDec : sys.confirmDecisionQc s = true)
      (hStep : honestApply (sys.validators v) s .confirm = some v') :
      SystemStep univ byz sys {
        sys with
        validators := fun u => if u == v then v' else sys.validators u
        effectsVotes := fun k => if k == s then v :: sys.effectsVotes k else sys.effectsVotes k
      }
  | honestApplyCancel {sys : SystemState} {v s : Nat} {v' : HonestValidator}
      (hHonest : v ∉ byz)
      (hDec : sys.cancelDecisionQc s = true)
      (hStep : honestApply (sys.validators v) s .cancel = some v') :
      SystemStep univ byz sys {
        sys with
        validators := fun u => if u == v then v' else sys.validators u
        cancelApplyVotes := fun k => if k == s then v :: sys.cancelApplyVotes k else sys.cancelApplyVotes k
      }
  | byzApplyConfirm {sys : SystemState} {v s : Nat}
      (hByz : v ∈ byz) :
      SystemStep univ byz sys {
        sys with
        effectsVotes := fun k => if k == s then v :: sys.effectsVotes k else sys.effectsVotes k
      }
  | byzApplyCancel {sys : SystemState} {v s : Nat}
      (hByz : v ∈ byz) :
      SystemStep univ byz sys {
        sys with
        cancelApplyVotes := fun k => if k == s then v :: sys.cancelApplyVotes k else sys.cancelApplyVotes k
      }
  | formEffectsQc {sys : SystemState} {s : Nat}
      (hQ : HasQuorum univ (sys.effectsVotes s)) :
      SystemStep univ byz sys {
        sys with
        effectsQc := fun k => if k == s then true else sys.effectsQc k
      }
  | formCancelApplyQc {sys : SystemState} {s : Nat}
      (hQ : HasQuorum univ (sys.cancelApplyVotes s)) :
      SystemStep univ byz sys {
        sys with
        cancelApplyQc := fun k => if k == s then true else sys.cancelApplyQc k
      }

/-- Reachable system states starting from `SystemState.init`. -/
inductive SystemReachable (univ byz : List Nat) : SystemState → Prop where
  | init : SystemReachable univ byz SystemState.init
  | step {sys sys' : SystemState}
      (hr : SystemReachable univ byz sys)
      (hs : SystemStep univ byz sys sys') :
      SystemReachable univ byz sys'

/-- Inductive global safety invariant on `SystemState`. -/
def SystemState.Inv (univ byz : List Nat) (sys : SystemState) : Prop :=
  -- (1) Every honest validator is locally safe
  (∀ v, v ∉ byz → (sys.validators v).Safe) ∧
  -- (2) Honest votes in global pools were cast by that honest validator (and gated on prior QC)
  (∀ v s, v ∉ byz → v ∈ sys.prepareVotes s → s ∈ (sys.validators v).preparedSwaps) ∧
  (∀ v s, v ∉ byz → v ∈ sys.confirmCommitVotes s →
    (s, .confirm) ∈ (sys.validators v).commitVotes ∧ sys.lockQc s = true) ∧
  (∀ v s, v ∉ byz → v ∈ sys.cancelCommitVotes s → (s, .cancel) ∈ (sys.validators v).commitVotes) ∧
  (∀ v s, v ∉ byz → v ∈ sys.effectsVotes s → sys.confirmDecisionQc s = true) ∧
  -- (3) Formed QCs are backed by valid quorums / prerequisite QCs
  (∀ s, sys.lockQc s = true → HasQuorum univ (sys.prepareVotes s)) ∧
  (∀ s, sys.confirmDecisionQc s = true →
    sys.lockQc s = true ∧ HasQuorum univ (sys.confirmCommitVotes s)) ∧
  (∀ s, sys.cancelDecisionQc s = true → HasQuorum univ (sys.cancelCommitVotes s)) ∧
  (∀ s, sys.effectsQc s = true → sys.confirmDecisionQc s = true) ∧
  -- (4) A cancel terminal on an honest validator that has not confirmed any swap came from a cancel decision QC
  (∀ v s, v ∉ byz →
    (sys.validators v).terminal s = .cancel →
    (∀ k, (sys.validators v).terminal k ≠ .confirm) →
    sys.cancelDecisionQc s = true) ∧
  -- (5) If an honest validator prepared two distinct swaps, at least one has a cancel decision QC
  (∀ v s1 s2, v ∉ byz → s1 ≠ s2 →
    s1 ∈ (sys.validators v).preparedSwaps →
    s2 ∈ (sys.validators v).preparedSwaps →
    sys.cancelDecisionQc s1 = true ∨ sys.cancelDecisionQc s2 = true)

private theorem hasQuorum_has_honest
    (univ byz votes : List Nat)
    (huniv_nd : univ.Nodup) (hn : univ.length ≥ 4)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (hQ : HasQuorum univ votes) :
    ∃ v, v ∈ votes ∧ v ∉ byz := by
  rcases hQ with ⟨q, hq_nd, hq_sub, hq_len⟩
  rcases fastswap_quorum_intersection_honest univ q q byz
    huniv_nd hn hq_nd hq_nd
    (fun v hv => (hq_sub v hv).1) (fun v hv => (hq_sub v hv).1)
    hq_len hq_len hbyz_len with ⟨v, hv, _, hhonest⟩
  exact ⟨v, (hq_sub v hv).2, hhonest⟩

private theorem hasQuorum_mono (univ v1 v2 : List Nat)
    (hsub : ∀ x ∈ v1, x ∈ v2) (hQ : HasQuorum univ v1) :
    HasQuorum univ v2 := by
  rcases hQ with ⟨q, hq_nd, hq_sub, hq_len⟩
  exact ⟨q, hq_nd, fun v hv => ⟨(hq_sub v hv).1, hsub v (hq_sub v hv).2⟩, hq_len⟩

private theorem honestPrepare_preserves_prepared_mono {v v' : HonestValidator} {s x : Nat}
    (h : honestPrepare v s = some v') (hx : x ∈ v.preparedSwaps) :
    x ∈ v'.preparedSwaps := by
  unfold honestPrepare at h
  dsimp only at h
  split at h
  · injection h with hv'; subst hv'
    exact List.mem_cons_of_mem _ hx
  · contradiction

private theorem honestPrepare_preserves_commit_and_terminal {v v' : HonestValidator} {s : Nat}
    (h : honestPrepare v s = some v') :
    v'.commitVotes = v.commitVotes ∧ v'.terminal = v.terminal ∧
    v'.preparedSwaps = s :: v.preparedSwaps := by
  unfold honestPrepare at h
  dsimp only at h
  split at h
  · injection h with hv'; subst hv'; exact ⟨rfl, rfl, rfl⟩
  · contradiction

private theorem honestCommit_preserves_fields {v v' : HonestValidator} {s : Nat} {d : Decision}
    (h : honestCommit v s d = some v') :
    v'.preparedSwaps = v.preparedSwaps ∧ v'.terminal = v.terminal ∧
    v'.commitVotes = (s, d) :: v.commitVotes := by
  unfold honestCommit at h
  cases hlock : v.decisionLock s with
  | none =>
    rw [hlock] at h; injection h with hv'; subst hv'; exact ⟨rfl, rfl, rfl⟩
  | some locked =>
    rw [hlock] at h; dsimp only at h
    split at h
    · injection h with hv'; subst hv'; exact ⟨rfl, rfl, rfl⟩
    · contradiction

private theorem honestApply_preserves_prepared_and_commit {v v' : HonestValidator} {s : Nat} {d : Decision}
    (h : honestApply v s d = some v') :
    v'.preparedSwaps = v.preparedSwaps ∧ v'.commitVotes = v.commitVotes := by
  unfold honestApply at h
  split at h
  · contradiction
  · cases d with
    | confirm =>
      dsimp only at h
      cases hres : v.reservation with
      | none => rw [hres] at h; injection h with hv'; subst hv'; exact ⟨rfl, rfl⟩
      | some c =>
        rw [hres] at h; dsimp only at h
        split at h
        · injection h with hv'; subst hv'; exact ⟨rfl, rfl⟩
        · injection h with hv'; subst hv'; exact ⟨rfl, rfl⟩
    | cancel =>
      dsimp only at h
      cases hres : v.reservation with
      | none => rw [hres] at h; injection h with hv'; subst hv'; exact ⟨rfl, rfl⟩
      | some r =>
        rw [hres] at h; dsimp only at h
        split at h
        · injection h with hv'; subst hv'; exact ⟨rfl, rfl⟩
        · contradiction

private theorem honestApply_confirm_sets_terminal {v v' : HonestValidator} {s : Nat}
    (h : honestApply v s .confirm = some v') :
    v'.terminal s = .confirm := by
  unfold honestApply at h
  split at h
  · contradiction
  · dsimp only at h
    cases hres : v.reservation with
    | none => rw [hres] at h; injection h with hv'; subst hv'; simp
    | some c =>
      rw [hres] at h; dsimp only at h
      split at h
      · injection h with hv'; subst hv'; simp
      · injection h with hv'; subst hv'; simp

private theorem honestApply_cancel_terminal_eq {v v' : HonestValidator} {s : Nat}
    (h : honestApply v s .cancel = some v') :
    ∀ k, v'.terminal k = if k == s then .cancel else v.terminal k := by
  unfold honestApply at h
  split at h
  · contradiction
  · dsimp only at h
    cases hres : v.reservation with
    | none => rw [hres] at h; injection h with hv'; subst hv'; intro k; rfl
    | some r =>
      rw [hres] at h; dsimp only at h
      split at h
      · injection h with hv'; subst hv'; intro k; rfl
      · contradiction

/-- Every reachable `SystemState` satisfies `SystemState.Inv`. -/
theorem systemReachable_inv
    (univ byz : List Nat)
    (huniv_nd : univ.Nodup) (hn : univ.length ≥ 4)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (sys : SystemState) (hr : SystemReachable univ byz sys) :
    sys.Inv univ byz := by
  induction hr with
  | init =>
    refine ⟨fun _ _ => honestEmpty_safe, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro _ _ _ h; simp [SystemState.init] at h
    · intro _ _ _ h; simp [SystemState.init] at h
    · intro _ _ _ h; simp [SystemState.init] at h
    · intro _ _ _ h; simp [SystemState.init] at h
    · intro _ h; simp [SystemState.init] at h
    · intro _ h; simp [SystemState.init] at h
    · intro _ h; simp [SystemState.init] at h
    · intro _ h; simp [SystemState.init] at h
    · intro _ _ _ h; simp [SystemState.init, HonestValidator.empty] at h
    · intro _ _ _ _ _ h; simp [SystemState.init, HonestValidator.empty] at h
  | @step sys0 _ _ hs ih =>
    rcases ih with ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, hEffAuth,
      hLockQ, hConfQ, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
    cases hs with
    | honestPrepareStep hHonest hStep =>
      rename_i v s v'
      have ⟨hComEq, hTermEq, hPrepEq⟩ := honestPrepare_preserves_commit_and_terminal hStep
      have hSafeV := hSafe v hHonest
      -- Extract the #461 guard consequences from `hStep`
      have hGuard : (sys0.validators v).reservation = none ∧
          (sys0.validators v).terminal s = .none ∧
          (∀ k, (sys0.validators v).terminal k ≠ .confirm) := by
        unfold honestPrepare at hStep
        dsimp only at hStep
        split at hStep
        · rename_i hcond
          simp only [Bool.and_eq_true, Option.isNone_iff_eq_none, beq_iff_eq, Bool.not_eq_true'] at hcond
          rcases hcond with ⟨⟨⟨hresN, hts⟩, _⟩, hNotCons⟩
          refine ⟨hresN, hts, ?_⟩
          intro k hk
          by_cases hks : k = s
          · subst hks; rw [hts] at hk; contradiction
          · have hmem : k ∈ (sys0.validators v).confirmedSwaps := (hSafeV.2.2.2.2.2.1 k).mpr hk
            have hneBool : (k != s) = true := bne_iff_ne.mpr hks
            have hany : (sys0.validators v).confirmedSwaps.any (fun other => other != s) = true :=
              List.any_eq_true.mpr ⟨k, hmem, hneBool⟩
            rw [hany] at hNotCons; contradiction
        · contradiction
      refine ⟨?_, ?_, ?_, ?_, hEffAuth, ?_, hConfQ, hCanQ, hEffQ, ?_, ?_⟩
      · intro u hu
        by_cases huv : u = v
        · subst huv; simp [honestPrepare_preserves_safe _ _ _ (hSafe u hu) hStep]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hSafe u hu]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv
          by_cases hks : k = s
          · subst hks; simp [hPrepEq]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            simp [hPrepEq, List.mem_cons_of_mem _ (hPrepAuth u k hu hmem)]
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          by_cases hks : k = s
          · subst hks
            simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
            rcases hmem with rfl | hold
            · exact absurd rfl huv
            · simp [hbeqU, hPrepAuth u k hu hold]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            simp [hbeqU, hPrepAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hConfAuth u k hu hmem]
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          simp [hbeqU, hConfAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hCanAuth u k hu hmem]
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          simp [hbeqU, hCanAuth u k hu hmem]
      · intro k hk
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.prepareVotes k) (v :: sys0.prepareVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) (hLockQ k hk)
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hLockQ k hk]
      · intro u k hu ht hnoConf
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hTermEq] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          simp only [hbeqU, Bool.false_eq_true, ↓reduceIte] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
      · intro u s1 s2 hu hne hm1 hm2
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hPrepEq, List.mem_cons] at hm1 hm2
          rcases hm1 with rfl | hm1'
          · rcases hm2 with rfl | hm2'
            · exact absurd rfl hne
            · -- s1 = s and s2 was previously prepared by v
              rcases hSafeV.2.2.2.2.2.2.2 s2 hm2' with hres | hcan | ⟨k, hk⟩
              · rw [hGuard.1] at hres; contradiction
              · exact Or.inr (hCanCause u s2 hu hcan hGuard.2.2)
              · exact absurd hk (hGuard.2.2 k)
          · rcases hm2 with rfl | hm2'
            · -- s2 = s and s1 was previously prepared by v
              rcases hSafeV.2.2.2.2.2.2.2 s1 hm1' with hres | hcan | ⟨k, hk⟩
              · rw [hGuard.1] at hres; contradiction
              · exact Or.inl (hCanCause u s1 hu hcan hGuard.2.2)
              · exact absurd hk (hGuard.2.2 k)
            · exact hTwoPrep u s1 s2 hu hne hm1' hm2'
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          simp only [hbeqU, Bool.false_eq_true, ↓reduceIte] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
    | byzPrepareStep hByz =>
      rename_i v s
      refine ⟨hSafe, ?_, hConfAuth, hCanAuth, hEffAuth, ?_, hConfQ, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
      · intro u k hu hmem
        by_cases hks : k = s
        · subst hks
          simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
          rcases hmem with rfl | hold
          · exact absurd hByz hu
          · exact hPrepAuth u k hu hold
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
          exact hPrepAuth u k hu hmem
      · intro k hk
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.prepareVotes k) (v :: sys0.prepareVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) (hLockQ k hk)
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hLockQ k hk]
    | formLockQc hQ =>
      rename_i s
      refine ⟨hSafe, hPrepAuth, ?_, hCanAuth, hEffAuth, ?_, ?_, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
      · intro u k hu hmem
        have ⟨hc, hl⟩ := hConfAuth u k hu hmem
        refine ⟨hc, ?_⟩
        by_cases hks : k = s
        · subst hks; simp
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hl]
      · intro k hk
        by_cases hks : k = s
        · subst hks; exact hQ
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hk
          exact hLockQ k hk
      · intro k hk
        have ⟨hl, hqc⟩ := hConfQ k hk
        refine ⟨?_, hqc⟩
        by_cases hks : k = s
        · subst hks; simp
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hl]
    | honestCommitConfirm hHonest hLock hStep =>
      rename_i v s v'
      have ⟨hPrepEq, hTermEq, hComEq⟩ := honestCommit_preserves_fields hStep
      refine ⟨?_, ?_, ?_, ?_, hEffAuth, hLockQ, ?_, hCanQ, hEffQ, ?_, ?_⟩
      · intro u hu
        by_cases huv : u = v
        · subst huv; simp [honestCommit_preserves_safe _ _ _ _ (hSafe u hu) hStep]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hSafe u hu]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hPrepEq, hPrepAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hPrepAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv
          by_cases hks : k = s
          · subst hks; simp [hComEq, hLock]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            have ⟨hc, hl⟩ := hConfAuth u k hu hmem
            exact ⟨by simp [hComEq, List.mem_cons_of_mem _ hc], hl⟩
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          by_cases hks : k = s
          · subst hks
            simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
            rcases hmem with rfl | hold
            · exact absurd rfl huv
            · simp [hbeqU, hConfAuth u k hu hold]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            simp [hbeqU, hConfAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, List.mem_cons_of_mem _ (hCanAuth u k hu hmem)]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hCanAuth u k hu hmem]
      · intro k hk
        have ⟨hl, hqc⟩ := hConfQ k hk
        refine ⟨hl, ?_⟩
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.confirmCommitVotes k) (v :: sys0.confirmCommitVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) hqc
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hqc]
      · intro u k hu ht hnoConf
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hTermEq] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
      · intro u s1 s2 hu hne hm1 hm2
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hPrepEq] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
    | honestCommitCancel hHonest hStep =>
      rename_i v s v'
      have ⟨hPrepEq, hTermEq, hComEq⟩ := honestCommit_preserves_fields hStep
      refine ⟨?_, ?_, ?_, ?_, hEffAuth, hLockQ, hConfQ, ?_, hEffQ, ?_, ?_⟩
      · intro u hu
        by_cases huv : u = v
        · subst huv; simp [honestCommit_preserves_safe _ _ _ _ (hSafe u hu) hStep]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hSafe u hu]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hPrepEq, hPrepAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hPrepAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv
          have ⟨hc, hl⟩ := hConfAuth u k hu hmem
          exact ⟨by simp [hComEq, List.mem_cons_of_mem _ hc], hl⟩
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hConfAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv
          by_cases hks : k = s
          · subst hks; simp [hComEq]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            simp [hComEq, List.mem_cons_of_mem _ (hCanAuth u k hu hmem)]
        · have hbeqU : (u == v) = false := beq_false_of_ne huv
          by_cases hks : k = s
          · subst hks
            simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
            rcases hmem with rfl | hold
            · exact absurd rfl huv
            · simp [hbeqU, hCanAuth u k hu hold]
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
            simp [hbeqU, hCanAuth u k hu hmem]
      · intro k hk
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.cancelCommitVotes k) (v :: sys0.cancelCommitVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) (hCanQ k hk)
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hCanQ k hk]
      · intro u k hu ht hnoConf
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hTermEq] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
      · intro u s1 s2 hu hne hm1 hm2
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hPrepEq] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
    | byzCommitConfirm hByz =>
      rename_i v s
      refine ⟨hSafe, hPrepAuth, ?_, hCanAuth, hEffAuth, hLockQ, ?_, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
      · intro u k hu hmem
        by_cases hks : k = s
        · subst hks
          simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
          rcases hmem with rfl | hold
          · exact absurd hByz hu
          · exact hConfAuth u k hu hold
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
          exact hConfAuth u k hu hmem
      · intro k hk
        have ⟨hl, hqc⟩ := hConfQ k hk
        refine ⟨hl, ?_⟩
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.confirmCommitVotes k) (v :: sys0.confirmCommitVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) hqc
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hqc]
    | byzCommitCancel hByz =>
      rename_i v s
      refine ⟨hSafe, hPrepAuth, hConfAuth, ?_, hEffAuth, hLockQ, hConfQ, ?_, hEffQ, hCanCause, hTwoPrep⟩
      · intro u k hu hmem
        by_cases hks : k = s
        · subst hks
          simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
          rcases hmem with rfl | hold
          · exact absurd hByz hu
          · exact hCanAuth u k hu hold
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
          exact hCanAuth u k hu hmem
      · intro k hk
        by_cases hks : k = s
        · subst hks
          simpa using hasQuorum_mono univ (sys0.cancelCommitVotes k) (v :: sys0.cancelCommitVotes k)
            (fun x hx => List.mem_cons_of_mem _ hx) (hCanQ k hk)
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hCanQ k hk]
    | formConfirmDecisionQc hQ =>
      rename_i s
      have ⟨vh, hvhMem, hvhHon⟩ := hasQuorum_has_honest univ byz _ huniv_nd hn hbyz_len hQ
      have hLockS : sys0.lockQc s = true := (hConfAuth vh s hvhHon hvhMem).2
      refine ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, ?_, hLockQ, ?_, hCanQ, ?_, hCanCause, hTwoPrep⟩
      · intro u k hu hmem
        by_cases hks : k = s
        · subst hks; simp
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hEffAuth u k hu hmem]
      · intro k hk
        by_cases hks : k = s
        · subst hks; exact ⟨hLockS, hQ⟩
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hk
          exact hConfQ k hk
      · intro k hk
        by_cases hks : k = s
        · subst hks; simp
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hEffQ k hk]
    | formCancelDecisionQc hQ =>
      rename_i s
      refine ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, hEffAuth, hLockQ, hConfQ, ?_, hEffQ, ?_, ?_⟩
      · intro k hk
        by_cases hks : k = s
        · subst hks; exact hQ
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hk
          exact hCanQ k hk
      · intro u k hu ht hnoConf
        by_cases hks : k = s
        · subst hks; simp
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp [hbeqK, hCanCause u k hu ht hnoConf]
      · intro u s1 s2 hu hne hm1 hm2
        rcases hTwoPrep u s1 s2 hu hne hm1 hm2 with hc1 | hc2
        · left
          by_cases h1 : s1 = s
          · subst h1; simp
          · have hbeq : (s1 == s) = false := beq_false_of_ne h1
            simp [hbeq, hc1]
        · right
          by_cases h2 : s2 = s
          · subst h2; simp
          · have hbeq : (s2 == s) = false := beq_false_of_ne h2
            simp [hbeq, hc2]
    | honestApplyConfirm hHonest hDec hStep =>
      rename_i v s v'
      have ⟨hPrepEq, hComEq⟩ := honestApply_preserves_prepared_and_commit hStep
      have hConfTerm : v'.terminal s = .confirm := honestApply_confirm_sets_terminal hStep
      refine ⟨?_, ?_, ?_, ?_, ?_, hLockQ, hConfQ, hCanQ, hEffQ, ?_, ?_⟩
      · intro u hu
        by_cases huv : u = v
        · subst huv; simp [honestApply_preserves_safe _ _ _ _ (hSafe u hu) hStep]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hSafe u hu]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hPrepEq, hPrepAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hPrepAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hConfAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hConfAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hCanAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hCanAuth u k hu hmem]
      · intro u k hu hmem
        by_cases hks : k = s
        · subst hks; exact hDec
        · have hbeqK : (k == s) = false := beq_false_of_ne hks
          simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
          exact hEffAuth u k hu hmem
      · intro u k hu ht hnoConf
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte] at hnoConf
          exact absurd hConfTerm (hnoConf s)
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
      · intro u s1 s2 hu hne hm1 hm2
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hPrepEq] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
    | honestApplyCancel hHonest hDec hStep =>
      rename_i v s v'
      have ⟨hPrepEq, hComEq⟩ := honestApply_preserves_prepared_and_commit hStep
      have hTermFn := honestApply_cancel_terminal_eq hStep
      have hOldTermNone : (sys0.validators v).terminal s = .none := by
        unfold honestApply at hStep
        split at hStep
        · contradiction
        · rename_i hguard
          simp only [Bool.or_eq_true, bne_iff_ne, not_or] at hguard
          cases ht : (sys0.validators v).terminal s with
          | none => rfl
          | confirm => exact absurd (by simp [ht]) hguard.1
          | cancel => exact absurd (by simp [ht]) hguard.1
      refine ⟨?_, ?_, ?_, ?_, hEffAuth, hLockQ, hConfQ, hCanQ, hEffQ, ?_, ?_⟩
      · intro u hu
        by_cases huv : u = v
        · subst huv; simp [honestApply_preserves_safe _ _ _ _ (hSafe u hu) hStep]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hSafe u hu]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hPrepEq, hPrepAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hPrepAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hConfAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hConfAuth u k hu hmem]
      · intro u k hu hmem
        by_cases huv : u = v
        · subst huv; simp [hComEq, hCanAuth u k hu hmem]
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp [hbeq, hCanAuth u k hu hmem]
      · intro u k hu ht hnoConf
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte] at ht hnoConf
          by_cases hks : k = s
          · subst hks; exact hDec
          · have hbeqK : (k == s) = false := beq_false_of_ne hks
            rw [hTermFn k] at ht
            simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at ht
            have hOldNoConf : ∀ j, (sys0.validators u).terminal j ≠ .confirm := by
              intro j hj
              by_cases hjs : j = s
              · subst hjs; rw [hOldTermNone] at hj; contradiction
              · have hbeqJ : (j == s) = false := beq_false_of_ne hjs
                have hnj := hnoConf j
                rw [hTermFn j] at hnj
                simp only [hbeqJ, Bool.false_eq_true, ↓reduceIte] at hnj
                exact hnj hj
            exact hCanCause u k hu ht hOldNoConf
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at ht hnoConf
          exact hCanCause u k hu ht hnoConf
      · intro u s1 s2 hu hne hm1 hm2
        by_cases huv : u = v
        · subst huv
          simp only [beq_self_eq_true, ↓reduceIte, hPrepEq] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
        · have hbeq : (u == v) = false := beq_false_of_ne huv
          simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hm1 hm2
          exact hTwoPrep u s1 s2 hu hne hm1 hm2
    | byzApplyConfirm hByz =>
      rename_i v s
      refine ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, ?_, hLockQ, hConfQ, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
      intro u k hu hmem
      by_cases hks : k = s
      · subst hks
        simp only [beq_self_eq_true, ↓reduceIte, List.mem_cons] at hmem
        rcases hmem with rfl | hold
        · exact absurd hByz hu
        · exact hEffAuth u k hu hold
      · have hbeqK : (k == s) = false := beq_false_of_ne hks
        simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hmem
        exact hEffAuth u k hu hmem
    | byzApplyCancel _ =>
      exact ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, hEffAuth, hLockQ, hConfQ, hCanQ, hEffQ, hCanCause, hTwoPrep⟩
    | formEffectsQc hQ =>
      rename_i s
      have ⟨vh, hvhMem, hvhHon⟩ := hasQuorum_has_honest univ byz _ huniv_nd hn hbyz_len hQ
      have hDecS : sys0.confirmDecisionQc s = true := hEffAuth vh s hvhHon hvhMem
      refine ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, hEffAuth, hLockQ, hConfQ, hCanQ, ?_, hCanCause, hTwoPrep⟩
      intro k hk
      by_cases hks : k = s
      · subst hks; exact hDecS
      · have hbeqK : (k == s) = false := beq_false_of_ne hks
        simp only [hbeqK, Bool.false_eq_true, ↓reduceIte] at hk
        exact hEffQ k hk
    | formCancelApplyQc _ =>
      exact ⟨hSafe, hPrepAuth, hConfAuth, hCanAuth, hEffAuth, hLockQ, hConfQ, hCanQ, hEffQ, hCanCause, hTwoPrep⟩

/-- `EffectsWithoutConfirm` over all reachable system states (`n ≥ 4`, unbounded depth):
    no swap can gather an `effects_qc` without a `confirm_decision_qc`. -/
theorem fastswap_effects_requires_confirm
    (univ byz : List Nat)
    (huniv_nd : univ.Nodup) (hn : univ.length ≥ 4)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (sys : SystemState) (hr : SystemReachable univ byz sys) (s : Nat)
    (hEff : sys.effectsQc s = true) :
    sys.confirmDecisionQc s = true := by
  have hInv := systemReachable_inv univ byz huniv_nd hn hbyz_len sys hr
  exact hInv.2.2.2.2.2.2.2.2.1 s hEff

/-- `ConflictingDecisionCertificates` over all reachable system states (`n ≥ 4`, unbounded depth):
    no swap can obtain both `confirm_decision_qc` and `cancel_decision_qc`. -/
theorem fastswap_reachable_no_conflicting_decision_qcs
    (univ byz : List Nat)
    (huniv_nd : univ.Nodup) (hn : univ.length ≥ 4)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (sys : SystemState) (hr : SystemReachable univ byz sys) (s : Nat)
    (hConf : sys.confirmDecisionQc s = true)
    (hCan : sys.cancelDecisionQc s = true) :
    False := by
  have hInv := systemReachable_inv univ byz huniv_nd hn hbyz_len sys hr
  rcases hInv with ⟨hSafe, _, hConfAuth, hCanAuth, _, _, hConfQ, hCanQ, _, _, _⟩
  rcases (hConfQ s hConf).2 with ⟨q1, hq1_nd, hq1_sub, hq1_len⟩
  rcases hCanQ s hCan with ⟨q2, hq2_nd, hq2_sub, hq2_len⟩
  rcases fastswap_quorum_intersection_honest univ q1 q2 byz
    huniv_nd hn hq1_nd hq2_nd
    (fun v hv => (hq1_sub v hv).1) (fun v hv => (hq2_sub v hv).1)
    hq1_len hq2_len hbyz_len with ⟨v, hv1, hv2, hhonest⟩
  have hcv := (hConfAuth v s hhonest (hq1_sub v hv1).2).1
  have hkv := hCanAuth v s hhonest (hq2_sub v hv2).2
  exact (hSafe v hhonest).2.2.2.1 s hcv hkv

/-- `ConflictingObjectConsumed` over all reachable system states (`n ≥ 4`, unbounded depth):
    with the `#461` consumed-input guard in `honestPrepare`, two distinct conflicting swaps
    `s1 ≠ s2` CANNOT both gather an `effects_qc`. -/
theorem fastswap_no_conflicting_effects_qcs
    (univ byz : List Nat)
    (huniv_nd : univ.Nodup) (hn : univ.length ≥ 4)
    (hbyz_len : byz.length ≤ faultTolerance univ.length)
    (sys : SystemState) (hr : SystemReachable univ byz sys)
    (s1 s2 : Nat) (hne : s1 ≠ s2)
    (hEff1 : sys.effectsQc s1 = true)
    (hEff2 : sys.effectsQc s2 = true) :
    False := by
  have hInv := systemReachable_inv univ byz huniv_nd hn hbyz_len sys hr
  rcases hInv with ⟨_, hPrepAuth, _, _, _, hLockQ, hConfQ, _, hEffQ, _, hTwoPrep⟩
  have hConf1 : sys.confirmDecisionQc s1 = true := hEffQ s1 hEff1
  have hConf2 : sys.confirmDecisionQc s2 = true := hEffQ s2 hEff2
  have hLock1 : sys.lockQc s1 = true := (hConfQ s1 hConf1).1
  have hLock2 : sys.lockQc s2 = true := (hConfQ s2 hConf2).1
  rcases hLockQ s1 hLock1 with ⟨q1, hq1_nd, hq1_sub, hq1_len⟩
  rcases hLockQ s2 hLock2 with ⟨q2, hq2_nd, hq2_sub, hq2_len⟩
  rcases fastswap_quorum_intersection_honest univ q1 q2 byz
    huniv_nd hn hq1_nd hq2_nd
    (fun v hv => (hq1_sub v hv).1) (fun v hv => (hq2_sub v hv).1)
    hq1_len hq2_len hbyz_len with ⟨v, hv1, hv2, hhonest⟩
  have hp1 : s1 ∈ (sys.validators v).preparedSwaps := hPrepAuth v s1 hhonest (hq1_sub v hv1).2
  have hp2 : s2 ∈ (sys.validators v).preparedSwaps := hPrepAuth v s2 hhonest (hq2_sub v hv2).2
  rcases hTwoPrep v s1 s2 hhonest hne hp1 hp2 with hCan1 | hCan2
  · exact fastswap_reachable_no_conflicting_decision_qcs univ byz huniv_nd hn hbyz_len sys hr s1 hConf1 hCan1
  · exact fastswap_reachable_no_conflicting_decision_qcs univ byz huniv_nd hn hbyz_len sys hr s2 hConf2 hCan2

end FastSwapModel
