# Payment performance: gate report

18 December 2026. This is the gate report of the [payment performance plan](payment-performance-plan-20261217.md), written by Claude for Alexander Good. State of each piece: [tracker](payment-performance-tracker.md).

## Answer

1. **The cause is confirmed.** On 25 validators of live size, a payment is slow because the validator that admits it signs a separate copy for every peer with the slow link key. 5,372 of 5,397 copies failed at the signer's 15 s time limit. Taking the signature off the copies removes 93% of the gap between a payment round and an empty round. The plan asked for at least half.
2. **Today's code does not only get slow at 25 validators of live size. It stops working** for a distant client and for more than one payment at a time.
3. **The fix is built, reviewed and measured.** A normal payment goes from 15.9 s to 5.5 s. It waits for a decision: [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810).
4. **The 3 s target is not reached by this fix alone, and 3.0 s is at the floor of this layout.** An empty round already takes 2.5 s. About 4 s looks reachable with the next two changes; 3 s needs the approval rounds themselves to get shorter.
5. **The FastPay target of under 1 s is not reached and nothing in Step 1 changes it.** It is 1.36 s beside the proxy and 2.24 s from 246 ms away.

## How it was measured

25 validators rented on Vultr in six regions (New Jersey, Seattle, London, Frankfurt, Singapore, Tokyo) on a WireGuard overlay, as the live network uses. One host per region holds four or five validators, each held to two cores and 4 GB, the size of the live validators. A proxy and a client sit in Frankfurt; a second client is in Tokyo, 246 ms from the proxy. Production timers. The three settings ran on the same machines, one after the other, 10 payments per series. Figures are medians.

Limits: validators in one region share a host and a disk and have no network distance between them. One run of each build. The provider account allowed only nine more machines, so 25 separate machines could not be rented; a higher limit would remove the packed layout's limits. Round trips between regions ran from 12 ms to 247 ms.

## Results

| Series | main `42300fb44` | main with the link signature skipped on copies (test switch) | [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810) with `POSTFIAT_VALIDATOR_TX_SHARE=session` |
|---|---|---|---|
| Normal payment, client beside the proxy | 15.9 s (slowest 22.7 s) | 5.9 s | 5.5 s (slowest 6.9 s) |
| Normal payment, client 246 ms away | 4 of 10 confirmed, 20.0 s | 5.9 s | 10 of 10, 6.0 s |
| Five normal payments at once | 0 of 10 confirmed | 17.3 s | 10 of 10, 14.9 s |
| Empty round | 2.7 s (from block events; the series itself did not complete) | 2.5 s | 2.4 s |
| FastPay, client beside the proxy | 1.36 s | 1.38 s | 1.36 s |
| FastPay, client 246 ms away | 0 of 10 confirmed | 2.37 s | 10 of 10, 2.24 s |

The middle column is main with `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1`, the test-network switch of #804. It changes nothing but the signature on payment copies, and it gives the same result as #810. That is the direct test of the cause.

Six rented validators on main, one per region, five samples, for scale: normal payment 3.9 s, five at once 14.8 s, empty round 1.2 s, FastPay 1.6 s.

### Where the time is, from the timers of #804 and #806

Round on the proposer, from the `phase_split` of every block:

| Part | Empty round, main | Payment round, main | Empty round, #810 | Payment round, #810 |
|---|---|---|---|---|
| Build the proposal | 0.34 s | 2.83 s | 0.41 s | 0.37 s |
| Both approval rounds | 1.33 s | 7.11 s | 1.34 s | 1.52 s |
| After the certificate | 0.96 s | 12.36 s | 0.77 s | 1.84 s |
| Whole round | 2.68 s | 22.44 s | 2.53 s | 3.96 s |

Payment copies to peers, from `forward_send_timings`:

| | main | #810 |
|---|---|---|
| Copies attempted | 5,397 | 8,710 |
| Copies delivered | 25 | 8,696 |
| Sign step, median | 15.2 s, the signer's time limit | 0 |
| Copies sent per payment | 75 | 91 |

The gap between a payment round and an empty round is 19.8 s on main and 1.4 s with #810.

One vote request takes 0.43 s (first round) and 0.52 s (second) at the median with #810, of which the voter's own work is 0.12 to 0.13 s. On main the same requests take 0.95 and 1.07 s with the same voter work, so the proposer being busy doubles them.

Receipt, from `receipt_wait` in `rpc-serve`: with #810 every one of 96 receipts took the 750 ms busy-store sleep, 1.5 s of it at the median, and reading the store took 1.5 s at the median.

## What this decides

**A1, the session transport ([#810](https://github.com/postfiatorg/postfiatl1v2/pull/810)): go.** It is the cause and the measured fix. It is a rule 3 change, so it is a draft and merges only with Alexander's word; the live validators then take it in its three steps, also with his word. Ten review passes; the last found no production defect. Both settings are off by default, so installing it changes nothing; it is switched on in three steps. What could not be established is listed in the pull request.

**The proposer's hold (part of A1 in the plan): dropped.** On 25 local validators it measured 2.44 s against 2.48 s without it, inside the noise, and it carried most of the review findings. It is kept on branch `perf/a1-leader-delay`.

**A2, the receipt: go, and it is now the largest remaining piece.** The client waits about 1.5 s outside the round, every receipt takes the busy-store sleep, and the time after the certificate is 1.1 s longer with a payment than without.

**Repeat copies: a fault found during the gate.** Each payment is copied about 91 times where 24 are needed. One cause is fixed on branch `perf/no-reshare` (a validator that receives a copy could send it on to every peer); it is in review. A second is by design: at every new height each validator that is not proposing sends its pending payments to the new proposer. With #810 these copies are cheap; they are still load.

**A3, cheaper approval rounds: needed for 3 s, and still unmeasured.** The two rounds take 1.3 to 1.5 s. Most of a vote request is not the voter's work.

## The floor on this layout

- **Normal payment.** An empty round is 2.5 s. A payment also waits for the 250 ms loop, the route to and from the proxy, and the receipt. If a payment round cost no more than an empty round and the receipt came at once, the client wait would be about 3 s. So 3.0 s is the floor of the present round design here, not a comfortable target. With #810, A2 and the repeat copies fixed, about 4 s is a fair expectation. That figure is an estimate from the table above, not a measurement.
- **FastPay.** 1.36 s with no distance at all on 25 validators. Nothing in Step 1 addresses it. Whether the transports that are merged and switched off bring it under 1 s is row 10 of the tracker and has not been measured. If applied cannot reach 1 s for a distant client on 25 spread validators, the plan leaves to Alexander whether the stored certificate is the moment the wallet shows as final.

## Also found

- **A FastPay step that never reaches a block** when a block follows it within seconds on 25 validators under signing load. On the [tracker](payment-performance-tracker.md#a-fastpay-step-that-never-reaches-a-block). Not seen with #810.
- **The node refuses to listen on a public address.** A test network needs an overlay, as the live one has.
- **A validator admits 16 submissions a minute from one address.**
- **A fee quote can be refused while an earlier payment from the same account is pending.**

## Spend

Rentals under the plan to the end of this report: 13.31 US dollars, against a cap of 150. Every rental was swept and the account verified clean afterwards.
