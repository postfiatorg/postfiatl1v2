# Payment times on the fresh network, 25 validators, and a review of the speed and fee changes

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-17 UTC

## BLUF

On the fresh `postfiat-testnet-1` (r12) a fast payment now takes 1.1 s for a sender in Europe, against 5.9 s yesterday, and a normal payment 3.3 s, against 15.8 s: the speed changes of #783, #787 and #788 work. The half-second target for the fast payment is not reached yet, and on validators spread over three continents the fast payment stays at 1.1 s on six and 1.2 s on 25, while the normal payment rises from 4.0 s on six to 14.8 s on 25. I also reviewed the speed and fee code merged last night (#783, #787, #788, #789 and Task Node `24545d8e0`): the fee code is sound at its core, and three repairs are open with all checks passed. Main's red `wallet-and-proxy` check is green again. Status pages: [payment times](../status/feature-payments-20261217.md), [normal payment forwarding](../status/normal-payment-forwarding-20261217.md).

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Payment times on the live network and on rented validators on three continents (six and 25) | `fastpay`, `execution-and-state`; Network P0s | [#798](https://github.com/postfiatorg/postfiatl1v2/pull/798) merged (`dff556869`); 25-validator numbers measured, a follow-up pull request brings them onto the status pages | me: that follow-up; a browser beside the servers and the 200-send runs the gates ask for |
| 2 | The normal payment with the two switches off and on, and the forwarded payment's timeline | `execution-and-state`, `networking`; Network P0s | [#799](https://github.com/postfiatorg/postfiatl1v2/pull/799) merged (`4eee996f4`); 25 validators measured with both switches off and on | me: time the queue-to-send step; test the suspect for the slow block on 25 |
| 3 | Independent review of the speed and fee changes, with three repairs | `fastpay`, `execution-and-state`; Network P0s | [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796), [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797) open, all checks passed | your word on the three; your answer on the live durable-certificate mode |
| 4 | Library update for main's red `wallet-and-proxy` check | `wallet`; Network P0s | [#794](https://github.com/postfiatorg/postfiatl1v2/pull/794) merged (`f588f93ad`), main's check green | nothing |

## Current state

**Live network.** Last read 08:42 to 08:51 UTC through the Task Node's route: a fresh chain with the same name `postfiat-testnet-1`, new genesis (hash begins `ded9fc11`), height about 796, six active validators, the route reports release build `3b298d94` (r12), fee schedule v1 in force, the wallet proxy advertises the durable-certificate answer (`durable_enqueue=true`). Individual validator builds were not polled. Main is at `dff556869`; merged after the build the route reports: #790, #792 and my #794, #798, #799. The state of record stays [Current State](../status/chain-state-current.md).

What I touched live was ordinary use only: starter coins requested once for a fresh test wallet; 90 small operations of test coins between two test wallets of mine on `postfiat-testnet-1` through the Task Node's route, 09:00 to 10:07 UTC (one funding payment, four tries, 85 in the series); reads of the chain's status. No fault test, no load test, no change on a validator, none of the new switches touched. My Task Node account got a new wallet on the new network through the page's own set-up.

The rented test machines: 25, in New York, Oregon, London, Nuremberg, Singapore and other places, rented 08:49 to 08:51 UTC, deleted after the last series (the time is in the end-of-session note). They ran main `8df902e9c` with production timers; the sender and the wallet proxy shared one server in Europe.

### 1. `fastpay`, `execution-and-state`: payment times (Network P0s)

Task: `task_4271786d74a2705b07d0ec3d0fe2506e`. Pull request: [#798](https://github.com/postfiatorg/postfiatl1v2/pull/798), merged 11:57 UTC as `dff556869`. The 25-validator numbers follow in a second pull request.

Live, one at a time from a browser in Europe through the Task Node's route, 85 of 85 confirmed (ms):

| Step | Median | 16 Dec median | 90 of 100 | 95 of 100 | Longest | Tries |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Normal payment | 3,251.6 | 15,810.8 | 4,078.2 | 4,593.9 | 4,616.4 | 25 |
| Into FastPay | 4,015.7 | 6,658.7 | 5,113.0 | 5,113.0 | 5,113.0 | 5 |
| FastPay until stored (CERT) | 599.9 | not measured | 669.6 | 735.4 | 837.8 | 50 |
| FastPay until applied (APPLY) | 1,076.6 | 5,947.3 | 1,305.6 | 1,365.6 | 1,460.1 | 50 |
| Out of FastPay | 1,195.0 | 7,093.7 | 1,466.3 | 1,466.3 | 1,466.3 | 5 |

Yesterday's slowest fast payment took 178.8 s; today's slowest took 1.46 s. Collecting five signatures took a median 256.7 ms, of which the proxy needs 69.3 ms; the rest is the way from Europe to the servers and back, which a fast payment makes several times.

Against `docs/specs/payment-latency-v1.md`: no formal gate is passed or failed by these runs. The gates name other set-ups (r11 for G4 and G7, a browser in Ashburn, at least 50 sends for G7, a placed network for G12, and a 200-send run for the 99th percentile). Against the measured limits only: G7 (normal payment) met: median 3,251.6 / 4,000, 95 of 100 4,593.9 / 5,500, longest 4,616.4 / 8,500. G4 (FastPay applied) missed: median 1,076.6 / 500, 95 of 100 1,365.6 / 1,000. G12 (certificate stored) missed: median 599.9 / 300, 95 of 100 735.4 / 500.

Rented validators on three continents, direct route without the separate certificate storage call (APPLY clock, ms):

| | Fast payment, median | 90 of 100 | 95 of 100 | Longest | Tries | Into FastPay | Out of FastPay |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Six validators | 1,073.1 | 1,253.5 | 1,358.0 | 1,771.4 | 50 of 50 | 6,037.2 (10 of 10) | 881.3 (10 of 10) |
| 25 validators | 1,199.4 | 1,598.9 | 1,689.9 | 1,811.3 | 50 of 50 | 14,270 (10 of 10) | 1,130 (10 of 10) |

On 25, signatures took a median 407.3 ms and the apply call 713.8 ms. Yesterday's 25-validator median was 2.42 s. With `POSTFIAT_FASTPAY_HOT_PATH=1` on six: 50 of 50, median 1,110.5 ms, so no gain from that switch here. These runs used newer software than yesterday's and other machine types, so the change cannot be put down to one cause.

How it was checked: every send's timeline is in the result files of #798 and the follow-up; GitHub's 19 checks passed on #798.

### 2. `execution-and-state`, `networking`: the normal payment (Network P0s)

Task: `task_b290b20248425a2ed7957cbf97e1f488`. Pull request: [#799](https://github.com/postfiatorg/postfiatl1v2/pull/799), merged 11:43 UTC as `4eee996f4`. The 25-validator numbers follow in the same follow-up pull request.

Six validators on three continents, `PROPOSER_REFRESH_ENABLED` (proxy refresh) and `POSTFIAT_VALIDATOR_FAST_FORWARD` (faster forwarding):

| Six validators | Confirmed / tried | Median | 90 of 100 | Longest |
|---|---:|---:|---:|---:|
| Both switches off | 50 / 50 | 4.04 s | 5.55 s | 9.11 s |
| Proxy refresh only | 50 / 50 | 4.24 s | 5.55 s | 6.74 s |
| Both switches on | 50 / 50 | 4.24 s | 5.77 s | 6.44 s |
| Sent to another validator first, faster forwarding off | 22 / 22 | 8.80 s | 11.32 s | 12.94 s |
| Sent to another validator first, faster forwarding on | 22 / 22 | 8.24 s | 10.70 s | 10.75 s |

All 150 payments through the proxy reached the proposer first, also with refresh off, because FastPay's fleet status check already reads every validator's height. The forwarded payment's timeline: faster forwarding cut the median from arrival at the proposer to round start from 180 to 25 ms; the round took 2.18 and 2.15 s; the step from queuing to completing the send stayed at 2.24 and 2.26 s (longest 6.18 s). The logs do not split that step into signing, connecting and writing (`crates/node/src/validator_loop.rs` 2179-2209, 1326-1358, 540-606; `transport_protocol.rs` 557-615). Yesterday's ten-second handover did not repeat.

25 validators on three continents: both switches off, 50 of 50, median 14,799 ms, 90 of 100 within 18,448, 95 of 100 within 22,851, longest 24,634. Both switches on: 48 of 50 at the time of writing, median 14,105 ms, 90 of 100 within 18,309, longest 22,210. So on 25 the two switches change almost nothing.

A correction to 16 December: I put the slow normal payment on 25 validators down to payments reaching the wrong validator. All 100 payments matched today (50 on six, 50 on 25) reached the proposer first, so on 25 the wait is not routing; on the live six it was, and the live time is 3.3 s now.

Where the time goes, matched payment by payment to the proposer's log (median / 90 of 100, seconds, switches off; medians do not add up):

| Stage | Six | 25 |
|---|---:|---:|
| Client sends to proposer admits (approx.) | 0.247 / 0.405 | 0.238 / 0.439 |
| Admitted to round start | 0.155 / 0.275 | 0.289 / 0.528 |
| Round start to proposal built | 0.213 / 0.306 | 3.690 / 4.703 |
| Built to first vote phase complete | 0.918 / 1.105 | 2.219 / 4.252 |
| First votes to certificate, including the second vote | 0.903 / 1.158 | 3.061 / 3.865 |
| Certificate to round return | 0.294 / 0.916 | 0.534 / 4.762 |
| Round return to client receipt (approx.) | 1.260 / 1.999 | 2.283 / 4.759 |
| Whole round on proposer | 2.353 / 3.347 | 11.348 / 15.760 |
| Whole client wait | 4.040 / 5.555 | 14.799 / 18.448 |

No fixed timer sets the pace: all 100 rounds finished in view zero, and neither the 60 s heartbeat, the 120 s leader timeout nor the 20 s vote deadline was reached. The code that sets these times: the 250 ms poll in `validator_loop.rs` 1971-2004, 2179-2249, 2899-2984; building and signing the proposal in `transport_runtime.rs` 7253-7322, 7402-7512 (the proposal timer rose from 0.19 to 3.52 s, `mempool_proposals.rs` 5790-5888); the two voting passes in `transport_runtime.rs` 7525-7529, 7610-7752, 7935-8057, 6543-6550, 6632-6711. Cross-checks: an empty round on 25 takes about 3 s (2.76 s today at height 61; 3.19 and 2.96 s yesterday), so the number of votes alone does not explain it; deposits into FastPay show the same pattern (rounds 10.34 s on 25 against 3.41 s on six); certificate to round return took 4.23 s on ten hosts against 0.40 s on the other fifteen, which were a different machine type.

The suspect, not proven: before the round the proposer queues a separately signed copy of the payment for every other validator, 24 on 25 against five on six, and all 1,200 such sends on 25 completed after the proposal was built (`validator_loop.rs` 540-606, 1317-1355, 1380-1405, 2204-2209; `transport_protocol.rs` 557-616). The logs show the overlap but cannot separate processor load, storage waits, signature checks and network delay. The next test limits how many copies are signed at the same time, with the same delivery and voting rules.

How it was checked: 194 normal payments on six and 100 on 25, one at a time, all confirmed; block hashes and state roots agreed at every phase end; GitHub's checks passed on #799.

### 3. `fastpay`, `execution-and-state`: independent review of #783, #787, #788, #789 and Task Node `24545d8e0` (Network P0s)

Task: `task_d2fd053e2aff39ab5093da0d720d8a9c`. Pull requests: [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) (head `8422750c9`), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796) (head `6f29f8f4d`), [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797): all checks passed, open for your word.

What was read: the commits of #783 (`41f08fd8a`), #787 (`9d93213d9`), #788 (`9a5a86b3f`), #789 (`3b298d94f`) and Task Node `24545d8e0`; the main files were the wallet proxy's routing and certificate outbox (`rpc-routing.js`, `fastpay-certificate-outbox.js`), the node's lock files, forwarding and proposal code (`consensus_artifacts.rs`, `validator_loop.rs`, `mempool_proposals.rs`) and the fee code (`crates/node/src/fee_schedule_v1.rs`).

How: two separate reads of the code, line by line; one node test on a laptop; 3,600 votes measured on six validators on one server (200 payments per run, three runs); the new fee command tested with all four kinds of filing.

The result per area:

- **The FastLane certificate fee and its sponsor (#789).** Sound at its core. Under the new fees, Redeem, AnchorCheckpoint, Control and IssuerControl filings need a sponsor fee signature, and no shipped command produced one. #797 adds `postfiat-node fastlane-submission-fee-sign`; in the test all four kinds were refused without the fee and accepted with it. Nothing changes on the validators; whoever files needs the new command. Five minor points on the fee path, none of them harmful today, I give to you directly.
- **The proxy's durable-certificate mode and outbox (#783, #787).** The agreement check is still awaited before every vote and every apply, now shared between calls in flight at the same moment; grouped acknowledgements count only after their disk write; `test_fastpay_certificate_outbox.js` passes. #795 lets only one process write an outbox file. Two more points on the mode itself have no repair yet; I give them to you directly.
- **The validator's lock before signing (#788) and its cost per vote.** No fault found in the lock index. The extra disk write costs about 0.06 ms per vote. A vote reply took a median 174.2 ms before #788, 176.6 ms after it and 175.0 ms with `POSTFIAT_FASTPAY_HOT_PATH=1`; 164.3 ms of it is loading state, which is where speed can be won.
- **Forwarding from a non-proposer (#788).** No fault found: the same payments go to the same peers, proposer first, each peer once, on the normal bounded queue; the wake-up adds at most one extra tick. Measured in section 2.
- **The proposer refresh (#787).** #796 takes the proxy's chain height from what a quorum of validators reports, lets one fresh report move it by at most one block, and tries the next validator when the preferred one cannot be reached. Its effect on payment time is not measured on a network yet.
- **The binary connection (#787).** It is off on the live network today. One point has no repair yet; I give it to you directly.
- **The Task Node's session cache (`24545d8e0`).** One minor point, given to you directly.

The three points that have a repair, each in one line:

1. A command attaches the sponsor fee to a FastLane filing, so exits, anchors and control filings can be submitted under the new fees ([#797](https://github.com/postfiatorg/postfiatl1v2/pull/797)).
2. The certificate outbox holds an exclusive lock, so only one proxy process writes it ([#795](https://github.com/postfiatorg/postfiatl1v2/pull/795)).
3. The next-proposer choice uses the height that enough validators agree on, and another validator is tried when the preferred one does not answer ([#796](https://github.com/postfiatorg/postfiatl1v2/pull/796)).

Eleven more points have no repair yet: two of medium weight and nine minor. They are not in this public file; I give them to you directly. The points given to you directly on 16 December stay as they were.

The switches: the faster forwarding in the validators (`POSTFIAT_VALIDATOR_FAST_FORWARD`) I would turn on. `POSTFIAT_FASTPAY_HOT_PATH` is safe but gave no gain in my runs. The proxy refresh was not needed in my runs, since the fleet status check already supplies the height; if it is turned on, after #796. The binary connection: after its open point is repaired. The durable-certificate mode: off until its two open points are repaired (a question below, as it is on today).

Not settled:

- Whether the live wallet page already shows the new status word.
- How a validator turns on its binary listener and who it lets connect (the validator side was not read).
- Who files FastLane exits in practice (wallet, relayer, operator); repositories outside this one were not searched.
- Whether the Task Node runs more than one server process.
- `test_fastpay_hot_path.js`, `test_fastpay_rpc_v2.js` and `test_fastpay_durable.js` were not run in the review, and no Rust test was run for the speed changes. Nothing of the review was tried on the live network.
- A few more open questions on the fee path belong to the points I give you directly.

### 4. `wallet`: main's red `wallet-and-proxy` check (Network P0s)

Task: none. Pull request: [#794](https://github.com/postfiatorg/postfiatl1v2/pull/794), merged 10:12 UTC as `f588f93ad`. `npm audit` flagged Vite's development server; I updated Vite from 8.3.5 to 8.3.7 in the web wallet lockfile, with the range in `package.json` unchanged. Both audits were clean and all 496 tests, the build and the boundary and tunnel checks passed locally; all 19 checks passed on main at `f588f93ad`.

### Task Node: the four tasks of 16 December

The four tasks of 16 December (the signature library repair, the fee review, the 25-validator test, the live payment times) were recorded before the Task Node moved to the new network, and their proofs were sent before the move. Under the new network mode they cannot be answered or rewarded. "Port history" makes an archive of the old history and does not move open tasks; I did not press it. Today's three tasks are recorded on the new network.

## Next decision or action

Mine, in order:

1. The 25-validator numbers into both status pages, as a second pull request.
2. Time the queue-to-send step of a forwarded payment in detail: signing, connecting and writing separately.
3. The normal payment on 25 validators: test limiting how many copies are signed at the same time, with per-voter replies and the exact local recording time.
4. The tool for an operator to hand in a validator request, then adding validators one by one under traffic, with the payment speed at each size.
5. A browser beside the servers and the 200-send runs the gates ask for.
6. Repairs for the review points that have none yet, if you want them from me.
7. Then the older list: the #688 test, the #604 follow-ups.

Questions for you, with my lean:

1. Two targets: one for validators that sit together and one for a spread network, since community validators and users will not sit next to the server. I lean yes.
2. Does the network start with a few validators and let the others join, rather than all 25 at once as the written steps say? I lean yes: the slow block on 25 should be repaired before it grows to 25.
3. The live wallet proxy has the durable-certificate answer on, and my series used it. Can it go off until its two open points are repaired? I lean yes.
4. The order of the three repairs: #797 first, since FastLane filings under the new fees need it; then #795 and #796. I lean yes.
5. The four tasks of 16 December: can they be carried over to the new network, or shall I record them there again with the same proofs?

Still open from before:

- Is 300 s the right limit for catching up and for a lost leader (first asked 16 Dec).
- The 22 smaller points of the start steps (first asked 16 Dec).

## References

- Answers the merges since 16 December: [#783](https://github.com/postfiatorg/postfiatl1v2/pull/783), [#787](https://github.com/postfiatorg/postfiatl1v2/pull/787), [#788](https://github.com/postfiatorg/postfiatl1v2/pull/788), [#789](https://github.com/postfiatorg/postfiatl1v2/pull/789), [#790](https://github.com/postfiatorg/postfiatl1v2/pull/790), [#792](https://github.com/postfiatorg/postfiatl1v2/pull/792), [payment latency spec](../specs/payment-latency-v1.md), and the fresh start of `postfiat-testnet-1` with r12.
- Merged today: [#794](https://github.com/postfiatorg/postfiatl1v2/pull/794), [#798](https://github.com/postfiatorg/postfiatl1v2/pull/798), [#799](https://github.com/postfiatorg/postfiatl1v2/pull/799). Open: [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796), [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797). A follow-up with the 25-validator numbers comes as a second pull request.
- [Payment times on 17 December](../status/feature-payments-20261217.md), [Normal payment forwarding on 17 December](../status/normal-payment-forwarding-20261217.md), result files under `benchmarks/feature-payments/results/2026-12-17/`.
- Previous handoff: [16 December](2026-12-16___dravlic__fee_review_runbook_corrections_25_validator_tests_and_live_payment_times.md).
- Tasks: `task_4271786d74a2705b07d0ec3d0fe2506e`, `task_b290b20248425a2ed7957cbf97e1f488`, `task_d2fd053e2aff39ab5093da0d720d8a9c`.

## Not checked

- A browser beside the servers, as the targets ask; many payments at the same moment; how much each hop through the gateway, relay and proxy adds.
- The cause of the slow block on 25 validators: the suspect is not tested.
- The split of the queue-to-send step of a forwarded payment.
- The effect of #796 on payment time on a network.
- Each live validator's own build (only the route's report was read).
- Whether the live wallet page already shows the new status word.
- The open items of the review's "Not settled" list above.
- The sender and the proxy shared one server in the rented runs, and cross-machine times are approximate (clock probes up to 0.42 s round trip).

## On the map

Checked on the map at 13:07 UTC. #794, #795, #796, #797, #798 and #799 show there tied to their parts; #795 to #799 are also tied to their tasks, and #794 has none (small work). The three tasks show with their parts. The map also places #795 and #796 under `wallet-proxy`, and #797 under `validator-service` and `fastswap`.

## End of session (15:38 UTC)

- The 25-validator numbers are merged: [#801](https://github.com/postfiatorg/postfiatl1v2/pull/801) (`6fb040059`). Both status pages now hold them, with the stage table for the normal payment on 25 validators.
- The last series on 25 validators finished: with both switches on, 50 of 50, median 14.11 s, against 14.80 s with both off. So on 25 the two switches change almost nothing.
- One more series ran on the 25 validators with the durable-certificate mode on the proxy: the certificate was stored after a median of 0.52 s and the payment was applied after 1.22 s. Its result files are not in the repository yet.
- The rented machines were deleted at 14:18 UTC. None is left.
- The proofs of the three tasks are sent.
- From the stand-up: about 1 s is the target for a fast payment across continents, about 3 s for a normal payment on 25 validators. Mine next: prototype fixes for the normal payment on 25, starting with the test that limits how many copies a validator signs at once. The cause is not proven yet; what is measured is where the time goes.
- Still for your word: #795, #796 and #797. #797 first, since FastLane filings under the new fees need it. #802 changed the outbox file that #795 changes; I bring #795 up to date with main.
