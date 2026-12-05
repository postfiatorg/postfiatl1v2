import WethVault

open WethVault

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat WETHBridgeVaultL1 Formal Model Executable Checks ==="

  assertTrue "zero owner rejected" (initWethVault 0 0 == none)
  match initWethVault 1 0 with
  | some st0 =>
    let amt : Nat := 500000000 -- 0.5 ETH in 9-decimal pfETH atoms
    let wei : Nat := amt * wethWeiPerPfethAtom
    assertTrue "mismatched WETH wei delta rejected"
      (depositAtoms st0 101 amt 42 777 (wei - 1) == none)
    match depositAtoms st0 101 amt 42 777 wei with
    | some st1 =>
      assertTrue "deposit records 0.5 ETH obligations and 5e17 wei balance"
        (st1.totalObligations == amt && st1.wethBalance == wei)
      assertTrue "duplicate depositId rejected"
        (depositAtoms st1 101 amt 42 777 wei == none)
      let wAmt : Nat := 200000000
      let wWei : Nat := wAmt * wethWeiPerPfethAtom
      assertTrue "withdrawal above totalObligations rejected"
        (withdrawAtoms st1 true 2 (amt + 1) 901 801 ((amt + 1) * wethWeiPerPfethAtom) ((amt + 1) * wethWeiPerPfethAtom) == none)
      match withdrawAtoms st1 true 2 wAmt 901 801 wWei wWei with
      | some st2 =>
        assertTrue "withdrawal updates obligations and WETH balance by exact 1e9 scaling"
          (st2.totalObligations == 300000000 && st2.wethBalance == 300000000 * wethWeiPerPfethAtom)
        assertTrue "withdrawalCommitment replay rejected"
          (withdrawAtoms st2 true 2 1 901 802 wethWeiPerPfethAtom wethWeiPerPfethAtom == none)
        assertTrue "burnCommitment replay rejected"
          (withdrawAtoms st2 true 2 1 902 801 wethWeiPerPfethAtom wethWeiPerPfethAtom == none)
      | none => throw (IO.userError "[FAIL] expected valid WETH withdrawal to succeed")
    | none => throw (IO.userError "[FAIL] expected valid WETH deposit to succeed")
  | none => throw (IO.userError "[FAIL] expected initWethVault to succeed")

  IO.println "=== ALL WETH VAULT MODEL CHECKS PASSED ==="
