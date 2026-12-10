/-
  Part A: a hand-written Lean 4 model of the receipt finality verifier.

  This is NOT a verification of the Solidity code. The model below was written by
  hand from these files at commit cade001b. Nothing links it mechanically to them,
  so a change to the contract does not change or break this file.
  - crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV2.sol
  - crates/ethereum-contracts/src/PFTLReceiptFinalityVerifierV1.sol (V1 P0-01 example only)

  Checks in the V2 contract that this model leaves out:
  - `block.chainid` (constructor and `_requireReceiptBindings`);
  - `controller.code.length != 0`;
  - `wrappedToken.codehash == wrappedTokenRuntimeCodeHash` (constructor and per receipt);
  - ten of the eleven non-zero checks in the second block of `_requireReceiptBindings`
    (only `committeeRootCommitment` is modelled; the fields themselves are absent);
  - `_requireBounds` (proof and public-value size limits);
  - the canonical ABI encoding check (`NonCanonicalPublicValues`);
  - the SP1 verifier call itself: `proofOk` is an arbitrary predicate, and every
    theorem that needs it assumes `ProofSound` (the SP1 guest is sound).
  Heights and amounts are unbounded `Nat`, not `uint64`/`uint256`.
  See formal/lean/bridge-finality/README.md for the full limits.
-/

namespace BridgeFinality.VerifierV2

abbrev Bytes32 := Nat
abbrev Address := Nat

/-- Zero sentinel matching Solidity `bytes32(0)` / `address(0)`. -/
def zeroBytes32 : Bytes32 := 0

/-- Constant trust class matching `TRUST_CLASS_TRUSTLESS_FINALITY`. -/
def TRUST_CLASS_TRUSTLESS_FINALITY : Bytes32 := 1001

/-- Constant receipt code matching `ACCEPTED_EXPORT_RECEIPT_CODE`. -/
def ACCEPTED_EXPORT_RECEIPT_CODE : Bytes32 := 2001

/-! ## Section 1: V1 Model and a Worked Example of Defect P0-01 -/

/-- Minimal V1 state (storage of `PFTLReceiptFinalityVerifierV1`, commit cade001b). -/
structure VerifierV1State where
  initialCheckpointCommitment : Bytes32
  initialFinalizedHeight : Nat
  latestCheckpointCommitment : Bytes32
  latestFinalizedHeight : Nat
  acceptedCheckpointCommitment : Bytes32 → Bool
  consumedProofNullifier : Bytes32 → Bool
  acceptedReceiptCommitment : Bytes32 → Bool

/-- Subset of V1 `ReceiptPublicValues` (commit cade001b). -/
structure V1ReceiptPublicValues where
  proofProgramVersion : Nat
  committeeRootCommitment : Bytes32
  priorCheckpointCommitment : Bytes32
  resultingCheckpointCommitment : Bytes32
  finalizedHeight : Nat
  receiptCommitment : Bytes32
  proofNullifier : Bytes32
  mintAmountAtoms : Nat
  deriving Repr, DecidableEq

inductive V1Error where
  | wrongBinding
  | unknownPriorCheckpoint
  | proofAlreadyConsumed
  | receiptAlreadyAccepted
  | invalidProof
  deriving Repr, DecidableEq

def VerifierV1State.init (initCheckpoint : Bytes32) (initHeight : Nat) : VerifierV1State where
  initialCheckpointCommitment := initCheckpoint
  initialFinalizedHeight := initHeight
  latestCheckpointCommitment := initCheckpoint
  latestFinalizedHeight := initHeight
  acceptedCheckpointCommitment := fun c => c == initCheckpoint
  consumedProofNullifier := fun _ => false
  acceptedReceiptCommitment := fun _ => false

/--
  V1 `_recordCheckpoint` (commit cade001b):
  UNCONDITIONALLY marks `acceptedCheckpointCommitment[resulting] = true` even when
  `finalizedHeight <= latestFinalizedHeight`!
-/
def v1RecordCheckpoint (s : VerifierV1State) (resulting : Bytes32) (finalizedHeight : Nat) :
    VerifierV1State :=
  let accepted' := fun c => if c == resulting then true else s.acceptedCheckpointCommitment c
  if finalizedHeight > s.latestFinalizedHeight then
    { s with
      acceptedCheckpointCommitment := accepted'
      latestCheckpointCommitment := resulting
      latestFinalizedHeight := finalizedHeight }
  else
    { s with acceptedCheckpointCommitment := accepted' }

/--
  V1 `verifyAndAccept` and `_requireReceiptBindings` (commit cade001b):
  - Only checks `committeeRootCommitment != 0`, with no ancestry anchor check.
  - Only checks `acceptedCheckpointCommitment[prior]`, not tip equality.
  - Calls `_recordCheckpoint` unconditionally.
-/
def v1VerifyAndAccept
    (v1GuestAccepts : V1ReceiptPublicValues → Bool)
    (s : VerifierV1State)
    (pv : V1ReceiptPublicValues) : Except V1Error VerifierV1State := do
  if pv.proofProgramVersion != 1 || pv.committeeRootCommitment == 0 ||
     pv.resultingCheckpointCommitment == 0 || pv.proofNullifier == 0 ||
     pv.receiptCommitment == 0 || pv.mintAmountAtoms == 0 then
    throw .wrongBinding
  if !s.acceptedCheckpointCommitment pv.priorCheckpointCommitment then
    throw .unknownPriorCheckpoint
  if s.consumedProofNullifier pv.proofNullifier then
    throw .proofAlreadyConsumed
  if s.acceptedReceiptCommitment pv.receiptCommitment then
    throw .receiptAlreadyAccepted
  if !v1GuestAccepts pv then
    throw .invalidProof
  let s1 := { s with
    consumedProofNullifier := fun n => if n == pv.proofNullifier then true else s.consumedProofNullifier n
    acceptedReceiptCommitment := fun r => if r == pv.receiptCommitment then true else s.acceptedReceiptCommitment r }
  pure (v1RecordCheckpoint s1 pv.resultingCheckpointCommitment pv.finalizedHeight)

/--
  **Theorem (V1 P0-01 Exploit Counterexample):**
  In V1, because the guest takes `committeeRootCommitment` from prover input with no
  ancestry check (V1 `_requireReceiptBindings`) and `_recordCheckpoint` unconditionally inserts
  `resultingCheckpointCommitment` even when `finalizedHeight <= latestFinalizedHeight`
  (V1 `_recordCheckpoint`), an adversary with a fabricated committee root (`forgedCommittee ≠ legitCommittee`)
  and a forged checkpoint strictly below the tip (`forgedHeight < initHeight`) can:
  1. Get a forged receipt accepted and poison `acceptedCheckpointCommitment[forgedCheckpoint] = true`
     without advancing `latestFinalizedHeight`;
  2. Chain a second forged receipt using `forgedCheckpoint` as `priorCheckpointCommitment`,
     minting arbitrary amounts under the unauthenticated committee.
-/
theorem v1_p0_01_forge_checkpoint_and_accept_unauthenticated_committee
    (initCheckpoint : Bytes32) (initHeight : Nat)
    (legitCommittee forgedCommittee forgedCheckpoint1 forgedCheckpoint2 : Bytes32)
    (_hInit : initCheckpoint ≠ 0)
    (hHeight : 2 ≤ initHeight)
    (hForgedComm : forgedCommittee ≠ 0 ∧ forgedCommittee ≠ legitCommittee)
    (hForgedCp1 : forgedCheckpoint1 ≠ 0 ∧ forgedCheckpoint1 ≠ initCheckpoint)
    (hForgedCp2 : forgedCheckpoint2 ≠ 0) :
    let s0 := VerifierV1State.init initCheckpoint initHeight
    -- V1 guest verifies signature under caller-supplied committee with NO ancestry check:
    let v1Guest : V1ReceiptPublicValues → Bool := fun pv => pv.committeeRootCommitment != 0
    let pv1 : V1ReceiptPublicValues := {
      proofProgramVersion := 1
      committeeRootCommitment := forgedCommittee
      priorCheckpointCommitment := initCheckpoint
      resultingCheckpointCommitment := forgedCheckpoint1
      finalizedHeight := initHeight - 1  -- strictly below tip!
      receiptCommitment := 9001
      proofNullifier := 8001
      mintAmountAtoms := 1000000
    }
    let pv2 : V1ReceiptPublicValues := {
      proofProgramVersion := 1
      committeeRootCommitment := forgedCommittee
      priorCheckpointCommitment := forgedCheckpoint1  -- uses poisoned non-advancing checkpoint!
      resultingCheckpointCommitment := forgedCheckpoint2
      finalizedHeight := initHeight - 1
      receiptCommitment := 9002
      proofNullifier := 8002
      mintAmountAtoms := 5000000
    }
    ∃ s1 s2,
      v1VerifyAndAccept v1Guest s0 pv1 = .ok s1 ∧
      s1.latestFinalizedHeight = initHeight ∧
      s1.acceptedCheckpointCommitment forgedCheckpoint1 = true ∧
      v1VerifyAndAccept v1Guest s1 pv2 = .ok s2 ∧
      s2.acceptedReceiptCommitment 9002 = true ∧
      pv2.committeeRootCommitment ≠ legitCommittee := by
  intro s0 v1Guest pv1 pv2
  have hfc : (forgedCommittee == 0) = false := beq_false_of_ne hForgedComm.1
  have hfcBang : (forgedCommittee != 0) = true := by simp [bne, hfc]
  have hcp1 : (forgedCheckpoint1 == 0) = false := beq_false_of_ne hForgedCp1.1
  have hcp2 : (forgedCheckpoint2 == 0) = false := beq_false_of_ne hForgedCp2
  have hlt : ¬ (initHeight - 1 > initHeight) := by omega
  let s1 := v1RecordCheckpoint
    { s0 with
      consumedProofNullifier := fun n => if n == 8001 then true else s0.consumedProofNullifier n
      acceptedReceiptCommitment := fun r => if r == 9001 then true else s0.acceptedReceiptCommitment r }
    forgedCheckpoint1 (initHeight - 1)
  let s2 := v1RecordCheckpoint
    { s1 with
      consumedProofNullifier := fun n => if n == 8002 then true else s1.consumedProofNullifier n
      acceptedReceiptCommitment := fun r => if r == 9002 then true else s1.acceptedReceiptCommitment r }
    forgedCheckpoint2 (initHeight - 1)
  have hStep1 : v1VerifyAndAccept v1Guest s0 pv1 = .ok s1 := by
    unfold v1VerifyAndAccept
    simp [s0, s1, v1Guest, pv1, VerifierV1State.init, hfc, hfcBang, hcp1]
    rfl
  refine ⟨s1, s2, hStep1, ?_, ?_, ?_, ?_, hForgedComm.2⟩
  · simp [s1, v1RecordCheckpoint, hlt, s0, VerifierV1State.init]
  · simp [s1, v1RecordCheckpoint, hlt, s0, VerifierV1State.init]
  · unfold v1VerifyAndAccept
    simp [s2, s1, s0, v1Guest, pv2, VerifierV1State.init, v1RecordCheckpoint, hfc, hfcBang, hcp2, hlt]
    rfl
  · simp [s2, s1, s0, VerifierV1State.init, v1RecordCheckpoint, hlt]


/-! ## Section 2: Hand-Written Model of PFTLReceiptFinalityVerifierV2.sol (partial; see header) -/

/-- Immutable deployment configuration (V2 `Config` and immutables; no `sp1Verifier`, no size bounds). -/
structure VerifierV2Config where
  programVKey : Bytes32
  pftlChainIdHash : Bytes32
  pftlGenesisHashCommitment : Bytes32
  pftlProtocolVersion : Nat
  routeIdCommitment : Bytes32
  nativeNavAssetIdCommitment : Bytes32
  settlementAssetIdCommitment : Bytes32
  destinationChainId : Nat
  controller : Address
  wrappedToken : Address
  wrappedTokenRuntimeCodeHash : Bytes32
  ancestryAnchorCommitment : Bytes32
  ancestryAnchorHeight : Nat
  deriving Repr, DecidableEq

/-- Constructor non-zero checks (V2 `constructor`; the `block.chainid` and codehash checks are omitted). -/
def VerifierV2Config.valid (cfg : VerifierV2Config) : Prop :=
  cfg.programVKey ≠ 0 ∧
  cfg.pftlChainIdHash ≠ 0 ∧
  cfg.pftlGenesisHashCommitment ≠ 0 ∧
  cfg.pftlProtocolVersion ≠ 0 ∧
  cfg.routeIdCommitment ≠ 0 ∧
  cfg.nativeNavAssetIdCommitment ≠ 0 ∧
  cfg.settlementAssetIdCommitment ≠ 0 ∧
  cfg.destinationChainId ≠ 0 ∧
  cfg.controller ≠ 0 ∧
  cfg.wrappedToken ≠ 0 ∧
  cfg.wrappedTokenRuntimeCodeHash ≠ 0 ∧
  cfg.ancestryAnchorCommitment ≠ 0 ∧
  cfg.ancestryAnchorHeight > 0

/-- Subset of V2 `ReceiptPublicValues` (eleven commitment fields and `routeEpoch`/`policyHashCommitment` omitted). -/
structure ReceiptPublicValues where
  proofProgramVersion : Nat
  pftlChainIdHash : Bytes32
  pftlGenesisHashCommitment : Bytes32
  pftlProtocolVersion : Nat
  ancestryRootCommitment : Bytes32
  ancestrySegmentCommitment : Bytes32
  provenCommitteeRootCommitment : Bytes32
  committeeRootCommitment : Bytes32
  routeIdCommitment : Bytes32
  routeTrustClass : Bytes32
  nativeNavAssetIdCommitment : Bytes32
  settlementAssetIdCommitment : Bytes32
  acceptedReceiptCode : Bytes32
  packetDigest : Bytes32
  destinationChainId : Nat
  controller : Address
  wrappedToken : Address
  recipient : Address
  mintAmountAtoms : Nat
  settlementValueAtoms : Nat
  packetNonce : Bytes32
  deadline : Nat
  sourceHeight : Nat
  priorCheckpointCommitment : Bytes32
  resultingCheckpointCommitment : Bytes32
  finalizedHeight : Nat
  receiptIdentifier : Bytes32
  proofNullifier : Bytes32
  deriving Repr, DecidableEq

/-- V2 `CheckpointPublicValues`. -/
structure CheckpointPublicValues where
  proofProgramVersion : Nat
  pftlChainIdHash : Bytes32
  pftlGenesisHashCommitment : Bytes32
  pftlProtocolVersion : Nat
  ancestryRootCommitment : Bytes32
  ancestrySegmentCommitment : Bytes32
  provenCommitteeRootCommitment : Bytes32
  committeeRootCommitment : Bytes32
  priorCheckpointCommitment : Bytes32
  resultingCheckpointCommitment : Bytes32
  finalizedHeight : Nat
  proofNullifier : Bytes32
  deriving Repr, DecidableEq

/-- Subset of the V2 custom errors. -/
inductive V2Error where
  | zeroValue
  | wrongBinding
  | wrongAncestryRoot
  | absentAncestrySegment
  | committeeRootNotProven
  | unknownPriorCheckpoint
  | staleCheckpoint
  | proofAlreadyConsumed
  | receiptAlreadyConsumed
  | invalidProof
  deriving Repr, DecidableEq

/-- Mutable V2 storage plus a model-only ghost log `acceptedReceipts` (the contract has no such log). -/
structure VerifierV2State where
  ancestryAnchorCommitment : Bytes32
  ancestryAnchorHeight : Nat
  pinnedTipCommitment : Bytes32
  pinnedTipHeight : Nat
  canonicalCheckpointHeight : Bytes32 → Nat
  consumedProofNullifier : Bytes32 → Bool
  consumedReceiptIdentifier : Bytes32 → Bool
  /-- Ghost log of all accepted receipts (newest first). -/
  acceptedReceipts : List ReceiptPublicValues

/-- State right after the V2 `constructor`. -/
def VerifierV2State.init (cfg : VerifierV2Config) : VerifierV2State where
  ancestryAnchorCommitment := cfg.ancestryAnchorCommitment
  ancestryAnchorHeight := cfg.ancestryAnchorHeight
  pinnedTipCommitment := cfg.ancestryAnchorCommitment
  pinnedTipHeight := cfg.ancestryAnchorHeight
  canonicalCheckpointHeight := fun c =>
    if c == cfg.ancestryAnchorCommitment then cfg.ancestryAnchorHeight else 0
  consumedProofNullifier := fun _ => false
  consumedReceiptIdentifier := fun _ => false
  acceptedReceipts := []

/-- V2 `_requireAncestry`. -/
def requireAncestry
    (anchor root segment provenCommittee suppliedCommittee : Bytes32) : Except V2Error Unit :=
  if root != anchor then .error .wrongAncestryRoot
  else if segment == 0 then .error .absentAncestrySegment
  else if provenCommittee == 0 then .error .committeeRootNotProven
  else if suppliedCommittee != provenCommittee then .error .committeeRootNotProven
  else .ok ()

/-- V2 `_advanceTipIfStrictlyGreater`. -/
def advanceTipIfStrictlyGreater
    (s : VerifierV2State) (resulting : Bytes32) (finalizedHeight : Nat) :
    Except V2Error VerifierV2State :=
  if resulting == 0 then .error .zeroValue
  else if finalizedHeight <= s.pinnedTipHeight then
    .ok s
  else
    .ok { s with
      pinnedTipCommitment := resulting
      pinnedTipHeight := finalizedHeight
      canonicalCheckpointHeight := fun c =>
        if c == resulting then finalizedHeight else s.canonicalCheckpointHeight c }

/-- V2 `_requireReceiptBindings`, first block only, plus the `committeeRootCommitment` non-zero check. -/
def requireReceiptBindings (cfg : VerifierV2Config) (pv : ReceiptPublicValues) :
    Except V2Error Unit :=
  if pv.proofProgramVersion != 2 ||
     pv.pftlChainIdHash != cfg.pftlChainIdHash ||
     pv.pftlGenesisHashCommitment != cfg.pftlGenesisHashCommitment ||
     pv.pftlProtocolVersion != cfg.pftlProtocolVersion ||
     pv.routeIdCommitment != cfg.routeIdCommitment ||
     pv.nativeNavAssetIdCommitment != cfg.nativeNavAssetIdCommitment ||
     pv.settlementAssetIdCommitment != cfg.settlementAssetIdCommitment ||
     pv.routeTrustClass != TRUST_CLASS_TRUSTLESS_FINALITY ||
     pv.acceptedReceiptCode != ACCEPTED_EXPORT_RECEIPT_CODE ||
     pv.destinationChainId != cfg.destinationChainId ||
     pv.controller != cfg.controller ||
     pv.wrappedToken != cfg.wrappedToken ||
     pv.packetDigest == 0 ||
     pv.recipient == 0 ||
     pv.mintAmountAtoms == 0 ||
     pv.settlementValueAtoms == 0 ||
     pv.packetNonce == 0 ||
     pv.deadline == 0 ||
     pv.sourceHeight == 0 ||
     pv.resultingCheckpointCommitment == 0 ||
     pv.proofNullifier == 0 ||
     pv.receiptIdentifier == 0 ||
     pv.committeeRootCommitment == 0 then
    .error .wrongBinding
  else
    .ok ()

/-- V2 `verifyAndAccept`, without `_requireBounds`, the encoding check and the real SP1 call. -/
def v2VerifyAndAccept
    (cfg : VerifierV2Config)
    (proofOk : ReceiptPublicValues → Bool)
    (s : VerifierV2State)
    (pv : ReceiptPublicValues) : Except V2Error VerifierV2State :=
  match requireReceiptBindings cfg pv with
  | .error e => .error e
  | .ok () =>
    match requireAncestry s.ancestryAnchorCommitment pv.ancestryRootCommitment
      pv.ancestrySegmentCommitment pv.provenCommitteeRootCommitment pv.committeeRootCommitment with
    | .error e => .error e
    | .ok () =>
      if s.canonicalCheckpointHeight pv.priorCheckpointCommitment == 0 then
        .error .unknownPriorCheckpoint
      else if s.consumedReceiptIdentifier pv.receiptIdentifier then
        .error .receiptAlreadyConsumed
      else if s.consumedProofNullifier pv.proofNullifier then
        .error .proofAlreadyConsumed
      else if !proofOk pv then
        .error .invalidProof
      else
        let s1 : VerifierV2State := { s with
          consumedProofNullifier := fun n =>
            if n == pv.proofNullifier then true else s.consumedProofNullifier n
          consumedReceiptIdentifier := fun r =>
            if r == pv.receiptIdentifier then true else s.consumedReceiptIdentifier r
          acceptedReceipts := pv :: s.acceptedReceipts }
        advanceTipIfStrictlyGreater s1 pv.resultingCheckpointCommitment pv.finalizedHeight

/-- V2 `advanceCheckpoint`, without `_requireBounds`, the encoding check and the real SP1 call. -/
def v2AdvanceCheckpoint
    (cfg : VerifierV2Config)
    (proofOk : CheckpointPublicValues → Bool)
    (s : VerifierV2State)
    (pv : CheckpointPublicValues) : Except V2Error VerifierV2State :=
  if pv.proofProgramVersion != 2 ||
     pv.pftlChainIdHash != cfg.pftlChainIdHash ||
     pv.pftlGenesisHashCommitment != cfg.pftlGenesisHashCommitment ||
     pv.pftlProtocolVersion != cfg.pftlProtocolVersion ||
     pv.resultingCheckpointCommitment == 0 ||
     pv.proofNullifier == 0 then
    .error .wrongBinding
  else
    match requireAncestry s.ancestryAnchorCommitment pv.ancestryRootCommitment
      pv.ancestrySegmentCommitment pv.provenCommitteeRootCommitment pv.committeeRootCommitment with
    | .error e => .error e
    | .ok () =>
      if pv.priorCheckpointCommitment != s.pinnedTipCommitment then
        .error .unknownPriorCheckpoint
      else if pv.finalizedHeight <= s.pinnedTipHeight then
        .error .staleCheckpoint
      else if s.consumedProofNullifier pv.proofNullifier then
        .error .proofAlreadyConsumed
      else if !proofOk pv then
        .error .invalidProof
      else
        let s1 : VerifierV2State := { s with
          consumedProofNullifier := fun n =>
            if n == pv.proofNullifier then true else s.consumedProofNullifier n }
        advanceTipIfStrictlyGreater s1 pv.resultingCheckpointCommitment pv.finalizedHeight


/-! ## Section 3: Assumed Proof Soundness & Trace Semantics -/

/--
  ASSUMPTION, not a result: the SP1 V2 guest is sound. Every theorem that takes
  `ProofSound` as a hypothesis holds only if the guest really guarantees this.
  The package does not check the guest. `ValidAncestrySegment` and
  `ValidCheckpointSucc` are left abstract; in particular `ValidAncestrySegment`
  does not relate the committee to the checkpoint height, so a stale-committee
  attack cannot even be stated in this model.
-/
structure ProofSound
    (proofReceiptOk : ReceiptPublicValues → Bool)
    (proofCheckpointOk : CheckpointPublicValues → Bool)
    (ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop)
    (ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop) : Prop where
  receipt_sound : ∀ pv, proofReceiptOk pv = true →
    ValidAncestrySegment pv.ancestryRootCommitment pv.ancestrySegmentCommitment
      pv.provenCommitteeRootCommitment ∧
    ValidCheckpointSucc pv.priorCheckpointCommitment pv.resultingCheckpointCommitment
      pv.finalizedHeight
  checkpoint_sound : ∀ pv, proofCheckpointOk pv = true →
    ValidAncestrySegment pv.ancestryRootCommitment pv.ancestrySegmentCommitment
      pv.provenCommitteeRootCommitment ∧
    ValidCheckpointSucc pv.priorCheckpointCommitment pv.resultingCheckpointCommitment
      pv.finalizedHeight

/-- Inductive proven ancestry chain rooted at immutable `anchor` at height `anchorHeight`. -/
inductive AncestryChain
    (anchor : Bytes32) (anchorHeight : Nat)
    (ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop) : Bytes32 → Nat → Prop where
  | root : AncestryChain anchor anchorHeight ValidCheckpointSucc anchor anchorHeight
  | step :
      ∀ {prior resulting : Bytes32} {hPrior hResulting : Nat},
        AncestryChain anchor anchorHeight ValidCheckpointSucc prior hPrior →
        ValidCheckpointSucc prior resulting hResulting →
        AncestryChain anchor anchorHeight ValidCheckpointSucc resulting hResulting

/-- Single valid step of `PFTLReceiptFinalityVerifierV2`. -/
inductive V2Step
    (cfg : VerifierV2Config)
    (proofReceiptOk : ReceiptPublicValues → Bool)
    (proofCheckpointOk : CheckpointPublicValues → Bool) :
    VerifierV2State → VerifierV2State → Prop where
  | verifyAndAccept (s s' : VerifierV2State) (pv : ReceiptPublicValues) :
      v2VerifyAndAccept cfg proofReceiptOk s pv = .ok s' →
      V2Step cfg proofReceiptOk proofCheckpointOk s s'
  | advanceCheckpoint (s s' : VerifierV2State) (pv : CheckpointPublicValues) :
      v2AdvanceCheckpoint cfg proofCheckpointOk s pv = .ok s' →
      V2Step cfg proofReceiptOk proofCheckpointOk s s'

/-- Reflexive-transitive closure of `V2Step` (multi-step trace). -/
inductive V2Trace
    (cfg : VerifierV2Config)
    (proofReceiptOk : ReceiptPublicValues → Bool)
    (proofCheckpointOk : CheckpointPublicValues → Bool) :
    VerifierV2State → VerifierV2State → Prop where
  | refl (s : VerifierV2State) :
      V2Trace cfg proofReceiptOk proofCheckpointOk s s
  | tail {s1 s2 s3 : VerifierV2State} :
      V2Trace cfg proofReceiptOk proofCheckpointOk s1 s2 →
      V2Step cfg proofReceiptOk proofCheckpointOk s2 s3 →
      V2Trace cfg proofReceiptOk proofCheckpointOk s1 s3

/-- Reachability from `VerifierV2State.init cfg`. -/
def V2Reachable
    (cfg : VerifierV2Config)
    (proofReceiptOk : ReceiptPublicValues → Bool)
    (proofCheckpointOk : CheckpointPublicValues → Bool)
    (s : VerifierV2State) : Prop :=
  V2Trace cfg proofReceiptOk proofCheckpointOk (VerifierV2State.init cfg) s


/-! ## Section 4: Extraction Lemmas for `v2VerifyAndAccept` and `v2AdvanceCheckpoint` -/

theorem requireAncestry_ok_iff
    {anchor root segment proven supplied : Bytes32} :
    requireAncestry anchor root segment proven supplied = .ok () ↔
      root = anchor ∧ segment ≠ 0 ∧ proven ≠ 0 ∧ supplied = proven := by
  unfold requireAncestry
  constructor
  · intro h
    by_cases h1 : root != anchor
    · simp [h1] at h
    · by_cases h2 : segment == 0
      · simp [h1, h2] at h
      · by_cases h3 : proven == 0
        · simp [h1, h2, h3] at h
        · by_cases h4 : supplied != proven
          · simp [h1, h2, h3, h4] at h
          · simp_all [bne, beq_iff_eq]
  · rintro ⟨h1, h2, h3, h4⟩
    subst h1; subst h4
    have h2' : (segment == 0) = false := beq_false_of_ne h2
    have h3' : (supplied == 0) = false := beq_false_of_ne h3
    simp [h2', h3']

theorem advanceTipIfStrictlyGreater_ok
    {s s' : VerifierV2State} {res : Bytes32} {h : Nat}
    (hok : advanceTipIfStrictlyGreater s res h = .ok s') :
    res ≠ 0 ∧
    ((h ≤ s.pinnedTipHeight ∧ s' = s) ∨
     (s.pinnedTipHeight < h ∧
      s' = { s with
        pinnedTipCommitment := res
        pinnedTipHeight := h
        canonicalCheckpointHeight := fun c =>
          if c == res then h else s.canonicalCheckpointHeight c })) := by
  unfold advanceTipIfStrictlyGreater at hok
  split at hok
  · simp at hok
  · rename_i hres
    have hresNe : res ≠ 0 := by simpa using hres
    refine ⟨hresNe, ?_⟩
    split at hok
    · rename_i hle
      left
      cases hok
      exact ⟨hle, rfl⟩
    · rename_i hle
      right
      cases hok
      exact ⟨Nat.lt_of_not_le hle, rfl⟩

theorem v2VerifyAndAccept_elim
    {cfg : VerifierV2Config} {proofOk : ReceiptPublicValues → Bool}
    {s s' : VerifierV2State} {pv : ReceiptPublicValues}
    (hok : v2VerifyAndAccept cfg proofOk s pv = .ok s') :
    pv.ancestryRootCommitment = s.ancestryAnchorCommitment ∧
    pv.ancestrySegmentCommitment ≠ 0 ∧
    pv.provenCommitteeRootCommitment ≠ 0 ∧
    pv.committeeRootCommitment = pv.provenCommitteeRootCommitment ∧
    s.canonicalCheckpointHeight pv.priorCheckpointCommitment ≠ 0 ∧
    s.consumedReceiptIdentifier pv.receiptIdentifier = false ∧
    s.consumedProofNullifier pv.proofNullifier = false ∧
    proofOk pv = true ∧
    advanceTipIfStrictlyGreater
      { s with
        consumedProofNullifier := fun n =>
          if n == pv.proofNullifier then true else s.consumedProofNullifier n
        consumedReceiptIdentifier := fun r =>
          if r == pv.receiptIdentifier then true else s.consumedReceiptIdentifier r
        acceptedReceipts := pv :: s.acceptedReceipts }
      pv.resultingCheckpointCommitment pv.finalizedHeight = .ok s' := by
  unfold v2VerifyAndAccept at hok
  cases hBind : requireReceiptBindings cfg pv with
  | error e => simp [hBind] at hok
  | ok u =>
    rw [hBind] at hok
    cases hAnc : requireAncestry s.ancestryAnchorCommitment pv.ancestryRootCommitment
        pv.ancestrySegmentCommitment pv.provenCommitteeRootCommitment pv.committeeRootCommitment with
    | error e => simp [hAnc] at hok
    | ok u2 =>
      rw [hAnc] at hok
      dsimp at hok
      have ⟨hRoot, hSeg, hProv, hComm⟩ := requireAncestry_ok_iff.mp hAnc
      split at hok; · simp at hok
      rename_i hPrior
      split at hok; · simp at hok
      rename_i hRec
      split at hok; · simp at hok
      rename_i hNul
      split at hok; · simp at hok
      rename_i hPrf
      refine ⟨hRoot, hSeg, hProv, hComm, ?_, ?_, ?_, ?_, hok⟩
      · simpa using hPrior
      · cases h : s.consumedReceiptIdentifier pv.receiptIdentifier <;> simp_all
      · cases h : s.consumedProofNullifier pv.proofNullifier <;> simp_all
      · cases h : proofOk pv <;> simp_all

theorem v2AdvanceCheckpoint_elim
    {cfg : VerifierV2Config} {proofOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State} {pv : CheckpointPublicValues}
    (hok : v2AdvanceCheckpoint cfg proofOk s pv = .ok s') :
    pv.ancestryRootCommitment = s.ancestryAnchorCommitment ∧
    pv.ancestrySegmentCommitment ≠ 0 ∧
    pv.provenCommitteeRootCommitment ≠ 0 ∧
    pv.committeeRootCommitment = pv.provenCommitteeRootCommitment ∧
    pv.priorCheckpointCommitment = s.pinnedTipCommitment ∧
    s.pinnedTipHeight < pv.finalizedHeight ∧
    s.consumedProofNullifier pv.proofNullifier = false ∧
    proofOk pv = true ∧
    pv.resultingCheckpointCommitment ≠ 0 ∧
    s' = { s with
      pinnedTipCommitment := pv.resultingCheckpointCommitment
      pinnedTipHeight := pv.finalizedHeight
      canonicalCheckpointHeight := fun c =>
        if c == pv.resultingCheckpointCommitment then pv.finalizedHeight
        else s.canonicalCheckpointHeight c
      consumedProofNullifier := fun n =>
        if n == pv.proofNullifier then true else s.consumedProofNullifier n } := by
  unfold v2AdvanceCheckpoint at hok
  split at hok; · simp at hok
  cases hAnc : requireAncestry s.ancestryAnchorCommitment pv.ancestryRootCommitment
      pv.ancestrySegmentCommitment pv.provenCommitteeRootCommitment pv.committeeRootCommitment with
  | error e => simp [hAnc] at hok
  | ok u =>
    rw [hAnc] at hok
    dsimp at hok
    have ⟨hRoot, hSeg, hProv, hComm⟩ := requireAncestry_ok_iff.mp hAnc
    split at hok; · simp at hok
    rename_i hPrior
    split at hok; · simp at hok
    rename_i hStale
    split at hok; · simp at hok
    rename_i hNul
    split at hok; · simp at hok
    rename_i hPrf
    have hPriorEq : pv.priorCheckpointCommitment = s.pinnedTipCommitment := by
      simpa [bne, beq_iff_eq] using hPrior
    have hLt : s.pinnedTipHeight < pv.finalizedHeight := Nat.lt_of_not_le hStale
    have hNulF : s.consumedProofNullifier pv.proofNullifier = false := by
      cases h : s.consumedProofNullifier pv.proofNullifier <;> simp_all
    have hPrfT : proofOk pv = true := by
      cases h : proofOk pv <;> simp_all
    have ⟨hResNe, hAdv⟩ := advanceTipIfStrictlyGreater_ok hok
    rcases hAdv with ⟨hLe, _⟩ | ⟨_, hEq⟩
    · simp at hLe; omega
    · exact ⟨hRoot, hSeg, hProv, hComm, hPriorEq, hLt, hNulF, hPrfT, hResNe, hEq⟩


/-! ## Section 5: Theorems About the V2 Model -/

/--
  **One-step restatement (V2 rejects an unproven committee):**
  If a receipt claims `committeeRootCommitment ≠ provenCommitteeRootCommitment` OR
  `ancestryRootCommitment ≠ ancestryAnchorCommitment`, `v2VerifyAndAccept` rejects it.
-/
theorem v2_rejects_unauthenticated_committee
    (cfg : VerifierV2Config) (proofOk : ReceiptPublicValues → Bool)
    (s : VerifierV2State) (pv : ReceiptPublicValues)
    (hBad : pv.committeeRootCommitment ≠ pv.provenCommitteeRootCommitment ∨
            pv.ancestryRootCommitment ≠ s.ancestryAnchorCommitment) :
    ∀ s', v2VerifyAndAccept cfg proofOk s pv ≠ .ok s' := by
  intro s' hok
  have h := v2VerifyAndAccept_elim hok
  rcases hBad with hComm | hRoot
  · exact hComm h.2.2.2.1
  · exact hRoot h.1

/--
  **One-step restatement (a non-advancing receipt leaves the checkpoint map alone):**
  Unlike V1 (`_recordCheckpoint`), if `pv.finalizedHeight ≤ s.pinnedTipHeight`,
  `v2VerifyAndAccept` leaves `canonicalCheckpointHeight`, `pinnedTipCommitment`,
  and `pinnedTipHeight` completely untouched.
-/
theorem v2_non_advancing_does_not_record_checkpoint
    (cfg : VerifierV2Config) (proofOk : ReceiptPublicValues → Bool)
    (s s' : VerifierV2State) (pv : ReceiptPublicValues)
    (hok : v2VerifyAndAccept cfg proofOk s pv = .ok s')
    (hLe : pv.finalizedHeight ≤ s.pinnedTipHeight) :
    s'.canonicalCheckpointHeight = s.canonicalCheckpointHeight ∧
    s'.pinnedTipCommitment = s.pinnedTipCommitment ∧
    s'.pinnedTipHeight = s.pinnedTipHeight := by
  have h := v2VerifyAndAccept_elim hok
  have ⟨_, hAdv⟩ := advanceTipIfStrictlyGreater_ok h.2.2.2.2.2.2.2.2
  rcases hAdv with ⟨_, hEq⟩ | ⟨hLt, _⟩
  · subst hEq; exact ⟨rfl, rfl, rfl⟩
  · simp at hLt; omega

/-- Combined inductive invariant for V2 states. -/
structure V2Invariant
    (cfg : VerifierV2Config)
    (ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop)
    (ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop)
    (s : VerifierV2State) : Prop where
  anchor_immutable :
    s.ancestryAnchorCommitment = cfg.ancestryAnchorCommitment ∧
    s.ancestryAnchorHeight = cfg.ancestryAnchorHeight
  tip_pos : s.pinnedTipHeight > 0
  tip_ge_anchor : cfg.ancestryAnchorHeight ≤ s.pinnedTipHeight
  tip_is_canonical : s.canonicalCheckpointHeight s.pinnedTipCommitment = s.pinnedTipHeight
  canonical_has_ancestry : ∀ c, s.canonicalCheckpointHeight c > 0 →
    AncestryChain cfg.ancestryAnchorCommitment cfg.ancestryAnchorHeight ValidCheckpointSucc
      c (s.canonicalCheckpointHeight c)
  accepted_receipts_proven : ∀ pv ∈ s.acceptedReceipts,
    pv.ancestryRootCommitment = cfg.ancestryAnchorCommitment ∧
    pv.committeeRootCommitment = pv.provenCommitteeRootCommitment ∧
    ValidAncestrySegment cfg.ancestryAnchorCommitment pv.ancestrySegmentCommitment
      pv.committeeRootCommitment

theorem v2_invariant_init
    (cfg : VerifierV2Config) (hCfg : cfg.valid)
    (ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop)
    (ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop) :
    V2Invariant cfg ValidAncestrySegment ValidCheckpointSucc (VerifierV2State.init cfg) where
  anchor_immutable := ⟨rfl, rfl⟩
  tip_pos := hCfg.2.2.2.2.2.2.2.2.2.2.2.2
  tip_ge_anchor := Nat.le_refl _
  tip_is_canonical := by simp [VerifierV2State.init]
  canonical_has_ancestry := by
    intro c hc
    simp [VerifierV2State.init] at hc ⊢
    by_cases hEq : c = cfg.ancestryAnchorCommitment
    · subst hEq
      simp
      exact AncestryChain.root
    · simp [hEq] at hc
  accepted_receipts_proven := by
    intro pv hMem
    simp [VerifierV2State.init] at hMem

theorem v2_invariant_step
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop}
    {ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop}
    (hSound : ProofSound proofReceiptOk proofCheckpointOk ValidAncestrySegment ValidCheckpointSucc)
    {s s' : VerifierV2State}
    (hInv : V2Invariant cfg ValidAncestrySegment ValidCheckpointSucc s)
    (hStep : V2Step cfg proofReceiptOk proofCheckpointOk s s') :
    V2Invariant cfg ValidAncestrySegment ValidCheckpointSucc s' := by
  cases hStep with
  | verifyAndAccept pv hok =>
    have ⟨hRoot, _hSeg, _hProv, hComm, hPriorPos, _hRec, _hNul, hPrf, hAdv⟩ :=
      v2VerifyAndAccept_elim hok
    have ⟨hAncSeg, hSucc⟩ := hSound.receipt_sound pv hPrf
    have hRootCfg : pv.ancestryRootCommitment = cfg.ancestryAnchorCommitment := by
      rw [hRoot, hInv.anchor_immutable.1]
    have hPriorGt : s.canonicalCheckpointHeight pv.priorCheckpointCommitment > 0 :=
      Nat.pos_of_ne_zero hPriorPos
    have hPriorChain := hInv.canonical_has_ancestry pv.priorCheckpointCommitment hPriorGt
    have hNewRecOk :
        pv.ancestryRootCommitment = cfg.ancestryAnchorCommitment ∧
        pv.committeeRootCommitment = pv.provenCommitteeRootCommitment ∧
        ValidAncestrySegment cfg.ancestryAnchorCommitment pv.ancestrySegmentCommitment
          pv.committeeRootCommitment := by
      refine ⟨hRootCfg, hComm, ?_⟩
      rw [← hRootCfg, hComm]
      exact hAncSeg
    have ⟨_hResNe, hCase⟩ := advanceTipIfStrictlyGreater_ok hAdv
    rcases hCase with ⟨_, hEq⟩ | ⟨hLt, hEq⟩
    · subst hEq
      refine {
        anchor_immutable := hInv.anchor_immutable
        tip_pos := hInv.tip_pos
        tip_ge_anchor := hInv.tip_ge_anchor
        tip_is_canonical := hInv.tip_is_canonical
        canonical_has_ancestry := hInv.canonical_has_ancestry
        accepted_receipts_proven := ?_
      }
      intro r hr
      rcases List.mem_cons.mp hr with rfl | hOld
      · exact hNewRecOk
      · exact hInv.accepted_receipts_proven r hOld
    · subst hEq
      refine {
        anchor_immutable := hInv.anchor_immutable
        tip_pos := Nat.lt_trans hInv.tip_pos hLt
        tip_ge_anchor := Nat.le_trans hInv.tip_ge_anchor (Nat.le_of_lt hLt)
        tip_is_canonical := by simp
        canonical_has_ancestry := ?_
        accepted_receipts_proven := ?_
      }
      · intro c hc
        by_cases hEqC : c = pv.resultingCheckpointCommitment
        · subst hEqC
          simp
          exact AncestryChain.step hPriorChain hSucc
        · have hBeq : (c == pv.resultingCheckpointCommitment) = false := beq_false_of_ne hEqC
          simp [hBeq] at hc ⊢
          exact hInv.canonical_has_ancestry c hc
      · intro r hr
        rcases List.mem_cons.mp hr with rfl | hOld
        · exact hNewRecOk
        · exact hInv.accepted_receipts_proven r hOld
  | advanceCheckpoint pv hok =>
    have ⟨_hRoot, _hSeg, _hProv, _hComm, hPriorTip, hLt, _hNul, hPrf, _hResNe, hEq⟩ :=
      v2AdvanceCheckpoint_elim hok
    have ⟨_hAncSeg, hSucc⟩ := hSound.checkpoint_sound pv hPrf
    have hTipPos : s.canonicalCheckpointHeight s.pinnedTipCommitment > 0 := by
      rw [hInv.tip_is_canonical]
      exact hInv.tip_pos
    have hTipChain := hInv.canonical_has_ancestry s.pinnedTipCommitment hTipPos
    rw [← hPriorTip] at hTipChain
    subst hEq
    refine {
      anchor_immutable := hInv.anchor_immutable
      tip_pos := Nat.lt_trans hInv.tip_pos hLt
      tip_ge_anchor := Nat.le_trans hInv.tip_ge_anchor (Nat.le_of_lt hLt)
      tip_is_canonical := by simp
      canonical_has_ancestry := ?_
      accepted_receipts_proven := hInv.accepted_receipts_proven
    }
    intro c hc
    by_cases hEqC : c = pv.resultingCheckpointCommitment
    · subst hEqC
      simp
      exact AncestryChain.step hTipChain hSucc
    · have hBeq : (c == pv.resultingCheckpointCommitment) = false := beq_false_of_ne hEqC
      simp [hBeq] at hc ⊢
      exact hInv.canonical_has_ancestry c hc

/-- Master inductive invariant over all reachable V2 states. -/
theorem v2_invariant_reachable
    {cfg : VerifierV2Config} (hCfg : cfg.valid)
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop}
    {ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop}
    (hSound : ProofSound proofReceiptOk proofCheckpointOk ValidAncestrySegment ValidCheckpointSucc)
    {s : VerifierV2State}
    (hReach : V2Reachable cfg proofReceiptOk proofCheckpointOk s) :
    V2Invariant cfg ValidAncestrySegment ValidCheckpointSucc s := by
  induction hReach with
  | refl => exact v2_invariant_init cfg hCfg ValidAncestrySegment ValidCheckpointSucc
  | tail _ hStep ih => exact v2_invariant_step hSound ih hStep

/--
  **Theorem (committee ancestry over every reachable V2 state; ASSUMES `ProofSound`):**
  In any reachable state of the model, if the SP1 guest is sound:
  1. Every checkpoint `c` with `canonicalCheckpointHeight c > 0` has a valid proven
     `AncestryChain` rooted at immutable `cfg.ancestryAnchorCommitment`.
  2. Every accepted receipt uses a committee root equal to `provenCommitteeRootCommitment`
     derived from a valid ancestry segment rooted at `cfg.ancestryAnchorCommitment`
     (never an unauthenticated attacker-supplied committee).
-/
theorem v2_inductive_committee_ancestry_soundness
    {cfg : VerifierV2Config} (hCfg : cfg.valid)
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop}
    {ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop}
    (hSound : ProofSound proofReceiptOk proofCheckpointOk ValidAncestrySegment ValidCheckpointSucc)
    {s : VerifierV2State}
    (hReach : V2Reachable cfg proofReceiptOk proofCheckpointOk s) :
    (∀ c, s.canonicalCheckpointHeight c > 0 →
      AncestryChain cfg.ancestryAnchorCommitment cfg.ancestryAnchorHeight ValidCheckpointSucc
        c (s.canonicalCheckpointHeight c)) ∧
    (∀ pv ∈ s.acceptedReceipts,
      pv.ancestryRootCommitment = cfg.ancestryAnchorCommitment ∧
      pv.committeeRootCommitment = pv.provenCommitteeRootCommitment ∧
      ValidAncestrySegment cfg.ancestryAnchorCommitment pv.ancestrySegmentCommitment
        pv.committeeRootCommitment) := by
  have hInv := v2_invariant_reachable hCfg hSound hReach
  exact ⟨hInv.canonical_has_ancestry, hInv.accepted_receipts_proven⟩

/--
  **Theorems (tip monotonicity; canonical tip under `ProofSound`):**
  - Every single step preserves `s.pinnedTipHeight ≤ s'.pinnedTipHeight`.
  - Every multi-step trace `s →* s'` preserves `s.pinnedTipHeight ≤ s'.pinnedTipHeight`.
  - Every `advanceCheckpoint` step STRICTLY increases `pinnedTipHeight`.
  - In every reachable state, `canonicalCheckpointHeight[pinnedTipCommitment] = pinnedTipHeight`.
-/
theorem v2_step_tip_monotone
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State}
    (hStep : V2Step cfg proofReceiptOk proofCheckpointOk s s') :
    s.pinnedTipHeight ≤ s'.pinnedTipHeight := by
  cases hStep with
  | verifyAndAccept pv hok =>
    have h := v2VerifyAndAccept_elim hok
    have ⟨_, hCase⟩ := advanceTipIfStrictlyGreater_ok h.2.2.2.2.2.2.2.2
    rcases hCase with ⟨_, hEq⟩ | ⟨hLt, hEq⟩
    · subst hEq; exact Nat.le_refl _
    · subst hEq; exact Nat.le_of_lt hLt
  | advanceCheckpoint pv hok =>
    have h := v2AdvanceCheckpoint_elim hok
    rcases h with ⟨_, _, _, _, _, hLt, _, _, _, hEq⟩
    subst hEq; exact Nat.le_of_lt hLt

theorem v2_tip_height_monotone
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State}
    (hTrace : V2Trace cfg proofReceiptOk proofCheckpointOk s s') :
    s.pinnedTipHeight ≤ s'.pinnedTipHeight := by
  induction hTrace with
  | refl => exact Nat.le_refl _
  | tail _ hStep ih => exact Nat.le_trans ih (v2_step_tip_monotone hStep)

theorem v2_advanceCheckpoint_strictly_increases_tip
    {cfg : VerifierV2Config} {proofOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State} {pv : CheckpointPublicValues}
    (hok : v2AdvanceCheckpoint cfg proofOk s pv = .ok s') :
    s.pinnedTipHeight < s'.pinnedTipHeight := by
  have h := v2AdvanceCheckpoint_elim hok
  rcases h with ⟨_, _, _, _, _, hLt, _, _, _, hEq⟩
  subst hEq; exact hLt

theorem v2_pinned_tip_is_canonical
    {cfg : VerifierV2Config} (hCfg : cfg.valid)
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop}
    {ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop}
    (hSound : ProofSound proofReceiptOk proofCheckpointOk ValidAncestrySegment ValidCheckpointSucc)
    {s : VerifierV2State}
    (hReach : V2Reachable cfg proofReceiptOk proofCheckpointOk s) :
    s.canonicalCheckpointHeight s.pinnedTipCommitment = s.pinnedTipHeight :=
  (v2_invariant_reachable hCfg hSound hReach).tip_is_canonical

/--
  **Theorems (no receipt or nullifier replay along any trace of the model):**
  - Consumed receipt identifiers and proof nullifiers are monotonically preserved along traces.
  - Once `verifyAndAccept` accepts `pv`, NO subsequent step in any trace can accept any
    receipt with the same `receiptIdentifier` or `proofNullifier`.
-/
theorem v2_step_consumed_monotone
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State}
    (hStep : V2Step cfg proofReceiptOk proofCheckpointOk s s') :
    (∀ r, s.consumedReceiptIdentifier r = true → s'.consumedReceiptIdentifier r = true) ∧
    (∀ n, s.consumedProofNullifier n = true → s'.consumedProofNullifier n = true) := by
  cases hStep with
  | verifyAndAccept pv hok =>
    have h := v2VerifyAndAccept_elim hok
    have ⟨_, hCase⟩ := advanceTipIfStrictlyGreater_ok h.2.2.2.2.2.2.2.2
    rcases hCase with ⟨_, hEq⟩ | ⟨_, hEq⟩ <;> subst hEq
    · constructor
      · intro r hr; by_cases hEqR : r == pv.receiptIdentifier <;> simp [hEqR, hr]
      · intro n hn; by_cases hEqN : n == pv.proofNullifier <;> simp [hEqN, hn]
    · constructor
      · intro r hr; by_cases hEqR : r == pv.receiptIdentifier <;> simp [hEqR, hr]
      · intro n hn; by_cases hEqN : n == pv.proofNullifier <;> simp [hEqN, hn]
  | advanceCheckpoint pv hok =>
    have h := v2AdvanceCheckpoint_elim hok
    rcases h with ⟨_, _, _, _, _, _, _, _, _, hEq⟩
    subst hEq
    constructor
    · intro r hr; exact hr
    · intro n hn; by_cases hEqN : n == pv.proofNullifier <;> simp [hEqN, hn]

theorem v2_trace_consumed_monotone
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s s' : VerifierV2State}
    (hTrace : V2Trace cfg proofReceiptOk proofCheckpointOk s s') :
    (∀ r, s.consumedReceiptIdentifier r = true → s'.consumedReceiptIdentifier r = true) ∧
    (∀ n, s.consumedProofNullifier n = true → s'.consumedProofNullifier n = true) := by
  induction hTrace with
  | refl => exact ⟨fun _ h => h, fun _ h => h⟩
  | tail _ hStep ih =>
    have hS := v2_step_consumed_monotone hStep
    exact ⟨fun r hr => hS.1 r (ih.1 r hr), fun n hn => hS.2 n (ih.2 n hn)⟩

theorem v2_no_receipt_replay
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s0 s1 s2 : VerifierV2State} {pv1 pv2 : ReceiptPublicValues}
    (hAcc1 : v2VerifyAndAccept cfg proofReceiptOk s0 pv1 = .ok s1)
    (hTrace : V2Trace cfg proofReceiptOk proofCheckpointOk s1 s2)
    (hSameId : pv2.receiptIdentifier = pv1.receiptIdentifier) :
    ∀ s3, v2VerifyAndAccept cfg proofReceiptOk s2 pv2 ≠ .ok s3 := by
  intro s3 hAcc2
  have h1 := v2VerifyAndAccept_elim hAcc1
  have ⟨_, hCase1⟩ := advanceTipIfStrictlyGreater_ok h1.2.2.2.2.2.2.2.2
  have hCons1 : s1.consumedReceiptIdentifier pv1.receiptIdentifier = true := by
    rcases hCase1 with ⟨_, hEq⟩ | ⟨_, hEq⟩ <;> subst hEq <;> simp
  have hCons2 : s2.consumedReceiptIdentifier pv1.receiptIdentifier = true :=
    (v2_trace_consumed_monotone hTrace).1 pv1.receiptIdentifier hCons1
  have h2 := v2VerifyAndAccept_elim hAcc2
  rw [hSameId, hCons2] at h2
  exact Bool.noConfusion h2.2.2.2.2.2.1

theorem v2_no_nullifier_replay
    {cfg : VerifierV2Config}
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {s0 s1 s2 : VerifierV2State} {pv1 pv2 : ReceiptPublicValues}
    (hAcc1 : v2VerifyAndAccept cfg proofReceiptOk s0 pv1 = .ok s1)
    (hTrace : V2Trace cfg proofReceiptOk proofCheckpointOk s1 s2)
    (hSameNull : pv2.proofNullifier = pv1.proofNullifier) :
    ∀ s3, v2VerifyAndAccept cfg proofReceiptOk s2 pv2 ≠ .ok s3 := by
  intro s3 hAcc2
  have h1 := v2VerifyAndAccept_elim hAcc1
  have ⟨_, hCase1⟩ := advanceTipIfStrictlyGreater_ok h1.2.2.2.2.2.2.2.2
  have hCons1 : s1.consumedProofNullifier pv1.proofNullifier = true := by
    rcases hCase1 with ⟨_, hEq⟩ | ⟨_, hEq⟩ <;> subst hEq <;> simp
  have hCons2 : s2.consumedProofNullifier pv1.proofNullifier = true :=
    (v2_trace_consumed_monotone hTrace).2 pv1.proofNullifier hCons1
  have h2 := v2VerifyAndAccept_elim hAcc2
  rw [hSameNull, hCons2] at h2
  exact Bool.noConfusion h2.2.2.2.2.2.2.1


/-! ## Section 6: Two Hardening Notes on V2 `verifyAndAccept` / `_advanceTipIfStrictlyGreater` -/

/--
  **Hardening note A (tracked in postfiatorg/postfiatl1v2 issue #372):**
  V2 `_advanceTipIfStrictlyGreater` writes `canonicalCheckpointHeight[resulting] = finalizedHeight`
  without checking that `canonicalCheckpointHeight[resulting] == 0`.
  This worked example (one concrete state, permissive proof predicate) shows that if the
  SP1 guest does not bind each checkpoint commitment to one height, a proof that reuses an
  already-canonical commitment at a higher height overwrites the stored height.
  It is safe only if the guest guarantees one height per commitment. The package does not
  check the guest.
-/
theorem v2_canonical_height_overwrite_without_height_uniqueness :
    let cfg : VerifierV2Config := {
      programVKey := 1, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
      pftlProtocolVersion := 1, routeIdCommitment := 4, nativeNavAssetIdCommitment := 5,
      settlementAssetIdCommitment := 6, destinationChainId := 1, controller := 7,
      wrappedToken := 8, wrappedTokenRuntimeCodeHash := 9,
      ancestryAnchorCommitment := 100, ancestryAnchorHeight := 10
    }
    let s0 := VerifierV2State.init cfg
    let permissiveProof : ReceiptPublicValues → Bool := fun _ => true
    let pv : ReceiptPublicValues := {
      proofProgramVersion := 2, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
      pftlProtocolVersion := 1, ancestryRootCommitment := 100,
      ancestrySegmentCommitment := 555, provenCommitteeRootCommitment := 777,
      committeeRootCommitment := 777, routeIdCommitment := 4,
      routeTrustClass := TRUST_CLASS_TRUSTLESS_FINALITY,
      nativeNavAssetIdCommitment := 5, settlementAssetIdCommitment := 6,
      acceptedReceiptCode := ACCEPTED_EXPORT_RECEIPT_CODE, packetDigest := 11,
      destinationChainId := 1, controller := 7, wrappedToken := 8, recipient := 12,
      mintAmountAtoms := 50, settlementValueAtoms := 50, packetNonce := 13,
      deadline := 999, sourceHeight := 15,
      priorCheckpointCommitment := 100,
      resultingCheckpointCommitment := 100,  -- already canonical at height 10!
      finalizedHeight := 25,                 -- > pinnedTipHeight (10)
      receiptIdentifier := 3001, proofNullifier := 4001
    }
    ∃ s1,
      s0.canonicalCheckpointHeight 100 = 10 ∧
      v2VerifyAndAccept cfg permissiveProof s0 pv = .ok s1 ∧
      s1.canonicalCheckpointHeight 100 = 25 := by
  intro cfg s0 permissiveProof pv
  refine ⟨{ s0 with
    pinnedTipCommitment := 100
    pinnedTipHeight := 25
    canonicalCheckpointHeight := fun c => if c == 100 then 25 else s0.canonicalCheckpointHeight c
    consumedProofNullifier := fun n => if n == 4001 then true else s0.consumedProofNullifier n
    consumedReceiptIdentifier := fun r => if r == 3001 then true else s0.consumedReceiptIdentifier r
    acceptedReceipts := [pv] }, rfl, ?_, rfl⟩
  rfl

/--
  **Hardening note A, conditional safety:** under the ASSUMPTION `CheckpointHeightUnique`
  (any `AncestryChain` from the anchor gives each commitment one height) plus `ProofSound`,
  a non-zero `canonicalCheckpointHeight[c]` never changes in one step from a reachable state.
-/
def CheckpointHeightUnique
    (anchor : Bytes32) (anchorHeight : Nat)
    (ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop) : Prop :=
  ∀ c h1 h2,
    AncestryChain anchor anchorHeight ValidCheckpointSucc c h1 →
    AncestryChain anchor anchorHeight ValidCheckpointSucc c h2 →
    h1 = h2

theorem v2_canonical_height_immutable_under_height_uniqueness
    {cfg : VerifierV2Config} (hCfg : cfg.valid)
    {proofReceiptOk : ReceiptPublicValues → Bool}
    {proofCheckpointOk : CheckpointPublicValues → Bool}
    {ValidAncestrySegment : Bytes32 → Bytes32 → Bytes32 → Prop}
    {ValidCheckpointSucc : Bytes32 → Bytes32 → Nat → Prop}
    (hSound : ProofSound proofReceiptOk proofCheckpointOk ValidAncestrySegment ValidCheckpointSucc)
    (hUnique : CheckpointHeightUnique cfg.ancestryAnchorCommitment cfg.ancestryAnchorHeight ValidCheckpointSucc)
    {s s' : VerifierV2State}
    (hReach : V2Reachable cfg proofReceiptOk proofCheckpointOk s)
    (hStep : V2Step cfg proofReceiptOk proofCheckpointOk s s')
    (c : Bytes32) (hPos : s.canonicalCheckpointHeight c > 0) :
    s'.canonicalCheckpointHeight c = s.canonicalCheckpointHeight c := by
  have hInv := v2_invariant_reachable hCfg hSound hReach
  have hInv' := v2_invariant_step hSound hInv hStep
  have hChain1 := hInv.canonical_has_ancestry c hPos
  have hPos' : s'.canonicalCheckpointHeight c > 0 := by
    cases hStep with
    | verifyAndAccept pv hok =>
      have h := v2VerifyAndAccept_elim hok
      have ⟨_, hCase⟩ := advanceTipIfStrictlyGreater_ok h.2.2.2.2.2.2.2.2
      rcases hCase with ⟨_, hEq⟩ | ⟨hLt, hEq⟩
      · subst hEq; exact hPos
      · subst hEq
        by_cases hEqC : c = pv.resultingCheckpointCommitment
        · subst hEqC; simp; exact Nat.lt_trans hInv.tip_pos hLt
        · have hBeq : (c == pv.resultingCheckpointCommitment) = false := beq_false_of_ne hEqC
          simp [hBeq]; exact hPos
    | advanceCheckpoint pv hok =>
      have h := v2AdvanceCheckpoint_elim hok
      rcases h with ⟨_, _, _, _, _, hLt, _, _, _, hEq⟩
      subst hEq
      by_cases hEqC : c = pv.resultingCheckpointCommitment
      · subst hEqC; simp; exact Nat.lt_trans hInv.tip_pos hLt
      · have hBeq : (c == pv.resultingCheckpointCommitment) = false := beq_false_of_ne hEqC
        simp [hBeq]; exact hPos
  have hChain2 := hInv'.canonical_has_ancestry c hPos'
  exact hUnique c (s'.canonicalCheckpointHeight c) (s.canonicalCheckpointHeight c) hChain2 hChain1

/--
  **Hardening note B (tracked in postfiatorg/postfiatl1v2 issue #373):**
  `advanceCheckpoint` requires `prior == pinnedTipCommitment`, but `verifyAndAccept` only
  requires `canonicalCheckpointHeight[prior] != 0` and then calls
  `_advanceTipIfStrictlyGreater`. This worked example shows that `verifyAndAccept` can move
  the tip forward from an older canonical checkpoint, skipping the current tip.
  It is safe only if the SP1 guest guarantees a single linear chain above the anchor.
  The package does not check the guest.
-/
theorem v2_verifyAndAccept_can_advance_from_non_tip_prior :
    let cfg : VerifierV2Config := {
      programVKey := 1, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
      pftlProtocolVersion := 1, routeIdCommitment := 4, nativeNavAssetIdCommitment := 5,
      settlementAssetIdCommitment := 6, destinationChainId := 1, controller := 7,
      wrappedToken := 8, wrappedTokenRuntimeCodeHash := 9,
      ancestryAnchorCommitment := 100, ancestryAnchorHeight := 10
    }
    let s0 := VerifierV2State.init cfg
    let cpPv : CheckpointPublicValues := {
      proofProgramVersion := 2, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
      pftlProtocolVersion := 1, ancestryRootCommitment := 100,
      ancestrySegmentCommitment := 500, provenCommitteeRootCommitment := 700,
      committeeRootCommitment := 700, priorCheckpointCommitment := 100,
      resultingCheckpointCommitment := 200, finalizedHeight := 20, proofNullifier := 4000
    }
    let recPv : ReceiptPublicValues := {
      proofProgramVersion := 2, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
      pftlProtocolVersion := 1, ancestryRootCommitment := 100,
      ancestrySegmentCommitment := 501, provenCommitteeRootCommitment := 701,
      committeeRootCommitment := 701, routeIdCommitment := 4,
      routeTrustClass := TRUST_CLASS_TRUSTLESS_FINALITY,
      nativeNavAssetIdCommitment := 5, settlementAssetIdCommitment := 6,
      acceptedReceiptCode := ACCEPTED_EXPORT_RECEIPT_CODE, packetDigest := 11,
      destinationChainId := 1, controller := 7, wrappedToken := 8, recipient := 12,
      mintAmountAtoms := 50, settlementValueAtoms := 50, packetNonce := 13,
      deadline := 999, sourceHeight := 15,
      priorCheckpointCommitment := 100,      -- OLDER canonical checkpoint (≠ pinnedTip 200)!
      resultingCheckpointCommitment := 300,  -- replaces tip 200 -> 300!
      finalizedHeight := 30,
      receiptIdentifier := 3002, proofNullifier := 4002
    }
    ∃ s1 s2,
      v2AdvanceCheckpoint cfg (fun _ => true) s0 cpPv = .ok s1 ∧
      s1.pinnedTipCommitment = 200 ∧
      recPv.priorCheckpointCommitment ≠ s1.pinnedTipCommitment ∧
      v2VerifyAndAccept cfg (fun _ => true) s1 recPv = .ok s2 ∧
      s2.pinnedTipCommitment = 300 ∧
      s2.pinnedTipHeight = 30 := by
  intro cfg s0 cpPv recPv
  let s1 : VerifierV2State := { s0 with
    pinnedTipCommitment := 200
    pinnedTipHeight := 20
    canonicalCheckpointHeight := fun c => if c == 200 then 20 else s0.canonicalCheckpointHeight c
    consumedProofNullifier := fun n => if n == 4000 then true else s0.consumedProofNullifier n }
  let s2 : VerifierV2State := { s1 with
    pinnedTipCommitment := 300
    pinnedTipHeight := 30
    canonicalCheckpointHeight := fun c => if c == 300 then 30 else s1.canonicalCheckpointHeight c
    consumedProofNullifier := fun n => if n == 4002 then true else s1.consumedProofNullifier n
    consumedReceiptIdentifier := fun r => if r == 3002 then true else s1.consumedReceiptIdentifier r
    acceptedReceipts := [recPv] }
  exact ⟨s1, s2, rfl, rfl, by decide, rfl, rfl, rfl⟩

end BridgeFinality.VerifierV2

