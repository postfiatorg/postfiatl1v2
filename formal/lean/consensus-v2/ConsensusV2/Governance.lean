import ConsensusV2.Quorum

namespace ConsensusV2

/-- Largest approval threshold reachable when f members withhold. -/
def governanceQuorum (n : Nat) := n - bftFaultTolerance n

theorem governance_limits (n : Nat) (hn : 0 < n) :
    governanceQuorum n = bftQuorumThreshold n ∧
    2 * governanceQuorum n > n + bftFaultTolerance n ∧
    governanceQuorum n > 2 * bftFaultTolerance n ∧
    ∀ k > governanceQuorum n, n < k + bftFaultTolerance n := by
  unfold governanceQuorum bftFaultTolerance bftQuorumThreshold
  refine ⟨by omega, by omega, by omega, ?_⟩
  intro k hk
  omega

/-- Approvals are already authenticated, unique IDs in a single epoch. -/
theorem governance_honest_overlap {V A B bad : List ValidatorId}
    (hn : 0 < V.length) (ha : A.Nodup) (hb : B.Nodup)
    (sa : ∀ i ∈ A, i ∈ V) (sb : ∀ i ∈ B, i ∈ V)
    (qa : governanceQuorum V.length ≤ A.length)
    (qb : governanceQuorum V.length ≤ B.length)
    (faults : bad.length ≤ bftFaultTolerance V.length) :
    ∃ i ∈ A, i ∈ B ∧ i ∉ bad := by
  rw [(governance_limits _ hn).1] at qa qb
  exact bft_quorum_intersection_honest hn ha hb sa sb qa qb faults

/-- U covers both rosters. Its size charges members who leave or join.
The fault bound is across the entire handoff, not two independent bounds. -/
theorem handoff_honest_overlap {old new U A B bad : List ValidatorId} {f : Nat}
    (so : ∀ i ∈ old, i ∈ U) (sn : ∀ i ∈ new, i ∈ U)
    (ha : A.Nodup) (hb : B.Nodup)
    (sa : ∀ i ∈ A, i ∈ old) (sb : ∀ i ∈ B, i ∈ new)
    (qa : governanceQuorum old.length ≤ A.length)
    (qb : governanceQuorum new.length ≤ B.length)
    (faults : bad.length ≤ f)
    (gate : U.length + f < governanceQuorum old.length + governanceQuorum new.length) :
    f < (A.filter (fun i => decide (i ∈ B))).length ∧
    ∃ i ∈ A, i ∈ B ∧ i ∉ bad := by
  have bound := intersection_length_ge ha hb (fun i h => so i (sa i h))
    (fun i h => sn i (sb i h))
  have size : f < (A.filter (fun i => decide (i ∈ B))).length := by omega
  refine ⟨size, ?_⟩
  obtain ⟨i, hi, good⟩ := exists_mem_not_mem_of_length_gt
    (nodup_filter ha (fun i => decide (i ∈ B))) (Nat.lt_of_le_of_lt faults size)
  exact ⟨i, (List.mem_filter.mp hi).1, of_decide_eq_true (List.mem_filter.mp hi).2, good⟩

/-- The current cover takes the larger fault budget and requires both
subsets to tolerate it. Intersection alone does not discharge this check. -/
theorem cover_budget (a b : Nat) :
    (max (bftFaultTolerance a) (bftFaultTolerance b) ≤
     min (bftFaultTolerance a) (bftFaultTolerance b)) ↔
    bftFaultTolerance a = bftFaultTolerance b := by
  omega

theorem handoff_examples :
    governanceQuorum 6 = 5 ∧ governanceQuorum 25 = 17 ∧
    6 + 1 < governanceQuorum 6 + governanceQuorum 5 ∧
    bftFaultTolerance 24 < bftFaultTolerance 25 ∧
    25 + 8 < governanceQuorum 25 + governanceQuorum 24 ∧
    ¬ (26 + 8 < governanceQuorum 25 + governanceQuorum 25) := by decide

end ConsensusV2
