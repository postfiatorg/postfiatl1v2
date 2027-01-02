# Payment performance tracker

This page tracks the [payment performance plan](payment-performance-plan-20261217.md). It is updated in the same pull request as each result. Last update: 2026-12-22 12:04 UTC.

## Targets

On 25 validators across three continents. Medians.

| Payment | Target | main | With [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810) | Source |
|---|---|---|---|---|
| Normal payment, client wait | 3.0 s | 15.9 s | 5.5 s | [gate report](payment-performance-gate-20261218.md) |
| Normal payment, client wait on 25 separate machines | 3.0 s | 6.520 s with #810 | 4.449 s with #810, #853 and #854 | [Main and both changes, 50 each. #853 alone, 25 at 5.450 s](payment-speed-25-validators-20261222.md) |
| FastPay from a client 246 ms away, funds applied | under 1.0 s | 0 of 10 confirmed | 2.24 s | gate report |
| FastPay with the client beside the proxy | under 1.0 s | 1.36 s | 1.36 s | gate report |

The [gate report](payment-performance-gate-20261218.md) used 25 validators in six regions, four or five to a host, each held to two cores. The [independent repeat](#independent-repeat-of-the-cause-test-18-december) and the runs on 21 and 22 December used one validator per machine, as on [17 December](normal-payment-forwarding-20261217.md#25-validators).

## Where each piece stands

| # | Piece | Plan section | State | Pull request | Owner |
|---|---|---|---|---|---|
| 1 | Timers on the path that sends a payment copy to each peer; two test-network switches (copies off, signature skipped) | Step 1a | Merged | [#804](https://github.com/postfiatorg/postfiatl1v2/pull/804) | Claude |
| 2 | Timers from a block's certificate to the client's receipt; voter-side timings; phase split for empty rounds; link signature bench | Step 1a | Merged | [#806](https://github.com/postfiatorg/postfiatl1v2/pull/806) | Claude |
| 3 | Benchmark rig: local networks of 6 and 25, rented networks on Vultr | Step 1a | Branch `perf/rig`, 150 tests pass. Used for every rented run below. Rented validators run on a WireGuard overlay; 25 validators are packed onto six hosts because the provider account allows only nine more machines | not opened | Claude |
| 4 | Local cause test, 25 validators on one machine | Step 1a | Done: all three settings. Results below | | Claude |
| 5 | First rented run, six machines | Step 1b | Done | | Claude |
| 6 | Baseline and the fix on 25 rented validators: payments from two clients, five at once, empty rounds | Step 1b | Done, one run of each build. Not done: a noise figure from repeated runs, 13 validators, separate machines | | Claude |
| 7 | Gate report | Step 1 | Written: [gate report](payment-performance-gate-20261218.md) | | Claude |
| 8 | Independent repeat of the cause test on other machines | Step 1b | [Passed against both baselines](link-signature-cause-test-20261218.md), 20 of 50 empty rounds | | DRavlic |
| 9 | Review and merge of #795 (one writer for the proxy's certificate file) | B1 | Merged | [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) | DRavlic |
| 10 | Measure the proxy append log, verify-once, and binary transport with votes-only apply, one at a time | B1 | Rented runs open | [Local checks](#fastpay-traffic-checks-18-december) | open |
| 11 | A1, payment copies over the validator session | Track A | Built, ten review passes, measured. Draft; merges only with Alexander's word | [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810) | Claude |
| 12 | B2, wallet uploads once | Track B | Not started | | open |
| 14 | A validator that receives a payment copy sends it on to every peer | Track A | Cause found and fixed on branch `perf/no-reshare`; in review | not opened | Claude |
| 15 | A2, release the receipt when the block is written | Track A | Not started. The gate shows every receipt takes the 750 ms busy-store sleep | | Claude |
| 16 | A3, cheaper approval rounds | Track A | Not started | | Claude |
| 13 | A FastPay step that never reaches a block when a block follows it within seconds on 25 validators | outside the plan | Cause found and shown in a test. Repair open, waits for a word. See below | [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815) | DRavlic |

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

Cause, 18 December. A validator checks the next block against its pending FastPay steps once, when it votes, and it may still take a FastPay step after that vote. When enough validators vote for the next block before they write the step, that block is certified without it, and from then on every read of the FastPay journal treats the step as one a block left out on purpose and never offers it again, so its change cannot be spent. The test `fastpay_step_taken_by_every_signer_after_the_next_block_was_checked_is_anchored_later` shows it on six validators with no timers: the vote check passes before the step, refuses the same block after it, and the block is committed anyway. That a busy signer on 25 validators makes this order common fits the timeouts above, but it is not measured.

State: repair open, waits for a word. A proposer now offers such a step in a later block while its order window is open and its inputs are unchanged; no validator refuses a block for leaving it out, and what a certified block may contain does not change.

### Fee quote between block application and pending list cleanup

A single-node test reproduced `expected sequence 2, got 1` after payment 1 was in the ledger but still on the pending list. It blocked quotes for both the sender and another account. The error alone cannot establish what happened in the original five-payment run.

The quote now retries a sequence error on a copy of the list, excluding payments whose sender sequence the ledger has already used. With payment 2 still pending, the full quote for payment 3 matches the one after cleanup. The same check passes for a memo payment. A real gap still fails. Submission and block processing are unchanged.

On a root-account chain a committed root control that is still listed, such as a new wallet's everyday-key appointment, blocked every transfer quote the same way (`bad_key_epoch`, or `fee_too_low` for a prepaid key edit); the retry also skips root controls whose root sequence the ledger has already used.

### First rental, 18 December

`rig cloud up --validators 6` rented nine machines (six validators, a proxy and two clients) in New Jersey, Seattle, London, Frankfurt, Singapore and Tokyo, tagged them, closed them to outsiders and armed the watchdog. The machines that were already on the account were not touched. Round trips between regions ran from 12 ms (London to Frankfurt) to 244 ms (New Jersey to Singapore).

The series did not start: the node refuses to listen on a public address ("bind to loopback behind an authenticated TLS edge or to a private overlay address"), and the rig had given the validators their public addresses. The rig is being changed to put the run's machines on a WireGuard overlay, as the live network is.

### Independent repeat of the cause test, 18 December

I ran [the test](link-signature-cause-test-20261218.md) on 25 rented machines in the same locations and sizes as on 17 December. The first signed baseline is comparable to the 14.80 s series on 17 December. Both used the same proxy settings and timed all 50 payments. Restarts interrupted the closing baseline.

| Series in run order | Timed / confirmed | Median client wait | Median proposer round | Gap removed by skipping the signature (20 of 50 planned empty rounds) |
|---|---:|---:|---:|---:|
| First signed baseline | 50 / 50 | 12.786 s | 10.414 s | 101.70% |
| Empty rounds | 20 / 20 | — | 3.352 s | — |
| Link signature off | 50 / 50 | 6.449 s | 3.232 s | — |
| Closing signed baseline | 49 / 50 | 13.959 s | 10.697 s | 101.63% |

Both comparisons cleared the 50% threshold. The percentages exceed 100% because the median payment round with the signature off took 0.120 s less than an empty round. All 150 payments confirmed, one after a client timeout. I stopped at 20 of the requested 50 empty rounds to release the machines for FastPay.

### Session copies on 25 separate machines, 21 December

I ran [four series of 25 payments](session-copies-25-validators-20261221.md) on `78a043b69`, one payment at a time with the client beside the proxy. The median was 13.523 s with session copies off and 6.196 s with them on. In reverse order the medians were 7.316 s on and 14.536 s off. All 100 payments confirmed. Across 50 payments per setting, the median was 13.772 s off and 6.846 s on. With session copies on, I missed the 3.0 s target by 3.846 s.

### Normal payments with earlier receipts and cheaper approval rounds, 22 December

I ran [five series of 25 payments](payment-speed-25-validators-20261222.md) with session copies on. All 125 confirmed. The median was 6.520 s on main, 5.450 s with #853 alone and 4.449 s with both #853 and #854. With both changes, I missed the 3.0 s target by 1.449 s. The proposer’s round alone took 3.466 s at the median. I did not test #854 alone.

## Known limits of the rig branch

1. 25 rented validators are packed onto six hosts, so validators of one region share a host and a disk.
2. On main with validators held to two cores, the five-at-once and distant-client series do not complete; that is the node under test, and the rig reports the short series.
3. The cloud path has been through four review rounds and several real rentals, and has not been merged.

## Spend

Rentals under this plan so far: 13.31 US dollars. The rig stops at 150 US dollars in total.
