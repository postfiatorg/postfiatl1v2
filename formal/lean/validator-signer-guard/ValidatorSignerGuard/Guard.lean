/-
  Hand-written model of the persist-before-sign consensus round guard from
  `crates/node/src/validator_signer_guard.rs`.

  Models chain-domain binding, operator `min_height` floor, per-family monotonic
  `(height, view)` marks, anti-equivocation (`validator_signer_double_sign`),
  bounded family table (`MAX_FAMILIES = 512`, no history eviction), bounded
  step-advance allowance (`ALLOWANCE_STEPS_PER_SECOND = 8`, `ALLOWANCE_CAP = 28_800`),
  and persistence-failure poisoning.

  This is a model, not verification of the Rust code. See `README.md`.
-/

namespace ValidatorSignerGuard

/-- Maximum tracked signing families (`MAX_FAMILIES`). -/
def maxFamilies : Nat := 512

/-- Allowance refill rate in steps per second (`ALLOWANCE_STEPS_PER_SECOND`). -/
def allowanceStepsPerSecond : Nat := 8

/-- Allowance cap in whole steps (`ALLOWANCE_CAP = 8 * 3600 = 28800`). -/
def allowanceCap : Nat := allowanceStepsPerSecond * 3600

/-- Allowance cap in milli-steps (`ALLOWANCE_CAP * 1000`). -/
def allowanceCapMilli : Nat := allowanceCap * 1000

/-- Chain domain pinned at guard initialization (`GuardDomain`). -/
structure GuardDomain where
  chainId : String
  genesisHash : String
  deriving DecidableEq, Repr

/-- Per-family recorded highest round and message digest (`Mark`). -/
structure Mark where
  height : Nat
  view : Nat
  messageDigest : String
  deriving DecidableEq, Repr

/-- Lexicographic strict order on consensus `(height, view)` rounds. -/
def roundLt (a b : Nat × Nat) : Bool :=
  a.1 < b.1 || (a.1 == b.1 && a.2 < b.2)

/-- Lexicographic weak order on consensus `(height, view)` rounds. -/
def roundLe (a b : Nat × Nat) : Bool :=
  a == b || roundLt a b

/-- Refilling step-advance allowance (`Allowance`). -/
structure Allowance where
  milliSteps : Nat
  atMs : Nat
  deriving DecidableEq, Repr

def Allowance.full (nowMs : Nat) : Allowance :=
  { milliSteps := allowanceCapMilli, atMs := nowMs }

def Allowance.at (a : Allowance) (nowMs : Nat) : Allowance :=
  let elapsed := nowMs - a.atMs
  let refilled := a.milliSteps + elapsed * allowanceStepsPerSecond
  { milliSteps := min refilled allowanceCapMilli
    atMs := max nowMs a.atMs }

/-- Steps a request at `round` advances past `top` (`advance_cost`). -/
def advanceCost (top round : Nat × Nat) : Nat :=
  if round.1 > top.1 then
    (round.1 - top.1) + round.2
  else if round.1 == top.1 && round.2 > top.2 then
    round.2 - top.2
  else
    0

/-- Guard state (`State` + `consensus_poisoned`). -/
structure GuardState where
  domain : GuardDomain
  minHeight : Option Nat
  families : List (String × Mark)
  allowance : Allowance
  poisoned : Bool
  deriving DecidableEq, Repr

/-- Look up the recorded mark for a signing family. -/
def lookupFamily : List (String × Mark) → String → Option Mark
  | [], _ => none
  | (f, m) :: rest, target => if f == target then some m else lookupFamily rest target

/-- Insert or update a family mark without ever discarding other families. -/
def upsertFamily : List (String × Mark) → String → Mark → List (String × Mark)
  | [], f, m => [(f, m)]
  | (k, v) :: rest, f, m => if k == f then (k, m) :: rest else (k, v) :: upsertFamily rest f m

/-- Compute the maximum `(height, view)` across all recorded family marks. -/
def maxFamilyRound : List (String × Mark) → Nat × Nat
  | [] => (0, 0)
  | (_, m) :: rest =>
    let r := maxFamilyRound rest
    if roundLt r (m.height, m.view) then (m.height, m.view) else r

/-- Highest round recorded or floored by `minHeight`. -/
def GuardState.top (st : GuardState) : Nat × Nat :=
  let marked := maxFamilyRound st.families
  match st.minHeight with
  | none => marked
  | some floor =>
    let fl := (floor - 1, 0)
    if roundLt marked fl then fl else marked

/-- Well-formedness invariant: unique family keys, bounded count, bounded allowance. -/
def GuardState.Valid (st : GuardState) : Prop :=
  (st.families.map Prod.fst).Nodup ∧
  st.families.length ≤ maxFamilies ∧
  st.allowance.milliSteps ≤ allowanceCapMilli

/-- Signing guard request (`decode_slot` output + persistence success flag). -/
structure SignRequest where
  domain : GuardDomain
  family : String
  height : Nat
  view : Nat
  messageDigest : String
  nowMs : Nat
  persistOk : Bool
  deriving DecidableEq, Repr

/-- Outcome of checking a signing request against `GuardState`. -/
inductive GuardOutcome where
  | allowed (next : GuardState)
  | refused (code : String) (next : GuardState)
  deriving DecidableEq, Repr

/-- Whether `height` is strictly below an optional `minHeight` floor. -/
def belowMinHeight (minHeight : Option Nat) (height : Nat) : Bool :=
  match minHeight with
  | some fl => decide (height < fl)
  | none => false

/-- Models `SignerGuard::reserve` in `crates/node/src/validator_signer_guard.rs`. -/
def checkConsensus (st : GuardState) (req : SignRequest) : GuardOutcome :=
  if st.poisoned then
    .refused "validator_signer_state_unavailable" st
  else if req.domain != st.domain then
    .refused "validator_signer_domain_refused" st
  else if belowMinHeight st.minHeight req.height then
    .refused "validator_signer_stale_round" st
  else
    let newMark : Mark := { height := req.height, view := req.view, messageDigest := req.messageDigest }
    match lookupFamily st.families req.family with
    | some old =>
      if roundLt (req.height, req.view) (old.height, old.view) then
        .refused "validator_signer_stale_round" st
      else if (req.height, req.view) == (old.height, old.view) then
        if req.messageDigest == old.messageDigest then
          .allowed st
        else
          .refused "validator_signer_double_sign" st
      else
        let al := st.allowance.at req.nowMs
        let cost := advanceCost st.top (req.height, req.view)
        if cost * 1000 > al.milliSteps then
          .refused "validator_signer_advance_refused" st
        else if !req.persistOk then
          .refused "validator_signer_state_unavailable" { st with poisoned := true }
        else
          .allowed {
            st with
            families := upsertFamily st.families req.family newMark
            allowance := { milliSteps := al.milliSteps - cost * 1000, atMs := al.atMs }
          }
    | none =>
      if st.families.length ≥ maxFamilies then
        .refused "validator_signer_state_full" st
      else
        let al := st.allowance.at req.nowMs
        let cost := advanceCost st.top (req.height, req.view)
        if cost * 1000 > al.milliSteps then
          .refused "validator_signer_advance_refused" st
        else if !req.persistOk then
          .refused "validator_signer_state_unavailable" { st with poisoned := true }
        else
          .allowed {
            st with
            families := upsertFamily st.families req.family newMark
            allowance := { milliSteps := al.milliSteps - cost * 1000, atMs := al.atMs }
          }

theorem guard_rejects_when_poisoned (st : GuardState) (req : SignRequest)
    (hp : st.poisoned = true) :
    checkConsensus st req = .refused "validator_signer_state_unavailable" st := by
  simp [checkConsensus, hp]

theorem guard_rejects_wrong_domain (st : GuardState) (req : SignRequest)
    (hp : st.poisoned = false) (hd : req.domain ≠ st.domain) :
    checkConsensus st req = .refused "validator_signer_domain_refused" st := by
  have hne : (req.domain != st.domain) = true := bne_iff_ne.mpr hd
  simp [checkConsensus, hp, hne]

theorem guard_rejects_below_min_height (st : GuardState) (req : SignRequest) (fl : Nat)
    (hp : st.poisoned = false) (hd : req.domain = st.domain)
    (hfl : st.minHeight = some fl) (hlt : req.height < fl) :
    checkConsensus st req = .refused "validator_signer_stale_round" st := by
  simp [checkConsensus, belowMinHeight, hp, hd, hfl, hlt]

theorem guard_rejects_regression (st : GuardState) (req : SignRequest) (old : Mark)
    (hp : st.poisoned = false) (hd : req.domain = st.domain)
    (hfl : belowMinHeight st.minHeight req.height = false)
    (hlook : lookupFamily st.families req.family = some old)
    (hreg : roundLt (req.height, req.view) (old.height, old.view) = true) :
    checkConsensus st req = .refused "validator_signer_stale_round" st := by
  simp [checkConsensus, hp, hd, hfl, hlook, hreg]

/-- Single-step anti-equivocation check: when a family currently holds a mark at
    `(height, view, oldDigest)`, signing any different `messageDigest` at that same
    `(height, view)` is refused with `"validator_signer_double_sign"` (see
    `guard_no_double_sign_reachable` below for the trace-level theorem). -/
theorem guard_no_double_sign (st : GuardState) (req : SignRequest) (old : Mark)
    (hp : st.poisoned = false) (hd : req.domain = st.domain)
    (hfl : belowMinHeight st.minHeight req.height = false)
    (hlook : lookupFamily st.families req.family = some old)
    (hh : req.height = old.height) (hv : req.view = old.view)
    (hdiff : req.messageDigest ≠ old.messageDigest) :
    checkConsensus st req = .refused "validator_signer_double_sign" st := by
  unfold checkConsensus
  have hltFalse : roundLt (req.height, req.view) (old.height, old.view) = false := by
    simp [roundLt, hh, hv]
  have hmsgFalse : (req.messageDigest == old.messageDigest) = false := beq_false_of_ne hdiff
  rw [hp, hd, hfl, hlook]
  dsimp only
  rw [hltFalse, hh, hv, hmsgFalse]
  simp

/-- Re-signing the exact same `(height, view, messageDigest)` is idempotent and leaves state unchanged. -/
theorem guard_idempotent_same_message (st : GuardState) (req : SignRequest) (old : Mark)
    (hp : st.poisoned = false) (hd : req.domain = st.domain)
    (hfl : belowMinHeight st.minHeight req.height = false)
    (hlook : lookupFamily st.families req.family = some old)
    (hh : req.height = old.height) (hv : req.view = old.view)
    (hsame : req.messageDigest = old.messageDigest) :
    checkConsensus st req = .allowed st := by
  unfold checkConsensus
  have hltFalse : roundLt (req.height, req.view) (old.height, old.view) = false := by
    simp [roundLt, hh, hv]
  rw [hp, hd, hfl, hlook]
  dsimp only
  rw [hltFalse, hh, hv, hsame]
  simp

private theorem upsertFamily_lookup_self (fs : List (String × Mark)) (f : String) (m : Mark) :
    lookupFamily (upsertFamily fs f m) f = some m := by
  induction fs with
  | nil => simp [upsertFamily, lookupFamily]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = f
    · subst hk; simp [upsertFamily, lookupFamily]
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp [upsertFamily, lookupFamily, hbeq, ih]

private theorem upsertFamily_lookup_other (fs : List (String × Mark)) (f g : String) (m : Mark)
    (hne : g ≠ f) :
    lookupFamily (upsertFamily fs f m) g = lookupFamily fs g := by
  induction fs with
  | nil =>
    have hbeq : (f == g) = false := beq_false_of_ne (Ne.symm hne)
    simp [upsertFamily, lookupFamily, hbeq]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = f
    · subst hk
      have hbeq : (k == g) = false := beq_false_of_ne (Ne.symm hne)
      simp [upsertFamily, lookupFamily, hbeq]
    · have hbeqF : (k == f) = false := beq_false_of_ne hk
      by_cases hkg : k = g
      · subst hkg; simp [upsertFamily, lookupFamily, hbeqF]
      · have hbeqG : (k == g) = false := beq_false_of_ne hkg
        simp [upsertFamily, lookupFamily, hbeqF, hbeqG, ih]

private theorem upsertFamily_len_existing (fs : List (String × Mark)) (f : String) (old m : Mark)
    (hlook : lookupFamily fs f = some old) :
    (upsertFamily fs f m).length = fs.length := by
  induction fs with
  | nil => simp [lookupFamily] at hlook
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = f
    · subst hk; simp [upsertFamily]
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp only [lookupFamily, hbeq, Bool.false_eq_true, ↓reduceIte] at hlook
      simp [upsertFamily, hbeq, ih hlook]

private theorem upsertFamily_len_new (fs : List (String × Mark)) (f : String) (m : Mark)
    (hlook : lookupFamily fs f = none) :
    (upsertFamily fs f m).length = fs.length + 1 := by
  induction fs with
  | nil => simp [upsertFamily]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = f
    · subst hk; simp [lookupFamily] at hlook
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp only [lookupFamily, hbeq, Bool.false_eq_true, ↓reduceIte] at hlook
      simp [upsertFamily, hbeq, ih hlook]

private theorem mem_map_fst_upsertFamily (fs : List (String × Mark)) (f x : String) (m : Mark) :
    x ∈ (upsertFamily fs f m).map Prod.fst ↔ x = f ∨ x ∈ fs.map Prod.fst := by
  induction fs with
  | nil => simp [upsertFamily]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    by_cases hk : k = f
    · subst hk; simp [upsertFamily]
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp only [upsertFamily, hbeq, Bool.false_eq_true, ↓reduceIte, List.map_cons, List.mem_cons, ih]
      constructor
      · intro h
        rcases h with rfl | h1 | h2
        · exact Or.inr (Or.inl rfl)
        · exact Or.inl h1
        · exact Or.inr (Or.inr h2)
      · intro h
        rcases h with h1 | rfl | h2
        · exact Or.inr (Or.inl h1)
        · exact Or.inl rfl
        · exact Or.inr (Or.inr h2)

private theorem upsertFamily_preserves_nodup (fs : List (String × Mark)) (f : String) (m : Mark)
    (hnd : (fs.map Prod.fst).Nodup) :
    ((upsertFamily fs f m).map Prod.fst).Nodup := by
  induction fs with
  | nil => simp [upsertFamily]
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    simp only [List.map_cons, List.nodup_cons] at hnd
    rcases hnd with ⟨hk_not, htl_nd⟩
    by_cases hk : k = f
    · subst hk; simp [upsertFamily, List.nodup_cons, hk_not, htl_nd]
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp only [upsertFamily, hbeq, Bool.false_eq_true, ↓reduceIte, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih htl_nd⟩
      intro hmem
      rw [mem_map_fst_upsertFamily] at hmem
      rcases hmem with rfl | htl
      · exact hk rfl
      · exact hk_not htl

theorem allowance_at_bounded (a : Allowance) (nowMs : Nat) :
    (a.at nowMs).milliSteps ≤ allowanceCapMilli := by
  unfold Allowance.at
  exact Nat.min_le_right _ _

private theorem roundLt_trans (a b c : Nat × Nat)
    (hab : roundLt a b = true) (hbc : roundLt b c = true) :
    roundLt a c = true := by
  unfold roundLt at *
  simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at *
  omega

private theorem roundLt_total_le (a b : Nat × Nat) (h : roundLt a b = false) :
    roundLe b a = true := by
  rcases a with ⟨a1, a2⟩
  rcases b with ⟨b1, b2⟩
  unfold roundLt at h
  unfold roundLe roundLt
  simp only [Bool.or_eq_false_iff, Bool.and_eq_false_iff, decide_eq_false_iff_not, beq_eq_false_iff_ne] at h
  simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq, Prod.mk.injEq]
  by_cases h1 : b1 < a1
  · exact Or.inr (Or.inl h1)
  · have heq1 : b1 = a1 := by omega
    rcases h.2 with hne | hge
    · exact absurd heq1.symm hne
    · by_cases h2 : b2 < a2
      · exact Or.inr (Or.inr ⟨heq1, h2⟩)
      · exact Or.inl ⟨heq1, by omega⟩

private theorem lookupFamily_le_maxFamilyRound (fs : List (String × Mark)) (f : String) (m : Mark)
    (hlook : lookupFamily fs f = some m) :
    roundLe (m.height, m.view) (maxFamilyRound fs) = true := by
  induction fs with
  | nil => simp [lookupFamily] at hlook
  | cons hd tl ih =>
    rcases hd with ⟨k, v⟩
    simp only [lookupFamily] at hlook
    simp only [maxFamilyRound]
    by_cases hk : k = f
    · subst hk
      simp only [beq_self_eq_true, ↓reduceIte, Option.some.injEq] at hlook
      subst hlook
      split
      · unfold roundLe; simp
      · rename_i hnot
        exact roundLt_total_le _ _ (Bool.eq_false_iff.mpr hnot)
    · have hbeq : (k == f) = false := beq_false_of_ne hk
      simp only [hbeq, Bool.false_eq_true, ↓reduceIte] at hlook
      have hih := ih hlook
      split
      · rename_i hlt
        unfold roundLe at hih ⊢
        simp only [Bool.or_eq_true, beq_iff_eq] at hih ⊢
        rcases hih with heq | hlt2
        · rw [heq]; exact Or.inr hlt
        · exact Or.inr (roundLt_trans _ _ _ hlt2 hlt)
      · exact hih

private theorem advanceCost_eq_zero_of_roundLe (a b : Nat × Nat) (hle : roundLe a b = true) :
    advanceCost b a = 0 := by
  rcases a with ⟨a1, a2⟩
  rcases b with ⟨b1, b2⟩
  unfold roundLe roundLt at hle
  unfold advanceCost
  simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq, Prod.mk.injEq] at hle
  split
  · rename_i hgt
    rcases hle with ⟨rfl, rfl⟩ | hlt | ⟨rfl, hlt⟩ <;> omega
  · split
    · rename_i _ h2
      simp only [Bool.and_eq_true, beq_iff_eq, decide_eq_true_eq] at h2
      rcases hle with ⟨rfl, rfl⟩ | hlt | ⟨rfl, hlt⟩ <;> omega
    · rfl

private theorem lookupFamily_le_top (st : GuardState) (f : String) (m : Mark)
    (hlook : lookupFamily st.families f = some m) :
    roundLe (m.height, m.view) st.top = true := by
  have h1 := lookupFamily_le_maxFamilyRound st.families f m hlook
  unfold GuardState.top
  cases st.minHeight with
  | none => exact h1
  | some fl =>
    dsimp only
    split
    · rename_i hlt
      unfold roundLe at h1 ⊢
      simp only [Bool.or_eq_true, beq_iff_eq] at h1 ⊢
      rcases h1 with heq | hlt2
      · rw [heq]; exact Or.inr hlt
      · exact Or.inr (roundLt_trans _ _ _ hlt2 hlt)
    · exact h1

/-- Any allowed step preserves `GuardState.Valid` (unique families, `≤ 512` families,
    and allowance `≤ ALLOWANCE_CAP * 1000`), bounds the advance cost by `allowanceCap`,
    records the new mark for `req.family`, and preserves every other family's mark unchanged
    (no history eviction). -/
theorem guard_allowed_preserves_valid_and_bounds_advance
    (st st' : GuardState) (req : SignRequest)
    (hval : st.Valid)
    (h : checkConsensus st req = .allowed st') :
    st'.Valid ∧
    advanceCost st.top (req.height, req.view) ≤ allowanceCap ∧
    lookupFamily st'.families req.family =
      some { height := req.height, view := req.view, messageDigest := req.messageDigest } ∧
    (∀ g, g ≠ req.family → lookupFamily st'.families g = lookupFamily st.families g) := by
  rcases hval with ⟨hnd, hlen, hal⟩
  unfold checkConsensus at h
  split at h
  · contradiction
  · split at h
    · contradiction
    · split at h
      · contradiction
      · dsimp only at h
        cases hlook : lookupFamily st.families req.family with
        | some old =>
          rw [hlook] at h
          dsimp only at h
          split at h
          · contradiction
          · split at h
            · rename_i heq
              split at h
              · rename_i hmsg
                injection h with hst'
                subst hst'
                simp only [beq_iff_eq, Prod.mk.injEq] at heq hmsg
                rcases heq with ⟨hh, hv⟩
                have hleTop := lookupFamily_le_top st req.family old hlook
                have hcost0 : advanceCost st.top (req.height, req.view) = 0 := by
                  rw [hh, hv]
                  exact advanceCost_eq_zero_of_roundLe (old.height, old.view) st.top hleTop
                have hmarkEq : old = { height := req.height, view := req.view, messageDigest := req.messageDigest } := by
                  cases old
                  simp_all
                exact ⟨⟨hnd, hlen, hal⟩, by omega, by rw [hlook, hmarkEq], fun _ _ => rfl⟩
              · contradiction
            · split at h
              · contradiction
              · rename_i hcost
                split at h
                · contradiction
                · injection h with hst'
                  subst hst'
                  let nm : Mark := { height := req.height, view := req.view, messageDigest := req.messageDigest }
                  have halBound := allowance_at_bounded st.allowance req.nowMs
                  have hlen' : (upsertFamily st.families req.family nm).length = st.families.length :=
                    upsertFamily_len_existing st.families req.family old nm hlook
                  refine ⟨⟨upsertFamily_preserves_nodup _ _ nm hnd, by dsimp only [nm] at hlen' ⊢; omega, by dsimp only; omega⟩, ?_,
                    upsertFamily_lookup_self _ _ nm, fun g hne => upsertFamily_lookup_other _ _ g nm hne⟩
                  unfold allowanceCapMilli at *
                  omega
        | none =>
          rw [hlook] at h
          dsimp only at h
          split at h
          · contradiction
          · rename_i hcap
            split at h
            · contradiction
            · rename_i hcost
              split at h
              · contradiction
              · injection h with hst'
                subst hst'
                let nm : Mark := { height := req.height, view := req.view, messageDigest := req.messageDigest }
                have halBound := allowance_at_bounded st.allowance req.nowMs
                have hlen' : (upsertFamily st.families req.family nm).length = st.families.length + 1 :=
                  upsertFamily_len_new st.families req.family nm hlook
                refine ⟨⟨upsertFamily_preserves_nodup _ _ nm hnd, by dsimp only [nm] at hlen' ⊢; omega, by dsimp only; omega⟩, ?_,
                  upsertFamily_lookup_self _ _ nm, fun g hne => upsertFamily_lookup_other _ _ g nm hne⟩
                unfold allowanceCapMilli at *
                omega

/-- One allowed consensus step in `SignerGuard`. -/
inductive GuardStep : GuardState → GuardState → Prop where
  | allow {st st' : GuardState} {req : SignRequest}
      (h : checkConsensus st req = .allowed st') : GuardStep st st'

/-- Reflexive-transitive reachability over allowed consensus steps. -/
inductive GuardReachable : GuardState → GuardState → Prop where
  | refl (st : GuardState) : GuardReachable st st
  | step {st₁ st₂ st₃ : GuardState}
      (hr : GuardReachable st₁ st₂) (hs : GuardStep st₂ st₃) : GuardReachable st₁ st₃

/-- Mark monotonicity relation: `m₂` is at a strictly higher `(height, view)` than `m₁`,
    or at the exact same `(height, view)` with identical `messageDigest`. -/
def markMono (m₁ m₂ : Mark) : Prop :=
  roundLt (m₁.height, m₁.view) (m₂.height, m₂.view) = true ∨
  ((m₁.height, m₁.view) = (m₂.height, m₂.view) ∧ m₁.messageDigest = m₂.messageDigest)

private theorem markMono_trans {a b c : Mark} (hab : markMono a b) (hbc : markMono b c) :
    markMono a c := by
  unfold markMono at *
  rcases hab with hlt1 | ⟨heq1, hd1⟩
  · rcases hbc with hlt2 | ⟨heq2, _⟩
    · exact Or.inl (roundLt_trans _ _ _ hlt1 hlt2)
    · rw [← heq2]; exact Or.inl hlt1
  · rcases hbc with hlt2 | ⟨heq2, hd2⟩
    · rw [heq1]; exact Or.inl hlt2
    · exact Or.inr ⟨heq1.trans heq2, hd1.trans hd2⟩

/-- Every single allowed `GuardStep` preserves every previously recorded family mark
    monotonically: the family stays present and its mark either advances strictly in
    `(height, view)` or remains at the exact same `(height, view, messageDigest)`. -/
theorem guardStep_mark_mono {st st' : GuardState} (hs : GuardStep st st')
    (f : String) (m₁ : Mark) (hlook : lookupFamily st.families f = some m₁) :
    ∃ m₂, lookupFamily st'.families f = some m₂ ∧ markMono m₁ m₂ := by
  cases hs with
  | allow h =>
    rename_i req
    unfold checkConsensus at h
    split at h; · contradiction
    split at h; · contradiction
    split at h; · contradiction
    dsimp only at h
    cases hreq : lookupFamily st.families req.family with
    | some old =>
      rw [hreq] at h; dsimp only at h
      split at h; · contradiction
      rename_i hnotlt
      split at h
      · split at h
        · injection h with hst'; subst hst'
          exact ⟨m₁, hlook, Or.inr ⟨rfl, rfl⟩⟩
        · contradiction
      · rename_i hne_round
        split at h; · contradiction
        split at h; · contradiction
        injection h with hst'; subst hst'
        by_cases hf : f = req.family
        · subst hf
          rw [hlook] at hreq
          injection hreq with hmeq
          subst hmeq
          refine ⟨{ height := req.height, view := req.view, messageDigest := req.messageDigest },
            upsertFamily_lookup_self _ _ _, Or.inl ?_⟩
          have hle := roundLt_total_le (req.height, req.view) (m₁.height, m₁.view) (Bool.eq_false_iff.mpr hnotlt)
          unfold roundLe at hle
          simp only [Bool.or_eq_true, beq_iff_eq] at hle hne_round
          rcases hle with heq | hlt
          · exact absurd heq.symm hne_round
          · exact hlt
        · refine ⟨m₁, ?_, Or.inr ⟨rfl, rfl⟩⟩
          rw [upsertFamily_lookup_other _ _ _ _ hf]
          exact hlook
    | none =>
      rw [hreq] at h; dsimp only at h
      split at h; · contradiction
      split at h; · contradiction
      split at h; · contradiction
      injection h with hst'; subst hst'
      have hf : f ≠ req.family := by
        intro heq; subst heq; rw [hlook] at hreq; contradiction
      refine ⟨m₁, ?_, Or.inr ⟨rfl, rfl⟩⟩
      rw [upsertFamily_lookup_other _ _ _ _ hf]
      exact hlook

/-- Trace-level mark monotonicity across arbitrary sequences of allowed steps. -/
theorem guardReachable_mark_mono {st st' : GuardState} (hr : GuardReachable st st')
    (f : String) (m₁ : Mark) (hlook : lookupFamily st.families f = some m₁) :
    ∃ m₂, lookupFamily st'.families f = some m₂ ∧ markMono m₁ m₂ := by
  induction hr with
  | refl => exact ⟨m₁, hlook, Or.inr ⟨rfl, rfl⟩⟩
  | step _ hs ih =>
    rcases ih with ⟨m₂, hl2, hm12⟩
    rcases guardStep_mark_mono hs f m₂ hl2 with ⟨m₃, hl3, hm23⟩
    exact ⟨m₃, hl3, markMono_trans hm12 hm23⟩

/-- Trace-level anti-equivocation theorem: once `req₁` is allowed at `st → st₁`,
    over ANY reachable sequence `GuardReachable st₁ st₂`, no request `req₂` for the
    same `(family, height, view)` with a different `messageDigest` can ever be allowed. -/
theorem guard_no_double_sign_reachable
    (st st₁ st₂ st₃ : GuardState) (req₁ req₂ : SignRequest)
    (hval : st.Valid)
    (hallow1 : checkConsensus st req₁ = .allowed st₁)
    (hr : GuardReachable st₁ st₂)
    (hfam : req₂.family = req₁.family)
    (hh : req₂.height = req₁.height)
    (hv : req₂.view = req₁.view)
    (hdiff : req₂.messageDigest ≠ req₁.messageDigest) :
    checkConsensus st₂ req₂ ≠ .allowed st₃ := by
  have hmark1 : lookupFamily st₁.families req₁.family =
      some { height := req₁.height, view := req₁.view, messageDigest := req₁.messageDigest } :=
    (guard_allowed_preserves_valid_and_bounds_advance st st₁ req₁ hval hallow1).2.2.1
  rcases guardReachable_mark_mono hr req₁.family _ hmark1 with ⟨m₂, hl2, hmono⟩
  intro hallow2
  unfold checkConsensus at hallow2
  split at hallow2; · contradiction
  split at hallow2; · contradiction
  split at hallow2; · contradiction
  dsimp only at hallow2
  rw [hfam, hl2] at hallow2
  dsimp only at hallow2
  rcases hmono with hlt | ⟨heq, hdig⟩
  · have hreg : roundLt (req₂.height, req₂.view) (m₂.height, m₂.view) = true := by
      rw [hh, hv]; exact hlt
    simp [hreg] at hallow2
  · have hltF : roundLt (req₂.height, req₂.view) (m₂.height, m₂.view) = false := by
      rw [hh, hv, ← heq]; unfold roundLt; simp
    have heqB : ((req₂.height, req₂.view) == (m₂.height, m₂.view)) = true := by
      rw [hh, hv, ← heq]; simp
    have hmsgF : (req₂.messageDigest == m₂.messageDigest) = false := by
      rw [← hdig]; exact beq_false_of_ne hdiff
    simp [hltF, heqB, hmsgF] at hallow2

end ValidatorSignerGuard
