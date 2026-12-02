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
        assertTrue "cancel restores remaining 60 to spendable (960 spendable, 0 locked)"
          (f3.spendable == 960 && f3.locked == 0 && o3.state == .canceled)
        assertTrue "post-cancel fill rejected" (fillOffer f3 o3 10 20 == none)
        assertTrue "double-cancel rejected" (cancelOffer f3 o3 == none)
      | none => throw (IO.userError "[FAIL] expected cancel to succeed")
    | none => throw (IO.userError "[FAIL] expected partial fill to succeed")
  | none => throw (IO.userError "[FAIL] expected createOffer to succeed")

  IO.println "=== ALL DEX ORDERBOOK MODEL CHECKS PASSED ==="
