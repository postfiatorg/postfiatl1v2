import ValidatorSignerGuard

open ValidatorSignerGuard

private def assertTrue (label : String) (cond : Bool) : IO Unit :=
  if cond then
    IO.println s!"  [PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

def main : IO Unit := do
  IO.println "=== Post Fiat Validator Signer Guard Formal Model Executable Checks ==="

  let dom : GuardDomain := { chainId := "postfiat-wan-devnet-2", genesisHash := "00" }
  let st0 : GuardState := {
    domain := dom
    minHeight := some 10
    families := []
    allowance := Allowance.full 1000
    poisoned := false
  }

  -- 1. Rejects wrong domain and below min_height
  let badDomReq : SignRequest := {
    domain := { dom with chainId := "other" }, family := "v2_prepare",
    height := 10, view := 0, messageDigest := "d1", nowMs := 1000, persistOk := true
  }
  assertTrue "wrong domain refused"
    (match checkConsensus st0 badDomReq with | .refused "validator_signer_domain_refused" _ => true | _ => false)

  let staleMinReq : SignRequest := { badDomReq with domain := dom, height := 9 }
  assertTrue "below min_height refused"
    (match checkConsensus st0 staleMinReq with | .refused "validator_signer_stale_round" _ => true | _ => false)

  -- 2. Accepts valid round, allows idempotent retry, blocks equivocation & regression
  let req1 : SignRequest := { badDomReq with domain := dom, height := 10, view := 1, messageDigest := "d1" }
  match checkConsensus st0 req1 with
  | .allowed st1 =>
    assertTrue "same (height,view,digest) is idempotent"
      (checkConsensus st1 req1 == .allowed st1)
    assertTrue "different digest at same (height,view) refused as double_sign"
      (match checkConsensus st1 { req1 with messageDigest := "d2" } with
       | .refused "validator_signer_double_sign" _ => true | _ => false)
    assertTrue "lower view at same height refused as stale_round"
      (match checkConsensus st1 { req1 with view := 0, messageDigest := "d3" } with
       | .refused "validator_signer_stale_round" _ => true | _ => false)
    -- 3. Huge jump exceeding ALLOWANCE_CAP is refused
    assertTrue "jump exceeding ALLOWANCE_CAP refused"
      (match checkConsensus st1 { req1 with height := 10 + allowanceCap + 5, view := 0, messageDigest := "d4" } with
       | .refused "validator_signer_advance_refused" _ => true | _ => false)
    -- 4. Persist failure poisons guard
    match checkConsensus st1 { req1 with height := 11, view := 0, messageDigest := "d5", persistOk := false } with
    | .refused "validator_signer_state_unavailable" stPoison =>
      assertTrue "poisoned guard refuses all subsequent requests"
        (match checkConsensus stPoison { req1 with height := 11, view := 0, messageDigest := "d5", persistOk := true } with
         | .refused "validator_signer_state_unavailable" _ => true | _ => false)
    | _ => throw (IO.userError "[FAIL] expected persist failure to poison guard")
  | _ => throw (IO.userError "[FAIL] expected valid request to be allowed")

  IO.println "=== ALL VALIDATOR SIGNER GUARD MODEL CHECKS PASSED ==="
