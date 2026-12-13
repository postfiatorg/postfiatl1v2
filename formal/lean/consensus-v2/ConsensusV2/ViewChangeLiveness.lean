import ConsensusV2.Types
import ConsensusV2.Quorum
import ConsensusV2.StateMachine
import ConsensusV2.Invariants
import ConsensusV2.Safety
import ConsensusV2.TimeoutQc

/-!
# Proposer guards and single-validator view-change lemmas

1. **Proposer guards** (node commits `eb0981e71` and `f684e216a`; Rust
   `consensus_v2_proposer_view_spent` and `consensus_v2_required_reproposal`):
   - `pre_fix_reproposal_burns_vote_lock`: before those commits a proposer reserved its vote
     lock before checking the timeout certificate, so a refused proposal burned the view
     (a concrete example at height 1707).
   - `fixed_proposer_preserves_vote_lock_on_mismatch`, `fixed_proposer_preserves_vote_lock_on_spent_view`:
     the guarded proposer refuses without touching the lock store (general).
2. **Single-validator lemmas** (general, about one validator's safety state):
   - `prepare_vote_ok_if_lock_dominated`: a validator signs the view-`v+1` re-proposal of
     `hq.block` **if** its lock is dominated by `hq` (hypothesis `hlock_dom`).
   - `prepare_vote_ok_if_unlocked`, `precommit_vote_ok_after_prepare`: the analogous steps for
     an unlocked validator and for the precommit that follows a prepare.
   These are not network liveness theorems: they say nothing about how many validators accept,
   and `hlock_dom` is assumed, not derived.
3. **Connection to the timeout-QC rule** (`prepare_vote_ok_if_tc_reports_lock`): `hlock_dom`
   holds whenever the verified timeout certificate contains a vote that reports a QC at least as
   high as the lock (`tc_high_qc_dominates_reported`), plus block agreement at equal round
   (`tc_high_qc_agrees_with_same_round_lock` gives it for authentic QCs).

What is not proved: that a verified certificate always contains such a vote. It does when an
honest validator in the certificate locked before it timed out, which a quorum intersection
gives for a lock backed by a precommit quorum at an earlier view. A lock without a backing precommit
quorum need not be reported. The signing guard now precludes a new lock after timeout
in the same view.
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

/-! ## Single-validator lemmas -/

/-- **Single validator, lock assumed dominated.** A view-`(v+1)` proposal carries
    `block = hq.block` and `validQc = some hq` (`hq` a prepare QC at height `H`, view `≤ v`).
    A validator `s` at height `H` whose persisted rounds are all `≤ ⟨H, v⟩` and whose lock, if
    any, satisfies `hlock_dom` (round `≤ hq.round`, same block at equal round) signs it:
    `applyPrepareVote s proposal` succeeds and keeps `SafetyInvariant`.
    `hlock_dom` is a hypothesis. `prepare_vote_ok_if_tc_reports_lock` derives it from the
    timeout certificate; see the file header for when it can fail. -/
theorem prepare_vote_ok_if_lock_dominated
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
  have hmono : requireMonotoneRound s p.round .prepare = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; exact Round.lt_of_le_of_lt (hprep_le r hr) hv_lt
    · intro r hr; exact Round.lt_of_le_of_lt (hpc_le r hr) hv_lt
    · intro r hr; exact Round.lt_of_le_of_lt (hto_le r hr) hv_lt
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

/-- **Single validator, no lock.** A validator with no lock whose persisted rounds are all
    `≤ ⟨H, v⟩` signs any view-`(v+1)` proposal with `validQc = none`. -/
theorem prepare_vote_ok_if_unlocked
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
  have hmono : requireMonotoneRound s p.round .prepare = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; exact Round.lt_of_le_of_lt (hprep_le r hr) hv_lt
    · intro r hr; exact Round.lt_of_le_of_lt (hpc_le r hr) hv_lt
    · intro r hr; exact Round.lt_of_le_of_lt (hto_le r hr) hv_lt
  let s' : SafetyState := { s with highestPrepareRound := some p.round }
  have hok : applyPrepareVote s p = .ok s' := by
    unfold applyPrepareVote validateSafetyState
    simp only [hpos, Bool.false_eq_true, ↓reduceIte, hheq, hprep_any, hmono, hno_lock, hp_vqc, s']
    simp
  have hsp := applyPrepareVote_spec hinv (fun vqc h => by rw [hp_vqc] at h; cases h) hok
  exact ⟨s', hok, hsp.1, hsp.2.2.1⟩

/-- **Single validator, precommit after prepare.** Given a prepare QC `prepQc` for block `B` at
    `(H, v+1)`, a validator whose `highestPrepareRound = some ⟨H, v+1⟩` and whose precommit and
    timeout rounds are `≤ ⟨H, v⟩` signs `Precommit(B, (H, v+1))`. -/
theorem precommit_vote_ok_after_prepare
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
  have hmono : requireMonotoneRound s' prepQc.round .precommit = .ok () := by
    rw [requireMonotoneRound_ok_iff]
    refine ⟨?_, ?_, ?_⟩
    · intro r hr; rw [hprep_eq] at hr; injection hr with h; rw [← h, hqc_r]; exact Round.le_refl _
    · intro r hr; exact Round.lt_of_le_of_lt (hpc_le r hr) hv_lt
    · intro r hr; exact Round.lt_of_le_of_lt (hto_le r hr) hv_lt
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

/-- **Block agreement at equal round.** In any `SystemExecution`, if a lock `lq` and a
    certificate's `hq` are both backed by authentic prepare QCs and `lq.round = hq.round`, then
    `lq.block = hq.block` (the equality half of `hlock_dom`). -/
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

/-- **Single validator, lock reported in the timeout certificate.** As
    `prepare_vote_ok_if_lock_dominated`, with `hlock_dom` replaced by two facts about the verified
    timeout certificate `tc` (merged rule) whose high QC is `hq`: some vote in `tc` reports a QC at
    least as high as the lock, and an equal-round lock names `hq.block`. The first fact is what
    `tc_high_qc_dominates_reported` turns into `lq.round ≤ hq.round`. -/
theorem prepare_vote_ok_if_tc_reports_lock
    {c : Committee} {graph : QcGraph} {tc : TimeoutCertificate}
    {s : SafetyState} {p : Proposal} {hq : QcRef} {v : View}
    (hinv : SafetyInvariant s)
    (htc : verifyTimeoutCertificate c graph tc = .ok ())
    (htc_hq : tc.highQc = some hq)
    (hp_r : p.round = ⟨s.currentHeight, v + 1⟩)
    (hp_vqc : p.validQc = some hq)
    (hp_blk : p.block = hq.block)
    (hhq_phase : hq.phase = .prepare)
    (hhq_h : hq.round.height = s.currentHeight)
    (hhq_v : hq.round.view ≤ v)
    (hprep_le : ∀ r, s.highestPrepareRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hpc_le : ∀ r, s.highestPrecommitRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hto_le : ∀ r, s.highestTimeoutRound = some r → r ≤ ⟨s.currentHeight, v⟩)
    (hreported : ∀ lq, s.lockedQc = some lq →
      ∃ vt ∈ tc.votes, ∃ r, vt.highQc = some r ∧ qcRankLe lq r)
    (hsame_round : ∀ lq, s.lockedQc = some lq → lq.round = hq.round → lq.block = hq.block) :
    ∃ s', applyPrepareVote s p = .ok s' ∧ SafetyInvariant s' ∧
      s'.highestPrepareRound = some p.round := by
  apply prepare_vote_ok_if_lock_dominated hinv hp_r hp_vqc hp_blk hhq_phase hhq_h hhq_v
    hprep_le hpc_le hto_le
  intro lq hlq
  rcases hreported lq hlq with ⟨vt, hvt, r, hr, hle⟩
  have hdom : qcRankLe lq hq :=
    qcRankLe_trans hle (tc_high_qc_dominates_reported htc htc_hq vt hvt r hr)
  refine ⟨?_, hsame_round lq hlq⟩
  rcases hdom with hlt | ⟨heq, _⟩
  · exact Round.le_of_lt hlt
  · rw [heq]; exact Round.le_refl _

/-! ## General Timeout-QC Liveness Theorems -/

/-- **General timeout-QC liveness (`highestTimeoutQcFixed`):**
    In any `SystemExecution` (arbitrary `n, q, f` with `2 * q > n + f` and `|Byz| ≤ f`),
    whenever every QC reference reported by `votes` is backed by an authentic `Prepare` QC,
    the merged timeout-QC rule `highestTimeoutQcFixed` never refuses the vote set. -/
theorem highestTimeoutQcFixed_ok_of_authentic_prepare_qcs (exec : SystemExecution)
    {votes : List TimeoutVote}
    (hauth : ∀ r ∈ reportedQcs votes,
      ∃ qc, exec.AuthenticQC qc ∧ qc.toRef? = some r ∧ qc.phase = .prepare) :
    ∃ res, highestTimeoutQcFixed votes = .ok res := by
  apply highestTimeoutQcFixed_ok_of_single_block
  rintro ⟨x, hx, y, hy, _, hyx, hblk⟩
  rcases hauth x hx with ⟨qcX, hauthX, hrefX, hpX⟩
  rcases hauth y hy with ⟨qcY, hauthY, hrefY, hpY⟩
  have toF : ∀ (q : QC) (r : QcRef), q.toRef? = some r →
      q.round = r.round ∧ q.phase = r.phase ∧ q.block = some r.block := by
    intro q r h
    unfold QC.toRef? at h
    cases hb : q.block with
    | none => rw [hb] at h; cases h
    | some b =>
      rw [hb] at h; simp only [Option.map_some, Option.some.injEq] at h
      rw [← h]; exact ⟨rfl, rfl, rfl⟩
  have hX := toF qcX x hrefX
  have hY := toF qcY y hrefY
  exact hblk (same_view_prepare_qc_unique exec hauthY hauthX
    (hY.1.trans hyx.1) hX.1 hpY hpX hY.2.2 hX.2.2)

/-- **Protocol-level timeout-certificate liveness (`verifyTimeoutCertificate`):**
    In any `SystemExecution`, given a QC graph whose resolved certificates are authentic and
    any canonical quorum of verified timeout votes matching `(round, phase)`, there exists a
    `highQc` such that `verifyTimeoutCertificate` accepts the resulting timeout certificate. -/
theorem verifyTimeoutCertificate_ok_of_authentic_votes (exec : SystemExecution)
    {graph : QcGraph} {round : Round} {phase : Phase} {votes : List TimeoutVote} {certId : CertId}
    (hgraph : ∀ r qc, graph.resolveVerified r = .ok qc → exec.AuthenticQC qc)
    (hlen : votes.length ≥ exec.c.quorum)
    (hasc : isStrictlyAscending (votes.map (·.validator)) = true)
    (hvotes : ∀ vt ∈ votes,
      verifyTimeoutVote exec.c graph vt = .ok () ∧ vt.round = round ∧ vt.phase = phase) :
    ∃ highQc, verifyTimeoutCertificate exec.c graph
      { round := round, phase := phase, highQc := highQc, votes := votes, certId := certId } = .ok () := by
  have hreported_auth : ∀ r ∈ reportedQcs votes,
      ∃ qc, exec.AuthenticQC qc ∧ qc.toRef? = some r ∧ qc.phase = .prepare := by
    intro r hr
    rcases mem_reportedQcs.mp hr with ⟨vt, hvt_in, hvt_hq⟩
    have hvok := (hvotes vt hvt_in).1
    unfold verifyTimeoutVote at hvok
    simp only [bind, Except.bind, pure, Except.pure] at hvok
    split at hvok
    · cases hvok
    · split at hvok
      · cases hvok
      · rw [hvt_hq] at hvok
        dsimp only at hvok
        cases hres : graph.resolveVerified r with
        | error e => rw [hres] at hvok; cases hvok
        | ok cert =>
          rw [hres] at hvok
          dsimp only at hvok
          split at hvok
          · cases hvok
          · rename_i hcond
            have hphase : cert.phase = .prepare := by
              by_cases hp : cert.phase = .prepare
              · exact hp
              · exfalso; apply hcond; simp [bne_iff_ne.mpr hp]
            have href : cert.toRef? = some r := by
              unfold QcGraph.resolveVerified at hres
              cases hf : graph.find? (fun qc => qc.certId == r.certId) with
              | none => rw [hf] at hres; cases hres
              | some q =>
                rw [hf] at hres
                dsimp only at hres
                split at hres
                · rename_i hbeq
                  injection hres with hq
                  subst hq
                  exact beq_iff_eq.mp hbeq
                · cases hres
            exact ⟨cert, hgraph r cert hres, href, hphase⟩
  rcases highestTimeoutQcFixed_ok_of_authentic_prepare_qcs exec hreported_auth with ⟨highQc, hhigh⟩
  refine ⟨highQc, ?_⟩
  let tc : TimeoutCertificate :=
    { round := round, phase := phase, highQc := highQc, votes := votes, certId := certId }
  have hchk : ∀ vs : List TimeoutVote,
      (∀ vt ∈ vs, verifyTimeoutVote exec.c graph vt = .ok () ∧ vt.round = round ∧ vt.phase = phase) →
      checkTimeoutVotes exec.c graph tc vs = .ok () := by
    intro vs
    induction vs with
    | nil => intro _; rfl
    | cons v rest ih =>
      intro hvs
      rcases hvs v List.mem_cons_self with ⟨hvok, hvr, hvp⟩
      have hmem : v.validator ∈ exec.c.validators := by
        apply Classical.byContradiction
        intro h
        simp [verifyTimeoutVote, h, bind, Except.bind, pure, Except.pure] at hvok
        split at hvok <;> cases hvok
      simp only [checkTimeoutVotes, tc, hvr, hvp, hmem, ne_eq, not_true_eq_false,
        or_self, ↓reduceIte]
      exact ih (fun vt hvt => hvs vt (List.mem_cons_of_mem _ hvt))
  change verifyTimeoutCertificate exec.c graph tc = .ok ()
  unfold verifyTimeoutCertificate
  have hnot_lt : ¬ (tc.votes.length < exec.c.quorum) := Nat.not_lt.mpr hlen
  simp only [tc, hnot_lt, ↓reduceIte, hasc, Bool.not_true, Bool.false_eq_true]
  rw [hchk votes hvotes, hhigh]
  simp

end ConsensusV2
