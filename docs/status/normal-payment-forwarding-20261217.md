# Normal payment forwarding on 17 December 2026

On main (`8df902e9c`), all 150 payments I sent through the wallet proxy reached the proposer first, including all 50 with refresh off.
When I sent a payment to another validator first, the median wait rose by about 4.5 seconds, with about 2.3 seconds between queuing and sending even with faster forwarding on.

## How long confirmation took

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

## Limits

The client and proxy shared a server in Europe. I waited 16 seconds between prepared proxy payments and one second between direct payments, outside the clock. The routes and pauses differ, so the extra wait is an estimate. I estimated the first timestamp after parsing. Separate processes log admission and queuing, sometimes a few milliseconds apart in reverse order. Times between machines are approximate.

I did not reproduce the [ten-second wait on 16 December](feature-payments-20261216.md). This test cannot explain that delay or predict the effect of either switch on the public network. Results for 25 validators will follow separately.

[Measurements](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/results/2026-12-17/spread-normal/measurements.jsonl) · [Samples](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/results/2026-12-17/spread-normal/samples.jsonl) · [Payment timelines](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/results/2026-12-17/spread-normal/timeline.jsonl)
