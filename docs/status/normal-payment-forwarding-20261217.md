# Normal payment forwarding on 17 December 2026

On main (`8df902e9c`), all 150 payments I sent through the wallet proxy on six validators and all 100 on 25 reached the proposer first.
With both switches off, the median wait rose from **4.04 seconds on six validators to 14.80 seconds on 25**. Most of the extra time went into preparing the block and collecting votes.
On the six-validator network, sending a payment to another validator first added about 4.5 seconds at the median, with about 2.3 seconds between queuing and sending even with faster forwarding on.

## Six validators

I measured from submission to an accepted receipt on six rented validators across three continents, using production timers. The proposer is the validator preparing the next block. I switched on `PROPOSER_REFRESH_ENABLED` at the proxy to refresh its choice of proposer and `POSTFIAT_VALIDATOR_FAST_FORWARD` at the validators to send to the proposer first.

| Route | Refresh | Faster forwarding | Confirmed / tried | Median | 90 of 100 | 95 of 100 | Longest |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| Wallet proxy | Off | Off | 50 / 50 | 4.04 s | 5.55 s | 5.80 s | 9.11 s |
| Wallet proxy | On | Off | 50 / 50 | 4.24 s | 5.55 s | 5.92 s | 6.74 s |
| Wallet proxy | On | On | 50 / 50 | 4.24 s | 5.77 s | 6.19 s | 6.44 s |
| Direct to another validator | Bypassed | Off | 22 / 22 | 8.80 s | 11.32 s | 12.52 s | 12.94 s |
| Direct to another validator | Bypassed | On | 22 / 22 | 8.24 s | 10.70 s | 10.73 s | 10.75 s |

Even with refresh off, the proxy's regular FastPay checks asked for the latest block. Before each subsequent submission the last status reply was at most 4.58 seconds old, within the 15-second limit.

## Where a forwarded payment waited

I matched all 44 forwarded payments across the six validator logs. The example at block 183 took 8.24 seconds at the client with faster forwarding on. Each median uses the nearest rank for that step across 22 payments. The medians do not add up to a single payment. The table leaves out client travel time and the gap between the admission and queue records.

| Step | Block 183 | Median off | Median on |
| --- | ---: | ---: | ---: |
| Request parsed to admission at the first validator | 11.2 ms | 15.0 ms | 16.3 ms |
| Queue record to completed write to the proposer | 3,701 ms | 2,238 ms | 2,258 ms |
| Completed write to receipt at the proposer | 397 ms | 448 ms | 455 ms |
| Arrival at the proposer to start of the round | 23 ms | 180 ms | 25 ms |
| Round through local application | 2,067 ms | 2,176 ms | 2,148 ms |
| Block log to receipt at the first validator | 1,423 ms | 1,160 ms | 1,052 ms |

The first validator [queues work for each peer](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/validator_loop.rs#L2179-L2209) and [the peer worker prepares the message](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/validator_loop.rs#L1326-L1358). It then [signs the message](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/transport_protocol.rs#L557-L615), [connects and writes it](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/validator_loop.rs#L540-L606). The longest gap from the queue record (`tx_shared`) to the completed write (`forward_sent`) was 6.18 seconds. The logs do not time those operations separately.

## 25 validators

I repeated the two proxy tests on 25 rented validators across three continents with the same build and production timers. Both series finished. The client and proxy shared a server in Europe. Three quote checks failed before submission and succeeded on retry, two with the switches off and one with both on.

| Both switches | Validators | Confirmed / tried | Median | 90 of 100 | 95 of 100 | Longest |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Off | 6 | 50 / 50 | 4.04 s | 5.55 s | 5.80 s | 9.11 s |
| Off | 25 | 50 / 50 | 14.80 s | 18.45 s | 22.85 s | 24.63 s |
| On | 6 | 50 / 50 | 4.24 s | 5.77 s | 6.19 s | 6.44 s |
| On | 25 | 50 / 50 | 14.11 s | 17.65 s | 20.48 s | 22.21 s |

Routing does not explain the wait on 25 because every proxy payment reached the proposer first on both network sizes. In my [16 December handoff](../handoffs/2026-12-16___dravlic__fee_review_runbook_corrections_25_validator_tests_and_live_payment_times.md) I was wrong to attribute the 25-validator time to the handover suspected in the [live measurements](feature-payments-20261216.md).

## Where the time goes on 25

With both switches off, I matched 50 payments to their blocks on each network. Each cell gives the median and the time by which 90% finished, in seconds. The medians do not add up.

| Stage | Six validators | 25 validators |
| --- | ---: | ---: |
| Client starts to proposer admission (approx.) | 0.247 / 0.405 | 0.238 / 0.439 |
| Admission to round start | 0.155 / 0.275 | 0.289 / 0.528 |
| Round start to proposal built | 0.213 / 0.306 | 3.690 / 4.703 |
| Proposal built to first vote complete, including setup | 0.918 / 1.105 | 2.219 / 4.252 |
| First vote complete to certificate, including second vote | 0.903 / 1.158 | 3.061 / 3.865 |
| Certificate to round end after local recording | 0.294 / 0.916 | 0.534 / 4.762 |
| Round end to client receipt (approx.) | 1.260 / 1.999 | 2.283 / 4.759 |
| **Whole round on proposer** | **2.353 / 3.347** | **11.348 / 15.760** |
| **Whole client wait** | **4.040 / 5.555** | **14.799 / 18.448** |

The proposer [checks for pending payments](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/validator_loop.rs#L2218-L2249) every 250 ms and can start on that check, so the 60-second heartbeat and 120-second leader timeout did not set the pace. After [building and signing the proposal](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/transport_runtime.rs#L7402-L7512), it collects [two rounds of votes in sequence](https://github.com/postfiatorg/postfiatl1v2/blob/8df902e9c1a1bbdfd8d298290a5a68b0d1153a1c/crates/node/src/transport_runtime.rs#L7935-L8002), each requiring five of six or 17 of 25 votes including its own.

[FastPay deposits](feature-payments-20261217.md#25-rented-validators-across-three-continents) also took longer (6.04 to 14.27 seconds), while an empty round on 25 took 2.76 seconds and the median time from certificate to round end differed between the two machine types (4.23 versus 0.40 seconds).

**What I would test.** The proposer queues 24 separately signed copies of each payment instead of five. It starts the round without waiting for them. All 1,200 writes on 25 finished after the proposal was built. I would limit how many copies a validator signs at once and repeat the test on the same machines, keeping delivery and voting rules unchanged. The overlap alone cannot tell us how much time went to processor load, storage, signature checks or network delay.

## Limits

I sent one payment at a time, waiting 16 seconds between prepared proxy payments and one second between direct payments, outside the clock. The routes and pauses differ, so the extra wait for forwarding is an estimate. The switch settings ran in separate series. The difference between them does not establish a speed gain or explain the ten-second wait on the public network on 16 December.

I estimated the first timestamp after parsing for forwarded payments. Separate processes log admission and queuing, sometimes a few milliseconds apart in reverse order. For the two approximate rows above I adjusted for clock differences between machines. Clock checks took up to 0.42 seconds round trip. I estimated the first voting phase by subtracting certificate time from the time between proposal and certificate. Round end includes some maintenance after local recording. The logs do not give the exact time of the deciding vote or local recording.

Measurements, samples and payment timelines for [six validators](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-17/spread-normal) and [25 validators](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-17/spread-25-normal).
