import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants

/-!
# Two liveness findings in Consensus v2, as concrete Lean examples

The examples use fixed inputs. The timeout guard theorem holds for every signing phase.

## Finding 1: the released `highest_timeout_qc` can stall a height (fixed by the merge rule)
- **Where:** Rust `highest_timeout_qc` as released at commit `cade001b2` (now
  `highest_timeout_qc_strict`): two reported QCs of equal rank that differ in any field are
  refused, and `ConsensusV2QcRef` equality includes `certificate_id`, which hashes the signer
  subset (`consensus_v2_qc_id`).
- **How it happens:** two prepare QCs for the same `(height, view, block)` from different signer
  subsets (`{0,1,2}` and `{0,1,3}`). An honest leader builds one QC per view and sends it to all,
  so two such QCs need one faulty leader that aggregates both, hands them to different
  validators and goes silent (within the fault budget), or a manual CLI re-certification. Once
  the validators that time out hold both, every timeout quorum is refused and the height cannot
  leave that view (`bug1_every_quorum_deadlocks_highestTimeoutQc`). The released rule is also
  sensitive to vote order on lower-rank QCs (`bug1_highestTimeoutQc_order_dependent`).
- **Change in this PR:** the merge rule (`highestTimeoutQcFixed`, Rust
  `ConsensusV2TimeoutQcRule::MergeSameBlock`, applied from an activation height). Example:
  `bug1_fixed_succeeds_every_quorum`; general: `TimeoutQc.lean`.

## Finding 2: atomic view abort
The phase guard closes the same-view timeout then precommit sequence from #375.
A delayed QC can still verify, but it cannot authorize a new lock at that round.
-/

namespace ConsensusV2

/-! ## Finding 1: two same-block QCs stall the released rule -/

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

/-- Valid `Prepare` QC #2 for the same `(H=1, v=0, block=42)` signed by `{0, 1, 3}` (`certId = 102`). -/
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

/-- `bug1Qc1` and `bug1Qc2` both verify, certify the same block at the same round, and differ
    only in `certId` (example). -/
theorem bug1_both_prepare_qcs_valid :
    verifyQC bug1Committee bug1Qc1 = .ok () ∧
    verifyQC bug1Committee bug1Qc2 = .ok () ∧
    bug1Qc1.toRef? = some bug1Ref1 ∧
    bug1Qc2.toRef? = some bug1Ref2 ∧
    qcRankEq bug1Ref1 bug1Ref2 ∧
    bug1Ref1.block = bug1Ref2.block ∧
    bug1Ref1 ≠ bug1Ref2 := by
  decide

/-- **Finding 1, released rule (example).** With both QCs in the graph, all four timeout votes
    verify individually, yet every quorum of size `≥ 3` is refused by `highestTimeoutQc` (the
    released rule) with the conflict message. -/
theorem bug1_every_quorum_deadlocks_highestTimeoutQc :
    let graph : QcGraph := [bug1Qc1, bug1Qc2]
    (∀ tv ∈ [bug1Tv0, bug1Tv1, bug1Tv2, bug1Tv3], verifyTimeoutVote bug1Committee graph tv = .ok ()) ∧
    (∀ q ∈ bug1AllQuorums,
      highestTimeoutQc q = .error "consensus v2 timeout votes contain conflicting QCs at one numeric rank") := by
  decide

/-- **Finding 1, merge rule (example).** `highestTimeoutQcFixed` accepts every quorum of size
    `≥ 3` and selects `bug1Ref1` (block `42`, smaller `certId = 101`). -/
theorem bug1_fixed_succeeds_every_quorum :
    ∀ q ∈ bug1AllQuorums, highestTimeoutQcFixed q = .ok (some bug1Ref1) := by
  decide

/-- **Finding 1, order sensitivity (example).** Two orders of the same timeout votes (two QCs at
    view 0 and one higher QC at view 1) give different results under the released rule:
    `[low1, low2, high]` is refused, `[high, low1, low2]` is accepted. The merge rule accepts
    both (in general: `highestTimeoutQcFixed_perm`). -/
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

/-! ## Finding 2: atomic view abort -/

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

/-- Every signing phase rejects a round at or below the durable timeout mark. -/
theorem timeout_blocks_signing {s : SafetyState} {r round : Round}
    (phase : SigningPhase) (hto : s.highestTimeoutRound = some r) (hle : round ≤ r) :
    requireMonotoneRound s round phase =
      .error "consensus v2 signing would regress the durable cross-phase round" := by
  simp [requireMonotoneRound, hto, hle]

/-- The delayed QC verifies, but the timeout leaves the validator free to prepare B. -/
theorem bug2_timeout_blocks_precommit_and_allows_next_view :
    let s0 : SafetyState := {
      currentHeight := 1, highestPrepareRound := none, highestPrecommitRound := none,
      highestTimeoutRound := none, lockedQc := none, highQc := none
    }
    let s1 := { s0 with highestPrepareRound := some bug2R0 }
    let s2 := { s1 with highestTimeoutRound := some bug2R0 }
    initialSafetyState 1 = .ok s0 ∧
    authorizePrepareVote s0 bug2Committee [] bug2PropA0 none = .ok s1 ∧
    authorizeTimeoutVote s1 [] bug2R0 none = .ok s2 ∧
    verifyQC bug2Committee bug2PrepQcA0 = .ok () ∧
    authorizePrecommitVote s2 bug2Committee bug2PrepQcA0 =
      .error "consensus v2 signing would regress the durable cross-phase round" ∧
    authorizePrepareVote s2 bug2Committee [bug2PrepQcA0] bug2PropB1 (some bug2Tc0None) =
      .ok { s2 with highestPrepareRound := some bug2R1 } := by
  decide

/-- A previously persisted lock still excludes a conflicting proposal. -/
theorem bug2_restored_lock_blocks_conflicting_prepare :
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

end Bug2

end ConsensusV2
