# Fee schedule v1 · provisional measurements

**Reset on hold.** These are local verification and application costs on
`2449b304b`. The scored 15 December proposal (§§3.3, 3.4 and 4.3) supplies
the comparison constants. The [r12 runbook](../../ops/testnet-1/r12-fee-v1-reset-runbook.md)
still requires the rest of T-13 (six other SP1 operations, dual-proof egress
and FastSwap at the larger quorum), conformance, replay and full-block soak.

**Calibrated in `fee-schedule-v1`.** The [specification](../specs/fee-schedule-v1.md) uses
all four measured families (13 fixtures, 520 timed samples). FastPay now
charges 16 atoms per vote. Native Orchard charges the greater of 6,000
atoms per action and 14,000 per bundle, and the greater of 125 units per
action and 325 per bundle. AssetOrchard charges 42,000 atoms and 1,050
units per proof, or 84,000 and 2,100 for private primary. Internal PQ
Binius retains 4,500 atoms and 250 units at the minimum multiplier.

## Verification and apply

[Raw samples](../../benchmarks/fee-sizing/provisional-shapes-20261215.jsonl)
include both sorted timing series. Floors are in atoms. The two proposal columns
model §4.2 with the fixture JSON length, fixed §3.4 state, pruning on,
no new accounts and the minimum PQ multiplier. Both are projections on old
payloads. The original proposal and measured baseline remain for comparison.

| Fixture | Payload B | State Δ B | CPU p50 / p95 ms | Clock p50 / p95 ms | Baseline floor | Original proposal | Calibrated v1 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Plain transfer | 11,022 | -1 | 0.230736 / 0.244006 | 0.225860 / 0.239060 | 22 | 22 | 22 |
| Legacy cert 5/6 | 48,577 | +49,436 | 1.474923 / 1.497787 | 1.469311 / 1.492616 | 35 | 191 | 221 |
| Legacy unwrap 5/6 | 44,696 | +41,600 | 1.334212 / 1.403936 | 1.329091 / 1.396963 | 28 | 184 | 214 |
| Active cert 5/6 | 66,973 | +67,832 | 2.404498 / 2.521864 | 2.399181 / 2.516107 | 38 | 227 | 257 |
| Active unwrap 5/6 | 61,836 | +57,269 | 2.168604 / 2.223166 | 2.163095 / 2.217808 | 28 | 217 | 247 |
| Active cert 17/25 | 178,635 | +179,494 | 6.680604 / 6.720884 | 6.674737 / 6.715158 | 38 | 565 | 667 |
| Active unwrap 17/25 | 173,498 | +168,931 | 6.286252 / 6.311700 | 6.280303 / 6.306101 | 28 | 555 | 657 |
| Native 1 | 12,452 | +2,290 | 100.721090 / 114.322839 | 26.295179 / 29.959035 | 0 | 6,033 | 14,033 |
| Native 2 | 18,929 | +4,010 | 108.822574 / 144.310237 | 32.027247 / 39.440535 | 0 | 12,053 | 14,053 |
| Native 8 | 57,791 | +13,996 | 226.117622 / 257.006787 | 61.821404 / 66.790945 | 0 | 48,177 | 48,177 |
| PQ internal | 199,455 | +5,697 | 22.377836 / 22.956465 | 22.371813 / 22.950004 | 1 | 4,898 | 4,898 |
| Private issue | 35,167 | +3,487 | 749.187248 / 857.816479 | 149.613094 / 187.628175 | 0 | 76,085 | 84,085 |
| Private redeem | 35,159 | +2,777 | 774.542416 / 876.249625 | 161.860456 / 195.428207 | 0 | 76,085 | 84,085 |

## Findings against the original proposal

**FastPay exceeded both estimates.** The [v3 fixtures](../../crates/execution/src/empirical_fastpay_tests.rs)
use one input, one output for transfer and none for unwrap. The legacy
control uses ML-DSA-65 votes. Both active profiles use ML-DSA-87 votes,
compact recovery and pruning from height 1. At height 105 the signed fee
is 100 atoms. Δ is immediate growth before later pruning. Both 17-vote
deltas far exceed the fixed unpruned allowances of 49,408 and 41,472 B.

* Adding 12 active votes costs 111,662 B (109.04 KiB) for either operation.
  Against the legacy control the increases are 130,058 and 128,802 B.
  Both comparisons exceed the original 55–105 KiB estimate. The original
  pruned floors were 565 and 555 versus 421–521 and 414–514. Unpruned
  floors rose from 738 and 697 to 840 and 799 after calibration.
* The original pruned floors bought 25.68× and 25.23× plain at 22 atoms. CPU p50 is
  28.95× and 27.24× plain. Holding the other terms fixed requires ≥15 and
  ≥13 atoms per vote here, or ≥16 and ≥14 using #767's 0.223 ms anchor.
  v1 uses **16 atoms per vote** in place of 10 (667 and 657 atoms). Refit
  if the metered encoding changes. Recheck FastSwap separately.
* Compact tag-9 reveals round-trip at 33,273 / 30,748 B for 5 votes and
  88,967 / 86,442 B for 17 (transfer / unwrap). These are separate filings.
  Task Node's existing 131,072 B JSON check rejects both 17-vote certificates.
  Qualify the transport path before reset.

**Native Orchard exceeded the one-action estimate.** Median CPU per action at 1 / 2 / 8
is 100.721 / 54.411 / 28.265 ms. At p95 it is 114.323 / 72.155 / 32.126 ms.
Eight passes the 43.594 / 63.558 ms limits. Even the two-action control
exceeds #767 on this host. Median CPU per 1,000 payload bytes falls from
8.089 to 5.749 to 3.913 ms. The default builder pads one output to two.
The [one-action fixture](../../crates/node/src/tests/provisional_shapes.rs)
uses the spends-disabled Coinbase builder. All three use zero value balance
for comparison with #767. Repeat with funded v1-admissible bundles before
release.

v1 applies a minimum of **14,000 proof atoms and 325 units per bundle** while
retaining 6,000 atoms and 125 units per action above those minima. The
two-action p95 costs about 13,568 atoms at #767's 0.234 ms plain p95.
Scaling 125 units by 108.823 / 43.594 gives 312.0 units per bundle.
The revised T-15 mixes account for eight two-action bundles consuming 2,600 units before other proofs.

**PQ Binius passes.** The internal PFT `PqPaymentV1` used the checked-in
[rehearsal vectors](../../tools/pft-binius-shielded-pq/l1-vectors)
on their pinned genesis. A prepared shield pair funds the height-2 payment.
Each sample clears the cache and verifies one proof. No external proving
parameters were needed. The schedule keeps **4,500 atoms and 250 units** with p95 at
22.956 ms against 45 ms. The binary is 149,582 B. The state delta includes
99 B in the head and a separate [5,598 B pair page](../../crates/storage/src/pq_pool.rs).
Review the 2,048 B allowance if it should cover both. Rounding this sample
to a whole quantum gives 5,888 B. This measures internal payment only.

**AssetOrchard private redeem exceeded the estimate.** Both height-701 operations consume
a funded note and verify the v3 output-validity and outer Halo2 proofs.
Issue passes at 749.187 ms median CPU. Redeem takes 774.542 ms against
765.130 ms (+1.23%). Both deltas fit 4,096 B. At p95, redeem costs 79,005
atoms relative to plain here or 82,383 at #767's anchor, above 76,085.
v1 sets a private-primary minimum of **84,000 proof atoms and 2,100 units**
for the pair, up from 76,000 and 2,000. This rounds up the higher p95
price and the median unit estimate (2,025). Repeat on an isolated release
host given the narrow median miss. The same 42,000 atoms and 1,050 units
per proof apply to single-proof swap and egress.

Repeat conformance and finish T-13 on the release build before reset.
The calibration takes effect only at the configured v1 activation height.

## Measurement boundary

Use the [runner](../../benchmarks/fee-sizing/run) with the supplied scratch
directories on a Linux host with cached dependencies.

```bash
RAYON_NUM_THREADS=8 benchmarks/fee-sizing/run --provisional > "$TMPDIR/provisional.jsonl"
```

The 15 December work crossed midnight UTC. The final capture ran on
16 December 2026, Rust 1.95.0, Linux 6.8.0-55-generic, AMD EPYC under KVM
(16 cores, 32 logical CPUs), release, locked and offline. Execution uses
`new-devnet-accounts`, node uses default features. One test at a time,
three warm-ups, 40 successes per row. The unchanged
[clock and CPU harness](../../benchmarks/fee-sizing/measure.rs) sums thread
runtime from `/proc/self/task/*/schedstat`. It counts active waiting and
can miss short-lived threads. Ranks 20 and 38 are sorted independently.
Fixture creation, signing, proving, cloning and serialization for sizing
are outside the timer.

Payload follows the [original measurement](empirical-fee-sizing-and-soak-20261215.md)
using compact JSON before batch or RPC wrapping. Δ measures serialized growth
on a fresh parent, including the separately persisted PQ page. It excludes
indexes, block history and disk amplification. Fixed schedule state charges
remain distinct from these fixture deltas.
