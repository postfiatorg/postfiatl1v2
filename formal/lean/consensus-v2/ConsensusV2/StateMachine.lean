import ConsensusV2.Types
import ConsensusV2.Quorum

/-!
# Consensus v2 Executable State Machine

Faithful executable Lean 4 model of:
- `crates/ordering_fast/src/consensus_v2.rs` (lines 430-1447)
- `crates/node/src/consensus_v2_finality.rs` (`consensus_v2_required_reproposal`)
- `crates/node/src/block_finality.rs` (`consensus_v2_proposer_view_spent`, commit `eb0981e71`)
- `crates/node/src/vote_locks.rs` (`reserve_block_proposal_vote_lock`, `validate_block_proposal_vote_lock`)
- `crates/node/src/transport_runtime.rs` (pre-fix vs post-`eb0981e71`/`f684e216a` proposer flow)
-/

namespace ConsensusV2

/-- Strictly ascending check on `List ValidatorId`, matching the canonical deduplication loop
    (`!seen.insert(v) || prior.is_some_and(|p| p >= v)`) in `verify_consensus_v2_qc`
    (`consensus_v2.rs:617-624`) and `verify_consensus_v2_timeout_certificate` (`755-762`). -/
def isStrictlyAscending : List ValidatorId → Bool
  | [] => true
  | [_] => true
  | a :: b :: rest => decide (a < b) && isStrictlyAscending (b :: rest)

theorem isStrictlyAscending_tail {a : ValidatorId} {l : List ValidatorId}
    (h : isStrictlyAscending (a :: l) = true) : isStrictlyAscending l = true := by
  cases l with
  | nil => rfl
  | cons b rest =>
    simp only [isStrictlyAscending, Bool.and_eq_true] at h
    exact h.2

theorem isStrictlyAscending_lt_of_mem {a x : ValidatorId} {l : List ValidatorId}
    (h : isStrictlyAscending (a :: l) = true) (hx : x ∈ l) : a < x := by
  induction l generalizing a with
  | nil => cases hx
  | cons b rest ih =>
    simp only [isStrictlyAscending, Bool.and_eq_true, decide_eq_true_eq] at h
    simp only [List.mem_cons] at hx
    rcases hx with rfl | hrest
    · exact h.1
    · exact Nat.lt_trans h.1 (ih h.2 hrest)

theorem nodup_of_isStrictlyAscending {l : List ValidatorId}
    (h : isStrictlyAscending l = true) : l.Nodup := by
  induction l with
  | nil => simp
  | cons a rest ih =>
    rw [List.nodup_cons]
    refine ⟨?_, ih (isStrictlyAscending_tail h)⟩
    intro hmem
    exact Nat.lt_irrefl a (isStrictlyAscending_lt_of_mem h hmem)

/-- Matches `ConsensusV2QcGraph` (`consensus_v2.rs:113-166`). -/
abbrev QcGraph := List QC

/-- Matches `ConsensusV2QcGraph::resolve_verified` (`consensus_v2.rs:139-165`). -/
def QcGraph.resolveVerified (graph : QcGraph) (ref : QcRef) : Except String QC :=
  match graph.find? (fun qc => qc.certId == ref.certId) with
  | none => .error "consensus v2 QC reference is unresolved"
  | some qc =>
    if qc.toRef? == some ref then
      .ok qc
    else
      .error "consensus v2 QC reference does not match resolved certificate"

/-- Recursive vote checker for `verifyQC` (cleanly provable by list induction). -/
def checkQcVotes (c : Committee) (qc : QC) : List Vote → Except String Unit
  | [] => .ok ()
  | v :: rest =>
    if v.round != qc.round || v.phase != qc.phase || v.block != qc.block then
      .error "consensus v2 QC vote target mismatch"
    else if !(v.validator ∈ c.validators) then
      .error "consensus v2 signer is not in the committee"
    else
      checkQcVotes c qc rest

/-- Matches `verify_consensus_v2_qc` (`consensus_v2.rs:590-630`). -/
def verifyQC (c : Committee) (qc : QC) : Except String Unit :=
  if qc.round.height == 0 then
    .error "consensus v2 QC height must be nonzero"
  else if qc.votes.length < c.quorum then
    .error "consensus v2 QC committee mismatch"
  else if !isStrictlyAscending (qc.votes.map (·.validator)) then
    .error "consensus v2 QC votes are duplicate or noncanonical"
  else
    checkQcVotes c qc qc.votes

/-- Matches `highest_timeout_qc` (`consensus_v2.rs:1428-1447`) **EXACTLY** (including line 1438:
    `qc_rank(reference) == qc_rank(current) && reference != current`). -/
def highestTimeoutQc (votes : List TimeoutVote) : Except String (Option QcRef) := do
  let mut highest : Option QcRef := none
  for vote in votes do
    match vote.highQc with
    | none => pure ()
    | some ref =>
      match highest with
      | none => highest := some ref
      | some cur =>
        if qcRankLt cur ref then
          highest := some ref
        else if qcRankEq cur ref && ref != cur then
          throw "consensus v2 timeout votes contain conflicting QCs at one numeric rank"
        else
          pure ()
  pure highest

/-- Fixed `highestTimeoutQc`:
    1. Order-independent across votes.
    2. Only rejects genuine equivocation (`ref.block != cur.block`) at the same rank;
       when two valid QCs certify the exact same `(round, phase, block)` with different
       signer subsets (`certId`), deterministically selects the minimum `certId`. -/
def highestTimeoutQcFixed (votes : List TimeoutVote) : Except String (Option QcRef) := do
  let refs := votes.filterMap (·.highQc)
  let maxRef? := refs.foldl (fun acc ref =>
    match acc with
    | none => some ref
    | some cur =>
      if qcRankLt cur ref then some ref
      else if qcRankEq cur ref && ref.certId < cur.certId then some ref
      else some cur) none
  match maxRef? with
  | none => pure none
  | some best =>
    for ref in refs do
      if qcRankEq ref best && ref.block != best.block then
        throw "consensus v2 timeout votes contain conflicting blocks at highest numeric rank"
    pure (some best)

/-- Matches `verify_consensus_v2_timeout_vote` (`consensus_v2.rs:697-728`). -/
def verifyTimeoutVote (c : Committee) (graph : QcGraph) (vote : TimeoutVote) : Except String Unit := do
  if vote.round.height == 0 then
    throw "consensus v2 timeout height must be nonzero"
  if !(vote.validator ∈ c.validators) then
    throw "consensus v2 signer is not in the committee"
  match vote.highQc with
  | none => pure ()
  | some hq =>
    let cert ← graph.resolveVerified hq
    if cert.phase != .prepare || hq.round.height != vote.round.height || hq.round.view > vote.round.view then
      throw "consensus v2 timeout high QC target mismatch"
    pure ()

/-- Matches `verify_consensus_v2_timeout_certificate` (`consensus_v2.rs:730-774`). -/
def verifyTimeoutCertificate (c : Committee) (graph : QcGraph) (tc : TimeoutCertificate) :
    Except String Unit := do
  if tc.votes.length < c.quorum then
    throw "consensus v2 TC committee mismatch"
  let signers := tc.votes.map (·.validator)
  if !isStrictlyAscending signers then
    throw "consensus v2 TC votes are duplicate or noncanonical"
  for v in tc.votes do
    verifyTimeoutVote c graph v
    if v.round != tc.round || v.phase != tc.phase then
      throw "consensus v2 TC vote target mismatch"
  let expected ← highestTimeoutQc tc.votes
  if tc.highQc != expected then
    throw "consensus v2 TC high QC is not the highest verified typed QC"
  pure ()

/-- Matches `verify_consensus_v2_proposal` (`consensus_v2.rs:430-515`). -/
def verifyProposal (c : Committee) (graph : QcGraph) (proposal : Proposal)
    (tc? : Option TimeoutCertificate) : Except String Unit :=
  if proposal.round.height == 0 then
    .error "consensus v2 proposal height must be nonzero"
  else
    match c.leaderForView? proposal.round.height proposal.round.view with
    | none => .error "validator set must be nonempty"
    | some expectedProposer =>
      if proposal.proposer != expectedProposer then
        .error "consensus v2 proposal leader mismatch"
      else if proposal.round.view == 0 then
        if tc?.isSome || proposal.tcId.isSome then
          .error "consensus v2 view-zero proposal must not carry timeout evidence"
        else if proposal.validQc.isSome then
          .error "consensus v2 view-zero proposal must not carry a valid-round QC"
        else
          .ok ()
      else
        match tc? with
        | none => .error "consensus v2 nonzero-view proposal requires timeout certificate"
        | some tc =>
          match verifyTimeoutCertificate c graph tc with
          | .error e => .error e
          | .ok () =>
            if tc.round.height != proposal.round.height
                || tc.round.view + 1 != proposal.round.view
                || tc.phase != .precommit
                || proposal.tcId != some tc.certId then
              .error "consensus v2 proposal timeout certificate target mismatch"
            else if proposal.validQc != tc.highQc then
              .error "consensus v2 proposal valid QC does not match timeout high QC"
            else
              match proposal.validQc with
              | none => .ok ()
              | some vqc =>
                match graph.resolveVerified vqc with
                | .error e => .error e
                | .ok cert =>
                  if cert.phase != .prepare
                      || cert.round.height != proposal.round.height
                      || decide (cert.round.view ≥ proposal.round.view)
                      || cert.block != some proposal.block then
                    .error "consensus v2 proposal valid QC is not a prior prepare QC for its block"
                  else
                    .ok ()

/-- Matches `initial_consensus_v2_safety_state` (`consensus_v2.rs:776-798`). -/
def initialSafetyState (height : Height) : Except String SafetyState :=
  if height == 0 then
    .error "consensus v2 safety height must be nonzero"
  else
    .ok {
      currentHeight := height
      highestPrepareRound := none
      highestPrecommitRound := none
      highestTimeoutRound := none
      lockedQc := none
      highQc := none
    }

/-- Matches `validate_safety_state` (`consensus_v2.rs:1176-1189`). -/
def validateSafetyState (s : SafetyState) : Except String Unit :=
  if s.currentHeight == 0 then
    .error "consensus v2 safety-state height must be nonzero"
  else
    .ok ()

/-- Matches `require_consensus_v2_monotone_round` (`consensus_v2.rs:1156-1174`):
    rejects iff ANY persisted round is STRICTLY GREATER than `round`. -/
def requireMonotoneRound (s : SafetyState) (round : Round) : Except String Unit :=
  let regresses (opt : Option Round) : Bool :=
    match opt with
    | none => false
    | some r => decide (round < r)
  if regresses s.highestPrepareRound
      || regresses s.highestPrecommitRound
      || regresses s.highestTimeoutRound then
    .error "consensus v2 signing would regress the durable cross-phase round"
  else
    .ok ()

/-- Helper matching `next.high_qc.is_none_or(|current| qc_rank(reference) > qc_rank(current))`. -/
def updateHighQc (cur : Option QcRef) (ref : QcRef) : Option QcRef :=
  match cur with
  | none => some ref
  | some c => if qcRankLt c ref then some ref else some c

/-- Matches `authorize_consensus_v2_timeout_vote` (`consensus_v2.rs:802-847`). -/
def authorizeTimeoutVote (s : SafetyState) (graph : QcGraph) (round : Round)
    (highQc? : Option QcRef) : Except String SafetyState :=
  match validateSafetyState s with
  | .error e => .error e
  | .ok () =>
    if round.height != s.currentHeight then
      .error "consensus v2 timeout vote would violate durable round monotonicity"
    else if s.highestTimeoutRound.any (fun highest => decide (round ≤ highest)) then
      .error "consensus v2 timeout vote would violate durable round monotonicity"
    else
      match requireMonotoneRound s round with
      | .error e => .error e
      | .ok () =>
        match highQc? with
        | none =>
          .ok { s with highestTimeoutRound := some round }
        | some ref =>
          if ref.round.height != round.height
              || decide (ref.round.view > round.view)
              || ref.phase != .prepare then
            .error "consensus v2 timeout high QC is not a prior prepare QC at this height"
          else
            match graph.resolveVerified ref with
            | .error e => .error e
            | .ok _ =>
              .ok { s with
                highestTimeoutRound := some round
                highQc := updateHighQc s.highQc ref
              }

/-- Matches `apply_consensus_v2_prepare_vote_to_safety` (`consensus_v2.rs:861-906`). -/
def applyPrepareVote (s : SafetyState) (proposal : Proposal) : Except String SafetyState :=
  match validateSafetyState s with
  | .error e => .error e
  | .ok () =>
    if proposal.round.height != s.currentHeight then
      .error "consensus v2 prepare vote would violate durable round monotonicity"
    else if s.highestPrepareRound.any (fun r => decide (proposal.round ≤ r)) then
      .error "consensus v2 prepare vote would violate durable round monotonicity"
    else
      match requireMonotoneRound s proposal.round with
      | .error e => .error e
      | .ok () =>
        let lockOk : Bool :=
          match s.lockedQc with
          | none => true
          | some locked =>
            let unlocks := match proposal.validQc with
              | none => false
              | some vqc =>
                decide (locked.round < vqc.round) && (vqc.phase == .prepare) && (vqc.block == proposal.block)
            (proposal.block == locked.block) || unlocks
        if !lockOk then
          .error "consensus v2 prepare vote conflicts with durable lock"
        else
          let nextHighQc := match proposal.validQc with
            | none => s.highQc
            | some vqc => updateHighQc s.highQc vqc
          .ok { s with
            highestPrepareRound := some proposal.round
            highQc := nextHighQc
          }

/-- Matches `authorize_consensus_v2_prepare_vote` (`consensus_v2.rs:849-859`). -/
def authorizePrepareVote (s : SafetyState) (c : Committee) (graph : QcGraph)
    (proposal : Proposal) (tc? : Option TimeoutCertificate) : Except String SafetyState :=
  match verifyProposal c graph proposal tc? with
  | .error e => .error e
  | .ok () => applyPrepareVote s proposal

/-- Matches `apply_consensus_v2_precommit_vote_to_safety` (`consensus_v2.rs:918-962`). -/
def applyPrecommitVote (s : SafetyState) (prepareQc : QC) : Except String SafetyState :=
  match validateSafetyState s with
  | .error e => .error e
  | .ok () =>
    if prepareQc.round.height != s.currentHeight
        || prepareQc.phase != .prepare
        || prepareQc.block.isNone then
      .error "consensus v2 precommit vote is not authorized by a newer non-nil prepare QC"
    else if s.highestPrecommitRound.any (fun r => decide (prepareQc.round ≤ r)) then
      .error "consensus v2 precommit vote is not authorized by a newer non-nil prepare QC"
    else
      match requireMonotoneRound s prepareQc.round with
      | .error e => .error e
      | .ok () =>
        match prepareQc.toRef? with
        | none => .error "nil consensus v2 QC has no block reference"
        | some ref =>
          let lockRegresses : Bool :=
            match s.lockedQc with
            | none => false
            | some locked =>
              decide (ref.round < locked.round)
              || (ref.round == locked.round && ref.block != locked.block)
          if lockRegresses then
            .error "consensus v2 precommit would regress or conflict with durable lock"
          else
            .ok { s with
              highestPrecommitRound := some prepareQc.round
              lockedQc := some ref
              highQc := updateHighQc s.highQc ref
            }

/-- Matches `authorize_consensus_v2_precommit_vote` (`consensus_v2.rs:908-916`). -/
def authorizePrecommitVote (s : SafetyState) (c : Committee) (prepareQc : QC) :
    Except String SafetyState :=
  match verifyQC c prepareQc with
  | .error e => .error e
  | .ok () => applyPrecommitVote s prepareQc

/-- Strict-timeout variant of `applyPrecommitVote`: rejects signing `Precommit` at a round
    that this validator has already timed out (`highestTimeoutRound ≥ round`). -/
def applyPrecommitVoteStrict (s : SafetyState) (prepareQc : QC) : Except String SafetyState :=
  if s.highestTimeoutRound.any (fun r => decide (prepareQc.round ≤ r)) then
    .error "consensus v2 precommit rejected after timeout at same or higher round"
  else
    applyPrecommitVote s prepareQc

/-- Strict-timeout variant of `applyPrepareVote`: rejects signing `Prepare` at a round
    that this validator has already timed out (`highestTimeoutRound ≥ round`). -/
def applyPrepareVoteStrict (s : SafetyState) (proposal : Proposal) : Except String SafetyState :=
  if s.highestTimeoutRound.any (fun r => decide (proposal.round ≤ r)) then
    .error "consensus v2 prepare rejected after timeout at same or higher round"
  else
    applyPrepareVote s proposal

/-- Matches `consensus_v2_commit_from_precommit_qc` (`consensus_v2.rs:964-979`). -/
def commitFromPrecommitQC (c : Committee) (qc : QC) : Except String BlockId := do
  verifyQC c qc
  if qc.phase != .precommit then
    throw "consensus v2 commit requires a precommit QC"
  match qc.block with
  | some b => pure b
  | none => throw "nil precommit QC cannot commit a block"

/-- Matches `verify_consensus_v2_commit` (`consensus_v2.rs:981-1033`). -/
def verifyCommit (c : Committee) (priorGraph : QcGraph) (commit : Commit) :
    Except String BlockId := do
  if commit.priorQcs.length > c.validators.length then
    throw "consensus v2 commit contains excessive prior QC ancestry"
  let mut commitQcs := priorGraph
  let mut seenIds : List CertId := []
  for cert in commit.priorQcs do
    if cert.round.height != commit.proposal.round.height
        || decide (commit.proposal.round ≤ cert.round)
        || cert.phase != .prepare
        || cert.certId ∈ seenIds then
      throw "consensus v2 commit prior QC ancestry is duplicate or out of scope"
    verifyQC c cert
    seenIds := cert.certId :: seenIds
    commitQcs := cert :: commitQcs
  verifyProposal c commitQcs commit.proposal commit.tc
  verifyQC c commit.prepareQc
  verifyQC c commit.precommitQc
  if commit.prepareQc.round != commit.proposal.round
      || commit.prepareQc.phase != .prepare
      || commit.prepareQc.block != some commit.proposal.block
      || commit.precommitQc.round != commit.proposal.round
      || commit.precommitQc.phase != .precommit
      || commit.precommitQc.block != some commit.proposal.block then
    throw "consensus v2 commit phases do not certify the proposal"
  commitFromPrecommitQC c commit.precommitQc

/-! ## Vote-Lock & Pre-Signing Proposer Guards (`vote_locks.rs`, `eb0981e71`, `f684e216a`) -/

/-- Matches `reserve_block_proposal_vote_lock` + `validate_block_proposal_vote_lock`
    (`crates/node/src/vote_locks.rs:109-160, 631-672`) in consensus v2 mode
    (one proposal hash per `(height, view, validator)`). -/
def reserveVoteLock (locks : VoteLockStore) (h : Height) (v : View) (val : ValidatorId)
    (propHash : ProposalHash) : Except String VoteLockStore :=
  match locks.lookup h v val with
  | none => .ok ((h, v, val, propHash) :: locks)
  | some existing =>
    if existing == propHash then
      .ok locks
    else
      .error "conflicting block proposal vote already recorded"

/-- Matches `consensus_v2_proposer_view_spent` (`crates/node/src/block_finality.rs:4453-4507`,
    commit `eb0981e71`). Read-only check run BEFORE signing anything. -/
def proposerViewSpent (locks : VoteLockStore) (safety : SafetyState)
    (round : Round) (proposer : ValidatorId) (propHash : ProposalHash) : Option String :=
  let recorded := locks.lookup round.height round.view proposer
  let signedAtOrAbove (opt : Option Round) : Bool :=
    match opt with
    | none => false
    | some r => decide (round ≤ r)
  let anySigned :=
    signedAtOrAbove safety.highestPrepareRound
    || signedAtOrAbove safety.highestPrecommitRound
    || signedAtOrAbove safety.highestTimeoutRound
  match recorded with
  | some recHash =>
    if recHash != propHash then
      some "consensus v2 view spent: proposer already signed another proposal"
    else if anySigned then
      some "consensus v2 view spent: proposer already signed a vote at or above this round"
    else
      none
  | none =>
    if anySigned then
      some "consensus v2 view spent: proposer already signed a vote at or above this round"
    else
      none

/-- Matches `consensus_v2_required_reproposal` (`crates/node/src/consensus_v2_finality.rs:92-117`,
    commit `f684e216a`). Read-only check run BEFORE signing anything. -/
def requiredReproposal (block : BlockId) (tc? : Option TimeoutCertificate) : Option String :=
  match tc?.bind (·.highQc) with
  | none => none
  | some highQc =>
    if block == highQc.block then
      none
    else
      some "consensus v2 view must re-propose"

/-- Pre-fix proposer pipeline (before commits `eb0981e71` & `f684e216a`):
    1. Reserves `BlockProposalVoteLock` (signs legacy proposal) FIRST!
    2. THEN validates the consensus v2 proposal against the timeout certificate.
    Returns `(updatedLocks, result)` so callers can observe lock mutation even on failure. -/
def proposeUnfixed (c : Committee) (graph : QcGraph) (locks : VoteLockStore)
    (proposal : Proposal) (propHash : ProposalHash) (tc? : Option TimeoutCertificate) :
    VoteLockStore × Except String Proposal :=
  match reserveVoteLock locks proposal.round.height proposal.round.view proposal.proposer propHash with
  | .error e => (locks, .error e)
  | .ok locks' =>
    match verifyProposal c graph proposal tc? with
    | .error e => (locks', .error e)
    | .ok () => (locks', .ok proposal)

/-- Post-fix proposer pipeline (commits `eb0981e71` + `f684e216a`, `transport_runtime.rs:3769-3810`):
    1. Read-only `proposerViewSpent` check BEFORE signing.
    2. Read-only `requiredReproposal` check BEFORE signing.
    3. Only then reserves `BlockProposalVoteLock` and verifies consensus v2 proposal. -/
def proposeFixed (c : Committee) (graph : QcGraph) (locks : VoteLockStore) (safety : SafetyState)
    (proposal : Proposal) (propHash : ProposalHash) (tc? : Option TimeoutCertificate) :
    VoteLockStore × Except String Proposal :=
  match proposerViewSpent locks safety proposal.round proposal.proposer propHash with
  | some msg => (locks, .error msg)
  | none =>
    match requiredReproposal proposal.block tc? with
    | some msg => (locks, .error msg)
    | none =>
      match reserveVoteLock locks proposal.round.height proposal.round.view proposal.proposer propHash with
      | .error e => (locks, .error e)
      | .ok locks' =>
        match verifyProposal c graph proposal tc? with
        | .error e => (locks', .error e)
        | .ok () => (locks', .ok proposal)

end ConsensusV2
