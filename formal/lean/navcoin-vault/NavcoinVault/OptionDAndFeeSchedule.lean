import NavcoinVault.Arithmetic
import NavcoinVault.MarketPolicy

/-!
# Post Fiat NAVCoin Option D Authority Separation & Pillar 07 Fee Schedule Proofs

Hand-written Lean 4 models and machine-checked proofs covering:

1. **Option D Issuer / Operator Authority Separation**
   Models `RootAuthority` (`crates/types/src/account_owned_asset_types.rs`),
   everyday key appointment/rotation (`crates/execution/src/root_accounts.rs`),
   everyday lane authentication (`crates/execution/src/entrypoints.rs`),
   `nav_reserve_submit` / `nav_epoch_finalize` (`crates/execution/src/nft_escrow_asset_execution.rs`),
   and SP1 controlled-source policy enforcement (`crates/execution/src/nav_sp1_verifier.rs`):
   - `issuer_finalize_requires_active_epoch`
   - `operator_cannot_finalize_nav_epoch`
   - `rotated_epoch_blocks_revoked_issuer_key`
   - `controlled_value_zero_required_when_disallowed`
   - `finalize_controlled_value_zero_when_disallowed`

2. **Pillar 07 Deterministic Primary Market Issue / Redeem Fee & Rounding Safety**
   Models `PftlUniswapPrimaryMarketPolicyV2` (`crates/types/src/market_nav_asset_types.rs`)
   and deterministic issue/redeem settlement pricing (`crates/execution/src/nav_vault_asset_execution.rs`):
   - `issue_cost_ge_nav_value`
   - `issue_settlement_conservation`
   - `redeem_payout_le_nav_value`
   - `redeem_min_holder_respects_floor`
   - `create_then_redeem_no_arbitrage`
   - `create_order_then_redeem_no_arbitrage`

3. **Route Activation & Finalized Epoch Binding**
   Models `apply_pftl_uniswap_route_init_v2`, `pftl_uniswap_pricing_nav_asset`,
   and `apply_pftl_uniswap_route_epoch_advance` (`crates/execution/src/nav_vault_asset_execution.rs`):
   - `live_primary_market_requires_finalized_nav_packet`
   - `route_epoch_strictly_monotone`
   - `route_epoch_strictly_monotone_steps`

Values are unbounded `Nat` (Rust uses checked `u64`/`u128`); overflow is not
modelled. Zero external dependencies (pure Lean 4 core).
-/

namespace NavcoinVault

/-- Protocol maximum primary-market spread (`PFTL_UNISWAP_MAX_PRIMARY_SPREAD_BPS`,
    `crates/types/src/market_nav_asset_types.rs`). -/
def MAX_PRIMARY_SPREAD_BPS : Nat := 500

/-- Consensus maximum NAV pricing freshness window (`MAX_PFTL_UNISWAP_PRICING_AGE_BLOCKS`,
    `crates/types/src/core_chain.rs`). -/
def MAX_PRICING_AGE_BLOCKS : Nat := 100

/-! ## Part 1: Option D Issuer / Operator Authority Separation -/

/-- Hand-written model of an Option D `pf<64-hex>` account's `RootAuthority`
    and active appointed everyday signing key (`account_owned_asset_types.rs`,
    `root_accounts.rs`, `entrypoints.rs`). -/
structure OptionDAuthority where
  accountAddress : String
  rootPublicKeyHex : String
  activeKeyHex : String
  keyEpoch : Nat
  retiredKeys : List String
  deriving Repr, DecidableEq

/-- Models `verify_appointed_key` and `everyday_intent_matches` (`entrypoints.rs`):
    an appointed everyday key is valid only when `keyEpoch > 0` and the signer's
    address, key, and key epoch match the account's active appointment. -/
def optionDAuthValid (auth : OptionDAuthority)
    (signerAddr signerKey : String) (signerEpoch : Nat) : Bool :=
  auth.keyEpoch > 0 &&
  auth.accountAddress == signerAddr &&
  auth.activeKeyHex == signerKey &&
  auth.keyEpoch == signerEpoch

/-- Models `apply_control` / `advance_epoch` (`root_accounts.rs`):
    rotating an Option D everyday key requires an independent, never-previously-used
    key, archives the superseded key, and strictly increments `keyEpoch`. -/
def rotateEverydayKey (auth : OptionDAuthority) (newKeyHex : String) :
    Option OptionDAuthority :=
  if newKeyHex == "" ||
     newKeyHex == auth.rootPublicKeyHex ||
     newKeyHex == auth.activeKeyHex ||
     auth.retiredKeys.contains newKeyHex then
    none
  else
    let retired :=
      if auth.keyEpoch > 0 then auth.activeKeyHex :: auth.retiredKeys
      else auth.retiredKeys
    some {
      auth with
      activeKeyHex := newKeyHex
      keyEpoch := auth.keyEpoch + 1
      retiredKeys := retired
    }

/-- Hand-written model of `NavTrackedAsset` governance, Option D issuer authority,
    finalized NAV state, and proof-profile `allow_controlled_sources` flag
    (`core_chain.rs`, `nft_escrow_asset_execution.rs`, `nav_sp1_verifier.rs`). -/
structure NavAssetGovernance where
  assetId : String
  issuer : String
  reserveOperator : String
  issuerAuthority : OptionDAuthority
  finalizedEpoch : Nat
  finalizedNavPerUnit : Nat
  finalizedReservePacketHash : String
  finalizedAtHeight : Nat
  halted : Bool
  allowControlledSources : Bool
  deriving Repr, DecidableEq

/-- Hand-written model of a submitted NAV reserve packet (`nft_escrow_asset_execution.rs`)
    with its SP1 public-value controlled-source accounting (`nav_sp1_verifier.rs`). -/
structure NavReservePacket where
  assetId : String
  issuer : String
  submitter : String
  epoch : Nat
  navPerUnit : Nat
  reservePacketHash : String
  controlledValue : Nat
  quantityControlledCount : Nat
  valuationControlledCount : Nat
  submitted : Bool
  finalized : Bool
  deriving Repr, DecidableEq

/-- Models the controlled-source check in `validate_nav_reserve_public_values_context`
    (`crates/execution/src/nav_sp1_verifier.rs`): when `allow_controlled_sources = false`,
    `controlled_value` and both controlled trust counts must be zero. -/
def checkControlledSourcesPolicy
    (allowControlledSources : Bool)
    (controlledValue quantityControlledCount valuationControlledCount : Nat) :
    Except String Unit :=
  if !allowControlledSources &&
      (controlledValue != 0 || quantityControlledCount != 0 || valuationControlledCount != 0) then
    Except.error "controlled_value_forbidden"
  else
    Except.ok ()

/-- Models `AssetTransactionOperation::NavReserveSubmit` (`nft_escrow_asset_execution.rs`):
    either the issuer or the designated `reserve_operator` may submit a reserve packet
    for an epoch strictly above `finalized_epoch`, subject to `allow_controlled_sources`. -/
def navReserveSubmit
    (asset : NavAssetGovernance)
    (submitter : String)
    (epoch navPerUnit : Nat)
    (reservePacketHash : String)
    (controlledValue quantityControlledCount valuationControlledCount : Nat) :
    Except String NavReservePacket := do
  if submitter != asset.issuer && submitter != asset.reserveOperator then
    Except.error "unauthorized_nav_submitter"
  else if epoch ≤ asset.finalizedEpoch then
    Except.error "stale_nav_epoch"
  else if navPerUnit == 0 || reservePacketHash == "" then
    Except.error "invalid_nav_reserve_packet"
  else
    let _ ← checkControlledSourcesPolicy asset.allowControlledSources
      controlledValue quantityControlledCount valuationControlledCount
    Except.ok {
      assetId := asset.assetId
      issuer := asset.issuer
      submitter := submitter
      epoch := epoch
      navPerUnit := navPerUnit
      reservePacketHash := reservePacketHash
      controlledValue := controlledValue
      quantityControlledCount := quantityControlledCount
      valuationControlledCount := valuationControlledCount
      submitted := true
      finalized := false
    }

/-- Models `AssetTransactionOperation::NavEpochFinalize` (`nft_escrow_asset_execution.rs`)
    authenticated by Option D issuer appointment (`entrypoints.rs`):
    only the asset issuer signing with its active Option D key epoch may finalize. -/
def navEpochFinalize
    (asset : NavAssetGovernance)
    (pkt : NavReservePacket)
    (signerAddr signerKey : String)
    (signerEpoch blockHeight : Nat) :
    Except String (NavAssetGovernance × NavReservePacket) := do
  if signerAddr != asset.issuer then
    Except.error "nav_issuer_mismatch"
  else if pkt.issuer != asset.issuer then
    Except.error "nav_packet_issuer_mismatch"
  else if !optionDAuthValid asset.issuerAuthority signerAddr signerKey signerEpoch then
    Except.error "bad_key_epoch"
  else if pkt.assetId != asset.assetId || !pkt.submitted || pkt.finalized then
    Except.error "nav_packet_not_submitted"
  else if pkt.epoch ≤ asset.finalizedEpoch || pkt.navPerUnit == 0 || pkt.reservePacketHash == "" then
    Except.error "stale_nav_epoch"
  else
    let _ ← checkControlledSourcesPolicy asset.allowControlledSources
      pkt.controlledValue pkt.quantityControlledCount pkt.valuationControlledCount
    let nextAsset : NavAssetGovernance := {
      asset with
      finalizedEpoch := pkt.epoch
      finalizedNavPerUnit := pkt.navPerUnit
      finalizedReservePacketHash := pkt.reservePacketHash
      finalizedAtHeight := blockHeight
      halted := false
    }
    let nextPkt : NavReservePacket := { pkt with finalized := true }
    Except.ok (nextAsset, nextPkt)

/-- Theorem 1: Finalizing a NAV epoch requires an active Option D issuer epoch
    (`keyEpoch > 0`) with exact issuer address, active key, and key epoch match. -/
theorem issuer_finalize_requires_active_epoch
    {asset asset' : NavAssetGovernance} {pkt pkt' : NavReservePacket}
    {signerAddr signerKey : String} {signerEpoch blockHeight : Nat}
    (h : navEpochFinalize asset pkt signerAddr signerKey signerEpoch blockHeight =
        Except.ok (asset', pkt')) :
    asset.issuerAuthority.keyEpoch > 0 ∧
    signerEpoch = asset.issuerAuthority.keyEpoch ∧
    signerKey = asset.issuerAuthority.activeKeyHex ∧
    signerAddr = asset.issuer ∧
    asset.issuerAuthority.accountAddress = asset.issuer := by
  unfold navEpochFinalize at h
  by_cases haddr : (signerAddr != asset.issuer) = true
  · simp [haddr] at h
  · simp only [haddr, Bool.false_eq_true, ↓reduceIte] at h
    have haddrEq : signerAddr = asset.issuer := by
      have : (signerAddr == asset.issuer) = true := by
        simpa [bne] using haddr
      exact eq_of_beq this
    by_cases hpktIssuer : (pkt.issuer != asset.issuer) = true
    · simp [hpktIssuer] at h
    · simp only [hpktIssuer, Bool.false_eq_true, ↓reduceIte] at h
      by_cases hauth : (!optionDAuthValid asset.issuerAuthority signerAddr signerKey signerEpoch) = true
      · simp [hauth] at h
      · have hvalid : optionDAuthValid asset.issuerAuthority signerAddr signerKey signerEpoch = true := by
          cases hv : optionDAuthValid asset.issuerAuthority signerAddr signerKey signerEpoch
          · simp [hv] at hauth
          · rfl
        unfold optionDAuthValid at hvalid
        simp only [Bool.and_eq_true, decide_eq_true_eq] at hvalid
        rcases hvalid with ⟨⟨⟨hepochPos, hauthAddr⟩, hauthKey⟩, hauthEpoch⟩
        have hauthAddrEq : asset.issuerAuthority.accountAddress = signerAddr := eq_of_beq hauthAddr
        have hauthKeyEq : asset.issuerAuthority.activeKeyHex = signerKey := eq_of_beq hauthKey
        have hauthEpochEq : asset.issuerAuthority.keyEpoch = signerEpoch := eq_of_beq hauthEpoch
        exact ⟨hepochPos, hauthEpochEq.symm, hauthKeyEq.symm, haddrEq, by rw [hauthAddrEq, haddrEq]⟩

/-- Theorem 2: Under issuer/operator role separation (`reserveOperator ≠ issuer`),
    the reserve operator can NEVER finalize a NAV epoch, even for packets it submitted. -/
theorem operator_cannot_finalize_nav_epoch
    (asset : NavAssetGovernance) (pkt : NavReservePacket)
    (signerKey : String) (signerEpoch blockHeight : Nat)
    (hsep : asset.reserveOperator ≠ asset.issuer) :
    navEpochFinalize asset pkt asset.reserveOperator signerKey signerEpoch blockHeight =
      Except.error "nav_issuer_mismatch" := by
  unfold navEpochFinalize
  have hbeq : (asset.reserveOperator == asset.issuer) = false := beq_false_of_ne hsep
  have hbne : (asset.reserveOperator != asset.issuer) = true := by
    simp [bne, hbeq]
  simp [hbne]

/-- Theorem 3: After rotating the issuer's Option D everyday key to a fresh key
    at `keyEpoch + 1`, the revoked issuer key cannot finalize at ANY epoch, and
    the superseded epoch cannot finalize with ANY key. -/
theorem rotated_epoch_blocks_revoked_issuer_key
    {asset : NavAssetGovernance} {pkt : NavReservePacket}
    {newKeyHex signerAddr : String} {auth' : OptionDAuthority}
    {blockHeight : Nat}
    (hrot : rotateEverydayKey asset.issuerAuthority newKeyHex = some auth') :
    let asset' : NavAssetGovernance := { asset with issuerAuthority := auth' }
    (∀ anyEpoch res,
      navEpochFinalize asset' pkt signerAddr asset.issuerAuthority.activeKeyHex anyEpoch blockHeight ≠
        Except.ok res) ∧
    (∀ anyKey res,
      navEpochFinalize asset' pkt signerAddr anyKey asset.issuerAuthority.keyEpoch blockHeight ≠
        Except.ok res) := by
  unfold rotateEverydayKey at hrot
  by_cases hbad : (newKeyHex == "" || newKeyHex == asset.issuerAuthority.rootPublicKeyHex ||
      newKeyHex == asset.issuerAuthority.activeKeyHex ||
      asset.issuerAuthority.retiredKeys.contains newKeyHex) = true
  · simp only [hbad, ↓reduceIte] at hrot
    cases hrot
  · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hrot
    have hneqKey : newKeyHex ≠ asset.issuerAuthority.activeKeyHex := by
      intro heq
      subst heq
      simp at hbad
    subst hrot
    dsimp only
    constructor
    · intro anyEpoch res hok
      rcases res with ⟨a', p'⟩
      have hreq := issuer_finalize_requires_active_epoch hok
      exact hneqKey hreq.2.2.1.symm
    · intro anyKey res hok
      rcases res with ⟨a', p'⟩
      have hreq := issuer_finalize_requires_active_epoch hok
      have hcontra : asset.issuerAuthority.keyEpoch = asset.issuerAuthority.keyEpoch + 1 := hreq.2.1
      omega

/-- Theorem 4: When `allow_controlled_sources = false`, a successful
    `nav_reserve_submit` guarantees `controlled_value = 0` and zero controlled
    quantity/valuation trust counts. -/
theorem controlled_value_zero_required_when_disallowed
    {asset : NavAssetGovernance} {submitter pktHash : String}
    {epoch navPerUnit controlledValue qtyCtrl valCtrl : Nat}
    {pkt : NavReservePacket}
    (hdisallowed : asset.allowControlledSources = false)
    (hsub : navReserveSubmit asset submitter epoch navPerUnit pktHash
        controlledValue qtyCtrl valCtrl = Except.ok pkt) :
    controlledValue = 0 ∧
    pkt.controlledValue = 0 ∧
    qtyCtrl = 0 ∧
    valCtrl = 0 := by
  unfold navReserveSubmit at hsub
  by_cases h1 : (submitter != asset.issuer && submitter != asset.reserveOperator) = true
  · simp [h1] at hsub
  · simp only [h1, Bool.false_eq_true, ↓reduceIte] at hsub
    by_cases h2 : epoch ≤ asset.finalizedEpoch
    · simp [h2] at hsub
    · simp only [h2, ↓reduceIte] at hsub
      by_cases h3 : (navPerUnit == 0 || pktHash == "") = true
      · simp [h3] at hsub
      · simp only [h3, Bool.false_eq_true, ↓reduceIte, checkControlledSourcesPolicy,
          hdisallowed, Bool.not_false, Bool.true_and] at hsub
        by_cases hctrl : (controlledValue != 0 || qtyCtrl != 0 || valCtrl != 0) = true
        · simp [hctrl, bind, Except.bind] at hsub
        · simp only [hctrl, Bool.false_eq_true, ↓reduceIte, bind, Except.bind,
            Except.ok.injEq] at hsub
          subst hsub
          simp only [Bool.or_eq_true, bne_iff_ne] at hctrl
          have hc0 : controlledValue = 0 := by
            by_cases h : controlledValue = 0
            · exact h
            · exfalso; exact hctrl (Or.inl (Or.inl h))
          have hq0 : qtyCtrl = 0 := by
            by_cases h : qtyCtrl = 0
            · exact h
            · exfalso; exact hctrl (Or.inl (Or.inr h))
          have hv0 : valCtrl = 0 := by
            by_cases h : valCtrl = 0
            · exact h
            · exfalso; exact hctrl (Or.inr h)
          exact ⟨hc0, hc0, hq0, hv0⟩

/-- Companion to Theorem 4: `navEpochFinalize` likewise enforces
    `controlledValue = 0` when `allow_controlled_sources = false`. -/
theorem finalize_controlled_value_zero_when_disallowed
    {asset asset' : NavAssetGovernance} {pkt pkt' : NavReservePacket}
    {signerAddr signerKey : String} {signerEpoch blockHeight : Nat}
    (hdisallowed : asset.allowControlledSources = false)
    (hfin : navEpochFinalize asset pkt signerAddr signerKey signerEpoch blockHeight =
        Except.ok (asset', pkt')) :
    pkt.controlledValue = 0 ∧
    pkt.quantityControlledCount = 0 ∧
    pkt.valuationControlledCount = 0 := by
  unfold navEpochFinalize at hfin
  by_cases h1 : (signerAddr != asset.issuer) = true
  · simp [h1] at hfin
  · simp only [h1, Bool.false_eq_true, ↓reduceIte] at hfin
    by_cases h2 : (pkt.issuer != asset.issuer) = true
    · simp [h2] at hfin
    · simp only [h2, Bool.false_eq_true, ↓reduceIte] at hfin
      by_cases h3 : (!optionDAuthValid asset.issuerAuthority signerAddr signerKey signerEpoch) = true
      · simp [h3] at hfin
      · simp only [h3, Bool.false_eq_true, ↓reduceIte] at hfin
        by_cases h4 : (pkt.assetId != asset.assetId || !pkt.submitted || pkt.finalized) = true
        · simp [h4] at hfin
        · simp only [h4, Bool.false_eq_true, ↓reduceIte] at hfin
          by_cases h5 : (pkt.epoch ≤ asset.finalizedEpoch || pkt.navPerUnit == 0 ||
              pkt.reservePacketHash == "") = true
          · simp [h5] at hfin
          · simp only [h5, Bool.false_eq_true, ↓reduceIte, checkControlledSourcesPolicy,
              hdisallowed, Bool.not_false, Bool.true_and] at hfin
            by_cases hctrl : (pkt.controlledValue != 0 || pkt.quantityControlledCount != 0 ||
                pkt.valuationControlledCount != 0) = true
            · simp [hctrl, bind, Except.bind] at hfin
            · simp only [Bool.or_eq_true, bne_iff_ne] at hctrl
              have hc0 : pkt.controlledValue = 0 := by
                by_cases h : pkt.controlledValue = 0
                · exact h
                · exfalso; exact hctrl (Or.inl (Or.inl h))
              have hq0 : pkt.quantityControlledCount = 0 := by
                by_cases h : pkt.quantityControlledCount = 0
                · exact h
                · exfalso; exact hctrl (Or.inl (Or.inr h))
              have hv0 : pkt.valuationControlledCount = 0 := by
                by_cases h : pkt.valuationControlledCount = 0
                · exact h
                · exfalso; exact hctrl (Or.inr h)
              exact ⟨hc0, hq0, hv0⟩

/-! ## Part 2: Deterministic Primary Market Issue / Redeem Fee & Rounding Safety -/

/-- Hand-written model of `PftlUniswapPrimaryMarketPolicyV2`
    (`crates/types/src/market_nav_asset_types.rs`). -/
structure PrimaryMarketPolicyV2 where
  policyEpoch : Nat
  issueMultiplierBps : Nat
  redeemMultiplierBps : Nat
  issueCapacityAtoms : Nat
  redeemCapacityAtoms : Nat
  maxOrderAtoms : Nat
  minOrderAtoms : Nat
  validFromHeight : Nat
  expiresAtHeight : Nat
  maxNavAgeBlocks : Nat
  pricingNavEpoch : Nat
  pricingReservePacketHash : String
  deriving Repr, DecidableEq

/-- Models `PftlUniswapPrimaryMarketPolicyV2::validate()` (`market_nav_asset_types.rs`). -/
def PrimaryMarketPolicyV2.validBool (p : PrimaryMarketPolicyV2) : Bool :=
  p.policyEpoch > 0 &&
  p.issueCapacityAtoms > 0 &&
  p.redeemCapacityAtoms > 0 &&
  p.maxOrderAtoms > 0 &&
  p.minOrderAtoms > 0 &&
  p.validFromHeight > 0 &&
  p.validFromHeight < p.expiresAtHeight &&
  p.maxNavAgeBlocks > 0 &&
  p.pricingNavEpoch > 0 &&
  p.pricingReservePacketHash != "" &&
  p.minOrderAtoms ≤ p.maxOrderAtoms &&
  p.maxOrderAtoms ≤ p.issueCapacityAtoms &&
  p.maxOrderAtoms ≤ p.redeemCapacityAtoms &&
  BPS ≤ p.issueMultiplierBps &&
  p.issueMultiplierBps ≤ BPS + MAX_PRIMARY_SPREAD_BPS &&
  p.redeemMultiplierBps > 0 &&
  p.redeemMultiplierBps ≤ BPS &&
  BPS - MAX_PRIMARY_SPREAD_BPS ≤ p.redeemMultiplierBps

/-- Deterministic primary issue settlement breakdown (`apply_pftl_uniswap_primary_subscribe_v2`). -/
structure IssueQuote where
  navAmountAtoms : Nat
  reserveAtoms : Nat
  spreadAtoms : Nat
  settlementDueAtoms : Nat
  deriving Repr, DecidableEq

/-- Models deterministic primary issue pricing (`nav_vault_asset_execution.rs`):
    `base_value = mul_div_ceil(nav_amount, nav_per_unit, denom)`,
    `settlement_due = mul_div_ceil(base_value, issue_multiplier_bps, 10_000)`,
    `spread = settlement_due - base_value`. -/
def quotePrimaryIssue (navAmountAtoms navPerUnit denom issueMultiplierBps : Nat) :
    Option IssueQuote :=
  if denom == 0 || issueMultiplierBps < BPS then
    none
  else
    let baseValue := baseValueCeil navAmountAtoms navPerUnit denom
    let settlementDue := subscribeSettlementDue baseValue issueMultiplierBps
    let spread := settlementDue - baseValue
    some {
      navAmountAtoms := navAmountAtoms
      reserveAtoms := baseValue
      spreadAtoms := spread
      settlementDueAtoms := settlementDue
    }

/-- Deterministic primary redemption settlement breakdown (`apply_pftl_uniswap_primary_redeem`). -/
structure RedeemQuote where
  navAmountAtoms : Nat
  reserveDebitedAtoms : Nat
  payoutAtoms : Nat
  spreadAtoms : Nat
  deriving Repr, DecidableEq

/-- Models deterministic primary redemption pricing under `navcoin_vault_safety_v1`
    (`nav_vault_asset_execution.rs`):
    `base_value = mul_div_floor(nav_amount, nav_per_unit, denom)`,
    `settlement_output = mul_div_floor(base_value, redeem_multiplier_bps, 10_000)`,
    `spread = base_value - settlement_output`. -/
def quotePrimaryRedeem (navAmountAtoms navPerUnit denom redeemMultiplierBps : Nat) :
    Option RedeemQuote :=
  if denom == 0 || redeemMultiplierBps == 0 || redeemMultiplierBps > BPS then
    none
  else
    let baseValue := baseValueFloor navAmountAtoms navPerUnit denom
    let payout := redeemSettlementOutput baseValue redeemMultiplierBps
    let spread := baseValue - payout
    some {
      navAmountAtoms := navAmountAtoms
      reserveDebitedAtoms := baseValue
      payoutAtoms := payout
      spreadAtoms := spread
    }

/-- Models the policy order-bounds, holder minimum-settlement slippage floor
    (`min_settlement_value_atoms`), and reserve-principal guards of
    `apply_pftl_uniswap_primary_redeem` (`nav_vault_asset_execution.rs`). -/
def executePrimaryRedeemQuote
    (policy : PrimaryMarketPolicyV2)
    (settlementReserveAtoms navAmountAtoms navPerUnit denom minSettlementAtoms : Nat) :
    Except String RedeemQuote :=
  if !policy.validBool then
    Except.error "bad_primary_market_policy"
  else if navAmountAtoms < policy.minOrderAtoms || navAmountAtoms > policy.maxOrderAtoms then
    Except.error "pftl_uniswap_redemption_policy_mismatch"
  else if minSettlementAtoms == 0 then
    Except.error "pftl_uniswap_zero_min_settlement"
  else
    match quotePrimaryRedeem navAmountAtoms navPerUnit denom policy.redeemMultiplierBps with
    | none => Except.error "pftl_uniswap_bad_redeem_quote"
    | some q =>
      if q.payoutAtoms < minSettlementAtoms || settlementReserveAtoms < q.reserveDebitedAtoms then
        Except.error "pftl_uniswap_redemption_unavailable"
      else
        Except.ok q

/-- Maximum NAVCoin atoms mintable for `pfusdc` PFUSDC atoms under deterministic
    `issueMultiplierBps ≥ 10_000` (floored against the buyer). -/
def issueMint (pfusdc navPerUnit denom issueMultiplierBps : Nat) : Nat :=
  mulDivFloorNat pfusdc (denom * BPS) (navPerUnit * issueMultiplierBps)

/-- PFUSDC atoms paid out when redeeming `navAtoms` under `navcoin_vault_safety_v1`
    floor rounding against the redeemer. -/
def redeemPayout (navAtoms navPerUnit denom redeemMultiplierBps : Nat) : Nat :=
  redeemSettlementOutput (baseValueFloor navAtoms navPerUnit denom) redeemMultiplierBps

/-- Theorem 5: Ceiling-rounded issue quotes with `issue_multiplier_bps ≥ 10_000`
    never undercharge base reserve or exact NAV value (`nav_amount * nav_per_unit / denom`). -/
theorem issue_cost_ge_nav_value
    {navAmountAtoms navPerUnit denom issueMultiplierBps : Nat} {q : IssueQuote}
    (hq : quotePrimaryIssue navAmountAtoms navPerUnit denom issueMultiplierBps = some q) :
    q.reserveAtoms ≤ q.settlementDueAtoms ∧
    navAmountAtoms * navPerUnit ≤ q.reserveAtoms * denom ∧
    navAmountAtoms * navPerUnit ≤ q.settlementDueAtoms * denom := by
  unfold quotePrimaryIssue at hq
  by_cases hbad : (denom == 0 || issueMultiplierBps < BPS) = true
  · simp [hbad] at hq
  · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hq
    subst hq
    dsimp only
    have hdenom : denom > 0 := by
      cases denom with
      | zero => simp at hbad
      | succ _ => omega
    have hissue : BPS ≤ issueMultiplierBps := by
      simp only [Bool.or_eq_true, decide_eq_true_eq] at hbad
      omega
    have hbpsPos : BPS > 0 := by decide
    have hbaseLeDue : baseValueCeil navAmountAtoms navPerUnit denom ≤
        subscribeSettlementDue (baseValueCeil navAmountAtoms navPerUnit denom) issueMultiplierBps := by
      unfold subscribeSettlementDue
      have h1 := (mulDivCeilNat_spec (baseValueCeil navAmountAtoms navPerUnit denom)
        issueMultiplierBps BPS hbpsPos).1
      have h2 : baseValueCeil navAmountAtoms navPerUnit denom * BPS ≤
          baseValueCeil navAmountAtoms navPerUnit denom * issueMultiplierBps :=
        Nat.mul_le_mul_left _ hissue
      exact Nat.le_of_mul_le_mul_right (Nat.le_trans h2 h1) hbpsPos
    have hnavLeBase : navAmountAtoms * navPerUnit ≤
        baseValueCeil navAmountAtoms navPerUnit denom * denom :=
      (mulDivCeilNat_spec navAmountAtoms navPerUnit denom hdenom).1
    have hnavLeDue : navAmountAtoms * navPerUnit ≤
        subscribeSettlementDue (baseValueCeil navAmountAtoms navPerUnit denom)
          issueMultiplierBps * denom :=
      Nat.le_trans hnavLeBase (Nat.mul_le_mul_right denom hbaseLeDue)
    exact ⟨hbaseLeDue, hnavLeBase, hnavLeDue⟩

/-- Theorem 6: Issue settlement splits into reserve principal + non-NAV spread
    with exact PFUSDC atom conservation (and exact escrow refund conservation). -/
theorem issue_settlement_conservation
    {navAmountAtoms navPerUnit denom issueMultiplierBps maxSettlementAtoms : Nat}
    {q : IssueQuote}
    (hq : quotePrimaryIssue navAmountAtoms navPerUnit denom issueMultiplierBps = some q)
    (hmax : q.settlementDueAtoms ≤ maxSettlementAtoms) :
    q.reserveAtoms + q.spreadAtoms = q.settlementDueAtoms ∧
    q.reserveAtoms + q.spreadAtoms + (maxSettlementAtoms - q.settlementDueAtoms) =
      maxSettlementAtoms := by
  have hge := (issue_cost_ge_nav_value hq).1
  unfold quotePrimaryIssue at hq
  by_cases hbad : (denom == 0 || issueMultiplierBps < BPS) = true
  · simp [hbad] at hq
  · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hq
    subst hq
    dsimp only at hge hmax ⊢
    omega

/-- Theorem 7: Floor-rounded redemption quotes with `redeem_multiplier_bps ≤ 10_000`
    never overpay reserve principal or exact NAV value, and conserve PFUSDC atoms
    between redeemer payout and redemption spread. -/
theorem redeem_payout_le_nav_value
    {navAmountAtoms navPerUnit denom redeemMultiplierBps : Nat} {q : RedeemQuote}
    (hq : quotePrimaryRedeem navAmountAtoms navPerUnit denom redeemMultiplierBps = some q) :
    q.payoutAtoms ≤ q.reserveDebitedAtoms ∧
    q.payoutAtoms + q.spreadAtoms = q.reserveDebitedAtoms ∧
    q.reserveDebitedAtoms * denom ≤ navAmountAtoms * navPerUnit ∧
    q.payoutAtoms * denom ≤ navAmountAtoms * navPerUnit := by
  unfold quotePrimaryRedeem at hq
  by_cases hbad : (denom == 0 || redeemMultiplierBps == 0 || redeemMultiplierBps > BPS) = true
  · simp [hbad] at hq
  · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hq
    subst hq
    dsimp only
    have hdenom : denom > 0 := by
      cases denom with
      | zero => simp at hbad
      | succ _ => omega
    have hredeem : redeemMultiplierBps ≤ BPS := by
      simp only [Bool.or_eq_true, decide_eq_true_eq] at hbad
      omega
    have hbpsPos : BPS > 0 := by decide
    have hpayoutLeBase :
        redeemSettlementOutput (baseValueFloor navAmountAtoms navPerUnit denom) redeemMultiplierBps ≤
        baseValueFloor navAmountAtoms navPerUnit denom := by
      unfold redeemSettlementOutput
      have h1 := (mulDivFloorNat_spec (baseValueFloor navAmountAtoms navPerUnit denom)
        redeemMultiplierBps BPS hbpsPos).1
      have h2 : baseValueFloor navAmountAtoms navPerUnit denom * redeemMultiplierBps ≤
          baseValueFloor navAmountAtoms navPerUnit denom * BPS :=
        Nat.mul_le_mul_left _ hredeem
      exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hbpsPos
    have hbaseLeNav :
        baseValueFloor navAmountAtoms navPerUnit denom * denom ≤ navAmountAtoms * navPerUnit :=
      (mulDivFloorNat_spec navAmountAtoms navPerUnit denom hdenom).1
    have hpayoutLeNav :
        redeemSettlementOutput (baseValueFloor navAmountAtoms navPerUnit denom)
          redeemMultiplierBps * denom ≤ navAmountAtoms * navPerUnit :=
      Nat.le_trans (Nat.mul_le_mul_right denom hpayoutLeBase) hbaseLeNav
    exact ⟨hpayoutLeBase, by omega, hbaseLeNav, hpayoutLeNav⟩

/-- Theorem 8: Executed primary redemptions respect the holder's minimum-settlement
    slippage floor, the protocol's 500 bps spread guardrail (`≥ 9_500 bps`),
    reserve sufficiency, and policy order bounds. -/
theorem redeem_min_holder_respects_floor
    {policy : PrimaryMarketPolicyV2}
    {settlementReserveAtoms navAmountAtoms navPerUnit denom minSettlementAtoms : Nat}
    {q : RedeemQuote}
    (h : executePrimaryRedeemQuote policy settlementReserveAtoms navAmountAtoms
        navPerUnit denom minSettlementAtoms = Except.ok q) :
    minSettlementAtoms ≤ q.payoutAtoms ∧
    mulDivFloorNat q.reserveDebitedAtoms (BPS - MAX_PRIMARY_SPREAD_BPS) BPS ≤ q.payoutAtoms ∧
    q.reserveDebitedAtoms ≤ settlementReserveAtoms ∧
    policy.minOrderAtoms ≤ navAmountAtoms ∧
    navAmountAtoms ≤ policy.maxOrderAtoms := by
  unfold executePrimaryRedeemQuote at h
  by_cases hpol : (!policy.validBool) = true
  · simp [hpol] at h
  · simp only [hpol, Bool.false_eq_true, ↓reduceIte] at h
    have hpolValid : policy.validBool = true := by
      cases hv : policy.validBool
      · simp [hv] at hpol
      · rfl
    by_cases hord : (navAmountAtoms < policy.minOrderAtoms || navAmountAtoms > policy.maxOrderAtoms) = true
    · simp [hord] at h
    · simp only [hord, Bool.false_eq_true, ↓reduceIte] at h
      by_cases hmin0 : (minSettlementAtoms == 0) = true
      · simp [hmin0] at h
      · simp only [hmin0, Bool.false_eq_true, ↓reduceIte] at h
        cases hq : quotePrimaryRedeem navAmountAtoms navPerUnit denom policy.redeemMultiplierBps with
        | none => simp [hq] at h
        | some q' =>
          simp only [hq] at h
          by_cases hguard : (q'.payoutAtoms < minSettlementAtoms ||
              settlementReserveAtoms < q'.reserveDebitedAtoms) = true
          · simp [hguard] at h
          · simp only [hguard, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at h
            subst h
            have hfloorBps : BPS - MAX_PRIMARY_SPREAD_BPS ≤ policy.redeemMultiplierBps := by
              unfold PrimaryMarketPolicyV2.validBool at hpolValid
              simp only [Bool.and_eq_true, decide_eq_true_eq] at hpolValid
              exact hpolValid.2
            have hpayoutEq : q'.payoutAtoms =
                mulDivFloorNat q'.reserveDebitedAtoms policy.redeemMultiplierBps BPS := by
              unfold quotePrimaryRedeem at hq
              by_cases hbad : (denom == 0 || policy.redeemMultiplierBps == 0 ||
                  policy.redeemMultiplierBps > BPS) = true
              · simp [hbad] at hq
              · simp only [hbad, Bool.false_eq_true, ↓reduceIte, Option.some.injEq] at hq
                subst hq
                rfl
            have hguardrail :
                mulDivFloorNat q'.reserveDebitedAtoms (BPS - MAX_PRIMARY_SPREAD_BPS) BPS ≤
                q'.payoutAtoms := by
              rw [hpayoutEq]
              exact mulDivFloorNat_mono_right hfloorBps
            simp only [Bool.or_eq_true, decide_eq_true_eq] at hord hguard
            refine ⟨by omega, hguardrail, by omega, by omega, by omega⟩

/-- Theorem 9 (Round-trip non-arbitrageability): For all valid
    `issue_multiplier_bps ≥ 10_000`, `redeem_multiplier_bps ≤ 10_000`, `nav > 0`,
    and `denom > 0`, creating NAVCoin with `pfusdc` atoms and immediately redeeming
    never returns more PFUSDC than deposited:
    `redeemPayout (issueMint pfusdc) ≤ pfusdc`. -/
theorem create_then_redeem_no_arbitrage
    (pfusdc navPerUnit denom issueMultiplierBps redeemMultiplierBps : Nat)
    (hnav : navPerUnit > 0)
    (hdenom : denom > 0)
    (hissue : BPS ≤ issueMultiplierBps)
    (hredeem : redeemMultiplierBps ≤ BPS) :
    redeemPayout (issueMint pfusdc navPerUnit denom issueMultiplierBps)
      navPerUnit denom redeemMultiplierBps ≤ pfusdc := by
  have hbpsPos : BPS > 0 := by decide
  have hissuePos : issueMultiplierBps > 0 := by omega
  have hdivPos : navPerUnit * issueMultiplierBps > 0 := Nat.mul_pos hnav hissuePos
  -- Step 1: m * (navPerUnit * issueMultiplierBps) ≤ pfusdc * (denom * BPS)
  have hmSpec := (mulDivFloorNat_spec pfusdc (denom * BPS) (navPerUnit * issueMultiplierBps) hdivPos).1
  -- Step 2: since BPS ≤ issueMultiplierBps, m * navPerUnit * BPS ≤ pfusdc * denom * BPS
  have hmMulBps :
      issueMint pfusdc navPerUnit denom issueMultiplierBps * navPerUnit * BPS ≤
      pfusdc * denom * BPS := by
    unfold issueMint
    have hstep1 :
        mulDivFloorNat pfusdc (denom * BPS) (navPerUnit * issueMultiplierBps) * (navPerUnit * BPS) ≤
        mulDivFloorNat pfusdc (denom * BPS) (navPerUnit * issueMultiplierBps) *
          (navPerUnit * issueMultiplierBps) :=
      Nat.mul_le_mul_left _ (Nat.mul_le_mul_left navPerUnit hissue)
    have hstep2 := Nat.le_trans hstep1 hmSpec
    rw [Nat.mul_assoc, Nat.mul_assoc]
    exact hstep2
  -- Step 3: cancel BPS > 0 -> m * navPerUnit ≤ pfusdc * denom
  have hmNav :
      issueMint pfusdc navPerUnit denom issueMultiplierBps * navPerUnit ≤ pfusdc * denom :=
    Nat.le_of_mul_le_mul_right hmMulBps hbpsPos
  -- Step 4: baseValueFloor m navPerUnit denom ≤ pfusdc
  have hbaseLe :
      baseValueFloor (issueMint pfusdc navPerUnit denom issueMultiplierBps) navPerUnit denom ≤
      pfusdc := by
    unfold baseValueFloor
    have hbf := (mulDivFloorNat_spec (issueMint pfusdc navPerUnit denom issueMultiplierBps)
      navPerUnit denom hdenom).1
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans hbf hmNav) hdenom
  -- Step 5: redeemPayout m ≤ baseValueFloor m ≤ pfusdc
  have hpayoutLeBase :
      redeemPayout (issueMint pfusdc navPerUnit denom issueMultiplierBps)
        navPerUnit denom redeemMultiplierBps ≤
      baseValueFloor (issueMint pfusdc navPerUnit denom issueMultiplierBps) navPerUnit denom := by
    unfold redeemPayout redeemSettlementOutput
    have h1 := (mulDivFloorNat_spec
      (baseValueFloor (issueMint pfusdc navPerUnit denom issueMultiplierBps) navPerUnit denom)
      redeemMultiplierBps BPS hbpsPos).1
    have h2 := Nat.mul_le_mul_left
      (baseValueFloor (issueMint pfusdc navPerUnit denom issueMultiplierBps) navPerUnit denom) hredeem
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hbpsPos
  exact Nat.le_trans hpayoutLeBase hbaseLe

/-- Companion order-based non-arbitrage theorem: any `mintAtoms` paid via
    `quotePrimaryIssue` within budget `pfusdc` yields `redeemPayout ≤ pfusdc`. -/
theorem create_order_then_redeem_no_arbitrage
    {mintAtoms pfusdc navPerUnit denom issueMultiplierBps redeemMultiplierBps : Nat}
    {q : IssueQuote}
    (hdenom : denom > 0)
    (hredeem : redeemMultiplierBps ≤ BPS)
    (hq : quotePrimaryIssue mintAtoms navPerUnit denom issueMultiplierBps = some q)
    (hpaid : q.settlementDueAtoms ≤ pfusdc) :
    redeemPayout mintAtoms navPerUnit denom redeemMultiplierBps ≤ pfusdc := by
  have hbpsPos : BPS > 0 := by decide
  have hnavLeDue : mintAtoms * navPerUnit ≤ q.settlementDueAtoms * denom :=
    (issue_cost_ge_nav_value hq).2.2
  have hbfLeDue : baseValueFloor mintAtoms navPerUnit denom ≤ q.settlementDueAtoms := by
    unfold baseValueFloor
    have hbf := (mulDivFloorNat_spec mintAtoms navPerUnit denom hdenom).1
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans hbf hnavLeDue) hdenom
  have hpayoutLeBf :
      redeemPayout mintAtoms navPerUnit denom redeemMultiplierBps ≤
      baseValueFloor mintAtoms navPerUnit denom := by
    unfold redeemPayout redeemSettlementOutput
    have h1 := (mulDivFloorNat_spec (baseValueFloor mintAtoms navPerUnit denom)
      redeemMultiplierBps BPS hbpsPos).1
    have h2 := Nat.mul_le_mul_left (baseValueFloor mintAtoms navPerUnit denom) hredeem
    exact Nat.le_of_mul_le_mul_right (Nat.le_trans h1 h2) hbpsPos
  exact Nat.le_trans hpayoutLeBf (Nat.le_trans hbfLeDue hpaid)

/-! ## Part 3: Route Activation & Finalized Epoch Binding -/

/-- Hand-written model of the governance and finalized-NAV-binding slice of
    `PftlUniswapConsensusRouteState` + `PftlUniswapRouteV2State`
    (`market_nav_asset_types.rs`, `nav_vault_asset_execution.rs`). -/
structure GovernedRouteV2 where
  routeId : String
  nativeNavAssetId : String
  routeSupplyCap : Nat
  packetNotionalCap : Nat
  routeEpoch : Nat
  latestFinalizedNavEpoch : Nat
  liveValueEnabled : Bool
  paused : Bool
  policy : PrimaryMarketPolicyV2
  activeReservationsCount : Nat
  exportEntitlementsCount : Nat
  deriving Repr, DecidableEq

/-- Models `ensure_pftl_uniswap_route_live`, `pftl_uniswap_pricing_nav_asset`,
    `ensure_pftl_uniswap_policy_pricing_fresh`, and the finalized NAV packet binding
    enforced in `apply_pftl_uniswap_primary_subscribe_v2` and
    `apply_pftl_uniswap_primary_redeem` (`nav_vault_asset_execution.rs`). -/
def validateLivePrimaryMarketPricing
    (route : GovernedRouteV2)
    (navAsset : NavAssetGovernance)
    (opPricingNavEpoch : Nat)
    (opPricingReservePacketHash : String)
    (blockHeight : Nat) :
    Except String Unit :=
  if route.paused || !route.liveValueEnabled then
    Except.error "pftl_uniswap_route_paused"
  else if route.nativeNavAssetId != navAsset.assetId then
    Except.error "missing_pftl_uniswap_nav_asset"
  else if !route.policy.validBool then
    Except.error "bad_primary_market_policy"
  else if blockHeight < route.policy.validFromHeight ||
          blockHeight > route.policy.expiresAtHeight then
    Except.error "pftl_uniswap_policy_expired"
  else if navAsset.halted then
    Except.error "pftl_uniswap_nav_asset_halted"
  else if navAsset.finalizedEpoch == 0 ||
          navAsset.finalizedNavPerUnit == 0 ||
          navAsset.finalizedReservePacketHash == "" then
    Except.error "pftl_uniswap_nav_not_finalized"
  else if navAsset.finalizedAtHeight == 0 then
    Except.error "pftl_uniswap_pricing_height_missing"
  else if blockHeight > navAsset.finalizedAtHeight + MAX_PRICING_AGE_BLOCKS then
    Except.error "stale_pftl_uniswap_pricing"
  else if blockHeight > navAsset.finalizedAtHeight + route.policy.maxNavAgeBlocks then
    Except.error "stale_pftl_uniswap_policy_pricing"
  else if opPricingNavEpoch != navAsset.finalizedEpoch ||
          opPricingNavEpoch != route.policy.pricingNavEpoch ||
          opPricingReservePacketHash != navAsset.finalizedReservePacketHash ||
          opPricingReservePacketHash != route.policy.pricingReservePacketHash then
    Except.error "pftl_uniswap_pricing_binding_mismatch"
  else
    Except.ok ()

/-- Models `apply_pftl_uniswap_route_epoch_advance` (`nav_vault_asset_execution.rs`). -/
def advanceRouteEpoch
    (route : GovernedRouteV2)
    (navAsset : NavAssetGovernance)
    (operator : String)
    (priorRouteEpoch nextRouteEpoch : Nat)
    (nextPolicy : PrimaryMarketPolicyV2)
    (liveValueEnabled : Bool)
    (blockHeight : Nat) :
    Except String GovernedRouteV2 :=
  if route.nativeNavAssetId != navAsset.assetId then
    Except.error "missing_nav_asset"
  else if operator != navAsset.issuer && operator != navAsset.reserveOperator then
    Except.error "unauthorized_pftl_uniswap_operator"
  else if !nextPolicy.validBool then
    Except.error "bad_primary_market_policy"
  else if navAsset.finalizedEpoch == 0 || navAsset.finalizedReservePacketHash == "" then
    Except.error "pftl_uniswap_nav_not_finalized"
  else if nextPolicy.pricingNavEpoch != navAsset.finalizedEpoch ||
          nextPolicy.pricingReservePacketHash != navAsset.finalizedReservePacketHash ||
          blockHeight < nextPolicy.validFromHeight ||
          blockHeight > nextPolicy.expiresAtHeight then
    Except.error "pftl_uniswap_route_epoch_nav_mismatch"
  else if priorRouteEpoch != route.routeEpoch ||
          nextRouteEpoch != route.routeEpoch + 1 ||
          nextPolicy.policyEpoch != route.policy.policyEpoch + 1 ||
          route.activeReservationsCount != 0 ||
          route.exportEntitlementsCount != 0 then
    Except.error "pftl_uniswap_route_epoch_advance_blocked"
  else if nextPolicy.issueCapacityAtoms > route.routeSupplyCap ||
          nextPolicy.redeemCapacityAtoms > route.routeSupplyCap ||
          route.packetNotionalCap > nextPolicy.maxOrderAtoms then
    Except.error "pftl_uniswap_route_epoch_policy_mismatch"
  else
    Except.ok {
      route with
      routeEpoch := nextRouteEpoch
      latestFinalizedNavEpoch := nextPolicy.pricingNavEpoch
      liveValueEnabled := liveValueEnabled
      policy := nextPolicy
    }

/-- Input bundle for a sequence of `advanceRouteEpoch` transitions. -/
structure RouteEpochAdvanceInput where
  navAsset : NavAssetGovernance
  operator : String
  priorRouteEpoch : Nat
  nextRouteEpoch : Nat
  nextPolicy : PrimaryMarketPolicyV2
  liveValueEnabled : Bool
  blockHeight : Nat
  deriving Repr, DecidableEq

/-- Execute a finite sequence of route epoch advances. -/
def advanceRouteEpochSteps (route : GovernedRouteV2) :
    List RouteEpochAdvanceInput → Except String GovernedRouteV2
  | [] => Except.ok route
  | inp :: rest => do
    let nxt ← advanceRouteEpoch route inp.navAsset inp.operator
      inp.priorRouteEpoch inp.nextRouteEpoch inp.nextPolicy
      inp.liveValueEnabled inp.blockHeight
    advanceRouteEpochSteps nxt rest

/-- Theorem 10: A live primary market operation succeeds ONLY when the route is
    unpaused and live-value-enabled, the NAV asset is unhalted with a nonzero
    finalized NAV packet, and both the route policy and operation match
    `pricing_nav_epoch` and `pricing_reserve_packet_hash`. -/
theorem live_primary_market_requires_finalized_nav_packet
    {route : GovernedRouteV2} {navAsset : NavAssetGovernance}
    {opPricingNavEpoch blockHeight : Nat} {opPricingReservePacketHash : String}
    (h : validateLivePrimaryMarketPricing route navAsset
        opPricingNavEpoch opPricingReservePacketHash blockHeight = Except.ok ()) :
    route.paused = false ∧
    route.liveValueEnabled = true ∧
    navAsset.halted = false ∧
    navAsset.finalizedEpoch > 0 ∧
    navAsset.finalizedNavPerUnit > 0 ∧
    navAsset.finalizedReservePacketHash ≠ "" ∧
    route.policy.pricingNavEpoch = navAsset.finalizedEpoch ∧
    route.policy.pricingReservePacketHash = navAsset.finalizedReservePacketHash ∧
    opPricingNavEpoch = navAsset.finalizedEpoch ∧
    opPricingReservePacketHash = navAsset.finalizedReservePacketHash := by
  unfold validateLivePrimaryMarketPricing at h
  by_cases h1 : (route.paused || !route.liveValueEnabled) = true
  · simp [h1] at h
  · simp only [h1, Bool.false_eq_true, ↓reduceIte] at h
    by_cases h2 : (route.nativeNavAssetId != navAsset.assetId) = true
    · simp [h2] at h
    · simp only [h2, Bool.false_eq_true, ↓reduceIte] at h
      by_cases h3 : (!route.policy.validBool) = true
      · simp [h3] at h
      · simp only [h3, Bool.false_eq_true, ↓reduceIte] at h
        by_cases h4 : (blockHeight < route.policy.validFromHeight ||
            blockHeight > route.policy.expiresAtHeight) = true
        · simp [h4] at h
        · simp only [h4, Bool.false_eq_true, ↓reduceIte] at h
          by_cases h5 : navAsset.halted = true
          · simp [h5] at h
          · simp only [h5, Bool.false_eq_true, ↓reduceIte] at h
            by_cases h6 : (navAsset.finalizedEpoch == 0 ||
                navAsset.finalizedNavPerUnit == 0 ||
                navAsset.finalizedReservePacketHash == "") = true
            · simp [h6] at h
            · simp only [h6, Bool.false_eq_true, ↓reduceIte] at h
              by_cases h7 : (navAsset.finalizedAtHeight == 0) = true
              · simp [h7] at h
              · simp only [h7, Bool.false_eq_true, ↓reduceIte] at h
                by_cases h8 : blockHeight > navAsset.finalizedAtHeight + MAX_PRICING_AGE_BLOCKS
                · simp [h8] at h
                · simp only [h8, ↓reduceIte] at h
                  by_cases h9 : blockHeight > navAsset.finalizedAtHeight + route.policy.maxNavAgeBlocks
                  · simp [h9] at h
                  · simp only [h9, ↓reduceIte] at h
                    by_cases h10 : (opPricingNavEpoch != navAsset.finalizedEpoch ||
                        opPricingNavEpoch != route.policy.pricingNavEpoch ||
                        opPricingReservePacketHash != navAsset.finalizedReservePacketHash ||
                        opPricingReservePacketHash != route.policy.pricingReservePacketHash) = true
                    · simp [h10] at h
                    · have hpaused : route.paused = false := by
                        cases hp : route.paused
                        · rfl
                        · simp [hp] at h1
                      have hlive : route.liveValueEnabled = true := by
                        cases hl : route.liveValueEnabled
                        · simp [hl] at h1
                        · rfl
                      have hhalted : navAsset.halted = false := by
                        cases hh : navAsset.halted
                        · rfl
                        · exact absurd hh h5
                      have hfePos : navAsset.finalizedEpoch > 0 := by
                        cases hfe : navAsset.finalizedEpoch with
                        | zero => simp [hfe] at h6
                        | succ _ => omega
                      have hnavPos : navAsset.finalizedNavPerUnit > 0 := by
                        cases hnv : navAsset.finalizedNavPerUnit with
                        | zero => simp [hnv] at h6
                        | succ _ => omega
                      have hhashNe : navAsset.finalizedReservePacketHash ≠ "" := by
                        intro heq
                        simp [heq] at h6
                      simp only [Bool.or_eq_true, bne_iff_ne] at h10
                      have hopEpochFin : opPricingNavEpoch = navAsset.finalizedEpoch := by
                        by_cases heq : opPricingNavEpoch = navAsset.finalizedEpoch
                        · exact heq
                        · exfalso; exact h10 (Or.inl (Or.inl (Or.inl heq)))
                      have hopEpochPol : opPricingNavEpoch = route.policy.pricingNavEpoch := by
                        by_cases heq : opPricingNavEpoch = route.policy.pricingNavEpoch
                        · exact heq
                        · exfalso; exact h10 (Or.inl (Or.inl (Or.inr heq)))
                      have hopHashFin : opPricingReservePacketHash = navAsset.finalizedReservePacketHash := by
                        by_cases heq : opPricingReservePacketHash = navAsset.finalizedReservePacketHash
                        · exact heq
                        · exfalso; exact h10 (Or.inl (Or.inr heq))
                      have hopHashPol : opPricingReservePacketHash = route.policy.pricingReservePacketHash := by
                        by_cases heq : opPricingReservePacketHash = route.policy.pricingReservePacketHash
                        · exact heq
                        · exfalso; exact h10 (Or.inr heq)
                      exact ⟨hpaused, hlive, hhalted, hfePos, hnavPos, hhashNe,
                        by rw [← hopEpochPol, hopEpochFin],
                        by rw [← hopHashPol, hopHashFin],
                        hopEpochFin, hopHashFin⟩

/-- Theorem 11: Every accepted `advanceRouteEpoch` strictly increments both
    `routeEpoch` and `policy.policyEpoch` by 1 and pins the finalized NAV packet. -/
theorem route_epoch_strictly_monotone
    {route route' : GovernedRouteV2} {navAsset : NavAssetGovernance}
    {operator : String} {priorRouteEpoch nextRouteEpoch blockHeight : Nat}
    {nextPolicy : PrimaryMarketPolicyV2} {liveValueEnabled : Bool}
    (h : advanceRouteEpoch route navAsset operator priorRouteEpoch nextRouteEpoch
        nextPolicy liveValueEnabled blockHeight = Except.ok route') :
    route.routeEpoch < route'.routeEpoch ∧
    route'.routeEpoch = route.routeEpoch + 1 ∧
    route.policy.policyEpoch < route'.policy.policyEpoch ∧
    route'.policy.policyEpoch = route.policy.policyEpoch + 1 ∧
    route'.latestFinalizedNavEpoch = navAsset.finalizedEpoch ∧
    route'.policy.pricingReservePacketHash = navAsset.finalizedReservePacketHash := by
  unfold advanceRouteEpoch at h
  by_cases h1 : (route.nativeNavAssetId != navAsset.assetId) = true
  · simp [h1] at h
  · simp only [h1, Bool.false_eq_true, ↓reduceIte] at h
    by_cases h2 : (operator != navAsset.issuer && operator != navAsset.reserveOperator) = true
    · simp [h2] at h
    · simp only [h2, Bool.false_eq_true, ↓reduceIte] at h
      by_cases h3 : (!nextPolicy.validBool) = true
      · simp [h3] at h
      · simp only [h3, Bool.false_eq_true, ↓reduceIte] at h
        by_cases h4 : (navAsset.finalizedEpoch == 0 || navAsset.finalizedReservePacketHash == "") = true
        · simp [h4] at h
        · simp only [h4, Bool.false_eq_true, ↓reduceIte] at h
          by_cases h5 : (nextPolicy.pricingNavEpoch != navAsset.finalizedEpoch ||
              nextPolicy.pricingReservePacketHash != navAsset.finalizedReservePacketHash ||
              blockHeight < nextPolicy.validFromHeight ||
              blockHeight > nextPolicy.expiresAtHeight) = true
          · simp [h5] at h
          · simp only [h5, Bool.false_eq_true, ↓reduceIte] at h
            by_cases h6 : (priorRouteEpoch != route.routeEpoch ||
                nextRouteEpoch != route.routeEpoch + 1 ||
                nextPolicy.policyEpoch != route.policy.policyEpoch + 1 ||
                route.activeReservationsCount != 0 ||
                route.exportEntitlementsCount != 0) = true
            · simp [h6] at h
            · simp only [h6, Bool.false_eq_true, ↓reduceIte] at h
              by_cases h7 : (nextPolicy.issueCapacityAtoms > route.routeSupplyCap ||
                  nextPolicy.redeemCapacityAtoms > route.routeSupplyCap ||
                  route.packetNotionalCap > nextPolicy.maxOrderAtoms) = true
              · simp [h7] at h
              · simp only [h7, Bool.false_eq_true, ↓reduceIte, Except.ok.injEq] at h
                subst h
                dsimp only
                simp only [Bool.or_eq_true, bne_iff_ne, decide_eq_true_eq] at h5 h6
                have hnextEpoch : nextRouteEpoch = route.routeEpoch + 1 := by
                  by_cases heq : nextRouteEpoch = route.routeEpoch + 1
                  · exact heq
                  · exfalso; exact h6 (Or.inl (Or.inl (Or.inl (Or.inr heq))))
                have hnextPol : nextPolicy.policyEpoch = route.policy.policyEpoch + 1 := by
                  by_cases heq : nextPolicy.policyEpoch = route.policy.policyEpoch + 1
                  · exact heq
                  · exfalso; exact h6 (Or.inl (Or.inl (Or.inr heq)))
                have hfinEpoch : nextPolicy.pricingNavEpoch = navAsset.finalizedEpoch := by
                  by_cases heq : nextPolicy.pricingNavEpoch = navAsset.finalizedEpoch
                  · exact heq
                  · exfalso; exact h5 (Or.inl (Or.inl (Or.inl heq)))
                have hfinHash : nextPolicy.pricingReservePacketHash = navAsset.finalizedReservePacketHash := by
                  by_cases heq : nextPolicy.pricingReservePacketHash = navAsset.finalizedReservePacketHash
                  · exact heq
                  · exfalso; exact h5 (Or.inl (Or.inl (Or.inr heq)))
                exact ⟨by omega, hnextEpoch, by omega, hnextPol, hfinEpoch, hfinHash⟩

/-- Multi-step monotonicity: any finite sequence of accepted route epoch advances
    increases `routeEpoch` and `policyEpoch` by exactly `steps.length` (strictly
    increasing whenever `steps.length > 0`). -/
theorem route_epoch_strictly_monotone_steps
    {route route' : GovernedRouteV2} {steps : List RouteEpochAdvanceInput}
    (h : advanceRouteEpochSteps route steps = Except.ok route') :
    route'.routeEpoch = route.routeEpoch + steps.length ∧
    route'.policy.policyEpoch = route.policy.policyEpoch + steps.length ∧
    (steps.length > 0 → route.routeEpoch < route'.routeEpoch) := by
  induction steps generalizing route with
  | nil =>
    simp only [advanceRouteEpochSteps, Except.ok.injEq] at h
    subst h
    simp
  | cons inp rest ih =>
    unfold advanceRouteEpochSteps at h
    cases hstep : advanceRouteEpoch route inp.navAsset inp.operator
        inp.priorRouteEpoch inp.nextRouteEpoch inp.nextPolicy
        inp.liveValueEnabled inp.blockHeight with
    | error err =>
      simp [hstep, bind, Except.bind] at h
    | ok mid =>
      simp only [hstep, bind, Except.bind] at h
      have hsingle := route_epoch_strictly_monotone hstep
      have hrest := ih h
      simp only [List.length_cons]
      refine ⟨by omega, by omega, fun _ => by omega⟩

end NavcoinVault

namespace NavcoinVault

/-- Parsed strict valuation units. Malformed and unsupported names map to
    unknown. USDC and micro_usd share a scale independent of asset precision. -/
inductive ValuationUnit where
  | usd (exponent : Nat)
  | usdc
  | microUsd
  | unknown

def strictScale : ValuationUnit → Option Nat
  | .usd n => if n ≤ 38 then some (10 ^ n) else none
  | .usdc | .microUsd => some 1000000
  | .unknown => none

/-- For the SP1 reserve statement the scale must also fit a u64. -/
def reserveScale (u : ValuationUnit) : Option Nat :=
  (strictScale u).filter (· < 2 ^ 64)

theorem reserve_scale_boundaries :
    reserveScale .usdc = some 1000000 ∧ reserveScale .microUsd = some 1000000 ∧
    reserveScale (.usd 19) = some (10 ^ 19) ∧ reserveScale (.usd 20) = none ∧
    strictScale (.usd 38) = some (10 ^ 38) ∧ strictScale (.usd 39) = none ∧
    strictScale .unknown = none := by decide

/-- vault_bridge_settlement_atoms_with_mode in strict mode, on successful
    checked arithmetic. Convert before rounding, once, in settlement units. -/
def strictPrice (nav settlement : ValuationUnit) (precision price : Nat) :
    Option (Nat × Nat) := do
  let n ← strictScale nav
  let s ← strictScale settlement
  if n = s then some (price, 10 ^ precision)
  else some (price * s, n * 10 ^ precision)

theorem strict_price_split_bound {nav settlement : ValuationUnit} {precision price num den : Nat}
    (h : strictPrice nav settlement precision price = some (num, den))
    (parts : List Nat) (issue redeem : Nat) (hr : redeem ≤ BPS) (hi : BPS ≤ issue) :
    (parts.map (fun a => baseValueFloor a num den)).sum ≤ baseValueCeil parts.sum num den ∧
    (parts.map (fun a => redeemSettlementOutput (baseValueFloor a num den) redeem)).sum ≤
      subscribeSettlementDue (baseValueCeil parts.sum num den) issue := by
  have pos {u : ValuationUnit} {v : Nat} (ok : strictScale u = some v) : 0 < v := by
    cases u with
    | usd n =>
      simp only [strictScale] at ok
      split at ok
      · cases ok; exact Nat.pow_pos (by decide)
      · cases ok
    | usdc | microUsd => cases ok; decide
    | unknown => cases ok
  apply primary_split_redemption_fixed_with_floor_base_value parts num den issue redeem _ hr hi
  unfold strictPrice at h
  cases hn : strictScale nav with
  | none => simp [hn] at h
  | some n =>
    cases hs : strictScale settlement with
    | none => simp [hn, hs] at h
    | some s =>
      simp only [hn, hs, bind, Option.bind] at h
      split at h
      · cases h; exact Nat.pow_pos (by decide)
      · cases h; exact Nat.mul_pos (pos hn) (Nat.pow_pos (by decide))

/-- Projection of an authenticated SP1 cutoff. Root verification, flow
    reconciliation and snapshot ID computation remain external premises. -/
structure Cutoff where
  id : String
  assetId : String
  epoch : Nat
  packetHash : String
  navPerUnit : Nat
  deriving DecidableEq

def finalizeWithCutoff (gate submitted : Nat) (snapshot : Cutoff) (packetId : Option String)
    (asset : NavAssetGovernance) (pkt : NavReservePacket)
    (addr key : String) (epoch height : Nat) :
    Except String (NavAssetGovernance × NavReservePacket × String) :=
  if submitted < gate then .error "nav_overlay_resubmit_required"
  else if packetId = some snapshot.id ∧ snapshot.assetId = pkt.assetId ∧
      snapshot.epoch = pkt.epoch ∧ snapshot.packetHash = pkt.reservePacketHash ∧
      snapshot.navPerUnit = pkt.navPerUnit then
    (navEpochFinalize asset pkt addr key epoch height).map fun (a, p) => (a, p, snapshot.id)
  else .error "invalid_cutoff"

/-- Post-activation SP1 finalization binds the active snapshot without
    bypassing issuer authentication or the existing controlled-source guard. -/
theorem cutoff_finalize_binding {gate submitted epoch height : Nat} {snapshot : Cutoff}
    {packetId : Option String} {asset next : NavAssetGovernance} {pkt out : NavReservePacket}
    {addr key active : String}
    (h : finalizeWithCutoff gate submitted snapshot packetId asset pkt addr key epoch height =
      .ok (next, out, active)) :
    gate ≤ submitted ∧ packetId = some active ∧ snapshot.epoch = pkt.epoch ∧
    snapshot.packetHash = pkt.reservePacketHash ∧ snapshot.navPerUnit = pkt.navPerUnit ∧
    epoch = asset.issuerAuthority.keyEpoch ∧ addr = asset.issuer ∧
    navEpochFinalize asset pkt addr key epoch height = .ok (next, out) := by
  unfold finalizeWithCutoff at h
  split at h
  · cases h
  next fresh =>
    split at h
    · next bound =>
      cases step : navEpochFinalize asset pkt addr key epoch height with
      | error e => simp [step, Except.map] at h
      | ok pair =>
        obtain ⟨a,p⟩ := pair
        rw [step] at h
        cases h
        have auth := issuer_finalize_requires_active_epoch step
        exact ⟨Nat.le_of_not_lt fresh, bound.1, bound.2.2.1, bound.2.2.2.1, bound.2.2.2.2,
          auth.2.1, auth.2.2.2.1, rfl⟩
    · cases h

end NavcoinVault
