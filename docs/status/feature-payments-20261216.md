# Payment confirmation times on 16 December 2026

On the public test network, the median wait was **5.95 seconds for FastPay** and **15.81 seconds for a normal payment**. FastPay had the longest single wait at 178.76 seconds.

**Live** means six validators on the public test network running r11 (`4a05d74e6`), reached through the Task Node wallet route. **Simulated** means six validators on one server running the 16 December main branch (`511975478`) through a direct wallet proxy. Both the software and the route changed, so the comparison cannot isolate the cost of distance.

## How long confirmation took

The first live try is separate from the series. All times are in seconds. The median and p90 use the nearest rank, with p90 showing the time by which at least 90% finished.

| Step | First live try | Live timed | Live median / p90 | Simulated timed | Simulated median / p90 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Normal payment | 16.17 | 25 | 15.81 / 17.91 | 48 | 0.72 / 1.87 |
| Into FastPay | 6.44 | 5 | 6.66 / 9.68 | 10 | 0.77 / 2.07 |
| FastPay payment | 8.27 | 25 | 5.95 / 21.70 | 50 | 0.34 / 0.49 |
| Out of FastPay | 5.73 | 5 | 7.09 / 8.69 | 8 | 0.37 / 0.48 |

All 60 live and 120 simulated operations in the series confirmed. Two simulated normal payments and two withdrawals confirmed after a restart without a usable time.

Normal payments and deposits run from submission to an accepted receipt. FastPay sends and withdrawals run from the first signature request until five validators confirm they applied the payment. Fee quotes, later balance checks and the wait to spend FastPay change are outside these times. One live withdrawal had five confirmations but no later block observation.

## Where the time went

Separate live runs recorded five FastPay sends and four complete normal payments. The fifth normal request returned a receipt, but the balance check did not finish. Its call appears only in the trace.

| Part of the payment | Observed range | What the clock covers |
| --- | ---: | --- |
| FastPay signatures | 3.03–8.46 s | First request through the fifth valid reply |
| Proxy agreement check | 1.25–7.02 s | Inside the signature time, on the deciding reply |
| Applying FastPay | 2.36–2.59 s | Apply request through the reply with five confirmations |
| Normal payment admission | 0.012–0.331 s | Validator accepts the payment for processing |
| Wait for certification | 3.37–13.84 s | Receiving validator waits for local confirmation |
| Rest of the route | 0.99–2.35 s | Remaining client time, including local work |

**FastPay.** All six signature requests overlap. Most of the variation came from the proxy checking that enough validators agreed on the same state. Even subtracting that check on the deciding reply leaves about four seconds. The next test is to keep the validator list for the requested committee up to date before a payment arrives. The cost of opening connections, checking the session and processing each request remains unknown.

**Normal payments.** The validator proposing the block measures only part of the wait. Its median round took 2.09 seconds for 30 payments and 2.26 seconds for 57 empty blocks. In 21 cases another validator first reported sharing the payment. From that report to the block record, the median time outside the round was 10.19 seconds.

When the proposer shared first, eight payments took 4.96–8.90 seconds at the wallet. A ninth spent 9.66 seconds just collecting the first votes.

**The cause of the roughly ten seconds between validators is unproven.** The first report cannot identify which validator received the request. The proxy prefers the next proposer by default. That preference expires after 15 seconds without an updated block height. A useful test would refresh the height in the background and time each step from forwarding to block preparation.

These runs measured one payment at a time. They did not measure throughput, time from a wallet click, or an exchange order, which needs a second asset. The samples, summaries and call traces are in `benchmarks/feature-payments/results/2026-12-16/`.
