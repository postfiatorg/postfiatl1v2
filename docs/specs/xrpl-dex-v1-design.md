# Post Fiat DEX V1 — transparent central limit order book

## Document Metadata

| Field | Value |
| --- | --- |
| Status | Implementation reference for the controlled, authority-validated network. Activation depends on chain configuration. |
| Baseline Commit | `db159c4e1` for historical line references. The limit-price amendment extends `b8794b597`. |
| Scope | Signed offers, direct PFT and issued-asset books, custody, crossing, fees, admission, replay and reads. |
| Out of Scope for Testnet-1 | AMM execution, hidden or shielded orders, payment routing through offers, synthetic books and public-market fairness guarantees. |

An `offer_create` locks the full sale and crosses at resting maker rates.
Once the [limit-price amendment](#price-improvement-and-the-residual) is active,
each trade respects both owners' submitted limits. The incoming owner keeps
price improvement as a refund when an order rests.
A displayed price is no guarantee of a fill, even for a fully funded order.

At `4c467cf3f`, first identify the pair and execution height. Three independent
rules determine whether a quote can trade. No live activation is assumed.

| Rule | What changes | What stays the same |
| --- | --- | --- |
| Pair grid | Both sides must fit a common base lot and price tick. Off-grid makers leave the candidate set. | Existing locks remain. A market without a schedule still allows rational quotes. |
| Limit-price amendment | On unconfigured pairs, filter unsafe maker remainders and cap the sale left resting after improvement. | A grid already enforces both limits. Neither rule changes the 128-candidate window. |
| Fill-budget amendment | Count actual fills toward 64 instead of all eligible candidates. | Exact-lot skips still consume window positions. |

For the controlled write policy see
[DEX-003](xrpl-dex-order-fairness-policy.md). Numbered source ranges refer to the historical
baseline. Links to the amendment refer to `175616599`.

## 1. Read an offer from its owner's side

| Field stem | Owner's commitment | Future taker's perspective |
| --- | --- | --- |
| `taker_gets` | Sell this asset from locked inventory | Receive it |
| `taker_pays` | Acquire this asset | Deliver it |

For a maker selling X for Y, the ask is **remaining Y / remaining X**.
An incoming buyer of X puts Y in `taker_gets` and X in `taker_pays`.
The directional key is `{taker_gets_asset_id}->{taker_pays_asset_id}`.
The legs must differ. Each is literal `PFT` or a 96-character lowercase hexadecimal issued
asset ID. Two issued assets can trade directly. Symbols in examples stand for
IDs and all quantities, fees and reserves are in atomic units.

`crates/types/src/transactions_validation_helpers.rs:78-84`, `crates/types/src/core_chain.rs:331`, `crates/types/src/market_nav_asset_types.rs:2175-2185`,
`crates/execution/src/fees_offer_planning.rs:966-972`, `crates/execution/src/fees_offer_planning.rs:1116-1131`.

### Ledger object

| `Offer` fields | Invariant |
| --- | --- |
| `offer_id`, `owner`, `owner_sequence`, optional `creation_intent` | Unique 96-hex ID, validated owner text and positive creation sequence. Recompute the ID for the chain. |
| `taker_gets_asset_id`, `taker_pays_asset_id` | Distinct. Each non-native ID must resolve to an asset definition. |
| `original_taker_gets_amount`, `original_taker_pays_amount` | Positive `u64` inputs to create, including amounts already traded on entry. |
| `taker_gets_amount_remaining`, `taker_pays_amount_remaining` | Each `u64` at most its original. Both positive when `open`, both zero when `filled`. |
| `created_height`, `expiration_height` | Positive creation height. Zero expiry means unlimited, otherwise expiry must exceed creation height. |
| `reserve_paid`, `state` | An open object requires a positive reserve. Validation recognizes `open`, `filled`, `canceled` and `unfunded`. |

`crates/types/src/market_nav_asset_types.rs:2038-2057`, `crates/types/src/market_nav_asset_types.rs:2094-2157`, `crates/types/src/market_nav_asset_types.rs:4816-4840`,
`crates/types/src/transactions_validation_helpers.rs:94-102`, `crates/types/src/core_chain.rs:131`.

Terminal records remain addressable. The state commitment encodes both original
and remaining quantities. The ledger's `offer_indexes` view groups IDs by
owner, book, state and nonzero expiry. The execution index in `offer_book.rs`
keeps all IDs, open slots by owner and open directional price keys with
expiry attached. `OfferRows` serializes exactly the original
`ledger.offers` sequence. Its in-memory directional books contain only
open slots. Snapshot decoding rebuilds them. Appends and point edits
update the affected keys, including fills, cancels, pruning and clawbacks.
Speculative ledgers share immutable tree nodes. Derived keys never enter the state root.

`crates/node/src/state_commitment.rs:3122-3173`, `crates/types/src/market_nav_asset_types.rs:4457-4489`, `crates/execution/src/fees_offer_planning.rs:964-981`,
`crates/node/src/lifecycle_queries.rs:5840-5855`.

### Identity and signing

The ordinary offer ID is the lowercase hex SHA3-384 digest of the following byte
string. Replace braces with the actual text and decimal sequence. Escapes
denote a NUL and line feeds, including the last line feed.

```text
postfiat.offer_id.v1\0chain_id={chain_id}\nowner={owner}\nowner_sequence={owner_sequence}\n
```

`crates/types/src/core_chain.rs:102`, `crates/types/src/market_nav_asset_types.rs:2165-2173`, `crates/types/src/transactions_validation_helpers.rs:496-510`.

With a root business authorization that yields an `AccountIntent`, use
`intent.object_id(b"postfiat.offer.v2")`. The chain hash covers `0x0e`,
the domain and the decoded intent digest. The intent binds the business bytes
and mode. An everyday signature alone does not select this object ID.
Execution checks for a duplicate even if the order would fill completely.

`crates/types/src/root_accounts/address.rs:13-40`, `crates/types/src/root_accounts/address.rs:114-147`, `crates/types/src/transactions_mempool_receipts.rs:6463-6470`,
`crates/execution/src/fees_offer_planning.rs:653-664`.

The **transaction ID** is separate. Its precedence is root intent ID, enabled
everyday transaction ID, then the signed preimage hashed under
`postfiat.offer_transaction.tx_id.v1`
(`crates/execution/src/tx_hashing.rs:68-75`, `crates/types/src/transactions_mempool_receipts.rs:6456-6470`).

## 2. Signed transactions

`SignedOfferTransaction` wraps `unsigned`, `algorithm_id`, `public_key_hex`
and `signature_hex`. The operation is flattened into `unsigned`. Its string
tag `operation` must equal `transaction_kind`. The fields below are in
operation signing order.

| Operation | Fields | Validation |
| --- | --- | --- |
| `offer_create` | `owner`, `taker_gets_asset_id`, `taker_gets_amount`, `taker_pays_asset_id`, `taker_pays_amount`, `expiration_height` | Source equals owner. Wire bounds are 1 to `u64::MAX` per side. Execution also checks the [pair grid](#governed-pair-grid). Omitted expiry signs as zero. |
| `offer_cancel` | `offer_id`, `owner` | Source equals owner. One 96-hex ID. Execution requires the same owner and an open object. |
| `offer_prune_ineligible` | `pruner`, `offer_ids` | Source equals pruner. Supply 1–64 distinct 96-hex IDs, signed in list order, comma-separated. No owner signature required. |

`crates/types/src/transactions_mempool_receipts.rs:6213-6318`, `crates/types/src/transactions_mempool_receipts.rs:6320-6417`, `crates/types/src/core_chain.rs:276-287`,
`crates/execution/src/fees_offer_planning.rs:846-861`.

The business preimage starts with `postfiat.offer_transaction.v1` and a
line feed. Newline-terminated `key=value` fields follow in this order.

```text
chain_id, genesis_hash, protocol_version, address_namespace,
transaction_kind, signature_algorithm_id, source, fee, sequence,
operation, operation-specific fields
```

Append any everyday intent, then the root witness when present. The signed
preimage for weight appends `algorithm`, `public_key` and `signature` lines.
The namespace is `postfiat.address.v1`. Execution checks the chain domain,
allowed scheme, matching algorithm IDs, signature and signer counter plus one.

`crates/types/src/transactions_mempool_receipts.rs:6420-6501`, `crates/types/src/core_chain.rs:13`, `crates/execution/src/entrypoints.rs:2728-2849`.

### Account profiles

Owner and source fields first pass text validation (nonempty, trimmed, no
controls, at most 256 bytes). Cryptographic account binding occurs in execution.
The offer schema itself does not enforce a single address length.

| Profile | Binding and sequence |
| --- | --- |
| Legacy | `pf` plus 40 lowercase hex digits from the first 20 digest bytes of the signing key. Use the account sequence. |
| Option D | With `new-devnet-accounts` and a configured root hash, the canonical root address is `pf` plus 64 lowercase hex digits. The SLH-DSA-SHA2-256s root uses the root counter for business operations. An active appointed ML-DSA-87 or SLH-DSA-SHAKE-256s key uses the ordinary counter. |

`crates/types/src/transactions_validation_helpers.rs:12-28`, `crates/types/src/core_chain.rs:287`, `crates/types/src/transactions_mempool_receipts.rs:6370-6388`,
`crates/crypto_provider/src/lib.rs:241-244`, `crates/types/src/root_accounts/address.rs:44-64`, `crates/types/src/root_accounts.rs:10-18`,
`crates/execution/src/entrypoints.rs:271-318`, `crates/execution/src/entrypoints.rs:2144-2185`.

Under Option D a spending guard can require root authority for create and
cancel. Pruning is exempt from that discretionary check. Everyday spending
meters the fee plus the entire native sell amount, then separately meters the
object reserve if a create rests
(`crates/execution/src/entrypoints.rs:338-357`, `crates/execution/src/entrypoints.rs:2902-2940`).

## 3. Funding and eligibility

The executor stages changes on a ledger clone. It charges the declared fee,
checks participation and receive capacity, debits the full sell side, plans
matches, refunds selected ineligible makers and applies fills. It then posts a
residual or refunds unused inventory. Only a successful operation and final
offer and asset validation replace the ledger. A later reserve or credit error
discards earlier staged fills. Section 6 covers a separate block fee claim.

`crates/execution/src/entrypoints.rs:2851-2976`, `crates/execution/src/fees_offer_planning.rs:631-838`.

| Check | Native PFT | Issued asset |
| --- | --- | --- |
| Participation | No trustline or issuer gate | Existing definition and holder line on **each** issued side. The issuer cannot offer its own asset on either side. |
| Authority | Account authorization and spending policy | An unfrozen line is required. `authorized` must be true when the asset `requires_authorization`. Otherwise the flag is immaterial. |
| Sell lock | Subtract the entire amount from account balance while preserving the account floor | Subtract the entire amount from line balance. Insufficient free inventory rejects. |
| Receipt of funds | Checked account credit | Recheck holder, line, authorization, freeze, overflow and remaining limit at credit. |

`crates/execution/src/issued_asset_ledger_helpers.rs:1151-1205`, `crates/execution/src/issued_asset_ledger_helpers.rs:1268-1367`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1404-1418`.

For asset A, sum only amounts denominated in A when computing reserved capacity.

```text
R(A) = sum(open escrow amount where account is owner or recipient)
     + sum(own open sell remainder in A)
     + sum(own open buy remainder in A)
```

For an issued purchase, before locking require `balance + R(A) + full requested purchase <= limit`.
On each issued fill credit require `balance_after + R(A) <= limit` using the
updated maker quantities. A sell lock preserves room for a refund. A buy
reservation preserves room for delivery. Only the locked **sell** amount counts
as offer custody in issued supply. Adding the buy side would count future
deliveries as existing assets.

`crates/execution/src/fees_offer_planning.rs:735-762`, `crates/execution/src/issued_asset_ledger_helpers.rs:1315-1330`, `crates/execution/src/issued_asset_ledger_helpers.rs:1369-1402`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1875-1956`, `crates/execution/src/issued_asset_ledger_helpers.rs:1837-1855`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1691-1705`.

The account floor is **10 PFT atoms**, zero for `FEE_COLLECTOR_ADDRESS`.
Check it after the fee, after a PFT sell lock and after debiting the additional
**10-atom object reserve** for a residual. A fully executed taker pays no
object reserve. For a PFT sale of 80 that rests without fills, an ordinary
account needs at least `fee + 80 + 10 + 10` atoms at entry.

`crates/execution/src/entrypoints.rs:139-152`, `crates/execution/src/entrypoints.rs:2871-2889`, `crates/execution/src/fees_offer_planning.rs:5-11`,
`crates/execution/src/fees_offer_planning.rs:776-796`, `crates/types/src/core_chain.rs:283`, `crates/execution/src/issued_asset_ledger_helpers.rs:1108-1131`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1157-1175`.

### The independent asset gate

`asset_gate_v1_activation_height` must be set, positive and reached. When
active, check the incoming owner's issued sale as sender and purchase as
recipient before the ordinary participation checks. Only `Allow` passes.
For a resting maker, test the same directions with `OfferFill`. The check
includes freeze and gated holder eligibility. A missing permissionless line
can also trigger refusal of unsolicited assets. The gate does not replace
credit checks or create a trading trustline.

With the gate off, the planner omits the maker eligibility pass. It still
filters expiry. A failing credit can reject the whole create. With the gate on,
a failed maker screen queues cancellation instead. A PFT pair inherits the
issued leg's restrictions. There is no separate membership list for the book.

`crates/execution/src/nft_escrow_asset_execution.rs:1532-1535`, `crates/execution/src/issued_asset_ledger_helpers.rs:285-297`,
`crates/execution/src/issued_asset_ledger_helpers.rs:347-400`, `crates/execution/src/issued_asset_ledger_helpers.rs:424-475`, `crates/execution/src/fees_offer_planning.rs:508-553`,
`crates/execution/src/fees_offer_planning.rs:665-746`, `crates/execution/src/fees_offer_planning.rs:1002-1017`.

## 4. Matching order and fill arithmetic

Let the incoming owner sell up to `S₀` Y for `T₀` X. Write `S,T` for
the remaining budget and target. A resting maker offers `G` X and asks
`P` Y, both measured from **remaining** fields. The following rules apply
once per create. Only a subsequent create can cross resting liquidity.

### Select the opposing book

1. Look up the reverse pair in `OfferRows::book`. The iterator excludes
   nonzero expiry at or below the block height. Walk ascending `P/G`
   using exact `u128` cross products. Stop at the first `P × T₀ > S₀ × G`.
2. Break ties by ascending `created_height`, `owner_sequence`, lexicographic
   `offer_id`, then ledger slot. The sequence is local to an owner, so this
   preserves historical priority without guaranteeing same-height arrival FIFO.
3. With limit protection or a pair grid, require
   `G × original_taker_pays_amount ≤ P × original_taker_gets_amount`.
   With a grid, also skip off-grid remaining quotes. These exclusions precede
   the 128-candidate window. There is no same-owner exclusion.
4. Take at most 128 surviving entries. Index lookup and traversal cost
   `O(log N + k)` for N open orders and k keys visited, including skipped
   open entries. Expiry alone leaves an open key. Terminal rows and unrelated
   directions never enter the walk. Cold loading and full validation are separate.

See `crates/types/src/offer_book.rs` and `plan_offer_matches` in
`crates/execution/src/fees_offer_planning.rs`.

### Governed pair grid

The signed amendment kind `dex_tick_lot_v1:BASE:QUOTE:LOT:TICK` binds a
single market. Sort the two asset IDs lexicographically, smaller first.
Both directions use that base. LOT (σ) is base atoms per lot. TICK is
quote atoms per lot, so the price increment π is TICK / LOT in atom units.
Both parameters are canonical decimal `u64` values of at least two.

Use `postfiat-node ratify-dex-tick-lot-v1` with `--base`, `--quote`,
`--lot`, `--tick`, `--height`, `--validators` and `--amendment-file`.
The amendment value is the execution height and must exceed the commitment
height. Among committed schedules effective at the block height, the largest
execution height wins, with the last committed schedule winning a tie.
Unconfigured pairs and earlier blocks retain their existing rules.

At activation, quote and execution require a positive whole number of base
lots and a positive whole number of ticks **per lot**. For LOT 10 and TICK 2,
30 base for 18 quote is valid in either direction. 30 for 19 needs a fractional
price and 30 for 15 asks five quote atoms per lot, between ticks. Both fail.
A historical off-grid order remains cancelable and cannot occupy the window.
Activation changes no existing lock, transaction bytes or genesis field.

See `crates/types/src/dex_grid.rs` and `validate_offer_grid` in
`crates/execution/src/fees_offer_planning.rs`.

**Two regression cases.** In
`crates/execution/src/fee_replay_execution_tests.rs`,
`dex_grid_excludes_128_legacy_dust_quotes_before_window_and_refunds_sub_lot_residual`
uses LOT 10 and TICK 2. The planner passes 128 older one-for-one quotes
and reaches the 10-for-20 maker. It visits those keys without spending a
candidate position on them.

In the second case, sell 20 base for 24 quote. A maker pays 20 quote
for the first 10 base. That leaves 10 base and a target of 4 quote.
One signed lot needs 12 quote, so zero lots rest and the seller gets
10 base back. The accounting is 20 base locked = 10 sold + 10 returned.
The seller received 20 quote, short of the original target by 4.

### Cross budget and activation

| Constant | Value | Effect per planner pass |
| --- | ---: | --- |
| `MAX_DEX_CROSSES_PER_TRANSACTION` | 64 | Stop before the next candidate once the applicable counter reaches 64. |
| `MAX_DEX_INELIGIBLE_SKIPS_PER_TRANSACTION` | 64 | Queue at most 64 gated cancellations. Encountering another ineligible maker breaks the loop. |
| `MAX_DEX_OFFER_SCAN_PER_TRANSACTION` | 128 | Maximum sorted candidates considered, including integer skips and ineligible makers. |

PR #651 (`bf97bbe61`) uses the **earliest present** genesis or governance
`dex_fill_budget_v1_activation_height`, called `h` below. Governance supplies
the earliest amendment value. Genesis rejects zero. `Genesis::for_new_chain`
sets 1. Historical configurations may omit it.

| At block height `H` | Cross counter | Integer skip |
| --- | --- | --- |
| No `h`, `h = 0` or `H < h` | `eligible_candidates` increments before sizing | Costs one cross |
| `h > 0` and `H ≥ h` | `fills.len()` counts successful fill plans, including partial maker fills | Costs one window position only |

In both regimes, gated ineligible makers consume window positions and their
own cancellation budget, never a cross. Reaching 64 cancellations still
allows a subsequent eligible maker if other budgets permit. Stop also when
either taker remainder reaches zero. A cap ends the pass normally. It does
not produce an excessive-crosses rejection or restart at candidate 129.

`crates/types/src/core_chain.rs:276-281`, `crates/types/src/core_chain.rs:688`, `crates/types/src/core_chain.rs:703-714`, `crates/types/src/core_chain.rs:877-878`,
`crates/types/src/shielded_bridge_governance.rs:2074-2076`, `crates/node/src/execution_actions.rs:948-951`, `crates/execution/src/nft_escrow_asset_execution.rs:1576-1584`,
`crates/execution/src/fees_offer_planning.rs:983-1049`.

**Boundary case without a grid.** A 1-for-1 buyer faces 64 makers each selling 3 for 2,
then a maker selling 1 for 1. The first 64 rank better but require three X
per lot. Legacy counting leaves the buyer resting. After activation the last
maker fills. With 128 such skips, the executable maker falls outside the
window. With 65 executable one-unit makers and a 65-unit buyer, 64 fill and
one unit remains on each side
(`crates/execution/src/fee_replay_execution_tests.rs:318-392`, `crates/execution/src/fee_replay_execution_tests.rs:422-471`).

### Size one fill

On a governed grid use one base lot and its exact quote price for `x,y`,
in maker sell and buy order. Otherwise use the GCD reduction below. All
divisions are integer divisions. The bounds on `k` apply in both cases.

```text
d = gcd(G, P)
x = G / d                 X delivered per lot
y = P / d                 Y paid per lot
k = min(G / x, P / y, T / x, S / y)

maker sends a = k × x     taker sends b = k × y
maker left    = (G − a, P − b)
taker left    = (S − b, T − a)
```

A zero divisor, zero lot component, zero lots or failed checked product
returns `None`. Continue to the next maker. Checked subtraction failure
rejects. There is no fractional transfer or rounding of one side to make
a trade fit. The planner visits each selected candidate at most once.

`crates/execution/src/fees_offer_planning.rs:1202-1236`, `crates/execution/src/fees_offer_planning.rs:1012-1039`, `crates/execution/src/fees_offer_planning.rs:1089-1114`.

| Execution invariant | Consequence |
| --- | --- |
| `bG = aP` | Each fill trades at the maker rate. A partial maker retains that rate because the remainder is `(G / x − k) × (x,y)`. |
| `bT₀ ≤ aS₀` | The taker receives any price improvement on this fill. Summing gives the same bound on the aggregate paid and received during entry. |
| `0 < a ≤ min(G,T)` and `0 < b ≤ min(P,S)` | Each decrease in locked inventory has an equal counterparty credit. No fractional dust accumulates and no unit is minted by division. |
| `gcd(G,P) = 1` | Only the whole maker quote fits. For example, 1,000 X for 997 Y cannot deliver 500 X. A worse but executable quote may fill first. |

These follow from the lot bounds and actual paired credits
(`crates/execution/src/fees_offer_planning.rs:1116-1131`).
Without a grid, a common factor permits more subdivisions at the
same reduced rate. It cannot subdivide a coprime lot. Even after #651,
executable depth can be smaller than displayed depth and a crossed book
can persist.

### Price improvement and the residual

The independent governance amendment `dex_limit_price_v1_activation_height`
takes effect at the earliest positive committed value. The value must be
strictly later than the amendment block. No genesis field or offer encoding
changes. With no amendment or below that height, replay uses the historical
subtraction rule on pairs without an active grid.
The node command `ratify-dex-limit-price-v1-activation-height` uses
`--height` for the execution height. Creating a proposal alone leaves
the rule inactive.

A governed grid always protects both limits. If the incoming signed lot
sells `s` for `t`, rest `min(floor(S/s), floor(T/t))` such lots after
crossing. Refund every unused sale atom beyond those lots. A sub-lot
remainder creates no object. This retains the signed price exactly.

Without a grid, after the last entry fill, let `S` be the unspent sell budget and `T` the
unmet target. At and above activation the planner computes

```text
resting sale R = min(S, floor(T × S₀ / T₀))
refund         = S − R
```

The product uses `u128`. Since `T ≤ T₀` and `T₀ > 0`, the quotient fits
in `u64`. The owner receives the refund in the sell asset before any
object reserve is taken. Only positive `R` and `T` rest. For example, buying
three atoms for two and obtaining two for one leaves one target atom
worth less than one sell atom. The owner gets the last sell atom back.

| A bid of 1,000 Y for 100 X buys 22 X for 198 Y | Historical replay | With protection |
| --- | --- | --- |
| Unspent budget and unmet target | 802 Y and 78 X | 802 Y and 78 X |
| Resting sale and immediate refund | 802 Y locked, zero returned | 780 Y locked, 22 Y returned |
| Later maker sale for 39 X | 401 Y, above the 10 Y/X limit | 390 Y, at the limit |

Each improved fill increases `S × T₀ − T × S₀` by `aS₀ − bT₀`.
Historically, that surplus became part of the next quote. Rescaling once
after crossing gives `R × T₀ ≤ T × S₀`, matching the
[XRPL example](https://xrpl.org/docs/concepts/tokens/decentralized-exchange)
when the rate is exactly representable. Otherwise the owner sells slightly
less for the same target. A maker fill and any positive remainder are both
integer multiples of the same reduced lot, so both inherit the inequality.

An older open offer that violates the inequality stays on the ledger and
is excluded before the 128-candidate window. Its owner can cancel to recover
inventory and reserve, then submit a new order. Activation itself performs
no migration. Raw book reads can still display the old offer.

See [matching and residual sizing](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/execution/src/fees_offer_planning.rs#L962-L1084)
(`plan_offer_matches`), the [maker check](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/execution/src/fees_offer_planning.rs#L1217-L1268),
[refund and posting](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/execution/src/fees_offer_planning.rs#L780-L857), the [governance accessor](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/types/src/shielded_bridge_governance.rs#L2080-L2082)
and [node activation and replay](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/node/src/execution_actions.rs#L915-L1042).

## 5. Settlement and lifecycle

| Result | State transition | Receipt code and ID |
| --- | --- | --- |
| No fills, both remainders positive | Store a funded open offer | `accepted`, new ID |
| Fills, positive resting sale and target | Store the funded sale and target, take the reserve | `partially_filled`, new ID |
| Fills, zero resting sale or target | Refund all unused inventory, omit the object and reserve. A rounded-away sale can leave an unmet target. | `filled`, no offer ID |
| Maker reaches zero on either side | Zero both fields, mark `filled`, refund and clear its reserve | Terminal maker state in the fill |
| Owner cancel | Refund remaining inventory and reserve, mark `canceled` | `accepted`, canceled ID |
| Successful explicit prune | Cancel and refund every listed object | `accepted`, first listed ID only |

A funded one-atom remainder is valid only without a grid. An integer skip leaves the maker open. The type allows `unfunded`, but these paths do not emit an
`offer_unfunded` receipt.

`crates/execution/src/fees_offer_planning.rs:773-882`, `crates/execution/src/fees_offer_planning.rs:911-942`, `crates/execution/src/fees_offer_planning.rs:1051-1053`,
`crates/execution/src/fees_offer_planning.rs:1107-1178`.

**Expiry.** Reject a create when `expiration_height != 0` and
`expiration_height <= H`. Exclude expired makers **before** window selection.
Expiry alone leaves the open record, lock and reserve intact. The owner may
cancel it. Once the asset gate is active, any valid pruner can remove it. Explicit
pruning validates the whole list before mutation and rejects a still-eligible
unexpired offer. Inline cancellation only reaches unexpired candidates.

`crates/execution/src/fees_offer_planning.rs:647-652`, `crates/execution/src/fees_offer_planning.rs:966-972`, `crates/execution/src/fees_offer_planning.rs:508-515`,
`crates/execution/src/fees_offer_planning.rs:839-942`, `crates/execution/src/fees_offer_planning.rs:1182-1184`.

**Refunds.** Legacy cancellation leaves the historical amounts on the canceled
record and clears the reserve. Ordinary issued refunds require an existing line
and sufficient limit after other reservations. Gated cancellation zeros both
amounts. Its self-refund bypasses transfer eligibility, can restore a missing
line with `authorized=false` and can raise the limit to cover the refund and
other reservations. This exception applies to unlocking, never to a fill.

`crates/execution/src/fees_offer_planning.rs:555-628`, `crates/execution/src/fees_offer_planning.rs:862-876`, `crates/execution/src/issued_asset_ledger_helpers.rs:1207-1266`,
`crates/execution/src/issued_asset_ledger_helpers.rs:313-319`, `crates/execution/src/issued_asset_ledger_helpers.rs:947-984`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1088-1098`.

**Other custody changes.** An issuer with clawback enabled can target listed
open sales of the specified holder and asset under the extended clawback
rules. Drawing from a lock cancels the offer, refunds the PFT reserve and
credits any unused issued remainder.
This is separate from matching
(`crates/execution/src/issued_asset_ledger_helpers.rs:336-345`, `crates/execution/src/nft_escrow_asset_execution.rs:2303-2374`,
`crates/execution/src/nft_escrow_asset_execution.rs:2407-2478`).

For each fill leg the B23 facility hook moves inventory between wallets on
the unique opted-in route for that asset and validates the route. No matching
route means no action. Multiple matches reject. This accounting happens after
sizing and supplies no other price or liquidity
(`crates/execution/src/fees_offer_planning.rs:1116-1131`, `crates/execution/src/b23_facility.rs:44-62`, `crates/execution/src/b23_facility.rs:107-124`).

## 6. Fee quote, admission and final execution

### Fee calculation

| Component | PFT atoms |
| --- | --- |
| Base | `max(1, ceil(tx_id_preimage_bytes.len() / 512)) + verification` |
| Verification | Ordinary 0, successor 128. Root business adds 128 plus 0 for no approval, 128 for a successor-length approval, or 1 for any other approval. |
| Match | One per **estimated fill**, including a partial maker. Skips never incur this fee directly. |
| Expansion | 10 if a residual is predicted and ordinary ID computation succeeds with no such object, otherwise 0. |
| Minimum | Saturating sum of base, match and expansion. Cancel and prune have only the base component. |

The source burns the entire signed fee on success. No fee is charged to the
resting maker at fill. There is no receipt-byte surcharge, notional spread
or priority tier. The refundable object reserve is separate from expansion.

`crates/execution/src/entrypoints.rs:139-152`, `crates/execution/src/entrypoints.rs:2962-2976`, `crates/execution/src/fees_offer_planning.rs:1-3`,
`crates/execution/src/fees_offer_planning.rs:383-461`, `crates/types/src/root_accounts.rs:54-78`.

The compatibility-aware estimator uses the effective pair grid, cross budget,
maker limit filter and residual rounding. It passes `gate_active=false`
for the independent asset eligibility check. It counts `plan.fills.len()` even under legacy counting.
A planning error defaults to zero fills and a predicted residual. The
expansion check uses the ordinary ID even where execution derives a root
intent ID. Helpers without compatibility information pass no activation height
(`crates/execution/src/fees_offer_planning.rs:405-506`).

For example, a single matching maker with a newly frozen issued line can
look like a complete fill to the estimator. Gated execution can cancel that
maker and post the taker's entire order. The minimum still includes one
estimated fill and no expansion, but posting now requires the 10-atom
reserve. A quote cannot establish affordability or guarantee execution
(`crates/execution/src/fees_offer_planning.rs:430-451`, `crates/execution/src/fees_offer_planning.rs:764-778`).

### Which ledger is used?

1. **Quote.** `offer_fee_quote` validates the operation, chooses an explicit
   positive sequence or the next pending sender sequence, and uses the
   next-height checkpoint through pending offers. It iterates a synthetic
   signed envelope until the fee covers its own weight. The placeholder uses
   the default non-root scheme with neither intent nor root witness. The
   balance projection subtracts the full native sale and predicted reserve.
   A differently signed envelope can have a different minimum.
   `crates/node/src/lifecycle_queries.rs:3924-4058`, `crates/node/src/storage_commit.rs:1217-1249`.
2. **Admission.** Limit signed JSON to 128 KiB. Validate the envelope and
   domain, enforce pool limits and reject duplicate IDs or pending signer
   sequences. Reuse or replay the pending families through `Offers`, including
   other senders' fills, locks and cancellations. A stale entry can fail the
   checkpoint. Precheck signer and fee, then run the compatibility-aware
   executor on a clone at the next height. Append only after acceptance and
   the state-growth check. Refusal burns nothing.
   `crates/node/src/lifecycle_queries.rs:15-16`, `crates/node/src/mempool_proposals.rs:199-211`, `crates/node/src/mempool_proposals.rs:1412-1507`,
   `crates/node/src/mempool_proposals.rs:2063-2090`, `crates/node/src/mempool_pending_view.rs:433-509`, `crates/node/src/mempool_pending_view.rs:817-832`.
3. **Batch selection.** The local builder sorts each sender's offers by
   sequence within that sender's slots, re-executes candidates and can defer
   them for sender, transaction-count or byte constraints. Admission buys
   neither a position nor a reservation in finalized state.
   `crates/node/src/mempool_proposals.rs:3691-3741`, `crates/node/src/mempool_proposals.rs:3890-3897`, `crates/node/src/mempool_proposals.rs:4233-4242`,
   `crates/node/src/mempool_proposals.rs:4693-4736`.
4. **Block and replay.** Use the actual block height, prior state and
   governance. The transparent input vector ends with offers in batch order.
   Under the root profile a stable phase sort places key replacements
   and qualifying guard edits first, root business offers in phase 1 and
   ordinary offers in phase 2. Preserve
   order within a phase. A root offer can therefore precede an earlier
   ordinary offer. Reproduce that order when auditing fills.
   `crates/node/src/execution_actions.rs:186-222`, `crates/node/src/execution_actions.rs:332-362`, `crates/node/src/execution_actions.rs:428-489`,
   `crates/node/src/execution_actions.rs:1115-1147`, `crates/node/src/execution_actions.rs:1296-1312`.

**Finality preview.** The [preview handler](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/node/src/b23_facility_queries.rs#L300-L339)
passes the same governance settings to pending replay and candidate execution.
A preview rejection can return RPC success with `confirmed=false`, mode
`mempool-admission-preview` and no block. A passing preview still goes through
normal admission and a certified round
(`crates/node/src/b23_facility_offer_rpc.rs:63-100`, `crates/node/src/b23_facility_offer_rpc.rs:127-146`).

### Rejections and fee claims

These are execution codes. Malformed JSON and local pool errors can fail
before a receipt exists. The first failing check determines the code.

| Condition | Representative codes | Source |
| --- | --- | --- |
| Malformed fields, tag or signer relation | `bad_offer_transaction_envelope`, `offer_prune_batch_limit_exceeded` | `crates/execution/src/entrypoints.rs:2739-2750` |
| Domain, signer or counter | `wrong_chain`, `wrong_genesis`, `wrong_protocol_version`, `wrong_address_namespace`, `signature_algorithm_mismatch`, `missing_sender`, `bad_sequence`, `sequence_overflow` | `crates/execution/src/entrypoints.rs:2752-2849` |
| Governed grid | `offer_invalid_lot`, `offer_invalid_tick` | `crates/types/src/dex_grid.rs` |
| Fee or native balance | `fee_too_low`, `insufficient_funds`, `below_account_reserve`, `insufficient_reserve` | `crates/execution/src/entrypoints.rs:2851-2889`, `crates/execution/src/issued_asset_ledger_helpers.rs:1108-1130` |
| Create and identity | `offer_expired`, `bad_offer_id`, `duplicate_offer` | `crates/execution/src/fees_offer_planning.rs:647-664` |
| Issued participation or funding | `missing_asset`, `unsupported_issuer_offer`, `missing_trustline`, `insufficient_issued_balance` | `crates/execution/src/issued_asset_ledger_helpers.rs:1177-1202` |
| Ordinary line checks | `trustline_limit_exceeded`, `missing_issuer_authorization`, `frozen_trustline` | `crates/execution/src/issued_asset_ledger_helpers.rs:1369-1418` |
| Earlier asset gate | `trustline_frozen`, `asset_gate_sender_ineligible`, `asset_gate_recipient_ineligible`, `recipient_refuses_unsolicited_assets` | `crates/execution/src/issued_asset_ledger_helpers.rs:347-475` |
| Cancel or prune | `missing_offer`, `offer_owner_mismatch`, `offer_not_open`, `asset_gate_not_active`, `offer_still_eligible` | `crates/execution/src/fees_offer_planning.rs:846-932` |
| Settlement or validation | `offer_fill_underflow`, `balance_overflow`, `issued_balance_overflow`, `invalid_offer_state`, `invalid_asset_state` | `crates/execution/src/fees_offer_planning.rs:1089-1106`, `crates/execution/src/issued_asset_ledger_helpers.rs:1277-1330`, `crates/execution/src/entrypoints.rs:2941-2960` |

Certified transparent execution separately calls `claim_rejected_offer_transaction_fee`.
From the governed rejection-fee height, a claimable failure can burn the signed
fee and consume sequence while leaving the trade rejected. The claim rechecks
intent, guards, domain, signature, authority, sequence, minimum fee and reserve.
The code gains `tec_`. In particular, `offer_expired` is absent from the
exclusion list even though `swap_expired` is present. Check `accepted`,
`fee_burned` and the final code before resubmitting.

`crates/node/src/execution_actions.rs:621-637`, `crates/node/src/execution_actions.rs:898-907`, `crates/execution/src/nft_escrow_asset_execution.rs:1465-1468`,
`crates/execution/src/rejected_fee_claim.rs:30-50`, `crates/execution/src/rejected_fee_claim.rs:101-109`, `crates/execution/src/rejected_fee_claim.rs:123-204`,
`crates/execution/src/rejected_fee_claim.rs:220-251`, `crates/execution/src/rejected_fee_claim.rs:569-623`, `crates/types/src/transactions_mempool_receipts.rs:6940`.

## 7. Reads and reconciliation

PR #683 (`247b96904`) added **`account_offers` and `offer_info`** to the
wallet proxy's public read list. Replica routing and anonymous access are
separate decisions. The node HTTP read-only list is broader.

| Method and parameters | Wallet proxy public read | Replica list | Result |
| --- | --- | --- | --- |
| `offer_info(offer_id)` | Yes | Yes | `found` and optional offer, including terminal records |
| `account_offers(account, state?, limit?)` | Yes | Yes | All states unless filtered, ascending height, owner sequence and ID |
| `book_offers(taker_gets_asset_id, taker_pays_asset_id, limit?)` | No | Yes | Open directional offers in price and tie order |
| `offer_fee_quote(source, operation_json, sequence?)` | Yes | No | Fee components, predicted fills, residual, reserve and projected balances |
| `account_tx` | Yes | Yes | Account activity including maker rows |
| `tx` | No | Yes | Finality report with receipt and receipt index |

`wallet-proxy/server.js:413-469`, `wallet-proxy/server.js:2012-2041`, `wallet-proxy/rpc-routing.js:1670-1677`, `crates/node/src/rpc_http_edge.rs:18-114`,
`crates/node/src/lifecycle_queries.rs:5840-5936`, `crates/node/src/lifecycle_queries.rs:6252-6265`, `crates/node/src/lifecycle_queries.rs:4065-4095`,
`crates/node/src/rpc_dispatch.rs:3465-3478`, `crates/node/src/rpc_dispatch.rs:1744-1752`.

Both offer lists default to 512 and accept 1–512. Inspect `truncated`.
In `crates/node/src/lifecycle_queries.rs`, `book_offers` calls
`OfferRows::book(gets, pays, 0)` and takes up to one more than the limit
to detect truncation. At height zero every positive expiry passes. Execution
passes its actual height to the same iterator. An offer expiring at 50 can
therefore appear in a read while execution at 50 skips it. The display can also include
ineligible records and legacy off-grid quotes. Neither list simulates lot sizing
(`crates/node/src/block_finality.rs:6342-6363`, `crates/node/src/lifecycle_queries.rs:15`, `crates/node/src/lifecycle_queries.rs:5857-5934`).

`mempool_submit_signed_offer_transaction` and
`mempool_submit_signed_offer_transaction_finality` take
`signed_offer_transaction_json` and require proxy authentication.
Python exposes the reads and wallet helpers `create_offer` (explicit
`max_fee_atoms`) and `cancel_offer`
(`crates/node/src/rpc_dispatch.rs:3666-3679`, `crates/node/src/b23_facility_offer_rpc.rs:16-41`, `python/postfiat_rpc/client.py:652-675`, `python/postfiat_rpc/client.py:765-816`,
`python/postfiat_rpc/wallet.py:3408-3444`, `python/postfiat_rpc/wallet.py:3477-3504`).

### Reconstruct a trade

Use the confirmed transaction's receipt. An absent `offer_fills` means an
empty vector. Each zero-based `fill_index` identifies the maker ID and owner,
taker, both sent asset IDs and amounts, both maker remainders and optional
terminal state. Sum `taker_sends_amount` and `maker_sends_amount` separately.
Subtract them from the submitted budget and target to recover `S,T`.
Apply the [height-specific residual rule](#price-improvement-and-the-residual)
to separate locked inventory from the refund. A later `offer_info` may already reflect further fills.

`crates/types/src/transactions_mempool_receipts.rs:6945-6971`, `crates/types/src/transactions_mempool_receipts.rs:6988-7002`, `crates/execution/src/fees_offer_planning.rs:1165-1178`,
`crates/node/src/node_types.rs:4072-4095`.

The `offer_taker` history row carries the submitted sale quantity, declared
fee and computed ID even if no object rested. Its asset ID prefers the issued
sell side, falling back to the issued buy side for a PFT sale. Do not infer
the trade price from that row. Each `offer_maker` row carries
the same transaction ID and transaction index, maker ID, counterparty offer
ID, fill index and maker sale quantity with fee and sequence zero. The
cancel role is `offer_cancel`. Prune records the pruner and first ID.
Use the receipt for both legs and the actual charge. History rows attached
to `tx` depend on archive availability and are outside the proof ID.

`crates/node/src/block_finality.rs:2596-2678`, `crates/node/src/block_finality.rs:2680-2761`, `crates/types/src/core_chain.rs:284-286`, `crates/node/src/node_types.rs:4089-4095`.

## 8. Bilateral settlement and price discovery

`atomic_settlement_template` builds two reciprocal escrow creates, one PFT
leg and one issued leg. Owners differ, amounts and sequences are positive,
and both legs share a nonempty condition, `finish_after` and a positive
`cancel_after` later than any nonzero finish height. The node quotes each
escrow separately and returns settlement, condition and escrow identifiers.
The Python helper submits both creates, waits for both escrows to open, then
submits separate finishes. The template itself neither locks funds nor
guarantees that all four transactions commit together.

`crates/types/src/market_nav_asset_types.rs:2188-2234`, `crates/types/src/market_nav_asset_types.rs:2245-2295`, `crates/node/src/lifecycle_queries.rs:4123-4204`,
`python/postfiat_rpc/wallet.py:2804-2867`.

A separate `SignedAtomicSwapTransaction` handles two reciprocal
holder-to-holder payments in distinct issued assets. It checks activation, pause, expiry, both authorizations,
fees and market binding. It commits both legs on one validated ledger clone
and reports `atomic_swap_legs`. Neither bilateral path queries makers,
consumes cross budget or produces book fills. They compete for spendable
balances. Open escrows also consume the issued capacity in section 3.

`crates/types/src/transactions_mempool_receipts.rs:5420-5434`, `crates/execution/src/entrypoints.rs:1694-1707`, `crates/execution/src/entrypoints.rs:1749-1785`, `crates/execution/src/entrypoints.rs:1816-1912`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1875-1925`.

For volume analysis count each book fill once, excluding bilateral legs.
[Zhu (2014)](https://www.mit.edu/~zhuh/Zhu_darkpool_RFS.pdf) studies trader
selection and execution risk across lit and dark venues. A negotiated pair
of escrows has no hidden matching queue. A shift to bilateral settlement
could change the mix of informed flow and displayed depth. Settlement
code alone cannot predict the effect on spreads or price discovery. Escrow
and swap fees follow their own schedules without matching-fee parity
(`crates/execution/src/fees_offer_planning.rs:250-334`).

## 9. Market design and ordering policy

The institutional rationale is auditable custody and reproducible settlement.
Validators agree on the block. Where consensus V2 is active, the verifier
requires a certificate with a precommit quorum artifact
(`crates/node/src/consensus_v2_finality.rs:681-703`).
That agreement establishes no fact about which order arrived first.

| Reference | V1 decision and cost |
| --- | --- |
| [XRPL funding and trust](https://xrpl.org/docs/concepts/tokens/decentralized-exchange/offers) | Lock the full sale so one balance cannot back overlapping quotes. Require existing lines and respect limits so a trade cannot silently expand an institution's exposure. This ties up capital and needs onboarding. |
| [XRPL permissioned books](https://xrpl.org/docs/concepts/tokens/decentralized-exchange/permissioned-dexes) | Enforce issuer policy per asset. Reuse each issuer's holder controls across pairs. Validator membership and edge authentication give no book-wide counterparty guarantee. |
| [XRPL expiration](https://xrpl.org/docs/concepts/tokens/decentralized-exchange/offers#offer-expiration) | Use ledger height instead of the previous ledger's close time. Replay needs only a height, while elapsed lifetime varies with block production. |
| [XRPL DEX](https://xrpl.org/docs/concepts/tokens/decentralized-exchange) | Exact maker lots make conservation checkable in atoms. They can bypass the best price. The limit-price amendment refunds the surplus and rounds the standing sale down. |
| [XRPL AMMs](https://xrpl.org/docs/concepts/tokens/decentralized-exchange/automated-market-makers) | A pure lit CLOB gives each fill a maker and a reconstructible price. It forgoes pooled depth and exposes standing inventory. There is no dark pool or shielded order flow. |
| [Gould et al., *Limit Order Books*, pp. 2, 7](https://arxiv.org/pdf/1012.0349) | Use rational quotes and maker-specific lots. Height and deterministic tie breakers avoid local clocks but give weaker time priority than an arrival FIFO. Governed pairs require whole lots and tick-aligned prices. |
| [McMenamin et al., *FairTraDEX*, pp. 1, 8](https://arxiv.org/pdf/2202.06384) | Execute sequentially at maker rates without an auction or commit-reveal delay. The block has no uniform clearing price, pro-rata marginal allocation or corresponding protection against value extraction. |

[DEX-003](xrpl-dex-order-fairness-policy.md) prohibits paid priority and
profit-driven reordering. It calls for a local admission index and FIFO
subject to validity and sequence, and requires writes to stay disabled
across multiple edges without a deterministic merge rule. These are operator
constraints. A proposer can influence inclusion and order, edges can observe
flow, and latency matters. V1 makes no claim of proposer neutrality, equal
access, front-running, sandwich or back-running resistance.

`docs/specs/xrpl-dex-order-fairness-policy.md:13-45`, `docs/specs/xrpl-dex-order-fairness-policy.md:64-90`, `docs/specs/xrpl-dex-order-fairness-policy.md:127-146`.

### Post-Testnet-1 gaps

The IDs below are local references for open design questions. They imply
neither scheduled work nor activation. None is a V1 execution option. See the
[operation schema](#2-signed-transactions), [candidate filter](#select-the-opposing-book)
and [fee and execution paths](#6-fee-quote-admission-and-final-execution).

| ID | Absent capability | Consequence for an integrator |
| --- | --- | --- |
| DEX-G01 | Conservative fractional-lot rounding | Size against exact lots. Rounding would need a rule for which party bears each indivisible atom. |
| DEX-G02 | Issuer-selected grids | Governance sets [pair grids](#governed-pair-grid). Unconfigured markets still allow one-atom orders. Valid orders can exhaust the window. |
| DEX-G03 | [Atomic cancel-and-replace](https://xrpl.org/docs/references/protocol/transactions/types/offercreate) | Separate cancel and create each require a fee and sequence. Cancel first risks a gap, create first needs spare inventory. |
| DEX-G04 | PFT auto-bridging | Direct pairs avoid two-leg execution dependencies. Better synthetic prices and pooled liquidity can be missed. |
| DEX-G05 | Cross-currency payments consuming offers | Payments transfer the specified asset directly. Trading and paying require separate operations. `crates/execution/src/entrypoints.rs:958-981`, `crates/execution/src/issued_asset_ledger_helpers.rs:784-808` |
| DEX-G06 | XRPL-style unpredictable ordering or concealed submission | Deterministic ordering simplifies pending simulation but leaves order flow visible to the edge. Reordering or hiding orders would change admission assumptions or disclosure timing. |

The remaining capabilities listed above are **SPEC ONLY / NOT YET IMPLEMENTED**. The same applies to immediate-or-cancel and fill-or-kill instructions on this path. Neither a separate cancellation nor a later read can retroactively impose either condition on an entry fill. See `apply_offer_operation` in `crates/execution/src/fees_offer_planning.rs`.

### When the book can remain crossed

[Garg and Sarswat, §3](https://arxiv.org/pdf/2210.05447) test whether a
matching step leaves any compatible pair. Consider a governed pair with
LOT 10 and TICK 2. Assume funding, eligibility and reserves all pass.
Put 65 asks of 10 base for 20 quote on the book. Submit a bid offering
1,300 quote for 650 base. The first 64 makers receive 1,280 quote in
total. The bid receives 640 base and rests 20 quote for 10 base opposite
the untouched 65th ask. Both orders are valid, at the same price, and
fully compatible. No rounding, expiration or off-grid price caused the stop.

This counterexample separates conservation from a positive spread. Even
with all three amendments active, the planner bounds work per create and
does not continuously clear resting pairs. A client reconciling a crossed
display must also check expiry, the active grid, exact lot size and holder
eligibility (§7). A quote alone cannot identify which bound stopped a fill.

## 10. Formal proof boundary

The `4c467cf3f` tree contains **no `formal/lean/dex-orderbook` package**.
Check with `git ls-tree -r 4c467cf3f -- formal/lean/dex-orderbook`.
The relevant Lean 4 results concern the NAVCoin route inventory hook. They
are conditional on a valid starting state and successful model transitions.

| Evidence | Exact scope |
| --- | --- |
| `NavcoinVault.b23FacilityTransferOfferInventory_preserves_valid` | A modeled wallet debit and credit preserve `RouteState.Valid`, including the native inventory sum. `formal/lean/navcoin-vault/NavcoinVault/Transitions.lean:547-559`, `formal/lean/navcoin-vault/NavcoinVault/Transitions.lean:1265-1303`, `formal/lean/navcoin-vault/NavcoinVault/RouteState.lean:444-458` |
| `NavcoinVault.step_preserves_valid` and `NavcoinVault.steps_preserves_valid` | Extend preservation to one modeled route action and a finite successful trace. `formal/lean/navcoin-vault/NavcoinVault/Transitions.lean:1304-1343` |
| Outside the proof | The model uses `Nat` and differs on absent routes. No Rust refinement, GCD sizing, priority, residual, budget, trustline, fee or MEV theorem follows. `formal/lean/navcoin-vault/NavcoinVault/Transitions.lean:6-24` |

The index tests in `crates/types/src/offer_book.rs` compare the historical
sort before and after edits (`offer_book_matches_historical_sort_before_and_after_edits`)
and check that forks and reloads preserve canonical rows
(`offer_book_point_edits_and_reloads_preserve_canonical_rows_and_forks`).
`dex_grid_canonical_pair_exact_ticks_and_extreme_amounts` in `dex_grid.rs`
checks both directions, invalid increments and the `u64` boundary.

Section 4 derives the fill identities directly from the Rust operations. Rust regression cases cover
partial fills, conservation through cancel and rejection, gated pruning, maker
history and replay. They exercise specific histories.

`crates/execution/src/fee_replay_execution_tests.rs:701-817`, `crates/execution/src/train_a_regression_tests.rs:1002-1063`, `crates/node/src/tests/asset_nft_offer_tests.rs:3100-3185`.

## How to interpret a partial execution

Check every fill using the owner's side of the receipt. For an owner who
submitted `S₀` for `T₀`, verify `sent × T₀ ≤ received × S₀`. Use the
same inequality on any open remainder. A terminal `filled` code can include
a dust refund, so use the actual transfers to measure how much was acquired.

The [Rust regression tests](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/execution/src/fee_replay_execution_tests.rs#L495-L791)
reproduce the historical 401-for-39 fill and check the corrected sequence,
native and issued refunds, fee quotes, atom-sized residuals and `u64` bounds.
Run `cargo test -p postfiat-execution -- offer_limit_price offer_improved_entry`.
The [signed governance test](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/node/src/tests/governance_bft_quorum.rs#L215-L247)
checks activation in both execution paths and unchanged genesis. The
[preview test](https://github.com/postfiatorg/postfiatl1v2/blob/1756165991ef18d031ef99488cccaac04c480709/crates/node/src/tests/escrow_offer_quote_native_lock.rs#L697-L756)
checks that quote and preview agree when a dust residual disappears.

`offer_fee_estimate_with_compatibility` in `crates/execution/src/fees_offer_planning.rs`
provides a quote against a particular ledger. It cannot reserve a position in the scan
window. Treat quantity at the displayed best price and executable quantity as distinct,
especially when integer lots, eligibility or expiry remove candidates.

## Appendix: Academic Literature & Standards

1. [XRPL Decentralized Exchange Architecture](https://xrpl.org/docs/concepts/tokens/decentralized-exchange) — XRPL Foundation (2024).
2. [Limit Order Books](https://arxiv.org/pdf/1012.0349) — Martin D. Gould, Mason A. Porter, Stacy Williams, Mark McDonald, Daniel J. Fenn, Sam D. Howison (2013).
3. [The Design and Regulation of Exchanges: A Formal Approach](https://arxiv.org/pdf/2210.05447) — Mohit Garg, Suneel Sarswat (2022).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. A funded offer crosses available liquidity and can rest at its limit. | At activation the planner caps the standing sale at the submitted rate, returns surplus and skips unsafe historical quotes. | `crates/execution/src/fees_offer_planning.rs` · `plan_offer_matches`, `offer_create_has_residual` | Rounding can improve the owner’s rate or eliminate dust. Historical replay retains the old rule. |
| 2. Priority and lot granularity determine executable depth. | Open directional books preserve exact price and tie order. Governed pairs trade in whole base lots at integer ticks. | `crates/types/src/offer_book.rs` · `Priority` and `crates/types/src/dex_grid.rs` · `DexGrid::units` | Same-height sequence remains owner-local. Expired open keys can increase traversal. Valid orders can still fill the 128-candidate window. |
| 3. Each continuous auction step respects price-time priority, conserves orders and leaves no matchable pair (§3). | The planner crosses at resting rates, accounts for residuals and limits the candidate scan. | `crates/execution/src/fees_offer_planning.rs` · `plan_offer_matches` | The 64-fill cap alone can leave compatible orders (§9). Lot constraints can skip a better quote. Height and owner-local sequence cannot establish arrival order or prevent proposer reordering (§9). |
