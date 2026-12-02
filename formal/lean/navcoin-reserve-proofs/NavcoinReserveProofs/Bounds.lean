import NavcoinReserveProofs.Quorum

/-!
# Witness bounds

Hand-written model of `validate_witness_bounds`,
`validate_checkpoint_witness_bounds` and `validate_finality_ancestry_bounds`
(`crates/pftl_uniswap_proofs/src/lib.rs`), reduced to the lengths and counters
those functions read, and of the primary-market spread guardrail in
`verify_pftl_uniswap_receipt_witness_v1`.

Schema strings, hex decoding and everything that needs a hash or a signature
are not modelled.
-/

namespace NavcoinReserveProofs

/-- `MAX_COMMITTEE_MEMBERS`. -/
def maxCommitteeMembers : Nat := 64

/-- `MAX_FINALITY_ANCESTRY_STEPS`. -/
def maxFinalityAncestrySteps : Nat := 64

/-- Largest governance payload accepted in one ancestry step, in bytes. -/
def maxGovernancePayloadBytes : Nat := 1048576

/-- The sizes of one `PfUsdcEgressFinalityStepV1` that the bounds check reads. -/
structure StepShape where
  committeeEpoch : Nat
  committeeLen : Nat
  nextCommitteeLen : Nat
  nextCommitteeEpoch : Nat
  governancePayloadBytes : Nat

/-- The sizes of a receipt or checkpoint witness that the bounds check reads. -/
structure WitnessShape where
  chainIdBytes : Nat
  genesisHashBytes : Nat
  protocolVersion : Nat
  priorCheckpointBytes : Nat
  committeeEpoch : Nat
  committeeLen : Nat
  steps : List StepShape

/-- One iteration of `validate_finality_ancestry_bounds`. -/
def stepBoundsOk (s : StepShape) : Bool :=
  decide (s.committeeEpoch ≠ 0 ∧ s.committeeLen ≠ 0 ∧ s.committeeLen ≤ maxCommitteeMembers ∧
    s.nextCommitteeLen ≤ maxCommitteeMembers ∧
    s.governancePayloadBytes ≤ maxGovernancePayloadBytes ∧
    (s.nextCommitteeLen = 0 ↔ s.nextCommitteeEpoch = 0) ∧
    (s.governancePayloadBytes = 0 → s.nextCommitteeLen = 0))

/-- `validate_finality_ancestry_bounds` over the whole list. -/
def allStepsOk : List StepShape → Bool
  | [] => true
  | s :: rest => stepBoundsOk s && allStepsOk rest

/-- The scalar checks of `validate_witness_bounds`. -/
def witnessScalarsOk (w : WitnessShape) : Bool :=
  decide (w.chainIdBytes ≠ 0 ∧ w.genesisHashBytes ≠ 0 ∧ w.protocolVersion ≠ 0 ∧
    w.priorCheckpointBytes ≠ 0 ∧ w.committeeEpoch ≠ 0 ∧ w.committeeLen ≠ 0 ∧
    w.committeeLen ≤ maxCommitteeMembers ∧ w.steps.length ≤ maxFinalityAncestrySteps)

/-- The whole bounds check. -/
def witnessBoundsOk (w : WitnessShape) : Bool :=
  witnessScalarsOk w && allStepsOk w.steps

/-- Committee entries carried by the ancestry steps. -/
def stepCommitteeEntries : List StepShape → Nat
  | [] => 0
  | s :: rest => s.committeeLen + s.nextCommitteeLen + stepCommitteeEntries rest

/-- `PFTL_UNISWAP_BPS_DENOMINATOR`. -/
def bpsDenominator : Nat := 10000

/-- `PFTL_UNISWAP_MAX_PRIMARY_SPREAD_BPS`. -/
def maxPrimarySpreadBps : Nat := 500

/-- The spread guardrail of `verify_pftl_uniswap_receipt_witness_v1`. -/
def spreadOk (issueMultiplierBps redeemMultiplierBps : Nat) : Bool :=
  decide (bpsDenominator ≤ issueMultiplierBps ∧ redeemMultiplierBps ≤ bpsDenominator ∧
    redeemMultiplierBps ≠ 0 ∧ issueMultiplierBps ≤ bpsDenominator + maxPrimarySpreadBps ∧
    bpsDenominator - maxPrimarySpreadBps ≤ redeemMultiplierBps)

theorem stepBoundsOk_iff (s : StepShape) :
    stepBoundsOk s = true ↔
      s.committeeEpoch ≠ 0 ∧ s.committeeLen ≠ 0 ∧ s.committeeLen ≤ 64 ∧
      s.nextCommitteeLen ≤ 64 ∧ s.governancePayloadBytes ≤ 1048576 ∧
      (s.nextCommitteeLen = 0 ↔ s.nextCommitteeEpoch = 0) ∧
      (s.governancePayloadBytes = 0 → s.nextCommitteeLen = 0) := by
  unfold stepBoundsOk
  rw [decide_eq_true_iff]
  exact Iff.rfl

/-- A step that names a next committee must carry a governance payload and a
nonzero next epoch. -/
theorem stepBoundsOk_rotation_needs_payload (s : StepShape) (h : stepBoundsOk s = true)
    (hnext : s.nextCommitteeLen ≠ 0) :
    s.governancePayloadBytes ≠ 0 ∧ s.nextCommitteeEpoch ≠ 0 := by
  have h' := (stepBoundsOk_iff s).mp h
  obtain ⟨_, _, _, _, _, hiff, himp⟩ := h'
  constructor
  · intro hz
    exact hnext (himp hz)
  · intro hz
    exact hnext (hiff.mpr hz)

theorem allStepsOk_forall (steps : List StepShape) :
    allStepsOk steps = true ↔ ∀ s, s ∈ steps → stepBoundsOk s = true := by
  induction steps with
  | nil => simp [allStepsOk]
  | cons s rest ih => simp [allStepsOk, ih]

/-- An accepted witness has a committee of 1 to 64 members and at most 64
ancestry steps, each within its own bounds. -/
theorem witnessBoundsOk_bounds (w : WitnessShape) (h : witnessBoundsOk w = true) :
    0 < w.committeeLen ∧ w.committeeLen ≤ 64 ∧ w.steps.length ≤ 64 ∧
      ∀ s, s ∈ w.steps → stepBoundsOk s = true := by
  simp [witnessBoundsOk, witnessScalarsOk, maxCommitteeMembers,
    maxFinalityAncestrySteps] at h
  obtain ⟨hs, hsteps⟩ := h
  have hall := (allStepsOk_forall w.steps).mp hsteps
  refine ⟨by omega, by omega, by omega, hall⟩

/-- More than 64 ancestry steps are refused. -/
theorem witnessBoundsOk_refuses_long_ancestry (w : WitnessShape)
    (h : 64 < w.steps.length) : witnessBoundsOk w = false := by
  cases hok : witnessBoundsOk w with
  | false => rfl
  | true =>
    have := witnessBoundsOk_bounds w hok
    omega

/-- More than 64 committee members are refused. -/
theorem witnessBoundsOk_refuses_large_committee (w : WitnessShape)
    (h : 64 < w.committeeLen) : witnessBoundsOk w = false := by
  cases hok : witnessBoundsOk w with
  | false => rfl
  | true =>
    have := witnessBoundsOk_bounds w hok
    omega

/-- An empty committee is refused. -/
theorem witnessBoundsOk_refuses_empty_committee (w : WitnessShape)
    (h : w.committeeLen = 0) : witnessBoundsOk w = false := by
  cases hok : witnessBoundsOk w with
  | false => rfl
  | true =>
    have := witnessBoundsOk_bounds w hok
    omega

/-- One accepted proof covers at most 65 blocks: up to 64 ancestry blocks and
the target block. -/
theorem witnessBoundsOk_blocks_le (w : WitnessShape) (h : witnessBoundsOk w = true) :
    w.steps.length + 1 ≤ 65 := by
  have := witnessBoundsOk_bounds w h
  omega

theorem stepCommitteeEntries_le (steps : List StepShape)
    (h : allStepsOk steps = true) : stepCommitteeEntries steps ≤ 128 * steps.length := by
  induction steps with
  | nil => simp [stepCommitteeEntries]
  | cons s rest ih =>
    simp [allStepsOk] at h
    obtain ⟨hs, hrest⟩ := h
    have hb := (stepBoundsOk_iff s).mp hs
    have := ih hrest
    simp [stepCommitteeEntries]
    omega

/-- The work of one proof is bounded: an accepted witness carries at most
`64 + 128 * 64 = 8256` committee entries. -/
theorem witnessBoundsOk_committee_entries_le (w : WitnessShape)
    (h : witnessBoundsOk w = true) :
    w.committeeLen + stepCommitteeEntries w.steps ≤ 8256 := by
  have hb := witnessBoundsOk_bounds w h
  have hsteps : allStepsOk w.steps = true := by
    simp [witnessBoundsOk] at h
    exact h.2
  have := stepCommitteeEntries_le w.steps hsteps
  omega

/-- Every committee the bounds accept has a quorum threshold of 1 to 43, and
that threshold can be met by its own members. -/
theorem accepted_committee_quorum_range (n : Nat) (hpos : 0 < n) (hmax : n ≤ 64) :
    1 ≤ quorumThresholdNat n ∧ quorumThresholdNat n ≤ 43 ∧ quorumThresholdNat n ≤ n := by
  unfold quorumThresholdNat
  omega

/-- The spread guardrail in closed form. -/
theorem spreadOk_iff (issue redeem : Nat) :
    spreadOk issue redeem = true ↔
      10000 ≤ issue ∧ issue ≤ 10500 ∧ 9500 ≤ redeem ∧ redeem ≤ 10000 := by
  simp [spreadOk, bpsDenominator, maxPrimarySpreadBps]
  omega

/-- An accepted policy never redeems above the issue price. -/
theorem spreadOk_redeem_le_issue (issue redeem : Nat) (h : spreadOk issue redeem = true) :
    redeem ≤ issue := by
  have := (spreadOk_iff issue redeem).mp h
  omega

end NavcoinReserveProofs
