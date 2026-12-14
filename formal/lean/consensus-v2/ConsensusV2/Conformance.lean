import ConsensusV2.CompactVotes

/-!
Executable differential oracle for the node integration test. One height, four validators,
two distinct block references, one prepare QC. The committee and signatures are checked
by Rust. The IDs below name those verified inputs. No Rust decision or post-state is
used to compute a subsequent step.

The lone-lock case in docs/architecture/finality.md distinguishes permission
to prepare a new block from a lock reset. The trace compares the recovered
lock as well as the vote decision so a successful Prepare alone cannot pass.
-/
namespace ConsensusV2.Conformance

def committee := Committee.mkBft [0, 1, 2, 3]

def prepared : QC :=
  ⟨⟨1, 0⟩, .prepare, some 1,
    [0, 1, 2].map fun i => ⟨⟨1, 0⟩, .prepare, some 1, i⟩, 1⟩

-- The other three validators timed out without seeing the local lock.
def evidence : TimeoutCertificate :=
  ⟨⟨1, 0⟩, .precommit, none,
    [1, 2, 3].map fun i => ⟨⟨1, 0⟩, .precommit, none, i⟩, 2⟩

structure Mark where
  view : View
  block : BlockId
  deriving DecidableEq

structure Durable where
  safety : SafetyState
  prepare : Option Mark := none
  precommit : Option Mark := none
  timeout : Option Mark := none
  stored : List TimeoutVote := []

inductive Action where
  | prepare (view : View) (block : BlockId)
  | guardPrepare (view : View) (block : BlockId)
  | compactQC (activation : Height)
  | precommit
  | timeout (view : View) (signerDown : Bool)
  | restart

def graph (d : Durable) : QcGraph := if d.safety.lockedQc.isSome then [prepared] else []

-- The socket signer allows an exact retry even after a later phase in this view.
-- Node authorization, in contrast, consumes the slot before asking the signer.
def guardPrepare (d : Durable) (m : Mark) : String × Durable :=
  let old := d.prepare.any (·.view == m.view)
  if d.prepare.any (·.view > m.view) ||
      [d.precommit, d.timeout].any (·.any fun x => x.view > m.view || (x.view == m.view && !old)) then
    ("stale", d)
  else if old && d.prepare != some m then ("double", d)
  else ("signed", { d with prepare := some m })

theorem guard_never_replaces_conflict (d : Durable) (m n : Mark)
    (h : d.prepare = some m) (hv : m.view = n.view) (hne : m ≠ n) :
    (guardPrepare d n).2 = d ∧ (guardPrepare d n).1 ≠ "signed" := by
  simp [guardPrepare, h, hv, hne]
  split <;> simp

def timeoutOnce (d : Durable) (v : View) (down : Bool) : String × Durable :=
  let r : Round := ⟨1, v⟩
  match d.stored.find? (·.round == r) with
  | some vote =>
    match verifyTimeoutVote committee (graph d) vote with
    | .ok _ => ("replay", d)
    | .error e => (e, d)
  | none =>
    match authorizeTimeoutVote d.safety (graph d) r d.safety.highQc with
    | .error e => (e, d)
    | .ok s =>
      let marked := { d with safety := s }
      if down then ("unreachable", marked)
      else
        let vote : TimeoutVote := ⟨r, .precommit, s.highQc, 0⟩
        ("signed", { marked with timeout := some ⟨v, (s.highQc.map (·.block)).getD 0⟩,
                                 stored := vote :: d.stored })

theorem mark_without_file_refuses_retry (d : Durable) (v : View)
    (h : d.safety.highestTimeoutRound = some ⟨1, v⟩)
    (empty : d.stored.find? (·.round == ⟨1, v⟩) = none) :
    (timeoutOnce d v false).2 = d ∧ (timeoutOnce d v false).1 ≠ "signed" := by
  by_cases hz : d.safety.currentHeight = 0 <;>
    cases hr : reportsPrecommit d.safety d.safety.highQc <;>
    simp [timeoutOnce, empty, authorizeTimeoutVote, validateSafetyState, h, hz, hr, Round.le_refl]

def step (d : Durable) : Action → String × Durable
  | .restart => ("reopened", d)
  | .guardPrepare v b => guardPrepare d ⟨v, b⟩
  | .prepare v b =>
    let tc := if v == 0 then none else some evidence
    let proposal : Proposal := ⟨⟨1, v⟩, b, none, tc.map (·.certId), (1 + v) % 4⟩
    match authorizePrepareVote d.safety committee (graph d) proposal tc with
    | .error e => (e, d)
    | .ok s => guardPrepare { d with safety := s } ⟨v, b⟩
  | .compactQC activation =>
    -- Abstract the verified committee root and signature bytes, keeping lengths and slots.
    let cc : CompactCommittee := ⟨committee, List.replicate 48 7, .mlDsa65, some activation⟩
    let set : CompactVoteSet := ⟨.prepare, cc.committeeRoot, committee.validators.length,
      prepared.votes.map fun v => ⟨v.validator, .mlDsa65, List.replicate 3309 42⟩⟩
    match verifyHeightGatedQC cc (.ofCompact prepared set) with
    | .ok _ => ("verified", d)
    | .error e => (e, d)
  | .precommit =>
    match authorizePrecommitVote d.safety committee prepared with
    | .error e => (e, d)
    | .ok s => ("signed", { d with safety := s, precommit := some ⟨0, 1⟩ })
  | .timeout v down => timeoutOnce d v down

def actions : List Action :=
  [.prepare 0 1, .prepare 0 2, .restart, .guardPrepare 0 2, .guardPrepare 0 1,
   .compactQC 1, .compactQC 2, .precommit, .restart, .precommit, .timeout 0 false, .restart, .timeout 0 false,
   .prepare 1 2, .prepare 1 1, .guardPrepare 0 1, .timeout 1 true, .restart, .timeout 1 false,
   .timeout 0 false]

def actionText : Action → String
  | .prepare v b => s!"prepare {v} {b}"
  | .guardPrepare v b => s!"guard {v} {b}"
  | .compactQC activation => s!"compact-qc {activation}"
  | .precommit => "precommit 0 1"
  | .timeout v down => s!"timeout {v} {down}"
  | .restart => "restart"

def field {α : Type} (f : α → String) (x : Option α) := (x.map f).getD "-"

def stateText (d : Durable) : String :=
  let s := d.safety
  let view := field (fun (r : Round) => toString r.view)
  let ref := field (fun (q : QcRef) => s!"{q.round.view}.{q.block}")
  let mark := field (fun (m : Mark) => s!"{m.view}.{m.block}")
  String.intercalate "," [view s.highestPrepareRound, view s.highestPrecommitRound,
    view s.highestTimeoutRound, ref s.lockedQc, ref s.highQc, mark d.prepare,
    mark d.precommit, mark d.timeout,
    String.intercalate "+" (d.stored.map fun t => s!"{t.round.view}:{ref t.highQc}")]

def rows (d : Durable) : List Action → List String
  | [] => []
  | a :: tail =>
    let (result, next) := step d a
    s!"{stateText d}|{actionText a}|{result}|{stateText next}" :: rows next tail

-- The wire fixtures use opaque, fixed-length signatures. Compare every byte, then
-- distinguish decoder rejection from a structurally valid set failing slot checks.
def codecRow (v2 root : Bool) (size : Nat) (fault : String) : String :=
  let set : CompactVoteSet := ⟨.prepare, List.replicate 48 7, size,
    [⟨0, .mlDsa65, List.replicate 3309 42⟩]⟩
  let cap := if v2 then v2CommitteeCap root else compactVoteSetMaxCommittee
  let encoded := if v2 then set.encodeV2 root else set.encode.toOption
  -- Construct over-cap inputs from the unrestricted V1 body.
  let legacy := set.encode.toOption.getD []
  let wire := encoded.getD (2 :: 1 :: legacy.drop 1)
  let bytes := match fault with
    | "profile" => wire.set 1 9
    | "version" => wire.set 0 3
    | "position" => wire.set 56 1
    | "root" => wire.set 3 8
    | "short" => wire.dropLast
    | "extra" => wire ++ [0]
    | _ => wire
  let decoded := if v2 then CompactVoteSet.decodeV2 root bytes
                 else (CompactVoteSet.decode bytes).toOption
  let result := match decoded with
    | none => "decode-error"
    | some s =>
      if (s.checkSlot .prepare set.committeeRoot (List.range size)).isOk then "ok" else "slot-error"
  let version := if v2 then 2 else 1
  let body := String.intercalate "," (bytes.map (toString ·.toNat))
  s!"-|codec {v2} {root} {size} {fault} {body}|{version}:{cap}:{encoded.isSome}:{result}|-"

def codecRows : List String :=
  [codecRow false false 1 "ok", codecRow false true 65 "ok",
   codecRow true false 64 "ok", codecRow true false 65 "ok",
   codecRow true true 35 "ok", codecRow true true 36 "ok"] ++
  ["ok", "profile", "version", "position", "root", "short", "extra"].map (codecRow true true 1)

def expected : List String :=
  match initialSafetyState 1 with
  | .error _ => []
  | .ok s => rows { safety := s } actions ++ codecRows

def accepts (input : List String) : Bool := !input.isEmpty && input == expected

theorem accepted_trace_exact (input : List String) (h : accepts input = true) :
    input = expected := by
  simp [accepts] at h
  exact h.2

def checkFile (path : String) : IO Unit := do
  let input ← IO.FS.lines path
  unless accepts input.toList do
    for i in [:min input.size expected.length] do
      if input[i]! != expected[i]! then
        throw (IO.userError s!"trace mismatch at row {i+1}: expected {(expected[i]!).take 240}, got {input[i]!.take 240}")
    throw (IO.userError s!"trace length mismatch: expected {expected.length}, got {input.size}")
  IO.println s!"matched {input.size} transitions"

end ConsensusV2.Conformance
