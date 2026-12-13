# Shielded perpetual-venue funding — ETH-first design

**SPEC ONLY / NOT YET LIVE** at `db159c4e1`. The ledger has a private egress
primitive. A complete self-custody route to Hyperliquid or Lighter would also
need a planner, settlement adapter, venue credit reconciliation and a return
path. The proposal below gives no assurance that either venue accepts a
particular asset, network, margin mode or withdrawal today.

## What the ledger proves

`crates/privacy_orchard/src/asset_orchard_action_builders.rs:1263-1313`,
`build_asset_orchard_private_egress_action_with_cutover`, checks a wallet
note against its pool domain, asset and tag. The requested amount must equal
the entire input note. The action fee must be zero. For a 100-atom note a
request for 70 atoms with 30 in change is invalid. Paying another network's
fees still requires a separate budget.

`crates/privacy_orchard/src/asset_orchard.rs` defines
`AssetOrchardPrivateEgressAction` and
`AssetOrchardPrivateEgressExitBindingPreimage`. The public action contains an
anchor, nullifier, randomized verification key, asset tag, amount, fee, exit
binding, proof and spend authorization. The binding covers the chain, genesis,
protocol, pool, circuit, destination, asset, amount, fee, policy and disclosure
hash. `crates/privacy_orchard/src/verify.rs` checks it through
`verify_serialized_asset_orchard_private_egress_action_for_execution` and the
shared policy verifier. The disclosure hash cannot establish that a regulator
approved the deposit or that the venue credited its customer.

Two tests separate the claims. In `asset_orchard.rs`,
`private_egress_action_serialization_does_not_disclose_note_opening` checks
serialization. In `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs`,
`private_egress_mock_prover_binds_note_to_public_exit_instance` checks circuit
binding. Neither measures a user's anonymity in observed traffic.

## Proposed route and stop decisions

| Stage | Evidence needed to advance | If missing |
| --- | --- | --- |
| Quote | Bind source asset and decimals, chain, vault, destination, venue account, margin asset, minimum credit, limits, fees, quote expiry and an independently controlled refund address. | Decline before locking. A ticker is insufficient to identify collateral. |
| Enter | Use one common denomination per launch pool. The [privacy hardening design](shielded-perp-venue-funding-privacy-hardening-20260905.md) proposes 1 ETH. Convert exactly to route atoms. Leave remainder in self-custody. | Wait when demand or independent sources are insufficient. Never round up or silently change pools. |
| Plan | Construct locally. Keep the mapping encrypted on the user's device. Recheck the current anchor, nullifier, policy, recipient and privacy calculation immediately before signing. | Invalidate on a changed quote, sponsor, route or timing window. |
| Exit | Verify the exact whole-note action and wait for destination finality. Track the original nullifier, release ID and external receipt across restarts. | Reconcile ambiguous status before retry. A timeout cannot authorize a second spend. |
| Convert and credit | Use an approved settlement asset directly where supported. Otherwise require a bounded swap, expiry, minimum output and a recoverable failed conversion. Match the venue ledger credit to the intended account. | Record funds in transit separately from margin. Stop on a partial fill, unexpected collateral or mismatched credit. |
| Return | Reconcile realized P&L, fees, withdrawals, dust and pending transfers by asset. Only re-enter with valid whole notes. | Keep residual amounts in user custody. A forced settlement cannot be assumed to produce another standard band. |

ETH exposure persists until conversion. A wrapped representation adds its
contract and redemption assumptions. Bridging, wrapping, conversion and
venue credit are distinct events. For each asset reconcile opening balance
plus confirmed inflows minus confirmed outflows and fees against closing
balance and explicitly identified amounts in transit. Record both legs of
any conversion. Do not add ETH and stablecoin atoms.

## Privacy and execution limits

A public observer can correlate amount, time, sponsor funding, gas, destination,
swap and return flow. A relay may also see submission metadata. A venue knows
the credited account. Treat a planner with the full mapping as able to link
both ends. An individual public swap leaks order size and can incur adverse
execution even when the input note opening stays hidden.

The proposed scheduler groups independent sources into common windows. Evaluate
the strongest plausible source-to-exit assignment after excluding known cover,
linked accounts and deterministic fee edges. For each target, measure the largest
conditional probability of any exit under both public and operator observations.
Report sample size, observation window, model and uncertainty. Suppress a
privacy claim on missing data, a unique feasible match or a breached policy
bound. A count of eight historical exits could still leave one feasible match.
Hold or cancel before signing when the chosen policy fails. A transparent
fallback requires separate consent.

A future private batch would need commitments before ordering, bounded inclusion,
a common clearing rule, proof of conservation per asset and a refund rule for
unfilled orders. A future partial exit needs a fresh shielded change commitment,
range checks and a proof that input equals exit plus change and any authorized
fee, with the input nullified once. Neither property follows from scheduling
multiple whole notes.

## Eligibility and margin are separate

A proposed approved-set mode would bind the same private deposit witness to
both pool membership and an accepted association root. Verify the issuer,
policy epoch, root freshness, revocation, asset, destination binding and
nullifier together. Prevent proof substitution between deposits and replay
across venues. Missing or revoked roots block that mode. Provide a separate
review and recovery path for excluded deposits. A policy string or disclosure
receipt is insufficient evidence of membership.

For a builder-deployed market, independently check the deployer, oracle,
collateral, leverage, isolation and the venue's halt, delisting, liquidation
and auto-deleveraging rules. Refuse a cross-margin configuration when the quote
assumes isolation. Deployer penalties do not guarantee customer compensation.
A Lighter adapter needs its own asset and withdrawal checks. Simulate a halted
market, wrong margin asset, lost sponsor, depleted batch, stale association
root and a failed return before enabling either adapter.

## Appendix: Academic Literature & Standards

1. [Penumbra Protocol Specification: Shielded Pool & Batch Swaps](https://protocol.penumbra.zone/) — Penumbra Labs (2024).
2. [Hyperliquid HIP-3: Builder-Deployed Perpetuals](https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals) — Hyperliquid Labs (2025).
3. [Privacy Pools Core Protocol (Association-Set ZK Compliance)](https://github.com/0xbow-io/privacy-pools-core) — Vitalik Buterin, Jacob Illum, Matthias Nadler, Fabian Schar, Ameen Soleimani / 0xbow (2024).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] A shielded pool and batch swap protect different information | Bind a note to a specific exit and evaluate timing separately | `AssetOrchardPrivateEgressAction` and `private_egress_mock_prover_binds_note_to_public_exit_instance` | No venue batch clearing or private change output here |
| [2] A builder-deployed market has market-specific controls and collateral risks | Require separate admission and margin checks per venue | `AssetOrchardPrivateEgressExitBindingPreimage` commits to exit fields | No venue margin, liquidation or credit verifier |
| [3] Prove membership in an accepted association set without revealing a deposit | Require a joint witness and fresh approved root for a future mode | `asset_orchard_private_egress_exit_binding_hash` binds policy and disclosure | Pool membership alone provides no approved-set proof |
