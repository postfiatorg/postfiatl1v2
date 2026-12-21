# Normal payments over validator sessions on 25 machines, 21 December 2026

On 25 rented machines across three continents, the median wait for a normal payment fell from 13.772 s with session copies off to 6.846 s with them on, across 50 payments per setting. With session copies on, the median missed the 3.0 s target by 3.846 s. It was 5.940 s below [Friday’s signed baseline](link-signature-cause-test-20261218.md) of 12.786 s, measured on a different day and build (`ba4881b97`).

With session copies on, the proposer’s round took 3.772 s at the median. The client saw the receipt about 2.448 s after the round ended. The 5.938 s receipt wait overlaps the round.

## What I ran

I built main at `78a043b69` with `new-devnet-accounts` and ran a private network with one validator per machine. I did not touch the live network. I used the same locations and sizes as on 18 December, across two providers. The client ran beside the wallet proxy. Proposer refresh was off. I sent one payment at a time, excluding the 16 s gap between prepared payments.

I sent 25 payments with session copies off, then 25 with them on. I measured 20 empty rounds with session copies off, then repeated the pair in reverse order. With session copies off, validators still sent signed copies.

I kept production timers, a 60 s heartbeat, `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and `POSTFIAT_VALIDATOR_SEND_TIMERS=1` on all 25 validators and their 25 RPC services. I left the switches for disabling copies, skipping the signature in tests and faster forwarding unset. To turn on session copies, I set `POSTFIAT_VALIDATOR_TX_SHARE=session` on all validators, which also enables receiving. I left `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT` unset throughout. I restarted services on the same stores when changing settings.

## Client wait and empty rounds

| Series | Tries | Confirmed | Failed or pending | Submit timeouts | Timed | Median s | p90 s | p95 s | Max s | Proposer median / p90 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Off 1 | 25 | 25 | 0 | 0 | 25 | 13.523 | 19.130 | 21.747 | 28.736 | 10.574 / 12.906 |
| On 1 | 25 | 25 | 0 | 0 | 25 | 6.196 | 7.919 | 8.605 | 9.317 | 3.714 / 4.649 |
| Empty, off | 20 | 20 | 0 | 0 | 20 | 3.926 | 4.905 | 5.221 | 5.806 | 3.926 / 4.905 |
| On 2 | 25 | 25 | 0 | 0 | 25 | 7.316 | 8.362 | 8.733 | 10.209 | 3.844 / 5.479 |
| Off 2 | 25 | 25 | 0 | 0 | 25 | 14.536 | 21.239 | 21.879 | 24.946 | 11.717 / 17.101 |

Payment time runs from client start to the accepted receipt. Empty rounds include only distinct zero-transaction heartbeats and exclude the idle wait. All 100 payments confirmed. I timed each one through its receipt.

I pooled the 50 individual times for each setting. The median fell by 6.926 s (50.3%). The 90th percentile fell from 20.177 s to 8.290 s.

The first comparison was 13.523 s off and 6.196 s on. The repeat was 7.316 s on and 14.536 s off. The difference between the two session runs was 1.120 s.

I checked 20 empty rounds at heights 58–77. Their median was 3.926 s without the idle wait.

I excluded the two other heartbeats at heights 32 and 128. They followed the signed runs while I waited for late copies.

## Where the payment waited

I used the nearest rank for all medians and percentiles. The table shows the median and 90th percentile in seconds for each stage. The validator that first accepted each payment also proposed its block and recorded its receipt in every trace.

| Stage | Off 1 (25) | On 1 (25) | On 2 (25) | Off 2 (25) |
| --- | ---: | ---: | ---: | ---: |
| Client start to admission ≈ | 0.242 / 0.452 | 0.232 / 0.412 | 0.240 / 0.412 | 0.259 / 0.417 |
| Admission to round start | 0.271 / 0.397 | 0.136 / 0.284 | 0.177 / 0.267 | 0.338 / 0.492 |
| Round start to proposal built | 1.370 / 2.175 | 0.227 / 0.492 | 0.280 / 0.707 | 4.093 / 5.420 |
| Built to first vote complete ≈ | 2.976 / 5.127 | 1.203 / 1.989 | 1.489 / 2.080 | 2.902 / 4.921 |
| First vote to certificate ≈ | 3.380 / 4.467 | 1.187 / 1.436 | 1.106 / 1.480 | 2.768 / 4.027 |
| Certificate to return ≈ | 1.803 / 3.942 | 0.329 / 1.474 | 0.370 / 2.123 | 0.348 / 4.773 |
| Return to client receipt ≈ | 2.303 / 4.672 | 2.448 / 3.270 | 2.507 / 3.249 | 2.037 / 4.862 |
| Whole proposer round | 10.574 / 12.906 | 3.714 / 4.649 | 3.844 / 5.479 | 11.717 / 17.101 |
| Whole client wait | 13.523 / 19.130 | 6.196 / 7.919 | 7.316 / 8.362 | 14.536 / 21.239 |
| Start to certificate | 8.727 / 11.104 | 2.934 / 3.622 | 2.942 / 4.120 | 10.730 / 12.874 |

I used the shortest of three clock checks per validator and series. The longest of the selected checks took 424 ms. Cross-machine intervals are approximate. I estimated the first vote boundary from the certificate timer. The round ends at its start plus the recorded duration.

| Series | Receipt wait s | Polls | Store reads | Read time s | Busy sleeps | Sleep time s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Off 1 | 12.407 | 195 | 3 | 1.764 | 1 | 0.757 |
| On 1 | 5.709 | 67 | 2 | 1.515 | 1 | 0.750 |
| On 2 | 6.326 | 75 | 2 | 1.522 | 1 | 0.754 |
| Off 2 | 13.452 | 218 | 4 | 2.147 | 1 | 0.757 |

The round alone was longer than the 3.0 s target. In both session runs the receipt check read storage twice at the median, taking about 1.52 s, and slept once for about 0.75 s. These timers do not show how much of that work can be removed.

The receipt timer includes time while validators are voting. Adding it to the round would count some of the same time twice.

## Copy paths

I checked the process settings before sending and matched copy events to the measured payment IDs before counting a run as On. Each validator logged `send_path_settings` with sending and receiving enabled at each session startup. I counted `forward_send_timings.path` across all validators, including retries. Sent and received are the average counts of `forward_sent` and `forward_received` events per payment, including forwards by other validators. A send attempt can fail before the sent event.

| Series | IDs seen | Sent / payment | Received / payment | signed | session | signed_fallback | Session startups | Unsupported | Protocol errors |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Off 1 | 25 | 128.48 | 128.36 | 3216 | 0 | 0 | 0 | 0 | 0 |
| On 1 | 25 | 119.04 | 119.04 | 0 | 2976 | 0 | 25 | 0 | 0 |
| Empty, off | — | — | — | 0 | 0 | 0 | 0 | 0 | 0 |
| On 2 | 25 | 115.20 | 115.20 | 0 | 2880 | 0 | 25 | 0 | 0 |
| Off 2 | 25 | 144.00 | 143.72 | 3600 | 0 | 0 | 0 | 0 | 0 |

All 5,856 session attempts succeeded. There were no signed fallbacks. Each validator that first accepted a payment sent a copy successfully to all 24 peers. The failed signed attempts came from other validators forwarding the same payments.

Unsupported and protocol errors count `tx_share_session_unsupported` and `tx_share_protocol_error` since the relevant restart. The following times are medians in milliseconds per send attempt. Copies overlap each other and the round.

| Series | Attempts | Failed attempts | Missing first peers | Successful attempts without both logs | Queue | Gate | Total | Sign |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Off 1 | 3216 | 7 | 0 | 0 | 1.773 | 0.0 | 21307.608 | 20451.306 |
| On 1 | 2976 | 0 | 0 | 0 | 2.076 | 0.0 | 333.226 | 0.0 |
| On 2 | 2880 | 0 | 0 | 0 | 2.393 | 0.0 | 323.498 | 0.0 |
| Off 2 | 3600 | 7 | 0 | 0 | 1.766 | 0.0 | 22708.947 | 21973.666 |

The client restarted once in Off 2 after a fee quote failed a check before submission. It had made 18 submissions and made seven more after restarting. Across all four runs I counted 100 successful submissions for 100 distinct payment IDs, with none left pending. The cause of the quote failure remains open.

I checked agreement on block hash and state root and a quorum of at least 17 validators at the end of each series and after each validator restart.

## What this does not show

This measures serial payments with the client beside the proxy on a private chain. It does not establish performance under load, the effect of a distant client, safety during a rolling upgrade, or live network settings. The Friday comparison also changes the build and day.

[Measurements, samples, payment timelines, copy timings and empty rounds](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-21/spread-25-session-copies)
