import DexOrderbook

open DexOrderbook

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat DEX Orderbook Formal Model Executable Checks ==="

  let f0 : MakerFunds := { spendable := 1000, locked := 0 }
  assertTrue "same-asset offer rejected"
    (createOffer f0 "PFT" "PFT" 100 100 == none)
  match createOffer f0 "PFT" "PFUSDC" 100 200 with
  | some (f1, o1) =>
    assertTrue "createOffer locks 100 PFT (900 spendable + 100 locked)"
      (f1.spendable == 900 && f1.locked == 100)
    assertTrue "worse-than-limit fill (10 PFT for 15 PFUSDC < 20) rejected"
      (fillOffer f1 o1 10 15 == none)
    match fillOffer f1 o1 40 80 with
    | some (f2, o2) =>
      assertTrue "partial fill leaves 60 remaining and 60 locked"
        (o2.getsRemaining == 60 && o2.getsFilled == 40 && f2.locked == 60 && o2.state == .openOffer)
      match cancelOffer f2 o2 with
      | some (f3, o3) =>
        assertTrue "cancel restores 60 to spendable and zeroes both remaining fields"
          (f3.spendable == 960 && f3.locked == 0 && o3.getsRemaining == 0 && o3.paysRemaining == 0 && o3.state == .canceled)
        assertTrue "post-cancel fill rejected" (fillOffer f3 o3 10 20 == none)
        assertTrue "double-cancel rejected" (cancelOffer f3 o3 == none)
      | none => throw (IO.userError "[FAIL] expected cancel to succeed")
    | none => throw (IO.userError "[FAIL] expected partial fill to succeed")
  | none => throw (IO.userError "[FAIL] expected createOffer to succeed")

  -- Residual offer check (orig 100:100, resting residual 90:50, fill 9:5 at remaining ratio)
  match createResidualOffer f0 "X" "Y" 100 100 90 50 with
  | some (fr1, or1) =>
    match fillOffer fr1 or1 9 5 with
    | some (fr2, or2) =>
      assertTrue "residual offer fill 9:5 succeeds against remaining ratio 90:50"
        (or2.getsRemaining == 81 && or2.paysRemaining == 45 && fr2.locked == 81 && or2.state == .openOffer)
    | none => throw (IO.userError "[FAIL] expected residual offer fill 9:5 to succeed")
  | none => throw (IO.userError "[FAIL] expected residual offer creation to succeed")

  IO.println "=== ALL DEX ORDERBOOK MODEL CHECKS PASSED ==="
