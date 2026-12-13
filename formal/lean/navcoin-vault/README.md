# NAVCoin vault: Lean 4 model and proofs

This package is a hand-written Lean 4 model of the NAVCoin primary-market
arithmetic, the market-ops backing capacity and the PFTL-Uniswap route state
machine, with proofs about the model. It led to the three changes behind the
`navcoin_vault_safety_v1` activation height (PR #368).

Run it with Lean 4.20.0:

```bash
cd formal/lean/navcoin-vault
lake build --wfail                     # warnings are errors
lake env lean NavcoinVault/Verify.lean # prints the axioms of every listed theorem
lake exe navcoin_vault_check           # executable checks on concrete values
```

At the time of writing: 53 theorems listed in `NavcoinVault/Verify.lean`, all
depending only on `propext`, `Classical.choice` and `Quot.sound`; 58 passing
checks; no `sorry`, `admit`, `native_decide` or custom `axiom`.
`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement (104),
every transitively referenced package-local definition (265), and 9 modeled Rust
source files for the repository checker (`scripts/check-lean-formal-proofs`). All
gates pass with `allow = []`.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
the Rust. Nothing ties it mechanically to the Rust source: no extraction, no
generated code, no differential test. If the Rust changes, the model does not.
Rust references name functions in `crates/execution/src/market_policy.rs`,
`nav_vault_asset_execution.rs`, `b23_facility.rs`, `nft_escrow_asset_execution.rs`,
`nav_sp1_verifier.rs`, `root_accounts.rs`, `entrypoints.rs`,
`crates/types/src/account_owned_asset_types.rs`, and
`crates/types/src/market_nav_asset_types.rs` (pinned in `lean-check.toml`
`[sources]` at `db159c4e1`).

`strictPrice` models the parsed strict valuation units and scales the numerator
and denominator before rounding. `strict_price_split_bound` carries the split
redemption bound through that conversion. `finalizeWithCutoff` covers SP1
finalization after activation. It requires resubmission of older packets and
binds the active snapshot to packet fields while preserving issuer checks.
Snapshot authentication, overlay limits, dated principal accounting and flow
reconciliation are outside this projection.

**Numbers are unbounded.** The model uses `Nat`. The Rust uses `u64` and
`u128` with checked arithmetic that fails on overflow. Overflow is not
modelled, so no theorem here says anything about it.

**The route state machine differs from the Rust in known ways.**

- The primary-market transitions (`primarySubscribeV2`, `primaryRedeem`,
  `privatePrimaryIssue`, `privatePrimaryRedeem`) take the base value as a free
  input. The 15-transition theorems therefore say nothing about rounding;
  rounding is covered only by the `MarketPolicy.lean` theorems below.
- The B23 credit errors when no facility route exists; the Rust does nothing.
- Redemption checks the settlement reserve where the Rust private path checks
  legacy principal.
- Nonce, expiry, policy-binding, pricing and NAV-freshness checks are left out.

**General theorems** (for all inputs that meet the stated hypotheses):

- Arithmetic: `mulDivFloorNat_spec`, `mulDivCeilNat_spec`, their `Option`
  forms, `mulDivFloor_le_mulDivCeil`, `mulDivFloorNat_superadditive`,
  `mulDivCeilNat_subadditive`; `integerSqrtFloor_spec` and
  `integerSqrtCeil_spec` for inputs below `2^128`.
- `computeNavFloor_satisfies_backing_invariant`: the computed NAV floor never
  exceeds NAV per unit and satisfies the backing invariant.
- `computeBackingCapacityCeil_preserves_invariant`: with the requirement
  rounded up (the `navcoin_vault_safety_v1` rule), minting any amount up to
  the reported capacity from a state that meets the invariant keeps the
  invariant. Hypotheses: the capacity computation succeeds (nonzero floor and
  unit scale) and the starting state meets the invariant.
- `computeBackingCapacityExact_sound_and_maximal`: `(A·U − S·F) / F` is the
  largest safe mint.
- Legacy (rounded-down) capacity: `computeBackingCapacity_floor_violates_invariant_general`
  (when the product is not divisible and the slack is under one unit, the
  reported capacity breaks the invariant), `computeBackingCapacity_floor_bounded_overshoot`
  (the overshoot stays under one `usd_e8` unit of value) and
  `computeBackingCapacity_floor_exact_when_divisible`.
- Boundaries and caps: `computeDiscountBoundary_le_navFloor`,
  `computePremiumBoundary_ge_navFloor`, `computeMintCap_bounded_by_all_limits`,
  `computeReserveDeployCap_bounded_by_all_limits`.
- `primary_roundtrip_single_order_vault_favorable`: one subscription and one
  redemption of the same amount at the same NAV, with the redeem multiplier at
  most the issue multiplier, pays out no more than was paid in.
- `primary_split_redemption_fixed_with_floor_base_value`: with the redemption
  base value rounded down (the `navcoin_vault_safety_v1` rule), any split of an
  amount into parts debits no more reserve, and pays out no more, than one
  subscription of the whole amount took in. Hypotheses: a positive
  denominator, `redeem_multiplier_bps ≤ 10_000 ≤ issue_multiplier_bps`, one NAV
  for the subscription and every part. It covers the arithmetic only.
- Route state machine: `initV2_valid`, `step_preserves_valid`,
  `steps_preserves_valid`, `bridge_transitions_conserve_authorized_supply`,
  the exposure lemmas, `paused_blocks_exposure_increase`,
  `paused_core_route_blocks_supply_mint`.
- B23 credit from `navcoin_vault_safety_v1`:
  `b23FacilityCreditMintedInventoryV1_preserves_valid`,
  `b23_credit_v1_refuses_unless_live` (refused while paused or with live value
  disabled), `not_live_b23_credit_v1_blocks_supply_mint`, and
  `b23_credit_v1_eq_legacy_when_live` (on a live route nothing else changes).
- Option D issuer/operator authority separation (`OptionDAndFeeSchedule.lean`):
  `issuer_finalize_requires_active_epoch` (finalizing a NAV epoch requires an
  active Option D `keyEpoch > 0` with matching issuer address, active everyday
  key, and key epoch), `operator_cannot_finalize_nav_epoch` (under
  `reserveOperator ≠ issuer`, the reserve operator can never finalize),
  `rotated_epoch_blocks_revoked_issuer_key` (after everyday key rotation, the
  revoked key fails at every epoch and the stale epoch fails with every key),
  `controlled_value_zero_required_when_disallowed` and
  `finalize_controlled_value_zero_when_disallowed` (`allow_controlled_sources = false`
  forces `controlled_value = 0` and zero controlled trust counts).
- Pillar 07 deterministic primary-market fee conservation & rounding safety
  (`OptionDAndFeeSchedule.lean`): `issue_cost_ge_nav_value`,
  `issue_settlement_conservation` (exact reserve + spread + refund PFUSDC atom
  conservation), `redeem_payout_le_nav_value`, `redeem_min_holder_respects_floor`
  (honors both the holder's `min_settlement_value_atoms` slippage floor and the
  protocol's 500 bps spread guardrail), `create_then_redeem_no_arbitrage`
  (`redeemPayout (issueMint pfusdc) ≤ pfusdc` for all valid `issue_bps ≥ 10_000`,
  `redeem_bps ≤ 10_000`, `nav > 0`, `denom > 0`), and
  `create_order_then_redeem_no_arbitrage`.
- Route activation & finalized NAV epoch binding (`OptionDAndFeeSchedule.lean`):
  `live_primary_market_requires_finalized_nav_packet` (matches both
  `pricing_nav_epoch` and `pricing_reserve_packet_hash` against an unhalted,
  finalized NAV asset), `route_epoch_strictly_monotone`, and
  `route_epoch_strictly_monotone_steps`.

**Concrete examples** (one fixed input, closed by `decide`, `rfl` or an
explicit witness; they show that a case exists, nothing more):

- `computeBackingCapacity_floor_violates_invariant_default_scale`: A = $1.00,
  S = 10^18 − 1, floor $1.00; the legacy rounding reports 10^10 atoms, the
  exact capacity is 1.
- `primary_split_redemption_par_extracts_profit` and
  `primary_split_redemption_drains_principal_reserve_even_with_spread`: NAV
  1.000001, 100 one-atom redemptions under the legacy ceil base value.
- `paused_b23_credit_mints_supply_counterexample`: the legacy B23 credit
  raises supply on a paused, value-disabled route.

## How large the legacy effects are

- Capacity: an advisory figure written to the market-ops envelope. No mint
  checks it. The overstatement is at most about `unit_scale / nav_floor` atoms
  and does not accumulate.
- Redemption rounding: at most one settlement atom (0.000001 USDC) per
  redemption, taken from the route's reserve.
- B23 mint: only the asset's issuer can sign the mint, and the issuer can also
  unpause the route.
