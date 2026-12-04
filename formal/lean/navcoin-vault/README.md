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

The same executable has a differential mode. It reads cases from stdin and
prints what the model computes, and a Rust test compares that with the Rust
functions on the same inputs (NAV floor, backing capacity under both
roundings, settlement base value under both roundings, both multiplier steps):

```bash
# from the repository root; needs `lake` on PATH
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture
```

At the time of writing: 53 theorems listed in `NavcoinVault/Verify.lean`, all
depending only on `propext`, `Classical.choice` and `Quot.sound`; 56 passing
checks; no `sorry`, `admit`, `native_decide` or custom `axiom`.
`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement (103)
and every transitively referenced package-local definition (178) for the
repository checker (`scripts/check-lean-formal-proofs` from PR #369). All gates
pass.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
the Rust. Nothing derives it from the Rust source: no extraction and no
generated code. One differential test (above) runs the arithmetic functions of
both on the same inputs; it does not cover the route state machine. If the
Rust changes, the model does not.
Rust references name functions in `crates/execution/src/market_policy.rs`,
`nav_vault_asset_execution.rs` and `b23_facility.rs` as of main at
`cade001b2`, plus the `navcoin_vault_safety_v1` gate added by PR #368. The separate source-principal model follows
`crates/execution/src/pftl_source_settlement.rs` and assumes the source is eligible for issue.

**Numbers are unbounded.** The model uses `Nat`. The Rust uses `u64` and
`u128` with checked arithmetic that fails on overflow. Overflow is not
modelled, so no theorem here says anything about it.

**The route state machine differs from the Rust in known ways.**

- The primary-market transitions (`primarySubscribeV2`, `primaryRedeem`,
  `privatePrimaryIssue`, `privatePrimaryRedeem`) take the base value as a free
  input. The transition theorems therefore say nothing about rounding;
  rounding is covered only by the `MarketPolicy.lean` theorems below.
- The B23 credit errors when no facility route exists; the Rust does nothing.
- The route machine keeps one reserve figure. Per-source principal and the
  pooled remainder are modelled separately in `SourceReserve.lean`; the two
  models are not composed.
- The legacy primary subscribe takes the ledger-derived price as a free input.
- The replay flag is an argument of the three transitions that take it in the
  Rust (legacy primary subscribe, export debit, destination consume).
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
- Liveness: `paused_route_refuses_live_transitions` (on a paused route every
  transition that needs a live route is refused with
  `pftl_uniswap_route_paused`, whatever its replay flag),
  `value_disabled_route_refuses_live_transitions` (the same with live value
  disabled, for a transition that does not carry the replay flag),
  `replay_flag_irrelevant_when_value_enabled`.
- Exits: `exit_step_independent_of_liveness` (public and private redemption, source refund
  and return import give the same result whatever `paused` and
  `liveValueEnabled` are), `exit_step_succeeds_on_paused_or_value_disabled_route`,
  `exit_step_keeps_liveness_flags`.
- Legacy primary subscribe: `legacyPrimarySubscribe_preserves_valid`, and it is
  a case of `step_preserves_valid`.
- Per-source reserve (`SourceReserve.lean`): `reserveStep_preserves_valid`
  (source principal never exceeds the aggregate reserve),
  `pooled_redeem_draws_only_on_pooled_remainder`,
  `pooled_redeem_refused_beyond_pooled_remainder`,
  `source_redeem_draws_only_on_named_source`,
  `source_redeem_refused_beyond_named_principal`,
  `credit_keeps_pooled_and_sources_apart`.
- B23 credit from `navcoin_vault_safety_v1`:
  `b23FacilityCreditMintedInventoryV1_preserves_valid`,
  `b23_credit_v1_refuses_unless_live` (refused while paused or with live value
  disabled), `not_live_b23_credit_v1_blocks_supply_mint`, and
  `b23_credit_v1_eq_legacy_when_live` (on a live route nothing else changes).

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
- `replay_legacy_subscribe_mints_on_value_disabled_route`: on an unpaused route
  with live value disabled, the legacy primary subscribe is refused without
  the replay flag and mints with it.

## How large the legacy effects are

- Capacity: an advisory figure written to the market-ops envelope. No mint
  checks it. The overstatement is at most about `unit_scale / nav_floor` atoms
  and does not accumulate.
- Redemption rounding: at most one settlement atom (0.000001 USDC) per
  redemption, taken from the route's reserve.
- B23 mint: only the asset's issuer can sign the mint, and the issuer can also
  unpause the route.
