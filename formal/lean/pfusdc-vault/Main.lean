import PfUsdcVault

open PfUsdcVault

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat pfUSDC Vault Formal Model Executable Checks ==="

  assertTrue "zero owner rejected at init" (initVault 0 100 == none)
  match initVault 1 0 with
  | some st0 =>
    match depositV2 st0 101 500 42 777 500 with
    | some st1 =>
      assertTrue "deposit increases balance and totalDeposited to 500"
        (st1.vaultBalance == 500 && st1.totalDeposited == 500)
      assertTrue "duplicate depositId rejected"
        (depositV2 st1 101 500 42 777 500 == none)
      assertTrue "fee-on-transfer balance delta mismatch rejected"
        (depositV2 st1 102 500 42 777 499 == none)
      match withdrawWithProof st1 true 2 200 901 801 200 200 with
      | some st2 =>
        assertTrue "withdrawal updates balance to 300 and totalWithdrawn to 200"
          (st2.vaultBalance == 300 && st2.totalWithdrawn == 200)
        assertTrue "replaying withdrawalCommitment rejected"
          (withdrawWithProof st2 true 2 100 901 802 100 100 == none)
        assertTrue "replaying burnCommitment rejected"
          (withdrawWithProof st2 true 2 100 902 801 100 100 == none)
        match setPaused st2 1 true with
        | some stPaused =>
          assertTrue "paused vault blocks deposits"
            (depositV2 stPaused 103 10 42 777 10 == none)
          assertTrue "paused vault blocks withdrawals"
            (withdrawWithProof stPaused true 2 10 903 803 10 10 == none)
        | none => throw (IO.userError "[FAIL] expected owner setPaused to succeed")
      | none => throw (IO.userError "[FAIL] expected valid withdrawal to succeed")
    | none => throw (IO.userError "[FAIL] expected valid deposit to succeed")
  | none => throw (IO.userError "[FAIL] expected initVault to succeed")

  IO.println "=== ALL PFUSDC VAULT MODEL CHECKS PASSED ==="
