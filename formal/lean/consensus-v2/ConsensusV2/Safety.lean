import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants
import ConsensusV2.TimeoutQc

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
   a `Prepare` QC (proven by strong induction on the later view using honest
   quorum intersection + durable timeout reports + atomic view abort).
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

  /-- Unforgeability for each signed timeout report used by an honest preparer. -/
  authentic_timeout_votes : ∀ v, v ∈ c.validators → v ∉ Byz →
    ∀ idx (hidx : idx < (traces v).length) p tc graph,
      ((traces v)[idx]'hidx).act = .prepare p (some tc) graph →
      ∀ t ∈ tc.votes, t.validator ∉ Byz →
        ∃ j, ∃ hj : j < (traces t.validator).length, ∃ g,
          ((traces t.validator)[j]'hj).act = .timeout t.round t.highQc g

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

/-! ## Cross-View Safety / Agreement (Induction on view) -/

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

/-- Atomic abort orders a precommit before any timeout at or above its round.
    The durable precommit floor then forces a nonempty, non-regressing report. -/
theorem timeout_covers_precommit {c : Committee} {H : Height} {tr : List TraceEntry}
    (ht : ValidValidatorTrace c H tr) {i j : Nat} (hi : i < tr.length) (hj : j < tr.length)
    {qc : QC} {r : Round} {hq : Option QcRef} {g : QcGraph}
    (hp : tr[i].act = .precommit qc) (ho : tr[j].act = .timeout r hq g)
    (hr : qc.round ≤ r) : ∃ q, hq = some q ∧ qc.round ≤ q.round := by
  have pi := ht.2.1 tr[i] (List.getElem_mem hi)
  have tj := ht.2.1 tr[j] (List.getElem_mem hj)
  rw [hp] at pi
  rw [ho] at tj
  change authorizeTimeoutVote _ _ _ _ = .ok _ at tj
  have to_post := (authorizeTimeoutVote_spec (ht.2.2.1 j hj).1 tj).2.2.1
  simp only [HonestStep, authorizePrecommitVote] at pi
  split at pi
  · cases pi
  rcases applyPrecommitVote_spec (ht.2.2.1 i hi).1 pi with
    ⟨_, _, _, _, _, _, _, pc_post, _, _, _, to_lt⟩
  have hij : i < j := by
    rcases Nat.lt_trichotomy i j with lt | eq | gt
    · exact lt
    · subst j; rw [hp] at ho; cases ho
    · have mono := (trace_post_monotone_lt ht gt hi).timeout_mono
      rw [to_post] at mono
      cases h : tr[i].pre.highestTimeoutRound with
      | none => rw [h] at mono; contradiction
      | some old =>
        rw [h] at mono
        exact False.elim (Round.lt_irrefl _ (Round.lt_of_le_of_lt
          (Round.le_trans hr (show r ≤ old from mono)) (to_lt old h)))
  have mono := (trace_post_monotone_lt ht hij hj).precommit_mono
  rw [pc_post] at mono
  cases h : tr[j].pre.highestPrecommitRound with
  | none => rw [h] at mono; contradiction
  | some floor =>
    rw [h] at mono
    have ok : reportsPrecommit tr[j].pre hq = true := by
      cases hh : reportsPrecommit tr[j].pre hq with
      | true => rfl
      | false =>
        unfold authorizeTimeoutVote at tj
        split at tj
        · cases tj
        simp [hh] at tj
    cases hq with
    | none => simp [reportsPrecommit, h] at ok
    | some q =>
      simp [reportsPrecommit, h] at ok
      exact ⟨q, rfl, Round.le_trans (show qc.round ≤ floor from mono) ok⟩

private theorem timeout_quorum {c : Committee} {g : QcGraph} {tc : TimeoutCertificate}
    (ht : verifyTimeoutCertificate c g tc = .ok ()) :
    (tc.votes.map (·.validator)).Nodup ∧
    (tc.votes.map (·.validator)).length ≥ c.quorum ∧
    (∀ x ∈ tc.votes.map (·.validator), x ∈ c.validators) ∧
    (∀ t ∈ tc.votes, t.round = tc.round) := by
  have aux : ∀ vs, checkTimeoutVotes c g tc vs = .ok () →
      ∀ t ∈ vs, t.validator ∈ c.validators ∧ t.round = tc.round := by
    intro vs
    induction vs with
    | nil => simp
    | cons v rest ih =>
      intro h t hm
      unfold checkTimeoutVotes at h
      split at h
      · cases h
      rename_i ok
      simp [not_or, ne_eq] at ok
      rcases List.mem_cons.mp hm with eq | mem
      · subst t; exact ⟨ok.1, ok.2.1⟩
      · exact ih h t mem
  unfold verifyTimeoutCertificate at ht
  split at ht
  · cases ht
  rename_i len
  split at ht
  · cases ht
  rename_i asc
  split at ht
  · cases ht
  rename_i chk
  have members := aux _ chk
  refine ⟨nodup_of_isStrictlyAscending (by simpa using asc),
    by simpa using Nat.le_of_not_lt len, ?_, fun t hm => (members t hm).2⟩
  intro x hx
  rcases List.mem_map.mp hx with ⟨t, hm, rfl⟩
  exact (members t hm).1

private theorem later_prepare_tc {c : Committee} {g : QcGraph} {p : Proposal}
    {opt : Option TimeoutCertificate} (hv : p.round.view ≠ 0)
    (hp : verifyProposal c g p opt = .ok ()) :
    ∃ tc, opt = some tc ∧ verifyTimeoutCertificate c g tc = .ok () ∧
      tc.round.height = p.round.height ∧ tc.round.view + 1 = p.round.view ∧
      p.validQc = tc.highQc := by
  unfold verifyProposal at hp
  simp only [beq_false_of_ne hv, Bool.false_eq_true, ↓reduceIte] at hp
  split at hp
  · cases hp
  split at hp
  · cases hp
  split at hp
  · cases hp
  cases opt with
  | none => cases hp
  | some tc =>
    dsimp only at hp
    split at hp
    · cases hp
    rename_i chk
    split at hp
    · cases hp
    rename_i target
    split at hp
    · cases hp
    rename_i selected
    simp [bne_iff_ne] at target selected
    exact ⟨tc, rfl, chk, target.1.1.1, target.1.1.2, selected⟩

/-- **Cross-View Safety Theorem (No Conflicting Prepare QC After a Precommit QC):**
    If a block `B` achieves an authentic `Precommit` QC at `(H, v)`, then at EVERY later
    view `v' > v`, NO conflicting block `B' ≠ B` can EVER achieve an authentic `Prepare` QC!

    Proven by strong induction on `v'`. -/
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
  intro w ih later q b aq qr qp qb
  have pr := verifyQC_spec (exec.authentic_verified q aq)
  have pc := verifyQC_spec (exec.authentic_verified pcQc hpc)
  have qn := Nat.le_trans pr.2.2.1 (nodup_subset_length_le pr.2.1 pr.2.2.2.1)
  have qf : exec.c.quorum > exec.f := by have := exec.hBft; omega
  -- An honest prepare must have verified the immediately preceding TC.
  obtain ⟨a, ha, honest⟩ := quorum_has_honest pr.2.1 pr.2.2.1 exec.hByz_len qf
  obtain ⟨vote, mem, rfl⟩ := List.mem_map.mp ha
  have vs := pr.2.2.2.2 vote mem
  obtain ⟨j, hj, p, opt, g, act, rp, bp, _⟩ :=
    exec.authentic_prepare_votes q aq qp vote mem honest b (vs.2.2.1.trans qb)
  have trace := exec.honest_traces vote.validator vs.2.2.2 honest
  have step := trace.2.1 _ (List.getElem_mem hj)
  rw [act] at step
  simp only [HonestStep, authorizePrepareVote] at step
  split at step
  · cases step
  rename_i verified
  have round := rp.trans (vs.1.trans qr)
  obtain ⟨tc, rfl, checked, height, view, selected⟩ :=
    later_prepare_tc (by rw [round]; exact Nat.ne_of_gt (Nat.lt_of_le_of_lt (Nat.zero_le v) later)) verified
  rw [round] at height view
  -- The commit and this TC share an honest signer, even if the signer of
  -- the later prepare is somebody else and never saw the commit.
  obtain ⟨nd, len, sub, rounds⟩ := timeout_quorum checked
  obtain ⟨x, hx, ht, good⟩ := quorum_intersection_honest rfl pc.2.1 nd pc.2.2.2.1 sub
    pc.2.2.1 len exec.hByz_len exec.hBft
  obtain ⟨pv, pm, rfl⟩ := List.mem_map.mp hx
  obtain ⟨tv, tm, same⟩ := List.mem_map.mp ht
  have ps := pc.2.2.2.2 pv pm
  obtain ⟨i, hi, pq, pa, pqr, _, _⟩ :=
    exec.authentic_precommit_votes pcQc hpc hpc_p pv pm good B (ps.2.2.1.trans hpc_b)
  obtain ⟨k, hk, tg, ta⟩ := exec.authentic_timeout_votes vote.validator vs.2.2.2 honest
    j hj p tc g act tv tm (same.symm ▸ good)
  simp only [same] at hk ta
  have pcr := pqr.trans (ps.1.trans hpc_r)
  have le : pq.round ≤ tv.round := by
    rw [pcr, rounds tv tm]
    exact Or.inr ⟨height.symm, Nat.le_of_lt_succ (by change v < tc.round.view + 1; rw [view]; exact later)⟩
  obtain ⟨report, reported, floor⟩ :=
    timeout_covers_precommit (exec.honest_traces pv.validator ps.2.2.2 good) hi hk pa ta le
  cases high : tc.highQc with
  | none =>
    rw [(tc_high_qc_none_iff checked).mp high tv tm] at reported
    cases reported
  | some hq =>
    have rank := tc_high_qc_dominates_reported checked high tv tm report reported
    have dom : report.round ≤ hq.round := rank.elim Round.le_of_lt (fun h => h.1 ▸ Round.le_refl _)
    have min := Round.le_trans floor dom
    rw [pcr] at min
    have valid := selected.trans high
    obtain ⟨phase, hh, lt, block, cert, res, ref⟩ := verifyProposal_validQc_spec verified hq valid
    have auth := (exec.honest_prepare_validQc_authentic vote.validator vs.2.2.2 honest
      j hj p _ g act hq cert valid res).1
    rw [round] at hh lt
    have heq := round_eq_mk_of_height hh
    rw [heq] at min
    obtain ⟨cr, cp, cb⟩ := toRef_fields ref
    rw [← bp, ← block]
    rcases Nat.eq_or_lt_of_le (Round.same_height_le_iff.mp min) with eq | gt
    · obtain ⟨old, ao, ro, po, bo⟩ := precommit_qc_implies_prepare_qc exec hpc hpc_r hpc_p hpc_b
      exact same_view_prepare_qc_unique exec auth ao (cr.trans heq) (by rw [ro, eq])
        (cp.trans phase) po cb bo
    · exact ih _ lt gt cert hq.block auth (cr.trans heq) (cp.trans phase) cb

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
    Each result includes an authentic precommit QC. Cross-view agreement uses
    signed timeout reports and the verified maximum at every later prepare. -/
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
    authentic_timeout_votes := by
      intro v _ _ idx hidx p tc graph hact
      cases idx with
      | zero => cases hact
      | succ idx =>
        cases idx with
        | zero => cases hact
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
    authentic_timeout_votes := by
      intro v _ hnot idx hidx p tc graph hact
      have hne : (v == 3) = false := beq_false_of_ne (fun h => hnot (by simp [h]))
      simp only [hne, Bool.false_eq_true, ↓reduceIte] at hidx hact
      cases idx with
      | zero => cases hact
      | succ idx =>
        cases idx with
        | zero => cases hact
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
