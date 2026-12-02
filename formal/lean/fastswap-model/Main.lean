import FastSwapModel

open FastSwapModel

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat FastSwap Formal Model Executable Checks ==="

  assertTrue "n=4: f=1, q=3" (faultTolerance 4 == 1 && quorum 4 == 3)
  assertTrue "n=6: f=1, q=5" (faultTolerance 6 == 1 && quorum 6 == 5)
  assertTrue "n=7: f=2, q=5" (faultTolerance 7 == 2 && quorum 7 == 5)

  let v0 := HonestValidator.empty
  match honestPrepare v0 0 with
  | some v1 =>
    assertTrue "prepare reserves swap 0" (v1.reservation == some 0)
    assertTrue "second conflicting prepare rejected while reserved"
      ((honestPrepare v1 1).isNone)
    match honestCommit v1 0 .confirm with
    | some v2 =>
      assertTrue "conflicting cancel commit rejected after confirm lock"
        ((honestCommit v2 0 .cancel).isNone)
      match honestApply v2 0 .confirm with
      | some v3 =>
        assertTrue "confirm apply sets terminal=confirm and clears reservation"
          (v3.terminal 0 == .confirm && v3.reservation == none)
        assertTrue "cancel after confirm rejected"
          ((honestApply v3 0 .cancel).isNone)
        assertTrue "conflicting prepare after confirm rejected (#461 guard)"
          ((honestPrepare v3 1).isNone)
      | none => throw (IO.userError "[FAIL] expected confirm apply to succeed")
    | none => throw (IO.userError "[FAIL] expected confirm commit to succeed")
  | none => throw (IO.userError "[FAIL] expected initial prepare to succeed")

  match honestPrepare v0 1 with
  | some v1 =>
    match honestApply v1 1 .cancel with
    | some v2 =>
      assertTrue "cancel sets tombstone and releases reservation"
        (v2.tombstone 1 && v2.terminal 1 == .cancel && v2.reservation == none)
      assertTrue "confirm after cancel tombstone rejected"
        ((honestApply v2 1 .confirm).isNone)
    | none => throw (IO.userError "[FAIL] expected cancel apply to succeed")
  | none => throw (IO.userError "[FAIL] expected prepare swap 1 to succeed")

  IO.println "=== ALL FASTSWAP MODEL CHECKS PASSED ==="
