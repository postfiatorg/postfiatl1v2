import BridgeFinality

open BridgeFinality.VerifierV2
open BridgeFinality.ExportRefund
open BridgeFinality.SolanaBridge
open BridgeFinality.OptionDSolanaAndGenesis

private def isErr {E A : Type} [BEq E] (x : Except E A) (e : E) : Bool :=
  match x with
  | .error e' => e' == e
  | .ok _ => false

private def isOk {E A : Type} [BEq A] (x : Except E A) (a : A) : Bool :=
  match x with
  | .ok a' => a' == a
  | .error _ => false

private def check (name : String) (cond : Bool) : IO Bool := do
  if cond then
    IO.println s!"  [PASS] {name}"
    pure true
  else
    IO.println s!"  [FAIL] {name}"
    pure false

/-! ## Part A Executable Tests: V1 P0-01 Exploit vs V2 Rejection -/

private def runPartATests : IO Bool := do
  IO.println "=== Part A: historical V1 and V2, then current checkpoint authority ==="
  let mut ok := true

  -- 1. V1 P0-01 exploit: forged committee + below-tip checkpoint poisons accepted set and mints
  let v1s0 := VerifierV1State.init 100 50
  let v1Guest : V1ReceiptPublicValues → Bool := fun pv => pv.committeeRootCommitment != 0
  let v1Pv1 : V1ReceiptPublicValues := {
    proofProgramVersion := 1
    committeeRootCommitment := 99999 -- forged attacker committee!
    priorCheckpointCommitment := 100
    resultingCheckpointCommitment := 666 -- forged checkpoint below tip
    finalizedHeight := 49
    receiptCommitment := 9001
    proofNullifier := 8001
    mintAmountAtoms := 1000000
  }
  let v1Pv2 : V1ReceiptPublicValues := {
    proofProgramVersion := 1
    committeeRootCommitment := 99999
    priorCheckpointCommitment := 666 -- chains off poisoned below-tip checkpoint!
    resultingCheckpointCommitment := 667
    finalizedHeight := 49
    receiptCommitment := 9002
    proofNullifier := 8002
    mintAmountAtoms := 5000000
  }
  let v1ExploitOk : Bool :=
    match v1VerifyAndAccept v1Guest v1s0 v1Pv1 with
    | .ok s1 =>
      match v1VerifyAndAccept v1Guest s1 v1Pv2 with
      | .ok s2 =>
        s1.latestFinalizedHeight == 50 &&
        s1.acceptedCheckpointCommitment 666 &&
        s2.acceptedReceiptCommitment 9002
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "V1 P0-01 exploit succeeds (forged committee + below-tip checkpoint chains mint)" v1ExploitOk)

  -- 2. V2 rejects the exact same unauthenticated committee attack
  let cfg : VerifierV2Config := {
    programVKey := 1, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
    pftlProtocolVersion := 1, routeIdCommitment := 4, nativeNavAssetIdCommitment := 5,
    settlementAssetIdCommitment := 6, destinationChainId := 1, controller := 7,
    wrappedToken := 8, wrappedTokenRuntimeCodeHash := 9,
    ancestryAnchorCommitment := 100, ancestryAnchorHeight := 50
  }
  let v2s0 := VerifierV2State.init cfg
  let baseRec : ReceiptPublicValues := {
    proofProgramVersion := 2, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
    pftlProtocolVersion := 1, ancestryRootCommitment := 100,
    ancestrySegmentCommitment := 555, provenCommitteeRootCommitment := 777,
    committeeRootCommitment := 777, routeIdCommitment := 4,
    routeTrustClass := TRUST_CLASS_TRUSTLESS_FINALITY,
    nativeNavAssetIdCommitment := 5, settlementAssetIdCommitment := 6,
    acceptedReceiptCode := ACCEPTED_EXPORT_RECEIPT_CODE, packetDigest := 11,
    destinationChainId := 1, controller := 7, wrappedToken := 8, recipient := 12,
    mintAmountAtoms := 1000000, settlementValueAtoms := 1000000, packetNonce := 13,
    deadline := 999, sourceHeight := 45,
    priorCheckpointCommitment := 100, resultingCheckpointCommitment := 666,
    finalizedHeight := 49, receiptIdentifier := 9001, proofNullifier := 8001
  }
  let forgedCommPv := { baseRec with committeeRootCommitment := 99999 }
  let wrongRootPv := { baseRec with ancestryRootCommitment := 999 }
  let v2RejectsForgedComm :=
    isErr (v2VerifyAndAccept cfg (fun _ => true) v2s0 forgedCommPv) .committeeRootNotProven
  let v2RejectsWrongRoot :=
    isErr (v2VerifyAndAccept cfg (fun _ => true) v2s0 wrongRootPv) .wrongAncestryRoot
  ok := ok && (← check "V2 rejects forged committee root (CommitteeRootNotProven)" v2RejectsForgedComm)
  ok := ok && (← check "V2 rejects wrong ancestry root (WrongAncestryRoot)" v2RejectsWrongRoot)

  -- 3. V2 non-advancing receipt does NOT record checkpoint 666 as canonical; replay rejected
  let v2NonAdvOk : Bool :=
    match v2VerifyAndAccept cfg (fun _ => true) v2s0 baseRec with
    | .ok s1 =>
      let notRecorded := s1.canonicalCheckpointHeight 666 == 0
      let tipUnchanged := s1.pinnedTipHeight == 50 && s1.pinnedTipCommitment == 100
      let chainedRejected :=
        isErr (v2VerifyAndAccept cfg (fun _ => true) s1
          { baseRec with priorCheckpointCommitment := 666, receiptIdentifier := 9002, proofNullifier := 8002 })
          .unknownPriorCheckpoint
      let replayRejected :=
        isErr (v2VerifyAndAccept cfg (fun _ => true) s1
          { baseRec with proofNullifier := 8003 })
          .receiptAlreadyConsumed
      let nullifierReplayRejected :=
        isErr (v2VerifyAndAccept cfg (fun _ => true) s1
          { baseRec with receiptIdentifier := 9004 })
          .proofAlreadyConsumed
      notRecorded && tipUnchanged && chainedRejected && replayRejected && nullifierReplayRejected
    | .error _ => false
  ok := ok && (← check "V2 non-advancing proof leaves canonicalCheckpointHeight clean & blocks replay" v2NonAdvOk)

  -- 4. V2 advanceCheckpoint strictly advances tip & rejects stale height
  let cpPv : CheckpointPublicValues := {
    proofProgramVersion := 2, pftlChainIdHash := 2, pftlGenesisHashCommitment := 3,
    pftlProtocolVersion := 1, ancestryRootCommitment := 100,
    ancestrySegmentCommitment := 556, provenCommitteeRootCommitment := 778,
    committeeRootCommitment := 778, priorCheckpointCommitment := 100,
    resultingCheckpointCommitment := 200, finalizedHeight := 60, proofNullifier := 8100
  }
  let v2AdvOk : Bool :=
    match v2AdvanceCheckpoint cfg (fun _ => true) v2s0 cpPv with
    | .ok s1 =>
      let advanced := s1.pinnedTipCommitment == 200 && s1.pinnedTipHeight == 60 &&
        s1.canonicalCheckpointHeight 200 == 60
      let staleRejected :=
        isErr (v2AdvanceCheckpoint cfg (fun _ => true) s1
          { cpPv with priorCheckpointCommitment := 200, resultingCheckpointCommitment := 201,
                      finalizedHeight := 60, proofNullifier := 8101 })
          .staleCheckpoint
      advanced && staleRejected
    | .error _ => false
  ok := ok && (← check "V2 advanceCheckpoint strictly advances tip & rejects equal/stale height" v2AdvOk)

  -- 5. V2 edge case: canonicalCheckpointHeight overwrite if guest lacks height uniqueness
  let edgeOverwriteOk : Bool :=
    match v2VerifyAndAccept cfg (fun _ => true) v2s0
      { baseRec with resultingCheckpointCommitment := 100, finalizedHeight := 75 } with
    | .ok s1 => v2s0.canonicalCheckpointHeight 100 == 50 && s1.canonicalCheckpointHeight 100 == 75
    | .error _ => false
  ok := ok && (← check "Historical V2 hardening note A: without guest height-uniqueness, _advanceTipIfStrictlyGreater overwrites canonicalCheckpointHeight" edgeOverwriteOk)

  let anchor := BridgeFinality.CheckpointAuthority.initial 100 50 7
  let claim : BridgeFinality.CheckpointAuthority.Claim := ⟨100, 50, 7, 200, 51, 8, 9, 1⟩
  let advanced := BridgeFinality.CheckpointAuthority.commit anchor claim .advance
  ok := ok && (← check "Current verifier binds starting authority"
    (BridgeFinality.CheckpointAuthority.commit anchor { claim with starting := 8 } .advance).isNone)
  let replayOk := match advanced with
    | none => false
    | some s =>
      let shared := { claim with nullifier := 2 }
      (BridgeFinality.CheckpointAuthority.commit s { shared with result := 300 } (.mint 5)).isNone &&
      (BridgeFinality.CheckpointAuthority.commit s { shared with finalized := 52 } (.mint 5)).isNone &&
      (BridgeFinality.CheckpointAuthority.commit s { shared with resulting := 9 } (.mint 5)).isNone &&
      match BridgeFinality.CheckpointAuthority.commit s shared (.cancel 5) with
      | none => false
      | some t =>
        (BridgeFinality.CheckpointAuthority.commit t { shared with nullifier := 3 } (.mint 5)).isNone &&
        (BridgeFinality.CheckpointAuthority.commit t shared (.mint 6)).isNone &&
        (BridgeFinality.CheckpointAuthority.commit t { shared with nullifier := 3 } (.mint 6)).isSome
  ok := ok && (← check "Current verifier rejects forks, overwrites and replay but permits distinct receipts" replayOk)

  pure ok

/-! ## Part B Executable Tests: Export/Refund Mutual Exclusion & Cancellation Race -/

private def runPartBTests : IO Bool := do
  IO.println "=== Part B: Cross-Chain Export/Refund Mutual Exclusion ==="
  let mut ok := true

  -- 1. Verified BFT_CHECKPOINT route: Export -> EthMint -> L1Consume -> L1Refund rejected
  let s0 := JointBridgeState.init 1 .bftCheckpoint false 1000 1000 500 12
  let consumePathOk : Bool :=
    match l1ExportDebit s0 42 7 250 10 5000 5 with
    | .ok s1 =>
      match ethConsumeMint s1 42 4000 with
      | .ok s2 =>
        let ethCancelBlocked := isErr (ethCancelExpired s2 42 6000) .ethPacketAlreadyConsumed
        let l1RefundBlockedBeforeConsume :=
          isErr (l1RefundSource s2 42 (expectedNonConsumptionProofHash 1 42 15) 15) .missingEthCancelProof
        match l1DestinationConsume s2 42 100 112 with
        | .ok s3 =>
          let l1RefundBlockedAfterConsume :=
            isErr (l1RefundSource s3 42 (expectedNonConsumptionProofHash 1 42 15) 15) .missingEthCancelProof
          let supplyConserved :=
            s3.pftlSpendableSupply + s3.outstandingBridgeClaims + s3.ethereumSpendableSupply == 1000
          let crossChainBound :=
            decide (s3.pftlSpendableSupply + s3.ethTotalMinted ≤ 1000 + s3.ethTotalBurned)
          ethCancelBlocked && l1RefundBlockedBeforeConsume && l1RefundBlockedAfterConsume &&
            supplyConserved && crossChainBound
        | .error _ => false
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "BFT route: Export -> EthMint -> L1Consume blocks cancel & refund, keeps both supply bounds" consumePathOk)

  -- 2. Verified BFT_CHECKPOINT route: Export -> EthCancel -> L1Refund -> EthMint & L1Consume rejected
  let refundPathOk : Bool :=
    match l1ExportDebit s0 43 8 250 10 5000 5 with
    | .ok s1 =>
      let cancelTooEarly := isErr (ethCancelExpired s1 43 5000) .ethCancelBeforeDeadline
      let refundWithoutCancel :=
        isErr (l1RefundSource s1 43 (expectedNonConsumptionProofHash 1 43 15) 15) .missingEthCancelProof
      match ethCancelExpired s1 43 5001 with
      | .ok s2 =>
        let mintAfterCancel := isErr (ethConsumeMint s2 43 4999) .ethPacketAlreadyConsumed
        match l1RefundSource s2 43 (expectedNonConsumptionProofHash 1 43 15) 15 with
        | .ok s3 =>
          let consumeAfterRefund :=
            isErr (l1DestinationConsume s3 43 100 112) .missingEthConsumeProof
          let supplyRestored := s3.pftlSpendableSupply == 1000 && s3.outstandingBridgeClaims == 0
          cancelTooEarly && refundWithoutCancel && mintAfterCancel && consumeAfterRefund && supplyRestored
        | .error _ => false
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "BFT route: Export -> EthCancel -> L1Refund blocks mint & consume, restores supply" refundPathOk)

  -- 3. Model without the Ethereum proof check (CONTROLLED route, operator not modelled)
  let ctrl0 := JointBridgeState.init 1 .controlled false 100 100 50 12
  let doubleSpendWitness : Bool :=
    match l1ExportDebit ctrl0 42 7 10 10 50 5 with
    | .ok s1 =>
      match l1RefundSource s1 42 (expectedNonConsumptionProofHash 1 42 15) 15 with
      | .ok s2 =>
        match ethConsumeMint s2 42 40 with
        | .ok s3 =>
          (match s3.exportPackets 42 with
           | some pkt => pkt.status == .sourceRefunded
           | none => false) &&
          s3.ethMinted 42 && s3.pftlSpendableSupply == 100 && s3.ethTotalMinted == 10 &&
          decide (s3.pftlSpendableSupply + s3.ethTotalMinted > 100 + s3.ethTotalBurned)
        | .error _ => false
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "Model without the Ethereum proof check (CONTROLLED, no operator modelled): refund + mint breaks the supply bound" doubleSpendWitness)

  pure ok

/-! ## Part C Executable Tests: Solana Bridge Deposit & Cap Bound -/

private def runPartCTests : IO Bool := do
  IO.println "=== Part C: Solana Bridge Deposit, Epoch Binding & Cap Bound ==="
  let mut ok := true

  let anchor : SolanaLightClient := {
    epoch := 10, validatorSetHash := 444, totalStake := 600,
    knownKeyTableHash := 555, handoff := none
  }
  let pins : SolanaRoutePins := {
    genesisHash := 111, routeBinding := 222, shredVersion := 3,
    slotsPerEpoch := 100, recorderProgram := 333, vaultAddress := 777,
    anchorSlot := 1000, anchor := anchor
  }
  let s0 := SolanaLedgerState.init pins 100 120 (some 1000) 999

  -- 1. Verified epoch handoff 10 -> 11
  let j11 : SolanaHandoffJournal := {
    recorderProgram := 333, slot := 1105, shredVersion := 3, slotsPerEpoch := 100,
    epoch := 11, predecessorSetHash := 444, nextSetHash := 445,
    totalStake := 650, listedStake := some 610, keyTableHash := 555
  }
  let s1Opt := applyVerifiedHandoff (fun _ => true) s0.route j11
  let handoffAndBatchOk : Bool :=
    match s1Opt with
    | .ok r1 =>
      let s1 := { s0 with route := r1 }
      let ev1 : SolanaDepositEvidence := {
        programId := 777, slot := 1050, recipient := 101, amountAtoms := 30, depositId := 1
      }
      let ev2 : SolanaDepositEvidence := {
        programId := 777, slot := 1110, recipient := 102, amountAtoms := 25, depositId := 2
      }
      let pv : SolanaDepositPublicValues := {
        certificateSlot := 1120, validatorSetHash := 445, totalStake := 650,
        shredVersion := 3, routeBinding := 222, receipts := [ev1, ev2]
      }
      -- Intra-batch duplicate rejected
      let intraDupRejected :=
        isErr (creditVerified (fun _ => true) s1 { pv with receipts := [ev1, ev1] })
          .duplicateDeposit
      -- Wrong validator set rejected
      let badValSetRejected :=
        isErr (creditVerified (fun _ => true) s1 { pv with validatorSetHash := 999 })
          .validatorSetMismatch
      -- Unauthenticated epoch rejected
      let badEpochRejected :=
        isErr (creditVerified (fun _ => true) s1 { pv with certificateSlot := 1250 })
          .unauthenticatedCertificateEpoch
      -- Valid batch succeeds: supply 100 -> 155, cap max(120, 155) = 155 <= 120 + 55
      match creditVerified (fun _ => true) s1 pv with
      | .ok s2 =>
        let capCorrect := s2.issuedSupply == 155 && s2.navCap == 155
        -- Cross-batch duplicate rejected
        let crossDupRejected :=
          isErr (creditVerified (fun _ => true) s2 { pv with receipts := [ev2] })
            .duplicateDeposit
        intraDupRejected && badValSetRejected && badEpochRejected && capCorrect && crossDupRejected
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "Solana handoff + valid batch cap bound + intra/cross-batch dup & epoch checks" handoffAndBatchOk)

  -- 2. Atomic failure when pre-existing supply > cap (supply - cap > amount)
  let sOver := SolanaLedgerState.init pins 150 120 (some 1000) 999
  let evOver : SolanaDepositEvidence := {
    programId := 777, slot := 1010, recipient := 101, amountAtoms := 20, depositId := 99
  }
  let pvOver : SolanaDepositPublicValues := {
    certificateSlot := 1020, validatorSetHash := 444, totalStake := 600,
    shredVersion := 3, routeBinding := 222, receipts := [evOver]
  }
  let atomicCapFail :=
    isErr (creditVerified (fun _ => true) sOver pvOver) .proofBoundedNavCapExceeded
  ok := ok && (← check "Solana batch fails atomically when supply - cap > amount" atomicCapFail)

  pure ok

/-! ## Part D Executable Tests: #586 Genesis Binding, #608 Governance Exclusivity, #571 PFSOLRC2 & Holds -/

private def runPartDTests : IO Bool := do
  IO.println "=== Part D: Option D Solana (PFSOLRC2), #586 Genesis Binding & #608 Exclusivity ==="
  let mut ok := true

  -- 1. #586 Genesis-bound compact_vote_activation_height
  let hashGen : Genesis → Nat := fun g =>
    g.chainId * 1000003 + g.protocolVersion * 1009 +
    (match g.compactVoteActivationHeight with | none => 0 | some h => h + 1) * 37 +
    (match g.rootAccountHash with | none => 0 | some r => r + 1) * 7 +
    (if g.valid then 1 else 0)
  let committedGen : Genesis := {
    chainId := 42, protocolVersion := 1,
    compactVoteActivationHeight := some 100, rootAccountHash := some 777, valid := true
  }
  let dom : FinalityDomain := {
    chainId := 42, genesisHash := hashGen committedGen, protocolVersion := 1
  }
  let forgedGen : Genesis := { committedGen with compactVoteActivationHeight := some 1 }
  let invalidGen : Genesis := { committedGen with valid := false }
  let genesisOk : Bool :=
    isOk (authenticatedCompactVoteActivationHeight hashGen dom committedGen) (some 100) &&
    isErr (authenticatedCompactVoteActivationHeight hashGen dom forgedGen) .genesisMismatch &&
    isErr (authenticatedCompactVoteActivationHeight hashGen dom invalidGen) .invalidGenesis &&
    (usesCompactVotes (some 100) 99 == false) &&
    (usesCompactVotes (some 100) 100 == true)
  ok := ok && (← check "#586 genesis binding accepts committed genesis & rejects forged activation height" genesisOk)

  -- 2. #608 Governance batch payload exclusivity
  let cleanPayload : CommitteeTransitionPayload := {
    batchId := 55, validatorRegistryUpdates := [901],
    amendments := [], cobaltAuthorityTransitions := [],
    governanceAgentDryRuns := [], fastswapBootstraps := [],
    fastpayRecoveryBootstraps := [], vaultBridgeRouteProfileActivations := [],
    storageCommitmentActivations := [], storageCommitmentCancellations := [],
    rootApproval := none, validatorChange := none, profileApproval := none,
    extraPayloadKeys := []
  }
  let govOk : Bool :=
    isOk (verifyCommitteeTransitionPayload .activatedBelowProposal 55 "governance" 6 7 cleanPayload) 901 &&
    isErr (verifyCommitteeTransitionPayload .activatedBelowProposal 55 "governance" 6 7
      { cleanPayload with rootApproval := some 1 }) .mustContainSingleRegistryUpdate &&
    isErr (verifyCommitteeTransitionPayload .blockDomainEpoch 55 "governance" 6 7
      { cleanPayload with validatorChange := some 2 }) .mustContainSingleRegistryUpdate &&
    isErr (verifyCommitteeTransitionPayload .activatedBelowProposal 55 "governance" 6 7
      { cleanPayload with profileApproval := some 3 }) .mustContainSingleRegistryUpdate &&
    isErr (verifyCommitteeTransitionPayload .blockDomainEpoch 55 "governance" 6 7
      { cleanPayload with extraPayloadKeys := ["future_action"] }) .mustContainSingleRegistryUpdate &&
    isErr (verifyCommitteeTransitionPayload .activatedBelowProposal 55 "governance" 6 7
      { cleanPayload with cobaltAuthorityTransitions := [1] }) .mustContainSingleRegistryUpdate &&
    isErr (verifyCommitteeTransitionPayload .activatedBelowProposal 55 "governance" 6 7
      { cleanPayload with validatorRegistryUpdates := [901, 902] }) .mustContainSingleRegistryUpdate
  ok := ok && (← check "#608 committee transition rejects root_approval, validator_change, profile_approval, unknown keys & extra actions" govOk)

  -- 3. #571 PFSOLRC2 32-byte Option D recipient roundtrip & genesis route gating
  let optDBytes : OptionDRecipientBytes := ⟨List.replicate 32 (0xab : UInt8), by decide⟩
  let legBytes : LegacyRecipientBytes := ⟨List.replicate 20 (0x0b : UInt8), by decide⟩
  let optDAddr := encodeOptionDRecipient optDBytes
  let legAddr := encodeLegacyRecipient legBytes
  let legacyGen : Genesis := { committedGen with rootAccountHash := none }
  let pfsolrc2Ok : Bool :=
    (decodeOptionDRecipient optDAddr == some optDBytes) &&
    isCanonicalOptionDAddress optDAddr &&
    !isCanonicalLegacyAddress optDAddr &&
    !isCanonicalOptionDAddress legAddr &&
    isOk (validateSolanaDepositForGenesis committedGen { magic := .pfsolDP3, recipients := [optDAddr] }) () &&
    isErr (validateSolanaDepositForGenesis committedGen { magic := .pfsolDP1, recipients := [legAddr] })
      .requiresOptionDRootJournal &&
    isErr (validateSolanaDepositForGenesis committedGen { magic := .pfsolDP3, recipients := [legAddr] })
      .invalidOptionDRecipient &&
    isErr (validateSolanaDepositForGenesis legacyGen { magic := .pfsolDP3, recipients := [optDAddr] })
      .unexpectedOptionDRootJournal
  ok := ok && (← check "#571 PFSOLRC2 32-byte Option D roundtrip & legacy recipient rejection on Option D route" pfsolrc2Ok)

  -- 4. #571 / Pillar 8 M1 Aggregated (asset, recipient) bridge hold conservation
  let h0 := BridgeHoldLedgerState.init (fun _ => "pf_issuer")
  let holdsOk : Bool :=
    match applyDepositToHold h0 1 optDAddr 300 with
    | .ok h1 =>
      match applyDepositToHold h1 1 optDAddr 200 with
      | .ok h2 =>
        let aggregatedOne := h2.holds.length == 1 && getHoldAmount h2.holds ⟨1, optDAddr⟩ == 500
        let overclaimRejected := isErr (applyClaimHoldToTrustline h2 1 optDAddr 501) .missingOrInsufficientHold
        match applyClaimHoldToTrustline h2 1 optDAddr 350 with
        | .ok h3 =>
          match applyReturnOrBurnHold h3 1 optDAddr 150 with
          | .ok h4 =>
            let pruned := h4.holds.isEmpty
            let conserved :=
              sumHolds h4.holds + sumTrustlines h4.trustlines + h4.totalReturnedOrBurned == h4.totalBackedDeposits &&
              sumTrustlines h4.trustlines == 350 &&
              h4.totalReturnedOrBurned == 150 &&
              h4.totalBackedDeposits == 500
            aggregatedOne && overclaimRejected && pruned && conserved
          | .error _ => false
        | .error _ => false
      | .error _ => false
    | .error _ => false
  ok := ok && (← check "#571 aggregated (asset, recipient) bridge hold conservation, pruning & overclaim rejection" holdsOk)

  pure ok

def main (args : List String) : IO UInt32 := do
  if let ["--trace", path] := args then
    BridgeFinality.Conformance.checkFile path
    return 0
  unless args.isEmpty do throw (IO.userError "usage: bridge_finality_check [--trace FILE]")
  let a ← runPartATests
  let b ← runPartBTests
  let c ← runPartCTests
  let d ← runPartDTests
  if a && b && c && d then
    IO.println "\nALL BRIDGE-FINALITY EXECUTABLE CHECKS PASSED."
    pure 0
  else
    IO.println "\nSOME CHECKS FAILED."
    pure 1
