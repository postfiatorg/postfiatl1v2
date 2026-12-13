import NavcoinVault.Conformance
import NavcoinVault.Arithmetic
import NavcoinVault.MarketPolicy
import NavcoinVault.RouteState
import NavcoinVault.Transitions
import NavcoinVault.OptionDAndFeeSchedule

/-!
# Axiom Audit (`#print axioms`)

Verifies that every theorem in `NavcoinVault` depends ONLY on Lean's standard
foundational axioms (`propext`, `Classical.choice`, `Quot.sound`) — zero `sorryAx`,
zero custom `axiom`, zero `Lean.ofReduceBool` / `Lean.trustCompiler`.
-/

namespace NavcoinVault.Verify

#print axioms NavcoinVault.Conformance.accepted_trace_exact
#print axioms NavcoinVault.Provenance.authentication_sound
#print axioms NavcoinVault.Provenance.no_unauthenticated_reserve
#print axioms NavcoinVault.Provenance.no_cross_issuer_double_pledge


-- Part A: Arithmetic & Rounding Primitives
#print axioms NavcoinVault.mulDivFloorNat_spec
#print axioms NavcoinVault.mulDivFloor_some_spec
#print axioms NavcoinVault.mulDivCeilNat_spec
#print axioms NavcoinVault.mulDivCeil_some_spec
#print axioms NavcoinVault.mulDivFloor_le_mulDivCeil
#print axioms NavcoinVault.mulDivFloorNat_superadditive
#print axioms NavcoinVault.mulDivCeilNat_subadditive
#print axioms NavcoinVault.integerSqrtFloor_spec
#print axioms NavcoinVault.integerSqrtCeil_spec
#print axioms NavcoinVault.integerSqrtFloor_le_ceil

-- Part A: Market Policy Solvency & Primary-Market Rounding
#print axioms NavcoinVault.computeNavFloor_satisfies_backing_invariant
#print axioms NavcoinVault.computeBackingCapacity_floor_violates_invariant_default_scale
#print axioms NavcoinVault.computeBackingCapacity_floor_violates_invariant_general
#print axioms NavcoinVault.computeBackingCapacity_floor_exact_when_divisible
#print axioms NavcoinVault.computeBackingCapacity_floor_bounded_overshoot
#print axioms NavcoinVault.computeBackingCapacityCeil_preserves_invariant
#print axioms NavcoinVault.computeBackingCapacityExact_sound_and_maximal
#print axioms NavcoinVault.computeDiscountBoundary_le_navFloor
#print axioms NavcoinVault.computePremiumBoundary_ge_navFloor
#print axioms NavcoinVault.computeMintCap_bounded_by_all_limits
#print axioms NavcoinVault.computeReserveDeployCap_bounded_by_all_limits
#print axioms NavcoinVault.primary_roundtrip_single_order_vault_favorable
#print axioms NavcoinVault.primary_split_redemption_par_extracts_profit
#print axioms NavcoinVault.primary_split_redemption_drains_principal_reserve_even_with_spread
#print axioms NavcoinVault.primary_split_redemption_fixed_with_floor_base_value

-- Part B: Multi-Venue Route Conservation & Pause Safety
#print axioms NavcoinVault.initV2_valid
#print axioms NavcoinVault.step_preserves_valid
#print axioms NavcoinVault.steps_preserves_valid
#print axioms NavcoinVault.bridge_transitions_conserve_authorized_supply
#print axioms NavcoinVault.destinationConsume_preserves_ethExposure
#print axioms NavcoinVault.refundSource_shrinks_ethExposure
#print axioms NavcoinVault.returnImport_shrinks_ethExposure
#print axioms NavcoinVault.paused_blocks_exposure_increase
#print axioms NavcoinVault.paused_core_route_blocks_supply_mint
#print axioms NavcoinVault.paused_b23_credit_mints_supply_counterexample
#print axioms NavcoinVault.b23FacilityCreditMintedInventoryV1_preserves_valid
#print axioms NavcoinVault.b23_credit_v1_refuses_unless_live
#print axioms NavcoinVault.not_live_b23_credit_v1_blocks_supply_mint
#print axioms NavcoinVault.b23_credit_v1_eq_legacy_when_live

-- Part C: Option D Issuer/Operator Separation, Pillar 07 Fee Schedule & Route Epoch Binding
#print axioms NavcoinVault.issuer_finalize_requires_active_epoch
#print axioms NavcoinVault.operator_cannot_finalize_nav_epoch
#print axioms NavcoinVault.rotated_epoch_blocks_revoked_issuer_key
#print axioms NavcoinVault.controlled_value_zero_required_when_disallowed
#print axioms NavcoinVault.finalize_controlled_value_zero_when_disallowed
#print axioms NavcoinVault.issue_cost_ge_nav_value
#print axioms NavcoinVault.issue_settlement_conservation
#print axioms NavcoinVault.redeem_payout_le_nav_value
#print axioms NavcoinVault.redeem_min_holder_respects_floor
#print axioms NavcoinVault.create_then_redeem_no_arbitrage
#print axioms NavcoinVault.create_order_then_redeem_no_arbitrage
#print axioms NavcoinVault.live_primary_market_requires_finalized_nav_packet
#print axioms NavcoinVault.route_epoch_strictly_monotone
#print axioms NavcoinVault.route_epoch_strictly_monotone_steps

end NavcoinVault.Verify
