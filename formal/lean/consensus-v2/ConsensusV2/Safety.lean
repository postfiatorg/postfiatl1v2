import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants

/-!
# Consensus v2 BFT Safety & Cross-View Agreement

Proves the core BFT safety theorems for Post Fiat's Consensus v2 protocol under arbitrary
committee size `n`, fault bound `f`, and quorum `q` satisfying `2 * q > n + f` (and in
particular for Post Fiat's exact `q = (2*n)/3 + 1`, `f = (n-1)/3` for ALL `n ≥ 1`):

1. **`same_view_prepare_qc_unique`**: No two distinct blocks can both achieve a `Prepare` QC
   at the same `(H, v)`.
2. **`same_view_precommit_qc_unique`**: No two distinct blocks can both achieve a `Precommit` QC
   at the same `(H, v)`.
3. **`cross_view_no_conflicting_prepare_qc`**: If a block `B` achieves a `Precommit` QC at
   `(H, v)`, then at EVERY later view `v' > v`, no conflicting block `B' ≠ B` can EVER achieve
   a `Prepare` QC (proven by lexicographic strong induction on `(v', qcTime)` using honest
   quorum intersection + durable `locked_qc` + `unlocks` rule + cross-phase monotonicity).
4. **`bft_precommit_qc_agreement`**: No two distinct blocks can EVER achieve `Precommit` QCs
   at height `H` across any views `v1, v2`!
5. **`bft_commit_agreement`** (THE MAIN BFT THEOREM): No two conflicting blocks can ever pass
   `verifyCommit` at the same height `H`, for ANY views `v1, v2` and ANY committee size `n ≥ 1`!
-/

namespace ConsensusV2

/-! ## Extracting Signer Quorum Properties from `verifyQC` -/

theorem checkQcVotes_spec {c : Committee} {qc : QC} {votes : List Vote}
    (hok : checkQcVotes c qc votes = .ok ()) :
    ∀ v ∈ votes, v.round = qc.round ∧ v.phase = qc.phase ∧ v.block = qc.block ∧ v.validator ∈ c.validators := by
  induction votes with
  | nil => intro v hv; cases hv
  | cons a rest ih =>
    unfold checkQcVotes at hok
    split at hok
    · cases hok
    rename_i ht_not
    split at hok
    · cases hok
    rename_i hm_not
    intro v hv
    simp only [List.mem_cons] at hv
    rcases hv with rfl | hrest
    · refine ⟨?_, ?_, ?_, ?_⟩
      · by_cases h : v.round = qc.round
        · exact h
        · exfalso; apply ht_not; simp [bne_iff_ne.mpr h]
      · by_cases h : v.phase = qc.phase
        · exact h
        · exfalso; apply ht_not; simp [bne_iff_ne.mpr h]
      · by_cases h : v.block = qc.block
        · exact h
        · exfalso; apply ht_not; simp [bne_iff_ne.mpr h]
      · by_cases h : v.validator ∈ c.validators
        · exact h
        · exfalso; apply hm_not; simp [h]
    · exact ih hok v hrest

theorem verifyQC_spec {c : Committee} {qc : QC} (hok : verifyQC c qc = .ok ()) :
    qc.round.height > 0 ∧
    (qc.votes.map (·.validator)).Nodup ∧
    (qc.votes.map (·.validator)).length ≥ c.quorum ∧
    (∀ x ∈ qc.votes.map (·.validator), x ∈ c.validators) ∧
    (∀ v ∈ qc.votes, v.round = qc.round ∧ v.phase = qc.phase ∧ v.block = qc.block ∧ v.validator ∈ c.validators) := by
  unfold verifyQC at hok
  split at hok
  · cases hok
  rename_i hh_not
  split at hok
  · cases hok
  rename_i hlen_not
  split at hok
  · cases hok
  rename_i hasc_not
  have hh_pos : qc.round.height > 0 := by
    by_cases hz : qc.round.height = 0
    · exfalso; apply hh_not; simp [hz]
    · exact Nat.pos_of_ne_zero hz
  have hlen_ge : qc.votes.length ≥ c.quorum := Nat.le_of_not_lt hlen_not
  have hasc : isStrictlyAscending (qc.votes.map (·.validator)) = true := by
    cases h : isStrictlyAscending (qc.votes.map (·.validator))
    · exfalso; apply hasc_not; simp [h]
    · rfl
  have hnd : (qc.votes.map (·.validator)).Nodup := nodup_of_isStrictlyAscending hasc
  have hvotes := checkQcVotes_spec hok
  refine ⟨hh_pos, hnd, ?_, ?_, hvotes⟩
  · simp [hlen_ge]
  · intro x hx
    rw [List.mem_map] at hx
    rcases hx with ⟨v, hv_in, rfl⟩
    exact (hvotes v hv_in).2.2.2

/-! ## Multi-Validator System Execution Model -/

/-- A BFT system execution at height `H` for committee `c` with Byzantine set `Byz` (`|Byz| ≤ f`)
    and `2 * c.quorum > |c.validators| + f`.

    Models:
    - Each honest validator `v ∉ Byz` executes a `ValidValidatorTrace c H (traces v)` with
      monotonically increasing logical step timestamps `stepTime v idx`.
    - `AuthenticQC qc` means `qc` passed `verifyQC c qc`, has a logical formation timestamp
      `qcTime qc`, and every vote in `qc` from an honest validator `v ∉ Byz` was genuinely
      emitted by `v` in `traces v` strictly before `qcTime qc` (ML-DSA-65 unforgeability +
      Lamport happens-before causality).
    - Every QC verified by an honest validator (in `precommit qc` or resolved via `validQc` in
      `prepare`) is itself an `AuthenticQC` formed strictly before that validator's step. -/
structure SystemExecution where
  c : Committee
  H : Height
  f : Nat
  Byz : List ValidatorId
  hH : H > 0
  hByz_len : Byz.length ≤ f
  hBft : 2 * c.quorum > c.validators.length + f
  traces : ValidatorId → List TraceEntry
  stepTime : ValidatorId → Nat → Nat
  qcTime : QC → Nat
  honest_traces : ∀ v, v ∈ c.validators → v ∉ Byz → ValidValidatorTrace c H (traces v)
  stepTime_mono : ∀ v i j, i < j → stepTime v i < stepTime v j
  /-- Predicate characterizing QCs authentically formed in this execution (unforgeable honest votes). -/
  AuthenticQC : QC → Prop
  authentic_verified : ∀ qc, AuthenticQC qc → verifyQC c qc = .ok ()
  authentic_prepare_votes : ∀ qc, AuthenticQC qc → qc.phase = .prepare →
    ∀ vt ∈ qc.votes, vt.validator ∉ Byz → ∀ b, vt.block = some b →
      ∃ idx, ∃ hidx : idx < (traces vt.validator).length,
      ∃ p tc? graph,
        ((traces vt.validator)[idx]'hidx).act = .prepare p tc? graph ∧
        p.round = vt.round ∧ p.block = b ∧
        stepTime vt.validator idx < qcTime qc
  authentic_precommit_votes : ∀ qc, AuthenticQC qc → qc.phase = .precommit →
    ∀ vt ∈ qc.votes, vt.validator ∉ Byz → ∀ b, vt.block = some b →
      ∃ idx, ∃ hidx : idx < (traces vt.validator).length,
      ∃ pqc,
        ((traces vt.validator)[idx]'hidx).act = .precommit pqc ∧
        pqc.round = vt.round ∧ pqc.block = some b ∧
        stepTime vt.validator idx < qcTime qc
  honest_precommit_consumes_authentic : ∀ v, v ∈ c.validators → v ∉ Byz →
    ∀ idx (hidx : idx < (traces v).length) pqc,
      ((traces v)[idx]'hidx).act = .precommit pqc →
      AuthenticQC pqc ∧ qcTime pqc < stepTime v idx
  honest_prepare_validQc_authentic : ∀ v, v ∈ c.validators → v ∉ Byz →
    ∀ idx (hidx : idx < (traces v).length) p tc? graph,
      ((traces v)[idx]'hidx).act = .prepare p tc? graph →
      ∀ vqc cert, p.validQc = some vqc → graph.resolveVerified vqc = .ok cert →
      AuthenticQC cert ∧ qcTime cert < stepTime v idx

/-! ## Same-View Uniqueness Theorems -/

/-- **Same-View Prepare QC Uniqueness:**
    Under `2 * q > n + f` and `|Byz| ≤ f`, no two distinct blocks can both form a `Prepare` QC
    at the same round `r = (H, v)`. -/
theorem same_view_prepare_qc_unique (exec : SystemExecution)
    {qc1 qc2 : QC} {r : Round} {b1 b2 : BlockId}
    (h1 : exec.AuthenticQC qc1) (h2 : exec.AuthenticQC qc2)
    (hr1 : qc1.round = r) (hr2 : qc2.round = r)
    (hp1 : qc1.phase = .prepare) (hp2 : qc2.phase = .prepare)
    (hb1 : qc1.block = some b1) (hb2 : qc2.block = some b2) :
    b1 = b2 := by
  have hv1 := verifyQC_spec (exec.authentic_verified qc1 h1)
  have hv2 := verifyQC_spec (exec.authentic_verified qc2 h2)
  rcases quorum_intersection_honest rfl hv1.2.1 hv2.2.1 hv1.2.2.2.1 hv2.2.2.2.1
      hv1.2.2.1 hv2.2.2.1 exec.hByz_len exec.hBft with ⟨v, hv_in1, hv_in2, hv_hon⟩
  rw [List.mem_map] at hv_in1 hv_in2
  rcases hv_in1 with ⟨vt1, hvt1_in, hvt1_id⟩
  rcases hv_in2 with ⟨vt2, hvt2_in, hvt2_id⟩
  have hvt1_spec := hv1.2.2.2.2 vt1 hvt1_in
  have hvt2_spec := hv2.2.2.2.2 vt2 hvt2_in
  have hv_mem : v ∈ exec.c.validators := hvt1_id ▸ hvt1_spec.2.2.2
  have hvt1_hon : vt1.validator ∉ exec.Byz := hvt1_id.symm ▸ hv_hon
  have hvt2_hon : vt2.validator ∉ exec.Byz := hvt2_id.symm ▸ hv_hon
  rcases exec.authentic_prepare_votes qc1 h1 hp1 vt1 hvt1_in hvt1_hon b1 (hvt1_spec.2.2.1.trans hb1) with
    ⟨i1, hi1, p1, tc1, g1, hact1, hpr1, hpb1, _⟩
  rcases exec.authentic_prepare_votes qc2 h2 hp2 vt2 hvt2_in hvt2_hon b2 (hvt2_spec.2.2.1.trans hb2) with
    ⟨i2, hi2, p2, tc2, g2, hact2, hpr2, hpb2, _⟩
  simp only [hvt1_id] at hi1 hact1
  simp only [hvt2_id] at hi2 hact2
  have htr := exec.honest_traces v hv_mem hv_hon
  have hround_eq : p1.round = p2.round := by
    rw [hpr1, hpr2, hvt1_spec.1, hvt2_spec.1, hr1, hr2]
  have huniq := honest_prepare_unique htr hi1 hi2 hact1 hact2 hround_eq
  rw [← hpb1, ← hpb2]
  exact huniq.2

/-- **Same-View Precommit QC Uniqueness:**
    Under `2 * q > n + f` and `|Byz| ≤ f`, no two distinct blocks can both form a `Precommit` QC
    at the same round `r = (H, v)`. -/
theorem same_view_precommit_qc_unique (exec : SystemExecution)
    {qc1 qc2 : QC} {r : Round} {b1 b2 : BlockId}
    (h1 : exec.AuthenticQC qc1) (h2 : exec.AuthenticQC qc2)
    (hr1 : qc1.round = r) (hr2 : qc2.round = r)
    (hp1 : qc1.phase = .precommit) (hp2 : qc2.phase = .precommit)
    (hb1 : qc1.block = some b1) (hb2 : qc2.block = some b2) :
    b1 = b2 := by
  have hv1 := verifyQC_spec (exec.authentic_verified qc1 h1)
  have hv2 := verifyQC_spec (exec.authentic_verified qc2 h2)
  rcases quorum_intersection_honest rfl hv1.2.1 hv2.2.1 hv1.2.2.2.1 hv2.2.2.2.1
      hv1.2.2.1 hv2.2.2.1 exec.hByz_len exec.hBft with ⟨v, hv_in1, hv_in2, hv_hon⟩
  rw [List.mem_map] at hv_in1 hv_in2
  rcases hv_in1 with ⟨vt1, hvt1_in, hvt1_id⟩
  rcases hv_in2 with ⟨vt2, hvt2_in, hvt2_id⟩
  have hvt1_spec := hv1.2.2.2.2 vt1 hvt1_in
  have hvt2_spec := hv2.2.2.2.2 vt2 hvt2_in
  have hv_mem : v ∈ exec.c.validators := hvt1_id ▸ hvt1_spec.2.2.2
  have hvt1_hon : vt1.validator ∉ exec.Byz := hvt1_id.symm ▸ hv_hon
  have hvt2_hon : vt2.validator ∉ exec.Byz := hvt2_id.symm ▸ hv_hon
  rcases exec.authentic_precommit_votes qc1 h1 hp1 vt1 hvt1_in hvt1_hon b1 (hvt1_spec.2.2.1.trans hb1) with
    ⟨i1, hi1, pqc1, hact1, hpr1, hpb1, _⟩
  rcases exec.authentic_precommit_votes qc2 h2 hp2 vt2 hvt2_in hvt2_hon b2 (hvt2_spec.2.2.1.trans hb2) with
    ⟨i2, hi2, pqc2, hact2, hpr2, hpb2, _⟩
  simp only [hvt1_id] at hi1 hact1
  simp only [hvt2_id] at hi2 hact2
  have htr := exec.honest_traces v hv_mem hv_hon
  have hround_eq : pqc1.round = pqc2.round := by
    rw [hpr1, hpr2, hvt1_spec.1, hvt2_spec.1, hr1, hr2]
  have huniq := honest_precommit_unique htr hi1 hi2 hact1 hact2 hround_eq
  have hbeq : some b1 = some b2 := by
    rw [← hpb1, ← hpb2, huniq.2]
  injection hbeq

/-! ## Cross-View Safety / Agreement (Strong Lexicographic Induction on `(view, qcTime)`) -/

private theorem round_eq_mk_of_height {r : Round} {h : Height} (hh : r.height = h) :
    r = ⟨h, r.view⟩ := by
  cases r
  dsimp at hh
  rw [hh]

/-- Helper: extract `round`, `phase`, `block` from `qc.toRef? = some ref`. -/
private theorem toRef_fields {qc : QC} {ref : QcRef} (h : qc.toRef? = some ref) :
    qc.round = ref.round ∧ qc.phase = ref.phase ∧ qc.block = some ref.block := by
  unfold QC.toRef? at h
  cases hb : qc.block with
  | none => rw [hb] at h; cases h
  | some b =>
    rw [hb] at h
    simp only [Option.map_some, Option.some.injEq] at h
    rw [← h]
    exact ⟨rfl, rfl, rfl⟩

/-- **Cross-View Safety Theorem (No Conflicting Prepare QC After a Precommit QC):**
    If a block `B` achieves an authentic `Precommit` QC at `(H, v)`, then at EVERY later
    view `v' > v`, NO conflicting block `B' ≠ B` can EVER achieve an authentic `Prepare` QC!

    Proven by strong induction on `v'` (outer) and `qcTime qc'` (inner), cleanly handling
    both standard cross-view locks and the subtle same-view `Precommit(v')`-before-`Prepare(v')`
    execution order permitted by `require_consensus_v2_monotone_round`. -/
theorem cross_view_no_conflicting_prepare_qc (exec : SystemExecution)
    {pcQc : QC} {v : View} {B : BlockId}
    (hpc : exec.AuthenticQC pcQc)
    (hpc_r : pcQc.round = ⟨exec.H, v⟩)
    (hpc_p : pcQc.phase = .precommit)
    (hpc_b : pcQc.block = some B) :
    ∀ v' : View, v < v' →
      ∀ qc' : QC, ∀ B' : BlockId,
        exec.AuthenticQC qc' →
        qc'.round = ⟨exec.H, v'⟩ →
        qc'.phase = .prepare →
        qc'.block = some B' →
        B' = B := by
  -- Strong induction on `v'`
  intro v'
  refine Nat.strongRecOn (motive := fun v' => v < v' →
      ∀ qc' : QC, ∀ B' : BlockId,
        exec.AuthenticQC qc' →
        qc'.round = ⟨exec.H, v'⟩ →
        qc'.phase = .prepare →
        qc'.block = some B' →
        B' = B) v' ?_
  intro v' ih_view hv_lt qc'
  -- Inner strong induction on `t = exec.qcTime qc'`
  have htime : ∀ t : Nat, ∀ qc' : QC, exec.qcTime qc' = t →
      ∀ B' : BlockId,
        exec.AuthenticQC qc' →
        qc'.round = ⟨exec.H, v'⟩ →
        qc'.phase = .prepare →
        qc'.block = some B' →
        B' = B := by
    intro t
    refine Nat.strongRecOn (motive := fun t => ∀ qc' : QC, exec.qcTime qc' = t →
        ∀ B' : BlockId,
          exec.AuthenticQC qc' →
          qc'.round = ⟨exec.H, v'⟩ →
          qc'.phase = .prepare →
          qc'.block = some B' →
          B' = B) t ?_
    intro t ih_time qc' hqt B' hqc' hqc'_r hqc'_p hqc'_b
    -- 1. Quorum intersection between `pcQc` (Precommit at v) and `qc'` (Prepare at v')
    have hv_pc := verifyQC_spec (exec.authentic_verified pcQc hpc)
    have hv_pr := verifyQC_spec (exec.authentic_verified qc' hqc')
    rcases quorum_intersection_honest rfl hv_pc.2.1 hv_pr.2.1 hv_pc.2.2.2.1 hv_pr.2.2.2.1
        hv_pc.2.2.1 hv_pr.2.2.1 exec.hByz_len exec.hBft with ⟨h, hh_pc, hh_pr, hh_hon⟩
    rw [List.mem_map] at hh_pc hh_pr
    rcases hh_pc with ⟨vt_pc, hvt_pc_in, hvt_pc_id⟩
    rcases hh_pr with ⟨vt_pr, hvt_pr_in, hvt_pr_id⟩
    have hvt_pc_sp := hv_pc.2.2.2.2 vt_pc hvt_pc_in
    have hvt_pr_sp := hv_pr.2.2.2.2 vt_pr hvt_pr_in
    have hh_mem : h ∈ exec.c.validators := hvt_pc_id ▸ hvt_pc_sp.2.2.2
    have htr := exec.honest_traces h hh_mem hh_hon
    -- 2. Honest validator `h` signed `Precommit(B, (H, v))` at step `i` and `Prepare(B', (H, v'))` at step `j`
    rcases exec.authentic_precommit_votes pcQc hpc hpc_p vt_pc hvt_pc_in (hvt_pc_id.symm ▸ hh_hon)
        B (hvt_pc_sp.2.2.1.trans hpc_b) with ⟨i, hi, pqc_v, hact_i, hpqc_r, hpqc_b, _⟩
    rcases exec.authentic_prepare_votes qc' hqc' hqc'_p vt_pr hvt_pr_in (hvt_pr_id.symm ▸ hh_hon)
        B' (hvt_pr_sp.2.2.1.trans hqc'_b) with ⟨j, hj, p', tc', g', hact_j, hp'_r, hp'_b, htime_j⟩
    simp only [hvt_pc_id] at hi hact_i
    simp only [hvt_pr_id] at hj hact_j htime_j
    have hr_i : pqc_v.round = ⟨exec.H, v⟩ := hpqc_r.trans (hvt_pc_sp.1.trans hpc_r)
    have hr_j : p'.round = ⟨exec.H, v'⟩ := hp'_r.trans (hvt_pr_sp.1.trans hqc'_r)
    have hr_lt : pqc_v.round < p'.round := by
      rw [hr_i, hr_j]
      exact Round.same_height_lt_iff.mpr hv_lt
    -- 3. By cross-phase monotonicity, `i < j`
    have hij : i < j := honest_precommit_before_later_prepare htr hi hj hact_i hact_j hr_lt
    -- 4. Extract `h`'s lock at step `i` (post-state) and propagate to step `j` (pre-state)
    have hstep_i := htr.2.1 ((exec.traces h)[i]'hi) (List.getElem_mem hi)
    rw [hact_i] at hstep_i
    dsimp only [HonestStep] at hstep_i
    unfold authorizePrecommitVote at hstep_i
    cases hvqi : verifyQC exec.c pqc_v with
    | error _ => rw [hvqi] at hstep_i; cases hstep_i
    | ok _ =>
      rw [hvqi] at hstep_i
      rcases applyPrecommitVote_spec (htr.2.2.1 i hi).1 hstep_i with
        ⟨bi, ref_i, hbi_eq, _, href_i, _, _, _, hpost_lqi, _⟩
      have hbi_B : bi = B := by
        have : some bi = some B := hbi_eq.symm.trans hpqc_b
        injection this
      have href_i_fields := toRef_fields href_i
      have hmono_ij := trace_post_monotone_lt htr hij hj
      rcases hmono_ij.locked_mono ref_i hpost_lqi with ⟨lq, hpre_lqj, hlq_ge, hlq_eq_b⟩
      -- 5. Unpack step `j` (`Prepare(p')`)
      have hstep_j := htr.2.1 ((exec.traces h)[j]'hj) (List.getElem_mem hj)
      rw [hact_j] at hstep_j
      dsimp only [HonestStep] at hstep_j
      unfold authorizePrepareVote at hstep_j
      cases hvp_j : verifyProposal exec.c g' p' tc' with
      | error _ => rw [hvp_j] at hstep_j; cases hstep_j
      | ok _ =>
        rw [hvp_j] at hstep_j
        have hinv_j := (htr.2.2.1 j hj).1
        have hvqc_sp := verifyProposal_validQc_spec hvp_j
        have hsp_j := applyPrepareVote_spec hinv_j (fun vqc h => by
          rcases hvqc_sp vqc h with ⟨a, b, c, d, _⟩; exact ⟨a, b, c, d⟩) hstep_j
        -- Establish `v ≤ lq.round.view ≤ v'` and `lq.round.height = exec.H`
        rcases hinv_j.locked_valid lq hpre_lqj with ⟨_, hlq_h, hpc_eq_j⟩
        have hsj_h : ((exec.traces h)[j]'hj).pre.currentHeight = exec.H := by
          have h0 := trace_monotone_le htr (Nat.zero_le j) hj
          have hinit := (htr.2.2.1 0 (Nat.lt_of_le_of_lt (Nat.zero_le j) hj)).2 rfl
          unfold initialSafetyState at hinit
          have hne : (exec.H == 0) = false := beq_false_of_ne (Nat.ne_of_gt exec.hH)
          simp only [hne, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at hinit
          rw [h0.height_eq, ← hinit]
        have hlq_H : lq.round.height = exec.H := hlq_h.trans hsj_h
        have hlq_le_p' : lq.round ≤ p'.round := hsp_j.2.2.2.2.2.1 lq.round hpc_eq_j
        have hlq_v_ge : v ≤ lq.round.view := by
          have h1 : Round.mk exec.H v ≤ Round.mk exec.H lq.round.view := by
            have hrr := round_eq_mk_of_height hlq_H
            rw [← hrr, ← hr_i, href_i_fields.1]; exact hlq_ge
          exact Round.same_height_le_iff.mp h1
        have hlq_v_le : lq.round.view ≤ v' := by
          have h1 : Round.mk exec.H lq.round.view ≤ Round.mk exec.H v' := by
            have hrr := round_eq_mk_of_height hlq_H
            rw [← hrr, ← hr_j]; exact hlq_le_p'
          exact Round.same_height_le_iff.mp h1
        -- 6. First prove `lq.block = B` by case split on `lq.round.view`
        have hlq_block_B : lq.block = B := by
          by_cases hveq : lq.round.view = v
          · have hreq : lq.round = ref_i.round := by
              rw [← href_i_fields.1, hr_i]
              cases hlqr : lq.round
              simp only [hlqr] at hlq_H hveq
              rw [hlq_H, hveq]
            have hbi_ref : ref_i.block = bi := by
              have : some ref_i.block = some bi := href_i_fields.2.2.symm.trans hbi_eq
              injection this
            exact (hlq_eq_b hreq).trans (hbi_ref.trans hbi_B)
          · -- `v < lq.round.view ≤ v'`: trace `lq` to its earlier `Precommit(pqc_k)` step `k < j`
            rcases honest_locked_qc_origin htr j hj lq hpre_lqj with ⟨k, hk_lt_j, pqc_k, hact_k, href_k⟩
            have hk_len : k < (exec.traces h).length := Nat.lt_trans hk_lt_j hj
            have hauth_k := exec.honest_precommit_consumes_authentic h hh_mem hh_hon k hk_len pqc_k hact_k
            have hk_fields := toRef_fields href_k
            have hstep_k := htr.2.1 ((exec.traces h)[k]'hk_len) (List.getElem_mem hk_len)
            rw [hact_k] at hstep_k
            dsimp only [HonestStep] at hstep_k
            unfold authorizePrecommitVote at hstep_k
            cases hvqk : verifyQC exec.c pqc_k with
            | error _ => rw [hvqk] at hstep_k; cases hstep_k
            | ok _ =>
              rw [hvqk] at hstep_k
              rcases applyPrecommitVote_spec (htr.2.2.1 k hk_len).1 hstep_k with
                ⟨_, _, _, hpqc_k_phase, _, _⟩
              have hpqc_k_r : pqc_k.round = ⟨exec.H, lq.round.view⟩ := by
                rw [hk_fields.1]
                cases hlqr : lq.round
                simp only [hlqr] at hlq_H
                rw [hlq_H]
              by_cases hlt_v' : lq.round.view < v'
              · -- Case 2: `v < lq.round.view < v'`: apply outer IH!
                have hv_lt_lq : v < lq.round.view := Nat.lt_of_le_of_ne hlq_v_ge (Ne.symm hveq)
                exact ih_view lq.round.view hlt_v' hv_lt_lq pqc_k lq.block
                  hauth_k.1 hpqc_k_r hpqc_k_phase hk_fields.2.2
              · -- Case 3: `lq.round.view = v'`: apply inner IH using strictly earlier `qcTime pqc_k < t`!
                have hlq_eq_v' : lq.round.view = v' :=
                  Nat.le_antisymm hlq_v_le (Nat.le_of_not_lt hlt_v')
                have hpqc_k_r' : pqc_k.round = ⟨exec.H, v'⟩ := hlq_eq_v' ▸ hpqc_k_r
                have ht_lt : exec.qcTime pqc_k < t := by
                  have h1 : exec.qcTime pqc_k < exec.stepTime h k := hauth_k.2
                  have h2 : exec.stepTime h k < exec.stepTime h j := exec.stepTime_mono h k j hk_lt_j
                  omega
                exact ih_time (exec.qcTime pqc_k) ht_lt pqc_k rfl lq.block
                  hauth_k.1 hpqc_k_r' hpqc_k_phase hk_fields.2.2
        -- 7. Now apply `h`'s durable lock/unlock rule at step `j`
        rcases hsp_j.2.2.2.2.2.2.2 lq hpre_lqj with hmatch | ⟨vqc, hvqc_eq, hlq_lt_vqc, _, hvqc_b⟩
        · -- Locked block directly matched: `B' = p'.block = lq.block = B`
          rw [← hp'_b, hmatch, hlq_block_B]
        · -- Unlocked by a strictly higher `Prepare` QC `vqc` with `v ≤ lq.round.view < vqc.round.view < v'`
          rcases hvqc_sp vqc hvqc_eq with ⟨hvqc_p, hvqc_h, hvqc_v_lt, hvqc_blk, cert, hres, href_cert⟩
          have hauth_cert := exec.honest_prepare_validQc_authentic h hh_mem hh_hon j hj p' tc' g'
            hact_j vqc cert hvqc_eq hres
          have hcert_fields := toRef_fields href_cert
          have hvqc_H : vqc.round.height = exec.H := by
            rw [hvqc_h, hr_j]
          have hvqc_v_gt_lq : lq.round.view < vqc.round.view := by
            have h1 : Round.mk exec.H lq.round.view < Round.mk exec.H vqc.round.view := by
              have hrr1 := round_eq_mk_of_height hlq_H
              have hrr2 := round_eq_mk_of_height hvqc_H
              rw [← hrr1, ← hrr2]; exact hlq_lt_vqc
            exact Round.same_height_lt_iff.mp h1
          have hvqc_v_lt_v' : vqc.round.view < v' := by
            rw [hr_j] at hvqc_v_lt; exact hvqc_v_lt
          have hcert_r : cert.round = ⟨exec.H, vqc.round.view⟩ := by
            rw [hcert_fields.1]
            cases hvqr : vqc.round
            simp only [hvqr] at hvqc_H
            rw [hvqc_H]
          have hcert_p : cert.phase = .prepare := hcert_fields.2.1.trans hvqc_p
          have hv_lt_vqc : v < vqc.round.view := Nat.lt_of_le_of_lt hlq_v_ge hvqc_v_gt_lq
          have hcert_B : vqc.block = B :=
            ih_view vqc.round.view hvqc_v_lt_v' hv_lt_vqc cert vqc.block
              hauth_cert.1 hcert_r hcert_p hcert_fields.2.2
          rw [← hp'_b, ← hvqc_blk, hcert_B]
  exact htime (exec.qcTime qc') qc' rfl

/-! ## Main BFT Agreement Theorems -/

/-- Helper: any authentic non-nil `Precommit` QC at `(H, v)` for block `B` implies the existence
    of an authentic `Prepare` QC at `(H, v)` for block `B` (via any honest signer in the quorum). -/
theorem precommit_qc_implies_prepare_qc (exec : SystemExecution)
    {pcQc : QC} {v : View} {B : BlockId}
    (hpc : exec.AuthenticQC pcQc)
    (hpc_r : pcQc.round = ⟨exec.H, v⟩)
    (hpc_p : pcQc.phase = .precommit)
    (hpc_b : pcQc.block = some B) :
    ∃ prQc : QC,
      exec.AuthenticQC prQc ∧
      prQc.round = ⟨exec.H, v⟩ ∧
      prQc.phase = .prepare ∧
      prQc.block = some B := by
  have hv := verifyQC_spec (exec.authentic_verified pcQc hpc)
  have hqn : exec.c.quorum ≤ exec.c.validators.length :=
    Nat.le_trans hv.2.2.1 (nodup_subset_length_le hv.2.1 hv.2.2.2.1)
  have hqf : exec.c.quorum > exec.f := by
    have := exec.hBft; omega
  rcases quorum_has_honest hv.2.1 hv.2.2.1 exec.hByz_len hqf with ⟨h, hh_in, hh_hon⟩
  rw [List.mem_map] at hh_in
  rcases hh_in with ⟨vt, hvt_in, hvt_id⟩
  have hvt_sp := hv.2.2.2.2 vt hvt_in
  have hh_mem : h ∈ exec.c.validators := hvt_id ▸ hvt_sp.2.2.2
  rcases exec.authentic_precommit_votes pcQc hpc hpc_p vt hvt_in (hvt_id.symm ▸ hh_hon)
      B (hvt_sp.2.2.1.trans hpc_b) with ⟨idx, hidx, pqc, hact, hpqc_r, hpqc_b, _⟩
  simp only [hvt_id] at hidx hact
  have hauth := (exec.honest_precommit_consumes_authentic h hh_mem hh_hon idx hidx pqc hact).1
  have htr := exec.honest_traces h hh_mem hh_hon
  have hstep := htr.2.1 ((exec.traces h)[idx]'hidx) (List.getElem_mem hidx)
  rw [hact] at hstep
  dsimp only [HonestStep] at hstep
  unfold authorizePrecommitVote at hstep
  cases hvq : verifyQC exec.c pqc with
  | error _ => rw [hvq] at hstep; cases hstep
  | ok _ =>
    rw [hvq] at hstep
    rcases applyPrecommitVote_spec (htr.2.2.1 idx hidx).1 hstep with ⟨_, _, _, hpqc_phase, _⟩
    exact ⟨pqc, hauth, hpqc_r.trans (hvt_sp.1.trans hpc_r), hpqc_phase, hpqc_b⟩

/-- **BFT Precommit QC Agreement (Across ALL Views):**
    No two distinct blocks `B1 ≠ B2` can EVER both achieve authentic `Precommit` QCs at the
    same height `H`, regardless of views `v1, v2`! -/
theorem bft_precommit_qc_agreement (exec : SystemExecution)
    {qc1 qc2 : QC} {v1 v2 : View} {B1 B2 : BlockId}
    (h1 : exec.AuthenticQC qc1) (h2 : exec.AuthenticQC qc2)
    (hr1 : qc1.round = ⟨exec.H, v1⟩) (hr2 : qc2.round = ⟨exec.H, v2⟩)
    (hp1 : qc1.phase = .precommit) (hp2 : qc2.phase = .precommit)
    (hb1 : qc1.block = some B1) (hb2 : qc2.block = some B2) :
    B1 = B2 := by
  by_cases hlt : v1 < v2
  · rcases precommit_qc_implies_prepare_qc exec h2 hr2 hp2 hb2 with ⟨pr2, hpr2, hpr2_r, hpr2_p, hpr2_b⟩
    exact (cross_view_no_conflicting_prepare_qc exec h1 hr1 hp1 hb1 v2 hlt pr2 B2
      hpr2 hpr2_r hpr2_p hpr2_b).symm
  · by_cases hgt : v2 < v1
    · rcases precommit_qc_implies_prepare_qc exec h1 hr1 hp1 hb1 with ⟨pr1, hpr1, hpr1_r, hpr1_p, hpr1_b⟩
      exact cross_view_no_conflicting_prepare_qc exec h2 hr2 hp2 hb2 v1 hgt pr1 B1
        hpr1 hpr1_r hpr1_p hpr1_b
    · have heq : v1 = v2 := Nat.le_antisymm (Nat.le_of_not_lt hgt) (Nat.le_of_not_lt hlt)
      subst heq
      exact same_view_precommit_qc_unique exec h1 h2 hr1 hr2 hp1 hp2 hb1 hb2

/-- Extracting `precommitQc` properties from `commitFromPrecommitQC`. -/
theorem commitFromPrecommitQC_spec {c : Committee} {qc : QC} {B : BlockId}
    (hok : commitFromPrecommitQC c qc = .ok B) :
    verifyQC c qc = .ok () ∧ qc.phase = .precommit ∧ qc.block = some B := by
  unfold commitFromPrecommitQC at hok
  simp only [bind, Except.bind] at hok
  cases hv : verifyQC c qc with
  | error e => rw [hv] at hok; cases hok
  | ok u =>
    rw [hv] at hok
    dsimp only at hok
    split at hok
    · cases hok
    rename_i hp_not
    have hp : qc.phase = .precommit := by
      by_cases h : qc.phase = .precommit
      · exact h
      · exfalso; apply hp_not; simp [bne_iff_ne.mpr h]
    cases hb : qc.block with
    | none => rw [hb] at hok; cases hok
    | some b =>
      rw [hb] at hok
      simp only [pure, Except.pure, Except.ok.injEq] at hok
      subst hok
      exact ⟨rfl, hp, rfl⟩

/-- **THE MAIN BFT SAFETY THEOREM (`bft_commit_agreement`):**
    If `commit1` commits `B1` at height `H` (view `v1`) and `commit2` commits `B2` at
    height `H` (view `v2`), with authentic precommit QCs under `2 * q > n + f` and `|Byz| ≤ f`,
    then **`B1 = B2`**! No chain fork is ever possible at any height `H`. -/
theorem bft_commit_agreement (exec : SystemExecution)
    {c1 c2 : Commit} {v1 v2 : View} {B1 B2 : BlockId}
    (hauth1 : exec.AuthenticQC c1.precommitQc)
    (hauth2 : exec.AuthenticQC c2.precommitQc)
    (hr1 : c1.precommitQc.round = ⟨exec.H, v1⟩)
    (hr2 : c2.precommitQc.round = ⟨exec.H, v2⟩)
    (hcom1 : commitFromPrecommitQC exec.c c1.precommitQc = .ok B1)
    (hcom2 : commitFromPrecommitQC exec.c c2.precommitQc = .ok B2) :
    B1 = B2 := by
  have hs1 := commitFromPrecommitQC_spec hcom1
  have hs2 := commitFromPrecommitQC_spec hcom2
  exact bft_precommit_qc_agreement exec hauth1 hauth2 hr1 hr2 hs1.2.1 hs2.2.1 hs1.2.2 hs2.2.2

/-- Extracting `commitFromPrecommitQC` from a passing `verifyCommit` call. -/
theorem verifyCommit_implies_commitFromPrecommitQC
    {c : Committee} {priorGraph : QcGraph} {commit : Commit} {B : BlockId}
    (hok : verifyCommit c priorGraph commit = .ok B) :
    commitFromPrecommitQC c commit.precommitQc = .ok B := by
  unfold verifyCommit at hok
  simp only [bind, Except.bind, pure, Except.pure] at hok
  split at hok
  · cases hok
  · split at hok
    · cases hok
    · split at hok
      · cases hok
      · split at hok
        · cases hok
        · split at hok
          · cases hok
          · split at hok
            · cases hok
            · exact hok

/-- **BFT Commit Agreement via `verifyCommit` (`bft_verifyCommit_agreement`):**
    Applies `bft_commit_agreement` directly to two `verifyCommit` results at height `H`.
    Safety holds independent of the timeout-certificate rule because `verifyCommit` checks
    `commitFromPrecommitQC` on each authentic precommit QC
    (`verifyCommit_implies_commitFromPrecommitQC`), and precommit-QC agreement depends only on
    per-validator locking and quorum intersection. -/
theorem bft_verifyCommit_agreement (exec : SystemExecution)
    {g1 g2 : QcGraph} {c1 c2 : Commit} {v1 v2 : View} {B1 B2 : BlockId}
    (hauth1 : exec.AuthenticQC c1.precommitQc)
    (hauth2 : exec.AuthenticQC c2.precommitQc)
    (hr1 : c1.precommitQc.round = ⟨exec.H, v1⟩)
    (hr2 : c2.precommitQc.round = ⟨exec.H, v2⟩)
    (hcom1 : verifyCommit exec.c g1 c1 = .ok B1)
    (hcom2 : verifyCommit exec.c g2 c2 = .ok B2) :
    B1 = B2 :=
  bft_commit_agreement exec hauth1 hauth2 hr1 hr2
    (verifyCommit_implies_commitFromPrecommitQC hcom1)
    (verifyCommit_implies_commitFromPrecommitQC hcom2)

/-! ## Non-Vacuity Witnesses for `SystemExecution` -/

/-- **Non-vacuity (`f = 0`):** constructs a concrete `SystemExecution` with `f = 0` and
    `Byz = []` that reaches an authentic commit passing both `verifyCommit` and
    `commitFromPrecommitQC`. -/
theorem systemExecution_nonvacuous_commit_f0 :
    ∃ exec : SystemExecution,
      exec.f = 0 ∧
      exec.Byz = [] ∧
      ∃ commit B,
        exec.AuthenticQC commit.precommitQc ∧
        verifyCommit exec.c [] commit = .ok B ∧
        commitFromPrecommitQC exec.c commit.precommitQc = .ok B := by
  let c : Committee := Committee.mkBft [0]
  let r0 : Round := ⟨1, 0⟩
  let blockB : BlockId := 42
  let prop : Proposal := {
    round := r0, block := blockB, validQc := none, tcId := none, proposer := 0
  }
  let prepQc : QC := {
    round := r0, phase := .prepare, block := some blockB
    votes := [{ round := r0, phase := .prepare, block := some blockB, validator := 0 }]
    certId := 1
  }
  let pcQc : QC := {
    round := r0, phase := .precommit, block := some blockB
    votes := [{ round := r0, phase := .precommit, block := some blockB, validator := 0 }]
    certId := 2
  }
  let commit : Commit := {
    proposal := prop, priorQcs := [], tc := none, prepareQc := prepQc, precommitQc := pcQc
  }
  let s0 : SafetyState := {
    currentHeight := 1
    highestPrepareRound := none
    highestPrecommitRound := none
    highestTimeoutRound := none
    lockedQc := none
    highQc := none
  }
  let s1 : SafetyState := { s0 with highestPrepareRound := some r0 }
  let refPrep : QcRef := { certId := 1, round := r0, phase := .prepare, block := blockB }
  let s2 : SafetyState := {
    s1 with
    highestPrecommitRound := some r0
    lockedQc := some refPrep
    highQc := some refPrep
  }
  let tr : List TraceEntry := [
    { pre := s0, act := .prepare prop none [], post := s1 },
    { pre := s1, act := .precommit prepQc, post := s2 }
  ]
  have hstep0 : HonestStep c s0 (.prepare prop none []) s1 := by unfold HonestStep; decide
  have hstep1 : HonestStep c s1 (.precommit prepQc) s2 := by unfold HonestStep; decide
  have hinv0 : SafetyInvariant s0 := initialSafetyState_invariant (h := 1) rfl
  have hinv1 : SafetyInvariant s1 := (HonestStep.preserves hinv0 hstep0).1
  have htr : ValidValidatorTrace c 1 tr := by
    refine ⟨Nat.zero_lt_one, ?_, ?_, ?_⟩
    · intro e he
      simp only [tr, List.mem_cons, List.not_mem_nil, or_false] at he
      rcases he with rfl | rfl
      · exact hstep0
      · exact hstep1
    · intro i hi
      cases i with
      | zero => exact ⟨hinv0, fun _ => rfl⟩
      | succ i =>
        cases i with
        | zero => exact ⟨hinv1, fun h => by cases h⟩
        | succ i => simp [tr] at hi; omega
    · intro i hi
      cases i with
      | zero => rfl
      | succ i => simp [tr] at hi; omega
  let exec : SystemExecution := {
    c := c
    H := 1
    f := 0
    Byz := []
    hH := Nat.zero_lt_one
    hByz_len := by decide
    hBft := by decide
    traces := fun _ => tr
    stepTime := fun _ i => 2 * i
    qcTime := fun qc => if qc == prepQc then 1 else 3
    honest_traces := fun _ _ _ => htr
    stepTime_mono := fun _ i j hij => by omega
    AuthenticQC := fun qc => qc = prepQc ∨ qc = pcQc
    authentic_verified := by
      intro qc hqc
      rcases hqc with rfl | rfl <;> decide
    authentic_prepare_votes := by
      intro qc hqc hp vt hvt _ b hb
      rcases hqc with rfl | rfl
      · simp only [prepQc, List.mem_singleton] at hvt
        subst hvt
        simp only [Option.some.injEq] at hb
        subst hb
        refine ⟨0, by decide, prop, none, [], rfl, rfl, rfl, ?_⟩
        decide
      · cases hp
    authentic_precommit_votes := by
      intro qc hqc hp vt hvt _ b hb
      rcases hqc with rfl | rfl
      · cases hp
      · simp only [pcQc, List.mem_singleton] at hvt
        subst hvt
        simp only [Option.some.injEq] at hb
        subst hb
        refine ⟨1, by decide, prepQc, rfl, rfl, rfl, ?_⟩
        decide
    honest_precommit_consumes_authentic := by
      intro v _ _ idx hidx pqc hact
      cases idx with
      | zero => cases hact
      | succ idx =>
        cases idx with
        | zero =>
          simp only [tr, List.getElem_cons_succ, List.getElem_cons_zero] at hact
          injection hact with hpqc
          subst hpqc
          exact ⟨Or.inl rfl, by decide⟩
        | succ idx => simp [tr] at hidx; omega
    honest_prepare_validQc_authentic := by
      intro v _ _ idx hidx p tc? graph hact vqc cert hvqc _
      cases idx with
      | zero =>
        simp only [tr, List.getElem_cons_zero] at hact
        injection hact with hp _ _
        subst hp
        cases hvqc
      | succ idx =>
        cases idx with
        | zero => cases hact
        | succ idx => simp [tr] at hidx; omega
  }
  refine ⟨exec, rfl, rfl, commit, blockB, Or.inr rfl, ?_, ?_⟩
  · change verifyCommit c [] commit = .ok blockB
    decide
  · change commitFromPrecommitQC c pcQc = .ok blockB
    decide

/-- **Non-vacuity (`f = 1` with Byzantine quorum participation):** constructs a concrete
    `SystemExecution` for 4 validators with `f = 1` and `Byz = [3]` where validator `3` has an
    empty trace yet signs both the prepare QC and the precommit QC (`{0, 1, 3}`), reaching an
    authentic commit that passes both `verifyCommit` and `commitFromPrecommitQC`. -/
theorem systemExecution_nonvacuous_commit_f1 :
    ∃ exec : SystemExecution,
      exec.f = 1 ∧
      exec.Byz.length = 1 ∧
      ∃ commit B,
        exec.AuthenticQC commit.precommitQc ∧
        verifyCommit exec.c [] commit = .ok B ∧
        commitFromPrecommitQC exec.c commit.precommitQc = .ok B := by
  let c : Committee := Committee.mkBft [0, 1, 2, 3]
  let r0 : Round := ⟨1, 0⟩
  let blockB : BlockId := 42
  -- leaderForView? [0, 1, 2, 3] 1 0 = 1
  let prop : Proposal := {
    round := r0, block := blockB, validQc := none, tcId := none, proposer := 1
  }
  let prepQc : QC := {
    round := r0, phase := .prepare, block := some blockB
    votes := [
      { round := r0, phase := .prepare, block := some blockB, validator := 0 },
      { round := r0, phase := .prepare, block := some blockB, validator := 1 },
      { round := r0, phase := .prepare, block := some blockB, validator := 3 }
    ]
    certId := 11
  }
  let pcQc : QC := {
    round := r0, phase := .precommit, block := some blockB
    votes := [
      { round := r0, phase := .precommit, block := some blockB, validator := 0 },
      { round := r0, phase := .precommit, block := some blockB, validator := 1 },
      { round := r0, phase := .precommit, block := some blockB, validator := 3 }
    ]
    certId := 12
  }
  let commit : Commit := {
    proposal := prop, priorQcs := [], tc := none, prepareQc := prepQc, precommitQc := pcQc
  }
  let s0 : SafetyState := {
    currentHeight := 1
    highestPrepareRound := none
    highestPrecommitRound := none
    highestTimeoutRound := none
    lockedQc := none
    highQc := none
  }
  let s1 : SafetyState := { s0 with highestPrepareRound := some r0 }
  let refPrep : QcRef := { certId := 11, round := r0, phase := .prepare, block := blockB }
  let s2 : SafetyState := {
    s1 with
    highestPrecommitRound := some r0
    lockedQc := some refPrep
    highQc := some refPrep
  }
  let tr : List TraceEntry := [
    { pre := s0, act := .prepare prop none [], post := s1 },
    { pre := s1, act := .precommit prepQc, post := s2 }
  ]
  have hstep0 : HonestStep c s0 (.prepare prop none []) s1 := by unfold HonestStep; decide
  have hstep1 : HonestStep c s1 (.precommit prepQc) s2 := by unfold HonestStep; decide
  have hinv0 : SafetyInvariant s0 := initialSafetyState_invariant (h := 1) rfl
  have hinv1 : SafetyInvariant s1 := (HonestStep.preserves hinv0 hstep0).1
  have htr : ValidValidatorTrace c 1 tr := by
    refine ⟨Nat.zero_lt_one, ?_, ?_, ?_⟩
    · intro e he
      simp only [tr, List.mem_cons, List.not_mem_nil, or_false] at he
      rcases he with rfl | rfl
      · exact hstep0
      · exact hstep1
    · intro i hi
      cases i with
      | zero => exact ⟨hinv0, fun _ => rfl⟩
      | succ i =>
        cases i with
        | zero => exact ⟨hinv1, fun h => by cases h⟩
        | succ i => simp [tr] at hi; omega
    · intro i hi
      cases i with
      | zero => rfl
      | succ i => simp [tr] at hi; omega
  let exec : SystemExecution := {
    c := c
    H := 1
    f := 1
    Byz := [3]
    hH := Nat.zero_lt_one
    hByz_len := by decide
    hBft := by decide
    traces := fun v => if v == 3 then [] else tr
    stepTime := fun _ i => 2 * i
    qcTime := fun qc => if qc == prepQc then 1 else 3
    honest_traces := by
      intro v _ hnot
      have hne : (v == 3) = false := beq_false_of_ne (fun h => hnot (by simp [h]))
      simp only [hne, Bool.false_eq_true, ↓reduceIte]
      exact htr
    stepTime_mono := fun _ i j hij => by omega
    AuthenticQC := fun qc => qc = prepQc ∨ qc = pcQc
    authentic_verified := by
      intro qc hqc
      rcases hqc with rfl | rfl <;> decide
    authentic_prepare_votes := by
      intro qc hqc hp vt hvt hnot b hb
      rcases hqc with rfl | rfl
      · simp only [prepQc, List.mem_cons, List.not_mem_nil, or_false] at hvt
        rcases hvt with rfl | rfl | rfl
        · simp only [Option.some.injEq] at hb
          subst hb
          refine ⟨0, by decide, prop, none, [], rfl, rfl, rfl, ?_⟩
          decide
        · simp only [Option.some.injEq] at hb
          subst hb
          refine ⟨0, by decide, prop, none, [], rfl, rfl, rfl, ?_⟩
          decide
        · exact absurd (List.mem_singleton_self 3) hnot
      · cases hp
    authentic_precommit_votes := by
      intro qc hqc hp vt hvt hnot b hb
      rcases hqc with rfl | rfl
      · cases hp
      · simp only [pcQc, List.mem_cons, List.not_mem_nil, or_false] at hvt
        rcases hvt with rfl | rfl | rfl
        · simp only [Option.some.injEq] at hb
          subst hb
          refine ⟨1, by decide, prepQc, rfl, rfl, rfl, ?_⟩
          decide
        · simp only [Option.some.injEq] at hb
          subst hb
          refine ⟨1, by decide, prepQc, rfl, rfl, rfl, ?_⟩
          decide
        · exact absurd (List.mem_singleton_self 3) hnot
    honest_precommit_consumes_authentic := by
      intro v _ hnot idx hidx pqc hact
      have hne : (v == 3) = false := beq_false_of_ne (fun h => hnot (by simp [h]))
      simp only [hne, Bool.false_eq_true, ↓reduceIte] at hidx hact
      cases idx with
      | zero => cases hact
      | succ idx =>
        cases idx with
        | zero =>
          simp only [tr, List.getElem_cons_succ, List.getElem_cons_zero] at hact
          injection hact with hpqc
          subst hpqc
          exact ⟨Or.inl rfl, by decide⟩
        | succ idx => simp [tr] at hidx; omega
    honest_prepare_validQc_authentic := by
      intro v _ hnot idx hidx p tc? graph hact vqc cert hvqc _
      have hne : (v == 3) = false := beq_false_of_ne (fun h => hnot (by simp [h]))
      simp only [hne, Bool.false_eq_true, ↓reduceIte] at hidx hact
      cases idx with
      | zero =>
        simp only [tr, List.getElem_cons_zero] at hact
        injection hact with hp _ _
        subst hp
        cases hvqc
      | succ idx =>
        cases idx with
        | zero => cases hact
        | succ idx => simp [tr] at hidx; omega
  }
  refine ⟨exec, rfl, rfl, commit, blockB, Or.inr rfl, ?_, ?_⟩
  · change verifyCommit c [] commit = .ok blockB
    decide
  · change commitFromPrecommitQC c pcQc = .ok blockB
    decide

end ConsensusV2
