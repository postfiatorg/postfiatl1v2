import NavcoinVault
import NavcoinVault.Conformance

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

def main (args : List String) : IO Unit := do
  if let ["--trace", path] := args then return ← Conformance.checkFile path
  unless args.isEmpty do throw (IO.userError "usage: navcoin_vault_check [--trace FILE]")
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
      .exportDebitEntitled "pkt-1" "res-1" "alice" "0xeth_alice" 1_000_000,
      .destinationConsume "pkt-1",
      .exportDebitEntitled "pkt-2" "res-1" "alice" "0xeth_alice" 500_000,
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

  -- 7. Option D Issuer/Operator Separation, Controlled Sources & Key Epoch Rotation
  let issuerAddr := "pf" ++ String.mk (List.replicate 64 'a')
  let operatorAddr := "pf" ++ String.mk (List.replicate 64 'b')
  let issuerAuth0 : OptionDAuthority := {
    accountAddress := issuerAddr
    rootPublicKeyHex := "root_pk_ml_dsa_87"
    activeKeyHex := "everyday_key_v1"
    keyEpoch := 1
    retiredKeys := []
  }
  let govAsset : NavAssetGovernance := {
    assetId := "asset_nav_1"
    issuer := issuerAddr
    reserveOperator := operatorAddr
    issuerAuthority := issuerAuth0
    finalizedEpoch := 0
    finalizedNavPerUnit := 0
    finalizedReservePacketHash := ""
    finalizedAtHeight := 0
    halted := false
    allowControlledSources := false
  }
  -- Controlled sources rejected when allow_controlled_sources = false
  match navReserveSubmit govAsset operatorAddr 1 1_050_000 "pkt_hash_1" 42 0 0 with
  | Except.error err =>
    assertCheck s!"Option D / SP1: nonzero controlled_value rejected when disallowed ({err})"
      (err == "controlled_value_forbidden")
  | Except.ok _ =>
    assertCheck "Option D / SP1: nonzero controlled_value rejected when disallowed" false
  -- Reserve operator may submit a clean packet, but cannot finalize it
  match navReserveSubmit govAsset operatorAddr 1 1_050_000 "pkt_hash_1" 0 0 0 with
  | Except.error err => throw (IO.userError s!"navReserveSubmit failed: {err}")
  | Except.ok pkt1 =>
    match navEpochFinalize govAsset pkt1 operatorAddr "everyday_key_v1" 1 100 with
    | Except.error err =>
      assertCheck s!"Option D: reserve operator cannot finalize NAV epoch ({err})"
        (err == "nav_issuer_mismatch")
    | Except.ok _ =>
      assertCheck "Option D: reserve operator cannot finalize NAV epoch" false
    -- Inactive Option D epoch (0) cannot finalize
    let inactiveAsset := { govAsset with issuerAuthority := { issuerAuth0 with keyEpoch := 0 } }
    match navEpochFinalize inactiveAsset pkt1 issuerAddr "everyday_key_v1" 0 100 with
    | Except.error err =>
      assertCheck s!"Option D: inactive epoch 0 cannot finalize ({err})" (err == "bad_key_epoch")
    | Except.ok _ =>
      assertCheck "Option D: inactive epoch 0 cannot finalize" false
    -- Issuer with active Option D epoch finalizes epoch 1
    match navEpochFinalize govAsset pkt1 issuerAddr "everyday_key_v1" 1 100 with
    | Except.error err => throw (IO.userError s!"issuer navEpochFinalize failed: {err}")
    | Except.ok (govFin1, pktFin1) =>
      assertCheck "Option D: issuer finalizes NAV epoch 1"
        (govFin1.finalizedEpoch == 1 && govFin1.finalizedNavPerUnit == 1_050_000 && pktFin1.finalized)
      -- Rotate issuer key to epoch 2 and verify revoked key is blocked at all epochs
      match rotateEverydayKey govFin1.issuerAuthority "everyday_key_v2" with
      | none => throw (IO.userError "rotateEverydayKey failed")
      | some auth2 =>
        let govRotated := { govFin1 with issuerAuthority := auth2 }
        match navReserveSubmit govRotated operatorAddr 2 1_060_000 "pkt_hash_2" 0 0 0 with
        | Except.error err => throw (IO.userError s!"navReserveSubmit epoch 2 failed: {err}")
        | Except.ok pkt2 =>
          match navEpochFinalize govRotated pkt2 issuerAddr "everyday_key_v1" 2 110 with
          | Except.error err =>
            assertCheck s!"Option D: rotated epoch blocks revoked key ({err})" (err == "bad_key_epoch")
          | Except.ok _ =>
            assertCheck "Option D: rotated epoch blocks revoked key" false
          match navEpochFinalize govRotated pkt2 issuerAddr "everyday_key_v2" 1 110 with
          | Except.error err =>
            assertCheck s!"Option D: rotated epoch blocks stale epoch ({err})" (err == "bad_key_epoch")
          | Except.ok _ =>
            assertCheck "Option D: rotated epoch blocks stale epoch" false
          match navEpochFinalize govRotated pkt2 issuerAddr "everyday_key_v2" 2 110 with
          | Except.error err => throw (IO.userError s!"rotated issuer finalize failed: {err}")
          | Except.ok (govFin2, _) =>
            assertCheck "Option D: rotated issuer key finalizes epoch 2"
              (govFin2.finalizedEpoch == 2 && govFin2.finalizedReservePacketHash == "pkt_hash_2")

            -- 8. Pillar 07 Deterministic Fee Conservation, Rounding & Round-Trip No-Arbitrage
            match quotePrimaryIssue 1_000_000 1_060_000 1_000_000 10_050 with
            | none => throw (IO.userError "quotePrimaryIssue failed")
            | some iq =>
              assertCheck s!"Pillar 07 issue conservation: reserve={iq.reserveAtoms} + spread={iq.spreadAtoms} == due={iq.settlementDueAtoms}"
                (iq.reserveAtoms + iq.spreadAtoms == iq.settlementDueAtoms &&
                 iq.reserveAtoms == 1_060_000 && iq.spreadAtoms == 5_300)
            match quotePrimaryRedeem 1_000_000 1_060_000 1_000_000 9_950 with
            | none => throw (IO.userError "quotePrimaryRedeem failed")
            | some rq =>
              assertCheck s!"Pillar 07 redeem conservation: payout={rq.payoutAtoms} + spread={rq.spreadAtoms} == reserve={rq.reserveDebitedAtoms}"
                (rq.payoutAtoms + rq.spreadAtoms == rq.reserveDebitedAtoms &&
                 rq.payoutAtoms == 1_054_700 && rq.spreadAtoms == 5_300)
            let rtPayout := redeemPayout (issueMint 1_000_000 1_060_000 1_000_000 10_050)
              1_060_000 1_000_000 9_950
            assertCheck s!"Pillar 07 create-then-redeem no arbitrage: payout={rtPayout} ≤ 1_000_000"
              (rtPayout ≤ 1_000_000)

            -- 9. Route Activation, Finalized Epoch Binding & Strict Epoch Monotonicity
            let pol1 : PrimaryMarketPolicyV2 := {
              policyEpoch := 1
              issueMultiplierBps := 10_050
              redeemMultiplierBps := 9_950
              issueCapacityAtoms := 10_000_000
              redeemCapacityAtoms := 10_000_000
              maxOrderAtoms := 2_000_000
              minOrderAtoms := 1_000
              validFromHeight := 100
              expiresAtHeight := 500
              maxNavAgeBlocks := 50
              pricingNavEpoch := 2
              pricingReservePacketHash := "pkt_hash_2"
            }
            let route1 : GovernedRouteV2 := {
              routeId := "route_v2_main"
              nativeNavAssetId := "asset_nav_1"
              routeSupplyCap := 10_000_000
              packetNotionalCap := 1_000_000
              routeEpoch := 1
              latestFinalizedNavEpoch := 2
              liveValueEnabled := true
              paused := false
              policy := pol1
              activeReservationsCount := 0
              exportEntitlementsCount := 0
            }
            match validateLivePrimaryMarketPricing route1 govFin2 2 "pkt_hash_2" 120 with
            | Except.ok () => assertCheck "Live primary market matches finalized NAV packet" true
            | Except.error err => throw (IO.userError s!"live pricing check failed: {err}")
            match validateLivePrimaryMarketPricing route1 govFin2 1 "pkt_hash_1" 120 with
            | Except.error err =>
              assertCheck s!"Mismatched NAV packet rejected ({err})"
                (err == "pftl_uniswap_pricing_binding_mismatch")
            | Except.ok () => assertCheck "Mismatched NAV packet rejected" false
            let pol2 := { pol1 with policyEpoch := 2 }
            match advanceRouteEpoch route1 govFin2 operatorAddr 1 2 pol2 true 125 with
            | Except.error err => throw (IO.userError s!"advanceRouteEpoch failed: {err}")
            | Except.ok route2 =>
              assertCheck s!"Route epoch strictly monotone: {route1.routeEpoch} -> {route2.routeEpoch}"
                (route2.routeEpoch == 2 && route2.policy.policyEpoch == 2)

  IO.println "=== ALL CHECKS PASSED ==="
