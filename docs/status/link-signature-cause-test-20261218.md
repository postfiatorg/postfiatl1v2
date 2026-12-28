# Link signature cause test on 25 validators, 18 December 2026

On 25 rented machines, the median wait for a normal payment fell from **12.786 s to 6.449 s** when I skipped the signature on each copy sent between validators. When I restored it, the median rose to **13.959 s**. All 150 payments confirmed.

## What I ran

I repeated the [17 December test](normal-payment-forwarding-20261217.md#25-validators) with one validator per machine in the same locations and on the same machine sizes across three continents. I built main at `ba4881b97` with `new-devnet-accounts` and ran a separate `perf-rig-` network with production timers. I enabled `POSTFIAT_VALIDATOR_SEND_TIMERS=1` on all 25 validators and all 25 `rpc-serve` processes.

The client and wallet proxy shared a server. Proposer refresh and faster forwarding were off. I sent one payment at a time, leaving the 16 s pause between prepared payments outside the clock. The proposer is the validator building the next block. It received the payment first in all 149 complete traces.

I ran the series in the order below. Only in the third series did I set `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` on every validator. They still sent the copies. The payment owner's signature and both rounds of voting stayed in place.

| Series | Confirmed / tried | Timed | Refused | Client timeouts | Median | 90th percentile | 95th percentile | Longest timed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| First signed baseline | 50 / 50 | 50 | 0 | 0 | 12.786 s | 17.759 s | 19.022 s | 31.643 s |
| Empty rounds | 20 / 20 | 20 | — | — | 3.352 s | 5.717 s | 6.306 s | 7.638 s |
| Link signature off | 50 / 50 | 50 | 0 | 0 | 6.449 s | 8.362 s | 9.040 s | 9.335 s |
| Closing signed baseline | 50 / 50 | 49 | 0 | 1 | 13.959 s | 20.627 s | 21.235 s | 25.293 s |

Payment times run from client submission to the accepted receipt. Empty rounds run from the start of the proposer's round until it returns, excluding the 60 s idle wait. I measured **20 of the requested 50 empty rounds** and released the machines for the FastPay series before the second idle period could finish.

The client recorded two retries in the first baseline, none with the signature off and 12 in the closing baseline. There were 150 submissions for 150 distinct payments. After a balance check interrupted the closing run, I verified payment 46 on all 25 validators and counted its saved receipt once. Payment 47 timed out at the client and I verified the original receipt on all 25 after restart. I included its sends and confirmation but left it out of the timing comparisons.

## Where the payment waited

Each cell gives the median and 90th percentile in seconds, using the nearest rank for each stage separately. The medians do not add up.

| Stage | First baseline (50) | Signature off (50) | Closing baseline (49) |
| --- | ---: | ---: | ---: |
| Client starts to proposer admission (approx.) | 0.252 / 0.414 | 0.233 / 0.425 | 0.240 / 0.443 |
| Admission to round start | 0.314 / 0.468 | 0.155 / 0.252 | 0.274 / 0.477 |
| Round start to proposal built | 1.855 / 2.919 | 0.262 / 0.720 | 3.566 / 5.306 |
| Proposal built to first vote complete, including setup (approx.) | 2.583 / 5.600 | 1.056 / 1.987 | 2.278 / 4.270 |
| First vote complete to certificate, including second vote (approx.) | 3.310 / 4.068 | 1.069 / 1.527 | 2.937 / 4.408 |
| Certificate to round end after local recording (approx.) | 1.472 / 4.175 | 0.336 / 2.107 | 0.578 / 4.376 |
| Round end to client receipt (approx.) | 2.217 / 4.742 | 2.335 / 3.356 | 2.076 / 3.884 |
| **Whole round on proposer** | **10.414 / 13.315** | **3.232 / 5.185** | **10.697 / 16.305** |
| **Whole client wait** | **12.786 / 17.759** | **6.449 / 8.362** | **13.959 / 20.627** |

I adjusted the client clock using the shortest of three checks per proposer and series. Even the shortest check took up to 579 ms, so small differences between machines are uncertain. I estimated the end of the first vote by subtracting the certificate duration from the time of certification. Round end is round start plus `round_ms`.

## Sending a copy

Median milliseconds per `forward_send_timings` event. The sign step includes waiting for the signer. An attempt that stops early records zero for the steps it did not reach.

| Series and sends | Attempts | Key lookup | Sign | Connect | Write | Answer |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| First baseline, all | 6,816 | 53.811 | 22,391.434 | 100.727 | 0.103 | 375.463 |
| Signature off, all | 4,440 | 0.000 | 0.000 | 102.707 | 0.053 | 200.510 |
| Closing baseline, all | 8,328 | 62.025 | 21,110.927 | 100.772 | 0.099 | 378.573 |
| First baseline, first sends | 1,200 | 41.998 | 10,355.228 | 105.211 | 0.082 | 322.442 |
| Signature off, first sends | 1,200 | 0.000 | 0.000 | 103.282 | 0.046 | 202.529 |
| Closing baseline, first sends | 1,200 | 41.159 | 10,166.426 | 104.396 | 0.080 | 318.544 |

All 1,200 first sends in each series succeeded, one from the admitting validator to each of 24 peers per payment. Other validators also sent copies. Sends overlap each other and the round, and some finish after the client gets its receipt. Their times cannot be added to the client wait.

| Series | Successful sends | Failed sends | Repeat attempts by admitting validator | Sends by other validators |
| --- | ---: | ---: | ---: | ---: |
| First baseline | 6,807 | 9 | 0 | 5,616 |
| Signature off | 4,440 | 0 | 0 | 3,240 |
| Closing baseline | 8,186 | 142 | 52 | 7,076 |

Payment 47 in the closing baseline accounted for 2,136 attempts and 131 of the 142 failures. Empty rounds had no copies to send.

## Empty rounds and payment rounds

The 20 scheduled empty rounds at heights 57–76 contained no transactions. I excluded a later heartbeat at height 181 during handover. The first four timing columns give the median `phase_split` intervals in seconds. Logging includes reading the latest block and pruning the pending list after the round returns. The last column ends at return and is the clock used for the test.

| Series | Build | Votes | Certificate to log | Start to log | Start to return |
| --- | ---: | ---: | ---: | ---: | ---: |
| First baseline | 1.855 | 5.943 | 1.777 | 10.818 | 10.414 |
| Empty rounds | 0.244 | 2.033 | 0.722 | 3.355 | 3.352 |
| Signature off | 0.262 | 2.141 | 0.853 | 3.801 | 3.232 |
| Closing baseline | 3.565 | 5.831 | 1.128 | 11.098 | 10.697 |

<details markdown="1">
<summary>All 20 empty rounds in milliseconds</summary>

| Height | Build | Votes | Certificate to log | Start to log | Start to return |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 57 | 191.54 | 1935.20 | 340.80 | 2467.54 | 2456 |
| 58 | 159.09 | 1645.95 | 526.31 | 2331.35 | 2315 |
| 59 | 166.21 | 1712.74 | 721.76 | 2600.71 | 2541 |
| 60 | 163.75 | 1676.00 | 661.19 | 2500.94 | 2481 |
| 61 | 166.78 | 2119.04 | 656.71 | 2942.53 | 2923 |
| 62 | 552.21 | 4032.31 | 2021.76 | 6606.28 | 6306 |
| 63 | 157.27 | 1770.57 | 520.08 | 2447.93 | 2431 |
| 64 | 216.77 | 2851.33 | 866.07 | 3934.18 | 3899 |
| 65 | 243.77 | 2834.68 | 204.40 | 3282.85 | 3280 |
| 66 | 224.26 | 2949.26 | 181.76 | 3355.28 | 3352 |
| 67 | 220.86 | 3089.89 | 195.51 | 3506.26 | 3500 |
| 68 | 461.34 | 2032.69 | 661.19 | 3155.22 | 3141 |
| 69 | 957.17 | 5135.04 | 1591.15 | 7683.35 | 7638 |
| 70 | 552.70 | 1897.72 | 1135.55 | 3585.98 | 3562 |
| 71 | 547.03 | 1986.12 | 1300.62 | 3833.77 | 3797 |
| 72 | 727.93 | 3650.72 | 1390.95 | 5769.60 | 5717 |
| 73 | 573.66 | 2810.24 | 827.92 | 4211.82 | 4154 |
| 74 | 569.97 | 2928.73 | 1101.72 | 4600.42 | 4508 |
| 75 | 665.44 | 1917.59 | 1383.12 | 3966.15 | 3909 |
| 76 | 594.28 | 1711.07 | 908.01 | 3213.36 | 3163 |

</details>

## How much of the gap disappeared

The [plan](payment-performance-plan-20261217.md) asks whether skipping the link signature removes at least half the extra time a payment round takes over an empty round. I used the median round on the proposer for all three terms in `(signed − signature off) / (signed − empty)`.

| Signed baseline | Extra time over empty | Time saved with signature off | Share removed (20 of 50 planned empty rounds) |
| --- | ---: | ---: | ---: |
| First | 10.414 − 3.352 = 7.062 s | 10.414 − 3.232 = 7.182 s | **101.70%** |
| Closing | 10.697 − 3.352 = 7.345 s | 10.697 − 3.232 = 7.465 s | **101.63%** |

## What this shows

Using 20 of 50 planned empty rounds, I got 101.70% for the first baseline and 101.63% for the closing baseline, both above the 50% threshold. On these machines, skipping the link signature brought the payment round down to about the time of an empty round. The percentages exceed 100% because the median with the signature off was 0.120 s below empty. The two signed baselines differed by more than that, 0.283 s on the proposer.

If all 30 missing empty rounds had been as fast as the fastest I measured (2,315 ms), the shares would be 88.68% and 89.06%, both still above 50% (a what-if, not an estimate).

## What it does not show

The switch removes key lookup, signing, signature bytes and verification together. This test cannot separate those costs or establish that unsigned copies are safe. I kept forwarding on and tested one payment at a time with the client beside the proxy. The median client wait of 6.449 s still exceeds the 3 s target. The time to confirm the payment that timed out remains unknown.

[Measurements, samples, payment timelines, copy timings and empty rounds](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-18/spread-25-link-signature)
