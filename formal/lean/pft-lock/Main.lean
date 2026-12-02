import PftLock

open PftLock

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat PFTLockV1 Formal Model Executable Checks ==="

  assertTrue "minLock < PFTL_ACCOUNT_RESERVE (10) rejected" (initLock 9 1000 0 == none)
  match initLock 10 1000 0 with
  | some st0 =>
    assertTrue "lock below minLock rejected" (lockTokens st0 1 5 42 99 5 == none)
    assertTrue "lock above maxLock rejected" (lockTokens st0 1 1001 42 99 1001 == none)
    match lockTokens st0 1 250 42 99 250 with
    | some (n0, st1) =>
      assertTrue "first lock assigns nonce 0 and updates totalLocked=250"
        (n0 == 0 && st1.nextNonce == 1 && st1.totalLocked == 250 && st1.tokenBalance == 250)
      let stExtra := plainTransferIn st1 50
      assertTrue "release above totalLocked (260 > 250) rejected even with extra balance"
        (releaseTokens stExtra true 2 260 701 801 260 260 == none)
      match releaseTokens stExtra true 2 100 701 801 100 100 with
      | some st2 =>
        assertTrue "valid release leaves totalReleased=100 and tokenBalance=200"
          (st2.totalReleased == 100 && st2.tokenBalance == 200)
        assertTrue "withdrawalCommitment replay rejected"
          (releaseTokens st2 true 2 50 701 802 50 50 == none)
        assertTrue "burnCommitment replay rejected"
          (releaseTokens st2 true 2 50 702 801 50 50 == none)
      | none => throw (IO.userError "[FAIL] expected valid release to succeed")
    | none => throw (IO.userError "[FAIL] expected valid lock to succeed")
  | none => throw (IO.userError "[FAIL] expected initLock to succeed")

  IO.println "=== ALL PFT LOCK MODEL CHECKS PASSED ==="
