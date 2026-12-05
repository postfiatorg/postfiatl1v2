import DebugShieldedPool

open DebugShieldedPool

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Debug Shielded Pool Formal Model Executable Checks ==="

  match mintNote PoolState.empty "pf_alice" "PFT" 100 with
  | some st1 =>
    assertTrue "mint sets unspentBalance to 100" (unspentBalance st1.nullifiers st1.notes == 100)
    match spendNote st1 0 "pf_bob" 40 with
    | some st2 =>
      assertTrue "partial spend conserves unspentBalance (100 = 40 + 60)"
        (unspentBalance st2.nullifiers st2.notes == 100)
      assertTrue "double-spend of note 0 rejected"
        (spendNote st2 0 "pf_carol" 10 == none)
      match spendNote st2 1 "pf_carol" 40 with
      | some st3 =>
        assertTrue "full spend (no change) conserves unspentBalance (100)"
          (unspentBalance st3.nullifiers st3.notes == 100)
        match migrateNote st3 2 "orchard-v1" with
        | some st4 =>
          assertTrue "migration drops unspentBalance by migrated note value (100 - 60 = 40)"
            (unspentBalance st4.nullifiers st4.notes == 40)
          assertTrue "duplicate migration rejected"
            (migrateNote st4 2 "orchard-v1" == none)
          assertTrue "migration to another pool rejected"
            (migrateNote st4 2 "other-pool" == none)
          assertTrue "spend after migration rejected"
            (spendNote st4 2 "pf_dave" 10 == none)
          assertTrue "same-pool migration rejected"
            (migrateNote st3 2 debugShieldedPoolId == none)
        | none => throw (IO.userError "[FAIL] expected valid migration to succeed")
      | none => throw (IO.userError "[FAIL] expected full spend to succeed")
    | none => throw (IO.userError "[FAIL] expected partial spend to succeed")
  | none => throw (IO.userError "[FAIL] expected mint to succeed")

  IO.println "=== ALL DEBUG SHIELDED POOL MODEL CHECKS PASSED ==="
