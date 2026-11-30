import FastPayV3

open FastPayV3

private def assertTrue (name : String) (cond : Bool) : IO Unit := do
  if cond then
    IO.println s!"[PASS] {name}"
  else
    IO.eprintln s!"[FAIL] {name}"
    IO.Process.exit 1

private def isError {α : Type} (r : Except OwnedTransferError α) (e : OwnedTransferError) : Bool :=
  match r with
  | .error e' => e' == e
  | .ok _ => false

private def makeCertForSubset (subset : List ValidatorId) : FastPayCertificateV3 :=
  { order       := orderA
    ownerPubkey := aliceId
    ownerSig    := aliceId * 100 + 1
    votes       := subset.map fun v => { validatorId := v, sig := v * 1000 + 1 } }

def main : IO Unit := do
  IO.println "=== FastPay v3 recovery model: executable checks (hand-written model, not the Rust code) ==="
  IO.println s!"Committee: n={fixtureCtx6.committee.length}, quorum={fixtureCtx6.quorum} (expectedQuorum 6 = {expectedQuorum 6})"

  -- Test 1: Bug 2, two quorum subsets of one order (historical vs fixed model)
  IO.println "\n--- Test 1: 6-Validator Multi-Subset Reveal Griefing ({1..5} vs {2..6}) ---"
  assertTrue "Same order & lock_id across both subsets"
    (certA_subset1.order == certA_subset2.order &&
     certA_subset1.order.lockId == certA_subset2.order.lockId)
  assertTrue "Distinct certificate digests for {1..5} vs {2..6}"
    (certificateDigest certA_subset1 != certificateDigest certA_subset2)

  -- Live model reproduces permanent deadlock
  match recordRecoveryRevealLive fixtureLedger certA_subset1 fixtureCtx6 111 with
  | .error e => assertTrue s!"LIVE reveal 1 failed unexpectedly: {repr e}" false
  | .ok (s1, _) =>
    match recordRecoveryRevealLive s1 certA_subset2 fixtureCtx6 112 with
    | .error e => assertTrue s!"LIVE reveal 2 failed unexpectedly: {repr e}" false
    | .ok (s2, _) =>
      assertTrue "LIVE model accepts BOTH subsets -> 2 reveals stored for same lock_id"
        (s2.reveals.length == 2)
      let reqA : RecoveryDecisionRequestV1 :=
        { submittedAtHeight := 120, signedOrder := signedOrderA }
      match executeRecoveryDecisionLive s2 reqA fixtureCtx6 120 with
      | .error .invalidRecovery =>
        assertTrue "LIVE model refuses the decision with .invalidRecovery (Bug 2 reproduced)" true
      | other =>
        assertTrue s!"LIVE model expected .invalidRecovery, got {repr other}" false

  -- Fixed model deduplicates by (lock_id, order_digest) and confirms cleanly
  match recordRecoveryRevealFixed fixtureLedger certA_subset1 fixtureCtx6 111 with
  | .error e => assertTrue s!"FIXED reveal 1 failed unexpectedly: {repr e}" false
  | .ok (s1, rev1) =>
    match recordRecoveryRevealFixed s1 certA_subset2 fixtureCtx6 112 with
    | .error e => assertTrue s!"FIXED reveal 2 failed unexpectedly: {repr e}" false
    | .ok (s2, rev2) =>
      assertTrue "FIXED model treats 2nd quorum subset idempotently (1 reveal stored)"
        (s2 == s1 && rev2 == rev1 && s2.reveals.length == 1)
      let reqA : RecoveryDecisionRequestV1 :=
        { submittedAtHeight := 120, signedOrder := signedOrderA }
      match executeRecoveryDecisionFixed s2 reqA fixtureCtx6 120 with
      | .ok (s3, fence) =>
        assertTrue "FIXED model confirms order with terminal Confirmed fence"
          (fence.decision == .confirmed (orderDigest orderA) (certificateDigest certA_subset1) &&
           fence.origin == .orderedRecovery)
        assertTrue "FIXED model conserves totalValue (600 == 600, burnedFees=1)"
          (totalValue s3 == totalValue fixtureLedger && s3.burnedFees == 1 && liveValue s3 == 599)
      | .error e =>
        assertTrue s!"FIXED decision failed unexpectedly: {repr e}" false

  -- Test 2: All 7 valid quorum subsets of 6 validators revealed in sequence
  IO.println "\n--- Test 2: All 7 Valid Quorum Subsets (C(6,5) + C(6,6) = 7) in Fixed Model ---"
  let allSubsets : List (List ValidatorId) :=
    [ [1, 2, 3, 4, 5], [1, 2, 3, 4, 6], [1, 2, 3, 5, 6],
      [1, 2, 4, 5, 6], [1, 3, 4, 5, 6], [2, 3, 4, 5, 6],
      [1, 2, 3, 4, 5, 6] ]
  let batch : List (FastPayCertificateV3 × Nat) :=
    allSubsets.map (fun sub => (makeCertForSubset sub, 115))
  match revealBatchFixed fixtureCtx6 fixtureLedger batch with
  | .error e => assertTrue s!"FIXED 7-subset batch failed: {repr e}" false
  | .ok sBatch =>
    assertTrue "All 7 quorum subsets collapse to exactly 1 reveal entry"
      (sBatch.reveals.length == 1)
    let reqA : RecoveryDecisionRequestV1 :=
      { submittedAtHeight := 120, signedOrder := signedOrderA }
    match executeRecoveryDecisionFixed sBatch reqA fixtureCtx6 120 with
    | .ok (_, fence) =>
      assertTrue "FIXED decision succeeds after all 7 quorum subsets revealed"
        (fence.decision == .confirmed (orderDigest orderA) (certificateDigest certA_subset1))
    | .error e =>
      assertTrue s!"FIXED decision after 7-subset batch failed: {repr e}" false

  -- Test 3: Bug 1, cross-lock cancellation over a revealed certificate (historical vs fixed model)
  IO.println "\n--- Test 3: Cross-Lock Cancellation Attack (Shadow Order B vs Revealed Cert A) ---"
  let reqA : RecoveryDecisionRequestV1 := { submittedAtHeight := 120, signedOrder := signedOrderA }
  let reqB : RecoveryDecisionRequestV1 := { submittedAtHeight := 120, signedOrder := signedOrderB }
  match recordRecoveryRevealLive fixtureLedger certA_subset1 fixtureCtx6 111 with
  | .error e => assertTrue s!"LIVE reveal A failed: {repr e}" false
  | .ok (s1, _) =>
    match executeRecoveryDecisionLive s1 reqB fixtureCtx6 120 with
    | .ok (s2, fenceB) =>
      assertTrue "LIVE model lets Alice's unvoted order B cancel over revealed certificate A (Bug 1 reproduced)"
        (fenceB.decision == .cancelled)
      match executeRecoveryDecisionLive s2 reqA fixtureCtx6 120 with
      | .error .versionFenced =>
        assertTrue "LIVE model permanently rejects Bob's revealed Cert A with .versionFenced" true
      | other =>
        assertTrue s!"LIVE model expected .versionFenced for Bob, got {repr other}" false
    | .error e =>
      assertTrue s!"LIVE exploit unexpectedly blocked: {repr e}" false

  match recordRecoveryRevealFixed fixtureLedger certA_subset1 fixtureCtx6 111 with
  | .error e => assertTrue s!"FIXED reveal A failed: {repr e}" false
  | .ok (s1, _) =>
    match executeRecoveryDecisionFixed s1 reqB fixtureCtx6 120 with
    | .error .invalidRecovery =>
      assertTrue "FIXED model REJECTS Alice's cross-lock cancellation with .invalidRecovery" true
    | other =>
      assertTrue s!"FIXED model expected .invalidRecovery for shadow Order B, got {repr other}" false
    match executeRecoveryDecisionFixed s1 reqA fixtureCtx6 120 with
    | .ok (_, fenceA) =>
      assertTrue "FIXED model confirms Bob's revealed Cert A cleanly"
        (fenceA.decision == .confirmed (orderDigest orderA) (certificateDigest certA_subset1))
    | .error e =>
      assertTrue s!"FIXED confirm A failed: {repr e}" false

  -- Test 4: Bug 3, capacity check before deduplication
  IO.println "\n--- Test 4: Reveal Capacity Check Before Dedup (maxRecoveryReveals = 1) ---"
  let ctxCap1 : VerificationContext := { fixtureCtx6 with maxRecoveryReveals := 1 }
  match recordRecoveryRevealLive fixtureLedger certA_subset1 ctxCap1 111 with
  | .error e => assertTrue s!"Cap1 setup failed: {repr e}" false
  | .ok (s1, rev1) =>
    match recordRecoveryRevealLive s1 certA_subset1 ctxCap1 112 with
    | .error .resourceLimitExceeded =>
      assertTrue "LIVE model refuses a duplicate reveal at a full table with .resourceLimitExceeded (Bug 3 reproduced)" true
    | other =>
      assertTrue s!"LIVE model expected .resourceLimitExceeded, got {repr other}" false
    match recordRecoveryRevealFixed s1 certA_subset1 ctxCap1 112 with
    | .ok (s2, rev2) =>
      assertTrue "FIXED model returns idempotent Ok at capacity" (s2 == s1 && rev2 == rev1)
    | .error e =>
      assertTrue s!"FIXED idempotent re-reveal failed: {repr e}" false

  -- Test 5: Multi-Step Conservation, Unwrap, Cancellation & Fence Replay Rejection
  IO.println "\n--- Test 5: End-to-End Trace (Wrap -> Transfer -> Unwrap -> Cancel -> Replay Block) ---"
  let initTotal := totalValue fixtureLedger
  -- Step 5a: Wrap 200 PFT from Account 1 to Object 99
  match wrapToOwned fixtureLedger 1 aliceId 200 nativeAssetId 99 fixtureCtx6 with
  | .error e => assertTrue s!"Wrap failed: {repr e}" false
  | .ok (sWrap, _) =>
    assertTrue s!"Wrap conserves totalValue ({totalValue sWrap} == {initTotal})"
      (totalValue sWrap == initTotal && liveValue sWrap == initTotal)
    -- Step 5b: Direct Consensusless Transfer Cert A (obj 42 -> Bob 99 + fee 1)
    match applyOwnedTransferCertV3 sWrap certA_subset1 fixtureCtx6 105 with
    | .error e => assertTrue s!"Transfer cert failed: {repr e}" false
    | .ok (sXfer, _) =>
      assertTrue s!"Transfer conserves totalValue ({totalValue sXfer} == {initTotal}, burnedFees={sXfer.burnedFees})"
        (totalValue sXfer == initTotal && sXfer.burnedFees == 1)
      -- Step 5c: Replay of Cert A must fail with .versionFenced
      match applyOwnedTransferCertV3 sXfer certA_subset1 fixtureCtx6 105 with
      | .error .versionFenced =>
        assertTrue "Replay of confirmed Cert A rejected with .versionFenced" true
      | other =>
        assertTrue s!"Replay expected .versionFenced, got {repr other}" false
      -- Step 5d: Certified Unwrap of Object 99 (amount 150 + fee 2 -> change 48)
      let unwrapCore : OrderCore :=
        { domainId := 1
          recovery := { committeeEpoch := 7, validFromHeight := 100, expiresAtHeight := 110, recoveryClosesAtHeight := 120 }
          payload := .unwrap [{ id := 99, version := 1 }] 2 150 nativeAssetId 2 5 }
      let unwrapOrder : FastPayOrderV3 := { core := unwrapCore, lockId := unwrapCore }
      let unwrapCert : FastPayCertificateV3 :=
        { order := unwrapOrder
          ownerPubkey := aliceId
          ownerSig := aliceId * 100 + 5
          votes := [1, 2, 3, 4, 5].map fun v => { validatorId := v, sig := v * 1000 + 5 } }
      match applyOwnedUnwrapCertV3 sXfer unwrapCert fixtureCtx6 106 with
      | .error e => assertTrue s!"Unwrap cert failed: {repr e}" false
      | .ok (sUnwrap, _) =>
        assertTrue s!"Unwrap conserves totalValue ({totalValue sUnwrap} == {initTotal}, burnedFees={sUnwrap.burnedFees})"
          (totalValue sUnwrap == initTotal && sUnwrap.burnedFees == 3)
        -- Step 5e: Cancel abandoned order on the 48-PFT change object
        let changeId := fixtureDeriveOutputId aliceId 5 0 { owner := aliceId, value := 48, asset := nativeAssetId }
        let cancelCore : OrderCore :=
          { domainId := 1
            recovery := { committeeEpoch := 7, validFromHeight := 100, expiresAtHeight := 110, recoveryClosesAtHeight := 120 }
            payload := .transfer [{ id := changeId, version := 1 }]
              [{ owner := bobId, value := 47, asset := nativeAssetId }] 1 9 }
        let cancelOrder : FastPayOrderV3 := { core := cancelCore, lockId := cancelCore }
        -- Five validators attest the cancellation (none voted for this order).
        let attestCtx : VerificationContext :=
          { fixtureCtx6 with verifyAttestationSig := fun v _ _ sig => sig == v * 7000 }
        let cancelReq : RecoveryDecisionRequestV1 :=
          { submittedAtHeight := 120
            signedOrder := { order := cancelOrder, ownerPubkey := aliceId, ownerSig := aliceId * 100 + 9 }
            cancelAttestations := [1, 2, 3, 4, 5].map fun v =>
              { validatorId := v, lockId := cancelOrder.lockId, inputs := cancelOrder.inputs, sig := v * 7000 } }
        match executeRecoveryDecisionFixed sUnwrap { cancelReq with cancelAttestations := [] } attestCtx 120 with
        | .error (.insufficientQuorum 0 5) =>
          assertTrue "Cancel without attestations refused with .insufficientQuorum 0 5" true
        | other => assertTrue s!"Unattested cancel expected .insufficientQuorum, got {repr other}" false
        match executeRecoveryDecisionFixed sUnwrap cancelReq attestCtx 120 with
        | .error e => assertTrue s!"Cancel decision failed: {repr e}" false
        | .ok (sCancel, cancelFence) =>
          assertTrue "Abandoned lock cancelled cleanly & conserves totalValue"
            (cancelFence.decision == .cancelled && totalValue sCancel == initTotal)
          let advancedOk := sCancel.ownedObjects.any (fun o => o.id == changeId && o.version == 2 && o.value == 48)
          assertTrue "Cancelled object version advanced strictly from 1 -> 2 with value 48 intact" advancedOk

  -- Test 6: the reviewer's timing attack (shadow order B closes at 102, before A can be revealed)
  IO.println "\n--- Test 6: Bug 1 timing variant, cancel before the reveal window opens ---"
  let reqBEarly : RecoveryDecisionRequestV1 := { submittedAtHeight := 102, signedOrder := signedOrderBEarly }
  match executeRecoveryDecisionLive fixtureLedger reqBEarly fixtureCtx6 102 with
  | .ok (s1, fenceB) =>
    assertTrue "LIVE model cancels shadow order B at 102 with no validator evidence"
      (fenceB.decision == .cancelled)
    assertTrue "LIVE model then fences Bob's certified A at 111"
      (isError (recordRecoveryRevealLive s1 certA_subset1 fixtureCtx6 111) .versionFenced)
  | .error e => assertTrue s!"LIVE timing attack unexpectedly refused: {repr e}" false
  assertTrue "FIXED model refuses the unattested shadow cancel with .insufficientQuorum 0 5"
    (isError (executeRecoveryDecisionFixed fixtureLedger reqBEarly fixtureCtx6 102) (.insufficientQuorum 0 5))
  match recordRecoveryRevealFixed fixtureLedger certA_subset1 fixtureCtx6 111 with
  | .ok (s1, _) =>
    match executeRecoveryDecisionFixed s1 { submittedAtHeight := 120, signedOrder := signedOrderA } fixtureCtx6 120 with
    | .ok (_, fenceA) =>
      assertTrue "FIXED model then reveals and confirms Bob's A"
        (fenceA.decision == .confirmed (orderDigest orderA) (certificateDigest certA_subset1))
    | .error e => assertTrue s!"FIXED confirm A failed: {repr e}" false
  | .error e => assertTrue s!"FIXED reveal A failed: {repr e}" false

  -- Test 7: an honest attested cancellation (the satisfiability witness)
  IO.println "\n--- Test 7: Honest attested cancellation of an unvoted order ---"
  match executeRecoveryDecisionFixed witnessLedger witnessCancelC witnessCtx 102 with
  | .ok (s', fence) =>
    assertTrue "Attested cancel of order C succeeds and advances object 43 to version 2"
      (fence.decision == .cancelled && s'.ownedObjects.any (fun o => o.id == 43 && o.version == 2))
  | .error e => assertTrue s!"Attested cancel failed: {repr e}" false

  IO.println "\n=== ALL FASTPAY V3 MODEL CHECKS PASSED (EXIT 0) ==="
