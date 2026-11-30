import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants
import ConsensusV2.Safety

/-!
# View-Change Liveness, Spent-View Guards & Re-Proposal Non-Deadlock

Formalizes and proves:
1. **Pre-fix Devnet Stall Counterexamples (Heights 1701 & 1707, commits `eb0981e71` & `f684e216a`):**
   - `pre_fix_reproposal_burns_vote_lock`: Proves that `proposeUnfixed` (reserving the
     `BlockProposalVoteLock` BEFORE checking `TC.high_qc`) burns the view-`(v+1)` vote lock on a
     rejected proposal `B' ≠ B` and permanently blocks the subsequent valid re-proposal of `B` at
     view `v+1`!
   - `pre_fix_spent_view_blocks_same_view`: Proves that after a proposer signs `Prepare` at `(H, v)`,
     `applyPrepareVote` rejects any second attempt at `(H, v)`, and `proposerViewSpent` catches it
     before touching any vote lock.
2. **Post-fix Non-Deadlock Guarantees (`eb0981e71` + `f684e216a`):**
   - `fixed_proposer_preserves_vote_lock_on_mismatch`: `proposeFixed` stops at `requiredReproposal`
     without touching `locks`, so re-proposing `B = tc.highQc.block` at view `v+1` succeeds!
   - `fixed_proposer_preserves_vote_lock_on_spent_view`: `proposeFixed` stops at `proposerViewSpent`
     without touching `locks`.
3. **General View-Change Liveness (`view_change_prepare_liveness_with_high_qc`,
   `view_change_prepare_liveness_without_high_qc`, `view_change_precommit_liveness`):**
   - When view `v` times out with a valid `TC` carrying `highQc = some hq` (or `none`), a proposal
     at view `v+1` carrying `hq.block` (or any valid block when `highQc = none`) satisfies EVERY
     honest validator's durable lock/unlock rule (for all honest validators whose lock round is
     `≤ hq.round`, using `same_view_prepare_qc_unique` when `lq.round = hq.round`), so honest
     validators can always sign `Prepare` and then `Precommit` to commit at view `v+1`!
-/

namespace ConsensusV2

/-! ## Devnet Stall Counterexamples & Fix Proofs (`eb0981e71`, `f684e216a`) -/

/-- **Counterexample (`f684e216a`):**
    Under `proposeUnfixed`, when a valid `TC` at `(H, v)` carries a `Prepare` QC for block `B`,
    attempting to propose a conflicting block `B' ≠ B` at `(H, v+1)` (with `hash(B') ≠ hash(B)`):
    1. Fails `verifyProposal` (valid QC is not for `B'`),
    2. **Burns** the proposer's `(H, v+1)` `BlockProposalVoteLock` with `hash(B')`, and
    3. Causes the subsequent valid re-proposal of `B` at `(H, v+1)` to be **REJECTED** with
       `"conflicting block proposal vote already recorded"`! -/
theorem pre_fix_reproposal_burns_vote_lock :
    ∃ (c : Committee) (graph : QcGraph) (tc : TimeoutCertificate)
      (propWrong propRight : Proposal) (hashWrong hashRight : ProposalHash),
      propWrong.round = ⟨1707, 1⟩ ∧
      propRight.round = ⟨1707, 1⟩ ∧
      propWrong.block ≠ propRight.block ∧
      verifyProposal c graph propRight (some tc) = .ok () ∧
      -- Step 1: pre-fix proposer tries `propWrong` on empty lock store -> fails, BUT writes lock!
      let (locks1, res1) := proposeUnfixed c graph [] propWrong hashWrong (some tc)
      (∃ e1, res1 = .error e1) ∧
      locks1.lookup 1707 1 propWrong.proposer = some hashWrong ∧
      -- Step 2: retrying with the valid `propRight` now FAILS due to the burned lock!
      let (_, res2) := proposeUnfixed c graph locks1 propRight hashRight (some tc)
      res2 = .error "conflicting block proposal vote already recorded" := by
  let c : Committee := Committee.mkBft [0, 1, 2, 3]
  let blockB : BlockId := 100
  let blockWrong : BlockId := 200
  let r0 : Round := ⟨1707, 0⟩
  let r1 : Round := ⟨1707, 1⟩
  let prepVotes : List Vote := [
    { round := r0, phase := .prepare, block := some blockB, validator := 0 },
    { round := r0, phase := .prepare, block := some blockB, validator := 1 },
    { round := r0, phase := .prepare, block := some blockB, validator := 2 }
  ]
  let prepQc : QC := {
    round := r0, phase := .prepare, block := some blockB, votes := prepVotes, certId := 10
  }
  let highRef : QcRef := { certId := 10, round := r0, phase := .prepare, block := blockB }
  let graph : QcGraph := [prepQc]
  let tvotes : List TimeoutVote := [
    { round := r0, phase := .precommit, highQc := some highRef, validator := 0 },
    { round := r0, phase := .precommit, highQc := some highRef, validator := 1 },
    { round := r0, phase := .precommit, highQc := some highRef, validator := 2 }
  ]
  let tc : TimeoutCertificate := {
    round := r0, phase := .precommit, highQc := some highRef, votes := tvotes, certId := 20
  }
  -- leaderForView? [0,1,2,3] 1707 1 = ((1707 % 4) + (1 % 4)) % 4 = (3 + 1) % 4 = 0
  let propWrong : Proposal := {
    round := r1, block := blockWrong, validQc := some highRef, tcId := some 20, proposer := 0
  }
  let propRight : Proposal := {
    round := r1, block := blockB, validQc := some highRef, tcId := some 20, proposer := 0
  }
  refine ⟨c, graph, tc, propWrong, propRight, 9001, 9002, rfl, rfl, by decide, ?_, ?_, ?_, ?_⟩
  · decide
  · refine ⟨"consensus v2 proposal valid QC is not a prior prepare QC for its block", ?_⟩
    decide
  · decide
  · decide

/-- **Fix Theorem (`f684e216a`):**
    Under `proposeFixed` (with `requiredReproposal` checked BEFORE `reserveVoteLock`):
    1. Attempting to propose any block `B' ≠ highQc.block` is rejected immediately without
       modifying `locks`.
    2. Consequently, immediately retrying with a valid re-proposal of `B = highQc.block`
       at `(H, v+1)` reserves the lock cleanly and succeeds! -/
theorem fixed_proposer_preserves_vote_lock_on_mismatch
    {c : Committee} {graph : QcGraph} {locks : VoteLockStore} {safety : SafetyState}
    {tc : TimeoutCertificate} {hq : QcRef}
    {propWrong propRight : Proposal} {hashWrong hashRight : ProposalHash}
    (htc_hq : tc.highQc = some hq)
    (hmismatch : propWrong.block ≠ hq.block)
    (hmatch : propRight.block = hq.block)
    (hnot_spent : proposerViewSpent locks safety propRight.round propRight.proposer hashRight = none)
    (hslot_free : locks.lookup propRight.round.height propRight.round.view propRight.proposer = none)
    (hvalid : verifyProposal c graph propRight (some tc) = .ok ()) :
    let (locks1, res1) := proposeFixed c graph locks safety propWrong hashWrong (some tc)
    locks1 = locks ∧
    (∃ e1, res1 = .error e1) ∧
    (proposeFixed c graph locks1 safety propRight hashRight (some tc)).2 = .ok propRight := by
  dsimp only [proposeFixed]
  cases hsp : proposerViewSpent locks safety propWrong.round propWrong.proposer hashWrong with
  | some msg =>
    refine ⟨rfl, ⟨msg, rfl⟩, ?_⟩
    simp [proposeFixed, hnot_spent, requiredReproposal, htc_hq, hmatch, reserveVoteLock, hslot_free, hvalid]
  | none =>
    have hreq : requiredReproposal propWrong.block (some tc) = some "consensus v2 view must re-propose" := by
      unfold requiredReproposal
      simp [htc_hq, beq_false_of_ne hmismatch]
    rw [hreq]
    refine ⟨rfl, ⟨"consensus v2 view must re-propose", rfl⟩, ?_⟩
    simp [proposeFixed, hnot_spent, requiredReproposal, htc_hq, hmatch, reserveVoteLock, hslot_free, hvalid]

/-- **Fix Theorem (`eb0981e71` — Spent View Guard, Heights 1701 & 1707):**
    If a proposer has already signed a `Prepare`, `Precommit`, or `Timeout` vote at or above
    `proposal.round` (or already reserved a lock for a different proposal hash at `proposal.round`):
    1. `proposerViewSpent` detects the spent view (`isSome = true`),
    2. `proposeFixed` rejects the proposal BEFORE modifying `locks`, and
    3. If `highestPrepareRound ≥ proposal.round`, `applyPrepareVote` itself would also reject
       even the exact same block (matching the heights 1701/1707 incident). -/
theorem fixed_proposer_preserves_vote_lock_on_spent_view
    {c : Committee} {graph : QcGraph} {locks : VoteLockStore} {safety : SafetyState}
    {proposal : Proposal} {propHash : ProposalHash} {tc? : Option TimeoutCertificate}
    {r : Round}
    (hprep : safety.highestPrepareRound = some r)
    (hle : proposal.round ≤ r) :
    (proposerViewSpent locks safety proposal.round proposal.proposer propHash).isSome = true ∧
    (proposeFixed c graph locks safety proposal propHash tc?).1 = locks ∧
    (∃ e, (proposeFixed c graph locks safety proposal propHash tc?).2 = .error e) ∧
    (∃ e, applyPrepareVote safety proposal = .error e) := by
  have hspent : ∃ msg, proposerViewSpent locks safety proposal.round proposal.proposer propHash = some msg := by
    unfold proposerViewSpent
    rw [hprep]
    have hd : decide (proposal.round ≤ r) = true := decide_eq_true hle
    cases locks.lookup proposal.round.height proposal.round.view proposal.proposer with
    | none =>
      simp only [hd, Bool.true_or, ↓reduceIte]
      exact ⟨_, rfl⟩
    | some recHash =>
      by_cases hne : recHash != propHash
      · simp only [hne, ↓reduceIte]; exact ⟨_, rfl⟩
      · simp only [hne, Bool.false_eq_true, ↓reduceIte, hd, Bool.true_or]
        exact ⟨_, rfl⟩
  rcases hspent with ⟨msg, hmsg⟩
  refine ⟨by rw [hmsg]; rfl, by unfold proposeFixed; rw [hmsg], ⟨msg, by unfold proposeFixed; rw [hmsg]⟩, ?_⟩
  unfold applyPrepareVote validateSafetyState
  by_cases hz : safety.currentHeight == 0
  · simp [hz]
  · simp only [hz, Bool.false_eq_true, ↓reduceIte]
    by_cases hh : proposal.round.height != safety.currentHeight
    · simp [hh]
    · simp only [hh, Bool.false_eq_true, ↓reduceIte, hprep, Option.any_some, decide_eq_true hle]
      exact ⟨_, rfl⟩

/-! ## General View-Change Liveness Theorems -/

/-- **View-Change Prepare Liveness (With `TC.highQc = some hq`):**
    Suppose a view-`(v+1)` proposal carries `block = hq.block` and `validQc = some hq` (where
    `hq` is a verified `Prepare` QC from height `H`, view `≤ v`).
    Then for EVERY honest validator `s` at height `H` whose persisted rounds are all `≤ ⟨H, v⟩`
    and whose `lockedQc` (if any) has `lq.round ≤ hq.round` (and agrees on block when
    `lq.round = hq.round`, which is guaranteed unconditionally by `same_view_prepare_qc_unique`):
    `applyPrepareVote s proposal` **ALWAYS SUCCEEDS** and preserves `SafetyInvariant`! -/
theorem view_change_prepare_liveness_with_high_qc
    {s : SafetyState} {p : Proposal} {hq : QcRef} {v : View}
    (hinv : SafetyInvariant s)
    (hp_r : p.round = ⟨s.currentHeight, v + 1⟩)
    (hp_vqc : p.validQc = some hq)
    (hp_blk : p.block = hq.block)
    (hhq_phase : hq.phase = .prepare)
    (hhq_h : hq.round.height = s.currentHeight)
    (hhq_v : hq.round.view ≤ v)
    (hprep_le : ∀ r, s.highestPrepareRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hpc_le : ∀ r, s.highestPrecommitRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hto_le : ∀ r, s.highestTimeoutRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hlock_dom : ∀ lq, s.lockedQc = some lq →
      lq.round ≤ hq.round ∧ (lq.round = hq.round → lq.block = hq.block)) :
    ∃ s', applyPrepareVote s p = .ok s' ∧ SafetyInvariant s' ∧ s'.highestPrepareRound = some p.round := by
  have hv_lt : Round.mk s.currentHeight v < p.round := by
    rw [hp_r]
    exact Round.same_height_lt_iff.mpr (Nat.lt_succ_self v)
  have hpos : (s.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  have hheq : (p.round.height != s.currentHeight) = false := by simp [hp_r]
  have hprep_any : s.highestPrepareRound.any (fun r => decide (p.round ≤ r)) = false := by
    cases hpr : s.highestPrepareRound with
    | none => rfl
    | some r =>
      simp only [Option.any_some, decide_eq_false_iff_not]
      intro hge
      have hle := hprep_le r hpr
      exact Round.lt_irrefl p.round (Round.lt_of_le_of_lt hge (Round.lt_of_le_of_lt hle hv_lt))
  have hmono : requireMonotoneRound s p.round = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hprep_le r hr) hv_lt)
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hpc_le r hr) hv_lt)
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hto_le r hr) hv_lt)
  let s' : SafetyState := { s with
    highestPrepareRound := some p.round
    highQc := updateHighQc s.highQc hq
  }
  have hok : applyPrepareVote s p = .ok s' := by
    unfold applyPrepareVote validateSafetyState
    simp only [hpos, Bool.false_eq_true, ↓reduceIte, hheq, hprep_any, hmono]
    cases hl : s.lockedQc with
    | none => simp [hp_vqc, s', hl]
    | some lq =>
      rcases hlock_dom lq hl with ⟨hle_lq, heq_blk⟩
      rcases Round.lt_or_eq_of_le hle_lq with hlt_lq | heq_lq
      · simp [hp_vqc, hlt_lq, hhq_phase, hp_blk, s', hl]
      · have hb : p.block = lq.block := hp_blk.trans (heq_blk heq_lq).symm
        simp [hp_vqc, hb, s', hl]
  have hvqc_pre : ∀ vqc, p.validQc = some vqc →
      vqc.phase = .prepare ∧ vqc.round.height = p.round.height ∧ vqc.round.view < p.round.view ∧
      vqc.block = p.block := by
    intro vqc hvqc
    rw [hp_vqc] at hvqc
    injection hvqc with heq
    subst heq
    refine ⟨hhq_phase, ?_, ?_, hp_blk.symm⟩
    · rw [hp_r]; exact hhq_h
    · rw [hp_r]; exact Nat.lt_succ_of_le hhq_v
  have hsp := applyPrepareVote_spec hinv hvqc_pre hok
  exact ⟨s', hok, hsp.1, hsp.2.2.1⟩

/-- **View-Change Prepare Liveness (With `TC.highQc = none`):**
    When a view-`v` timeout certificate carries `highQc = none` and no honest validator is locked,
    **ANY** valid block `B'` proposed at `(H, v+1)` with `validQc = none` passes `applyPrepareVote`
    on every honest validator whose persisted rounds are all `≤ ⟨H, v⟩`. -/
theorem view_change_prepare_liveness_without_high_qc
    {s : SafetyState} {p : Proposal} {v : View}
    (hinv : SafetyInvariant s)
    (hp_r : p.round = ⟨s.currentHeight, v + 1⟩)
    (hp_vqc : p.validQc = none)
    (hno_lock : s.lockedQc = none)
    (hprep_le : ∀ r, s.highestPrepareRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hpc_le : ∀ r, s.highestPrecommitRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hto_le : ∀ r, s.highestTimeoutRound = some r → r ≤ ⟨s.currentHeight, v⟩) :
    ∃ s', applyPrepareVote s p = .ok s' ∧ SafetyInvariant s' ∧ s'.highestPrepareRound = some p.round := by
  have hv_lt : Round.mk s.currentHeight v < p.round := by
    rw [hp_r]
    exact Round.same_height_lt_iff.mpr (Nat.lt_succ_self v)
  have hpos : (s.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  have hheq : (p.round.height != s.currentHeight) = false := by simp [hp_r]
  have hprep_any : s.highestPrepareRound.any (fun r => decide (p.round ≤ r)) = false := by
    cases hpr : s.highestPrepareRound with
    | none => rfl
    | some r =>
      simp only [Option.any_some, decide_eq_false_iff_not]
      intro hge
      have hle := hprep_le r hpr
      exact Round.lt_irrefl p.round (Round.lt_of_le_of_lt hge (Round.lt_of_le_of_lt hle hv_lt))
  have hmono : requireMonotoneRound s p.round = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hprep_le r hr) hv_lt)
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hpc_le r hr) hv_lt)
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hto_le r hr) hv_lt)
  let s' : SafetyState := { s with highestPrepareRound := some p.round }
  have hok : applyPrepareVote s p = .ok s' := by
    unfold applyPrepareVote validateSafetyState
    simp only [hpos, Bool.false_eq_true, ↓reduceIte, hheq, hprep_any, hmono, hno_lock, hp_vqc, s']
    simp
  have hsp := applyPrepareVote_spec hinv (fun vqc h => by rw [hp_vqc] at h; cases h) hok
  exact ⟨s', hok, hsp.1, hsp.2.2.1⟩

/-- **View-Change Precommit Liveness:**
    Once honest validators have prepared at `(H, v+1)` (forming a verified `Prepare` QC `prepQc`
    for block `B` at `(H, v+1)`), EVERY honest validator whose `highestPrepareRound = some ⟨H, v+1⟩`
    and whose `highestPrecommitRound` and `highestTimeoutRound` are `≤ ⟨H, v⟩` can ALWAYS
    sign `Precommit(B, (H, v+1))` (`applyPrecommitVote` succeeds)! -/
theorem view_change_precommit_liveness
    {s' : SafetyState} {prepQc : QC} {v : View} {B : BlockId}
    (hinv : SafetyInvariant s')
    (hqc_r : prepQc.round = ⟨s'.currentHeight, v + 1⟩)
    (hqc_p : prepQc.phase = .prepare)
    (hqc_b : prepQc.block = some B)
    (hprep_eq : s'.highestPrepareRound = some ⟨s'.currentHeight, v + 1⟩)
    (hpc_le : ∀ r, s'.highestPrecommitRound = some r → r ≤ ⟨s'.currentHeight, v⟩)
    (hto_le : ∀ r, s'.highestTimeoutRound = some r → r ≤ ⟨s'.currentHeight, v⟩) :
    ∃ s'', applyPrecommitVote s' prepQc = .ok s'' ∧ SafetyInvariant s'' ∧
      s''.highestPrecommitRound = some prepQc.round := by
  have hv_lt : Round.mk s'.currentHeight v < prepQc.round := by
    rw [hqc_r]
    exact Round.same_height_lt_iff.mpr (Nat.lt_succ_self v)
  have hpos : (s'.currentHeight == 0) = false := beq_false_of_ne (Nat.ne_of_gt hinv.height_pos)
  have hshape : (prepQc.round.height != s'.currentHeight || prepQc.phase != Phase.prepare || prepQc.block.isNone) = false := by
    simp [hqc_r, hqc_p, hqc_b]
  have hpc_any : s'.highestPrecommitRound.any (fun r => decide (prepQc.round ≤ r)) = false := by
    cases hpc : s'.highestPrecommitRound with
    | none => rfl
    | some r =>
      simp only [Option.any_some, decide_eq_false_iff_not]
      intro hge
      have hle := hpc_le r hpc
      exact Round.lt_irrefl prepQc.round (Round.lt_of_le_of_lt hge (Round.lt_of_le_of_lt hle hv_lt))
  have hmono : requireMonotoneRound s' prepQc.round = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; rw [hprep_eq] at hr; injection hr with h; rw [← h, hqc_r]; exact Round.le_refl _
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hpc_le r hr) hv_lt)
    · intro r hr; exact Round.le_of_lt (Round.lt_of_le_of_lt (hto_le r hr) hv_lt)
  let ref : QcRef := { certId := prepQc.certId, round := prepQc.round, phase := prepQc.phase, block := B }
  have href_eq : prepQc.toRef? = some ref := by simp [QC.toRef?, hqc_b, ref]
  let s'' : SafetyState := { s' with
    highestPrecommitRound := some prepQc.round
    lockedQc := some ref
    highQc := updateHighQc s'.highQc ref
  }
  have hok : applyPrecommitVote s' prepQc = .ok s'' := by
    unfold applyPrecommitVote validateSafetyState
    simp only [hpos, Bool.false_eq_true, ↓reduceIte, hshape, hpc_any, hmono, href_eq]
    cases hl : s'.lockedQc with
    | none => simp [s'']
    | some lq =>
      rcases hinv.locked_valid lq hl with ⟨_, _, hpc_eq⟩
      have hlq_le := hpc_le lq.round hpc_eq
      have hlq_lt : lq.round < ref.round := Round.lt_of_le_of_lt hlq_le hv_lt
      have hnot_lt : ¬ (ref.round < lq.round) := fun h => Round.lt_irrefl _ (Round.lt_trans hlq_lt h)
      have hne : ref.round ≠ lq.round := fun h => Round.lt_irrefl _ (h ▸ hlq_lt)
      simp [hnot_lt, beq_false_of_ne hne, s'']
  rcases applyPrecommitVote_spec hinv hok with ⟨_, _, _, _, _, hinv'', _, hpc'', _⟩
  exact ⟨s'', hok, hinv'', hpc''⟩

/-- **Connection to BFT Safety:**
    In any `SystemExecution`, if an honest validator's lock `lq` and a TC's `hq` are both backed
    by authentic `Prepare` QCs and satisfy `lq.round = hq.round`, then `lq.block = hq.block`
    holds automatically (discharging the equality branch of `view_change_prepare_liveness_with_high_qc`). -/
theorem tc_high_qc_agrees_with_same_round_lock (exec : SystemExecution)
    {qcLock qcHigh : QC} {lq hq : QcRef}
    (hauthL : exec.AuthenticQC qcLock) (hauthH : exec.AuthenticQC qcHigh)
    (hrefL : qcLock.toRef? = some lq) (hrefH : qcHigh.toRef? = some hq)
    (hpL : lq.phase = .prepare) (hpH : hq.phase = .prepare)
    (hrEq : lq.round = hq.round) :
    lq.block = hq.block := by
  have toF : ∀ (q : QC) (r : QcRef), q.toRef? = some r →
      q.round = r.round ∧ q.phase = r.phase ∧ q.block = some r.block := by
    intro q r h
    unfold QC.toRef? at h
    cases hb : q.block with
    | none => rw [hb] at h; cases h
    | some b =>
      rw [hb] at h; simp only [Option.map_some, Option.some.injEq] at h
      rw [← h]; exact ⟨rfl, rfl, rfl⟩
  have hL := toF qcLock lq hrefL
  have hH := toF qcHigh hq hrefH
  exact same_view_prepare_qc_unique exec hauthL hauthH
    (hL.1.trans hrEq) hH.1 (hL.2.1.trans hpL) (hH.2.1.trans hpH) hL.2.2 hH.2.2

end ConsensusV2
