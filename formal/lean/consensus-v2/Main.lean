import ConsensusV2

open ConsensusV2

private def expectOk {α : Type} (label : String) (res : Except String α) : IO α :=
  match res with
  | .ok a => do
    IO.println s!"  [PASS] {label}"
    pure a
  | .error e =>
    throw (IO.userError s!"[FAIL] {label}: unexpected error: {e}")

private def expectErr {α : Type} (label : String) (res : Except String α) : IO Unit :=
  match res with
  | .error e =>
    IO.println s!"  [PASS] {label} (rejected: {e})"
  | .ok _ =>
    throw (IO.userError s!"[FAIL] {label}: expected error, got ok")

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Consensus v2 Formal Verification Executable Harness ==="

  -- 1. Universal BFT Quorum Arithmetic Check (n = 1..100, far beyond Rust's n <= 20 bound)
  IO.println "\n[1] Quorum intersection & liveness arithmetic for n = 1..100"
  let mut arithOk := true
  for n in [1:101] do
    let f := bftFaultTolerance n
    let q := bftQuorumThreshold n
    if !(2 * q > n + f && q + f == n && q > f) then
      arithOk := false
  assertTrue "2*q > n + f, q + f = n, q > f hold for all n in 1..100" arithOk

  -- 2. Normal View-0 Commit Flow (Prepare -> Precommit -> Commit)
  IO.println "\n[2] Normal view-0 commit flow (n=4, f=1, q=3)"
  let c4 := Committee.mkBft [0, 1, 2, 3]
  let r10 : Round := ⟨10, 0⟩
  -- leaderForView? [0,1,2,3] 10 0 = 2
  let prop10 : Proposal := {
    round := r10, block := 500, validQc := none, tcId := none, proposer := 2
  }
  let s0 ← expectOk "initialSafetyState(10)" (initialSafetyState 10)
  let s1 ← expectOk "authorizePrepareVote(view 0, block 500)"
    (authorizePrepareVote s0 c4 [] prop10 none)
  let prepQc10 : QC := {
    round := r10, phase := .prepare, block := some 500, certId := 1001
    votes := [
      { round := r10, phase := .prepare, block := some 500, validator := 0 },
      { round := r10, phase := .prepare, block := some 500, validator := 1 },
      { round := r10, phase := .prepare, block := some 500, validator := 2 }
    ]
  }
  let s2 ← expectOk "authorizePrecommitVote(view 0, block 500)"
    (authorizePrecommitVote s1 c4 prepQc10)
  let pcQc10 : QC := {
    round := r10, phase := .precommit, block := some 500, certId := 1002
    votes := [
      { round := r10, phase := .precommit, block := some 500, validator := 0 },
      { round := r10, phase := .precommit, block := some 500, validator := 1 },
      { round := r10, phase := .precommit, block := some 500, validator := 2 }
    ]
  }
  let commit10 : Commit := {
    proposal := prop10, priorQcs := [], tc := none, prepareQc := prepQc10, precommitQc := pcQc10
  }
  let committed ← expectOk "verifyCommit(view 0, block 500)" (verifyCommit c4 [] commit10)
  assertTrue "committed block equals 500" (committed == 500)

  -- 3. Adversarial Equivocation & Lock Violation Attacks
  IO.println "\n[3] Adversarial equivocation, lock violation & round regression attacks"
  let propEquiv : Proposal := { prop10 with block := 501 }
  expectErr "same-view double prepare rejected" (authorizePrepareVote s1 c4 [] propEquiv none)
  let propConflictV1 : Proposal := {
    round := ⟨10, 1⟩, block := 999, validQc := none, tcId := some 2000, proposer := 3
  }
  expectErr "cross-view conflicting prepare without unlocking QC rejected"
    (applyPrepareVote s2 propConflictV1)
  let _ ← expectOk "timeout at view 0 succeeds" (authorizeTimeoutVote s2 [prepQc10] r10 prepQc10.toRef?)
  let tc10 : TimeoutCertificate := {
    round := r10, phase := .precommit, highQc := prepQc10.toRef?, certId := 2001
    votes := [
      { round := r10, phase := .precommit, highQc := prepQc10.toRef?, validator := 0 },
      { round := r10, phase := .precommit, highQc := prepQc10.toRef?, validator := 1 },
      { round := r10, phase := .precommit, highQc := prepQc10.toRef?, validator := 2 }
    ]
  }
  -- View-1 re-proposal of locked block 500 succeeds; conflicting block 999 rejected
  let propRepropose : Proposal := {
    round := ⟨10, 1⟩, block := 500, validQc := prepQc10.toRef?, tcId := some 2001, proposer := 3
  }
  let s3 ← expectOk "view-1 re-proposal of locked block 500 accepted"
    (authorizePrepareVote s2 c4 [prepQc10] propRepropose (some tc10))
  expectErr "round regression to view 0 after view-1 prepare rejected"
    (authorizeTimeoutVote s3 [prepQc10] r10 prepQc10.toRef?)

  -- 4. Devnet Heights 1701 & 1707 Recovery Replay (eb0981e71 & f684e216a)
  IO.println "\n[4] Devnet heights 1701 & 1707 replay: pre-fix lock burn vs post-fix recovery"
  let r1707_0 : Round := ⟨1707, 0⟩
  let r1707_1 : Round := ⟨1707, 1⟩
  let prepQc1707 : QC := {
    round := r1707_0, phase := .prepare, block := some 100, certId := 10
    votes := [
      { round := r1707_0, phase := .prepare, block := some 100, validator := 0 },
      { round := r1707_0, phase := .prepare, block := some 100, validator := 1 },
      { round := r1707_0, phase := .prepare, block := some 100, validator := 2 }
    ]
  }
  let highRef1707 : QcRef := { certId := 10, round := r1707_0, phase := .prepare, block := 100 }
  let tc1707 : TimeoutCertificate := {
    round := r1707_0, phase := .precommit, highQc := some highRef1707, certId := 20
    votes := [
      { round := r1707_0, phase := .precommit, highQc := some highRef1707, validator := 0 },
      { round := r1707_0, phase := .precommit, highQc := some highRef1707, validator := 1 },
      { round := r1707_0, phase := .precommit, highQc := some highRef1707, validator := 2 }
    ]
  }
  let propWrong : Proposal := {
    round := r1707_1, block := 200, validQc := some highRef1707, tcId := some 20, proposer := 0
  }
  let propRight : Proposal := {
    round := r1707_1, block := 100, validQc := some highRef1707, tcId := some 20, proposer := 0
  }
  let (locksPre1, resPre1) := proposeUnfixed c4 [prepQc1707] [] propWrong 9001 (some tc1707)
  expectErr "pre-fix proposeUnfixed rejects wrong block 200..." resPre1
  assertTrue "...BUT burns view-1 vote lock with hash 9001"
    (locksPre1.lookup 1707 1 0 == some 9001)
  let (_, resPre2) := proposeUnfixed c4 [prepQc1707] locksPre1 propRight 9002 (some tc1707)
  expectErr "pre-fix retry with correct block 100 blocked by burned lock" resPre2

  let s1707 ← expectOk "initialSafetyState(1707)" (initialSafetyState 1707)
  let (locksFix1, resFix1) := proposeFixed c4 [prepQc1707] [] s1707 propWrong 9001 (some tc1707)
  expectErr "post-fix proposeFixed rejects wrong block 200 via requiredReproposal..." resFix1
  assertTrue "...AND preserves clean view-1 vote lock (none)"
    (locksFix1.lookup 1707 1 0 == none)
  let (locksFix2, resFix2) := proposeFixed c4 [prepQc1707] locksFix1 s1707 propRight 9002 (some tc1707)
  let _ ← expectOk "post-fix retry with required block 100 SUCCEEDS" resFix2
  assertTrue "view-1 vote lock cleanly reserved for hash 9002"
    (locksFix2.lookup 1707 1 0 == some 9002)

  -- Spent-view check (eb0981e71)
  let prop1707_0 : Proposal := {
    round := r1707_0, block := 100, validQc := none, tcId := none, proposer := 3
  }
  let s1707Spent ← expectOk "proposer signs prepare at (1707, 0)"
    (authorizePrepareVote s1707 c4 [] prop1707_0 none)
  assertTrue "proposerViewSpent flags (1707, 0) before signing"
    (proposerViewSpent [] s1707Spent r1707_0 3 8001).isSome

  -- 5. Finding 1: two same-block QCs stall the released rule; the merge rule accepts
  IO.println "\n[5] Finding 1: two same-block QCs (one faulty leader), released rule vs merge rule"
  let mut allDeadlocked := true
  let mut allFixed := true
  for q in bug1AllQuorums do
    match highestTimeoutQc q with
    | .error _ => pure ()
    | .ok _ => allDeadlocked := false
    match highestTimeoutQcFixed q with
    | .ok (some ref) => if ref != bug1Ref1 then allFixed := false
    | _ => allFixed := false
  assertTrue "all 5 quorums (3-of-4 and 4-of-4) are refused by the released rule"
    allDeadlocked
  assertTrue "all 5 quorums are accepted with ref1 by the merge rule"
    allFixed
  let mut extendsOk := true
  for q in bug1AllQuorums ++ [[bug1Tv0], [bug1Tv0, bug1Tv2], []] do
    match highestTimeoutQc q with
    | .ok r => if highestTimeoutQcFixed q != .ok r then extendsOk := false
    | .error _ => pure ()
    if highestTimeoutQcFixed q != highestTimeoutQcFixed q.reverse then extendsOk := false
  assertTrue "merge rule equals the released rule where that accepts, and ignores vote order"
    extendsOk

  -- 6. Finding 2 (known cost, not changed): Timeout(0, none) -> Precommit(A, 0) fails view 1
  IO.println "\n[6] Finding 2 (known cost: one extra view): same-view Timeout then Precommit fails view 1"
  let b2s0 ← expectOk "initialSafetyState(1)" (initialSafetyState 1)
  let b2s1 ← expectOk "Prepare(A, 0)" (authorizePrepareVote b2s0 bug2Committee [] bug2PropA0 none)
  let b2s2 ← expectOk "Timeout(0, none)" (authorizeTimeoutVote b2s1 [] bug2R0 none)
  let b2s3 ← expectOk "Precommit(A, 0) AFTER Timeout(0, none) allowed by Rust"
    (authorizePrecommitVote b2s2 bug2Committee bug2PrepQcA0)
  let _ ← expectOk "view-1 fresh proposal B != A passes verifyProposal against TC(0, none)"
    (verifyProposal bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None))
  expectErr "locked validator refuses view-1 proposal B (view 1 fails; view 2 re-proposes A)"
    (authorizePrepareVote b2s3 bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None))
  expectErr "applyPrecommitVoteStrict (a possible later change, not in Rust) refuses Precommit(A, 0)"
    (applyPrecommitVoteStrict b2s2 bug2PrepQcA0)

  IO.println "\n=== ALL CHECKS PASSED ==="
