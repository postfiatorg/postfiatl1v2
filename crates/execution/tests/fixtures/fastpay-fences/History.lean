import FastPayV3.Attestation
import Lean.Data.Json

open FastPayV3 Lean

private def checked {α : Type} (r : Except OwnedTransferError α) : IO α :=
  match r with
  | .ok x => pure x
  | .error e => throw <| IO.userError (reprStr e)

private def refs (xs : List OwnedObjectRef) : Json :=
  toJson (xs.map fun x => [x.id, x.version])

private def record (f : VersionFenceV1) : IO Json := do
  let lock ← if f.lockId == orderA.lockId then pure "A"
    else if f.lockId == orderC.lockId then pure "C"
    else throw <| IO.userError "unknown lock"
  let decision ← match f.decision with
    | .confirmed o c => do
      unless o == orderDigest orderA && c == certificateDigest certA_subset1 &&
          f.certificate == some certA_subset1 do
        throw <| IO.userError "wrong confirmation evidence"
      pure "confirmed"
    | .cancelled => do
      unless f.certificate.isNone do throw <| IO.userError "unexpected cancellation certificate"
      pure "cancelled"
  return Json.mkObj [("lock", toJson lock), ("decision", toJson decision),
    ("transfer", toJson (f.operation == .transfer)), ("ordered", toJson (f.origin == .orderedRecovery)),
    ("epoch", toJson f.committeeEpoch), ("height", toJson f.decidedAtHeight),
    ("inputs", refs f.inputs), ("next", refs f.nextVersions)]

private def snapshot (s : LedgerState) : IO Json := do
  let some c := s.ownedObjects.find? (fun x => x.id == 43)
    | throw <| IO.userError "missing cancellation input"
  return Json.mkObj [("history", toJson (← s.fences.mapM record)), ("cVersion", toJson c.version)]

def main : IO Unit := do
  let (revealed, _) ← checked (recordRecoveryRevealFixed witnessLedger certA_subset1 witnessCtx 111)
  let req : RecoveryDecisionRequestV1 := { submittedAtHeight := 120, signedOrder := signedOrderA }
  let (confirmed, a) ← checked (executeRecoveryDecisionFixed revealed req witnessCtx 120)
  let (replayed, again) ← checked (executeRecoveryDecisionFixed confirmed
    { req with submittedAtHeight := 121 } witnessCtx 121)
  let (cancelled, c) ← checked (executeRecoveryDecisionFixed replayed
    { witnessCancelC with submittedAtHeight := 122 } witnessCtx 122)
  unless confirmed.fences == [a] && again == a && replayed == confirmed &&
      cancelled.fences == [a, c] do throw <| IO.userError "unexpected recovery history"
  IO.println (Json.mkObj [("confirm", ← snapshot confirmed), ("replay", ← snapshot replayed),
    ("cancel", ← snapshot cancelled)]).compress
