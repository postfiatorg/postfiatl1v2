# NAVCoin Vault Specification v1

**Status:** Implemented in code; the gated rules are not yet live on any network (see Live status). The four rules marked *gated* (R3, R5, R6, R12) take effect at the governed height `navcoin_vault_safety_v1_activation_height`; before that height, and while no height is set, the legacy rule applies.
**Live status, checked 2026-12-02:** not active on `postfiat-wan-devnet-2`. At height 2255 the running release (`v0.5.0-devnet2`, build `9f04bf2a`) predates PR #368, `navcoin_bridge_supply_status` returns no `navcoin_vault_safety_v1_activation_height` field, and no amendment sets a height. The chain applies the legacy rules today. The ungated rules are live.
**Version scope:** Rust at `postfiatl1v2` commit `9119f856e` (PR #368). All five files below are read at that commit. It is the last commit that changed `market_policy.rs`, `nav_vault_asset_execution.rs` and `b23_facility.rs`. Two files were last changed by ancestors: `pftl_source_settlement.rs` at `0b5a25ad1`, and the `crates/types` file, which holds the route state and its `validate()` check, at `fe4955093` (PR #295). Every cited test is read at that commit except eight added after it in `crates/execution/src/navcoin_vault_safety_tests.rs`: the three R13 tests and the tests named in open items G1 and G3. They change no rule.
**Component:** `navcoin` (`superstructure/navcoin/component.toml`)
**Code:** `crates/execution/src/market_policy.rs`, `crates/execution/src/nav_vault_asset_execution.rs`, `crates/execution/src/b23_facility.rs`, `crates/execution/src/pftl_source_settlement.rs`, `crates/types/src/market_nav_asset_types.rs`
**Lean model:** `formal/lean/navcoin-vault` (Lean 4.20.0; 53 headline theorems, 103 theorems counting helper lemmas; 56 executable checks). It is a hand-written model of the Rust. It is not a verification of the Rust. One differential test runs the arithmetic of both on the same inputs (Section 7.2).
**Related:** the reserve bridge that brings a source ERC-20 into capacity is specified in `docs/specs/vault-bridge-navcoin-profile.md`. Activation steps are in `docs/runbooks/navcoin-vault-safety-v1-activation.md`.

## 1. What this component does

A NAVCoin is an issued asset whose price in the primary market is its net asset value (NAV) per unit. The vault holds the settlement asset that backs it. This spec fixes four things:

1. **NAV floor and backing.** How the NAV floor is computed from verified net assets and supply, and the inequality that says the supply is backed.
2. **Mint capacity.** How many more atoms can be minted without breaking that inequality.
3. **Primary market arithmetic.** What a subscriber pays in, what a redeemer is paid out, and which way each amount rounds.
4. **Route accounting.** The state of one PFTL-Uniswap route: where every atom of supply sits, the exposure cap, reservations, export packets, pause.

Two limits on what this spec guarantees, stated first:

- **R1 to R3 are published figures, not mint checks.** Validators compute the NAV floor and the mint capacity and cross-check them in the `market_ops_finalize` envelope. No mint is refused because of them. Section 3.3 says what does limit a mint, and open item G6 tracks the decision.
- **The gated rules R3, R5, R6 and R12 are not live.** The redemption rounding leak of Section 4.3 is open on `postfiat-wan-devnet-2` until activation (open item G7).

One principle drives every rounding choice: **a remainder never leaves the vault.** An amount paid into the vault rounds up. An amount paid out of the vault rounds down.

### Out of scope

- Proving the reserve itself (the reserve packet, its SP1 proof, source roots). See `crates/nav_reserve_protocol` and the vault bridge profile spec.
- Receipt and checkpoint proofs for the Ethereum side (`crates/pftl_uniswap_proofs`).
- The Uniswap pool, its price, and venue evidence replay (`replay_evm_venue_evidence`).
- The response curves that turn discount and premium metrics into basis points.
- Fees charged by an issuer.

## 2. Rules

Symbols: `A` = verified net assets in USD with 8 decimals (`usd_e8`). `S` = valid global supply in atoms. `U` = unit scale (atoms per whole unit, default `10^18`). `F` = NAV floor in `usd_e8` per whole unit. `A`, `S`, `U` and `F` describe the whole asset and are used in Section 3. The primary market in Section 4 uses a different figure, the `nav_per_unit` of the finalized reserve packet, in the asset's own valuation unit. All division is integer division. `floor(x·y/z)` is `mul_div_floor`; `ceil(x·y/z)` is `mul_div_ceil`.

| # | Rule | Gated |
| --- | --- | --- |
| R1 | **Backing invariant.** A state is backed when `A·U ≥ S·F`. | no |
| R2 | **The NAV floor is backed by construction.** `nav_per_unit_usd_e8 = floor(A·U/S)` and `F = floor(nav_per_unit_usd_e8·f/10000)` with `f ≤ 10000`. Then `F ≤ nav_per_unit_usd_e8` and R1 holds. | no |
| R3 | **The published capacity is never too high.** `required = ceil(S·F/U)`, `remaining_usd = A − required` (zero if negative), `remaining_atoms = floor(remaining_usd·U/F)`. Minting any amount up to `remaining_atoms` from a backed state leaves it backed. | yes |
| R4 | **Inflows round up.** The base value of an amount entering the vault is `ceil(amount·nav_per_unit/10^precision)`. The subscriber pays `ceil(base·issue_multiplier/10000)`. | no |
| R5 | **Outflows round down.** The base value of a redeemed amount is `floor(amount·nav_per_unit/10^precision)`. The redeemer is paid `floor(base·redeem_multiplier/10000)`. | yes |
| R6 | **Splitting gains nothing.** Redeeming an amount in any number of parts debits no more reserve, and pays out no more, than subscribing the whole amount paid in. | yes (follows from R4 and R5) |
| R7 | **The spread is one-sided.** `issue_multiplier ≥ 10000`, `0 < redeem_multiplier ≤ 10000`, and each is within 500 basis points of 10000. | no |
| R8 | **Supply is conserved on a route.** `pftl_spendable + outstanding_bridge_claims + pending_return_import_claims + ethereum_spendable + other_registered_venue = authorized_valid_supply`, and the per-wallet native balances sum to `pftl_spendable`. | no |
| R9 | **Exposure is capped.** On a v2 route, `ethereum_spendable + outstanding_bridge_claims + reservations + export entitlements ≤ route_supply_cap`. | no |
| R10 | **Bridge moves never change supply.** Export debit, source refund, destination consume and return import leave `authorized_valid_supply` unchanged. | no |
| R11 | **A paused route takes nothing in and sends nothing out to Ethereum.** While `paused` is true or `live_value_enabled` is false, order reserve, both subscribes (legacy and v2), private issue, reserve funding, both export debits and destination consume are refused with `pftl_uniswap_route_paused`. One exception exists for replay only: when a node replays archived blocks with the compatibility flag `allow_legacy_pftl_uniswap_disabled_live_value_replay`, three handlers accept `live_value_enabled = false`: the legacy primary subscribe, export debit and destination consume. The legacy subscribe raises supply. Subscribe v2, order reserve, private issue and reserve funding never take the flag. No handler accepts `paused = true`. | no |
| R12 | **A B23 facility mint follows R11.** An issuer `nav_mint_at_nav` into an opted-in facility route is refused while the route is not live. | yes |
| R13 | **The pause flag alone does not block an exit.** Public and private route redemption, source refund and return import make no liveness check, so they execute on a paused route. Other conditions still apply (Section 4.2). Source refund and return import are operator transactions: a holder cannot submit them. | no |

### Rule-to-evidence table

| Rule | Rust function | Rust test | Lean theorem |
| --- | --- | --- | --- |
| R1 | `post_mint_backing_invariant_holds_with_unit_scale` | `compute_backing_capacity_never_violates_post_mint_invariant` | definition `postMintBackingInvariantHoldsWithUnitScale` |
| R2 | `compute_nav_floor_with_unit_scale` | (unit tests in `market_policy.rs`) | `computeNavFloor_satisfies_backing_invariant` |
| R3 | `compute_backing_capacity_with_rounding` (`RequirementRounding::VaultSafeV1`) | `capacity_never_breaks_the_backing_invariant_sweep`, `market_ops_finalize_requirement_rounding_follows_activation` | `computeBackingCapacityCeil_preserves_invariant`, `computeBackingCapacityExact_sound_and_maximal` |
| R4 | `vault_bridge_settlement_atoms` with `SettlementRounding::Ceil` (through `pftl_uniswap_v2_base_value`), `apply_pftl_uniswap_primary_subscribe_v2` | base value: `split_redemption_cannot_extract_rounding_atoms_after_activation` (100 atoms at NAV 1.000001 give 101). Multiplier step: `subscribe_multiplier_step_rounds_up` (base 901,032 at multiplier 10050 is due 905,538; 905,537 and 905,539 are refused with `pftl_uniswap_subscription_slippage`) | `mulDivCeilNat_spec`, `primary_roundtrip_single_order_vault_favorable` |
| R5 | `SettlementRounding::vault_outflow`, `apply_pftl_uniswap_primary_redeem` | `public_redeem_rounding_follows_activation_height` | `mulDivFloorNat_spec`, `mulDivFloor_le_mulDivCeil` |
| R6 | same as R4 and R5 | `split_redemption_cannot_extract_rounding_atoms_after_activation`, `split_redemption_never_pays_out_more_than_paid_in_sweep` | `primary_split_redemption_fixed_with_floor_base_value` |
| R7 | `PftlUniswapPrimaryMarketPolicyV2::validate` | `primary_policy_still_accepts_the_a666_fee`, `primary_policy_rejects_an_extortionate_spread` (`crates/types/src/tests.rs`) | none. R7 is assumed by the R6 theorem (hypotheses `hredeem`, `hissue`), not proved |
| R8, R9 | `PftlUniswapConsensusRouteState::validate` | R8: `route_state_that_breaks_supply_conservation_is_refused` (eight broken states; each is refused by `validate()` with its own message, and a redemption on it is refused with `bad_pftl_uniswap_route`). R9: one assertion of `pftl_uniswap_route_supply_cap_exceeded` inside `pftl_uniswap_consensus_subscribe_export_and_refund_moves_real_balances` | `initV2_valid`, `step_preserves_valid`, `steps_preserves_valid` |
| R10 | export, refund, consume and return-import handlers | refund and return import: the two R13 tests assert that `authorized_valid_supply_atoms` is unchanged. Export debit and destination consume: inside the route tests of `market_nav_execution_tests.rs` only | `bridge_transitions_conserve_authorized_supply` |
| R11 | `ensure_pftl_uniswap_route_live` | private issue: `paused_or_value_disabled_route_refuses_private_issue`. Reserve funding: `paused_or_value_disabled_route_refuses_reserve_funding`. Each covers paused, live value disabled, and both, and accepts the same operation on a live route. The other handlers: five assertions of `pftl_uniswap_route_paused` in one test, `pftl_uniswap_consensus_subscribe_export_and_refund_moves_real_balances` (subscribe, export debit, destination consume, order reserve, and one case with live value disabled) | the refusals: `paused_route_refuses_live_transitions`, `value_disabled_route_refuses_live_transitions`. The replay exception: `replay_flag_irrelevant_when_value_enabled`, `replay_legacy_subscribe_mints_on_value_disabled_route`. The effect: `paused_blocks_exposure_increase`, `paused_core_route_blocks_supply_mint`. Reserve funding is not a transition of the route model (L8) |
| R12 | `b23_facility_credit_minted_inventory` | `b23_mint_route_rule_follows_activation_height` | `b23_credit_v1_refuses_unless_live`, `not_live_b23_credit_v1_blocks_supply_mint`, `b23_credit_v1_eq_legacy_when_live` |
| R13 | `apply_pftl_uniswap_primary_redeem`, `apply_asset_orchard_private_primary_redeem_route_transition`, `apply_pftl_uniswap_refund_source`, `apply_pftl_uniswap_return_import` (no live check, by design) | public redemption: `paused_or_value_disabled_route_still_redeems`. Source refund: `paused_or_value_disabled_route_still_refunds_source`. Return import: `paused_or_value_disabled_route_still_imports_return`. Each covers paused, live value disabled, and both | `exit_step_independent_of_liveness`, `exit_step_succeeds_on_paused_or_value_disabled_route`, `exit_step_keeps_liveness_flags` |

Where the tests are: `market_ops_finalize_requirement_rounding_follows_activation` is in `crates/execution/src/bridge_governance_execution_tests.rs`. `compute_backing_capacity_never_violates_post_mint_invariant` is in `crates/execution/src/market_policy.rs`. `pftl_uniswap_consensus_subscribe_export_and_refund_moves_real_balances` is in `crates/execution/src/market_nav_execution_tests.rs`. The two policy tests are in `crates/types/src/tests.rs`. Every other named test is in `crates/execution/src/navcoin_vault_safety_tests.rs`.

## 3. NAV floor, backing and capacity

### 3.1 NAV floor

Inputs: `A`, `S`, a floor factor `f` in basis points, and `U`.

- Refuse if `f > 10000` (`InvalidBps`), or if `S = 0` or `U = 0` (`DivisionByZero`).
- `nav_per_unit_usd_e8 = floor(A·U/S)`.
- `nav_floor_usd_e8 = floor(nav_per_unit_usd_e8·f/10000)`.

Both steps round down, so the floor never overstates what one unit is worth. That is R2.

### 3.2 Capacity

Inputs: `A`, `S`, `F`, `U`. Refuse if `F = 0` or `U = 0`.

- `backing_required_usd_e8 = ceil(S·F/U)` from the activation height; `floor(S·F/U)` before it.
- `verified_capacity_remaining_usd_e8 = A − backing_required_usd_e8`, or zero if that is negative.
- `verified_capacity_remaining_atoms = floor(remaining_usd·U/F)`.

The exact largest safe mint is `(A·U − S·F)/F`. The gated rule never reports more than that.

**Where the capacity is used.** It is one of the five limits on `mint_cap_atoms` (Section 3.4), which is written into the `market_ops_finalize` envelope as `max_mint_atoms`. Validators recompute the envelope and refuse one that differs, including one built with the wrong rounding for its height (`market_ops_envelope_mismatch`). The figure is published for operators and for consumers of the envelope outside PFTL execution. Section 3.3 says what it does not do.

**Why the legacy rule was wrong.** Rounding the requirement down can leave a full `usd_e8` unit of apparent headroom that is not there. With `A = $1.00`, `S = 10^18 − 1` atoms and `F = $1.00`, the legacy rule reports `10^10` atoms of capacity; the exact capacity is 1 atom. The overstatement is at most about `U/F` atoms, does not accumulate, and stays under one `usd_e8` unit of value.

### 3.3 What limits a mint

R1 is a property of the reserve packet and the supply. **No mint handler in PFTL execution evaluates R1, and none reads the capacity or `max_mint_atoms`.** Those figures are computed, checked for consistency in the `market_ops_finalize` envelope, and published. What stops an unbacked mint is different for each path that raises supply:

| Path that raises supply | What limits it |
| --- | --- |
| Primary subscribe v2, private primary issue | The subscriber pays `base_value`, rounded up, into the reserve (R4), at the NAV of the finalized packet the policy pins, and that packet must be fresh. The mint also consumes the policy's issue capacity and must fit the route supply cap (R9). |
| Legacy primary subscribe (v1 operation) | The subscriber pays `minted · price` into the reserve at the pinned NAV. It uses no reservation and no policy multiplier. |
| B23 facility credit | It records an issuer-signed `nav_mint_at_nav` on a facility route and follows R12. The issuer mint is refused with `nav_supply_cap_exceeded` when supply would pass the circulating supply of the finalized reserve packet. That is a supply cap, not R1. Its other checks are outside this spec. |

A subscription adds at least the NAV value of the minted atoms to the reserve, so it does not lower net assets per unit, provided the reserve packet counts the route's reserve in verified net assets. That accounting is in `crates/nav_reserve_protocol` and is outside this spec. The nearest on-chain check to R1 runs when a reserve packet is submitted (`validate_nav_reserve_collateralization_with_unit_scale`), not when supply is minted. Open item G6 records that R1 is not checked on chain at mint time.

### 3.4 Caps and boundaries

- `discount_boundary = floor(F·(10000 − trigger)/10000)`. It is never above `F`.
- `premium_boundary = floor(F·(10000 + trigger)/10000)`. It is never below `F`.
- `mint_cap_atoms` is the minimum of five limits: policy maximum, remaining capacity, `floor(S·premium_response/10000)`, venue bid depth, cooldown.
- `reserve_deploy_cap_usd_e8` is the minimum of five limits: available alignment reserve, venue policy cap, `floor(funded_reserve·discount_response/10000)`, depth limit, cooldown limit. The response cap is never above the funded reserve.

## 4. Primary market arithmetic

`precision` is the decimal precision of the NAVCoin. `nav_per_unit` is the NAV of the finalized reserve packet that the policy pins, expressed in the NAVCoin's valuation unit.

Every conversion from a NAVCoin amount to settlement atoms is one division, `numerator / denominator`, rounded up or down:

| Case | `numerator` | `denominator` |
| --- | --- | --- |
| Both assets use the same valuation scale | `amount · nav_per_unit` | `10^precision` |
| The scales differ | `amount · nav_per_unit · settlement_scale` | `nav_scale · 10^precision` |

A valuation unit `usd_1eN` has scale `10^N`. The units `usdc` and `micro_usd` have scale `10^(settlement precision)`. All products are computed in `u128` with checked multiplication; a result above `u64` is refused with `nav_settlement_overflow`. The formulas below write the first case; the second differs only in the two operands.

### 4.1 Subscribe (inflow)

```text
base_value     = ceil(mint_amount · nav_per_unit / 10^precision)
settlement_due = ceil(base_value · issue_multiplier_bps / 10000)
spread         = settlement_due − base_value
```

The subscriber pays `settlement_due` in net: order reserve escrows the reservation's maximum, and subscribe refunds the difference. The route's `settlement_reserve_atoms` rises by `base_value`. The spread is added to `non_nav_spread_atoms`, a counter of settlement atoms held by the route outside the reserve. The operation must name exactly `settlement_due` and it must not exceed the reservation's maximum, or it is refused with `pftl_uniswap_subscription_slippage`.

### 4.2 Redeem (outflow)

```text
base_value        = floor(nav_amount · nav_per_unit / 10^precision)   # ceil before the activation height
settlement_output = floor(base_value · redeem_multiplier_bps / 10000)
spread            = base_value − settlement_output
```

The redeemer is paid `settlement_output`. The reserve falls by `base_value`. Where the spread goes depends on the route's policy:

- No `spread_recipient` in the policy: the spread is added to `non_nav_spread_atoms`.
- A `spread_recipient` is set (a facility route): the spread is credited to that account in the same transaction, and the receipt records both payments.

The redemption is refused with `pftl_uniswap_redemption_unavailable` when `settlement_output` is below the signed minimum or the reserve is below `base_value`. A redemption that names no source asset can draw only on the pooled part of the reserve: the reserve minus the principal held for named source assets. If that part is below `base_value`, it is refused with `pftl_legacy_reserve_unavailable`. A redemption that names a source asset is refused with `pftl_source_reserve_unavailable` when that source's principal is below `base_value`, and with `pftl_source_reserve_missing` when the route holds no reserve for it.

A redemption is also refused, paused or not, when the NAV asset is halted (`pftl_uniswap_nav_asset_halted`), when pricing is stale (`stale_pftl_uniswap_pricing`, `stale_pftl_uniswap_policy_pricing`), when the policy has expired or the nonce or order size does not match (`pftl_uniswap_redemption_policy_mismatch`), or when the policy's redeem capacity is used up (`pftl_uniswap_redeem_capacity_exceeded`).

The private redemption has its own codes: `pftl_uniswap_private_redemption_unavailable` for an output mismatch or a pooled reserve below `base_value`, and `pftl_uniswap_private_redemption_disabled` on a facility route.

### 4.3 Worked example: why redemption must round down

NAV `1.000001`, precision 6, both multipliers at 10000, minimum order 1 atom.

| Step | Legacy (ceil on redeem) | Gated (floor on redeem) |
| --- | --- | --- |
| Subscribe 100 atoms | pays `ceil(100.0001) = 101` | pays 101 |
| Redeem 1 atom, 100 times | each pays `ceil(1.000001) = 2`, total 200 | each pays `floor(1.000001) = 1`, total 100 |
| Net to the redeemer | **+99 atoms taken from the reserve** | −1 atom |

The legacy rule is the one in force on `postfiat-wan-devnet-2` today (see Live status). Under it each redemption can take at most one extra settlement atom (0.000001 USDC) from the reserve, and the total grows with the number of redemptions. The gated rule ends it. A second fixed point is checked in Rust: 1,000,000 atoms at NAV 0.90103113 give 901,032 with ceil and 901,031 with floor.

### 4.4 What changes for a client at the activation height

- A public redemption signed with a minimum computed by floor is accepted on both sides of the height. A minimum computed by ceil is refused after it with `pftl_uniswap_redemption_unavailable` whenever ceil and floor differ.
- A private redemption carries its exact output and must be built for the side of the height it executes on.
- Clients read the height from `navcoin_bridge_supply_status`, field `navcoin_vault_safety_v1_activation_height`.

## 5. Route state

One route tracks where every atom of one NAVCoin sits.

| Field | Meaning |
| --- | --- |
| `authorized_valid_supply_atoms` | total supply the route recognises |
| `pftl_spendable_supply_atoms` | atoms held in PFTL wallets; equals the sum of `native_spendable_balances_atoms` |
| `outstanding_bridge_claims_atoms` | debited on PFTL, not yet consumed on Ethereum |
| `pending_return_import_claims_atoms` | reserved for a two-step return. Set to zero at route creation; no handler in `crates/execution` changes it. A return import credits PFTL in one step. (`crates/bridge` has a separate ledger model with a field of the same name; it is not this state.) |
| `other_registered_venue_supply_atoms` | reserved for venues other than Ethereum. Set to zero at route creation; no transition in this version changes it |
| `ethereum_spendable_supply_atoms` | atoms live on Ethereum |
| `settlement_reserve_atoms` | settlement asset taken in at base value by subscriptions, plus reserve funding on a facility route |
| v2: `non_nav_spread_atoms` | spread collected and held by the route; not part of the reserve |
| `route_supply_cap_atoms`, `packet_notional_cap_atoms` | caps; both must be positive |
| `paused`, `live_value_enabled` | the route is live only when `paused` is false and `live_value_enabled` is true |
| v2: `active_reservations`, `export_entitlements` | pending subscriptions and the export rights they turn into |
| v2: `issue_capacity_used_atoms`, `redeem_capacity_used_atoms` | consumption of the policy's capacity |

### 5.1 Transitions

The Lean route model has 17 transitions, shown in 14 rows because three pairs share a row: the two releases, the two export debits, and the legacy and gated forms of the B23 facility credit. One more row, reserve funding, is not a transition of the route model.

| Transition | Needs a live route | Effect on supply | Effect on reserve |
| --- | --- | --- | --- |
| Order reserve | yes | none; adds a reservation | none |
| Release reservation / entitlement | no | none | none |
| Legacy primary subscribe (v1 operation) | yes; accepts live value disabled under the replay flag | `authorized` and `pftl_spendable` rise by the minted amount | rises by `minted · price` |
| Primary subscribe v2 | yes | `authorized` and `pftl_spendable` rise by the mint amount | rises by `base_value` |
| Primary redeem | **no** | `authorized` and `pftl_spendable` fall by the amount | falls by `base_value` |
| Export debit (entitled or opening) | yes | `pftl_spendable` → `outstanding_bridge_claims` | none |
| Source refund | no | `outstanding_bridge_claims` → `pftl_spendable` | none |
| Destination consume | yes | `outstanding_bridge_claims` → `ethereum_spendable` | none |
| Return import | no | `ethereum_spendable` → `pftl_spendable` | none |
| Private primary issue | yes | as subscribe | rises by `base_value` |
| Private primary redeem | no | as redeem. Refused on a facility route. Checks the pooled part of the reserve against `base_value` | falls by `base_value` |
| Reserve funding (facility route) | yes | none | rises by the funded amount |
| Pause toggle | n/a | none; resume refused while live value is disabled | none |
| B23 facility credit | yes (gated) | `authorized` and `pftl_spendable` rise by the amount | none |
| B23 facility transfer | no | none; moves a wallet balance | none |

Every handler ends by calling `validate()` on the new route state. A transition that would break R8 or R9 is refused with `bad_pftl_uniswap_route` and nothing changes. There is a second check behind it: after the handler returns, the entry point validates the whole ledger (`validate_asset_state`, which validates every route) and refuses with `invalid_asset_state`.

### 5.2 An export packet is spent once

A packet is created `source_debited`. It moves to `source_refunded` or to `destination_consumed`, never both and never twice: both handlers require `source_debited`. A second packet with the same hash is refused with `duplicate_pftl_uniswap_export_packet`.

## 6. Activation

`navcoin_vault_safety_v1` switches on R3, R5, R6 and R12 together at one height. The same height switches two rules that this spec does not number: the NAV redeem settlement of the vault bridge rounds down (`apply_nav_redeem_vault_bridge_settlement`), and the alignment reserve requirement rounds up (`compute_alignment_reserve_requirement_with_rounding`).

- The height is set by a governance amendment. An amendment whose height is zero, or at or before the amendment's own block, is refused with `invalid_navcoin_vault_safety_v1_activation_height`. So the height is always in the future when it is set, and the gated rules never apply to a block that already exists.
- It is one-way. The effective height is the lowest committed value. A later amendment can bring it forward, subject to the same bound, and can never move it later or cancel it.
- The rule is active at block `h` when a height `a > 0` is set and `h ≥ a`.
- Before the height every rule gives its legacy result, so archived blocks replay to the same state roots.
- Every validator, wallet, quote service and operator script must run a release that knows the rule before the amendment is submitted. An old node forks at the first affected operation after the height: a redemption whose value is not a whole number of settlement atoms, a NAV redeem settlement with the same property, a `market_ops_finalize` envelope whose backing or alignment requirement does not divide evenly, or a facility mint into a route that is not live.
- If a second amendment brings the height forward, a private redemption already built for the legacy side of the old height is refused once the new height passes. Nothing moves; the client rebuilds it.

## 7. What the Lean package establishes

The package proves R2, R3, R6, R8, R9, R10, R11, R12 and R13 about a model written by hand from the Rust, and the arithmetic facts behind R4 and R5. R11 is proved for every transition of the route model that needs a live route, including the replay exception; reserve funding is not one of them (L8). It does not prove R7, which is a policy bound it assumes. R1 is a definition.

The package has no `sorry`, no `admit`, no `native_decide` and no added axiom. `NavcoinVault/Verify.lean` lists 53 headline theorems and prints the axioms of each: none uses anything beyond `propext`, `Classical.choice` and `Quot.sound`. The other 50 are supporting lemmas: one `preserves_valid` result per transition, arithmetic monotonicity, and facts about maps and sums. The repository checker pins a SHA-256 fingerprint of all 103 theorem statements and 178 definitions, so a statement cannot be weakened without the check failing.

Five results are worth reading in full:

- **`computeBackingCapacityCeil_preserves_invariant`** (R3). For all `A S F U`, if the capacity computation succeeds and the state is backed, every mint up to the reported capacity leaves it backed.
- **`primary_split_redemption_fixed_with_floor_base_value`** (R6). For every list of parts, with a positive denominator and multipliers on the right sides of 10000, the total reserve debited is at most the reserve credited by one subscription of the sum, and the total paid out is at most the subscription cost.
- **`steps_preserves_valid`** (R8, R9). From any valid route state, any finite sequence of the 17 modelled transitions that succeeds ends in a valid state.
- **`paused_route_refuses_live_transitions`** and **`value_disabled_route_refuses_live_transitions`** (R11). On a paused route, each of the eight transitions that need a live route returns `pftl_uniswap_route_paused`, whatever its replay flag. On a route with live value disabled the same holds for every such transition that does not carry the replay flag. The eight are order reserve, subscribe v2, private issue, the two export debits, destination consume, the gated B23 credit and the legacy primary subscribe.
- **`exit_step_independent_of_liveness`** (R13). For public and private route redemption, source refund and return import, and for any values of `paused` and `liveValueEnabled`, the step on the route with those flags gives the same error, or the same next state with those flags, as the step on the original route.

The package also keeps three counterexamples as theorems, so the reason for each gated rule stays machine-checked: `computeBackingCapacity_floor_violates_invariant_default_scale`, `primary_split_redemption_par_extracts_profit` and `paused_b23_credit_mints_supply_counterexample`. A fourth concrete example, `replay_legacy_subscribe_mints_on_value_disabled_route`, records the replay exception of R11: on an unpaused route with live value disabled, the legacy subscribe is refused without the flag and mints 1,000,000 atoms with it.

**Per-source reserve.** `NavcoinVault/SourceReserve.lean` is a second, separate model: one aggregate reserve figure and one principal row per named source asset. `reserveStep_preserves_valid` shows that source principal never exceeds the aggregate reserve. `pooled_redeem_draws_only_on_pooled_remainder` shows that a redemption naming no source takes its base value out of the pooled remainder and changes no source row; `pooled_redeem_refused_beyond_pooled_remainder` shows it is refused with `pftl_legacy_reserve_unavailable` when the pooled remainder is too small, even if the aggregate reserve would cover it. `source_redeem_draws_only_on_named_source` shows that a redemption naming a source is bounded by that source's principal and changes neither the pooled remainder nor any other source.

### 7.1 Limits of the model

These are the known differences between the model and the Rust. The list is as complete as a manual read of both allows; L1 is the reason it cannot be guaranteed complete.

| # | Difference | Consequence |
| --- | --- | --- |
| L1 | Nothing derives the model from the Rust: no extraction. One differential test compares the arithmetic of both (Section 7.2). It does not compare route transitions, it is not run in CI, and it runs only where the Lean toolchain is installed. | A Rust change does not change the model. A change to the NAV floor, capacity or settlement arithmetic is caught when the differential test is run. Re-read the model when any of the five source files changes. |
| L2 | The model uses unbounded naturals. Rust uses `u64` and `u128` with checked arithmetic. | No theorem covers overflow. In Rust an overflow is an error and nothing moves. The differential test checks intermediate arithmetic overflow separately from a final value above the Rust range. |
| L3 | In the route model the primary transitions take `base_value` as a free input, and the legacy primary subscribe takes its price as a free input. | The transition theorems say nothing about rounding. Rounding is covered by the arithmetic theorems only. |
| L4 | The route model has one reserve figure. Per-source principal and the pooled remainder (Section 4.2) are modelled in a separate reserve model, `SourceReserve.lean`. The two models are not composed, and the reserve model leaves out the per-source spread counter, reservation escrows and the source asset checks, including governance changes to `enabled_for_issue`. | R8 and R9 are unaffected. The per-source limits are proved for the reserve model alone: no theorem covers a full route transition together with its source accounting. |
| L5 | The model's B23 credit and B23 transfer error when no facility route exists; the Rust does nothing. | No effect on a route that exists. |
| L6 | Nonce, expiry, policy-binding, pricing-epoch and NAV-freshness checks are left out. | Replay and staleness protection rest on the Rust tests alone. |
| L7 | The second row of the conversion table in Section 4 (different valuation scales) is not modelled separately. | R4 to R6 are proved for any numerator factor and any positive denominator, which covers both rows, but the model does not derive the operands from asset definitions. |
| L8 | Reserve funding is not a transition of the route model, and the per-route `non_nav_spread_atoms` counter is not modelled. The reserve model has funding only as a credit to the pooled remainder or to a source. | No theorem covers where the spread is held, or the liveness check of reserve funding. The Rust test `paused_or_value_disabled_route_refuses_reserve_funding` covers that check. |
| L9 | Closed. The legacy primary subscribe is a transition of the route model, and the replay flag is an argument of the three transitions that take it in the Rust. | `step_preserves_valid` covers the legacy mint path. L3 and L6 apply to it: its price is a free input, and its nonce, epoch and price checks are left out. |

### 7.2 Differential test

`rust_and_lean_agree_on_floor_capacity_and_settlement` builds arithmetic input lines from fixed cases and a fixed-seed sweep. It runs the Rust functions and the Lean executable (`lake exe navcoin_vault_check --differential`, which calls the model's own functions) on the same lines and compares every result:

| Quantity | Rust function | Lean function |
| --- | --- | --- |
| NAV floor | `compute_nav_floor_with_unit_scale` | `computeNavFloorWithUnitScale` |
| Capacity, legacy rounding | `compute_backing_capacity_with_rounding` with `Legacy` | `computeBackingCapacityWithUnitScale` |
| Capacity, gated rounding | the same with `VaultSafeV1` | `computeBackingCapacityCeilWithUnitScale` |
| Base value, ceil and floor | `vault_bridge_settlement_atoms` | `baseValueCeil`, `baseValueFloor` |
| Subscribe multiplier step | `checked_mul_div_ceil` | `subscribeSettlementDue` |
| Redeem multiplier step | `checked_mul_div_floor` | `redeemSettlementOutput` |

Each successful calculation must match exactly. A Rust intermediate overflow must have an independently checked overflowing operation. A result-width error requires a Lean result above `u64::MAX`. The base-value sweep covers settlement precisions 0, 6, 8 and 18 and the unit labels `usd_1e8`, `usd_1e18`, `usdc` and `micro_usd`. The test checks the fixed six-decimal NAV alias first and reports how many results match only the legacy settlement-dependent scale (G11). The Lean functions take the selected operands as input (L7).

The test is marked `#[ignore]` because it needs `lake`. It is not run in CI.

## 8. Open items

| # | Item | Severity |
| --- | --- | --- |
| G1 | Closed for the arithmetic by `rust_and_lean_agree_on_floor_capacity_and_settlement` (Section 7.2). What remains is G8. | closed |
| G2 | **Closed 2026-12-02.** The rules for `crates/nav_reserve_protocol` and `crates/pftl_uniswap_proofs` are specified in `docs/specs/navcoin-reserve-and-receipt-proofs-v1.md`. Their arithmetic (overlay sum, quorum count, witness bounds, spread guardrail) is modelled in `formal/lean/navcoin-reserve-proofs`. Hashes, signatures and the SP1 program are not modelled; that spec lists its own open items H1 to H7. | closed |
| G3 | Closed. R8: `route_state_that_breaks_supply_conservation_is_refused`. R11: `paused_or_value_disabled_route_refuses_private_issue`, `paused_or_value_disabled_route_refuses_reserve_funding`. R13: `paused_or_value_disabled_route_still_refunds_source`, `paused_or_value_disabled_route_still_imports_return`. R4: `subscribe_multiplier_step_rounds_up`. What remains is G9. | closed |
| G5 | Closed by `exit_step_independent_of_liveness`, `exit_step_succeeds_on_paused_or_value_disabled_route` and `exit_step_keeps_liveness_flags`. | closed |
| G6 | R1 is not evaluated on any mint path in PFTL execution, and `max_mint_atoms` binds no mint there (Section 3.3). Whether a mint should be refused on chain when it would break R1 is a design decision that has not been made. | high |
| G7 | Vault-safe redemption rounding requires a compatible release and a governed activation height. Activation evidence for devnet-2 remains outstanding. | high |
| G4 | Closed as a separate model: `SourceReserve.lean` with `reserveStep_preserves_valid`, `pooled_redeem_draws_only_on_pooled_remainder` and `source_redeem_draws_only_on_named_source`. It is not composed with the route model (L4); that remainder is G10. | closed |
| G8 | The differential test is not run in CI and covers no route transition (L1). | low |
| G9 | R10 for export debit and destination consume, and R9, are tested only inside one large route test. | low |
| G10 | The route model and the reserve model are separate. No theorem covers a route transition together with its per-source accounting (L4), or the liveness check of reserve funding (L8). | low |
| G11 | Require an explicit scale for each valuation unit, reject unknown units, and bind the proof valuation scale to the registered asset. | high |
| G12 | Include base-asset settlement reservations in family supply throughout their custody lifecycle, counting each escrow once. | high |
| G13 | Reconcile packet observations with intervening supply changes and reserve outstanding redemption liabilities before granting new mint capacity. | high |
| G14 | Keep B23 route and holder inventory consistent with direct NAV redemption, burn and clawback. | high |
| G15 | Bind subscriptions on version-two routes to the version-two policy, including reservation, amount, expiry and pricing rules. | medium-high |
| G16 | A subscription overlay with no positive value needs a canonical absent representation so valid reserve updates remain available. | high |
| G17 | Define how holders recover named-source principal when a source loses par eligibility or becomes inactive. | medium |
| H1 | Anchor the initial receipt committee, commit to its successor and require an advancing checkpoint in both the producer and verifier. | critical |
| M1 / C4 | Require packet-declared circulating supply to reconcile with observed family supply for every reserve profile. | high |
| M2 | Define and enforce maximum packet age for assets without an effective profile freshness limit. | medium |

Task Node tasks that track these items: G7 `task_1011df094498ff19f2657b1e7ae61982`; G6 `task_0d5e7c86521e6cf5e8e0ce1263339bb6`; G2 `task_c33bf0252dc86b57b24223a6475773c9`. G1, G3, G4 and G5 were closed under `task_97070a795ee3c709da6aabce6dac32a2`. G8, G9 and G10 have no task.

## 9. How to check this spec

```bash
# Lean: build, list axioms, run the executable checks
cd formal/lean/navcoin-vault
lake build --wfail
lake env lean NavcoinVault/Verify.lean
lake exe navcoin_vault_check

# The repository gate (pinned statements, pinned kernel checker)
scripts/check-lean-formal-proofs

# Rust
cargo test -p postfiat-execution --lib navcoin_vault_safety      # R3 to R6, R8, R11, R12, R13: 13 tests
cargo test -p postfiat-execution --lib market_policy             # R1, R2, R3
cargo test -p postfiat-execution --lib market_ops_finalize       # R3 in the envelope
cargo test -p postfiat-execution --lib pftl_uniswap              # R9, R10, R11: route state tests

# Rust against Lean on the same inputs (Section 7.2); needs lake on PATH
cargo test -p postfiat-execution --lib rust_and_lean_agree -- --ignored --nocapture
```

`scripts/check-lean-formal-proofs` also needs a `lean4checker` v4.20.0 binary, on `PATH` or named by `LEAN4CHECKER`.

## 10. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-07-17 | The vault bridge profile spec is published. It covers the reserve bridge and does not state the vault arithmetic. | `docs/specs/vault-bridge-navcoin-profile.md` |
| 2026-11-30 | The Lean model finds three faults: capacity rounding (R3), redemption rounding (R5, R6) and the B23 mint on a paused route (R12). Rust fixes are merged behind `navcoin_vault_safety_v1`. | PR #368, `9119f856e` |
| 2026-12-01 | Theorem statements and definitions are pinned by fingerprint. | PR #426, `b1f5eb74d` |
| 2026-12-02 | A Rust test is added for R13: a paused route still redeems. | `paused_or_value_disabled_route_still_redeems` |
| 2026-12-02 | This spec is written. It replaces the vault bridge profile as the spec of the `navcoin` component. The bridge profile stays as a supporting document. | this document, v1 |
| 2026-12-02 | Open item G2 is closed: a companion spec and a Lean package cover the reserve overlay and the receipt and checkpoint proof statements. | `docs/specs/navcoin-reserve-and-receipt-proofs-v1.md`, `formal/lean/navcoin-reserve-proofs` |
| 2026-12-02 | Open items G1, G3, G4 and G5 and limit L9 are closed: six Rust tests for R4, R8, R11 and R13; a Rust-against-Lean differential test; Lean theorems for R11 and R13; the legacy primary subscribe and the replay flag in the route model; a reserve model for per-source principal. The Lean package goes from 87 to 103 theorems. No rule changes. | `task_97070a795ee3c709da6aabce6dac32a2` |
