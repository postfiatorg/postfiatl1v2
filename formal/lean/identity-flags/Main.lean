import IdentityFlags

open IdentityFlags

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Identity Flags Formal Model Executable Checks ==="

  let base : OperatorEvalInput := {
    packetPresent := true
    roundVoided := false
    primaryBytes := some "hash_abc"
    secondaryBytes := some "hash_abc"
    modelClass := some .flag
    strictProfileNotMet := interimStrictProfileNotMet 0
    isIncumbent := false
  }
  assertTrue "admissible flag + D=true produces flag" (computeIdentityFlag base == .flag)
  assertTrue "SHADOW_ONLY never holds candidate" (!effectiveSeatHold .shadowOnly base)
  assertTrue "binding mode holds flagged non-incumbent" (effectiveSeatHold .binding base)
  assertTrue "binding mode never holds flagged incumbent"
    (!effectiveSeatHold .binding { base with isIncumbent := true })
  assertTrue "verified domain (sub-score 80) produces clear"
    (computeIdentityFlag { base with strictProfileNotMet := interimStrictProfileNotMet 80 } == .clear)
  assertTrue "divergent two-owner replay produces clear"
    (computeIdentityFlag { base with secondaryBytes := some "hash_xyz" } == .clear)
  assertTrue "missing packet produces clear"
    (computeIdentityFlag { base with packetPresent := false } == .clear)

  IO.println "=== ALL IDENTITY FLAGS MODEL CHECKS PASSED ==="
