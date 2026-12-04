import NavcoinVault

open NavcoinVault

private def assertCheck (label : String) (cond : Bool) : IO Unit := do
  if cond then
    IO.println s!"[PASS] {label}"
  else
    throw (IO.userError s!"[FAIL] {label}")

private def runTraceChecked (label : String) (s0 : RouteState) (trace : List RouteAction) :
    IO RouteState := do
  assertCheck s!"{label}: initial state valid" s0.checkValidBool
  let mut cur := s0
  let mut idx := 0
  for act in trace do
    idx := idx + 1
    match step cur act with
    | Except.error err =>
      throw (IO.userError s!"[FAIL] {label} step #{idx} failed unexpectedly: {err}")
    | Except.ok nxt =>
      assertCheck s!"{label} step #{idx} valid" nxt.checkValidBool
      cur := nxt
  pure cur

/-! ## Differential mode

`lake exe navcoin_vault_check --differential` reads one case per line from stdin and
prints one result line per case. The Rust test
`rust_and_lean_agree_on_floor_capacity_and_settlement` feeds the same inputs to the Rust
functions and compares. Commands (all arguments are decimal naturals):

    nav_floor A S f U         -> ok <nav_per_unit> <nav_floor> | err
    capacity_legacy A S F U   -> ok <required> <remaining_usd> <remaining_atoms> | err
    capacity_ceil A S F U     -> ok <required> <remaining_usd> <remaining_atoms> | err
    base_ceil amount factor denom    -> ok <value>
    base_floor amount factor denom   -> ok <value>
    settlement_due base multiplier_bps     -> ok <value>
    settlement_output base multiplier_bps  -> ok <value>
-/

private def differentialLine (line : String) : Except String String := do
  let words := (line.splitOn " ").filter (· ≠ "")
  match words with
  | [] => throw "empty line"
  | cmd :: rest =>
    let args ← rest.mapM fun w =>
      match w.toNat? with
      | some n => pure n
      | none => throw s!"not a natural number: {w}"
    let capacity (c : Option BackingCapacity) : String :=
      match c with
      | some cap =>
        s!"ok {cap.backingRequiredUsdE8} {cap.verifiedCapacityRemainingUsdE8} {cap.verifiedCapacityRemainingAtoms}"
      | none => "err"
    match cmd, args with
    | "nav_floor", [a, s, f, u] =>
      match computeNavFloorWithUnitScale a s f u with
      | some nf => pure s!"ok {nf.navPerUnitUsdE8} {nf.navFloorUsdE8}"
      | none => pure "err"
    | "capacity_legacy", [a, s, f, u] => pure (capacity (computeBackingCapacityWithUnitScale a s f u))
    | "capacity_ceil", [a, s, f, u] => pure (capacity (computeBackingCapacityCeilWithUnitScale a s f u))
    | "base_ceil", [amount, factor, denom] => pure s!"ok {baseValueCeil amount factor denom}"
    | "base_floor", [amount, factor, denom] => pure s!"ok {baseValueFloor amount factor denom}"
    | "settlement_due", [base, mult] => pure s!"ok {subscribeSettlementDue base mult}"
    | "settlement_output", [base, mult] => pure s!"ok {redeemSettlementOutput base mult}"
    | _, _ => throw s!"unknown command or wrong argument count: {line}"

private partial def runDifferential : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let rec loop : IO Unit := do
    let line ← stdin.getLine
    if line.isEmpty then
      pure ()
    else
      let line := line.trim
      if !line.isEmpty then
        match differentialLine line with
        | Except.ok out => stdout.putStrLn out
        | Except.error err => throw (IO.userError s!"differential: {err}")
      loop
  loop
  stdout.flush

def runChecks : IO Unit := do
  IO.println "=== Post Fiat NAVCoin Vault & Multi-Venue Route Verification Suite ==="

  -- 1. Arithmetic & Sqrt Boundary Checks
  let sqrtCases : List Nat := [0, 1, 2, 3, 4, 8, 9, 10, 15, 16, 17, 10^12, 10^18 - 1, 10^18, 2^64 - 1, 2^64, 2^120 + 7]
  for v in sqrtCases do
    let f := integerSqrtFloor v
    let c := integerSqrtCeil v
    assertCheck s!"sqrtFloor/Ceil bounds for v={v}"
      (f * f ≤ v && v < (f + 1) * (f + 1) && (v == 0 || ((c - 1) * (c - 1) < v && v ≤ c * c)))

  -- 2. ComputeNavFloor -> Backing Invariant
  match computeNavFloor 125_000_000_000 (100 * DEFAULT_UNIT_SCALE) 9_500 with
  | none => throw (IO.userError "computeNavFloor failed")
  | some nf =>
    assertCheck s!"computeNavFloor yields nav_per_unit={nf.navPerUnitUsdE8}, nav_floor={nf.navFloorUsdE8}"
      (nf.navPerUnitUsdE8 == 1_250_000_000 && nf.navFloorUsdE8 == 1_187_500_000 &&
       postMintBackingInvariantHolds 125_000_000_000 (100 * DEFAULT_UNIT_SCALE) nf.navFloorUsdE8)

  -- 3. Legacy capacity rounding (before navcoin_vault_safety_v1) at DEFAULT_UNIT_SCALE = 10^18
  let A := 100_000_000
  let S := DEFAULT_UNIT_SCALE - 1
  let F := 100_000_000
  assertCheck "Capacity example setup: initial state satisfies post_mint_backing_invariant_holds"
    (postMintBackingInvariantHolds A S F)
  match computeBackingCapacity A S F with
  | none => throw (IO.userError "computeBackingCapacity failed")
  | some cap =>
    assertCheck s!"Legacy capacity rounding: floor backing_required={cap.backingRequiredUsdE8} -> rem_atoms={cap.verifiedCapacityRemainingAtoms} violates invariant"
      (cap.backingRequiredUsdE8 == 99_999_999 &&
       cap.verifiedCapacityRemainingUsdE8 == 1 &&
       cap.verifiedCapacityRemainingAtoms == 10_000_000_000 &&
       !postMintBackingInvariantHolds A (S + cap.verifiedCapacityRemainingAtoms) F &&
       !postMintBackingInvariantHolds A (S + 2) F)
  match computeBackingCapacityCeilWithUnitScale A S F DEFAULT_UNIT_SCALE with
  | none => throw (IO.userError "computeBackingCapacityCeil failed")
  | some capFixed =>
    assertCheck s!"navcoin_vault_safety_v1 capacity (ceil): backing_required={capFixed.backingRequiredUsdE8} -> rem_atoms={capFixed.verifiedCapacityRemainingAtoms} preserves invariant"
      (capFixed.backingRequiredUsdE8 == 100_000_000 &&
       capFixed.verifiedCapacityRemainingAtoms == 0 &&
       postMintBackingInvariantHolds A (S + capFixed.verifiedCapacityRemainingAtoms) F)
  match computeBackingCapacityExactAtoms A S F DEFAULT_UNIT_SCALE with
  | none => throw (IO.userError "computeBackingCapacityExactAtoms failed")
  | some exactCap =>
    assertCheck s!"Exact capacity: exact_rem_atoms={exactCap} is sound and maximal"
      (exactCap == 1 &&
       postMintBackingInvariantHolds A (S + exactCap) F &&
       !postMintBackingInvariantHolds A (S + exactCap + 1) F)

  -- 4. Primary-market split redemption: legacy ceil base value vs navcoin_vault_safety_v1 floor
  let navPerUnit := 1_000_001
  let denom := 1_000_000
  let sub100Cost := subscribeSettlementDue (baseValueCeil 100 navPerUnit denom) BPS
  let redeem100Single := redeemSettlementOutput (baseValueCeil 100 navPerUnit denom) BPS
  let redeem1Par := redeemSettlementOutput (baseValueCeil 1 navPerUnit denom) BPS
  assertCheck s!"Single-order roundtrip vault-favorable: redeem={redeem100Single} ≤ sub={sub100Cost}"
    (redeem100Single ≤ sub100Cost)
  assertCheck s!"Legacy ceil (par split redeem): 100x 1-atom redeems pay {100 * redeem1Par} > sub cost {sub100Cost}"
    (sub100Cost == 101 && redeem1Par == 2 && 100 * redeem1Par == 200)
  let fixedRedeem100Split := 100 * redeemSettlementOutput (baseValueFloor 1 navPerUnit denom) BPS
  assertCheck s!"navcoin_vault_safety_v1 floor base value: 100x 1-atom redeems pay {fixedRedeem100Split} ≤ sub cost {sub100Cost}"
    (fixedRedeem100Split == 100 && fixedRedeem100Split ≤ sub100Cost)

  -- 5. Full Multi-Venue Lifecycle Trace (initV2 -> reserve -> subscribe -> export -> consume -> return -> pause -> refund/redeem)
  match initV2 5_000_000 2_000_000 4_000_000 4_000_000 1_000_000 "treasury" true false with
  | Except.error err => throw (IO.userError s!"initV2 failed: {err}")
  | Except.ok s0 =>
    let trace : List RouteAction := [
      .orderReserve "res-1" 1_500_000,
      .primarySubscribeV2 "res-1" "alice" 1_500_000,
      .exportDebitEntitled "pkt-1" "res-1" "alice" "0xeth_alice" 1_000_000 false,
      .destinationConsume "pkt-1" false,
      .exportDebitEntitled "pkt-2" "res-1" "alice" "0xeth_alice" 500_000 false,
      .privatePrimaryIssue "res-priv" "bob" 800_000 800_000,
      .orderReleaseEntitlement "res-priv",
      .pauseToggle true,
      -- While paused: refundSource, returnImport, primaryRedeem, privatePrimaryRedeem still work!
      .refundSource "pkt-2",
      .returnImport "carol" 400_000,
      .primaryRedeem "alice" 500_000 500_000,
      .privatePrimaryRedeem "bob" 300_000 300_000
    ]
    let sEnd ← runTraceChecked "Multi-venue lifecycle" s0 trace
    assertCheck "Final supply conservation"
      (sEnd.liveSupply == sEnd.authorizedValidSupply && sEnd.authorizedValidSupply == 2_500_000)
    assertCheck "Final venue breakdown (PFTL=1.9M, ETH=0.6M, bridge=0)"
      (sEnd.pftlSpendableSupply == 1_900_000 &&
       sEnd.ethereumSpendableSupply == 600_000 &&
       sEnd.outstandingBridgeClaims == 0)
    -- Verify paused route blocks minting & export
    match step sEnd (.orderReserve "res-blocked" 100_000) with
    | Except.error _ => assertCheck "Paused route blocks orderReserve" true
    | Except.ok _ => assertCheck "Paused route blocks orderReserve" false
    match step sEnd (.privatePrimaryIssue "res-blocked2" "alice" 100_000 100_000) with
    | Except.error _ => assertCheck "Paused route blocks privatePrimaryIssue" true
    | Except.ok _ => assertCheck "Paused route blocks privatePrimaryIssue" false

  -- 6. B23 facility mint into a paused route: legacy rule vs navcoin_vault_safety_v1
  match initV2 10_000_000 5_000_000 10_000_000 10_000_000 0 "treasury" false true with
  | Except.error err => throw (IO.userError s!"B23 initV2 failed: {err}")
  | Except.ok sb0 =>
    match step sb0 (.pauseToggle true) with
    | Except.error err => throw (IO.userError s!"B23 pause failed: {err}")
    | Except.ok sbPaused =>
      match step sbPaused (.b23FacilityCreditMintedInventory "alice" 1_000_000) with
      | Except.error err => throw (IO.userError s!"B23 credit failed: {err}")
      | Except.ok sbMinted =>
        assertCheck s!"Legacy rule: paused B23 route minted supply {sbPaused.authorizedValidSupply} -> {sbMinted.authorizedValidSupply}"
          (sbPaused.paused && !sbPaused.liveValueEnabled &&
           sbMinted.checkValidBool && sbMinted.authorizedValidSupply == 1_000_000)
      match step sbPaused (.b23FacilityCreditMintedInventoryV1 "alice" 1_000_000) with
      | Except.error err =>
        assertCheck s!"navcoin_vault_safety_v1: paused B23 route refuses the mint ({err})"
          (err == "pftl_uniswap_route_paused")
      | Except.ok _ =>
        assertCheck "navcoin_vault_safety_v1: paused B23 route refuses the mint" false
    -- Not paused but live value disabled: refused from navcoin_vault_safety_v1 too.
    match step sb0 (.b23FacilityCreditMintedInventoryV1 "alice" 1_000_000) with
    | Except.error err =>
      assertCheck s!"navcoin_vault_safety_v1: value-disabled B23 route refuses the mint ({err})"
        (!sb0.paused && !sb0.liveValueEnabled && err == "pftl_uniswap_route_paused")
    | Except.ok _ =>
      assertCheck "navcoin_vault_safety_v1: value-disabled B23 route refuses the mint" false

  -- 7. Legacy primary subscribe and the replay flag
  let legacyRoute : RouteState := {
    isV2 := false, routeSupplyCap := 10_000_000, packetNotionalCap := 5_000_000,
    liveValueEnabled := false, paused := false, b23FacilityEnabled := false,
    authorizedValidSupply := 0, pftlSpendableSupply := 0, nativeSpendableBalances := [],
    ethereumSpendableSupply := 0, otherRegisteredVenueSupply := 0,
    outstandingBridgeClaims := 0, pendingReturnImportClaims := 0, settlementReserve := 0,
    activeReservations := [], exportEntitlements := [], exportPackets := [],
    issueCapacity := 10_000_000, issueCapacityUsed := 0,
    redeemCapacity := 10_000_000, redeemCapacityUsed := 0 }
  assertCheck "Legacy route: initial state valid" legacyRoute.checkValidBool
  match step legacyRoute (.legacyPrimarySubscribe "alice" 1 0 true) with
  | Except.error err => assertCheck "Legacy subscribe requires a positive price" (err == "pftl_uniswap_price_zero")
  | Except.ok _ => assertCheck "Legacy subscribe requires a positive price" false
  match step legacyRoute (.legacyPrimarySubscribe "alice" 7_000_005 7 false) with
  | Except.error err =>
    assertCheck s!"Value-disabled route refuses the legacy subscribe without the replay flag ({err})"
      (err == "pftl_uniswap_route_paused")
  | Except.ok _ => assertCheck "Value-disabled route refuses the legacy subscribe" false
  match step legacyRoute (.legacyPrimarySubscribe "alice" 7_000_005 7 true) with
  | Except.error err => throw (IO.userError s!"replay legacy subscribe failed: {err}")
  | Except.ok sl =>
    assertCheck s!"Replay flag: legacy subscribe mints {sl.authorizedValidSupply} atoms, reserve {sl.settlementReserve}"
      (sl.checkValidBool && sl.authorizedValidSupply == 1_000_000 &&
       sl.settlementReserve == 7_000_000)
    match step { sl with paused := true } (.legacyPrimarySubscribe "alice" 7 7 true) with
    | Except.error err =>
      assertCheck s!"Replay flag never opens a paused route ({err})" (err == "pftl_uniswap_route_paused")
    | Except.ok _ => assertCheck "Replay flag never opens a paused route" false
    match step sl (.legacyPrimarySubscribe "bob" 70_000_000 7 true) with
    | Except.error err =>
      assertCheck s!"Legacy subscribe respects the route supply cap ({err})"
        (err == "pftl_uniswap_route_supply_cap_exceeded")
    | Except.ok _ => assertCheck "Legacy subscribe respects the route supply cap" false

  -- 8. Per-source principal and the pooled remainder
  let ledger0 : ReserveLedger := { settlementReserve := 0, sourcePrincipal := [] }
  let reserveTrace : List ReserveAction := [
    .governSource "usdc-arb", .governSource "usdc-eth",
    .creditPooled 1_000, .creditSource "usdc-arb" 600, .creditSource "usdc-eth" 400 ]
  let mut ledger := ledger0
  for act in reserveTrace do
    match reserveStep ledger act with
    | Except.error err => throw (IO.userError s!"reserve trace failed: {err}")
    | Except.ok nxt => ledger := nxt
  assertCheck s!"Reserve ledger: reserve={ledger.settlementReserve} source total={ledger.sourceTotal} pooled={ledger.pooled}"
    (ledger.settlementReserve == 2_000 && ledger.sourceTotal == 1_000 && ledger.pooled == 1_000)
  match reserveStep ledger (.redeemPooled 1_001) with
  | Except.error err =>
    assertCheck s!"Pooled redemption cannot draw source principal ({err})"
      (err == "pftl_legacy_reserve_unavailable")
  | Except.ok _ => assertCheck "Pooled redemption cannot draw source principal" false
  match reserveStep ledger (.redeemSource "usdc-arb" 601) with
  | Except.error err =>
    assertCheck s!"Source redemption cannot draw another source or the pool ({err})"
      (err == "pftl_source_reserve_unavailable")
  | Except.ok _ => assertCheck "Source redemption cannot draw another source or the pool" false
  match reserveStep ledger (.redeemSource "usdc-sol" 1) with
  | Except.error err =>
    assertCheck s!"Source redemption needs a reserve row ({err})" (err == "pftl_source_reserve_missing")
  | Except.ok _ => assertCheck "Source redemption needs a reserve row" false
  match reserveStep ledger (.redeemSource "usdc-arb" 600) with
  | Except.error err => throw (IO.userError s!"source redemption failed: {err}")
  | Except.ok l2 =>
    assertCheck s!"Source redemption: reserve={l2.settlementReserve} pooled={l2.pooled} arb={AssocMap.lookup l2.sourcePrincipal "usdc-arb"} eth={AssocMap.lookup l2.sourcePrincipal "usdc-eth"}"
      (l2.settlementReserve == 1_400 && l2.pooled == 1_000 &&
       AssocMap.lookup l2.sourcePrincipal "usdc-arb" == some 0 &&
       AssocMap.lookup l2.sourcePrincipal "usdc-eth" == some 400)

  IO.println "=== ALL CHECKS PASSED ==="

def main (args : List String) : IO Unit := do
  match args with
  | [] => runChecks
  | ["--differential"] => runDifferential
  | _ => throw (IO.userError "usage: navcoin_vault_check [--differential]")
