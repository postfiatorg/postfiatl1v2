import FeeScheduleV1.Schedule

namespace FeeScheduleV1

/-- Ceiling division is monotone in its numerator. -/
theorem ceilDiv_mono (n1 n2 q : Nat) (h : n1 ≤ n2) :
    ceilDiv n1 q ≤ ceilDiv n2 q := by
  unfold ceilDiv
  by_cases hq : q = 0
  · subst hq; simp
  · by_cases h1 : n1 = 0
    · subst h1; simp
    · have h2 : n2 ≠ 0 := by omega
      simp [h1, h2, hq]
      exact Nat.div_le_div_right (by omega)

/-- Ceiling division is positive whenever both numerator and divisor are positive. -/
theorem ceilDiv_pos (n q : Nat) (hn : n > 0) (hq : q > 0) :
    ceilDiv n q ≥ 1 := by
  unfold ceilDiv
  have hn0 : n ≠ 0 := by omega
  have hq0 : q ≠ 0 := by omega
  simp [hn0, hq0]
  have hge : q ≤ n + q - 1 := by omega
  have hdiv : q / q ≤ (n + q - 1) / q := Nat.div_le_div_right hge
  rw [Nat.div_self hq] at hdiv
  exact hdiv

/-- 1. One-way earliest-wins activation: governance can advance a positive genesis height, never postpone it. -/
theorem effective_activation_one_way_earliest (hGen hGov : Nat)
    (hg : hGen > 0) (hv : hGov > 0) :
    effectiveActivationHeight { genesisHeight := some hGen, governanceHeight := some hGov }
      = some (min hGen hGov) ∧
    min hGen hGov ≤ hGen ∧ min hGen hGov ≤ hGov := by
  unfold effectiveActivationHeight validPos
  simp [hg, hv]
  omega

/-- 2. Historical replay preservation: before activation (or when unset), legacy fee rules apply verbatim. -/
theorem legacy_replay_preserved_before_activation (cfg : ActivationConfig) (p : FeeParams)
    (legacyFee : Nat) (m : TxMetrics) (blockHeight : Nat)
    (hBefore : ∀ h, effectiveActivationHeight cfg = some h → blockHeight < h) :
    effectiveMinimumFee cfg p legacyFee m blockHeight = legacyFee := by
  unfold effectiveMinimumFee isActive
  cases hEff : effectiveActivationHeight cfg with
  | none => rfl
  | some h =>
      have hlt : blockHeight < h := hBefore h hEff
      have hnot : ¬ (blockHeight ≥ h) := by omega
      simp [hnot]

/-- 3. Determinism: identical deterministic inputs always produce identical minimum fees. -/
theorem v1_fee_deterministic (p : FeeParams) (m1 m2 : TxMetrics) (h : m1 = m2) :
    minimumFee p m1 = minimumFee p m2 := by
  rw [h]

/-- 4. Zero-fee DoS eliminated: under `v1Params`, every open/paying transaction family has `minimumFee ≥ 1`. -/
theorem v1_fee_strictly_positive_all_paying_families (m : TxMetrics)
    (hPay : m.family.isPaying = true) :
    minimumFee v1Params m ≥ v1Params.baseTxFee := by
  unfold minimumFee v1Params
  cases hFam : m.family with
  | governanceQuorumBatch =>
      simp [TxFamily.isPaying, hFam] at hPay
  | pqBiniusShielded =>
      simp only []
      have hpos : scaleFeeBps 4500 m.pqMultiplierBps ≥ 1 := by
        unfold scaleFeeBps
        have hmul : 4500 * max 10000 m.pqMultiplierBps > 0 := by
          have hm : max 10000 m.pqMultiplierBps ≥ 10000 := Nat.le_max_left _ _
          omega
        exact ceilDiv_pos _ 10000 hmul (by omega)
      omega
  | transparentTransfer => simp only []; omega
  | fastPayCert => simp only []; omega
  | fastPayUnwrap => simp only []; omega
  | fastPayDeposit => simp only []; omega
  | fastLaneCertificate => simp only []; omega
  | fastSwapSettlement => simp only []; omega
  | sp1Groth16Asset =>
      simp only []
      have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
      omega
  | navCoinMint => simp only []; omega
  | orchardNative => simp only []; omega
  | assetOrchardSwap =>
      simp only []
      have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
      omega
  | assetOrchardPrivateEgress =>
      simp only []
      have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
      omega
  | assetOrchardPrivatePrimary =>
      simp only []
      have hm : max 2 m.proofCount ≥ 2 := Nat.le_max_left _ _
      omega
  | nftMint => simp only []; omega
  | nftOfferAccept => simp only []; omega
  | governanceRelayedBatch => simp only []; omega

/-- 5. The calibrated floors cover the selected CPU ratios at 22 atoms per plain payment.
The native minimum covers both 496× (one action) and 626× (two actions). -/
theorem v1_proof_fee_covers_cpu_work (m : TxMetrics) :
    (m.family = .sp1Groth16Asset → minimumFee v1Params m ≥ 1482 * 22) ∧
    (m.family = .orchardNative → m.orchardActionCount ≥ 1 → minimumFee v1Params m ≥ 626 * 22) ∧
    (m.family = .assetOrchardSwap → minimumFee v1Params m ≥ 1709 * 22) ∧
    (m.family = .assetOrchardPrivateEgress → minimumFee v1Params m ≥ 1716 * 22) ∧
    (m.family = .assetOrchardPrivatePrimary → minimumFee v1Params m ≥ 3745 * 22) ∧
    (m.family = .pqBiniusShielded → minimumFee v1Params m ≥ 202 * 22) := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · intro hf
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
    omega
  · intro hf hact
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    omega
  · intro hf
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
    omega
  · intro hf
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    have hm : max 1 m.proofCount ≥ 1 := Nat.le_max_left _ _
    omega
  · intro hf
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    have hm : max 2 m.proofCount ≥ 2 := Nat.le_max_left _ _
    omega
  · intro hf
    unfold minimumFee v1Params
    rw [hf]
    simp only []
    have hscale : scaleFeeBps 4500 m.pqMultiplierBps ≥ 4500 := by
      unfold scaleFeeBps ceilDiv
      have hm : max 10000 m.pqMultiplierBps ≥ 10000 := Nat.le_max_left _ _
      have hpos : 4500 * max 10000 m.pqMultiplierBps ≠ 0 := by omega
      simp [hpos]
      omega
    omega

/-- 6. Monotonicity in payload bytes: larger canonical payloads never reduce the minimum fee. -/
theorem v1_fee_monotone_in_payload (p : FeeParams) (m : TxMetrics)
    (b2 : Nat) (hb : m.payloadBytes ≤ b2) :
    minimumFee p m ≤ minimumFee p { m with payloadBytes := b2 } := by
  have hbm : ceilDiv m.payloadBytes p.payloadByteQuantum ≤ ceilDiv b2 p.payloadByteQuantum :=
    ceilDiv_mono _ _ _ hb
  have hcs : canonicalStateBytes { m with payloadBytes := b2 } = canonicalStateBytes m := by
    unfold canonicalStateBytes
    cases m.family <;> rfl
  unfold minimumFee
  rw [hcs]
  cases m.family <;> simp only [] <;> omega

/-- 7. 100% fee burn conservation (including invalid-proof spam protection: `proofValid = false` still burns full fee without applying state). -/
theorem v1_fee_burn_conservation (bal decl req : Nat) (proofValid : Bool) (out : BurnOutcome)
    (h : applyFeeBurn bal decl req proofValid = some out) :
    out.feeCharged = out.feeBurned ∧
    out.feeCharged ≥ req ∧
    out.balanceAfter + out.feeBurned = bal ∧
    out.stateApplied = proofValid := by
  unfold applyFeeBurn at h
  by_cases h1 : decl < req
  · simp [h1] at h
  · by_cases h2 : bal < decl
    · simp [h1, h2] at h
    · simp [h1, h2] at h
      cases h
      dsimp only
      refine ⟨rfl, ?_, ?_, rfl⟩ <;> omega

/-- Corollary: an invalid ZK proof (`proofValid = false`) still burns `declaredFee ≥ requiredFee` and applies zero state mutation. -/
theorem v1_invalid_proof_still_burns_fee (bal decl req : Nat) (out : BurnOutcome)
    (h : applyFeeBurn bal decl req false = some out) :
    out.feeBurned = decl ∧ out.feeBurned ≥ req ∧ out.stateApplied = false := by
  have hc := v1_fee_burn_conservation bal decl req false out h
  unfold applyFeeBurn at h
  by_cases h1 : decl < req
  · simp [h1] at h
  · by_cases h2 : bal < decl
    · simp [h1, h2] at h
    · simp [h1, h2] at h
      cases h
      exact ⟨rfl, hc.2.1, rfl⟩

/-- Single admission step preserves all per-block proof, discretionary, and per-family quota invariants. -/
theorem admitBlockTx_preserves_budgets (cfg : ActivationConfig) (p : FeeParams)
    (legacyFee blockHeight : Nat) (budget next : BlockBudgetState)
    (m : TxMetrics) (declaredFee : Nat)
    (hInit : budget.usedProofUnits ≤ p.blockProofComputeUnitsMax ∧
             budget.usedDiscretionaryProofUnits ≤ p.blockDiscretionaryProofUnitsMax ∧
             budget.usedPqProofs ≤ p.pqMaxProofsPerBlock ∧
             budget.usedOrchardActions ≤ p.maxOrchardActionsPerBlock)
    (hAdm : admitBlockTx cfg p legacyFee blockHeight budget m declaredFee = .admitted next) :
    next.usedProofUnits ≤ p.blockProofComputeUnitsMax ∧
    next.usedDiscretionaryProofUnits ≤ p.blockDiscretionaryProofUnitsMax ∧
    next.usedPqProofs ≤ p.pqMaxProofsPerBlock ∧
    next.usedOrchardActions ≤ p.maxOrchardActionsPerBlock := by
  unfold admitBlockTx at hAdm
  dsimp only at hAdm
  split at hAdm
  · cases hAdm
  · split at hAdm
    · cases hAdm
    · split at hAdm
      · cases hAdm
      · split at hAdm
        · cases hAdm
        · split at hAdm
          · cases hAdm
          · cases hAdm
            rename_i hFee hProof hDisc hFam hGov
            simp only [Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, not_and, not_or] at hDisc hFam
            dsimp only
            refine ⟨by omega, ?_, by omega, by omega⟩
            cases hD : m.family.isDiscretionaryProof
            · simp [hInit.2.1]
            · simp only [ite_true]
              have hle := hDisc hD
              omega

/-- 8. Unified block proof budget + discretionary sub-cap + PQ/Orchard per-family quotas are sound across any block tx sequence. -/
theorem v1_block_proof_budget_sound (cfg : ActivationConfig) (p : FeeParams)
    (blockHeight : Nat) (budget : BlockBudgetState)
    (txs : List (TxMetrics × Nat × Nat))
    (hInit : budget.usedProofUnits ≤ p.blockProofComputeUnitsMax ∧
             budget.usedDiscretionaryProofUnits ≤ p.blockDiscretionaryProofUnitsMax ∧
             budget.usedPqProofs ≤ p.pqMaxProofsPerBlock ∧
             budget.usedOrchardActions ≤ p.maxOrchardActionsPerBlock) :
    let final := admitBlockSeq cfg p blockHeight budget txs
    final.usedProofUnits ≤ p.blockProofComputeUnitsMax ∧
    final.usedDiscretionaryProofUnits ≤ p.blockDiscretionaryProofUnitsMax ∧
    final.usedPqProofs ≤ p.pqMaxProofsPerBlock ∧
    final.usedOrchardActions ≤ p.maxOrchardActionsPerBlock := by
  induction txs generalizing budget with
  | nil => exact hInit
  | cons hd tl ih =>
      rcases hd with ⟨m, legacyFee, declaredFee⟩
      simp only [admitBlockSeq, List.foldl]
      cases hStep : admitBlockTx cfg p legacyFee blockHeight budget m declaredFee with
      | admitted next =>
          exact ih next (admitBlockTx_preserves_budgets cfg p legacyFee blockHeight
            budget next m declaredFee hInit hStep)
      | rejectedFeeTooLow => exact ih budget hInit
      | rejectedProofBudget => exact ih budget hInit
      | rejectedDiscretionaryBudget => exact ih budget hInit
      | rejectedFamilyQuota => exact ih budget hInit
      | rejectedGovBudget => exact ih budget hInit

/-- 9. The discretionary cap leaves an SP1 slot even when a private primary uses two proofs. -/
theorem v1_bridge_reserve_slot_preserved :
    v1Params.blockProofComputeUnitsMax - v1Params.blockDiscretionaryProofUnitsMax = v1Params.sp1Groth16ProofUnits ∧
    v1Params.assetOrchardProofUnits = 1050 ∧
    2 * v1Params.assetOrchardProofUnits ≤ v1Params.blockDiscretionaryProofUnitsMax ∧
    v1Params.orchardBundleProofMinUnits ≤ v1Params.blockDiscretionaryProofUnitsMax ∧
    v1Params.blockProofComputeUnitsMax / v1Params.sp1Groth16ProofUnits = 4 ∧
    v1Params.blockDiscretionaryProofUnitsMax / v1Params.assetOrchardProofUnits = 2 ∧
    v1Params.pqMaxProofsPerBlock = 4 ∧
    v1Params.maxOrchardActionsPerBlock = 16 := by
  decide

/-- 10. Pre-verification admission rejects underpaying or over-budget txs BEFORE cryptographic verification. -/
theorem v1_preflight_rejects_before_verify (cfg : ActivationConfig) (p : FeeParams)
    (legacyFee blockHeight : Nat) (budget : BlockBudgetState)
    (m : TxMetrics) (declaredFee : Nat)
    (hBad : declaredFee < effectiveMinimumFee cfg p legacyFee m blockHeight ∨
            budget.usedProofUnits + txProofUnits p m > p.blockProofComputeUnitsMax) :
    runsCryptoVerify (admitBlockTx cfg p legacyFee blockHeight budget m declaredFee) = false := by
  unfold admitBlockTx runsCryptoVerify
  dsimp only
  cases hBad with
  | inl hFee =>
      simp [hFee]
  | inr hBud =>
      by_cases hFee : declaredFee < effectiveMinimumFee cfg p legacyFee m blockHeight
      · simp [hFee]
      · simp [hFee, hBud]

/-- Exact `#767` benchmark fixtures matching Section 4.3 of `docs/specs/fee-schedule-v1.md`. -/
def mkBench (fam : TxFamily) (sig : SigScheme) (payload : Nat) (newAcct : Bool)
    (reserve votes ins outs proofs orchardActs amends : Nat) (pruned : Bool) : TxMetrics :=
  { family := fam
  , sigScheme := sig
  , payloadBytes := payload
  , createsNewAccount := newAcct
  , creationReserve := reserve
  , quorumVotes := votes
  , inputCount := ins
  , outputCount := outs
  , proofCount := proofs
  , orchardActionCount := orchardActs
  , governanceWork := 0
  , amendmentCount := amends
  , fastPayPruningActive := pruned
  , pqMultiplierBps := 10000
  }

def benchPlain : TxMetrics :=
  mkBench .transparentTransfer .mlDsa65 11022 false 0 0 0 0 0 0 0 false

def benchEveryday : TxMetrics :=
  mkBench .transparentTransfer .mlDsa87 14986 false 0 0 0 0 0 0 0 false

def benchRootPayment : TxMetrics :=
  mkBench .transparentTransfer .slhDsaRootWithEveryday 69684 false 0 0 0 0 0 0 0 false

def benchFastPayCertUnpruned : TxMetrics :=
  mkBench .fastPayCert .mlDsa65 48577 false 0 5 1 1 0 0 0 false

def benchFastPayCertPruned : TxMetrics :=
  mkBench .fastPayCert .mlDsa65 48577 false 0 5 1 1 0 0 0 true

def benchFastPayUnwrapUnpruned : TxMetrics :=
  mkBench .fastPayUnwrap .mlDsa65 44696 false 0 5 1 0 0 0 0 false

def benchFastPayUnwrapPruned : TxMetrics :=
  mkBench .fastPayUnwrap .mlDsa65 44696 false 0 5 1 0 0 0 0 true

def benchFastSwap : TxMetrics :=
  mkBench .fastSwapSettlement .mlDsa65 183049 false 0 10 0 0 0 0 0 false

def benchNavReserve : TxMetrics :=
  mkBench .sp1Groth16Asset .mlDsa65 14801 false 10 0 0 0 1 0 0 false

def benchNavMint : TxMetrics :=
  mkBench .navCoinMint .mlDsa65 11465 false 0 0 0 0 0 0 0 false

def benchOrchardNative : TxMetrics :=
  mkBench .orchardNative .mlDsa65 18929 false 0 0 0 0 1 2 0 false

def benchAssetOrchardSwap : TxMetrics :=
  mkBench .assetOrchardSwap .mlDsa65 20999 false 0 0 0 0 1 0 0 false

def benchAssetOrchardEgress : TxMetrics :=
  mkBench .assetOrchardPrivateEgress .mlDsa65 16488 false 0 0 0 0 1 0 0 false

def benchNftMint : TxMetrics :=
  mkBench .nftMint .mlDsa65 11264 false 10 0 0 0 0 0 0 false

def benchNftOffer : TxMetrics :=
  mkBench .nftOfferAccept .mlDsa65 11205 false 0 0 0 0 0 0 0 false

def benchGovernance : TxMetrics :=
  mkBench .governanceQuorumBatch .mlDsa65 22538 false 0 0 0 0 0 0 1 false

/-- 11. Concrete verification that every suggested v1 floor in Section 4.3 matches the normative formulas atom-for-atom. -/
theorem v1_params_concrete_floors :
    minimumFee v1Params benchPlain = 22 ∧
    minimumFee v1Params benchEveryday = 40 ∧
    minimumFee v1Params benchRootPayment = 266 ∧
    minimumFee v1Params benchFastPayCertUnpruned = 394 ∧
    minimumFee v1Params benchFastPayCertPruned = 221 ∧
    minimumFee v1Params benchFastPayUnwrapUnpruned = 356 ∧
    minimumFee v1Params benchFastPayUnwrapPruned = 214 ∧
    minimumFee v1Params benchFastSwap = 1055 ∧
    minimumFee v1Params benchNavReserve = 35059 ∧
    minimumFee v1Params benchNavMint = 79 ∧
    minimumFee v1Params benchOrchardNative = 14053 ∧
    minimumFee v1Params benchAssetOrchardSwap = 42058 ∧
    minimumFee v1Params benchAssetOrchardEgress = 42034 ∧
    minimumFee v1Params benchNftMint = 76 ∧
    minimumFee v1Params benchNftOffer = 42 ∧
    minimumFee v1Params benchGovernance = 0 := by
  decide

/-- Additional measured payloads, with pruning enabled and no creation reserve. -/
theorem v1_calibrated_fixtures :
    let cert5 := { benchFastPayCertPruned with payloadBytes := 66973 }
    let unwrap5 := { benchFastPayUnwrapPruned with payloadBytes := 61836 }
    let cert := { benchFastPayCertPruned with payloadBytes := 178635, quorumVotes := 17 }
    let unwrap := { benchFastPayUnwrapPruned with payloadBytes := 173498, quorumVotes := 17 }
    let one := { benchOrchardNative with payloadBytes := 12452, orchardActionCount := 1 }
    let eight := { benchOrchardNative with payloadBytes := 57791, orchardActionCount := 8 }
    let issue := mkBench .assetOrchardPrivatePrimary .mlDsa65 35167 false 0 0 0 0 2 0 0 false
    let redeem := { issue with payloadBytes := 35159 }
    let pq := mkBench .pqBiniusShielded .mlDsa65 199455 false 0 0 0 0 1 0 0 false
    let price := fun m => (minimumFee v1Params m, txProofUnits v1Params m)
    price cert5 = (257, 0) ∧ price unwrap5 = (247, 0) ∧
    price cert = (667, 0) ∧ price unwrap = (657, 0) ∧
    price one = (14033, 325) ∧ price benchOrchardNative = (14053, 325) ∧
    price eight = (48177, 1000) ∧ price issue = (84085, 2100) ∧
    price redeem = (84085, 2100) ∧ price pq = (4898, 250) := by
  decide

end FeeScheduleV1
