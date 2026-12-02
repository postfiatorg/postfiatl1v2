/-
  Hand-written Lean 4 model of the identity flag decision rule, two-owner
  byte-convergent replay admissibility, SHADOW_ONLY invariant, and incumbent
  protection from `docs/specs/identity-flag-pipeline-spec-20261023.md`.

  This is a model of the specification, not verification of pipeline code.
  See `README.md`.
-/

namespace IdentityFlags

/-- Typed `identity_flag` values (§3). -/
inductive FlagValue where
  | clear
  | flag
  deriving DecidableEq, Repr

/-- Pipeline deployment mode (§1, §3). -/
inductive EnforcementMode where
  | shadowOnly
  | binding
  deriving DecidableEq, Repr

/-- Two-owner replay input for one operator in a round (§2, §4, §5).
    `roundVoided` models round-voiding or batch-voiding failures (fewer than 4
    runs, stale/changed pins, or a padding-slot divergence in this operator's
    batch; see §5:206-208 and §9:346-348, 356, 360-363). A scoring-slot
    divergence on another operator does NOT set `roundVoided` for this operator. -/
structure OperatorEvalInput where
  packetPresent : Bool
  roundVoided : Bool
  primaryBytes : Option String
  secondaryBytes : Option String
  modelClass : Option FlagValue
  /-- `D(op)`: true iff the operator does NOT yet meet the strict entry profile. -/
  strictProfileNotMet : Bool
  /-- Whether the operator is already an incumbent validator. -/
  isIncumbent : Bool
  deriving DecidableEq, Repr

/-- Interim domain-only `D` (§4): `D(op) = (v3_identity_subscore != 80)`. -/
def interimStrictProfileNotMet (v3IdentitySubscore : Nat) : Bool :=
  v3IdentitySubscore != 80

/-- Admissibility check (§2, §5): packet present, round/batch not voided, and
    both independent owners produced identical non-empty output bytes. -/
def isAdmissible (inp : OperatorEvalInput) : Bool :=
  inp.packetPresent &&
  !inp.roundVoided &&
  match inp.primaryBytes, inp.secondaryBytes with
  | some p, some s => !p.isEmpty && p == s
  | _, _ => false

/-- Published `identity_flag(op)` rule (§4):
    `flag` iff `M` is admissible ∧ `M = flag` ∧ `D = true`; `clear` otherwise. -/
def computeIdentityFlag (inp : OperatorEvalInput) : FlagValue :=
  if isAdmissible inp && inp.strictProfileNotMet then
    match inp.modelClass with
    | some .flag => .flag
    | _ => .clear
  else
    .clear

/-- Effective seat/trust-view hold decision (§3):
    only applies in `binding` mode, to a non-incumbent with `identity_flag = flag`. -/
def effectiveSeatHold (mode : EnforcementMode) (inp : OperatorEvalInput) : Bool :=
  mode == .binding && !inp.isIncumbent && (computeIdentityFlag inp == .flag)

/-- Any published `flag` requires an admissible two-owner byte-convergent non-empty
    model classification of `flag` AND `D(op) = true` (strict profile not met). -/
theorem flag_requires_admissible_model_and_strict_profile_failure (inp : OperatorEvalInput)
    (h : computeIdentityFlag inp = .flag) :
    inp.packetPresent = true ∧
    inp.roundVoided = false ∧
    (∃ b, b.isEmpty = false ∧ inp.primaryBytes = some b ∧ inp.secondaryBytes = some b) ∧
    inp.modelClass = some .flag ∧
    inp.strictProfileNotMet = true := by
  unfold computeIdentityFlag at h
  split at h
  · rename_i hcond
    unfold isAdmissible at hcond
    simp only [Bool.and_eq_true, Bool.not_eq_true'] at hcond
    rcases hcond with ⟨⟨⟨hp, hrel⟩, hbytes⟩, hD⟩
    cases hpb : inp.primaryBytes with
    | none => rw [hpb] at hbytes; simp at hbytes
    | some p =>
      cases hsb : inp.secondaryBytes with
      | none => rw [hpb, hsb] at hbytes; simp at hbytes
      | some s =>
        rw [hpb, hsb] at hbytes
        dsimp only at hbytes
        simp only [Bool.and_eq_true, Bool.not_eq_true'] at hbytes
        rcases hbytes with ⟨hnonempty, heq⟩
        have hps : p = s := beq_iff_eq.mp heq
        subst hps
        cases hm : inp.modelClass with
        | none => rw [hm] at h; contradiction
        | some mv =>
          cases mv with
          | clear => rw [hm] at h; contradiction
          | flag => exact ⟨hp, hrel, ⟨p, hnonempty, rfl, rfl⟩, rfl, hD⟩
  · contradiction

/-- Fail-closed rule: missing packet, voided round/batch, missing owner bytes,
    empty owner bytes, or divergent owner bytes ALWAYS yield `clear`. -/
theorem missing_packet_never_flags (inp : OperatorEvalInput) (h : inp.packetPresent = false) :
    computeIdentityFlag inp = .clear := by
  simp [computeIdentityFlag, isAdmissible, h]

theorem voided_round_never_flags (inp : OperatorEvalInput) (h : inp.roundVoided = true) :
    computeIdentityFlag inp = .clear := by
  simp [computeIdentityFlag, isAdmissible, h]

theorem missing_owner_bytes_never_flags (inp : OperatorEvalInput)
    (h : inp.primaryBytes = none ∨ inp.secondaryBytes = none) :
    computeIdentityFlag inp = .clear := by
  rcases h with hp | hs
  · simp [computeIdentityFlag, isAdmissible, hp]
  · cases hpb : inp.primaryBytes <;> simp [computeIdentityFlag, isAdmissible, hpb, hs]

theorem empty_owner_bytes_never_flags (inp : OperatorEvalInput) (p s : String)
    (hp : inp.primaryBytes = some p) (hs : inp.secondaryBytes = some s)
    (hemp : p.isEmpty = true) :
    computeIdentityFlag inp = .clear := by
  simp [computeIdentityFlag, isAdmissible, hp, hs, hemp]

theorem divergent_replay_never_flags (inp : OperatorEvalInput) (p s : String)
    (hp : inp.primaryBytes = some p) (hs : inp.secondaryBytes = some s) (hne : p ≠ s) :
    computeIdentityFlag inp = .clear := by
  have hbeq : (p == s) = false := beq_false_of_ne hne
  simp [computeIdentityFlag, isAdmissible, hp, hs, hbeq]

/-- Strict-profile protection: any operator meeting the strict profile (`D = false`,
    e.g. verified domain with v3 identity sub-score 80 under interim `D`) NEVER flags. -/
theorem strict_profile_met_never_flags (inp : OperatorEvalInput) (hD : inp.strictProfileNotMet = false) :
    computeIdentityFlag inp = .clear := by
  simp [computeIdentityFlag, hD]

/-- Corollary of `strict_profile_met_never_flags` for interim v3 identity sub-score 80. -/
theorem verified_domain_interim_never_flags (inp : OperatorEvalInput)
    (hD : inp.strictProfileNotMet = interimStrictProfileNotMet 80) :
    computeIdentityFlag inp = .clear := by
  have hf : interimStrictProfileNotMet 80 = false := rfl
  rw [hf] at hD
  exact strict_profile_met_never_flags inp hD

/-- `SHADOW_ONLY` invariant (§1, §3): in shadow mode, no operator is ever held. -/
theorem shadow_only_never_holds (inp : OperatorEvalInput) :
    effectiveSeatHold .shadowOnly inp = false := by
  simp [effectiveSeatHold]

/-- Incumbent protection (§3): an incumbent validator is NEVER held even if flagged
    in binding mode. -/
theorem incumbent_never_held (mode : EnforcementMode) (inp : OperatorEvalInput)
    (hinc : inp.isIncumbent = true) :
    effectiveSeatHold mode inp = false := by
  simp [effectiveSeatHold, hinc]

end IdentityFlags
