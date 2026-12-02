# DEX Order Book: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of
transparent DEX limit-order integer price ordering, partial/full fill limit
price checks, and maker locked-fund conservation from
`docs/specs/xrpl-dex-v1-design.md`, `crates/execution/src/fees_offer_planning.rs`,
`crates/execution/src/issued_asset_ledger_helpers.rs`, and
`crates/types/src/market_nav_asset_types.rs`.

Run it with Lean 4.20.0:

```bash
cd formal/lean/dex-orderbook
lake build --wfail
lake exe dex_orderbook_check
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
python3 scripts/check-lean-formal-proofs
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement and
every transitively referenced package-local definition for
`scripts/check-lean-formal-proofs`. Zero `sorry`, zero `admit`, zero
`native_decide`, zero custom axioms.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
`docs/specs/xrpl-dex-v1-design.md`, `crates/execution/src/fees_offer_planning.rs`,
`crates/execution/src/issued_asset_ledger_helpers.rs`, and
`crates/types/src/market_nav_asset_types.rs` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Rust source: no
code extraction, no generated code, and no differential test.

**What this model omits / simplifies:**

- `fillOffer` checks the maker's limit-price inequality
  (`takerSends * origTakerGets ≥ makerSends * origTakerPays`) and closes the
  offer (zeroing both `getsRemaining` and `paysRemaining`) whenever either side
  reaches zero, rather than implementing the exact GCD-reduced proportional fill
  sizing (`integer_offer_fill_amounts` / `gcd_u64` in
  `crates/execution/src/fees_offer_planning.rs`).
- Multi-offer book traversal, FIFO tie-breaking (`created_height`, `offer_id`),
  `MAX_DEX_CROSSES_PER_TRANSACTION`, `OFFER_STATE_EXPANSION_FEE`,
  `OFFER_OBJECT_RESERVE`, and `OFFER_MATCH_CROSS_FEE`.
- Trustline limits, authorization/freeze checks, `offer_unfunded` auto-pruning,
  expiration heights, and widened `u128` overflow bounds.

## Main proved theorems

### `DexOrderbook/OrderBook.lean`
- `priceLe_refl` and `priceLe_trans`: cross-multiplied integer price ordering
  over remaining amounts (`paysRemaining * o2.getsRemaining ≤ o2.paysRemaining * o1.getsRemaining`,
  matching `compare_offer_price_for_taker`) is reflexive and transitive across
  all offers with positive `getsRemaining` without floating-point arithmetic.
- `createOffer_wf_and_conserves_funds`: offer creation produces a well-formed
  open offer and conserves `spendable + locked`.
- `fillOffer_preserves_wf_and_price`: every accepted fill preserves
  `Offer.WellFormed` (including positive remaining amounts when `.openOffer`
  and zero remaining amounts when `.filled`), never overfills `origTakerGets`,
  enforces the maker's limit price (`takerSends * origTakerGets ≥ makerSends * origTakerPays`),
  and debits `locked` by `makerSends` (plus any unconsumed `getsRemaining`
  returned to `spendable` if `paysRemaining` hits zero first).
- `cancelOffer_conserves_funds_and_blocks_reuse`: canceling an open offer
  restores exact unconsumed funds to `spendable` and immediately rejects a
  subsequent fill or double-cancel on the post-state `o'`.
