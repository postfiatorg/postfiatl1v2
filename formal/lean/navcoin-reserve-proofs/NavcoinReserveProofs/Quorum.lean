/-!
# Quorum counting

Hand-written model of `bft_fault_tolerance` and `bft_quorum_threshold`
(`crates/ordering_fast/src/lib.rs`) and of the vote-count check in
`verify_consensus_v2_qc` (`crates/ordering_fast/src/consensus_v2.rs`). The
receipt and checkpoint proofs reach these through
`verify_pftl_finality_segment_v1` (`crates/pfusdc_proofs/src/lib.rs`).

A set of signers is a list of booleans, one per committee seat, in the manner of
the bit masks in `model_consensus_v2_quorum_intersection`. Signatures, validator
identities and the canonical vote order are not modelled.
-/

namespace NavcoinReserveProofs

/-- `(validator_count - 1) / 3` for a nonempty committee. -/
def faultToleranceNat (validatorCount : Nat) : Nat := (validatorCount - 1) / 3

/-- `(2 * validator_count) / 3 + 1` for a nonempty committee. -/
def quorumThresholdNat (validatorCount : Nat) : Nat := 2 * validatorCount / 3 + 1

/-- `bft_fault_tolerance`: refuses an empty committee. -/
def faultTolerance (validatorCount : Nat) : Option Nat :=
  if validatorCount = 0 then none else some (faultToleranceNat validatorCount)

/-- `bft_quorum_threshold`: refuses an empty committee. -/
def quorumThreshold (validatorCount : Nat) : Option Nat :=
  if validatorCount = 0 then none else some (quorumThresholdNat validatorCount)

/-- The count half of `verify_consensus_v2_qc`: a certificate with fewer votes
than the threshold is refused. Each vote is a distinct committee member in the
Rust, so `voteCount` never exceeds `validatorCount` there. -/
def qcVoteCountAccepted (validatorCount voteCount : Nat) : Bool :=
  match quorumThreshold validatorCount with
  | none => false
  | some quorum => decide (quorum ≤ voteCount)

/-- Number of seats that signed. -/
def countTrue : List Bool → Nat
  | [] => 0
  | signed :: rest => (if signed then 1 else 0) + countTrue rest

/-- Seats that signed both certificates. -/
def both : List Bool → List Bool → List Bool
  | a :: as, b :: bs => (a && b) :: both as bs
  | _, _ => []

/-- Seats in `signers` that are not marked in `faulty`. -/
def excluding : List Bool → List Bool → List Bool
  | s :: ss, f :: fs => (s && !f) :: excluding ss fs
  | ss, [] => ss
  | [], _ => []

theorem quorumThreshold_zero_refused : quorumThreshold 0 = none := rfl

theorem faultTolerance_zero_refused : faultTolerance 0 = none := rfl

/-- A nonempty committee always has a threshold. -/
theorem quorumThreshold_of_pos (n : Nat) (h : 0 < n) :
    quorumThreshold n = some (quorumThresholdNat n) := by
  unfold quorumThreshold
  have hn : n ≠ 0 := by omega
  simp [hn]

/-- The threshold can be met: it never exceeds the committee size. -/
theorem quorumThresholdNat_le_size (n : Nat) (h : 0 < n) : quorumThresholdNat n ≤ n := by
  unfold quorumThresholdNat
  omega

/-- The threshold is strictly more than two thirds of the committee. -/
theorem quorumThresholdNat_gt_two_thirds (n : Nat) : 2 * n < 3 * quorumThresholdNat n := by
  unfold quorumThresholdNat
  omega

/-- The threshold is the least such count: one vote fewer is at most two thirds. -/
theorem quorumThresholdNat_minimal (n : Nat) : 3 * (quorumThresholdNat n - 1) ≤ 2 * n := by
  unfold quorumThresholdNat
  omega

/-- The committee tolerates fewer than one third faulty members. -/
theorem faultToleranceNat_lt_third (n : Nat) (h : 0 < n) : 3 * faultToleranceNat n < n := by
  unfold faultToleranceNat
  omega

/-- The threshold exceeds the fault tolerance, so faulty members alone never
form a quorum. -/
theorem quorumThresholdNat_gt_faultTolerance (n : Nat) :
    faultToleranceNat n < quorumThresholdNat n := by
  unfold faultToleranceNat quorumThresholdNat
  omega

/-- The arithmetic fact behind quorum intersection, the same inequality the Rust
test `computes_supermajority_quorum_thresholds` asserts for 1 to 64. -/
theorem two_quorums_exceed_size_plus_faults (n : Nat) (h : 0 < n) :
    n + faultToleranceNat n < 2 * quorumThresholdNat n := by
  unfold faultToleranceNat quorumThresholdNat
  omega

/-- The honest members alone can form a quorum, so faulty members cannot block
finality by staying silent. -/
theorem honest_members_reach_quorum (n : Nat) (h : 0 < n) :
    quorumThresholdNat n ≤ n - faultToleranceNat n := by
  unfold faultToleranceNat quorumThresholdNat
  omega

/-- Fewer votes than the threshold are refused, for every committee size. -/
theorem qcVoteCountAccepted_below_quorum_refused (n votes : Nat)
    (h : votes < quorumThresholdNat n) : qcVoteCountAccepted n votes = false := by
  unfold qcVoteCountAccepted quorumThreshold
  by_cases hn : n = 0
  · simp [hn]
  · have hv : ¬ (quorumThresholdNat n ≤ votes) := by omega
    simp [hn, hv]

/-- The count check passes exactly when the committee is nonempty and the vote
count reaches the threshold. -/
theorem qcVoteCountAccepted_iff (n votes : Nat) :
    qcVoteCountAccepted n votes = true ↔ 0 < n ∧ quorumThresholdNat n ≤ votes := by
  unfold qcVoteCountAccepted quorumThreshold
  by_cases hn : n = 0
  · simp [hn]
  · simp [hn]
    omega

/-- An empty committee accepts no certificate. -/
theorem qcVoteCountAccepted_empty_committee_refused (votes : Nat) :
    qcVoteCountAccepted 0 votes = false := rfl

theorem countTrue_le_length (signers : List Bool) : countTrue signers ≤ signers.length := by
  induction signers with
  | nil => simp [countTrue]
  | cons s rest ih =>
    cases s <;> simp [countTrue] <;> omega

/-- Inclusion and exclusion on seats: two signer sets over the same seats share
at least `|a| + |b| - seats` members. -/
theorem countTrue_add_le_length_add_both (a b : List Bool) (h : a.length = b.length) :
    countTrue a + countTrue b ≤ a.length + countTrue (both a b) := by
  induction a generalizing b with
  | nil =>
    cases b with
    | nil => simp [countTrue, both]
    | cons _ _ => simp at h
  | cons x xs ih =>
    cases b with
    | nil => simp at h
    | cons y ys =>
      have hlen : xs.length = ys.length := by simpa using h
      have := ih ys hlen
      cases x <;> cases y <;> simp [countTrue, both] <;> omega

/-- Removing faulty seats removes at most as many signers as there are faulty seats. -/
theorem countTrue_le_excluding_add (signers faulty : List Bool) :
    countTrue signers ≤ countTrue (excluding signers faulty) + countTrue faulty := by
  induction signers generalizing faulty with
  | nil =>
    cases faulty <;> simp [countTrue, excluding]
  | cons s ss ih =>
    cases faulty with
    | nil => simp [countTrue, excluding]
    | cons f fs =>
      have := ih fs
      cases s <;> cases f <;> simp [countTrue, excluding] <;> omega

/-- Two quorums of the same committee share more members than the committee's
fault tolerance. -/
theorem two_quorums_overlap_exceeds_faults (n : Nat) (a b : List Bool)
    (hn : 0 < n) (ha : a.length = n) (hb : b.length = n)
    (hqa : quorumThresholdNat n ≤ countTrue a) (hqb : quorumThresholdNat n ≤ countTrue b) :
    faultToleranceNat n < countTrue (both a b) := by
  have hincl := countTrue_add_le_length_add_both a b (by omega)
  have hq := two_quorums_exceed_size_plus_faults n hn
  omega

/-- Two quorums of the same committee share at least one member outside any set
of at most `faultToleranceNat n` faulty seats. So two conflicting blocks cannot
both gather a quorum unless more than the tolerated number of members sign both. -/
theorem two_quorums_share_a_non_faulty_member (n : Nat) (a b faulty : List Bool)
    (hn : 0 < n) (ha : a.length = n) (hb : b.length = n)
    (hqa : quorumThresholdNat n ≤ countTrue a) (hqb : quorumThresholdNat n ≤ countTrue b)
    (hf : countTrue faulty ≤ faultToleranceNat n) :
    0 < countTrue (excluding (both a b) faulty) := by
  have hov := two_quorums_overlap_exceeds_faults n a b hn ha hb hqa hqb
  have hex := countTrue_le_excluding_add (both a b) faulty
  omega

end NavcoinReserveProofs
