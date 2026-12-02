import NavcoinReserveProofs

open NavcoinReserveProofs

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

private def step (epoch committee next nextEpoch payload : Nat) : StepShape :=
  { committeeEpoch := epoch, committeeLen := committee, nextCommitteeLen := next,
    nextCommitteeEpoch := nextEpoch, governancePayloadBytes := payload }

private def witness (committee : Nat) (steps : List StepShape) : WitnessShape :=
  { chainIdBytes := 20, genesisHashBytes := 96, protocolVersion := 1,
    priorCheckpointBytes := 96, committeeEpoch := 1, committeeLen := committee, steps := steps }

def main : IO Unit := do
  IO.println "=== NAVCoin reserve and receipt proofs: executable model checks ==="

  -- Overlay arithmetic: the vector of the Rust test
  -- `subscription_composite_root_has_stable_vector_and_bounds`.
  assertTrue "overlay 75 on net assets 1,000,000 gives 1,000,075"
    (overlayTotal 1000000 75 == some 1000075)
  assertTrue "zero overlay refused" (overlayTotal 1000000 0 == none)
  assertTrue "u64::MAX + 1 refused" (overlayTotal u64Max 1 == none)
  assertTrue "u64::MAX - 1 plus 1 accepted at the limit"
    (overlayTotal (u64Max - 1) 1 == some u64Max)
  assertTrue "validator subtraction: packet 1,000,075 minus overlay 75 is 1,000,000"
    (packetProofNetAssets 1000075 75 == some 1000000)
  assertTrue "overlay above the packet figure refused" (packetProofNetAssets 74 75 == none)

  -- Quorum thresholds.
  assertTrue "empty committee has no threshold" (quorumThreshold 0 == none)
  assertTrue "n=1 quorum 1" (quorumThreshold 1 == some 1)
  assertTrue "n=3 quorum 3, tolerates 0" (quorumThreshold 3 == some 3 && faultTolerance 3 == some 0)
  assertTrue "n=4 quorum 3, tolerates 1" (quorumThreshold 4 == some 3 && faultTolerance 4 == some 1)
  assertTrue "n=6 quorum 5, tolerates 1" (quorumThreshold 6 == some 5 && faultTolerance 6 == some 1)
  assertTrue "n=7 quorum 5, tolerates 2" (quorumThreshold 7 == some 5 && faultTolerance 7 == some 2)
  assertTrue "n=64 quorum 43, tolerates 21"
    (quorumThreshold 64 == some 43 && faultTolerance 64 == some 21)
  assertTrue "n=6: 4 votes refused, 5 accepted"
    (qcVoteCountAccepted 6 4 == false && qcVoteCountAccepted 6 5 == true)
  assertTrue "n=64: 42 votes refused, 43 accepted"
    (qcVoteCountAccepted 64 42 == false && qcVoteCountAccepted 64 43 == true)
  assertTrue "n=4: quorums {0,1,2} and {1,2,3} share 2 seats, more than the 1 tolerated"
    (countTrue (both [true, true, true, false] [false, true, true, true]) == 2)
  assertTrue "n=4: with seat 1 faulty the two quorums still share seat 2"
    (countTrue (excluding (both [true, true, true, false] [false, true, true, true])
      [false, true, false, false]) == 1)

  -- Witness bounds.
  let plain := step 1 6 0 0 0
  assertTrue "committee of 6, no ancestry: accepted" (witnessBoundsOk (witness 6 []))
  assertTrue "committee of 64, 64 ancestry steps: accepted"
    (witnessBoundsOk (witness 64 (List.replicate 64 plain)))
  assertTrue "65 ancestry steps: refused"
    (witnessBoundsOk (witness 6 (List.replicate 65 plain)) == false)
  assertTrue "committee of 65: refused" (witnessBoundsOk (witness 65 []) == false)
  assertTrue "empty committee: refused" (witnessBoundsOk (witness 0 []) == false)
  assertTrue "step with committee of 65: refused" (stepBoundsOk (step 1 65 0 0 0) == false)
  assertTrue "step with epoch 0: refused" (stepBoundsOk (step 0 6 0 0 0) == false)
  assertTrue "rotation step with payload and next epoch: accepted"
    (stepBoundsOk (step 1 6 7 2 512))
  assertTrue "next committee without a payload: refused"
    (stepBoundsOk (step 1 6 7 2 0) == false)
  assertTrue "next committee without a next epoch: refused"
    (stepBoundsOk (step 1 6 7 0 512) == false)
  assertTrue "next epoch without a next committee: refused"
    (stepBoundsOk (step 1 6 0 2 512) == false)
  assertTrue "payload of 1,048,577 bytes: refused"
    (stepBoundsOk (step 1 6 7 2 1048577) == false)

  -- Spread guardrail.
  assertTrue "issue 10050, redeem 10000 (50 bps): accepted" (spreadOk 10050 10000)
  assertTrue "issue 10020, redeem 9980 (20 bps each way): accepted" (spreadOk 10020 9980)
  assertTrue "issue 10500, redeem 9500 (the limit): accepted" (spreadOk 10500 9500)
  assertTrue "issue 10501: refused" (spreadOk 10501 10000 == false)
  assertTrue "redeem 9499: refused" (spreadOk 10000 9499 == false)
  assertTrue "issue below NAV: refused" (spreadOk 9999 10000 == false)
  assertTrue "redeem above NAV: refused" (spreadOk 10000 10001 == false)

  IO.println "=== ALL NAVCOIN RESERVE AND RECEIPT PROOF MODEL CHECKS PASSED ==="
