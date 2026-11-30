import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants

/-!
# Active Bug Hunt: Formally Proven Counterexamples in `consensus_v2.rs`

Machine-checked Lean 4 counterexamples demonstrating TWO real liveness bugs/subtleties
found during our line-by-line audit of `crates/ordering_fast/src/consensus_v2.rs`:

## Bug 1 (CRITICAL): `highest_timeout_qc` Permanent Deadlock Under 0 Byzantine Faults
- **Location:** `crates/ordering_fast/src/consensus_v2.rs:1428-1447` (specifically line 1438:
  `Some(current) if qc_rank(reference) == qc_rank(current) && reference != current => Err(...)`),
  combined with `ConsensusV2QcRef` including `certificate_id` (`consensus_v2_types.rs:58-63`)
  and `consensus_v2_qc_id` hashing the exact signer subset (`consensus_v2.rs:1242-1261`).
- **Impact:** Two valid `Prepare` QCs for the **EXACT SAME `(height, view, block)`** formed from
  different 3-of-4 signer subsets (`{0,1,2}` vs `{0,1,3}`) have identical `qc_rank` and identical
  `block`, yet different `certificate_id`s (`ref1 != ref2`). If validators `{0,2}` hold `ref1`
  and `{1,3}` hold `ref2` when view 0 times out (0 Byzantine validators!), every validator locks
  in its immutable `TimeoutVote(H, 0)` (`consensus_v2_timeout_vote_once`), and **EVERY** 3-of-4
  and 4-of-4 quorum fails `highestTimeoutQc` -> **unrecoverable height deadlock**!
- **Bonus sub-bug:** `highestTimeoutQc` is also order-dependent on lower-rank QCs!
- **Fix verified:** `highestTimeoutQcFixed` checks `ref.block != cur.block` with deterministic
  minimum-`certId` tie-breaking and succeeds on ALL quorums.

## Bug 2 (SUBTLETY): Same-View `Timeout(H, v) -> Precommit(H, v)` Stalls View `v+1`
- **Location:** `crates/ordering_fast/src/consensus_v2.rs:861-962, 1156-1174` (and explicitly
  exercised in `consensus_v2/tests/round_monotonicity.rs:143-145`).
- **Impact:** Although BFT Safety still holds (proven in `Safety.lean`), permitting a validator
  to sign `Precommit(B, (H, v))` AFTER signing `Timeout(H, v, highQc = none)` allows a valid
  `TC(H, v)` with `tc.highQc = none` to coexist with honest validators durably locked on `(B, v)`.
  At view `v+1`, a fresh block `B' ≠ B` passes `requiredReproposal` and `verifyProposal` AND
  burns the view-`(v+1)` `BlockProposalVoteLock`, yet EVERY locked honest validator rejects
  `Prepare(B', v+1)` -> guaranteed view-`(v+1)` stall!
- **Fix verified:** `applyPrecommitVoteStrict` rejects `Precommit` after a same-view `Timeout`.
-/

namespace ConsensusV2

/-! ## Bug 1: `highest_timeout_qc` Permanent Deadlock (0 Byzantine Validators) -/

section Bug1

def bug1Committee : Committee := Committee.mkBft [0, 1, 2, 3]
def bug1Round : Round := ⟨1, 0⟩
def bug1Block : BlockId := 42

/-- Valid `Prepare` QC #1 for `(H=1, v=0, block=42)` signed by `{0, 1, 2}` (`certId = 101`). -/
def bug1Qc1 : QC := {
  round := bug1Round, phase := .prepare, block := some bug1Block
  votes := [
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 0 },
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 1 },
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 2 }
  ]
  certId := 101
}

/-- Valid `Prepare` QC #2 for the **EXACT SAME** `(H=1, v=0, block=42)` signed by `{0, 1, 3}` (`certId = 102`). -/
def bug1Qc2 : QC := {
  round := bug1Round, phase := .prepare, block := some bug1Block
  votes := [
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 0 },
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 1 },
    { round := bug1Round, phase := .prepare, block := some bug1Block, validator := 3 }
  ]
  certId := 102
}

def bug1Ref1 : QcRef := { certId := 101, round := bug1Round, phase := .prepare, block := bug1Block }
def bug1Ref2 : QcRef := { certId := 102, round := bug1Round, phase := .prepare, block := bug1Block }

def bug1Tv0 : TimeoutVote := { round := bug1Round, phase := .precommit, highQc := some bug1Ref1, validator := 0 }
def bug1Tv1 : TimeoutVote := { round := bug1Round, phase := .precommit, highQc := some bug1Ref2, validator := 1 }
def bug1Tv2 : TimeoutVote := { round := bug1Round, phase := .precommit, highQc := some bug1Ref1, validator := 2 }
def bug1Tv3 : TimeoutVote := { round := bug1Round, phase := .precommit, highQc := some bug1Ref2, validator := 3 }

/-- All 5 possible quorums (`|Q| ≥ 3`) of the 4 honest timeout votes at `(H=1, v=0)`. -/
def bug1AllQuorums : List (List TimeoutVote) := [
  [bug1Tv0, bug1Tv1, bug1Tv2],
  [bug1Tv0, bug1Tv1, bug1Tv3],
  [bug1Tv0, bug1Tv2, bug1Tv3],
  [bug1Tv1, bug1Tv2, bug1Tv3],
  [bug1Tv0, bug1Tv1, bug1Tv2, bug1Tv3]
]

/-- Both `bug1Qc1` and `bug1Qc2` are 100% valid `Prepare` QCs for the exact same block and round,
    with identical `qcRank` and distinct `certId`. -/
theorem bug1_both_prepare_qcs_valid :
    verifyQC bug1Committee bug1Qc1 = .ok () ∧
    verifyQC bug1Committee bug1Qc2 = .ok () ∧
    bug1Qc1.toRef? = some bug1Ref1 ∧
    bug1Qc2.toRef? = some bug1Ref2 ∧
    qcRankEq bug1Ref1 bug1Ref2 ∧
    bug1Ref1.block = bug1Ref2.block ∧
    bug1Ref1 ≠ bug1Ref2 := by
  decide

/-- **Bug 1 Deadlock Theorem (`consensus_v2.rs:1438`):**
    With 0 Byzantine validators, all 4 honest timeout votes individually verify against the QC graph,
    yet **EVERY** quorum of size `≥ 3` fails `highestTimeoutQc` with
    `"consensus v2 timeout votes contain conflicting QCs at one numeric rank"`! -/
theorem bug1_every_quorum_deadlocks_highestTimeoutQc :
    let graph : QcGraph := [bug1Qc1, bug1Qc2]
    (∀ tv ∈ [bug1Tv0, bug1Tv1, bug1Tv2, bug1Tv3], verifyTimeoutVote bug1Committee graph tv = .ok ()) ∧
    (∀ q ∈ bug1AllQuorums,
      highestTimeoutQc q = .error "consensus v2 timeout votes contain conflicting QCs at one numeric rank") := by
  decide

/-- **Bug 1 Fix Verification Theorem:**
    Under `highestTimeoutQcFixed` (checking `ref.block ≠ cur.block` + deterministic min `certId`),
    **EVERY** quorum of size `≥ 3` succeeds and selects `bug1Ref1` (block `42`, min `certId = 101`). -/
theorem bug1_fixed_succeeds_every_quorum :
    ∀ q ∈ bug1AllQuorums, highestTimeoutQcFixed q = .ok (some bug1Ref1) := by
  decide

/-- **Bug 1 Sub-Bug (Order Sensitivity of `highest_timeout_qc` on Lower-Rank QCs):**
    Two different orderings of the exact same multiset of timeout votes (two distinct QCs at
    view 0 + one higher QC at view 1) produce **different** outcomes in `highestTimeoutQc`:
    `[low1, low2, high]` fails, whereas `[high, low1, low2]` succeeds! -/
theorem bug1_highestTimeoutQc_order_dependent :
    let highRef : QcRef := { certId := 200, round := ⟨1, 1⟩, phase := .prepare, block := 99 }
    let tvHigh : TimeoutVote := { round := ⟨1, 1⟩, phase := .precommit, highQc := some highRef, validator := 3 }
    let tvLow1 : TimeoutVote := { round := ⟨1, 1⟩, phase := .precommit, highQc := some bug1Ref1, validator := 0 }
    let tvLow2 : TimeoutVote := { round := ⟨1, 1⟩, phase := .precommit, highQc := some bug1Ref2, validator := 1 }
    highestTimeoutQc [tvLow1, tvLow2, tvHigh] =
      .error "consensus v2 timeout votes contain conflicting QCs at one numeric rank" ∧
    highestTimeoutQc [tvHigh, tvLow1, tvLow2] = .ok (some highRef) ∧
    highestTimeoutQcFixed [tvLow1, tvLow2, tvHigh] = .ok (some highRef) ∧
    highestTimeoutQcFixed [tvHigh, tvLow1, tvLow2] = .ok (some highRef) := by
  decide

end Bug1

/-! ## Bug 2: Same-View `Timeout(H, v) -> Precommit(H, v)` Stalls View `v+1` -/

section Bug2

def bug2Committee : Committee := Committee.mkBft [0, 1, 2, 3]
def bug2R0 : Round := ⟨1, 0⟩
def bug2R1 : Round := ⟨1, 1⟩
def bug2BlockA : BlockId := 10
def bug2BlockB : BlockId := 20

-- leaderForView? [0,1,2,3] 1 0 = 1; leaderForView? [0,1,2,3] 1 1 = 2
def bug2PropA0 : Proposal := {
  round := bug2R0, block := bug2BlockA, validQc := none, tcId := none, proposer := 1
}

def bug2PrepQcA0 : QC := {
  round := bug2R0, phase := .prepare, block := some bug2BlockA
  votes := [
    { round := bug2R0, phase := .prepare, block := some bug2BlockA, validator := 0 },
    { round := bug2R0, phase := .prepare, block := some bug2BlockA, validator := 1 },
    { round := bug2R0, phase := .prepare, block := some bug2BlockA, validator := 2 }
  ]
  certId := 301
}

/-- Valid `TC(H=1, v=0)` carrying `highQc = none` (formed before delayed `PrepareQC(A, 0)` arrived). -/
def bug2Tc0None : TimeoutCertificate := {
  round := bug2R0, phase := .precommit, highQc := none
  votes := [
    { round := bug2R0, phase := .precommit, highQc := none, validator := 0 },
    { round := bug2R0, phase := .precommit, highQc := none, validator := 1 },
    { round := bug2R0, phase := .precommit, highQc := none, validator := 2 }
  ]
  certId := 302
}

/-- Fresh view-1 proposal for block `B ≠ A` with `validQc = none` referencing `bug2Tc0None`. -/
def bug2PropB1 : Proposal := {
  round := bug2R1, block := bug2BlockB, validQc := none, tcId := some 302, proposer := 2
}

/-- **Bug 2 Part A (`consensus_v2.rs:918-962, 1156-1174`):**
    A validator can legally execute `Prepare(A, 0) -> Timeout(0, none) -> Precommit(A, 0)`
    at the exact same round `(1, 0)`, acquiring a durable lock on `(A, 0)` AFTER emitting
    a timeout vote with `highQc = none`. -/
theorem bug2_timeout_then_precommit_same_view_allowed :
    ∃ s0 s1 s2 s3 : SafetyState,
      initialSafetyState 1 = .ok s0 ∧
      authorizePrepareVote s0 bug2Committee [] bug2PropA0 none = .ok s1 ∧
      authorizeTimeoutVote s1 [] bug2R0 none = .ok s2 ∧
      authorizePrecommitVote s2 bug2Committee bug2PrepQcA0 = .ok s3 ∧
      s3.highestTimeoutRound = some bug2R0 ∧
      s3.lockedQc = bug2PrepQcA0.toRef? := by
  have h : ∃ s0 s1 s2 s3,
      initialSafetyState 1 = .ok s0 ∧
      authorizePrepareVote s0 bug2Committee [] bug2PropA0 none = .ok s1 ∧
      authorizeTimeoutVote s1 [] bug2R0 none = .ok s2 ∧
      authorizePrecommitVote s2 bug2Committee bug2PrepQcA0 = .ok s3 ∧
      s3.highestTimeoutRound = some bug2R0 ∧
      s3.lockedQc = bug2PrepQcA0.toRef? := by
    let s0 : SafetyState := {
      currentHeight := 1, highestPrepareRound := none, highestPrecommitRound := none,
      highestTimeoutRound := none, lockedQc := none, highQc := none
    }
    let s1 : SafetyState := { s0 with highestPrepareRound := some bug2R0 }
    let s2 : SafetyState := { s1 with highestTimeoutRound := some bug2R0 }
    let refA0 : QcRef := { certId := 301, round := bug2R0, phase := .prepare, block := bug2BlockA }
    let s3 : SafetyState := {
      s2 with highestPrecommitRound := some bug2R0, lockedQc := some refA0, highQc := some refA0
    }
    exact ⟨s0, s1, s2, s3, by decide, by decide, by decide, by decide, rfl, rfl⟩
  exact h

/-- **Bug 2 Part B (View-`v+1` Stall & Vote-Lock Burn Counterexample):**
    After honest validators execute `Prepare(A, 0) -> Timeout(0, none) -> Precommit(A, 0)`
    (reaching locked state `s3`), at view 1:
    1. `bug2Tc0None` is a completely valid `TimeoutCertificate` with `highQc = none`.
    2. `requiredReproposal bug2BlockB (some bug2Tc0None) = none` (passes re-proposal guard!).
    3. `verifyProposal bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None) = .ok ()` (passes!).
    4. Even `proposeFixed` succeeds for the view-1 proposer and **reserves its view-1 vote lock**
       on `bug2BlockB`!
    5. YET `authorizePrepareVote s3 bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None)`
       **FAILS** with `"consensus v2 prepare vote conflicts with durable lock"` on EVERY locked
       honest validator -> view 1 stalls! -/
theorem bug2_timeout_then_precommit_stalls_next_view :
    let refA0 : QcRef := { certId := 301, round := bug2R0, phase := .prepare, block := bug2BlockA }
    let s3 : SafetyState := {
      currentHeight := 1
      highestPrepareRound := some bug2R0
      highestPrecommitRound := some bug2R0
      highestTimeoutRound := some bug2R0
      lockedQc := some refA0
      highQc := some refA0
    }
    verifyTimeoutCertificate bug2Committee [bug2PrepQcA0] bug2Tc0None = .ok () ∧
    requiredReproposal bug2BlockB (some bug2Tc0None) = none ∧
    verifyProposal bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None) = .ok () ∧
    (proposeFixed bug2Committee [bug2PrepQcA0] [] s3 bug2PropB1 777 (some bug2Tc0None)).2 = .ok bug2PropB1 ∧
    ((proposeFixed bug2Committee [bug2PrepQcA0] [] s3 bug2PropB1 777 (some bug2Tc0None)).1).lookup 1 1 2 = some 777 ∧
    authorizePrepareVote s3 bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None) =
      .error "consensus v2 prepare vote conflicts with durable lock" := by
  decide

/-- **Bug 2 Fix Verification Theorem:**
    Under `applyPrecommitVoteStrict` (freezing a view once `Timeout` is signed at that view),
    any validator that already signed `Timeout` at `round` is prevented from subsequently
    acquiring a lock via `Precommit` at `round`. -/
theorem bug2_strict_timeout_blocks_post_timeout_precommit
    {s : SafetyState} {qc : QC} {r : Round}
    (hto : s.highestTimeoutRound = some r)
    (hle : qc.round ≤ r) :
    applyPrecommitVoteStrict s qc =
      .error "consensus v2 precommit rejected after timeout at same or higher round" := by
  unfold applyPrecommitVoteStrict
  rw [hto]
  simp [hle]

end Bug2

end ConsensusV2
