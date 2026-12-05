# DEX Order Book Specification v1

**Status:** Implemented in code. This spec describes the code as it is, including behaviour that the original design did not intend (Section 8).
**Live status, checked 2026-12-02:** `postfiat-wan-devnet-2` is at height 2255 on release `v0.5.0-devnet2` (build `9f04bf2a`), which contains the matching, fill, cancel and prune code described here unchanged. Two things could not be read from the public read servers: whether any offer exists on that chain, and whether `asset_gate_v1` (Section 6) is active. `status` and `server_info` do not report `asset_gate_v1_activation_height`.
**Version scope:** Rust at `postfiatl1v2` commit `ad33891d7`. The matching code, `fees_offer_planning.rs`, was last changed by `fe4955093` (PR #295, 2026-11-27). Eight Rust tests named `dex_*` are added by the change that adds this spec.
**Component:** `dex` (`superstructure/dex/component.toml`)
**Code:** `crates/execution/src/fees_offer_planning.rs` (fees, matching, fills, cancel, prune), `crates/execution/src/issued_asset_ledger_helpers.rs` (locks, refunds, credits), `crates/execution/src/entrypoints.rs` (`execute_offer_transaction_with_compatibility`, constants), `crates/types/src/market_nav_asset_types.rs` (`Offer`, `offer_id`), `crates/types/src/transactions_mempool_receipts.rs` (operations, `OfferFillReceipt`), `crates/types/src/core_chain.rs` (constants)
**Lean model:** `formal/lean/dex-orderbook` (Lean 4.20.0; 6 theorems; 8 executable checks). It is a hand-written model of one offer. It is not a verification of the Rust, and it does not model matching.
**Related:** `docs/specs/xrpl-dex-v1-design.md` is the design written before the code (2026-05-20). `docs/specs/xrpl-dex-order-fairness-policy.md` is the ordering policy. Where either disagrees with this spec, this spec describes the code.

## 1. What this component does

The order book lets an account offer a fixed amount of one asset for a fixed amount of another. The assets are native PFT and issued assets. An offer either trades at once against offers already in the book, or rests in the book until another offer trades against it, its owner cancels it, or it is removed.

Limits on what this spec guarantees, stated first:

- **No ordering fairness.** Offers execute in the order the block lists them. Nothing here prevents front-running or sandwiching. The fairness policy document says the same.
- **A taker is not guaranteed the best resting price.** A resting offer whose two amounts share no common factor trades whole or not at all. A taker too small for it skips it and trades at the next price (R7, example 5.4).
- **The remainder of a partly filled offer does not keep its limit price.** It is stored with what is left of each side, which is a price worse for its owner than the limit when the fills were better than the limit (R9, example 5.2).
- **Expiry releases nothing.** An expired offer stops trading. Its locked funds and its reserve stay locked until the owner cancels it (R11).
- **Before `asset_gate_v1`, one resting offer can block a price level.** If the best-priced maker cannot receive its payment, every taker that would trade with it is rejected (R15).
- **An account can trade with itself** (R14).
- **The book can stay crossed.** One transaction fills at most 64 makers (R10).
- **The Lean proofs cover one offer in isolation.** Matching order, fill size, fees, reserves, expiry and trust lines are checked by Rust tests only, and some not at all (Section 4).

### Out of scope

- Batch order, mempool admission and the write-edge policy.
- The RPC methods `offer_fee_quote`, `offer_info`, `account_offers`, `book_offers` and `mempool_submit_signed_offer_transaction`, and `account_tx` rows. Their code is in `crates/node`.
- The asset gate itself, trust lines, freezing and issuer clawback. This spec states only how the order book uses them.
- NFT offers, atomic swaps, escrow and the shielded pool.
- The fee charged on a rejected transaction once `rejected_tx_fee` is active (`crates/execution/src/rejected_fee_claim.rs`).

## 2. Terms

An offer names two amounts from its owner's side, with XRPL's field names:

- `taker_gets`: what the owner **sells**. A counterparty gets it.
- `taker_pays`: what the owner **wants**. A counterparty pays it.

An asset id is the string `PFT` or the 96-character lowercase hex id of an issued asset. All amounts are unsigned 64-bit integers in the asset's smallest unit. There are no decimals and no floating point. Matching divides in two places only (R6): by a greatest common divisor, which is exact, and rounding down to count how many whole units fit. No transferred amount is the result of a rounded division.

**Maker**: an offer resting in the book, with remaining amounts `g` (sells) and `p` (wants). **Taker**: the `offer_create` transaction being executed, selling `G` and wanting `P`, with running remainders `G_rem` and `P_rem`. The taker sells the asset the maker wants.

**Price** of a maker is `p / g`: units paid per unit received. It is never computed. Two prices are compared by cross-multiplying in 128-bit integers, which cannot overflow for 64-bit inputs:

```text
maker A is cheaper than maker B   when   p_A · g_B  <  p_B · g_A
maker crosses the taker's limit   when   p · P  ≤  G · g
```

An offer is in one of three states: `open`, `filled`, `canceled`. A fourth state name, `unfunded`, is defined and accepted by validation but nothing in execution assigns it. Offer records are never deleted.

## 3. Rules

Error codes are the `code` field of a rejected receipt. A rejected offer transaction changes nothing in the ledger: execution works on a copy and discards it (R16).

| # | Rule |
| --- | --- |
| R1 | **Identity.** `offer_id` is the 96-hex hash, in domain `postfiat.offer_id.v1`, of `chain_id`, `owner` and the owner's transaction sequence. One sequence makes at most one offer; a second is refused with `duplicate_offer`. |
| R2 | **Well-formed record.** The two assets differ. Both original amounts are nonzero. Each remaining amount is at most its original. `created_height` is nonzero. `expiration_height` is 0 (none) or above `created_height`. An `open` offer has both remaining amounts nonzero and a nonzero `reserve_paid`. A `filled` offer has both remaining amounts zero. Every offer transaction re-validates every offer in the ledger before it commits, and is refused with `invalid_offer_state` if any fails. |
| R3 | **Who may create.** The signer is the owner. The offer is refused with `offer_expired` if `expiration_height` is nonzero and not above the block height. For each side that is an issued asset: the asset exists (`missing_asset`), the owner is not its issuer (`unsupported_issuer_offer`), the owner has a trust line (`missing_trustline`) that is authorized if the asset requires it (`missing_issuer_authorization`) and not frozen (`frozen_trustline`). For an issued buy side, `line balance + amounts already reserved on that line + P` must not exceed the line's limit (`trustline_limit_exceeded`). |
| R4 | **The whole sell side is locked at creation.** `G` is taken from the owner before matching. PFT comes out of the account balance, which must keep the 10 PFT account reserve (`insufficient_funds`, `below_account_reserve`). An issued asset comes out of the trust line balance (`insufficient_issued_balance`). Locked funds are held in no account: the offer's `taker_gets_amount_remaining` is the only record of them. |
| R5 | **Matching order.** Candidates are offers that are `open`, not expired, on the opposite pair, and that cross the taker's original limit `p · P ≤ G · g`. They are sorted cheapest first, then lower `created_height`, then lower `owner_sequence`, then lower `offer_id`. Matching happens only inside `offer_create`. |
| R6 | **A fill is exact and at the maker's price.** Let `d = gcd(g, p)`, `u_g = g / d`, `u_p = p / d`. The fill is `k` whole units, `k = min(d, floor(P_rem / u_g), floor(G_rem / u_p))`. The maker sends `k · u_g`; the taker sends `k · u_p`. No amount is rounded. The maker's remaining amounts stay in the ratio `g : p` after every fill, so both reach zero together. |
| R7 | **An indivisible maker is skipped.** If `k = 0` the maker is passed over, still counts toward the cap of R10, and matching goes on to the next candidate. The taker is not rejected. |
| R8 | **Closing.** A maker whose remaining amounts reach zero becomes `filled` and its 10 PFT reserve returns to its owner. Matching stops when `G_rem = 0` or `P_rem = 0`. If the taker then has no remainder to store (R9), any unspent `G_rem` is returned to it and no offer is stored. |
| R9 | **The remainder rests.** If `G_rem > 0` and `P_rem > 0` after matching, an offer is stored with remaining amounts `(G_rem, P_rem)`, original amounts `(G, P)` and `created_height` equal to the block height. The owner pays a 10 PFT offer reserve, held until the offer closes, and must keep the account reserve after it (`insufficient_reserve`, `below_account_reserve`). The stored price is `P_rem / G_rem`, not `P / G`. |
| R10 | **Bounded work.** One transaction passes over at most 64 makers, counting fills and R7 skips (`MAX_DEX_CROSSES_PER_TRANSACTION`). Reaching the cap is not an error: matching stops and R8 or R9 applies. The ineligible makers of R17(b) are counted separately and do not use this cap. |
| R11 | **Expiry.** An offer with nonzero `expiration_height = e` is not matched at block heights `≥ e`. Nothing closes it. Its state stays `open` and its locked funds and reserve stay locked until its owner cancels it, or, once `asset_gate_v1` is active, anyone prunes it (R17). |
| R12 | **Fees.** The minimum fee of an offer transaction is `max(1, ceil(bytes / 512))`, plus 10 if `offer_create` would store a remainder, plus 1 per fill it would make. `bytes` is the length of the signed transaction's id preimage. The fee is paid in PFT by the signer and must leave the account reserve (`fee_too_low`, `insufficient_funds`, `below_account_reserve`). The whole declared fee is burned. A maker pays nothing when it is filled. No fee is taken from the traded amounts. `offer_cancel` and `offer_prune_ineligible` pay the first term only, whatever the number of offers pruned. The two `offer_create` terms come from a dry run of matching against the ledger before the transaction; with `asset_gate_v1` active that dry run can differ from what executes (finding F5). |
| R13 | **Cancel.** `offer_cancel` is accepted only from the owner (`offer_owner_mismatch`) for an existing (`missing_offer`) `open` offer (`offer_not_open`). The remaining sell side and the reserve return to the owner and the state becomes `canceled`. Before `asset_gate_v1`, the refund of an issued sell side is itself checked: it is refused with `missing_trustline` if the owner's line is gone and with `trustline_limit_exceeded` if it would pass the line's limit. No way to reach either state with an open offer was found (Section 6, open item G6). |
| R14 | **No self-trade check.** Matching does not look at the maker's owner. A taker fills its own resting offer like any other. |
| R15 | **A fill that cannot settle rejects the taker.** Each fill credits both parties. A credit of an issued asset needs the receiver's trust line to exist, to be authorized if required, not to be frozen, and to have room under its limit. If any credit fails, the whole `offer_create` is rejected with that code (for example `frozen_trustline`). From `asset_gate_v1`, makers found ineligible are removed first (R17). |
| R16 | **All or nothing.** If any step fails, the receipt is rejected and the ledger is unchanged: no fee, no sequence change, no lock, no fill. |
| R17 | **Asset gate (gated, Section 6).** From the activation height: (a) `offer_create` also runs the asset gate on each issued side; (b) during matching, a candidate maker that fails the gate on either of its sides (for example a frozen line, or a line not authorized for an asset that requires it) is not filled; it is canceled and refunded in the same transaction, at most 64 per transaction, and matching stops if a 65th is met. Expired offers are never candidates (R5), so matching does not cancel them; (c) `offer_prune_ineligible` lets any account cancel and refund 1 to 64 open offers that are expired or fail the gate (`offer_still_eligible` if one is neither; `asset_gate_not_active` before the height); (d) a cancel sets both remaining amounts to zero and cannot fail on the owner's trust line limit. |
| R18 | **Conservation.** An accepted offer transaction changes the total of PFT in account balances, open offers' PFT sell sides and offer reserves by exactly minus the fee. It does not change the supply of any issued asset. |

### Rule-to-evidence table

Functions are in `fees_offer_planning.rs` unless a file is named. Tests named `dex_*` are in `crates/execution/src/dex_order_book_spec_tests.rs`; tests named `offer_*` are in `crates/execution/src/fee_replay_execution_tests.rs`.

| Rule | Rust function | Rust test | Lean theorem |
| --- | --- | --- | --- |
| R1 | `offer_id` (`market_nav_asset_types.rs`), `apply_offer_operation` | `offer_id_and_state_validate_assets_and_indexes` (`crates/types/src/tests.rs`). `duplicate_offer`: none | none |
| R2 | `Offer::validate`, `LedgerState::validate_offer_state` | `ledger_offer_state_rejects_duplicates_missing_assets_and_malformed_offers` (`crates/types/src/tests.rs`) | `createOffer_wf_and_conserves_funds`, `fillOffer_preserves_wf_and_price`: the model's `Offer.WellFormed` is kept by create and fill |
| R3 | `apply_offer_operation`, `ensure_offer_asset_participation`, `ensure_issued_offer_receive_capacity` (helpers file) | `offer_expired`: `dex_expired_offer_is_not_matched_and_stays_locked_until_cancel`. Limit: `offer_create_rejects_issued_buy_capacity_over_limit`. Issuer, missing line, authorization, frozen line at creation: none | none |
| R4 | `lock_offer_sell_side` (helpers file) | `offer_transactions_create_cancel_and_lock_pft`, `offer_transactions_lock_and_refund_issued_sell_side_without_supply_drift` | `createOffer_wf_and_conserves_funds` (model ledger only) |
| R5 | `plan_offer_create_matches`, `offer_is_crossable_at_taker_limit`, `compare_offer_price_for_taker` | `dex_matching_takes_best_price_first_then_oldest` (price, then height). Tie-breaks on `owner_sequence` and `offer_id`: none | `priceLe_refl`, `priceLe_trans`: the comparison is reflexive and transitive. Not the sort, not the tie-breaks |
| R6 | `integer_offer_fill_amounts`, `gcd_u64`, `apply_offer_fills` | `dex_fill_executes_at_maker_price_and_refunds_unspent_taker_funds`, `offer_create_fully_crosses_best_maker_and_emits_fill_receipt` | `fillOffer_preserves_wf_and_price`: an accepted fill is never below the maker's limit. The model takes the fill amounts as inputs; it does not compute `k` |
| R7 | `plan_offer_create_matches` (the `continue` branch) | `dex_indivisible_maker_is_skipped_for_a_worse_price` | none |
| R8 | `apply_offer_fills`, `refund_offer_reserve`, `refund_offer_sell_side` | `offer_create_fully_crosses_best_maker_and_emits_fill_receipt`, `dex_fill_executes_at_maker_price_and_refunds_unspent_taker_funds` | `fillOffer_preserves_wf_and_price` (close zeroes both sides) |
| R9 | `offer_create_has_residual`, `apply_offer_operation`, `lock_offer_reserve` | `offer_create_partial_cross_leaves_residual_offer`, `dex_residual_offer_price_differs_from_the_original_limit`, `offer_create_rejection_does_not_lock_partial_reserve` | `createResidualOffer_wf_and_conserves_funds` |
| R10 | `plan_offer_create_matches` | `dex_one_transaction_crosses_at_most_64_makers` | none |
| R11 | `offer_is_expired` | `dex_expired_offer_is_not_matched_and_stays_locked_until_cancel` | none |
| R12 | `minimum_offer_transaction_fee_for_ledger`, `offer_transaction_state_expansion_fee`, `offer_transaction_match_fee`, `execute_offer_transaction_with_compatibility` (`entrypoints.rs`) | `dex_one_transaction_crosses_at_most_64_makers` (22 + 10 + 64), `dex_residual_offer_price_differs_from_the_original_limit` (22 + 10 + 1), `dex_fill_executes_at_maker_price_and_refunds_unspent_taker_funds` (22 + 1, all burned). `fee_too_low`: none for offers | none |
| R13 | `apply_offer_operation` (`OfferCancel`) | `offer_transactions_create_cancel_and_lock_pft`; `offer_not_open` in `offer_transactions_conserve_native_and_issued_assets_through_partial_fill_cancel_and_reject`. `offer_owner_mismatch`, `missing_offer`: none | `cancelOffer_conserves_funds_and_blocks_reuse` |
| R14 | `plan_offer_create_matches` (no owner filter) | `dex_an_account_can_cross_its_own_offer` | none |
| R15 | `credit_offer_received_asset` (helpers file) | `dex_frozen_maker_rejects_the_crossing_taker_before_asset_gate_v1` | none |
| R16 | `execute_offer_transaction_with_compatibility` (`entrypoints.rs`) | `offer_create_rejection_does_not_lock_partial_reserve`, and the ledger-equality assertions in the R3, R13 and R15 tests | none |
| R17 | `plan_offer_create_matches_gated`, `offer_maker_is_eligible_at_height`, `cancel_offer_and_refund_gated` | `pillar8_m1_dex_anti_poisoning_prune_and_bounded_clawback` (`crates/execution/src/train_a_regression_tests.rs`): a maker whose authorization was revoked is pruned, another is skipped and canceled inside a taker's transaction, a 65-id prune is refused. The 64-skip stop, pruning an expired offer, (a) and (d): none | none |
| R18 | all of the above | `offer_transactions_conserve_native_and_issued_assets_through_partial_fill_cancel_and_reject` (`assert_offer_conservation` after each of five transactions) | the four `*_conserves_funds` and `fillOffer_preserves_wf_and_price` results, for one maker in the model's own ledger |

## 4. What the Lean package establishes

The package models **one offer and one owner's funds**: create, create a remainder, fill, cancel. It proves, with no `sorry`, no `admit`, no `native_decide` and no added axiom:

- **`priceLe_refl`, `priceLe_trans`.** The cross-multiplied comparison of R5 is reflexive, and transitive when the middle offer has something left to sell.
- **`createOffer_wf_and_conserves_funds`, `createResidualOffer_wf_and_conserves_funds`.** A created offer is well formed and open, and `spendable + locked` is unchanged.
- **`fillOffer_preserves_wf_and_price`.** An accepted fill keeps the offer well formed, never passes the original sell amount, satisfies `taker_sends · g ≥ maker_sends · p`, and lowers `spendable + locked` by exactly what the maker sent.
- **`cancelOffer_conserves_funds_and_blocks_reuse`.** Cancel keeps `spendable + locked`, and the canceled offer can be neither filled nor canceled again.

`lean-check.toml` pins a SHA-256 fingerprint of the 6 theorem statements and the 30 definitions they use, so a statement cannot be weakened without the repository check failing.

### 4.1 Limits of the model

| # | Difference between model and Rust | Consequence |
| --- | --- | --- |
| L1 | Nothing ties the model to the Rust: no extraction, no differential test. | A Rust change does not change the model. |
| L2 | The model has no book. It has no candidate filter, no sort, no tie-break, no cap. | R5 (order), R7, R10 and R14 have no theorem. |
| L3 | The model's fill takes `maker_sends` and `taker_sends` as inputs and accepts any pair at or above the maker's limit. The Rust computes one exact pair (R6). | No theorem says a fill is exact, or that a maker's two remaining amounts reach zero together. In the model a maker can close with sell-side funds left over, which it returns; in the Rust that case cannot arise. |
| L4 | `MakerFunds.locked` exists only in the model. The Rust has no locked balance: it debits the balance and keeps the amount in the offer record (R4). | The conservation theorems are about the model's ledger. R18 in the Rust rests on one test. |
| L5 | The model's cancel zeroes both remaining amounts. The Rust does so only from `asset_gate_v1`; before it a canceled offer keeps its remaining amounts on record (test `dex_expired_offer_is_not_matched_and_stays_locked_until_cancel`). | The model matches the gated Rust. No funds differ: the refund is the same. |
| L6 | The model uses unbounded naturals. The Rust uses `u64` with checked arithmetic and `u128` for price products. | No theorem covers overflow. In the Rust an overflow is an error and nothing moves. |
| L7 | Fees, both reserves, expiry, trust lines, authorization, freezing, the issuer rule, the asset gate and pruning are not modelled. | R3, R9 (reserve), R11, R12, R15 and R17 have no theorem. |
| L8 | The model does not state that a taker never pays more than its limit. | That property follows from R5 and R6 by arithmetic (Section 5.1) and is exercised by tests, not proved. |

## 5. Worked examples

Every example is a Rust test. `USD` is an issued asset. The first fee term is 22 in each example: it is 22 for any transaction of 10,753 to 11,264 bytes, and a signed `offer_create` measured 11,192 bytes (the ML-DSA-65 key and signature are most of it). Three of the tests assert the 22.

### 5.1 A fill at the maker's price, with change

Test `dex_fill_executes_at_maker_price_and_refunds_unspent_taker_funds`.

| Step | Maker (sells 50 USD, wants 25 PFT) | Taker (sells up to 100 PFT, wants 50 USD) |
| --- | --- | --- |
| Lock (R4) | 50 USD locked earlier | 100 PFT locked |
| Cross check (R5) | `p · P = 25 · 50 = 1250 ≤ G · g = 100 · 50 = 5000` | crosses |
| Units (R6) | `d = gcd(50, 25) = 25`, `u_g = 2`, `u_p = 1` | `k = min(25, floor(50 / 2), floor(100 / 1)) = 25` |
| Fill | sends 50 USD, receives 25 PFT, becomes `filled`, reserve 10 returned | sends 25 PFT, receives 50 USD |
| End (R8) | | `P_rem = 0`: 75 PFT returned, no offer stored, receipt code `filled` |
| Fee (R12) | | `22 + 0 + 1 = 23`, burned |

The taker was willing to pay 2 PFT per USD and paid 0.5. In general a crossing maker has `p / g ≤ G / P`, and the taker pays exactly `p / g` per unit, so a fill never costs the taker more than its limit.

### 5.2 A remainder that does not keep its limit price

Test `dex_residual_offer_price_differs_from_the_original_limit`. Same maker. The taker sells 100 PFT and wants 100 USD: a limit of 1 PFT per USD.

- Fill: `k = min(25, floor(100 / 2), floor(100 / 1)) = 25`. The taker sends 25 PFT and receives 50 USD.
- Remainder: `G_rem = 75`, `P_rem = 50`. Both are positive, so an offer rests: sells 75 PFT, wants 50 USD.
- That is 1.5 PFT per USD. The owner's limit was 1.
- Cost to the taker: 100 PFT locked, 10 PFT offer reserve, fee `22 + 10 + 1 = 33`. Receipt code `partially_filled`.

If the remainder fills, the owner will have paid 100 PFT for 100 USD in total: exactly the limit, on average. The saving from the first fill is not kept; it is offered to whoever fills the remainder. XRPL keeps the original rate for the remainder. This code does not (finding F1).

### 5.3 Price first, then age

Test `dex_matching_takes_best_price_first_then_oldest`. Three makers each sell 10 USD: A for 20 PFT at height 1, B for 20 PFT at height 2, C for 10 PFT at height 3. A taker sells up to 60 PFT for 30 USD.

Fills, in order: C (taker sends 10), A (20), B (20). The taker receives 30 USD for 50 PFT and gets 10 PFT back.

### 5.4 An indivisible maker is skipped

Test `dex_indivisible_maker_is_skipped_for_a_worse_price`. Maker X sells 7 USD for 13 PFT (1.857 PFT per USD). Maker Y sells 10 USD for 20 PFT (2 PFT per USD). A taker wants 5 USD for up to 10 PFT.

- X is cheaper and comes first. `gcd(7, 13) = 1`, so its unit is the whole offer: 7 USD for 13 PFT. `k = min(1, floor(5 / 7), floor(10 / 13)) = 0`. Skipped (R7).
- Y: `d = 10`, unit 1 USD for 2 PFT. `k = min(10, floor(5 / 1), floor(10 / 2)) = 5`. The taker pays 10 PFT for 5 USD.

The taker paid 2 PFT per USD while a cheaper offer stayed in the book untouched. A maker controls this through its amounts: `7 for 13` trades whole or not at all; `70 for 130` trades in ten steps.

### 5.5 Lock, expire, cancel

Test `dex_expired_offer_is_not_matched_and_stays_locked_until_cancel`. A maker holding 100 USD sells 40 USD for 80 PFT with `expiration_height = 5`, at height 1.

| Height | Event | Maker's USD line | Offer |
| --- | --- | --- | --- |
| 1 | created | 60 | `open`, 40 locked, reserve 10 |
| 5 | a taker offering 80 PFT for 40 USD arrives | 60 | not matched; the taker's offer rests instead |
| 9 | the maker tries a new offer with `expiration_height = 9` | 60 | refused, `offer_expired` |
| 9 | the maker cancels | 100 | `canceled`; reserve 10 returned |

Between heights 5 and 9 the offer cannot trade and its 40 USD and 10 PFT are still locked.

### 5.6 The 64-maker cap

Test `dex_one_transaction_crosses_at_most_64_makers`. 65 resting offers each sell 1 USD for 1 PFT. A taker sells 65 PFT for 65 USD. It fills 64, pays fee `22 + 10 + 64 = 96`, and its last 1 PFT for 1 USD rests. The book now holds two open offers that cross each other. They stay until a later `offer_create` on either side matches one of them.

## 6. Activation heights

The order book has no activation height of its own: `offer_create` and `offer_cancel` execute at every height on a chain whose release contains them.

One governed height changes order book behaviour: `asset_gate_v1_activation_height`. It is set by a governance amendment, the effective value is the lowest committed one, and the rule is active at block `h` when a height `a > 0` is set and `h ≥ a`. It switches R17 on. Before it, `offer_prune_ineligible` is refused, an ineligible maker is not skipped (R15 applies), and the refund of an issued sell side at cancel is refused with `missing_trustline` if the owner's line no longer exists, and with `trustline_limit_exceeded` if the refund would pass the line's limit. If either could happen, the offer's funds and reserve would be stuck until the gate activates. Two paths were checked and both are closed. `trust_set` refuses a limit below the line's balance plus its reservations, which include every open offer's remaining sell side (`trustline_limit_too_low`). The only code that removes a trust line, `auto_prune_empty_implicit_trustline`, does nothing while the account has any reservation in that asset. Every other transaction kind that credits a trust line was not traced (open item G6).

A second governed height, `rejected_tx_fee_activation_height`, changes R16 for every transaction kind: from that height a rejected offer transaction that authenticates and can pay has its declared fee burned and its sequence consumed, and its receipt code gains the prefix `tec_`. Nothing else changes. That rule is outside this spec.

## 7. Funds: where they are and when they come back

| Funds | Taken | Returned |
| --- | --- | --- |
| Sell side, full amount `G` | at `offer_create`, before matching | spent in fills; unspent part returned at once if no remainder is stored (R8); otherwise at cancel, prune or issuer clawback |
| Offer reserve, 10 PFT | when a remainder is stored (R9) | when the offer becomes `filled` or `canceled` |
| Fee | at every accepted offer transaction | never; burned |
| Buy-side room on a trust line | counted against the line's limit while the offer is open; no balance moves | released when the offer closes |

The account reserve (10 PFT, `ACCOUNT_RESERVE`) is separate: an account's balance must not fall below it after the fee, after the sell-side lock, and after the offer reserve.

## 8. Differences from the design document, findings and open items

### 8.1 Where `xrpl-dex-v1-design.md` and the code disagree

| # | The design says | The code does |
| --- | --- | --- |
| D1 | It "does not authorize DEX execution code". | The code exists and is in the running release. The design's status line is stale. |
| D2 | A partial fill reduces "maker and taker remaining amounts proportionally" and preserves the original price ratio. | True for the maker. The taker's remainder is `(G_rem, P_rem)`, a different ratio (R9, example 5.2). |
| D3 | A maker that became unfillable "is removed with a deterministic `offer_unfunded` receipt". | No code path sets the state `unfunded` or emits that code. Before `asset_gate_v1` the taker is rejected (R15). After it the maker is canceled with state `canceled`, and the taker's receipt carries no record of the removal (R17). |
| D4 | If the remainder "rounds to zero or violates bounds, the transaction rejects before committing any partial fills". | It never rejects for this. If either remainder is zero the fills stand and unspent funds return (R8). |
| D5 | When no integer fill is possible, "execution moves to the next offer or rejects the taker". Rejected receipts distinguish "no deterministic integer fill" and "excessive crosses". | It always moves on (R7). Neither rejection code exists; the cap stops matching without error (R10). |
| D6 | A cross-multiplication that does not fit the widened type makes the offer malformed. | 64-bit amounts always fit in 128 bits. No such rejection exists or is needed. |
| D7 | Fees include a "serialized-weight fee for receipt rows". | The weight term covers the transaction's bytes only. Receipt size is paid for by the 1-per-fill term. |
| D8 | Two transactions: `offer_create`, `offer_cancel`. | A third exists, `offer_prune_ineligible` (R17). |
| D9 | The offer object has an optional `expiration_height` and four states. | `expiration_height` is an integer where 0 means none. The record also has `reserve_paid`. Three states are used. |
| D10 | Trust line authorization and freeze state "are checked at offer creation and at every deterministic fill". | Checked at creation and at each credit of an issued asset. A maker's sell side was debited at creation and is not re-checked at fill unless `asset_gate_v1` is active. |
| D11 | It does not say what happens when an offer expires, or whether an owner may fill its own offer. | R11 and R14. |

The fairness policy requires "adversarial tests showing higher fee does not change DEX ordering" and evidence under `reports/xrpl-feature-parity-dex-*`. This spec's author found no such test in `crates/` and no such directory under `reports/`. Matching itself never reads a fee.

### 8.2 Findings and open items

| # | Item | Severity |
| --- | --- | --- |
| F1 | **The remainder of a partly filled taker rests at a worse price than its limit** (R9, example 5.2). The owner gives back its price improvement to the next counterparty. Whether to store the remainder at the original ratio, as XRPL does, is a design decision that has not been made. `fees_offer_planning.rs:723-737`. | high |
| F2 | **Price priority is not guaranteed** (R7, example 5.4). A maker with coprime amounts is all-or-nothing; smaller takers pass it and pay more. A maker can use this to rest ahead of the book without being filled by small orders. `fees_offer_planning.rs:1024-1028`, `1210-1235`. | medium |
| F3 | **Expired offers hold funds and book space indefinitely** (R11). Before `asset_gate_v1` only the owner can release them. No sweep exists. `fees_offer_planning.rs:1190-1192`. | medium |
| F4 | **Before `asset_gate_v1`, one maker can block a price level** (R15). A maker whose buy-side line is frozen, de-authorized or full sits at the best price and every crossing taker is rejected until the maker cancels. Whether the gate is active on `postfiat-wan-devnet-2` could not be read. `issued_asset_ledger_helpers.rs:1243-1307`. | high until the gate is active |
| F5 | **With the gate active, the minimum fee is computed from the ungated plan.** `offer_transaction_state_expansion_fee` and `offer_transaction_match_fee` call `plan_offer_create_matches`, which counts ineligible makers as fills; execution uses `plan_offer_create_matches_gated`, which skips them. The fee can therefore charge for fills that do not happen, or omit the 10 for a remainder that is stored. Read from the code; no test. `fees_offer_planning.rs:379`, `399`, `711`. | low |
| F6 | **No self-trade prevention** (R14). Self-fills appear in receipts as ordinary fills. | low |
| F7 | **A crossed book can persist** after the 64-maker cap (example 5.6). | low |
| F8 | **Matching scans every offer ever created.** `plan_offer_create_matches` filters and sorts the whole `ledger.offers` list, which keeps closed offers, on each `offer_create`, and the fee check runs the same plan three more times. Cost grows with history, not with the book. Not measured here. `fees_offer_planning.rs:985-1009`. | medium |
| G1 | No differential test runs the Lean model and the Rust on the same inputs (L1). | medium |
| G2 | The Lean model has no book: no theorem for R5 order, R6 exactness, R7, R10 (L2, L3). | medium |
| G3 | Missing Rust tests: `duplicate_offer`; issuer, missing-line, authorization and frozen-line refusals at creation (R3); tie-breaks on `owner_sequence` and `offer_id` (R5); `fee_too_low` for an offer (R12); `offer_owner_mismatch` and `missing_offer` (R13); the 64-skip stop, pruning an expired offer, and R17 (a) and (d). | medium |
| G4 | The design document's status and the items D2 to D10 are not corrected in that document. It is kept as a historical design record. | low |
| G5 | The public read servers do not report `asset_gate_v1_activation_height`. | low |
| G6 | Before `asset_gate_v1`, a cancel refund can be refused on the owner's trust line (R13). `trust_set` and trust line removal cannot cause it. Whether some other credit to the line can fill the room a refund needs was not traced, and no test covers it. | medium until traced |

## 9. How to check this spec

```bash
# Lean: build and run the executable checks
cd formal/lean/dex-orderbook
lake build --wfail
lake exe dex_orderbook_check

# The repository gate (pinned statements, pinned kernel checker)
python3 scripts/check-lean-formal-proofs

# Rust
cargo test -p postfiat-execution --lib dex_                  # R5-R12, R14, R15, R17
cargo test -p postfiat-execution --lib offer_                # R4, R8, R9, R13, R16, R18
cargo test -p postfiat-types --lib offer_                    # R1, R2
```

## 10. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-05-20 | Design and ordering policy written, before any code. | `docs/specs/xrpl-dex-v1-design.md`, `docs/specs/xrpl-dex-order-fairness-policy.md` |
| 2026-11-27 | Asset gate added to the order book: gated matching, inline cancel of ineligible makers, `offer_prune_ineligible`. | PR #295, `fe4955093` |
| 2026-12-02 | This spec is written from the code. Eight Rust tests are added to pin behaviour that had none. It replaces the design document as the spec of the `dex` component. The design document stays as a supporting document. | this document, v1 |
