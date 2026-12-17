# Payment times on 17 December 2026

I measured 85 payments, deposits and withdrawals through the Task Node wallet route from a signed-in browser in Europe, and all 85 confirmed.
A normal payment took **3.25 seconds** at the median.
For 50 FastPay sends, the median was **0.60 seconds** until the proxy stored the certificate and **1.08 seconds** until five validators confirmed they had applied the payment.

## Live network

I sent one payment at a time on the fresh `postfiat-testnet-1` network with six validators close together. The route reported r12 (`3b298d94`). Times are in milliseconds, using nearest ranks. I kept the first trial separate.

| Step | Median | [16 Dec median](feature-payments-20261216.md) | 90 of 100 | 95 of 100 | Longest | Tries |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Normal payment | 3,251.6 | 15,810.8 | 4,078.2 | 4,593.9 | 4,616.4 | 25 |
| Into FastPay | 4,015.7 | 6,658.7 | 5,113.0 | 5,113.0 | 5,113.0 | 5 |
| FastPay until stored (CERT) | 599.9 | Unmeasured | 669.6 | 735.4 | 837.8 | 50 |
| FastPay until applied (APPLY) | 1,076.6 | 5,947.3 | 1,305.6 | 1,365.6 | 1,460.1 | 50 |
| Out of FastPay | 1,195.0 | 7,093.7 | 1,466.3 | 1,466.3 | 1,466.3 | 5 |

Normal payments and deposits run from submission to an accepted block receipt. Both FastPay clocks start at the first signature request. Withdrawals run to five signed confirmations. On 16 December the network ran r11 with a different validator layout. Today's FastPay benchmark also verifies each vote and makes an extra call to store the certificate, so the change in time cannot be attributed to one cause.

## How the live times compare with the targets

The [payment latency specification](../specs/payment-latency-v1.md) places the browser in Ashburn, Virginia. I sent from Europe. The verdicts below compare the measured times with the limits in milliseconds.

| Target | Median / limit | 95 of 100 / limit | Longest / limit | Measured limits |
| --- | ---: | ---: | ---: | --- |
| G4 · FastPay applied | 1,076.6 / 500 | 1,365.6 / 1,000 | 1,460.1 / flag over 1,000 | **Miss** |
| G7 · Normal payment | 3,251.6 / 4,000 | 4,593.9 / 5,500 | 4,616.4 / 8,500 | **Pass** |
| G12 · FastPay certificate stored | 599.9 / 300 | 735.4 / 500 | 837.8 / 1,200 | **Miss** |

**No formal gate passed.** G4 and G7 specify r11. G7 also needs at least 50 sends and I measured 25. For G12 the first placement falls short of five validators within 25 ms of the proxy, and I did not verify that the gateway and proxy were in the same city. All three require a separate 200-send run for the 99th percentile.

## Where the FastPay time went

- Collecting five signatures took a median 256.7 ms. The proxy spent 69.3 ms on the deciding vote, within that interval.
- For each send I timed the gap from that reply until the proxy confirmed storage. The median was 332.2 ms. The proxy reported 46.2 ms to verify and 113.3 ms to queue the certificate.
- The apply call took a median 478.0 ms. The proxy measured 277.1 ms from sending the certificate to collecting five confirmations, including 103.4 ms for acknowledgements. This work can start before the client makes the apply call.

These are separate medians. The later balance check showed the payment a median 2.91 seconds after the first request. I kept the [call trace](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/results/2026-12-17/live-fastpay/trace.jsonl) for all 50 sends, including the 41 that took over a second to apply.

## 25 rented validators across three continents

I measured the same ten cycles on six and 25 rented validators running main (`8df902e9c`) with production timers. Each cycle had one deposit, five payments and one withdrawal, one at a time. All 70 operations confirmed on each network. The client and proxy shared a server in Europe and skipped the separate certificate storage call.

The median FastPay payment took **1.07 seconds on six validators** and **1.20 seconds on 25**. Times below are in milliseconds. The payment clock ends when the wallet verifies signed confirmations from five of six or 17 of 25 validators.

| Step | Validators | Tries | Median | 90 of 100 | 95 of 100 | Longest |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Into FastPay | 6 | 10 | 6,037.2 | 6,505.5 | 7,057.7 | 7,057.7 |
| Into FastPay | 25 | 10 | 14,270.0 | 15,720.4 | 16,993.3 | 16,993.3 |
| FastPay until applied | 6 | 50 | 1,073.1 | 1,253.5 | 1,358.0 | 1,771.4 |
| FastPay until applied | 25 | 50 | 1,199.4 | 1,598.9 | 1,689.9 | 1,811.3 |
| Out of FastPay | 6 | 10 | 881.3 | 917.7 | 969.6 | 969.6 |
| Out of FastPay | 25 | 10 | 1,129.3 | 1,220.2 | 2,259.1 | 2,259.1 |

Collecting signatures took a median 419.9 ms on six validators and 407.3 ms on 25. The apply call took 605.4 ms and 713.8 ms respectively. These are separate medians. Deposits, withdrawals and the wait to spend again are outside the payment clock.

## What remains unmeasured

I did not run a browser beside the servers or measure how much time each hop through the gateway, relay and proxy added.

[Live and rented results](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-17) · [Guide to the files](https://github.com/postfiatorg/postfiatl1v2/blob/main/benchmarks/feature-payments/README.md#payment-times-on-17-december-2026)
