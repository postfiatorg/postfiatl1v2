# DEX Order Book: Lean 4 Model and Proofs

This package is a hand-written Lean 4 (`v4.20.0`, no Mathlib) model of
transparent DEX integer price comparison reflexivity/transitivity,
remaining-ratio fill limit checks (including resting residual offers), offer
closing/cancellation zeroing, and a model-only maker locked-fund ledger, loosely
based on `docs/specs/xrpl-dex-v1-design.md`,
`crates/execution/src/fees_offer_planning.rs`,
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

The rules of the running code, and a table of which rule has a theorem here,
are in `docs/specs/dex-order-book-v1.md` (Sections 3 and 4).

**It is a model, not the code.** Every definition was written by hand from
`docs/specs/xrpl-dex-v1-design.md`, `crates/execution/src/fees_offer_planning.rs`,
`crates/execution/src/issued_asset_ledger_helpers.rs`, and
`crates/types/src/market_nav_asset_types.rs` (at `superstructure/manifests`
`bf29d01d7`). Nothing links the Lean model mechanically to the Rust source: no
code extraction, no generated code, and no differential test.

**Model-only constructs and omissions:**

- **`MakerFunds.locked` is a model-only ledger** (not a Rust struct), and
  returning unconsumed `remGets` to `spendable` when an offer closes on
  `remPays == 0` is model-only accounting (Rust zeroes both
  `taker_gets_amount_remaining` and `taker_pays_amount_remaining` at
  `crates/execution/src/fees_offer_planning.rs:1115-1121`).
- **`Offer.WellFormed` is loosely based on `Offer::validate`**
  (`crates/types/src/market_nav_asset_types.rs:2079-2127`): `getsFilled` is a
  model-only ghost field; `Offer.WellFormed` enforces
  `getsRemaining + getsFilled ≤ origTakerGets`,
  `paysRemaining ≤ origTakerPays`, nonzero remaining amounts when `.openOffer`,
  and zero remaining amounts when `.filled` or `.canceled`.
- **Price ordering:** `priceLe_refl` and `priceLe_trans` prove reflexivity and
  transitivity only (not totality, tie-breaking, or sorting of an order book).
- **Fill sizing:** `fillOffer` checks the remaining limit-price inequality
  (`takerSends * o.getsRemaining ≥ makerSends * o.paysRemaining`) rather than
  implementing exact GCD-reduced proportional fill sizing
  (`integer_offer_fill_amounts` / `gcd_u64` in `fees_offer_planning.rs:1210-1235`).
- **Unmodelled rules:** account-reserve checks (`OFFER_OBJECT_RESERVE`), the
  issuer-cannot-offer rule, multi-offer book traversal, FIFO tie-breaking
  (`created_height`, `offer_id`), `MAX_DEX_CROSSES_PER_TRANSACTION`,
  `OFFER_STATE_EXPANSION_FEE`, `OFFER_MATCH_CROSS_FEE`, trustline limits,
  authorization/freeze checks, `offer_unfunded` auto-pruning, expiration
  heights, and widened `u128` overflow bounds.

## Main proved theorems

### `DexOrderbook/OrderBook.lean`
- `priceLe_refl` and `priceLe_trans`: reflexivity and transitivity of
  cross-multiplied integer price comparison over remaining amounts
  (`paysRemaining * o2.getsRemaining ≤ o2.paysRemaining * o1.getsRemaining`,
  matching `compare_offer_price_for_taker`) for positive `getsRemaining`.
- `createOffer_wf_and_conserves_funds` and
  `createResidualOffer_wf_and_conserves_funds`: fresh and resting residual offer
  creation produce well-formed open offers and conserve model-only
  `spendable + locked`.
- `fillOffer_preserves_wf_and_price`: every accepted fill preserves
  `Offer.WellFormed`, never overfills `origTakerGets`, enforces the remaining
  limit ratio (`takerSends * o.getsRemaining ≥ makerSends * o.paysRemaining`),
  and preserves model-only maker balance accounting
  (`f'.spendable + f'.locked + ms = f.spendable + f.locked`).
- `cancelOffer_conserves_funds_and_blocks_reuse`: canceling an open offer
  preserves `Offer.WellFormed` (zeroing both remaining fields), conserves
  model-only `spendable + locked`, and immediately rejects a subsequent fill or
  double-cancel on the post-state `o'`.

## Guard checks

- None (all public theorems are algebraic ordering, invariant preservation, or
  balance-conservation theorems; the post-cancel rejection clauses in
  `cancelOffer_conserves_funds_and_blocks_reuse` are immediate guard unfoldings
  on `o'.state = .canceled`).
