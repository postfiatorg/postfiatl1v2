# Payment performance tracker

This page tracks the [payment performance plan](payment-performance-plan-20261217.md). It is updated in the same pull request as each result. Last update: 2026-12-18 02:45 UTC.

## Targets

On 25 validators across three continents. Medians.

| Payment | Target | Latest measured | Source |
|---|---|---|---|
| Normal payment, client wait | 3.0 s | 14.80 s | [17 December run](normal-payment-forwarding-20261217.md), other provider's machines |
| FastPay from a client about 230 ms away, funds applied | under 1.0 s | not measured | |
| FastPay with the client beside the proxy | under 1.0 s | 1.20 s | [17 December run](feature-payments-20261217.md) |

No rented run has been made under this plan yet, so the "latest measured" column still holds the 17 December figures.

## Where each piece stands

| # | Piece | Plan section | State | Pull request | Owner |
|---|---|---|---|---|---|
| 1 | Timers on the path that sends a payment copy to each peer; two test-network switches (copies off, signature skipped) | Step 1a | Merged | [#804](https://github.com/postfiatorg/postfiatl1v2/pull/804) | Claude |
| 2 | Timers from a block's certificate to the client's receipt; voter-side timings; phase split for empty rounds; link signature bench | Step 1a | Merged | [#806](https://github.com/postfiatorg/postfiatl1v2/pull/806) | Claude |
| 3 | Benchmark rig: local networks of 6 and 25, rented networks on Vultr | Step 1a | Branch `perf/rig`, 131 tests pass, four review rounds. First rental made on 18 December; see below | not opened | Claude |
| 4 | Local cause test, 25 validators on one machine | Step 1a | Done: all three settings. Results below | | Claude |
| 5 | First rented run, six machines | Step 1b | Machines rented and tagged correctly; the series did not start. Being repaired, see below | | Claude |
| 6 | Baseline, noise, empty rounds, cause test, size, two cores, several at once, FastPay as merged | Step 1b | Not started | | Claude |
| 7 | Gate report | Step 1 | Not started | | Claude |
| 8 | Independent repeat of the cause test on other machines | Step 1b | Open for pick-up | | open |
| 9 | Review and merge of #795 (one writer for the proxy's certificate file) | B1 | Open | [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) | open |
| 10 | Measure the proxy append log, verify-once, and binary transport with votes-only apply, one at a time | B1 | Rented runs open | [Local checks](#fastpay-traffic-checks-18-december) | open |
| 11 | A1, A2, A3 (normal payments) | Track A | A1 is being built on a branch with its safety note and failure tests. Nothing merges before the gate | | Claude |
| 12 | B2, wallet uploads once | Track B | Waits for the gate | | open |
| 13 | A FastPay step that never reaches a block when a block follows it within seconds on 25 validators | outside the plan | Observed twice on a local network; cause not found. See below | | open |

## Results so far

### FastPay traffic checks, 18 December

Seven simulated validators on `ba4881b97` confirmed 20 of 20 payments in each group. All 100 reached a block. These checks cover the switches and [traffic counters](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/README.md). Payment speed and distant clients remain untested here.

Bytes per payment, median / p95. Upload goes from the wallet to the proxy or from the proxy to the validators. The validator totals include all sign and apply deliveries.

| Setting, in run order | Wallet upload | Wallet download | Proxy upload | Proxy download |
|---|---:|---:|---:|---:|
| Off | 254503 / 254503 | 120842 / 120853 | 615083 / 615195 | 138159 / 138159 |
| Append log | 254511 / 254511 | 120845 / 120851 | 614950 / 615118 | 138159 / 138159 |
| Off | 254519 / 254527 | 120849 / 120854 | 615006 / 615181 | 138159 / 138159 |
| Binary transport | 254535 / 254535 | 120854 / 120863 | 234744 / 234759 | 68046 / 68047 |
| Off | 254535 / 254535 | 120860 / 120865 | 615083 / 615244 | 138159 / 138159 |

Median and p95 were eight exchanges on the wallet side and 14 on the validator side in every group. Parallel votes can overlap, so these counts do not establish TCP round trips. The binary run used 140 votes-only applies with no full-order fallback. It also enabled strict verification automatically. The wallet used APPLY throughout.

### Link signature bench

`cargo run --release -p postfiat-node --features new-devnet-accounts --example link_signature_bench`, on a 32-core machine, three runs in agreement.

| | One signature | 5 at once | 12 at once | 24 at once |
|---|---|---|---|---|
| SLH-DSA-SHA2-256s, wall time | 0.57 s | 0.61 s | 0.62 s | 0.83 s |
| SLH-DSA-SHA2-256s, processor time | 0.57 s | 2.9 s | 7.1 s | 18.2 s |
| ML-DSA-87, wall time | under 1 ms | 2 ms | 3 ms | 5 ms |

### Local cause test, 18 December

25 validators as processes on one 32-core machine, no distance between them, production timers, `POSTFIAT_VALIDATOR_SEND_TIMERS=1`, 10 of each series. This shows the difference between settings. It does not give payment times.

| Series | Baseline | `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` |
|---|---|---|
| Normal payment, one at a time | 3.03 s | 2.57 s |
| Normal payments, five at a time | 23.3 s | 7.2 s |
| FastPay | 1 of 10 completed | 10 of 10, 0.30 s |
| Empty round | 0.81 s | 1.10 s |

Per-copy send, from `forward_send_timings` (5,458 sends in the baseline, 10,006 with the switch):

| Step | Baseline, median | Baseline, 90th percentile | Signature skipped, median |
|---|---|---|---|
| Key lookup | 20 ms | 372 ms | 0 |
| Sign | 3,092 ms | 11,183 ms | 0 |
| Connect | 0.1 ms | 0.1 ms | 0.1 ms |
| Write | 0.1 ms | 0.1 ms | under 0.1 ms |
| Answer | 28 ms | 4,279 ms | 7 ms |

What this shows: on the sharing path the link signature is nearly all of the send time, and removing it makes five payments at once about three times faster on this machine. What it does not show: the gain for one payment at a time was 15% here, and a payment round without the signature is still about 1.5 s longer than an empty round. That remainder is not explained.

With copies off (`POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1`, 5 of each, a later run): normal payment 2.57 s, FastPay 0.24 s. That equals the signature-skipped figure, so on this machine the 1.5 s that remains above an empty round does not come from the copies at all.

### A FastPay step that never reaches a block

Seen in the baseline local run on 25 validators, and reproduced once. A FastPay send was answered ok by all 25 validators (`owned_apply_v3`), and every validator's FastPay journal held the step. A block was made about 1.4 s and another about 6 s later, then an empty block every 60 s. For 18 minutes every validator answered `owned_fence_status` with `decision: null` and no `anchored_at_or_before_height`, so the benchmark could not spend the change and stopped with "FastPay applied but not yet observed in a block".

It did not happen when the next block came a minute later (the same step was anchored at the next empty block), on six validators, or with the link signature skipped. The validators logged 128 `validator_signer_timeout: request deadline passed` lines in the run that showed it. The mechanism in the node has not been found. The rig now waits 8 s after a FastPay step before it makes a block, which avoided it in a run of three; the fault itself is still there.

### Fee quote between block application and pending list cleanup

A single-node test reproduced `expected sequence 2, got 1` after payment 1 was in the ledger but still on the pending list. It blocked quotes for both the sender and another account. The error alone cannot establish what happened in the original five-payment run.

The quote now retries a sequence error on a copy of the list, excluding payments whose sender sequence the ledger has already used. With payment 2 still pending, the full quote for payment 3 matches the one after cleanup. The same check passes for a memo payment. A real gap still fails. Submission and block processing are unchanged.

### First rental, 18 December

`rig cloud up --validators 6` rented nine machines (six validators, a proxy and two clients) in New Jersey, Seattle, London, Frankfurt, Singapore and Tokyo, tagged them, closed them to outsiders and armed the watchdog. The machines that were already on the account were not touched. Round trips between regions ran from 12 ms (London to Frankfurt) to 244 ms (New Jersey to Singapore).

The series did not start: the node refuses to listen on a public address ("bind to loopback behind an authenticated TLS edge or to a private overlay address"), and the rig had given the validators their public addresses. The rig is being changed to put the run's machines on a WireGuard overlay, as the live network is.

## Known faults in the rig branch

1. Rented validators are given public addresses, which the node refuses. Being repaired with an overlay.
2. A failed step on a rented machine is reported without its cause.

Repaired on 18 December: funding with copies off, the timer setting not reaching `rpc-serve`, and a series that confirmed fewer payments than asked passing silently.

## Spend

Rentals under this plan so far: one, nine machines, under 1 US dollar an hour while up. The rig stops at 150 US dollars in total.
