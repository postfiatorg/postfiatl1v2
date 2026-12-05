import NavcoinVault.Arithmetic
import NavcoinVault.MarketPolicy
import NavcoinVault.RouteState
import NavcoinVault.Transitions
import NavcoinVault.SourceReserve

/-!
# Axiom Audit (`#print axioms`)

Verifies that every theorem in `NavcoinVault` depends ONLY on Lean's standard
foundational axioms (`propext`, `Classical.choice`, `Quot.sound`) — zero `sorryAx`,
zero custom `axiom`, zero `Lean.ofReduceBool` / `Lean.trustCompiler`.
-/

namespace NavcoinVault.Verify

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

-- Part C: Liveness (R11, R13), the legacy primary subscribe and the replay flag
#print axioms NavcoinVault.legacyPrimarySubscribe_preserves_valid
#print axioms NavcoinVault.paused_route_refuses_live_transitions
#print axioms NavcoinVault.value_disabled_route_refuses_live_transitions
#print axioms NavcoinVault.replay_flag_irrelevant_when_value_enabled
#print axioms NavcoinVault.replay_legacy_subscribe_mints_on_value_disabled_route
#print axioms NavcoinVault.exit_step_independent_of_liveness
#print axioms NavcoinVault.exit_step_succeeds_on_paused_or_value_disabled_route
#print axioms NavcoinVault.exit_step_keeps_liveness_flags

-- Part D: Per-source reserve principal and the pooled remainder
#print axioms NavcoinVault.reserveStep_preserves_valid
#print axioms NavcoinVault.pooled_redeem_refused_beyond_pooled_remainder
#print axioms NavcoinVault.pooled_redeem_draws_only_on_pooled_remainder
#print axioms NavcoinVault.source_redeem_draws_only_on_named_source
#print axioms NavcoinVault.source_redeem_refused_beyond_named_principal
#print axioms NavcoinVault.credit_keeps_pooled_and_sources_apart

end NavcoinVault.Verify
