# Payment performance tracker

This page tracks the [payment performance plan](payment-performance-plan-20261217.md). It is updated in the same pull request as each result. Last update: 2026-12-18 01:00 UTC.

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
| 3 | Benchmark rig: local networks of 6 and 25, rented networks on Vultr | Step 1a | Branch `perf/rig`, 125 tests pass, four review rounds, never run against the provider. Three known faults, listed below | not opened | Claude |
| 4 | Local cause test, 25 validators on one machine | Step 1a | Done: two of three runs. Results below | | Claude |
| 5 | First rented run, six machines | Step 1b | Not started | | Claude |
| 6 | Baseline, noise, empty rounds, cause test, size, two cores, several at once, FastPay as merged | Step 1b | Not started | | Claude |
| 7 | Gate report | Step 1 | Not started | | Claude |
| 8 | Independent repeat of the cause test on other machines | Step 1b | Open for pick-up | | open |
| 9 | Review and merge of #795 (one writer for the proxy's certificate file) | B1 | Open | [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) | open |
| 10 | Measure the proxy append log, verify-once, and binary transport with votes-only apply, one at a time | B1 | Open for pick-up | | open |
| 11 | A1, A2, A3 (normal payments) | Track A | Waits for the gate | | Claude |
| 12 | B2, wallet uploads once | Track B | Waits for the gate | | open |

## Results so far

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

Not obtained: the third run (`POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1`) failed at start-up, and the receipt-path fields were not recorded. Both are rig faults, below.

## Known faults in the rig branch

1. With copies off, the funding payments sent to validators that are not proposing never reach a block, so the network never becomes ready. Funding must go to the proposer, or happen before the switch takes effect.
2. `POSTFIAT_VALIDATOR_SEND_TIMERS` reaches the validator process and not the `rpc-serve` process, so `receipt_wait` is never written.
3. In the baseline local run the FastPay series completed 1 of 10 sends. Cause not yet read. With the signature skipped all 10 completed.

## Spend

Rentals under this plan so far: none. The rig stops at 150 US dollars in total.
