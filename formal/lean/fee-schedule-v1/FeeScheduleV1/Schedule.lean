import FeeScheduleV1.Types

namespace FeeScheduleV1

/-- Exact ceiling division in `Nat`: returns `0` when `n = 0` or `q = 0`, else `(n + q - 1) / q`. -/
def ceilDiv (n q : Nat) : Nat :=
  if n == 0 || q == 0 then 0 else (n + q - 1) / q

/-- Signature verification surcharge under `FeeParams`. -/
def sigVerifyFee (p : FeeParams) : SigScheme → Nat
  | .mlDsa65 => p.mlDsa65VerifyFee
  | .mlDsa87 => p.mlDsa87VerifyFee
  | .slhDsaRoot => p.slhDsaVerifyFee
  | .slhDsaRootWithEveryday => p.slhDsaVerifyFee + p.everydayApprovalFee

/-- Scale a base fee in basis points (ceiling division by `10_000`, floor `10_000` bps). -/
def scaleFeeBps (baseFee bps : Nat) : Nat :=
  let eff := max 10000 bps
  ceilDiv (baseFee * eff) 10000

/-- Consensus-defined canonical retained state bytes per family (eliminates implementation-dependent disk sizing). -/
def canonicalStateBytes (m : TxMetrics) : Nat :=
  match m.family with
  | .transparentTransfer => if m.createsNewAccount then 256 else 0
  | .fastPayCert => 49408
  | .fastPayUnwrap => 41472
  | .fastPayDeposit => 256
  | .fastLaneCertificate => 0
  | .fastSwapSettlement => 9472
  | .sp1Groth16Asset => 5120 * max 1 m.proofCount
  | .navCoinMint => 4096
  | .orchardNative => 2048 * max 1 m.orchardActionCount
  | .assetOrchardSwap => 4096
  | .assetOrchardPrivateEgress => 256
  | .assetOrchardPrivatePrimary => 4096
  | .pqBiniusShielded => 2048
  | .nftMint => 1024
  | .nftOfferAccept => 0
  | .governanceQuorumBatch => 23296 * max 1 m.amendmentCount
  | .governanceRelayedBatch => 23296 * max 1 m.amendmentCount

/-- Normative `fee-schedule-v1` deterministic minimum fee in atoms. -/
def minimumFee (p : FeeParams) (m : TxMetrics) : Nat :=
  let bFee := ceilDiv m.payloadBytes p.payloadByteQuantum
  let sFee := ceilDiv (canonicalStateBytes m) p.stateByteQuantum
  let vFee := sigVerifyFee p m.sigScheme
  match m.family with
  | .transparentTransfer =>
      max p.baseTxFee (bFee + vFee + sFee + m.creationReserve)
  | .fastPayCert =>
      let newObj := if m.outputCount > m.inputCount then m.outputCount - m.inputCount else 0
      let fpState := if m.fastPayPruningActive then p.fastPayPrunableStateFee else sFee
      p.fastPayBaseFee + bFee + (p.fastPayVoteVerifyFee * m.quorumVotes)
        + (p.fastPayInputFee * m.inputCount) + (p.fastPayNewObjectFee * newObj) + fpState
  | .fastPayUnwrap =>
      let fpState := if m.fastPayPruningActive then p.fastPayPrunableStateFee else sFee
      p.fastPayBaseFee + bFee + (p.fastPayVoteVerifyFee * m.quorumVotes)
        + (p.fastPayInputFee * m.inputCount) + fpState
  | .fastPayDeposit =>
      max p.fastPayDepositMinFee (bFee + vFee + m.creationReserve)
  | .fastLaneCertificate =>
      p.baseTxFee + bFee + p.fastPayVoteVerifyFee * m.quorumVotes + vFee + m.creationReserve
  | .fastSwapSettlement =>
      max p.fastSwapSettlementMinFee
        (bFee + (p.fastPayVoteVerifyFee * m.quorumVotes) + p.fastSwapExecSurcharge + sFee)
  | .sp1Groth16Asset =>
      let proofs := max 1 m.proofCount
      bFee + vFee + (p.sp1Groth16VerifyFee * proofs) + sFee + m.creationReserve
  | .navCoinMint =>
      bFee + vFee + p.navMintWorkFee + sFee + m.creationReserve
  | .orchardNative =>
      let proof := max (p.orchardActionProofFee * m.orchardActionCount) p.orchardBundleProofMinFee
      bFee + proof + sFee + m.creationReserve
  | .assetOrchardSwap =>
      let proofs := max 1 m.proofCount
      bFee + (p.assetOrchardProofFee * proofs) + sFee
  | .assetOrchardPrivateEgress =>
      let proofs := max 1 m.proofCount
      bFee + (p.assetOrchardProofFee * proofs) + sFee
  | .assetOrchardPrivatePrimary =>
      let proofs := max 2 m.proofCount
      bFee + (p.assetOrchardProofFee * proofs) + sFee
  | .pqBiniusShielded =>
      scaleFeeBps p.pqBiniusProofFee m.pqMultiplierBps + bFee + sFee + m.creationReserve
  | .nftMint =>
      bFee + vFee + p.nftMintWorkFee + sFee + m.creationReserve
  | .nftOfferAccept =>
      bFee + vFee + p.nftOfferAcceptWorkFee + sFee
  | .governanceQuorumBatch => 0
  | .governanceRelayedBatch =>
      max p.baseTxFee (bFee + m.governanceWork + sFee)

/-- Earliest-wins positive activation height (`min` over `Option Nat`, ignoring `Some 0`). -/
def validPos : Option Nat → Option Nat
  | some h => if h > 0 then some h else none
  | none => none

def effectiveActivationHeight (cfg : ActivationConfig) : Option Nat :=
  match validPos cfg.genesisHeight, validPos cfg.governanceHeight with
  | none, none => none
  | some h, none => some h
  | none, some h => some h
  | some h1, some h2 => some (min h1 h2)

/-- True iff `fee-schedule-v1` is active at `blockHeight`. -/
def isActive (cfg : ActivationConfig) (blockHeight : Nat) : Bool :=
  match effectiveActivationHeight cfg with
  | none => false
  | some h => blockHeight >= h

/-- Height-gated minimum fee preserving exact legacy behavior prior to activation. -/
def effectiveMinimumFee (cfg : ActivationConfig) (p : FeeParams)
    (legacyFee : Nat) (m : TxMetrics) (blockHeight : Nat) : Nat :=
  if isActive cfg blockHeight then minimumFee p m else legacyFee

/-- Unified per-block proof compute units consumed by a transaction. -/
def txProofUnits (p : FeeParams) (m : TxMetrics) : Nat :=
  match m.family with
  | .sp1Groth16Asset => p.sp1Groth16ProofUnits * max 1 m.proofCount
  | .assetOrchardSwap => p.assetOrchardProofUnits * max 1 m.proofCount
  | .assetOrchardPrivateEgress => p.assetOrchardProofUnits * max 1 m.proofCount
  | .assetOrchardPrivatePrimary => p.assetOrchardProofUnits * max 2 m.proofCount
  | .orchardNative => max (p.orchardActionProofUnits * m.orchardActionCount) p.orchardBundleProofMinUnits
  | .pqBiniusShielded => p.pqBiniusProofUnits * max 1 m.proofCount
  | _ => 0

def txPqProofCount (m : TxMetrics) : Nat :=
  match m.family with
  | .pqBiniusShielded => max 1 m.proofCount
  | _ => 0

def txOrchardActions (m : TxMetrics) : Nat :=
  match m.family with
  | .orchardNative => max 1 m.orchardActionCount
  | _ => 0

/-- Pre-verification block admission gate (runs BEFORE expensive cryptographic verification). -/
def admitBlockTx (cfg : ActivationConfig) (p : FeeParams) (legacyFee : Nat)
    (blockHeight : Nat) (budget : BlockBudgetState)
    (m : TxMetrics) (declaredFee : Nat) : AdmissionResult :=
  let reqFee := effectiveMinimumFee cfg p legacyFee m blockHeight
  if declaredFee < reqFee then
    .rejectedFeeTooLow
  else
    let units := txProofUnits p m
    if budget.usedProofUnits + units > p.blockProofComputeUnitsMax then
      .rejectedProofBudget
    else if m.family.isDiscretionaryProof &&
        budget.usedDiscretionaryProofUnits + units > p.blockDiscretionaryProofUnitsMax then
      .rejectedDiscretionaryBudget
    else if budget.usedPqProofs + txPqProofCount m > p.pqMaxProofsPerBlock ||
            budget.usedOrchardActions + txOrchardActions m > p.maxOrchardActionsPerBlock then
      .rejectedFamilyQuota
    else if m.family == .governanceQuorumBatch &&
        (budget.usedGovAmendments + m.amendmentCount > p.maxGovAmendmentsPerBlock ||
         budget.usedGovBytes + m.payloadBytes > p.maxGovBatchBytesPerBlock) then
      .rejectedGovBudget
    else
      .admitted
        { usedProofUnits := budget.usedProofUnits + units
        , usedDiscretionaryProofUnits := budget.usedDiscretionaryProofUnits +
            (if m.family.isDiscretionaryProof then units else 0)
        , usedPqProofs := budget.usedPqProofs + txPqProofCount m
        , usedOrchardActions := budget.usedOrchardActions + txOrchardActions m
        , usedGovAmendments := budget.usedGovAmendments +
            (if m.family == .governanceQuorumBatch then m.amendmentCount else 0)
        , usedGovBytes := budget.usedGovBytes +
            (if m.family == .governanceQuorumBatch then m.payloadBytes else 0)
        }

/-- Fold admission across a sequence of candidate block transactions, skipping rejected ones. -/
def admitBlockSeq (cfg : ActivationConfig) (p : FeeParams) (blockHeight : Nat)
    (budget : BlockBudgetState) (txs : List (TxMetrics × Nat × Nat)) : BlockBudgetState :=
  txs.foldl (fun acc (m, legacyFee, declaredFee) =>
    match admitBlockTx cfg p legacyFee blockHeight acc m declaredFee with
    | .admitted next => next
    | _ => acc) budget

/-- 100% fee burn accounting step (for both accepted transactions and invalid-proof `tec_invalid_proof` claims). -/
structure BurnOutcome where
  feeCharged : Nat
  feeBurned : Nat
  balanceAfter : Nat
  stateApplied : Bool
  deriving DecidableEq, Repr

def applyFeeBurn (balanceBefore declaredFee requiredFee : Nat) (proofValid : Bool) : Option BurnOutcome :=
  if declaredFee < requiredFee || balanceBefore < declaredFee then
    none
  else
    some
      { feeCharged := declaredFee
      , feeBurned := declaredFee
      , balanceAfter := balanceBefore - declaredFee
      , stateApplied := proofValid
      }

/-- Indicates whether expensive cryptographic verification is invoked for an admission result. -/
def runsCryptoVerify : AdmissionResult → Bool
  | .admitted _ => true
  | _ => false

end FeeScheduleV1
