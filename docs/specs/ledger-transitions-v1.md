# When can Post Fiat skip a ledger scan?

Moving seven units between two accounts changed two balances. On a synthetic ledger of 50,000 rows, Post Fiat spent 117 of 120 milliseconds checking the rows, including the 49,998 whose balances stayed put.

That looks like a reason to rewrite the payment handler. The [archive tells a more complicated story](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/benchmarks/ledger-engine/blocks.csv). Of 2,259 historical blocks, only 36 contained an `issued_payment`. Four of those also changed routing state. In the final 1,000 blocks, just 19 contained that payment type.

**Keep the current handler until we know how much time those payments cost across a whole replay.** The [archive counts](../../benchmarks/ledger-transitions/archive_mix.py) tell us how often the operation appeared. They tell us neither how often it changed only two balances nor how much time the validator spent checking them. A rare operation can still dominate execution.

Meanwhile, we can answer a narrower question. What must remain true for a program to check two balances safely, and how much work could that save?

## Cost on the signed path

A *trustline* is a ledger row that records an account’s balance and limit for an issued asset. After an issued payment the [asset validator](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/crates/types/src/market_nav_asset_types.rs#L4542-L4560) checks every trustline, even those for other assets.

We sent the same signed payment through the existing [Rust handler](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/crates/execution/src/entrypoints.rs#L1218-L1244) on one shared host. The sender’s balance fell from 100 to 93. The recipient’s rose from 98 to 105. We increased the number of other accounts and measured the handler and the scan inside it. Each time is the median of 20 trials after one warmup. Each share is the median of the per-payment percentages.

| Trustlines | Signed handler ms | Trustline loop ms | Loop share |
|---:|---:|---:|---:|
| 100 | 0.49 | 0.20 | 40.07% |
| 1,000 | 2.42 | 2.07 | 85.61% |
| 10,000 | 22.24 | 21.51 | 96.71% |
| 50,000 | 120.09 | 116.98 | 97.44% |

The [handler timer](../../benchmarks/ledger-transitions/loop/loop.csv) includes signature verification and the handler’s trial copy. It excludes signing, resetting the fixture, disk writes, consensus and networking. Two [separate](../../benchmarks/ledger-transitions/sample/signed.csv) [runs](../../benchmarks/ledger-transitions/repeat/signed.csv) put the broader checks of asset state and net asset values at 98.63% of handler time at 50,000 rows.

At 100 rows, even eliminating the scan would save less than half the time. At 50,000, eliminating just over half its cost could halve handler time. We have no evidence that either size is typical. The [December payment study](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/docs/status/payment-performance-gate-20261218.md) traced a separate network delay to signing messages for peers. Skipping scans would leave that cost intact.

## When unchanged rows can be skipped

The full trustline loop establishes four obligations.

| Obligation | Requirement for checking only two rows |
|---|---|
| Every row passes `row.validate()` | Validate both changed rows in original ledger order |
| Trustline identifiers are unique | Preserve all identifiers and membership |
| Every trustline references an existing asset | Preserve trustline asset identities and the asset table |
| Each trustline issuer matches its asset issuer | Preserve both issuer fields |

Suppose a previously valid ledger changes only `src.balance` and `dst.balance`. The unchanged rows retain their validation results. Uniqueness, asset references, and issuer agreement also remain true because none of their inputs changed. The two modified rows still require validation.

This is the frame rule behind incremental validation. Reuse a check if it passed before and the update cannot change any input that check reads. Checking the changed rows in ledger order matters because the first error is observable.

The valid-parent premise is essential. The [negative control](../../benchmarks/ledger-transitions/line_probe.rs) appends a duplicate of the debited row outside the selected slots. Both selected rows remain individually valid. The full scan rejects the duplicate identifier. Checking only touched rows would accept this invalid parent.

The existing `keyed-ledger` representation does not enforce the premise. Its [mutable slot operation](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/crates/types/src/keyed_ledger/tracked.rs#L298-L303) records that a slot was touched and returns mutable access to the entire row. The caller can change a balance, identifier, issuer, or asset through the same reference. An identity index helps locate rows. It does not prove which fields changed or that the parent satisfied the current validation rules.

A safe implementation would give one Rust function exclusive ownership of the validated ledger. It would accept two distinct row keys and expose only balance updates. A restore, raw write or change in the rules active at a block height would require full validation before reuse.

## What ten transfers saved

We tested the rule outside the handler with a one-instruction language. [`batch_probe.py`](../../benchmarks/ledger-transitions/batch_probe.py) compiles [`move.ledger`](../../benchmarks/ledger-transitions/move.ledger) into a Rust example.

```text
transfer src.balance dst.balance 7
```

The [harness](../../benchmarks/ledger-transitions/batch.rs) starts both versions by timing a copy and full asset validation. It applies ten distinct-slot transfers and ends with another full validation. Between those boundary checks, the reference arm runs the pinned trustline loop after every transfer. The generated Rust checks only the two changed rows. Both versions use checked arithmetic. The generated function also requires distinct slots for the same asset, a positive remaining balance to avoid removing an empty row, and a credit that fits the existing limit.

We chose ten transfers to make the effect of reusing the initial validation easy to see. This models a period of exclusive access between two audits. It makes no assumption about block size.

Count the scans. With k transfers the reference does k + 2 and the generated version does two. If scans dominate, the expected time saving is k / (k + 2). With one transfer that predicts 33%. With ten it predicts 83%. The table shows median batch times and the reduction calculated from those medians.

| Trustlines | First reference ms | Generated ms | First reduction | Repeat reference ms | Repeat generated ms | Repeat reduction |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 2.0835 | 0.4134 | 80.2% | 2.1897 | 0.4282 | 80.4% |
| 1,000 | 24.6457 | 4.2425 | 82.8% | 25.5381 | 4.3517 | 83.0% |
| 10,000 | 273.8344 | 46.3657 | 83.1% | 279.4819 | 46.1008 | 83.5% |
| 50,000 | 1502.9488 | 255.7593 | 83.0% | 1551.8725 | 256.9871 | 83.4% |

The [first run](../../benchmarks/ledger-transitions/batch/batch.csv) and [repeat](../../benchmarks/ledger-transitions/batch-repeat/batch.csv) contain 96 paired measurements in total. Each run used one warmup and 12 measured pairs at each size. Execution order alternated. No final-state differences occurred.

The fixture covers one successful arithmetic case. It compares final ledgers, not intermediate errors. It has no admission checks, permissions, signatures, fees, rollback, persistence, or block execution. The result measures the number of scans avoided. It demonstrates no advantage for a translator over a hand-written Rust function.

The 83% result therefore depends on how long the program can hold exclusive access. If other edits keep forcing full validation, the gain shrinks. Neither the signed handler nor a block has been accelerated in this experiment.

Check timing is order-sensitive. With identical keys at 50,000 rows, [`order_probe.py`](../../benchmarks/ledger-transitions/order_probe.py) measured the two-row check at 5.193 microseconds before a full scan and 105.994 microseconds after it. All 20 matched pairs were slower after the scan. Cache eviction, allocation, and scheduling are unresolved explanations. A performance candidate must therefore be measured in fresh processes with balanced ordering. It must perform well in both orders.

## Decision

**First measure demand.** Replay the 1,000 consecutive complete blocks ending at a published archive tip under the rules active at each height. Record trustline counts, eligible payments, rejections, reasons for fallback and the share of execution time spent in eligible scans. Defer if the archive or timing is incomplete.

We propose a minimum saving of five seconds per hundred seconds of replay to justify maintaining a second path. Budget half of the eligible scan time for replacement work. That puts the threshold for starting at 10% of execution time. In the historical tail, even if all 19 payment blocks qualified, their eligible scans alone would have to account for a tenth of the time.

**Then test one shared Rust function.** Differential replay must compare acceptance, first error, canonical ledger bytes, roots, fees, sequences, receipts, and ordered events after every request and block. Include invalid parents, aliases, overflow, changed identifiers, expired permissions, insufficient balance, and recipient-limit failures. Any difference rejects the fast path. Stage both writes, check both rows, then commit together. On failure discard the trial and invoke the original handler from the unchanged parent. Include a stream of failed requests to measure the expense of doing both.

Time full replay separately from these checks, from snapshot load through final root. Run 12 fresh process pairs with identical build settings. Randomize which version runs first, six times each. Compute the time saving for each pair as one minus candidate time divided by reference time. Bootstrap the mean of these savings over whole pairs with 10,000 resamples and seed 7919. Require the 2.5th percentile to reach 5% on replay and −10% on the rejection stream. Require both order groups’ means to meet those floors too.

**Finally test whether a language would help.** Add a recipient balance cap activated at a specified height and apply it to ordinary and memo-bearing issued payments. If one Rust API expresses the rule once and stale callers fail to compile or fall back safely, keep Rust. Otherwise try generating both callers. Require one policy definition, rejection of stale validation plans, no caller-specific branches in the generator and the same correctness and performance gates.

The [sample translator](../../benchmarks/ledger-transitions/batch_probe.py) already refuses an identifier write and stops if the pinned loop text changes. It cannot detect a change inside a helper the loop calls. That is the main gap between the demonstration and the design below.

## Appendix

### Proposed payment declaration

```text
transition move_existing<A>
  inputs src Line<A>, dst Line<A>, amount Units<A>
  requires sealed PaymentEligibility<A>
  writes src.balance, dst.balance
  effect src.balance decreases by amount
  effect dst.balance increases by amount
  fallback existing Rust payment handler
```

The parameter A binds both rows and the amount to one asset. Only the Rust handler could issue the proposed permission, after authorization. It binds the exact ledger revision, active rules, asset, two distinct keys and amount. A successful update expires it. Raising the recipient’s limit, creating or removing a row, or routing through a third account requires the original handler.

Unlike an [optional access list](https://eips.ethereum.org/EIPS/eip-2930), the declared writes must be exhaustive. Infer writes from the assignments, require an exact match and reject unknown effects. If a programmer adds `dst.trustline_id` to both the assignments and the declaration, the uniqueness argument breaks. Compilation must still fail.

For each reused check, pin the reviewed fields it reads and all validation sources it depends on, including called helpers. A source change requires independent review before regeneration. Emit native Rust with checked arithmetic and atomic assignments from one snapshot.

### A counterexample from token ownership

```text
transition change_owner
  inputs token Nft, buyer Account
  requires sealed TransferEligibility
  writes token.owner
  effect owner changes to buyer
  fallback existing Rust transfer handler
```

This proposed example concerns a non-fungible token. It has not been run. A row-local owner change may reuse unchanged checks only inside the pinned `validate_nft_state` implementation. An ownership index makes the edit non-local because changing the owner also changes index membership. Cross-store membership, reserves, and external bookkeeping remain the caller’s responsibility.

The [Lean example](../../benchmarks/ledger-transitions/Effect.lean) proves abstract one-row and two-row rules under the valid-parent and unchanged-structure assumptions. Connecting those assumptions to Rust remains open.

### Reproduction and references

Run the isolated batch experiment from the repository root.

```sh
python3 benchmarks/ledger-transitions/batch_probe.py --run /tmp/ledger-batch-01
```

The signed and isolated commands, environment records, raw files, and caveats are in [`benchmarks/ledger-transitions/README.md`](../../benchmarks/ledger-transitions/README.md).

- [Rootbit 2.2 comparison methodology](https://github.com/SrMessiSOL/rootbit/blob/v2.2.0/compare/README.md) motivated comparing implementations on identical inputs. Its compute-unit results do not predict Post Fiat latency.
- [Keyed ledger experiment](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/benchmarks/ledger-engine/README.md) documents the existing indexed-storage work.
- [EIP-2930 optional access lists](https://eips.ethereum.org/EIPS/eip-2930) describe which accesses a caller expects.
- [Payment gate report](https://github.com/postfiatorg/postfiatl1v2/blob/78a043b6970813dc95d2fddc7556e5e291b92f8c/docs/status/payment-performance-gate-20261218.md) records the separate peer-signing bottleneck.
