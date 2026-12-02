import ExecutionLedger

open ExecutionLedger

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Execution Ledger Formal Model Executable Checks ==="

  let initial : Ledger := {
    accounts := [
      ("pf_alice", { balance := 100, sequence := 0, boundKey := none }),
      ("pf_bob", { balance := 20, sequence := 3, boundKey := some "pk_bob" })
    ]
    burnedFees := 0
  }

  -- 1. Transfer to existing recipient conserves supply, advances sequence, binds key, blocks replay
  let tx1 : TransferTx := {
    fromAddr := "pf_alice"
    toAddr := "pf_bob"
    amount := 25
    fee := 1
    baseMinFee := 1
    sequence := 1
    pubKey := "pk_alice"
  }
  match executeTransfer initial tx1 with
  | some l1 =>
    assertTrue "existing-recipient transfer conserves totalSupply (120)" (totalSupply l1 == totalSupply initial)
    assertTrue "burnedFees increments by 1" (l1.burnedFees == 1)
    assertTrue "replay of tx1 is rejected" (executeTransfer l1 tx1 == none)
    -- 2. Transfer creating a new recipient requires creation fee (1 + 10 = 11)
    let txLowFee : TransferTx := {
      fromAddr := "pf_alice"
      toAddr := "pf_carol"
      amount := 15
      fee := 5
      baseMinFee := 1
      sequence := 2
      pubKey := "pk_alice"
    }
    assertTrue "new-recipient transfer with fee < 11 rejected" (executeTransfer l1 txLowFee == none)
    let txSubReserve : TransferTx := { txLowFee with amount := 5, fee := 11 }
    assertTrue "new-recipient transfer leaving recipient below reserve (5 < 10) rejected"
      (executeTransfer l1 txSubReserve == none)

    let txNew : TransferTx := { txLowFee with fee := 11 }
    match executeTransfer l1 txNew with
    | some l2 =>
      assertTrue "new-recipient transfer conserves totalSupply (120)" (totalSupply l2 == totalSupply initial)
      -- 3. Self-transfer conserves supply and enforces reserve
      let txSelf : TransferTx := {
        fromAddr := "pf_alice"
        toAddr := "pf_alice"
        amount := 10
        fee := 2
        baseMinFee := 1
        sequence := 3
        pubKey := "pk_alice"
      }
      match executeTransfer l2 txSelf with
      | some l3 =>
        assertTrue "self-transfer conserves totalSupply (120)" (totalSupply l3 == totalSupply initial)
        -- 4. Rejected-tx fee claim: excluded code ignored, claimable code burns fee and blocks replay
        let exclReq : FeeClaimRequest := {
          receiptAccepted := false
          receiptCode := "swap_expired"
          featureActive := true
          domainAndSigValid := true
          payer := "pf_alice"
          pubKey := "pk_alice"
          sequence := 4
          fee := 1
          minimumFee := 1
        }
        let (lExcl, claimedExcl, codeExcl) := claimRejectedFee l3 exclReq
        assertTrue "excluded code swap_expired is never claimed" (!claimedExcl && lExcl == l3 && codeExcl == "swap_expired")

        let claimReq : FeeClaimRequest := { exclReq with receiptCode := "insufficient_funds" }
        let (l4, claimed4, code4) := claimRejectedFee l3 claimReq
        assertTrue "claimable rejection burns fee and adds tec_ prefix"
          (claimed4 && code4 == "tec_insufficient_funds" && totalSupply l4 == totalSupply initial)
        let (_, claimedReplay, _) := claimRejectedFee l4 claimReq
        assertTrue "replaying claimed rejected tx fails" (!claimedReplay)
      | none => throw (IO.userError "[FAIL] expected self-transfer to succeed")
    | none => throw (IO.userError "[FAIL] expected new-recipient transfer to succeed")
  | none => throw (IO.userError "[FAIL] expected initial transfer to succeed")

  IO.println "=== ALL EXECUTION LEDGER MODEL CHECKS PASSED ==="
