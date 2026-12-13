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

def main (args : List String) : IO Unit := do
  if let ["--trace", path] := args then return ← Conformance.checkFile path
  unless args.isEmpty do throw (IO.userError "usage: consensus_v2_check [--trace FILE]")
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
  expectErr "TC reporting the lock cannot justify a different block"
    (authorizePrepareVote s2 c4 [prepQc10] { propRepropose with block := 999 } (some tc10))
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

  IO.println "\n[6] Atomic view abort and forward phase progression"
  let b2s0 ← expectOk "initialSafetyState(1)" (initialSafetyState 1)
  let b2s1 ← expectOk "Prepare(A, 0)" (authorizePrepareVote b2s0 bug2Committee [] bug2PropA0 none)
  let b2s2 ← expectOk "Timeout(0, none)" (authorizeTimeoutVote b2s1 [] bug2R0 none)
  expectErr "Precommit after timeout" (authorizePrecommitVote b2s2 bug2Committee bug2PrepQcA0)
  let _ ← expectOk "Prepare(B, 1) after timeout"
    (authorizePrepareVote b2s2 bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None))
  let pc ← expectOk "Precommit with QC" (authorizePrecommitVote b2s0 bug2Committee bug2PrepQcA0)
  expectErr "Prepare after precommit" (authorizePrepareVote pc bug2Committee [] bug2PropA0 none)
  expectErr "Timeout cannot conceal a prior precommit" (authorizeTimeoutVote pc [] bug2R0 none)
  let _ ← expectOk "TC excluding a lone lock authorizes the next prepare"
    (authorizePrepareVote pc bug2Committee [] bug2PropB1 (some bug2Tc0None))
  let timed ← expectOk "Timeout without prepare" (authorizeTimeoutVote b2s0 [] bug2R0 none)
  expectErr "Prepare after timeout" (authorizePrepareVote timed bug2Committee [] bug2PropA0 none)

  -- 7. Compact consensus vote codec, pre-verification refusals (#579), activation gate & compact commit
  IO.println "\n[7] Compact consensus vote sets: codec roundtrip, #579 refusals, activation gate & commit"
  let root48 : List UInt8 := (List.range 48).map UInt8.ofNat
  let badRoot48 : List UInt8 := (UInt8.ofNat 1) :: root48.drop 1
  let sigMlDsa65 : List UInt8 := List.replicate SignatureScheme.mlDsa65.signatureLen (0x42 : UInt8)
  let sigMlDsa87 : List UInt8 := List.replicate SignatureScheme.mlDsa87.signatureLen (0x43 : UInt8)
  let sigSlh : List UInt8 := List.replicate SignatureScheme.slhDsaSha2_256s.signatureLen (0x44 : UInt8)
  let cc4 : CompactCommittee := {
    base := c4
    committeeRoot := root48
    voteScheme := .mlDsa65
    compactVoteActivationHeight := some 5
  }
  let r5 : Round := ⟨5, 0⟩
  -- leaderForView? [0, 1, 2, 3] 5 0 = 1
  let prop5 : Proposal := {
    round := r5, block := 777, validQc := none, tcId := none, proposer := 1
  }
  let prepSigned5 : List SignedVote := [
    { vote := { round := r5, phase := .prepare, block := some 777, validator := 0 },
      scheme := .mlDsa65, signature := sigMlDsa65 },
    { vote := { round := r5, phase := .prepare, block := some 777, validator := 1 },
      scheme := .mlDsa65, signature := sigMlDsa65 },
    { vote := { round := r5, phase := .prepare, block := some 777, validator := 3 },
      scheme := .mlDsa65, signature := sigMlDsa65 }
  ]
  let prepSet5 ← expectOk "packQcVotes(prepare, 3-of-4 ML-DSA-65)" (packQcVotes cc4 .prepare prepSigned5)
  let prepBytes5 ← match prepSet5.encode with
    | .ok bs => do IO.println s!"  [PASS] CompactVoteSet.encode ({bs.length} bytes)"; pure bs
    | .error e => throw (IO.userError s!"[FAIL] CompactVoteSet.encode: {repr e}")
  assertTrue "encoded length equals worked spec vector size (54 + 3*(5+3309) = 9996 bytes)"
    (prepBytes5.length == 9996)
  let prepDecoded5 ← match CompactVoteSet.decode prepBytes5 with
    | .ok s => do IO.println "  [PASS] CompactVoteSet.decode"; pure s
    | .error e => throw (IO.userError s!"[FAIL] CompactVoteSet.decode: {repr e}")
  assertTrue "decode(encode(set)) == set" (prepDecoded5 == prepSet5)
  let prepUnpacked5 ← expectOk "unpackQcVotes recovers original signed votes"
    (unpackQcVotes cc4 r5 .prepare (some 777) prepDecoded5)
  assertTrue "unpack(pack(votes)) == votes" (prepUnpacked5 == prepSigned5)
  -- Pre-verification refusals (#579)
  expectErr "wrong committee root refused before verification"
    (cc4.checkCompact { prepSet5 with committeeRoot := badRoot48 } .prepare)
  expectErr "wrong slot kind refused before verification"
    (cc4.checkCompact prepSet5 .precommit)
  expectErr "duplicate signer position refused before verification"
    (cc4.checkCompact { prepSet5 with votes := [
      { signerPosition := 0, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 0, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 3, scheme := .mlDsa65, signature := sigMlDsa65 }
    ] } .prepare)
  expectErr "out-of-bounds signer position refused before verification"
    (cc4.checkCompact { prepSet5 with votes := [
      { signerPosition := 0, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 1, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 4, scheme := .mlDsa65, signature := sigMlDsa65 }
    ] } .prepare)
  expectErr "mismatched scheme (ML-DSA-87 on ML-DSA-65 committee) refused"
    (cc4.checkCompact { prepSet5 with votes := [
      { signerPosition := 0, scheme := .mlDsa87, signature := sigMlDsa87 },
      { signerPosition := 1, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 3, scheme := .mlDsa65, signature := sigMlDsa65 }
    ] } .prepare)
  expectErr "reserved SLH-DSA scheme tag refused on ML-DSA-65 committee"
    (cc4.checkCompact { prepSet5 with votes := [
      { signerPosition := 0, scheme := .slhDsaSha2_256s, signature := sigSlh },
      { signerPosition := 1, scheme := .mlDsa65, signature := sigMlDsa65 },
      { signerPosition := 3, scheme := .mlDsa65, signature := sigMlDsa65 }
    ] } .prepare)
  expectErr "below-quorum compact set refused"
    (cc4.checkCompact { prepSet5 with votes := prepSet5.votes.take 2 } .prepare)
  -- Height-gating & full compact commit
  let preGateQc : HeightGatedQC := {
    round := ⟨4, 0⟩, phase := .prepare, block := some 777,
    votes := .compact prepSet5, certId := 5001
  }
  expectErr "compact QC rejected below activation height (h=4 < 5)"
    (verifyHeightGatedQC cc4 preGateQc)
  let postGateLegacyQc : HeightGatedQC := {
    round := r5, phase := .prepare, block := some 777,
    votes := .legacy (prepSigned5.map (·.vote)), certId := 5002
  }
  expectErr "legacy QC rejected at activation height (h=5 >= 5)"
    (verifyHeightGatedQC cc4 postGateLegacyQc)
  let pcSigned5 : List SignedVote := prepSigned5.map fun sv =>
    { sv with vote := { sv.vote with phase := .precommit } }
  let pcSet5 ← expectOk "packQcVotes(precommit, 3-of-4 ML-DSA-65)" (packQcVotes cc4 .precommit pcSigned5)
  let propSigSet5 : CompactVoteSet := {
    kind := .proposalSignature, committeeRoot := root48, committeeSize := 4,
    votes := [{ signerPosition := 1, scheme := .mlDsa65, signature := sigMlDsa65 }]
  }
  let compactCommit5 : CompactCommit := {
    proposal := prop5
    proposalSigSet := propSigSet5
    priorQcs := []
    tc := none
    prepareQc := { round := r5, phase := .prepare, block := some 777,
                   votes := .compact prepSet5, certId := 5003 }
    precommitQc := { round := r5, phase := .precommit, block := some 777,
                     votes := .compact pcSet5, certId := 5004 }
  }
  let compactCommitted ← expectOk "verifyCompactCommit(height 5, block 777)"
    (verifyCompactCommit cc4 [] compactCommit5)
  assertTrue "compact committed block equals 777" (compactCommitted == 777)

  IO.println "\n=== ALL CHECKS PASSED ==="
