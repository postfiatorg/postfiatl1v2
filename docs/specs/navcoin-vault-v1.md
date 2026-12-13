# NAVCoin vault accounting

At `db159c4e1`, three questions determine whether a quoted NAV can support a
transaction. Which rules apply at this height? Which assets and liabilities
belong to the price snapshot? Does the proposed write preserve coverage after
other writes since the snapshot? A proof of one observation cannot answer all
three. The following concerns code paths, independent of network activation.

## Select the rule before quoting

`crates/execution/src/nft_escrow_asset_execution.rs` (lines 1878–1900 and
4927) selects the genesis overlay height ahead of the compatibility fallback.
A nonzero gate applies from that height. In `crates/execution/src/nav_overlay.rs`,
`governed` selects the SP1 NAV reserve profile and `requires_overlay` classifies
operations. Where the overlay is required, missing bridge quorum v2,
cancellation v2, valuation-scale v1 or vault-safety v1 returns
`BRIDGE_GUARDRAIL_PREREQUISITE_MISSING`. The pre-gate path does not acquire
the checks below by virtue of a stored price.

| Conversion | Implemented rule | Regression |
| --- | --- | --- |
| Unit label | `valuation_unit_scale_strict` in `crates/execution/src/nav_vault_asset_execution.rs` trims and folds ASCII case. `usdc` and `micro_usd` mean one million. `usd_1e` needs a nonempty decimal exponent with checked power. `nav_overlay::scale` also requires a `u64` result. | `crates/execution/src/nav_overlay_tests.rs` · `n07_strict_conversion` |
| Settlement | `SettlementRounding::vault_outflow` switches from ceil to floor at vault-safety activation. `required_vault_bridge_settlement_atoms_with_mode` distinguishes rounding directions. Inflows round up. | `crates/execution/src/navcoin_vault_safety_tests.rs` · `public_redeem_rounding_follows_activation_height`, `split_redemption_cannot_extract_rounding_atoms_after_activation` |
| Cross-asset value | `nav_overlay::convert` computes the floor and ceiling of settlement atoms times NAV scale divided by settlement scale, using a `u128` product. | `crates/execution/src/nav_overlay_tests.rs` · `n10_shared_bucket_order_and_orchard_capacity` exercises the surrounding backing checks. |

## From reserve evidence to a spendable price

1. **Capture the parent.** `project_nav_parent` and `checkpoint_nav_cutoff`
   retain the parent projection. `lag` requires submission at least one block
   after cutoff and within `MAX_SUBMISSION_LAG_BLOCKS`. Missing history cannot
   be replaced by the current tip. See `n17_lag_eviction_restore_corruption`
   and `n17_builder_projects_finalized_parent_before_speculative_changes`.
2. **Bind the packet.** `submit` checks public-value length, verifies the
   bounded SP1 Groth16 proof and decodes the values. `bind_submission` builds
   the context from genesis, asset, profile, valuation policy, source manifest,
   unit, epoch, height and source root. `derive_overlay` accounts for eligible
   allocations and principal. `predecessor` checks continuity. See
   `n11_predecessor_and_continuing_expiry`.
3. **Finalize and use.** `finalize` checks the frozen projection and backing.
   `prepare` evaluates the old price before the write. `active` checks the
   pin, validity window and continuing backing. `account` works from the prior
   and trial ledgers. Evidence expiry and impairment are distinct from an
   already recorded claim. See `n22_claim_survives_refresh_settles_once` and
   `impaired_bucket_accepts_claim_and_resumes_same_series_after_reproof`.

The functions in this sequence are in `crates/execution/src/nav_overlay.rs`.
All named cases in the sequence are in `crates/execution/src/nav_overlay_tests.rs`.

## Check exposure after each write

`projected` (lines 1130–1178) subtracts the frozen counter origins. For those
deltas, the checks are

```text
gross     = flow_in + flow_out
supply    = circulating_supply + shares_added − shares_redeemed − shares_burned_direct
available = total_assets + credit − debit
gross ≤ max_overlay_epoch_delta_units
overlay_value + credit ≤ exposure_limit(verified_net_assets)
inventory ≤ supply ≤ max_supply                  (upper bound when present)
ceil(supply × nav_per_unit / 10^precision) ≤ available
```

The last line uses `nav_amount_claim_ceil`. For example, 60 units in and 60
out consume 120 units of gross allowance even though the net is zero. A
100-unit limit rejects that history. `n15_gross_equality_recovery_and_no_route_reset`
and `n21_same_block_gross_and_exposure` test the boundary. `issued` includes
AssetOrchard live totals for the asset family. `capacity` checks shared bucket
inventory. The snapshot and flow counters use different units, so comparing a
raw share count directly with reserve value would be meaningless.

See [bridge evidence](bridge-core-v1.md#what-a-return-certificate-establishes) for the separate return path.

## Redemption and trust

`apply_nav_mint_vault_bridge_settlement` and
`apply_nav_redeem_vault_bridge_settlement` in
`crates/execution/src/nav_vault_asset_execution.rs` check allocation identity,
bucket, amount and retirement state. A mint consumes an eligible subscription.
Redemption checks the retired subscription, prior releases and available
receipt capacity. `nav_overlay::private_guard` and `private_redeem` add
private-path checks. A holder's balance alone is insufficient evidence of
an executable exit.

`impair` can halt an affected asset when backing is invalidated. This local
response cannot authenticate a bank statement, detect double pledges across
unrelated issuers or force an operator to honor a claim. A globally complete
private liabilities proof, independent source corroboration and a universal
packet revocation or self-service exit mechanism are **SPEC ONLY / NOT YET IMPLEMENTED**.
No network status, legal authorization or facility-specific redemption promise
can be inferred from the arithmetic.

## Appendix: Academic Literature & Standards

1. [Provisions: Privacy-Preserving Proofs of Solvency for Bitcoin Exchanges](https://eprint.iacr.org/2015/1008) — Gaby G. Dagher, Benedikt Bunz, Joseph Bonneau, Jeremy Clark, Dan Boneh (2015).
2. [DECO: Liberating Web Data Using Decentralized Oracles for TLS](https://arxiv.org/pdf/1909.00938) — Fan Zhang, Deepak Maram, Harjasleen Malvai, Steven Goldfeder, Ari Juels (2020).
3. [Regulation (EU) 2022/858 — Pilot Regime for Market Infrastructures Based on DLT](https://eur-lex.europa.eu/legal-content/EN/TXT/PDF/?uri=CELEX:32022R0858) — European Parliament and Council (2022).
4. [The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response](https://academic.oup.com/qje/article/130/4/1547/2337651) — Eric Budish, Peter Cramton, John Shim (2015).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Solvency compares assets with complete liabilities while preserving customer privacy. | The overlay bounds the rounded claim on projected supply and includes shielded inventory. | `crates/execution/src/nav_overlay.rs` · `issued`, `projected`, `capacity` | No holder-verifiable inclusion in a global liability set or cross-issuer proof of exclusive ownership. |
| 2. An oracle must bind a disclosed value to an authenticated source and its context. | The packet binds source and policy commitments, units and epoch. | `crates/execution/src/nav_overlay.rs` · `submit`, `bind_submission` | The verifier depends on the admitted source manifest. A TLS provenance proof and independent corroboration are absent. |
| 3. DLT market infrastructure involves operator responsibilities and admission conditions. | Eligibility and settlement checks constrain local vault operations. | `crates/execution/src/nav_vault_asset_execution.rs` · `apply_nav_redeem_vault_bridge_settlement` | These checks establish no regulatory status, permission or legal finality. |
| 4. Periodic uniform-price clearing reduces the advantage of continuous time priority. | The vault uses an epoch price and accumulates gross flows per write. | `crates/execution/src/nav_overlay.rs` · `finalize`, `account`, `projected` | An epoch observation is no batch auction. Transaction order can still determine who receives remaining capacity. |
