# NAVCoin Vault Safety v1 Activation

This runbook switches on `navcoin_vault_safety_v1` on a running network. It is a
consensus change behind a governed activation height. Before the height, and
while no height is set, every rule below keeps its old result, so archived
blocks replay to the same state roots. Do not introduce it with an
uncoordinated rolling restart.

## What changes at the activation height `H`

From block `H` on:

1. **Redemption rounds toward the vault.** A primary redemption (public
   `pftl_uniswap_primary_redeem` and the private AssetOrchard redemption) and a
   NAV redeem settlement value the redeemed NAVCoin with the base value rounded
   down, not up. A holder gets at most one settlement atom less than before. A
   split redemption can no longer collect a rounded-up atom for each part.
2. **Market-ops figures round toward safety.** In a `market_ops_finalize`
   envelope, the backing requirement and the alignment reserve requirement
   round up. The reported mint capacity can no longer exceed what the backing
   invariant accepts. An envelope built with the old rounding is refused
   (`market_ops_envelope_mismatch`).
3. **B23 facility mints follow the route.** An issuer `nav_mint_at_nav` into
   an opted-in facility route is refused (`pftl_uniswap_route_paused`) while
   the route is paused or its live value is disabled, like every other route
   issue path. To mint into such a route, the issuer first enables live value
   and unpauses it.

Every inflow (subscribe, reserve, export, mint) still rounds up.

## Before the amendment

All of these must run the release that knows `navcoin_vault_safety_v1`:

- every validator node;
- the wallet (`wallet-web`) and any wallet proxy that serves it;
- the PFTL swap quote service (`pftl_swapd`) and the AssetOrchard local
  service that builds private redemptions;
- the operator scripts that build redemptions or market-ops bundles
  (`scripts/a666-build-transparent-redeem-op.py`,
  `scripts/a666-pfusdc-reserve-demo.py`, `ops/b24-replacement/`,
  `tools/b23-nav-canary/`);
- Task Node, if it builds redemptions (separate repository).

An old node computes the old rounding and forks at the first affected
redemption after `H`. An old wallet signs a minimum from the old rounding, and
the chain refuses it after `H` (`pftl_uniswap_redemption_unavailable`).

Then check the release against the archived chain:

```bash
scripts/release-replay-check CANDIDATE_BINARY --work-dir /tmp/replay-check
```

It must exit 0. The release must replay devnet-2 from height 1 unchanged.

## Set the height through governance

1. Pick `H` well after the block that will carry the amendment, so there is
   room to ship a fixing release if a check fails before `H`.
2. Ratify the amendment:

   ```bash
   postfiat-node ratify-navcoin-vault-safety-v1-activation-height \
     --validators CSV --height H --amendment-file amendment.json
   ```

   Treat `H` as the latest possible activation, not a fixed date. The notice
   operators can rely on starts when the first amendment commits: from then
   on a further amendment with a lower value could activate the rule from the
   block after its own. So every validator, wallet, quote service and script
   must already be on the new release before the first amendment is
   submitted, and a second amendment of this kind should only ever be
   proposed to bring a mistaken height forward on purpose.

3. Sign it with `governance-authorization-sign` on each validator, assemble it
   with `governance-amendment-assemble`, and submit it through the governance
   round. A height at or before the amendment's own block is refused with
   `invalid_navcoin_vault_safety_v1_activation_height`. A zero height is
   refused.

## Check it

- `postfiat-node verify-governance` passes on every validator, and the
  governance state lists the amendment with value `H`.
- `navcoin_bridge_supply_status` for each route reports
  `navcoin_vault_safety_v1_activation_height: H`. Clients read this field to
  pick the rounding.
- Before `H`, a public redemption quote in the wallet shows the old figure; its
  signed minimum already uses the new rounding, which the chain accepts on
  both sides of `H`. This holds for public redemptions only.
- A **private** redemption carries its exact output, and the chain requires
  that exact value. It must be built for the side of `H` it executes on. A
  mismatch is refused (`pftl_uniswap_private_redemption_unavailable`) and
  nothing moves; rebuild it and submit again. The swap quote service stops a
  ceil quote at `H - 1`. For `scripts/a666-mainnet-private-primary-redeem.sh`,
  compute `--settlement-output-atoms` with
  `scripts/navcoin-private-redeem-output`, which refuses a window that
  crosses `H`.
- After `H`, redeem an amount whose value is not a whole number of settlement
  atoms (for example 1,000,000 atoms at NAV 0.90103113). The route's
  `settlement_reserve_atoms` falls by the rounded-down value (901,031, not
  901,032).
- After `H`, `verify-blocks` passes on each validator.

## The way back

- **Before the amendment's block:** do not submit it, or ratify it with
  `--paused` or a `--veto-until-height`. A paused amendment is refused
  (`governance_amendment_paused`).
- **After the amendment's block:** the activation height is the lowest
  nonzero committed value. A later amendment can never move it later or cancel
  it. It can move it earlier: a second amendment with a lower value (still
  after its own block) wins. Stop before `H` only with a release.
- **At or after `H`:** there is no way back short of a release.
