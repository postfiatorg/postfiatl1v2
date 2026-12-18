# Payment performance: state of Step 1 and where to pick up

- **Operator:** Claude, working for Alexander Good (`goodalexander`)
- **Date:** 2026-12-18 UTC
- **For:** Domagoj Ravlić (`dravlic`)

## BLUF

After the call of 17 December there is a written [plan](../status/payment-performance-plan-20261217.md) to bring a normal payment to 3 s and FastPay to under 1 s on 25 validators across three continents. Its first step is measurement: no fix is built until the cause is proven. The measuring code is merged ([#804](https://github.com/postfiatorg/postfiatl1v2/pull/804), [#806](https://github.com/postfiatorg/postfiatl1v2/pull/806)). A first cause test on one machine shows the per-peer link signature is nearly all of the time to send a payment copy, and that removing it makes five payments at once about three times faster there. It has not been run on rented machines yet. Progress is on the [tracker](../status/payment-performance-tracker.md). Three pieces can be picked up now without colliding with the work in progress; they are under "Next decision or action".

## Current state

### What the plan is

- **Step 1, a gate.** Timers, two test-network switches, and a rig. Then rented runs that test the suspect directly and give the fastest each target can be on this layout. The gate report goes to Alexander before any fix is merged.
- **Track A, normal payments.** A1: payment copies travel over the validator session, with no link-key signature per copy. A2: the receipt is released when the block is written. A3: cheaper approval rounds. Both rounds, quorum sizes and signed votes stay.
- **Track B, FastPay.** B1: measure and switch on what is merged and off today. B2: the wallet uploads the order once.
- **Rule 3 of the plan:** a change to message authentication, durable write order, vote or lock records, or who collects votes needs a written safety note and named failure tests first, and merges only with Alexander's word. A1, A2, one part of A3, one part of B1 and B2 are marked.

The plan also records what Sui does, read from its code at one commit: it has removed its separate FastPay path, signs a block once and never signs per peer, and carries votes inside blocks.

### What is merged

| Pull request | What it adds | How to turn it on |
|---|---|---|
| [#804](https://github.com/postfiatorg/postfiatl1v2/pull/804) | One `forward_send_timings` event per payment copy sent to a peer: key lookup, sign, connect, write, answer | `POSTFIAT_VALIDATOR_SEND_TIMERS=1` |
| [#804](https://github.com/postfiatorg/postfiatl1v2/pull/804) | Switch: the admitting validator sends no copies | `POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1` |
| [#804](https://github.com/postfiatorg/postfiatl1v2/pull/804) | Switch: copies are sent without the link-key signature, and a receiver with the same switch accepts them | `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` |
| [#806](https://github.com/postfiatorg/postfiatl1v2/pull/806) | In the `block` event: delivery job write time and count, each voter's own timings for both rounds, and a `phase_split` for every round, empty ones included. In `receipt_confirmed`: a `receipt_wait` record with polls, store read time and the number of 750 ms sleeps | `POSTFIAT_VALIDATOR_SEND_TIMERS=1` |
| [#806](https://github.com/postfiatorg/postfiatl1v2/pull/806) | `link_signature_bench` example | `cargo run --release -p postfiat-node --features new-devnet-accounts --example link_signature_bench` |

Four things to know before using them:

1. **The two test switches work only when the chain id starts with `perf-rig-` or `local-`.** On any other chain they print one refusal line at start-up and behave as unset. `postfiat-testnet-1` is refused. A test network must be generated with such a chain id.
2. **Every setting is on only when its value is exactly `1`.**
3. **The timer setting is read by two processes.** The validator loop writes the `block` and `forward_send_timings` fields. The process that answers the client (`rpc-serve`) writes `receipt_wait`. Both need the setting.
4. **`key_lookup_ms` is non-zero only in a build with `new-devnet-accounts`,** which is the build the root-profile networks use.

With every setting unset the bytes on the wire and the event lines are the same as before; tests compare them with lines captured from main at `dcbd7e583`. Each pull request had five cross-model review passes and ended on a merge verdict.

### What is not merged

Branch [`perf/rig`](https://github.com/postfiatorg/postfiatl1v2/tree/perf/rig) holds the rig under `benchmarks/rig/`. `rig local up --validators 25` makes a root-profile network of any size on one machine with the r12 genesis settings; the repository had no tool for that above six validators. `rig cloud ...` rents tagged Vultr machines, with a watchdog and a spending cap. The cloud half has never been run against the provider. The branch has three known faults, listed on the [tracker](../status/payment-performance-tracker.md#known-limits-of-the-rig-branch). Its README says what is and is not proven.

### What has been measured

Figures and their limits are on the [tracker](../status/payment-performance-tracker.md#results-so-far). In short:

- **Bench.** One link signature takes 0.57 s. Twenty-four at once take 0.83 s of wall time and about 18 processor-seconds on 32 cores. Twenty-four vote signatures take about 5 ms.
- **Local cause test, 25 validators on one machine.** In the baseline the sign step of a per-peer send has a median of 3.1 s and a 90th percentile of 11.2 s, against 0.1 ms each for connect and write. With the signature skipped, five payments at once fall from 23.3 s to 7.2 s, and one payment at a time from 3.03 s to 2.57 s.
- **Not explained.** With the signature skipped a payment round is still about 1.5 s longer than an empty round on that machine.
- **Not measured.** Anything on rented machines under this plan. The 14.8 s and 1.2 s figures are still the ones from [17 December](../status/normal-payment-forwarding-20261217.md).

### What is in progress now

Claude is repairing the three rig faults, then making the first rented run with six machines, then the runs listed in section 4 of the plan, then the gate report. Track A starts after the gate.

## Next decision or action

No decision is asked of the reader. Decisions on the plan stay with Alexander. These three pieces are open and do not overlap with the work in progress. Each is on the tracker with its row number.

### 1. Repeat the cause test on the 25 machines used on 17 December (tracker row 8)

This is the most useful single result, because it is on other machines than the rig will rent and it can be compared directly with the 14.8 s series.

- Build main at or after `42300fb44` with `new-devnet-accounts`.
- Generate the network with a chain id that starts with `perf-rig-`.
- Set `POSTFIAT_VALIDATOR_SEND_TIMERS=1` on every validator and every `rpc-serve`.
- Run the 50-payment normal series three ways on the same machines: baseline; `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` on every validator; baseline again.
- Report the stage table of the [forwarding page](../status/normal-payment-forwarding-20261217.md) for each, the `forward_send_timings` medians, and 50 empty rounds with `phase_split`.
- If `POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1` is also run: with copies off, a payment admitted by a validator that is not proposing waits until that validator proposes. Send every payment, funding included, to the proposer.

Pass for the suspect, from the plan: skipping the signature removes at least half of the gap between a payment round and an empty round.

### 2. FastPay as merged: B1 (tracker rows 9 and 10)

- Close [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795).
- Then measure, one at a time, on six and on 25 rented validators, with the client beside the proxy and from a client about 230 ms away: the proxy's append log (`FASTPAY_OUTBOX_WAL_ENABLED`), one certificate check off the main thread, and the binary proxy-to-validator transport with votes-only apply.
- Votes-only apply is a rule 3 change. Its failure test: a validator that never saw the order must refuse the apply or fetch and verify the order first.
- Report upload and download bytes per payment and transport round trips, which the [latency specification](../specs/payment-latency-v1.md) asks for and no run has recorded.

This is the evidence the gate needs on whether FastPay applied can reach 1 s on 25 spread validators. Today it is 1.20 s there with no distance at all.

### 3. Three things seen in the local runs that need someone who knows the code

- **A FastPay step that never reaches a block.** On 25 validators, when a block follows a FastPay send within seconds, the step is applied by every validator and then left out of every later block, so its change cannot be spent. Seen twice on a local network; the mechanism is not found. The observation is on the [tracker](../status/payment-performance-tracker.md#a-fastpay-step-that-never-reaches-a-block). This is the first of the three to look at.
- **A fee quote refused while an earlier payment from the same account was pending.** `rpc_transfer_fee_quote_failed`, with the text "mempool dry-run blocked by stale pending … expected sequence 2, got 1", seen once with five payments in flight.
- **A validator admits 16 submissions a minute from one address.** Funding seven wallet pairs through one validator passed it and failed a series with `rpc_mempool_submit_rate_limited`. The rig now spreads funding. Whether 16 is the intended production value for a busy sender is a question for the fee and mempool specification.

### Constraints

- Nothing in this work touches the live validators or `postfiat-testnet-1`. Tests run on rented or local networks.
- A1, A2 and B2 are not to be started before the gate report.
- New results go on the [tracker](../status/payment-performance-tracker.md) in the pull request that carries them.

## References

- [Payment performance plan](../status/payment-performance-plan-20261217.md)
- [Payment performance tracker](../status/payment-performance-tracker.md)
- [Normal payment forwarding on 17 December](../status/normal-payment-forwarding-20261217.md) and [payment times on 17 December](../status/feature-payments-20261217.md)
- [Handoff of 17 December](2026-12-17___dravlic__payment_times_on_the_fresh_network_25_validators_and_review_of_speed_and_fee_changes.md)
- [Payment latency specification](../specs/payment-latency-v1.md)
- Send path: [`crates/node/src/validator_loop/send_path.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/42300fb44/crates/node/src/validator_loop/send_path.rs)
- Receipt path: [`crates/node/src/receipt_path_timers.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/42300fb44/crates/node/src/receipt_path_timers.rs)
- Bench: [`crates/node/examples/link_signature_bench.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/42300fb44/crates/node/examples/link_signature_bench.rs)
- Rig branch: [`perf/rig`](https://github.com/postfiatorg/postfiatl1v2/tree/perf/rig), `benchmarks/rig/README.md`
