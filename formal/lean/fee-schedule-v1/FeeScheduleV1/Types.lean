namespace FeeScheduleV1

/-- Signature scheme family for transparent and asset transactions. -/
inductive SigScheme where
  | mlDsa65
  | mlDsa87
  | slhDsaRoot
  | slhDsaRootWithEveryday
  deriving DecidableEq, Repr

/-- Transaction families priced and metered under `fee-schedule-v1`. -/
inductive TxFamily where
  | transparentTransfer
  | fastPayCert
  | fastPayUnwrap
  | fastPayDeposit
  | fastLaneCertificate
  | fastSwapSettlement
  | sp1Groth16Asset
  | navCoinMint
  | orchardNative
  | assetOrchardSwap
  | assetOrchardPrivateEgress
  | assetOrchardPrivatePrimary
  | pqBiniusShielded
  | nftMint
  | nftOfferAccept
  | governanceQuorumBatch
  | governanceRelayedBatch
  deriving DecidableEq, Repr

/-- Whether a family is an open / paying user-or-relayer family (as opposed to validator-quorum governance). -/
def TxFamily.isPaying : TxFamily → Bool
  | .governanceQuorumBatch => false
  | _ => true

/-- Whether a proof-bearing family is discretionary (subject to the 3,000-unit sub-cap reserving 1,000 units for SP1 bridge/reserve proofs). -/
def TxFamily.isDiscretionaryProof : TxFamily → Bool
  | .orchardNative => true
  | .assetOrchardSwap => true
  | .assetOrchardPrivateEgress => true
  | .assetOrchardPrivatePrimary => true
  | .pqBiniusShielded => true
  | _ => false

/-- Consensus-fixed fee and block-budget parameters for `fee-schedule-v1`. -/
structure FeeParams where
  baseTxFee : Nat
  payloadByteQuantum : Nat
  stateByteQuantum : Nat
  mlDsa65VerifyFee : Nat
  mlDsa87VerifyFee : Nat
  slhDsaVerifyFee : Nat
  everydayApprovalFee : Nat
  fastPayBaseFee : Nat
  fastPayVoteVerifyFee : Nat
  fastPayInputFee : Nat
  fastPayNewObjectFee : Nat
  fastPayPrunableStateFee : Nat
  fastPayDepositMinFee : Nat
  fastSwapExecSurcharge : Nat
  fastSwapSettlementMinFee : Nat
  sp1Groth16VerifyFee : Nat
  orchardActionProofFee : Nat
  orchardBundleProofMinFee : Nat
  assetOrchardProofFee : Nat
  pqBiniusProofFee : Nat
  navMintWorkFee : Nat
  nftMintWorkFee : Nat
  nftOfferAcceptWorkFee : Nat
  blockProofComputeUnitsMax : Nat
  blockDiscretionaryProofUnitsMax : Nat
  sp1Groth16ProofUnits : Nat
  assetOrchardProofUnits : Nat
  orchardActionProofUnits : Nat
  orchardBundleProofMinUnits : Nat
  pqBiniusProofUnits : Nat
  pqMaxProofsPerBlock : Nat
  maxOrchardActionsPerBlock : Nat
  maxGovAmendmentsPerBlock : Nat
  maxGovBatchBytesPerBlock : Nat
  deriving DecidableEq, Repr

/-- Suggested launch calibration matching `docs/specs/fee-schedule-v1.md` Section 3. -/
def v1Params : FeeParams :=
  { baseTxFee := 1
  , payloadByteQuantum := 512
  , stateByteQuantum := 256
  , mlDsa65VerifyFee := 0
  , mlDsa87VerifyFee := 10
  , slhDsaVerifyFee := 128
  , everydayApprovalFee := 1
  , fastPayBaseFee := 25
  , fastPayVoteVerifyFee := 16
  , fastPayInputFee := 1
  , fastPayNewObjectFee := 1000
  , fastPayPrunableStateFee := 20
  , fastPayDepositMinFee := 22
  , fastSwapExecSurcharge := 500
  , fastSwapSettlementMinFee := 1000
  , sp1Groth16VerifyFee := 35000
  , orchardActionProofFee := 6000
  , orchardBundleProofMinFee := 14000
  , assetOrchardProofFee := 42000
  , pqBiniusProofFee := 4500
  , navMintWorkFee := 40
  , nftMintWorkFee := 40
  , nftOfferAcceptWorkFee := 20
  , blockProofComputeUnitsMax := 4000
  , blockDiscretionaryProofUnitsMax := 3000
  , sp1Groth16ProofUnits := 1000
  , assetOrchardProofUnits := 1050
  , orchardActionProofUnits := 125
  , orchardBundleProofMinUnits := 325
  , pqBiniusProofUnits := 250
  , pqMaxProofsPerBlock := 4
  , maxOrchardActionsPerBlock := 16
  , maxGovAmendmentsPerBlock := 4
  , maxGovBatchBytesPerBlock := 262144
  }

/-- Deterministic transaction metrics derived solely from canonical tx bytes and sequential pre-tx state. -/
structure TxMetrics where
  family : TxFamily
  sigScheme : SigScheme
  payloadBytes : Nat
  createsNewAccount : Bool
  creationReserve : Nat
  quorumVotes : Nat
  inputCount : Nat
  outputCount : Nat
  proofCount : Nat
  orchardActionCount : Nat
  governanceWork : Nat
  amendmentCount : Nat
  fastPayPruningActive : Bool
  pqMultiplierBps : Nat
  deriving DecidableEq, Repr

/-- Genesis and governance one-way activation height configuration. -/
structure ActivationConfig where
  genesisHeight : Option Nat
  governanceHeight : Option Nat
  deriving DecidableEq, Repr

/-- Per-block running proof, per-family, and governance budget counters. -/
structure BlockBudgetState where
  usedProofUnits : Nat
  usedDiscretionaryProofUnits : Nat
  usedPqProofs : Nat
  usedOrchardActions : Nat
  usedGovAmendments : Nat
  usedGovBytes : Nat
  deriving DecidableEq, Repr

/-- Admission decision before cryptographic verification runs. -/
inductive AdmissionResult where
  | rejectedFeeTooLow
  | rejectedProofBudget
  | rejectedDiscretionaryBudget
  | rejectedFamilyQuota
  | rejectedGovBudget
  | admitted (nextBudget : BlockBudgetState)
  deriving DecidableEq, Repr

end FeeScheduleV1
