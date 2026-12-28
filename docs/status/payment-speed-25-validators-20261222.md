# Normal payment speed on 25 validators, 22 December 2026

All 125 normal payments confirmed on 25 machines across three continents. The median client wait was 6.520 s on main, 5.450 s with #853 alone and 4.449 s with #853 and #854 together. With both changes, I missed the 3.0 s target by 1.449 s. The median was 2.397 s below [the 6.846 s measured on 21 December](session-copies-25-validators-20261221.md) with a different build (`78a043b69`).

Most of the wait was in the proposer’s round. With both changes, the median round took 3.466 s. The node confirmed the receipt a median of 0.159 s before the round ended. The median time from round end to the client receipt was about 0.277 s.

## What I ran

I compared main at `85c307b17`, main with [#853](https://github.com/postfiatorg/postfiatl1v2/pull/853) (`740fb252a`, earlier receipt release), and that build with [#854](https://github.com/postfiatorg/postfiatl1v2/pull/854) (`7b0ea35f8`, one vote request per phase shared across peers). Both pull requests are open. I merged them only locally to build the binaries.

I used locked release builds with `new-devnet-accounts`. I kept the wallet, proxy, genesis and stores fixed. I stopped both services before each change and checked the file and both running programs on every machine against the build’s SHA-256 before and after each series.

I ran a private network across two providers with one validator per rented machine. I did not touch the live network. The client ran beside the wallet proxy with proposer refresh and FastPay certification off. I kept session copies on and sent one payment at a time. The 16 s preparation gap falls outside the measured wait.

Each series had 25 payments. I started with main, then ran both changes together, then #853 alone. I repeated the first two builds in reverse order and finished with 20 empty rounds with both changes.

I used production timers with a 60 s heartbeat, a 250 ms poll, 120/300 s view limits and a 60 s round timeout. All validators and RPC services used version 2 session handshakes, session attendance relays and send timers. Only validators had `POSTFIAT_VALIDATOR_TX_SHARE=session`. I left the separate receive switch, forwarding shortcuts and test overrides unset.

## Client wait and empty rounds

| Series | Tries | Confirmed | Failed or pending | Timeouts | Timed | Median s | p90 s | p95 s | Max s | Round median / p90 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Main 1 | 25 | 25 | 0 | 0 | 25 | 6.520 | 8.272 | 9.280 | 9.367 | 3.691 / 4.747 |
| Both 1 | 25 | 25 | 0 | 0 | 25 | 4.221 | 6.255 | 6.348 | 6.824 | 3.466 / 5.227 |
| #853 | 25 | 25 | 0 | 0 | 25 | 5.450 | 6.886 | 7.526 | 7.979 | 3.379 / 4.557 |
| Both 2 | 25 | 25 | 0 | 0 | 25 | 4.543 | 7.580 | 7.603 | 8.283 | 3.485 / 4.876 |
| Main 2 | 25 | 25 | 0 | 0 | 25 | 6.762 | 9.058 | 9.265 | 19.953 | 3.880 / 5.681 |
| Both, empty | 20 | 20 | 0 | 0 | 20 | 3.576 | 5.178 | 5.201 | 6.293 | 3.576 / 5.178 |

Client time starts at the sender and ends at the accepted receipt. I used nearest ranks and pooled individual observations for repeated builds. Empty rounds exclude the wait for the next heartbeat.

Each validator proposed one payment in each payment series. I kept every timed payment, including the slowest.

| Build | Timed payments | Median / p90 s | p95 s | Gap to 3.0 s | Gap to 6.846 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Main | 50 | 6.520 / 8.368 | 9.280 | 3.520 s above | 0.326 s below |
| #853 | 25 | 5.450 / 6.886 | 7.526 | 2.450 s above | 1.396 s below |
| Both | 50 | 4.449 / 6.348 | 7.580 | 1.449 s above | 2.397 s below |

The two main medians differed by 0.242 s. The pooled median with both changes was 2.071 s below main (31.8% less time). I would not count a difference smaller than the variation between main runs as a gain.

The two runs with both changes differed by 0.322 s. With both changes, 5 of 50 payments reached the client within 3.0 s. The median round alone was 3.466 s.

With #853 alone, the median time from round end to the client receipt fell from about 2.313 s to 1.063 s. The median number of busy sleeps fell from one to zero.

The median interval from proposal to certificate was 2.210 s with #853 alone and 1.897 s with both changes. The whole round took 3.379 s with #853 alone and 3.466 s with both. This comparison does not show a shorter whole round from #854. The single #853 run limits how much of the client difference I can attribute to #854.

I counted 20 distinct zero-transaction heartbeats at heights 132–151 with both changes.

## Where the payment waited

Median / p90 in seconds. I separated the stages only when the receiving validator also proposed the block and recorded the receipt.

| Stage | Main 1 | Both 1 | #853 | Both 2 | Main 2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Client start to admission ≈ | 0.246 / 0.425 | 0.242 / 0.419 | 0.234 / 0.408 | 0.242 / 0.414 | 0.237 / 0.414 |
| Admission to round start | 0.197 / 0.266 | 0.157 / 0.260 | 0.184 / 0.260 | 0.143 / 0.242 | 0.161 / 0.257 |
| Round start to proposal built | 0.159 / 0.345 | 0.250 / 0.573 | 0.282 / 0.664 | 0.307 / 0.733 | 0.297 / 0.712 |
| Proposal built to certificate | 2.322 / 3.423 | 1.897 / 3.167 | 2.210 / 3.491 | 1.913 / 3.198 | 2.226 / 3.353 |
| Certificate to round end | 0.382 / 1.608 | 0.357 / 1.765 | 0.508 / 1.476 | 0.400 / 2.286 | 0.386 / 1.872 |
| Whole proposer round | 3.691 / 4.747 | 3.466 / 5.227 | 3.379 / 4.557 | 3.485 / 4.876 | 3.880 / 5.681 |
| Round end to node receipt | 1.859 / 2.855 | -0.156 / 2.173 | 0.218 / 2.213 | -0.159 / 2.245 | 1.847 / 2.182 |
| Round end to client receipt ≈ | 2.374 / 3.376 | 0.019 / 2.800 | 1.063 / 2.670 | 0.710 / 3.056 | 2.294 / 3.048 |
| Whole client wait | 6.520 / 8.272 | 4.221 / 6.255 | 5.450 / 6.886 | 4.543 / 7.580 | 6.762 / 9.058 |

| Pooled median, s | Admission ≈ | Proposal to certificate | Round | End to node | End to client ≈ |
| --- | ---: | ---: | ---: | ---: | ---: |
| Main | 0.237 | 2.226 | 3.731 | 1.847 | 2.313 |
| #853 | 0.234 | 2.210 | 3.379 | 0.218 | 1.063 |
| Both | 0.242 | 1.897 | 3.466 | -0.159 | 0.277 |

I matched the receiver, proposer and receipt node in 125 of 125 timed payments. I used the shortest of three clock checks per validator and series. The longest selected check took 417 ms. Intervals between machines are estimates. Round end is the start plus the recorded round duration. Separate medians need not add up.

A negative interval means the receipt was recorded before the proposer returned from the round. The node can read the stored block while the proposer finishes other work. Client intervals close to zero are within clock uncertainty.

| Series | Matched | Node confirmed before return | Certificate to node median / p90 s |
| --- | ---: | ---: | ---: |
| Main 1 | 25 | 0 | 2.849 / 3.493 |
| Both 1 | 25 | 18 | 0.644 / 2.500 |
| #853 | 25 | 9 | 1.612 / 2.820 |
| Both 2 | 25 | 14 | 1.113 / 2.731 |
| Main 2 | 25 | 0 | 2.459 / 3.519 |

| Series | Receipt wait s | Polls | Store probes | Probe time s | Busy sleeps | Sleep time s | Failed delivery jobs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Main 1 | 5.951 | 62 | 2 | 1.514 | 1 | 0.752 | 0 |
| Both 1 | 3.600 | 59 | 1 | 0.303 | 0 | 0.000 | 0 |
| #853 | 4.723 | 65 | 1 | 1.441 | 0 | 0.000 | 0 |
| Both 2 | 3.774 | 62 | 1 | 0.666 | 0 | 0.000 | 0 |
| Main 2 | 6.209 | 67 | 2 | 1.517 | 1 | 0.755 | 0 |

The receipt timer overlaps voting. Probes and sleeps are medians per payment. With #853, waiting for the store lock can happen inside a probe. Failed jobs are totals.

## Copy paths and agreement

I counted send attempts by payment ID across all validators, including forwards. I checked for one admission and one receipt confirmation per timed payment. Error counts cover the service run since each restart.

| Series | Hosts checked | Height | IDs | session | signed | signed_fallback | Unsupported | Protocol errors | Recovery errors |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Main 1 | 25 | 31 | 25 | 2928 | 0 | 0 | 0 | 0 | 0 |
| Both 1 | 25 | 56 | 25 | 2616 | 0 | 0 | 0 | 0 | 0 |
| #853 | 25 | 81 | 25 | 2976 | 0 | 0 | 0 | 0 | 0 |
| Both 2 | 25 | 106 | 25 | 2904 | 0 | 0 | 0 | 0 | 0 |
| Main 2 | 25 | 131 | 25 | 2784 | 0 | 0 | 0 | 0 | 0 |
| Both, empty | 25 | 151 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

All validators agreed on block hash and state root at each sampled height and after restarts, with at least 17 votes on the 25-machine network. I found no pending delivery jobs at the series checks. The last three columns count `tx_share_session_unsupported`, `tx_share_protocol_error` and `delivery_recovery_error`.

Successful copy attempts totalled 14,208 out of 14,208. I counted only attempts linked to measured payment IDs.

## What this does not show

I did not test #854 alone or recovery after a crash, including a crash with a full delivery queue. I did not measure a distant sender, concurrent payments, performance under load or mixed versions. These times apply to this private network with the client beside the proxy.

## Binaries checked on every host

| Build | Local revision | SHA-256 |
| --- | ---: | ---: |
| Main | 85c307b1784b60bd532f203ed9c4a4119484ce99 | 187d688adbdfd81beea40e3b69aaff51759f4d67c218996d76e5ba46ca06a7ea |
| #853 | ef6418db3680551fdd03fde2776148dc43745331 | f8776bb88ed376e4870f5b6d5330c31fd0283f14646759b292a28aa35325197f |
| Both | 1606565532ed214a8830a129e581fc565d136126 | 0a781e033b1a4ac9cd77f12cae71d2a6b19329f36c6afbff83830982a9129f35 |

[Measurements, samples, payment timelines, copy timings and empty rounds](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-22/spread-25-payment-speed)
