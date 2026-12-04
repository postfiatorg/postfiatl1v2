import NavcoinVault.RouteState

/-!
# Post Fiat NAVCoin Multi-Venue Route State Machine & Inductive Safety Proofs

Hand-written Lean 4 state machine for the major route transitions in
`crates/execution/src/nav_vault_asset_execution.rs` (`apply_pftl_uniswap_route_init_v2`,
`apply_pftl_uniswap_order_reserve`, `apply_pftl_uniswap_order_release`,
`apply_pftl_uniswap_primary_subscribe_v2`,
`apply_asset_orchard_private_primary_issue_route_transition`,
`apply_asset_orchard_private_primary_redeem_route_transition`,
`apply_pftl_uniswap_primary_redeem`, `apply_pftl_uniswap_route_pause`,
`apply_pftl_uniswap_export_debit`, `apply_pftl_uniswap_refund_source`,
`apply_pftl_uniswap_destination_consume`, `apply_pftl_uniswap_return_import`) and
`apply_pftl_uniswap_primary_subscribe` (the legacy v1 subscribe) and
`crates/execution/src/b23_facility.rs` (`b23_facility_transfer_offer_inventory`,
`b23_facility_credit_minted_inventory`). Rust references are to `postfiatl1v2` main at
`cade001b2` plus the `navcoin_vault_safety_v1` gate added by PR #368.

This is a model, not a translation. Counters are unbounded `Nat` (no `u64`
overflow); the primary-market transitions take the base value as a free input,
so they say nothing about rounding (see `MarketPolicy.lean`); the model errors
where Rust has no facility route; it keeps one reserve figure (per-source principal
is modelled apart in `SourceReserve.lean`); and it omits nonce, expiry, policy and
pricing checks.
See `README.md`.

Results:
1. `initV2_valid`: `initV2` builds a `RouteState.Valid` state.
2. `step_preserves_valid` and `steps_preserves_valid`: every modelled transition and
   every finite trace preserves `RouteState.Valid` (multi-venue supply conservation,
   native balance sum, wrapped plus reserved export cap, map well-formedness).
3. `bridge_transitions_conserve_authorized_supply`: bridge transitions never change
   `authorizedValidSupply`.
4. `paused_blocks_exposure_increase`: while paused, no transition increases
   Ethereum-side wrapped exposure.
5. `paused_core_route_blocks_supply_mint`: while paused, no core route transition
   (including the gated B23 credit) increases `authorizedValidSupply`.
6. `paused_b23_credit_mints_supply_counterexample` (a concrete example): the legacy
   `b23_facility_credit_minted_inventory` (before `navcoin_vault_safety_v1`) has no
   route check, so an issuer mint into a paused, value-disabled facility route
   raises `authorizedValidSupply`. Only the asset's issuer can sign that mint, and the
   issuer can also unpause the route.
7. `b23_credit_v1_refuses_unless_live` and `not_live_b23_credit_v1_blocks_supply_mint`
   (general): from `navcoin_vault_safety_v1` the credit follows
   `ensure_pftl_uniswap_route_live`, like every other route issue path: it is refused
   while the route is paused or its live value is disabled.
8. `paused_route_refuses_live_transitions` and
   `value_disabled_route_refuses_live_transitions`: every transition that needs a live
   route is refused on a route that is not live; the replay flag relaxes the live-value
   half only, for the three transitions that carry it.
9. `exit_step_independent_of_liveness`: public redemption, source refund and return
   import do not read `paused` or `liveValueEnabled`.
-/

namespace NavcoinVault

/-! ## Helper Lemmas for `AllValidPackets` and `DisjointKeys` -/

theorem allValidPackets_upsert {m : List (String × ExportPacket)}
    (hvalid : AllValidPackets m) (h : String) (pkt : ExportPacket)
    (hpkt : pkt.packetHash = h ∧ pkt.amountAtoms > 0) :
    AllValidPackets (AssocMap.upsert m h pkt) := by
  induction m with
  | nil => simp [AssocMap.upsert, AllValidPackets, hpkt]
  | cons hd tl ih =>
    rcases hd with ⟨h', p'⟩
    rcases hvalid with ⟨hh', hp', htl⟩
    unfold AssocMap.upsert
    by_cases heq : (h == h') = true
    · have hk : h = h' := eq_of_beq heq
      subst hk
      simp [AllValidPackets, hpkt, htl]
    · simp [heq, AllValidPackets, hh', hp', ih htl]

theorem lookup_validPacket {m : List (String × ExportPacket)}
    (hvalid : AllValidPackets m) {h : String} {pkt : ExportPacket}
    (hlk : AssocMap.lookup m h = some pkt) :
    pkt.packetHash = h ∧ pkt.amountAtoms > 0 := by
  induction m with
  | nil => simp [AssocMap.lookup] at hlk
  | cons hd tl ih =>
    rcases hd with ⟨h', p'⟩
    rcases hvalid with ⟨hh', hp', htl⟩
    unfold AssocMap.lookup at hlk
    by_cases heq : (h == h') = true
    · have hk : h = h' := eq_of_beq heq
      subst hk
      simp only [beq_self_eq_true, ↓reduceIte, Option.some.injEq] at hlk
      subst hlk
      exact ⟨hh', hp'⟩
    · simp only [heq, Bool.false_eq_true, ↓reduceIte] at hlk
      exact ih htl hlk

theorem disjointKeys_upsert_left {α β : Type} {m1 : List (String × α)} {m2 : List (String × β)}
    (hdisj : AssocMap.DisjointKeys m1 m2) {k : String} (v : α)
    (hfresh2 : AssocMap.lookup m2 k = none) :
    AssocMap.DisjointKeys (AssocMap.upsert m1 k v) m2 := by
  intro k2 hne
  by_cases heq : k2 = k
  · subst heq; exact hfresh2
  · rw [AssocMap.lookup_upsert_ne m1 v heq] at hne
    exact hdisj k2 hne

theorem disjointKeys_upsert_right {α β : Type} {m1 : List (String × α)} {m2 : List (String × β)}
    (hdisj : AssocMap.DisjointKeys m1 m2) {k : String} (v : β)
    (hfresh1 : AssocMap.lookup m1 k = none) :
    AssocMap.DisjointKeys m1 (AssocMap.upsert m2 k v) := by
  intro k2 hne
  by_cases heq : k2 = k
  · subst heq; exact absurd hfresh1 hne
  · rw [AssocMap.lookup_upsert_ne m2 v heq]
    exact hdisj k2 hne

theorem disjointKeys_remove_left {α β : Type} {m1 : List (String × α)} {m2 : List (String × β)}
    (hdisj : AssocMap.DisjointKeys m1 m2) (hnd1 : AssocMap.NoDupKeys m1) (k : String) :
    AssocMap.DisjointKeys (AssocMap.remove m1 k) m2 := by
  intro k2 hne
  by_cases heq : k2 = k
  · subst heq
    rw [AssocMap.lookup_remove_self hnd1 k2] at hne
    exact absurd rfl hne
  · rw [AssocMap.lookup_remove_ne m1 heq] at hne
    exact hdisj k2 hne

theorem disjointKeys_remove_right {α β : Type} {m1 : List (String × α)} {m2 : List (String × β)}
    (hdisj : AssocMap.DisjointKeys m1 m2) (hnd2 : AssocMap.NoDupKeys m2) (k : String) :
    AssocMap.DisjointKeys m1 (AssocMap.remove m2 k) := by
  intro k2 hne
  by_cases heq : k2 = k
  · subst heq
    exact AssocMap.lookup_remove_self hnd2 k2
  · rw [AssocMap.lookup_remove_ne m2 heq]
    exact hdisj k2 hne

/-! ## Route Constructor (`apply_pftl_uniswap_route_init_v2`, lines 4224–4420) -/

def initV2
    (routeSupplyCap packetNotionalCap issueCapacity redeemCapacity openingAtoms : Nat)
    (openingHolder : String)
    (liveValueEnabled b23FacilityEnabled : Bool) : Except String RouteState :=
  if routeSupplyCap == 0 || packetNotionalCap == 0 || issueCapacity == 0 || redeemCapacity == 0 then
    Except.error "pftl_uniswap_route_v2 caps must be nonzero"
  else
    let openingBalances :=
      if openingAtoms == 0 then [] else [(openingHolder, openingAtoms)]
    Except.ok {
      isV2 := true
      routeSupplyCap := routeSupplyCap
      packetNotionalCap := packetNotionalCap
      liveValueEnabled := liveValueEnabled
      paused := false
      b23FacilityEnabled := b23FacilityEnabled
      authorizedValidSupply := openingAtoms
      pftlSpendableSupply := openingAtoms
      nativeSpendableBalances := openingBalances
      ethereumSpendableSupply := 0
      otherRegisteredVenueSupply := 0
      outstandingBridgeClaims := 0
      pendingReturnImportClaims := 0
      settlementReserve := 0
      activeReservations := []
      exportEntitlements := []
      exportPackets := []
      issueCapacity := issueCapacity
      issueCapacityUsed := 0
      redeemCapacity := redeemCapacity
      redeemCapacityUsed := 0
    }

theorem initV2_valid
    {routeSupplyCap packetNotionalCap issueCapacity redeemCapacity openingAtoms : Nat}
    {openingHolder : String} {liveValueEnabled b23FacilityEnabled : Bool}
    {s : RouteState}
    (h : initV2 routeSupplyCap packetNotionalCap issueCapacity redeemCapacity openingAtoms
           openingHolder liveValueEnabled b23FacilityEnabled = Except.ok s) :
    s.Valid := by
  unfold initV2 at h
  by_cases hz : (routeSupplyCap == 0 || packetNotionalCap == 0 || issueCapacity == 0 || redeemCapacity == 0) = true
  · simp [hz] at h
  · simp only [hz, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at h
    subst h
    have hrsc : routeSupplyCap > 0 := by
      cases routeSupplyCap with | zero => simp at hz | succ _ => omega
    have hpnc : packetNotionalCap > 0 := by
      cases packetNotionalCap with | zero => simp at hz | succ _ => omega
    by_cases ho : (openingAtoms == 0) = true
    · have ho0 : openingAtoms = 0 := eq_of_beq ho
      subst ho0
      refine {
        capsPos := ⟨hrsc, hpnc⟩
        supplyConserved := by simp [RouteState.liveSupply]
        nativeSumMatches := by simp [RouteState.nativeSum, AssocMap.sumVals]
        exposureBounded := by simp [RouteState.cappedExposure, RouteState.reservedExport, AssocMap.sumVals]
        nativeNoDup := by simp [AssocMap.NoDupKeys]
        nativeAllPos := by simp [AssocMap.AllPosVals]
        resNoDup := by simp [AssocMap.NoDupKeys]
        resAllPos := by simp [AssocMap.AllPosVals]
        entNoDup := by simp [AssocMap.NoDupKeys]
        entAllPos := by simp [AssocMap.AllPosVals]
        pktNoDup := by simp [AssocMap.NoDupKeys]
        pktAllValid := by simp [AllValidPackets]
        resEntDisjoint := by intro k hk; simp [AssocMap.lookup] at hk
        issueCapBounded := by intro _; simp [AssocMap.sumVals]
        redeemCapBounded := by intro _; simp
      }
    · have hopos : openingAtoms > 0 := by
        cases openingAtoms with | zero => simp at ho | succ _ => omega
      refine {
        capsPos := ⟨hrsc, hpnc⟩
        supplyConserved := by simp [RouteState.liveSupply]
        nativeSumMatches := by simp [ho, RouteState.nativeSum, AssocMap.sumVals]
        exposureBounded := by simp [RouteState.cappedExposure, RouteState.reservedExport, AssocMap.sumVals]
        nativeNoDup := by simp [ho, AssocMap.NoDupKeys, AssocMap.lookup]
        nativeAllPos := by simp [ho, AssocMap.AllPosVals, hopos]
        resNoDup := by simp [AssocMap.NoDupKeys]
        resAllPos := by simp [AssocMap.AllPosVals]
        entNoDup := by simp [AssocMap.NoDupKeys]
        entAllPos := by simp [AssocMap.AllPosVals]
        pktNoDup := by simp [AssocMap.NoDupKeys]
        pktAllValid := by simp [AllValidPackets]
        resEntDisjoint := by intro k hk; simp [AssocMap.lookup] at hk
        issueCapBounded := by intro _; simp [AssocMap.sumVals]
        redeemCapBounded := by intro _; simp
      }

/-! ## Route Actions & Executable Transition Function -/

inductive RouteAction where
  | orderReserve (reservationId : String) (mintAmount : Nat)
  | orderReleaseReservation (reservationId : String)
  | orderReleaseEntitlement (reservationId : String)
  | primarySubscribeV2 (reservationId subscriber : String) (baseValue : Nat)
  | primaryRedeem (owner : String) (amount baseValue : Nat)
  | exportDebitEntitled (packetHash reservationId owner ethRecipient : String) (amount : Nat)
      (allowDisabledLiveValueReplay : Bool)
  | exportDebitOpening (packetHash owner ethRecipient : String) (amount : Nat)
      (allowDisabledLiveValueReplay : Bool)
  | refundSource (packetHash : String)
  | destinationConsume (packetHash : String) (allowDisabledLiveValueReplay : Bool)
  | returnImport (recipient : String) (amount : Nat)
  | privatePrimaryIssue (reservationId subscriber : String) (mintAmount baseValue : Nat)
  | privatePrimaryRedeem (owner : String) (amount baseValue : Nat)
  | pauseToggle (newPaused : Bool)
  | b23FacilityCreditMintedInventory (toWallet : String) (amount : Nat)
  | b23FacilityCreditMintedInventoryV1 (toWallet : String) (amount : Nat)
  | b23FacilityTransferOfferInventory (fromWallet toWallet : String) (amount : Nat)
  | legacyPrimarySubscribe (subscriber : String) (settlementValue price : Nat)
      (allowDisabledLiveValueReplay : Bool)
  deriving Repr, DecidableEq

/-- Predicate distinguishing core `nav_vault_asset_execution.rs` route transitions
    (and the gated `navcoin_vault_safety_v1` B23 credit, which checks the route like
    them) from the legacy `b23_facility_credit_minted_inventory` hook (`b23_facility.rs`). -/
def RouteAction.isCoreRouteAction : RouteAction → Bool
  | .b23FacilityCreditMintedInventory _ _ => false
  | _ => true

/-- Models `ensure_pftl_uniswap_route_live` (`nav_vault_asset_execution.rs`). -/
def ensureRouteLive (s : RouteState) : Bool :=
  !s.paused && s.liveValueEnabled

/-- Models `ensure_pftl_uniswap_route_live` called with the compatibility flag
    `allow_legacy_pftl_uniswap_disabled_live_value_replay`. The flag is set only when a
    node replays archived blocks. It lets a route whose live value is disabled pass; it
    never lets a paused route pass. Three handlers take it: the legacy primary subscribe,
    export debit and destination consume. -/
def ensureRouteLiveReplay (s : RouteState) (allowDisabledLiveValueReplay : Bool) : Bool :=
  !s.paused && (s.liveValueEnabled || allowDisabledLiveValueReplay)

/-- Executable state transition function modelling `nav_vault_asset_execution.rs`
    and `b23_facility.rs`. -/
def step (s : RouteState) (act : RouteAction) : Except String RouteState :=
  match act with
  | .orderReserve resId mintAmount =>
    if !ensureRouteLive s then
      Except.error "pftl_uniswap_route_paused"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if mintAmount == 0 then
      Except.error "pftl_uniswap_reservation_bounds"
    else if AssocMap.contains s.activeReservations resId || AssocMap.contains s.exportEntitlements resId then
      Except.error "duplicate_pftl_uniswap_reservation"
    else if s.issueCapacityUsed + AssocMap.sumVals s.activeReservations + mintAmount > s.issueCapacity then
      Except.error "pftl_uniswap_issue_capacity_exceeded"
    else if s.cappedExposure + s.reservedExport + mintAmount > s.routeSupplyCap then
      Except.error "pftl_uniswap_route_supply_cap_exceeded"
    else
      Except.ok {
        s with
        activeReservations := AssocMap.upsert s.activeReservations resId mintAmount
      }

  | .orderReleaseReservation resId =>
    if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else
      match AssocMap.lookup s.activeReservations resId with
      | none => Except.error "missing_pftl_uniswap_reservation"
      | some _ =>
        Except.ok {
          s with
          activeReservations := AssocMap.remove s.activeReservations resId
        }

  | .orderReleaseEntitlement resId =>
    if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else
      match AssocMap.lookup s.exportEntitlements resId with
      | none => Except.error "missing_pftl_uniswap_reservation"
      | some _ =>
        Except.ok {
          s with
          exportEntitlements := AssocMap.remove s.exportEntitlements resId
        }

  | .primarySubscribeV2 resId subscriber baseValue =>
    if !ensureRouteLive s then
      Except.error "pftl_uniswap_route_paused"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else
      match AssocMap.lookup s.activeReservations resId with
      | none => Except.error "missing_pftl_uniswap_reservation"
      | some mintAmount =>
        Except.ok {
          s with
          authorizedValidSupply := s.authorizedValidSupply + mintAmount
          pftlSpendableSupply := s.pftlSpendableSupply + mintAmount
          nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances subscriber mintAmount
          settlementReserve := s.settlementReserve + baseValue
          activeReservations := AssocMap.remove s.activeReservations resId
          exportEntitlements := AssocMap.upsert s.exportEntitlements resId mintAmount
          issueCapacityUsed := s.issueCapacityUsed + mintAmount
        }

  | .primaryRedeem owner amount baseValue =>
    if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if amount == 0 then
      Except.error "pftl_uniswap_redemption_policy_mismatch"
    else if s.redeemCapacityUsed + amount > s.redeemCapacity then
      Except.error "pftl_uniswap_redeem_capacity_exceeded"
    else if s.settlementReserve < baseValue then
      Except.error "pftl_uniswap_redemption_unavailable"
    else
      match AssocMap.debit s.nativeSpendableBalances owner amount with
      | none => Except.error "insufficient_pftl_uniswap_wallet_balance"
      | some nb' =>
        Except.ok {
          s with
          authorizedValidSupply := s.authorizedValidSupply - amount
          pftlSpendableSupply := s.pftlSpendableSupply - amount
          nativeSpendableBalances := nb'
          settlementReserve := s.settlementReserve - baseValue
          redeemCapacityUsed := s.redeemCapacityUsed + amount
        }

  | .exportDebitEntitled packetHash resId owner ethRecip amount allowReplay =>
    if !ensureRouteLiveReplay s allowReplay then
      Except.error "pftl_uniswap_route_paused"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if amount == 0 || amount > s.packetNotionalCap then
      Except.error "pftl_uniswap_packet_cap_exceeded"
    else if AssocMap.contains s.exportPackets packetHash then
      Except.error "duplicate_pftl_uniswap_export_packet"
    else
      match AssocMap.lookup s.exportEntitlements resId with
      | none => Except.error "missing_pftl_uniswap_export_entitlement"
      | some rem =>
        if amount > rem then
          Except.error "pftl_uniswap_export_entitlement_mismatch"
        else
          match AssocMap.debit s.nativeSpendableBalances owner amount with
          | none => Except.error "insufficient_pftl_uniswap_wallet_balance"
          | some nb' =>
            let ents' :=
              if rem == amount then AssocMap.remove s.exportEntitlements resId
              else AssocMap.upsert s.exportEntitlements resId (rem - amount)
            let pkt : ExportPacket := {
              packetHash := packetHash
              sourceWallet := owner
              ethRecipient := ethRecip
              amountAtoms := amount
              status := .sourceDebited
            }
            Except.ok {
              s with
              pftlSpendableSupply := s.pftlSpendableSupply - amount
              nativeSpendableBalances := nb'
              outstandingBridgeClaims := s.outstandingBridgeClaims + amount
              exportEntitlements := ents'
              exportPackets := AssocMap.upsert s.exportPackets packetHash pkt
            }

  | .exportDebitOpening packetHash owner ethRecip amount allowReplay =>
    if !ensureRouteLiveReplay s allowReplay then
      Except.error "pftl_uniswap_route_paused"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if amount == 0 || amount > s.packetNotionalCap then
      Except.error "pftl_uniswap_packet_cap_exceeded"
    else if AssocMap.contains s.exportPackets packetHash then
      Except.error "duplicate_pftl_uniswap_export_packet"
    else if !s.activeReservations.isEmpty || !s.exportEntitlements.isEmpty then
      Except.error "pftl_uniswap_export_entitlement_required"
    else if s.ethereumSpendableSupply + s.outstandingBridgeClaims + amount > s.routeSupplyCap then
      Except.error "pftl_uniswap_route_supply_cap_exceeded"
    else
      match AssocMap.debit s.nativeSpendableBalances owner amount with
      | none => Except.error "insufficient_pftl_uniswap_wallet_balance"
      | some nb' =>
        let pkt : ExportPacket := {
          packetHash := packetHash
          sourceWallet := owner
          ethRecipient := ethRecip
          amountAtoms := amount
          status := .sourceDebited
        }
        Except.ok {
          s with
          pftlSpendableSupply := s.pftlSpendableSupply - amount
          nativeSpendableBalances := nb'
          outstandingBridgeClaims := s.outstandingBridgeClaims + amount
          exportPackets := AssocMap.upsert s.exportPackets packetHash pkt
        }

  | .refundSource packetHash =>
    match AssocMap.lookup s.exportPackets packetHash with
    | none => Except.error "unknown_pftl_uniswap_export_packet"
    | some pkt =>
      if pkt.status != .sourceDebited then
        Except.error "pftl_uniswap_packet_not_refundable"
      else if pkt.amountAtoms > s.outstandingBridgeClaims then
        Except.error "pftl_uniswap_claim_underflow"
      else
        let refunded := { pkt with status := .sourceRefunded }
        Except.ok {
          s with
          outstandingBridgeClaims := s.outstandingBridgeClaims - pkt.amountAtoms
          pftlSpendableSupply := s.pftlSpendableSupply + pkt.amountAtoms
          nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances pkt.sourceWallet pkt.amountAtoms
          exportPackets := AssocMap.upsert s.exportPackets packetHash refunded
        }

  | .destinationConsume packetHash allowReplay =>
    if !ensureRouteLiveReplay s allowReplay then
      Except.error "pftl_uniswap_route_paused"
    else
      match AssocMap.lookup s.exportPackets packetHash with
      | none => Except.error "unknown_pftl_uniswap_export_packet"
      | some pkt =>
        if pkt.status != .sourceDebited then
          Except.error "pftl_uniswap_packet_not_consumable"
        else if pkt.amountAtoms > s.outstandingBridgeClaims then
          Except.error "pftl_uniswap_claim_underflow"
        else
          let consumed := { pkt with status := .destinationConsumed }
          Except.ok {
            s with
            outstandingBridgeClaims := s.outstandingBridgeClaims - pkt.amountAtoms
            ethereumSpendableSupply := s.ethereumSpendableSupply + pkt.amountAtoms
            exportPackets := AssocMap.upsert s.exportPackets packetHash consumed
          }

  | .returnImport recipient amount =>
    if amount == 0 then
      Except.error "bad_pftl_uniswap_return_import"
    else if amount > s.ethereumSpendableSupply then
      Except.error "insufficient_pftl_uniswap_ethereum_supply"
    else
      Except.ok {
        s with
        ethereumSpendableSupply := s.ethereumSpendableSupply - amount
        pftlSpendableSupply := s.pftlSpendableSupply + amount
        nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances recipient amount
      }

  | .privatePrimaryIssue resId subscriber mintAmount baseValue =>
    if !ensureRouteLive s then
      Except.error "pftl_uniswap_route_paused"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if mintAmount == 0 then
      Except.error "pftl_uniswap_private_primary_policy_mismatch"
    else if AssocMap.contains s.activeReservations resId || AssocMap.contains s.exportEntitlements resId then
      Except.error "pftl_uniswap_private_primary_reservation_replay"
    else if s.issueCapacityUsed + AssocMap.sumVals s.activeReservations + mintAmount > s.issueCapacity then
      Except.error "pftl_uniswap_issue_capacity_exceeded"
    else if s.cappedExposure + s.reservedExport + mintAmount > s.routeSupplyCap then
      Except.error "pftl_uniswap_route_supply_cap_exceeded"
    else
      Except.ok {
        s with
        authorizedValidSupply := s.authorizedValidSupply + mintAmount
        pftlSpendableSupply := s.pftlSpendableSupply + mintAmount
        nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances subscriber mintAmount
        settlementReserve := s.settlementReserve + baseValue
        exportEntitlements := AssocMap.upsert s.exportEntitlements resId mintAmount
        issueCapacityUsed := s.issueCapacityUsed + mintAmount
      }

  | .privatePrimaryRedeem owner amount baseValue =>
    if s.b23FacilityEnabled then
      Except.error "pftl_uniswap_private_redemption_disabled"
    else if !s.isV2 then
      Except.error "pftl_uniswap_v2_required"
    else if amount == 0 then
      Except.error "pftl_uniswap_private_redemption_policy_mismatch"
    else if s.redeemCapacityUsed + amount > s.redeemCapacity then
      Except.error "pftl_uniswap_redeem_capacity_exceeded"
    else if s.settlementReserve < baseValue then
      Except.error "pftl_uniswap_private_redemption_unavailable"
    else
      match AssocMap.debit s.nativeSpendableBalances owner amount with
      | none => Except.error "insufficient_pftl_uniswap_wallet_balance"
      | some nb' =>
        Except.ok {
          s with
          authorizedValidSupply := s.authorizedValidSupply - amount
          pftlSpendableSupply := s.pftlSpendableSupply - amount
          nativeSpendableBalances := nb'
          settlementReserve := s.settlementReserve - baseValue
          redeemCapacityUsed := s.redeemCapacityUsed + amount
        }

  | .pauseToggle newPaused =>
    if s.paused == newPaused then
      Except.error "pftl_uniswap_route_pause_noop"
    else if !newPaused && !s.liveValueEnabled then
      Except.error "pftl_uniswap_route_resume_disabled"
    else
      Except.ok { s with paused := newPaused }

  | .b23FacilityCreditMintedInventory toWallet amount =>
    -- Legacy rule (before `navcoin_vault_safety_v1`): no pause/live check.
    if !s.b23FacilityEnabled || !s.isV2 then
      Except.error "b23_facility_not_enabled"
    else if amount == 0 then
      Except.error "bad_pftl_uniswap_route"
    else
      Except.ok {
        s with
        authorizedValidSupply := s.authorizedValidSupply + amount
        pftlSpendableSupply := s.pftlSpendableSupply + amount
        nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances toWallet amount
      }

  | .b23FacilityCreditMintedInventoryV1 toWallet amount =>
    -- From `navcoin_vault_safety_v1`: `ensure_pftl_uniswap_route_live` first.
    if !ensureRouteLive s then
      Except.error "pftl_uniswap_route_paused"
    else if !s.b23FacilityEnabled || !s.isV2 then
      Except.error "b23_facility_not_enabled"
    else if amount == 0 then
      Except.error "bad_pftl_uniswap_route"
    else
      Except.ok {
        s with
        authorizedValidSupply := s.authorizedValidSupply + amount
        pftlSpendableSupply := s.pftlSpendableSupply + amount
        nativeSpendableBalances := AssocMap.credit s.nativeSpendableBalances toWallet amount
      }

  | .b23FacilityTransferOfferInventory fromWallet toWallet amount =>
    if !s.b23FacilityEnabled then
      Except.error "b23_facility_not_enabled"
    else if amount == 0 then
      Except.error "bad_pftl_uniswap_route"
    else
      match AssocMap.debit s.nativeSpendableBalances fromWallet amount with
      | none => Except.error "insufficient_pftl_uniswap_wallet_balance"
      | some nb1 =>
        Except.ok {
          s with
          nativeSpendableBalances := AssocMap.credit nb1 toWallet amount
        }

  | .legacyPrimarySubscribe subscriber settlementValue price allowReplay =>
    -- `apply_pftl_uniswap_primary_subscribe` (the v1 operation): no reservation, no policy
    -- multiplier, no issue capacity. `price` is the ledger-derived settlement atoms per
    -- NAV atom and is a free input here.
    if !ensureRouteLiveReplay s allowReplay then
      Except.error "pftl_uniswap_route_paused"
    else if price == 0 then
      Except.error "pftl_uniswap_price_zero"
    else if settlementValue / price == 0 then
      Except.error "subscription_mints_zero_nav"
    else if s.authorizedValidSupply + settlementValue / price > s.routeSupplyCap then
      Except.error "pftl_uniswap_route_supply_cap_exceeded"
    else
      Except.ok {
        s with
        authorizedValidSupply := s.authorizedValidSupply + settlementValue / price
        pftlSpendableSupply := s.pftlSpendableSupply + settlementValue / price
        nativeSpendableBalances :=
          AssocMap.credit s.nativeSpendableBalances subscriber (settlementValue / price)
        settlementReserve := s.settlementReserve + settlementValue / price * price
      }

/-- Execute a finite trace of route transitions. -/
def steps (s : RouteState) (trace : List RouteAction) : Except String RouteState :=
  match trace with
  | [] => Except.ok s
  | act :: rest => do
    let s' ← step s act
    steps s' rest

/-! ## Small Helper to Extract `lookup = none` from `contains = false` -/

private theorem lookup_eq_none_of_contains_false {α : Type} {m : List (String × α)} {k : String}
    (h : AssocMap.contains m k = false) : AssocMap.lookup m k = none := by
  unfold AssocMap.contains at h
  cases hlk : AssocMap.lookup m k with
  | none => rfl
  | some _ => simp [hlk] at h

/-! ## Inductive Invariant Preservation Theorems (Every Single Transition!) -/

theorem orderReserve_preserves_valid {s s' : RouteState} {resId : String} {mintAmount : Nat}
    (hv : s.Valid) (hstep : step s (.orderReserve resId mintAmount) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2 hnz hdup hicap hrcap
  injection hstep with hs; subst hs
  have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
  have hpos : mintAmount > 0 := by cases mintAmount with | zero => simp at hnz | succ _ => omega
  have hfreshRes : AssocMap.lookup s.activeReservations resId = none := by
    have hc : AssocMap.contains s.activeReservations resId = false := by
      cases h1 : AssocMap.contains s.activeReservations resId <;> simp [h1] at hdup ⊢
    exact lookup_eq_none_of_contains_false hc
  have hfreshEnt : AssocMap.lookup s.exportEntitlements resId = none := by
    have hc : AssocMap.contains s.exportEntitlements resId = false := by
      cases h2 : AssocMap.contains s.exportEntitlements resId <;> simp [h2] at hdup ⊢
    exact lookup_eq_none_of_contains_false hc
  have hsumRes := AssocMap.sumVals_upsert_none mintAmount hfreshRes
  refine {
    capsPos := hv.capsPos
    supplyConserved := hv.supplyConserved
    nativeSumMatches := hv.nativeSumMatches
    exposureBounded := by
      simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hrcap ⊢
      rw [hsumRes]; omega
    nativeNoDup := hv.nativeNoDup
    nativeAllPos := hv.nativeAllPos
    resNoDup := AssocMap.noDupKeys_upsert hv.resNoDup resId mintAmount
    resAllPos := AssocMap.allPosVals_upsert hv.resAllPos resId hpos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := disjointKeys_upsert_left hv.resEntDisjoint mintAmount hfreshEnt
    issueCapBounded := by intro _; dsimp only; rw [hsumRes]; omega
    redeemCapBounded := hv.redeemCapBounded
  }

theorem orderReleaseReservation_preserves_valid {s s' : RouteState} {resId : String}
    (hv : s.Valid) (hstep : step s (.orderReleaseReservation resId) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  rename_i hv2
  cases hlk : AssocMap.lookup s.activeReservations resId with
  | none => rw [hlk] at hstep; contradiction
  | some amt =>
    rw [hlk] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have hsumRem := AssocMap.sumVals_remove_some hlk
    refine {
      capsPos := hv.capsPos
      supplyConserved := hv.supplyConserved
      nativeSumMatches := hv.nativeSumMatches
      exposureBounded := by
        have hb := hv.exposureBounded
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
        omega
      nativeNoDup := hv.nativeNoDup
      nativeAllPos := hv.nativeAllPos
      resNoDup := AssocMap.noDupKeys_remove hv.resNoDup resId
      resAllPos := AssocMap.allPosVals_remove hv.resAllPos resId
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint := disjointKeys_remove_left hv.resEntDisjoint hv.resNoDup resId
      issueCapBounded := by
        intro _
        dsimp only
        have hi := hv.issueCapBounded hv2'
        omega
      redeemCapBounded := hv.redeemCapBounded
    }

theorem orderReleaseEntitlement_preserves_valid {s s' : RouteState} {resId : String}
    (hv : s.Valid) (hstep : step s (.orderReleaseEntitlement resId) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  rename_i hv2
  cases hlk : AssocMap.lookup s.exportEntitlements resId with
  | none => rw [hlk] at hstep; contradiction
  | some amt =>
    rw [hlk] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have hsumRem := AssocMap.sumVals_remove_some hlk
    refine {
      capsPos := hv.capsPos
      supplyConserved := hv.supplyConserved
      nativeSumMatches := hv.nativeSumMatches
      exposureBounded := by
        have hb := hv.exposureBounded
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
        omega
      nativeNoDup := hv.nativeNoDup
      nativeAllPos := hv.nativeAllPos
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := AssocMap.noDupKeys_remove hv.entNoDup resId
      entAllPos := AssocMap.allPosVals_remove hv.entAllPos resId
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint := disjointKeys_remove_right hv.resEntDisjoint hv.entNoDup resId
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := hv.redeemCapBounded
    }

theorem primarySubscribeV2_preserves_valid {s s' : RouteState}
    {resId subscriber : String} {baseValue : Nat}
    (hv : s.Valid) (hstep : step s (.primarySubscribeV2 resId subscriber baseValue) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2
  cases hlk : AssocMap.lookup s.activeReservations resId with
  | none => rw [hlk] at hstep; contradiction
  | some mintAmount =>
    rw [hlk] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have hpos : mintAmount > 0 := AssocMap.lookup_pos_of_allPosVals hv.resAllPos hlk
    have hfreshEnt : AssocMap.lookup s.exportEntitlements resId = none :=
      hv.resEntDisjoint resId (by rw [hlk]; simp)
    have hsumRem := AssocMap.sumVals_remove_some hlk
    have hsumEnt := AssocMap.sumVals_upsert_none mintAmount hfreshEnt
    have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances subscriber mintAmount
    refine {
      capsPos := hv.capsPos
      supplyConserved := by
        have hc := hv.supplyConserved
        simp only [RouteState.liveSupply] at hc ⊢
        omega
      nativeSumMatches := by
        have hn := hv.nativeSumMatches
        simp only [RouteState.nativeSum] at hn ⊢
        rw [hsumCred]; omega
      exposureBounded := by
        have hb := hv.exposureBounded
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
        rw [hsumEnt]; omega
      nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup subscriber mintAmount
      nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos subscriber hpos
      resNoDup := AssocMap.noDupKeys_remove hv.resNoDup resId
      resAllPos := AssocMap.allPosVals_remove hv.resAllPos resId
      entNoDup := AssocMap.noDupKeys_upsert hv.entNoDup resId mintAmount
      entAllPos := AssocMap.allPosVals_upsert hv.entAllPos resId hpos
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint :=
        disjointKeys_upsert_right
          (disjointKeys_remove_left hv.resEntDisjoint hv.resNoDup resId)
          mintAmount
          (AssocMap.lookup_remove_self hv.resNoDup resId)
      issueCapBounded := by
        intro _
        dsimp only
        have hi := hv.issueCapBounded hv2'
        omega
      redeemCapBounded := hv.redeemCapBounded
    }

theorem primaryRedeem_preserves_valid {s s' : RouteState}
    {owner : String} {amount baseValue : Nat}
    (hv : s.Valid) (hstep : step s (.primaryRedeem owner amount baseValue) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i hv2 _ hrcap _
  cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
  | none => rw [hdeb] at hstep; contradiction
  | some nb' =>
    rw [hdeb] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have ⟨hle_sum, hsum_deb, hnd', hpos'⟩ := AssocMap.debit_spec hv.nativeNoDup hv.nativeAllPos hdeb
    have hn := hv.nativeSumMatches
    have hc := hv.supplyConserved
    simp only [RouteState.nativeSum] at hn
    simp only [RouteState.liveSupply] at hc
    refine {
      capsPos := hv.capsPos
      supplyConserved := by simp only [RouteState.liveSupply]; omega
      nativeSumMatches := by simp only [RouteState.nativeSum]; omega
      exposureBounded := by
        have hb := hv.exposureBounded
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
        exact hb
      nativeNoDup := hnd'
      nativeAllPos := hpos'
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := by intro _; dsimp only; omega
    }

theorem exportDebitEntitled_preserves_valid {s s' : RouteState}
    {packetHash resId owner ethRecip : String} {amount : Nat} {allowReplay : Bool}
    (hv : s.Valid)
    (hstep : step s (.exportDebitEntitled packetHash resId owner ethRecip amount allowReplay) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2 hamt _
  cases hlk : AssocMap.lookup s.exportEntitlements resId with
  | none => rw [hlk] at hstep; contradiction
  | some rem =>
    rw [hlk] at hstep
    dsimp only at hstep
    split at hstep; · contradiction
    rename_i hle_rem
    cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
    | none => rw [hdeb] at hstep; contradiction
    | some nb' =>
      rw [hdeb] at hstep
      dsimp only at hstep
      injection hstep with hs; subst hs
      have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
      have hapos : amount > 0 := by cases amount with | zero => simp at hamt | succ _ => omega
      have ⟨hle_sum, hsum_deb, hnd', hpos'⟩ := AssocMap.debit_spec hv.nativeNoDup hv.nativeAllPos hdeb
      have hn := hv.nativeSumMatches
      have hc := hv.supplyConserved
      have hb := hv.exposureBounded
      simp only [RouteState.nativeSum] at hn
      simp only [RouteState.liveSupply] at hc
      simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb
      have hfreshRes : AssocMap.lookup s.activeReservations resId = none := by
        cases hr : AssocMap.lookup s.activeReservations resId with
        | none => rfl
        | some _ =>
          have hcontra := hv.resEntDisjoint resId (by rw [hr]; simp)
          rw [hlk] at hcontra; contradiction
      by_cases heq : (rem == amount) = true
      · have hreq : rem = amount := eq_of_beq heq
        subst hreq
        have hsumRem := AssocMap.sumVals_remove_some hlk
        refine {
          capsPos := hv.capsPos
          supplyConserved := by simp only [RouteState.liveSupply]; omega
          nativeSumMatches := by simp only [RouteState.nativeSum]; omega
          exposureBounded := by
            simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte,
              heq]
            omega
          nativeNoDup := hnd'
          nativeAllPos := hpos'
          resNoDup := hv.resNoDup
          resAllPos := hv.resAllPos
          entNoDup := by simp only [heq, ↓reduceIte]; exact AssocMap.noDupKeys_remove hv.entNoDup resId
          entAllPos := by simp only [heq, ↓reduceIte]; exact AssocMap.allPosVals_remove hv.entAllPos resId
          pktNoDup := AssocMap.noDupKeys_upsert hv.pktNoDup packetHash _
          pktAllValid := allValidPackets_upsert hv.pktAllValid packetHash _ ⟨rfl, hapos⟩
          resEntDisjoint := by
            simp only [heq, ↓reduceIte]
            exact disjointKeys_remove_right hv.resEntDisjoint hv.entNoDup resId
          issueCapBounded := hv.issueCapBounded
          redeemCapBounded := hv.redeemCapBounded
        }
      · have hpos_diff : rem - amount > 0 := by
          have hne : rem ≠ amount := by intro h; subst h; simp at heq
          omega
        have hsumUp := AssocMap.sumVals_upsert_some (rem - amount) hlk
        refine {
          capsPos := hv.capsPos
          supplyConserved := by simp only [RouteState.liveSupply]; omega
          nativeSumMatches := by simp only [RouteState.nativeSum]; omega
          exposureBounded := by
            simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte,
              heq, Bool.false_eq_true]
            omega
          nativeNoDup := hnd'
          nativeAllPos := hpos'
          resNoDup := hv.resNoDup
          resAllPos := hv.resAllPos
          entNoDup := by
            simp only [heq, Bool.false_eq_true, ↓reduceIte]
            exact AssocMap.noDupKeys_upsert hv.entNoDup resId (rem - amount)
          entAllPos := by
            simp only [heq, Bool.false_eq_true, ↓reduceIte]
            exact AssocMap.allPosVals_upsert hv.entAllPos resId hpos_diff
          pktNoDup := AssocMap.noDupKeys_upsert hv.pktNoDup packetHash _
          pktAllValid := allValidPackets_upsert hv.pktAllValid packetHash _ ⟨rfl, hapos⟩
          resEntDisjoint := by
            simp only [heq, Bool.false_eq_true, ↓reduceIte]
            exact disjointKeys_upsert_right hv.resEntDisjoint (rem - amount) hfreshRes
          issueCapBounded := hv.issueCapBounded
          redeemCapBounded := hv.redeemCapBounded
        }

theorem exportDebitOpening_preserves_valid {s s' : RouteState}
    {packetHash owner ethRecip : String} {amount : Nat} {allowReplay : Bool}
    (hv : s.Valid)
    (hstep : step s (.exportDebitOpening packetHash owner ethRecip amount allowReplay) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2 hamt _ hempty hcap
  cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
  | none => rw [hdeb] at hstep; contradiction
  | some nb' =>
    rw [hdeb] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have hapos : amount > 0 := by cases amount with | zero => simp at hamt | succ _ => omega
    have hresEmpty : s.activeReservations = [] := by
      cases hr : s.activeReservations with | nil => rfl | cons _ _ => simp [hr] at hempty
    have hentEmpty : s.exportEntitlements = [] := by
      cases he : s.exportEntitlements with | nil => rfl | cons _ _ => simp [he] at hempty
    have ⟨hle_sum, hsum_deb, hnd', hpos'⟩ := AssocMap.debit_spec hv.nativeNoDup hv.nativeAllPos hdeb
    have hn := hv.nativeSumMatches
    have hc := hv.supplyConserved
    simp only [RouteState.nativeSum] at hn
    simp only [RouteState.liveSupply] at hc
    refine {
      capsPos := hv.capsPos
      supplyConserved := by simp only [RouteState.liveSupply]; omega
      nativeSumMatches := by simp only [RouteState.nativeSum]; omega
      exposureBounded := by
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte,
          hresEmpty, hentEmpty, AssocMap.sumVals]
        omega
      nativeNoDup := hnd'
      nativeAllPos := hpos'
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := AssocMap.noDupKeys_upsert hv.pktNoDup packetHash _
      pktAllValid := allValidPackets_upsert hv.pktAllValid packetHash _ ⟨rfl, hapos⟩
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := hv.redeemCapBounded
    }

theorem refundSource_preserves_valid {s s' : RouteState} {packetHash : String}
    (hv : s.Valid) (hstep : step s (.refundSource packetHash) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  cases hlk : AssocMap.lookup s.exportPackets packetHash with
  | none => rw [hlk] at hstep; contradiction
  | some pkt =>
    rw [hlk] at hstep
    dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    rename_i _ hle_claims
    injection hstep with hs; subst hs
    have ⟨hpkt_hash, hpkt_pos⟩ := lookup_validPacket hv.pktAllValid hlk
    have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances pkt.sourceWallet pkt.amountAtoms
    have hc := hv.supplyConserved
    have hn := hv.nativeSumMatches
    have hb := hv.exposureBounded
    simp only [RouteState.liveSupply] at hc
    simp only [RouteState.nativeSum] at hn
    refine {
      capsPos := hv.capsPos
      supplyConserved := by simp only [RouteState.liveSupply]; omega
      nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
      exposureBounded := by
        cases hv2 : s.isV2 <;>
          simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2, Bool.false_eq_true, ↓reduceIte] at hb ⊢ <;>
          omega
      nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup pkt.sourceWallet pkt.amountAtoms
      nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos pkt.sourceWallet hpkt_pos
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := AssocMap.noDupKeys_upsert hv.pktNoDup packetHash _
      pktAllValid := allValidPackets_upsert hv.pktAllValid packetHash _ ⟨hpkt_hash, hpkt_pos⟩
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := hv.redeemCapBounded
    }

theorem destinationConsume_preserves_valid {s s' : RouteState} {packetHash : String}
    {allowReplay : Bool}
    (hv : s.Valid) (hstep : step s (.destinationConsume packetHash allowReplay) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  cases hlk : AssocMap.lookup s.exportPackets packetHash with
  | none => rw [hlk] at hstep; contradiction
  | some pkt =>
    rw [hlk] at hstep
    dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    rename_i _ _ hle_claims
    injection hstep with hs; subst hs
    have ⟨hpkt_hash, hpkt_pos⟩ := lookup_validPacket hv.pktAllValid hlk
    have hc := hv.supplyConserved
    have hb := hv.exposureBounded
    simp only [RouteState.liveSupply] at hc
    refine {
      capsPos := hv.capsPos
      supplyConserved := by simp only [RouteState.liveSupply]; omega
      nativeSumMatches := hv.nativeSumMatches
      exposureBounded := by
        cases hv2 : s.isV2 <;>
          simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2, Bool.false_eq_true, ↓reduceIte] at hb ⊢ <;>
          omega
      nativeNoDup := hv.nativeNoDup
      nativeAllPos := hv.nativeAllPos
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := AssocMap.noDupKeys_upsert hv.pktNoDup packetHash _
      pktAllValid := allValidPackets_upsert hv.pktAllValid packetHash _ ⟨hpkt_hash, hpkt_pos⟩
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := hv.redeemCapBounded
    }

theorem returnImport_preserves_valid {s s' : RouteState} {recipient : String} {amount : Nat}
    (hv : s.Valid) (hstep : step s (.returnImport recipient amount) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i hnz hle_eth
  injection hstep with hs; subst hs
  have hpos : amount > 0 := by cases amount with | zero => simp at hnz | succ _ => omega
  have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances recipient amount
  have hc := hv.supplyConserved
  have hn := hv.nativeSumMatches
  have hb := hv.exposureBounded
  simp only [RouteState.liveSupply] at hc
  simp only [RouteState.nativeSum] at hn
  refine {
    capsPos := hv.capsPos
    supplyConserved := by simp only [RouteState.liveSupply]; omega
    nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
    exposureBounded := by
      cases hv2 : s.isV2 <;>
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2, Bool.false_eq_true, ↓reduceIte] at hb ⊢ <;>
        omega
    nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup recipient amount
    nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos recipient hpos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := hv.resEntDisjoint
    issueCapBounded := hv.issueCapBounded
    redeemCapBounded := hv.redeemCapBounded
  }

theorem privatePrimaryIssue_preserves_valid {s s' : RouteState}
    {resId subscriber : String} {mintAmount baseValue : Nat}
    (hv : s.Valid)
    (hstep : step s (.privatePrimaryIssue resId subscriber mintAmount baseValue) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2 hnz hdup hicap hrcap
  injection hstep with hs; subst hs
  have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
  have hpos : mintAmount > 0 := by cases mintAmount with | zero => simp at hnz | succ _ => omega
  have hfreshRes : AssocMap.lookup s.activeReservations resId = none := by
    have hc : AssocMap.contains s.activeReservations resId = false := by
      cases h1 : AssocMap.contains s.activeReservations resId <;> simp [h1] at hdup ⊢
    exact lookup_eq_none_of_contains_false hc
  have hfreshEnt : AssocMap.lookup s.exportEntitlements resId = none := by
    have hc : AssocMap.contains s.exportEntitlements resId = false := by
      cases h2 : AssocMap.contains s.exportEntitlements resId <;> simp [h2] at hdup ⊢
    exact lookup_eq_none_of_contains_false hc
  have hsumEnt := AssocMap.sumVals_upsert_none mintAmount hfreshEnt
  have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances subscriber mintAmount
  have hc := hv.supplyConserved
  have hn := hv.nativeSumMatches
  simp only [RouteState.liveSupply] at hc
  simp only [RouteState.nativeSum] at hn
  refine {
    capsPos := hv.capsPos
    supplyConserved := by simp only [RouteState.liveSupply]; omega
    nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
    exposureBounded := by
      simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hrcap ⊢
      rw [hsumEnt]; omega
    nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup subscriber mintAmount
    nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos subscriber hpos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := AssocMap.noDupKeys_upsert hv.entNoDup resId mintAmount
    entAllPos := AssocMap.allPosVals_upsert hv.entAllPos resId hpos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := disjointKeys_upsert_right hv.resEntDisjoint mintAmount hfreshRes
    issueCapBounded := by intro _; dsimp only; omega
    redeemCapBounded := hv.redeemCapBounded
  }

theorem privatePrimaryRedeem_preserves_valid {s s' : RouteState}
    {owner : String} {amount baseValue : Nat}
    (hv : s.Valid)
    (hstep : step s (.privatePrimaryRedeem owner amount baseValue) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hv2 _ hrcap _
  cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
  | none => rw [hdeb] at hstep; contradiction
  | some nb' =>
    rw [hdeb] at hstep
    injection hstep with hs; subst hs
    have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hv2 ⊢
    have ⟨hle_sum, hsum_deb, hnd', hpos'⟩ := AssocMap.debit_spec hv.nativeNoDup hv.nativeAllPos hdeb
    have hn := hv.nativeSumMatches
    have hc := hv.supplyConserved
    simp only [RouteState.nativeSum] at hn
    simp only [RouteState.liveSupply] at hc
    refine {
      capsPos := hv.capsPos
      supplyConserved := by simp only [RouteState.liveSupply]; omega
      nativeSumMatches := by simp only [RouteState.nativeSum]; omega
      exposureBounded := by
        have hb := hv.exposureBounded
        simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
        exact hb
      nativeNoDup := hnd'
      nativeAllPos := hpos'
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := by intro _; dsimp only; omega
    }

theorem pauseToggle_preserves_valid {s s' : RouteState} {newPaused : Bool}
    (hv : s.Valid) (hstep : step s (.pauseToggle newPaused) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  injection hstep with hs; subst hs
  exact {
    capsPos := hv.capsPos
    supplyConserved := hv.supplyConserved
    nativeSumMatches := hv.nativeSumMatches
    exposureBounded := hv.exposureBounded
    nativeNoDup := hv.nativeNoDup
    nativeAllPos := hv.nativeAllPos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := hv.resEntDisjoint
    issueCapBounded := hv.issueCapBounded
    redeemCapBounded := hv.redeemCapBounded
  }

theorem b23FacilityCreditMintedInventory_preserves_valid {s s' : RouteState}
    {toWallet : String} {amount : Nat}
    (hv : s.Valid)
    (hstep : step s (.b23FacilityCreditMintedInventory toWallet amount) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i hen hnz
  injection hstep with hs; subst hs
  have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hen ⊢
  have hpos : amount > 0 := by cases amount with | zero => simp at hnz | succ _ => omega
  have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances toWallet amount
  have hc := hv.supplyConserved
  have hn := hv.nativeSumMatches
  have hb := hv.exposureBounded
  simp only [RouteState.liveSupply] at hc
  simp only [RouteState.nativeSum] at hn
  refine {
    capsPos := hv.capsPos
    supplyConserved := by simp only [RouteState.liveSupply]; omega
    nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
    exposureBounded := by
      simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
      exact hb
    nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup toWallet amount
    nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos toWallet hpos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := hv.resEntDisjoint
    issueCapBounded := hv.issueCapBounded
    redeemCapBounded := hv.redeemCapBounded
  }

theorem b23FacilityCreditMintedInventoryV1_preserves_valid {s s' : RouteState}
    {toWallet : String} {amount : Nat}
    (hv : s.Valid)
    (hstep : step s (.b23FacilityCreditMintedInventoryV1 toWallet amount) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i hen hnz
  injection hstep with hs; subst hs
  have hv2' : s.isV2 = true := by cases h : s.isV2 <;> simp [h] at hen ⊢
  have hpos : amount > 0 := by cases amount with | zero => simp at hnz | succ _ => omega
  have hsumCred := AssocMap.sumVals_credit s.nativeSpendableBalances toWallet amount
  have hc := hv.supplyConserved
  have hn := hv.nativeSumMatches
  have hb := hv.exposureBounded
  simp only [RouteState.liveSupply] at hc
  simp only [RouteState.nativeSum] at hn
  refine {
    capsPos := hv.capsPos
    supplyConserved := by simp only [RouteState.liveSupply]; omega
    nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
    exposureBounded := by
      simp only [RouteState.cappedExposure, RouteState.reservedExport, hv2', ↓reduceIte] at hb ⊢
      exact hb
    nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup toWallet amount
    nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos toWallet hpos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := hv.resEntDisjoint
    issueCapBounded := hv.issueCapBounded
    redeemCapBounded := hv.redeemCapBounded
  }

theorem b23FacilityTransferOfferInventory_preserves_valid {s s' : RouteState}
    {fromWallet toWallet : String} {amount : Nat}
    (hv : s.Valid)
    (hstep : step s (.b23FacilityTransferOfferInventory fromWallet toWallet amount) = Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hnz
  cases hdeb : AssocMap.debit s.nativeSpendableBalances fromWallet amount with
  | none => rw [hdeb] at hstep; contradiction
  | some nb1 =>
    rw [hdeb] at hstep
    injection hstep with hs; subst hs
    have hpos : amount > 0 := by cases amount with | zero => simp at hnz | succ _ => omega
    have ⟨_, hsum_deb, hnd1, hpos1⟩ := AssocMap.debit_spec hv.nativeNoDup hv.nativeAllPos hdeb
    have hsumCred := AssocMap.sumVals_credit nb1 toWallet amount
    have hn := hv.nativeSumMatches
    simp only [RouteState.nativeSum] at hn
    refine {
      capsPos := hv.capsPos
      supplyConserved := hv.supplyConserved
      nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
      exposureBounded := hv.exposureBounded
      nativeNoDup := AssocMap.noDupKeys_credit hnd1 toWallet amount
      nativeAllPos := AssocMap.allPosVals_credit hpos1 toWallet hpos
      resNoDup := hv.resNoDup
      resAllPos := hv.resAllPos
      entNoDup := hv.entNoDup
      entAllPos := hv.entAllPos
      pktNoDup := hv.pktNoDup
      pktAllValid := hv.pktAllValid
      resEntDisjoint := hv.resEntDisjoint
      issueCapBounded := hv.issueCapBounded
      redeemCapBounded := hv.redeemCapBounded
    }

theorem legacyPrimarySubscribe_preserves_valid {s s' : RouteState}
    {subscriber : String} {settlementValue price : Nat} {allowReplay : Bool}
    (hv : s.Valid)
    (hstep : step s (.legacyPrimarySubscribe subscriber settlementValue price allowReplay) =
      Except.ok s') :
    s'.Valid := by
  unfold step at hstep
  dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i _ hnz hcap
  injection hstep with hs; subst hs
  have hpos : settlementValue / price > 0 := by
    cases h : settlementValue / price with
    | zero => simp [h] at hnz
    | succ _ => omega
  have hsumCred :=
    AssocMap.sumVals_credit s.nativeSpendableBalances subscriber (settlementValue / price)
  have hc := hv.supplyConserved
  have hn := hv.nativeSumMatches
  have hb := hv.exposureBounded
  simp only [RouteState.liveSupply] at hc
  simp only [RouteState.nativeSum] at hn
  refine {
    capsPos := hv.capsPos
    supplyConserved := by simp only [RouteState.liveSupply]; omega
    nativeSumMatches := by simp only [RouteState.nativeSum]; rw [hsumCred]; omega
    exposureBounded := by
      simp only [RouteState.cappedExposure, RouteState.reservedExport] at hb ⊢
      cases hv2 : s.isV2 with
      | true => simp only [hv2, ↓reduceIte] at hb ⊢; exact hb
      | false => simp only [hv2, Bool.false_eq_true, ↓reduceIte] at hb ⊢; omega
    nativeNoDup := AssocMap.noDupKeys_credit hv.nativeNoDup subscriber _
    nativeAllPos := AssocMap.allPosVals_credit hv.nativeAllPos subscriber hpos
    resNoDup := hv.resNoDup
    resAllPos := hv.resAllPos
    entNoDup := hv.entNoDup
    entAllPos := hv.entAllPos
    pktNoDup := hv.pktNoDup
    pktAllValid := hv.pktAllValid
    resEntDisjoint := hv.resEntDisjoint
    issueCapBounded := hv.issueCapBounded
    redeemCapBounded := hv.redeemCapBounded
  }

/-- Master single-step inductive preservation theorem: EVERY transition preserves `RouteState.Valid`. -/
theorem step_preserves_valid {s s' : RouteState} {act : RouteAction}
    (hv : s.Valid) (hstep : step s act = Except.ok s') :
    s'.Valid := by
  cases act with
  | orderReserve _ _ => exact orderReserve_preserves_valid hv hstep
  | orderReleaseReservation _ => exact orderReleaseReservation_preserves_valid hv hstep
  | orderReleaseEntitlement _ => exact orderReleaseEntitlement_preserves_valid hv hstep
  | primarySubscribeV2 _ _ _ => exact primarySubscribeV2_preserves_valid hv hstep
  | primaryRedeem _ _ _ => exact primaryRedeem_preserves_valid hv hstep
  | exportDebitEntitled _ _ _ _ _ _ => exact exportDebitEntitled_preserves_valid hv hstep
  | exportDebitOpening _ _ _ _ _ => exact exportDebitOpening_preserves_valid hv hstep
  | refundSource _ => exact refundSource_preserves_valid hv hstep
  | destinationConsume _ _ => exact destinationConsume_preserves_valid hv hstep
  | returnImport _ _ => exact returnImport_preserves_valid hv hstep
  | privatePrimaryIssue _ _ _ _ => exact privatePrimaryIssue_preserves_valid hv hstep
  | privatePrimaryRedeem _ _ _ => exact privatePrimaryRedeem_preserves_valid hv hstep
  | pauseToggle _ => exact pauseToggle_preserves_valid hv hstep
  | b23FacilityCreditMintedInventory _ _ => exact b23FacilityCreditMintedInventory_preserves_valid hv hstep
  | b23FacilityCreditMintedInventoryV1 _ _ =>
    exact b23FacilityCreditMintedInventoryV1_preserves_valid hv hstep
  | b23FacilityTransferOfferInventory _ _ _ => exact b23FacilityTransferOfferInventory_preserves_valid hv hstep
  | legacyPrimarySubscribe _ _ _ _ => exact legacyPrimarySubscribe_preserves_valid hv hstep

/-- Master trace induction theorem: ANY arbitrary finite sequence of transitions
    starting from a valid state yields a valid state. -/
theorem steps_preserves_valid {s s' : RouteState} {trace : List RouteAction}
    (hv : s.Valid) (hsteps : steps s trace = Except.ok s') :
    s'.Valid := by
  induction trace generalizing s with
  | nil =>
    simp only [steps, Except.ok.injEq] at hsteps
    subst hsteps
    exact hv
  | cons act rest ih =>
    unfold steps at hsteps
    cases h1 : step s act with
    | error e =>
      simp [h1, bind, Except.bind] at hsteps
    | ok s1 =>
      simp only [h1, bind, Except.bind] at hsteps
      exact ih (step_preserves_valid hv h1) hsteps

/-! ## Bridge Conservation & Exposure Monotonicity Theorems -/

/-- Bridge transfers (`exportDebit*`, `refundSource`, `destinationConsume`, `returnImport`)
    never mint or burn global `authorizedValidSupply`. -/
theorem bridge_transitions_conserve_authorized_supply {s s' : RouteState} {act : RouteAction}
    (hbridge :
      (∃ ph r o e a f, act = .exportDebitEntitled ph r o e a f) ∨
      (∃ ph o e a f, act = .exportDebitOpening ph o e a f) ∨
      (∃ ph, act = .refundSource ph) ∨
      (∃ ph f, act = .destinationConsume ph f) ∨
      (∃ r a, act = .returnImport r a))
    (hstep : step s act = Except.ok s') :
    s'.authorizedValidSupply = s.authorizedValidSupply := by
  rcases hbridge with ⟨ph, r, o, e, a, f, rfl⟩ | ⟨ph, o, e, a, f, rfl⟩ | ⟨ph, rfl⟩ | ⟨ph, f, rfl⟩ | ⟨r, a, rfl⟩
  · unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.exportEntitlements r with
    | none => rw [hlk] at hstep; contradiction
    | some rem =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      cases hdeb : AssocMap.debit s.nativeSpendableBalances o a with
      | none => rw [hdeb] at hstep; contradiction
      | some nb' => rw [hdeb] at hstep; dsimp only at hstep; injection hstep with hs; subst hs; rfl
  · unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances o a with
    | none => rw [hdeb] at hstep; contradiction
    | some nb' => rw [hdeb] at hstep; dsimp only at hstep; injection hstep with hs; subst hs; rfl
  · unfold step at hstep; dsimp only at hstep
    cases hlk : AssocMap.lookup s.exportPackets ph with
    | none => rw [hlk] at hstep; contradiction
    | some pkt =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      split at hstep; · contradiction
      injection hstep with hs; subst hs; rfl
  · unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.exportPackets ph with
    | none => rw [hlk] at hstep; contradiction
    | some pkt =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      split at hstep; · contradiction
      injection hstep with hs; subst hs; rfl
  · unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs; rfl

/-- `destinationConsume` leaves net Ethereum exposure unchanged (`-amount + amount = 0`). -/
theorem destinationConsume_preserves_ethExposure {s s' : RouteState} {packetHash : String}
    {allowReplay : Bool}
    (hstep : step s (.destinationConsume packetHash allowReplay) = Except.ok s') :
    s'.ethExposure = s.ethExposure := by
  unfold step at hstep; dsimp only at hstep
  split at hstep; · contradiction
  cases hlk : AssocMap.lookup s.exportPackets packetHash with
  | none => rw [hlk] at hstep; contradiction
  | some pkt =>
    rw [hlk] at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    rename_i _ _ hle
    injection hstep with hs; subst hs
    simp only [RouteState.ethExposure]
    omega

/-- `refundSource` strictly decreases net Ethereum exposure (for valid states). -/
theorem refundSource_shrinks_ethExposure {s s' : RouteState} {packetHash : String}
    (hv : s.Valid) (hstep : step s (.refundSource packetHash) = Except.ok s') :
    s'.ethExposure < s.ethExposure := by
  unfold step at hstep; dsimp only at hstep
  cases hlk : AssocMap.lookup s.exportPackets packetHash with
  | none => rw [hlk] at hstep; contradiction
  | some pkt =>
    rw [hlk] at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    rename_i _ hle
    injection hstep with hs; subst hs
    have ⟨_, hpos⟩ := lookup_validPacket hv.pktAllValid hlk
    simp only [RouteState.ethExposure]
    omega

/-- `returnImport` strictly decreases net Ethereum exposure. -/
theorem returnImport_shrinks_ethExposure {s s' : RouteState} {recipient : String} {amount : Nat}
    (hstep : step s (.returnImport recipient amount) = Except.ok s') :
    s'.ethExposure < s.ethExposure := by
  unfold step at hstep; dsimp only at hstep
  split at hstep; · contradiction
  split at hstep; · contradiction
  rename_i hnz hle
  injection hstep with hs; subst hs
  have hpos : amount > 0 := by cases amount with | zero => simp at hnz | succ _ => omega
  simp only [RouteState.ethExposure]
  omega

/-! ## Pause / Exposure Safety Theorems & Real Rust Audit Finding -/

private theorem ensureRouteLive_false_of_paused {s : RouteState} (hp : s.paused = true) :
    ensureRouteLive s = false := by
  simp [ensureRouteLive, hp]

/-- The replay flag never lets a paused route pass. -/
theorem ensureRouteLiveReplay_false_of_paused {s : RouteState} (hp : s.paused = true)
    (allowReplay : Bool) : ensureRouteLiveReplay s allowReplay = false := by
  simp [ensureRouteLiveReplay, hp]

/-- Without the replay flag the check is `ensureRouteLive`. -/
theorem ensureRouteLiveReplay_false_flag (s : RouteState) :
    ensureRouteLiveReplay s false = ensureRouteLive s := by
  simp [ensureRouteLiveReplay, ensureRouteLive]

/-- Theorem A (Pause Exposure Safety):
    While `s.paused = true`, NO transition (including B23 facility hooks) can increase
    Ethereum-side wrapped exposure (`ethereumSpendableSupply + outstandingBridgeClaims`). -/
theorem paused_blocks_exposure_increase {s s' : RouteState} {act : RouteAction}
    (hp : s.paused = true) (hstep : step s act = Except.ok s') :
    s'.ethExposure ≤ s.ethExposure := by
  have hnotlive := ensureRouteLive_false_of_paused hp
  have hnotliveReplay := ensureRouteLiveReplay_false_of_paused hp
  cases act with
  | orderReserve _ _ =>
    simp [step, hnotlive] at hstep
  | orderReleaseReservation resId =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.activeReservations resId with
    | none => rw [hlk] at hstep; contradiction
    | some _ => rw [hlk] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | orderReleaseEntitlement resId =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.exportEntitlements resId with
    | none => rw [hlk] at hstep; contradiction
    | some _ => rw [hlk] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | primarySubscribeV2 _ _ _ =>
    simp [step, hnotlive] at hstep
  | primaryRedeem owner amount baseValue =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | exportDebitEntitled _ _ _ _ _ _ =>
    simp [step, hnotliveReplay] at hstep
  | exportDebitOpening _ _ _ _ _ =>
    simp [step, hnotliveReplay] at hstep
  | refundSource packetHash =>
    unfold step at hstep; dsimp only at hstep
    cases hlk : AssocMap.lookup s.exportPackets packetHash with
    | none => rw [hlk] at hstep; contradiction
    | some pkt =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      split at hstep; · contradiction
      injection hstep with hs; subst hs
      simp only [RouteState.ethExposure]; omega
  | destinationConsume _ _ =>
    simp [step, hnotliveReplay] at hstep
  | returnImport recipient amount =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs
    simp only [RouteState.ethExposure]; omega
  | privatePrimaryIssue _ _ _ _ =>
    simp [step, hnotlive] at hstep
  | privatePrimaryRedeem owner amount baseValue =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | pauseToggle _ =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs; exact Nat.le_refl _
  | b23FacilityCreditMintedInventory _ _ =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs; exact Nat.le_refl _
  | b23FacilityCreditMintedInventoryV1 _ _ =>
    simp [step, hnotlive] at hstep
  | b23FacilityTransferOfferInventory fromW _ amount =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances fromW amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | legacyPrimarySubscribe _ _ _ _ =>
    simp [step, hnotliveReplay] at hstep

/-- Theorem B (Pause Core Route Supply Safety):
    While `s.paused = true`, NO core `nav_vault_asset_execution.rs` route transition
    (`act.isCoreRouteAction = true`) can increase `authorizedValidSupply`. -/
theorem paused_core_route_blocks_supply_mint {s s' : RouteState} {act : RouteAction}
    (hp : s.paused = true) (hcore : act.isCoreRouteAction = true)
    (hstep : step s act = Except.ok s') :
    s'.authorizedValidSupply ≤ s.authorizedValidSupply := by
  have hnotlive := ensureRouteLive_false_of_paused hp
  have hnotliveReplay := ensureRouteLiveReplay_false_of_paused hp
  cases act with
  | orderReserve _ _ => simp [step, hnotlive] at hstep
  | orderReleaseReservation resId =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.activeReservations resId with
    | none => rw [hlk] at hstep; contradiction
    | some _ => rw [hlk] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | orderReleaseEntitlement resId =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    cases hlk : AssocMap.lookup s.exportEntitlements resId with
    | none => rw [hlk] at hstep; contradiction
    | some _ => rw [hlk] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | primarySubscribeV2 _ _ _ => simp [step, hnotlive] at hstep
  | primaryRedeem owner amount baseValue =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; dsimp only at hstep; injection hstep with hs; subst hs; dsimp only; omega
  | exportDebitEntitled _ _ _ _ _ _ => simp [step, hnotliveReplay] at hstep
  | exportDebitOpening _ _ _ _ _ => simp [step, hnotliveReplay] at hstep
  | refundSource packetHash =>
    unfold step at hstep; dsimp only at hstep
    cases hlk : AssocMap.lookup s.exportPackets packetHash with
    | none => rw [hlk] at hstep; contradiction
    | some _ =>
      rw [hlk] at hstep; dsimp only at hstep
      split at hstep; · contradiction
      split at hstep; · contradiction
      injection hstep with hs; subst hs; exact Nat.le_refl _
  | destinationConsume _ _ => simp [step, hnotliveReplay] at hstep
  | returnImport _ _ =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs; exact Nat.le_refl _
  | privatePrimaryIssue _ _ _ _ => simp [step, hnotlive] at hstep
  | privatePrimaryRedeem owner amount baseValue =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances owner amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; dsimp only at hstep; injection hstep with hs; subst hs; dsimp only; omega
  | pauseToggle _ =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    injection hstep with hs; subst hs; exact Nat.le_refl _
  | b23FacilityCreditMintedInventory _ _ =>
    simp [RouteAction.isCoreRouteAction] at hcore
  | b23FacilityCreditMintedInventoryV1 _ _ =>
    simp [step, hnotlive] at hstep
  | b23FacilityTransferOfferInventory fromW _ amount =>
    unfold step at hstep; dsimp only at hstep
    split at hstep; · contradiction
    split at hstep; · contradiction
    cases hdeb : AssocMap.debit s.nativeSpendableBalances fromW amount with
    | none => rw [hdeb] at hstep; contradiction
    | some _ => rw [hdeb] at hstep; injection hstep with hs; subst hs; exact Nat.le_refl _
  | legacyPrimarySubscribe _ _ _ _ =>
    simp [step, hnotliveReplay] at hstep

/-- Theorem C (a concrete example of the legacy rule): before
    `navcoin_vault_safety_v1`, `b23_facility_credit_minted_inventory` (`b23_facility.rs`,
    reached from an issuer-signed `nav_mint_at_nav` in `nft_escrow_asset_execution.rs`)
    makes no route check. On a paused route with `liveValueEnabled = false` the credit
    succeeds, preserves `RouteState.Valid`, and raises `authorizedValidSupply`. -/
theorem paused_b23_credit_mints_supply_counterexample :
    ∃ (s s' : RouteState),
      s.Valid ∧
      s.paused = true ∧
      s.liveValueEnabled = false ∧
      step s (.b23FacilityCreditMintedInventory "alice" 1_000_000) = Except.ok s' ∧
      s'.Valid ∧
      s'.authorizedValidSupply > s.authorizedValidSupply := by
  let s : RouteState := {
    isV2 := true
    routeSupplyCap := 10_000_000
    packetNotionalCap := 5_000_000
    liveValueEnabled := false
    paused := true
    b23FacilityEnabled := true
    authorizedValidSupply := 0
    pftlSpendableSupply := 0
    nativeSpendableBalances := []
    ethereumSpendableSupply := 0
    otherRegisteredVenueSupply := 0
    outstandingBridgeClaims := 0
    pendingReturnImportClaims := 0
    settlementReserve := 0
    activeReservations := []
    exportEntitlements := []
    exportPackets := []
    issueCapacity := 10_000_000
    issueCapacityUsed := 0
    redeemCapacity := 10_000_000
    redeemCapacityUsed := 0
  }
  have hsValid : s.Valid := {
    capsPos := by dsimp only [s]; omega
    supplyConserved := by simp [s, RouteState.liveSupply]
    nativeSumMatches := by simp [s, RouteState.nativeSum, AssocMap.sumVals]
    exposureBounded := by simp [s, RouteState.cappedExposure, RouteState.reservedExport, AssocMap.sumVals]
    nativeNoDup := by simp [s, AssocMap.NoDupKeys]
    nativeAllPos := by simp [s, AssocMap.AllPosVals]
    resNoDup := by simp [s, AssocMap.NoDupKeys]
    resAllPos := by simp [s, AssocMap.AllPosVals]
    entNoDup := by simp [s, AssocMap.NoDupKeys]
    entAllPos := by simp [s, AssocMap.AllPosVals]
    pktNoDup := by simp [s, AssocMap.NoDupKeys]
    pktAllValid := by simp [s, AllValidPackets]
    resEntDisjoint := by intro k hk; simp [s, AssocMap.lookup] at hk
    issueCapBounded := by intro _; simp [s, AssocMap.sumVals]
    redeemCapBounded := by intro _; simp [s]
  }
  let s' : RouteState := {
    s with
    authorizedValidSupply := 1_000_000
    pftlSpendableSupply := 1_000_000
    nativeSpendableBalances := [("alice", 1_000_000)]
  }
  have hstep : step s (.b23FacilityCreditMintedInventory "alice" 1_000_000) = Except.ok s' := by
    simp [step, s, s', AssocMap.credit, AssocMap.lookup, AssocMap.upsert]
  exact ⟨s, s', hsValid, rfl, rfl, hstep, step_preserves_valid hsValid hstep, by dsimp only [s, s']; omega⟩

/-- Theorem D (general): from `navcoin_vault_safety_v1` the B23 credit is refused on any
    route that is paused or whose live value is disabled, whatever the wallet or amount. -/
theorem b23_credit_v1_refuses_unless_live {s : RouteState} (toWallet : String) (amount : Nat)
    (hnotlive : s.paused = true ∨ s.liveValueEnabled = false) :
    step s (.b23FacilityCreditMintedInventoryV1 toWallet amount) =
      Except.error "pftl_uniswap_route_paused" := by
  have h : ensureRouteLive s = false := by
    rcases hnotlive with hp | hl <;> simp [ensureRouteLive, *]
  simp [step, h]

/-- Theorem E (general): with the gated credit, a route that is paused or not live can
    gain no `authorizedValidSupply` from a B23 facility mint: no successful step exists. -/
theorem not_live_b23_credit_v1_blocks_supply_mint {s s' : RouteState}
    {toWallet : String} {amount : Nat}
    (hnotlive : s.paused = true ∨ s.liveValueEnabled = false) :
    step s (.b23FacilityCreditMintedInventoryV1 toWallet amount) ≠ Except.ok s' := by
  rw [b23_credit_v1_refuses_unless_live toWallet amount hnotlive]
  intro h
  cases h

/-- Theorem F (general): on a live route (not paused, live value enabled) the gated credit
    behaves exactly like the legacy credit, so the activation changes nothing else. -/
theorem b23_credit_v1_eq_legacy_when_live {s : RouteState} (toWallet : String) (amount : Nat)
    (hp : s.paused = false) (hl : s.liveValueEnabled = true) :
    step s (.b23FacilityCreditMintedInventoryV1 toWallet amount) =
      step s (.b23FacilityCreditMintedInventory toWallet amount) := by
  have h : ensureRouteLive s = true := by simp [ensureRouteLive, hp, hl]
  simp [step, h]

/-! ## Liveness: which transitions need a live route, and which do not (R11, R13) -/

/-- The transitions that Rust guards with `ensure_pftl_uniswap_route_live`. -/
def RouteAction.requiresLiveRoute : RouteAction → Bool
  | .orderReserve _ _ => true
  | .primarySubscribeV2 _ _ _ => true
  | .privatePrimaryIssue _ _ _ _ => true
  | .exportDebitEntitled _ _ _ _ _ _ => true
  | .exportDebitOpening _ _ _ _ _ => true
  | .destinationConsume _ _ => true
  | .b23FacilityCreditMintedInventoryV1 _ _ => true
  | .legacyPrimarySubscribe _ _ _ _ => true
  | _ => false

/-- The replay flag an action carries, `false` for an action that has none. -/
def RouteAction.replayFlag : RouteAction → Bool
  | .exportDebitEntitled _ _ _ _ _ f => f
  | .exportDebitOpening _ _ _ _ f => f
  | .destinationConsume _ f => f
  | .legacyPrimarySubscribe _ _ _ f => f
  | _ => false

/-- R11, the paused half: on a paused route every transition that needs a live route is
    refused with `pftl_uniswap_route_paused`, whatever its replay flag. -/
theorem paused_route_refuses_live_transitions {s : RouteState} {act : RouteAction}
    (hp : s.paused = true) (hlive : act.requiresLiveRoute = true) :
    step s act = Except.error "pftl_uniswap_route_paused" := by
  have h1 := ensureRouteLive_false_of_paused hp
  have h2 := ensureRouteLiveReplay_false_of_paused hp
  cases act <;> first
    | (simp [RouteAction.requiresLiveRoute] at hlive; done)
    | simp [step, h1, h2]

/-- R11, the live-value half: on a route whose live value is disabled every transition
    that needs a live route is refused with `pftl_uniswap_route_paused`, unless it carries
    the replay flag. -/
theorem value_disabled_route_refuses_live_transitions {s : RouteState} {act : RouteAction}
    (hl : s.liveValueEnabled = false) (hlive : act.requiresLiveRoute = true)
    (hflag : act.replayFlag = false) :
    step s act = Except.error "pftl_uniswap_route_paused" := by
  have h1 : ensureRouteLive s = false := by simp [ensureRouteLive, hl]
  have h2 : ensureRouteLiveReplay s false = false := by simp [ensureRouteLiveReplay, hl]
  cases act <;> first
    | (simp [RouteAction.requiresLiveRoute] at hlive; done)
    | (simp only [RouteAction.replayFlag] at hflag; subst hflag; simp [step, h1, h2])
    | simp [step, h1, h2]

/-- On a route whose live value is enabled the replay flag changes nothing. -/
theorem replay_flag_irrelevant_when_value_enabled {s : RouteState}
    (hl : s.liveValueEnabled = true) (allowReplay : Bool) :
    ensureRouteLiveReplay s allowReplay = ensureRouteLive s := by
  simp [ensureRouteLiveReplay, ensureRouteLive, hl]

/-- The replay exception of R11, as a concrete example: on an unpaused route whose live
    value is disabled, the legacy primary subscribe is refused without the replay flag and
    succeeds with it, preserves `RouteState.Valid`, and raises `authorizedValidSupply`. -/
theorem replay_legacy_subscribe_mints_on_value_disabled_route :
    ∃ (s s' : RouteState),
      s.Valid ∧
      s.paused = false ∧
      s.liveValueEnabled = false ∧
      step s (.legacyPrimarySubscribe "alice" 7_000_000 7 false) =
        Except.error "pftl_uniswap_route_paused" ∧
      step s (.legacyPrimarySubscribe "alice" 7_000_000 7 true) = Except.ok s' ∧
      s'.Valid ∧
      s'.authorizedValidSupply = s.authorizedValidSupply + 1_000_000 ∧
      s'.settlementReserve = s.settlementReserve + 7_000_000 := by
  let s : RouteState := {
    isV2 := false
    routeSupplyCap := 10_000_000
    packetNotionalCap := 5_000_000
    liveValueEnabled := false
    paused := false
    b23FacilityEnabled := false
    authorizedValidSupply := 0
    pftlSpendableSupply := 0
    nativeSpendableBalances := []
    ethereumSpendableSupply := 0
    otherRegisteredVenueSupply := 0
    outstandingBridgeClaims := 0
    pendingReturnImportClaims := 0
    settlementReserve := 0
    activeReservations := []
    exportEntitlements := []
    exportPackets := []
    issueCapacity := 10_000_000
    issueCapacityUsed := 0
    redeemCapacity := 10_000_000
    redeemCapacityUsed := 0
  }
  have hsValid : s.Valid := {
    capsPos := by dsimp only [s]; omega
    supplyConserved := by simp [s, RouteState.liveSupply]
    nativeSumMatches := by simp [s, RouteState.nativeSum, AssocMap.sumVals]
    exposureBounded := by simp [s, RouteState.cappedExposure, RouteState.reservedExport]
    nativeNoDup := by simp [s, AssocMap.NoDupKeys]
    nativeAllPos := by simp [s, AssocMap.AllPosVals]
    resNoDup := by simp [s, AssocMap.NoDupKeys]
    resAllPos := by simp [s, AssocMap.AllPosVals]
    entNoDup := by simp [s, AssocMap.NoDupKeys]
    entAllPos := by simp [s, AssocMap.AllPosVals]
    pktNoDup := by simp [s, AssocMap.NoDupKeys]
    pktAllValid := by simp [s, AllValidPackets]
    resEntDisjoint := by intro k hk; simp [s, AssocMap.lookup] at hk
    issueCapBounded := by intro h; simp [s] at h
    redeemCapBounded := by intro h; simp [s] at h
  }
  let s' : RouteState := {
    s with
    authorizedValidSupply := 1_000_000
    pftlSpendableSupply := 1_000_000
    nativeSpendableBalances := [("alice", 1_000_000)]
    settlementReserve := 7_000_000
  }
  have hrefused : step s (.legacyPrimarySubscribe "alice" 7_000_000 7 false) =
      Except.error "pftl_uniswap_route_paused" := by
    simp [step, s, ensureRouteLiveReplay]
  have hstep : step s (.legacyPrimarySubscribe "alice" 7_000_000 7 true) = Except.ok s' := by
    simp [step, s, s', ensureRouteLiveReplay, AssocMap.credit, AssocMap.lookup, AssocMap.upsert]
  exact ⟨s, s', hsValid, rfl, rfl, hrefused, hstep, step_preserves_valid hsValid hstep,
    by simp [s, s'], by simp [s, s']⟩

/-- Pause-independent exits: public and private redemption, source refund and return import. -/
def RouteAction.isPauseIndependentExit : RouteAction → Bool
  | .primaryRedeem _ _ _ | .privatePrimaryRedeem _ _ _ => true
  | .refundSource _ => true
  | .returnImport _ _ => true
  | _ => false

/-- The same route with its two liveness flags replaced. -/
def RouteState.withLiveness (s : RouteState) (paused liveValueEnabled : Bool) : RouteState :=
  { s with paused := paused, liveValueEnabled := liveValueEnabled }

/-- R13: `step` on public or private redemption, source refund and return import does not read
    `paused` or `liveValueEnabled`. Replacing the two flags by any values gives the same
    outcome: the same error, or the same next state with the replaced flags. -/
theorem exit_step_independent_of_liveness (s : RouteState) (act : RouteAction)
    (hexit : act.isPauseIndependentExit = true) (paused liveValueEnabled : Bool) :
    step (s.withLiveness paused liveValueEnabled) act =
      (step s act).map (fun s' => s'.withLiveness paused liveValueEnabled) := by
  cases act <;> first
    | (simp [RouteAction.isPauseIndependentExit] at hexit; done)
    | (simp only [step, RouteState.withLiveness]
       repeat' split
       all_goals first | rfl | simp_all [Except.map])

/-- R13, as stated in the spec: an exit that succeeds on a live route also succeeds on the
    same route paused, with live value disabled, or both, and moves the same balances. -/
theorem exit_step_succeeds_on_paused_or_value_disabled_route {s s' : RouteState}
    {act : RouteAction} (hexit : act.isPauseIndependentExit = true)
    (hstep : step s act = Except.ok s') (paused liveValueEnabled : Bool) :
    step (s.withLiveness paused liveValueEnabled) act =
      Except.ok (s'.withLiveness paused liveValueEnabled) := by
  rw [exit_step_independent_of_liveness s act hexit, hstep]
  rfl

/-- R13: an exit never changes the liveness flags. -/
theorem exit_step_keeps_liveness_flags {s s' : RouteState} {act : RouteAction}
    (hexit : act.isPauseIndependentExit = true) (hstep : step s act = Except.ok s') :
    s'.paused = s.paused ∧ s'.liveValueEnabled = s.liveValueEnabled := by
  cases act <;> first
    | (simp [RouteAction.isPauseIndependentExit] at hexit; done)
    | (simp only [step] at hstep
       repeat' split at hstep
       all_goals first
         | contradiction
         | (injection hstep with hs; subst hs; exact ⟨rfl, rfl⟩))

end NavcoinVault
