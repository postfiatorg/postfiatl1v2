# Cause test on 25 machines, FastPay step repairs and FastPay on 25

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-18 UTC

## BLUF

I picked up the three pieces of the [handoff of 18 December](2026-12-18___goodalexander__payment_performance_step_1_state_and_pick_up_points.md). The cause test on 25 separate rented machines confirms the [gate report](../status/payment-performance-gate-20261218.md): a normal payment took a median 12.8 s with the per-peer link signature and 6.4 s without it, and with the signature off a payment round is as fast as an empty one (3.2 s against 3.4 s). The FastPay step that never reaches a block has two causes, each shown by a test, and two repairs open for your word. FastPay as merged, on the same 25 machines: 2.7 s until applied from Singapore with everything off, 2.5 s with the binary transport, 1.1 s beside the proxy, so the 1 s target is not reached from far away. Report: [link signature cause test](../status/link-signature-cause-test-20261218.md).

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Independent repeat of the cause test on 25 separate machines (tracker rows 8 and 9) | `consensus`, `execution-and-state`, `networking`; Network P0s | [#818](https://github.com/postfiatorg/postfiatl1v2/pull/818) merged (`bbc5716a8`); [#819](https://github.com/postfiatorg/postfiatl1v2/pull/819) open, checks not back | me: merge #819 when green; the 30 missing empty rounds |
| 2 | The FastPay step that never reaches a block: two causes, two repairs (tracker row 13) | `fastpay`, `consensus`; Network P0s | [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815) open, checks passed; [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816) open, checks not back after two added tests | you: your word on both (rule 3) |
| 3 | FastPay as merged, B1 (tracker rows 9 and 10) | `fastpay`, `wallet-proxy`; Network P0s | [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) merged (`a4445cb4f`), [#812](https://github.com/postfiatorg/postfiatl1v2/pull/812) merged (`9f3694438`); [#814](https://github.com/postfiatorg/postfiatl1v2/pull/814) open, checks not back; [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817) open, checks passed; 25 machines measured far and near | me: the runs not measured yet; you: when #817 may merge |
| 4 | The refused fee quote | `mempool-and-ordering`; Network P0s | [#811](https://github.com/postfiatorg/postfiatl1v2/pull/811) merged (`e8d0b1ba8`) | nothing |
| 5 | The 16 submissions a minute | `mempool-and-ordering`; Network P0s | answered from the code and service files; nothing changed | you: count per account? |
| 6 | The receipt-path timing test that fails on a busy runner | none (test of #806) | seen once, passed on repeat | you or me: a wider margin |

## Current state

Main is at `bbc5716a8` (13:55 UTC). Merged today, ours: #811 `e8d0b1ba8`, #812 `9f3694438`, #795 `a4445cb4f`, #818 `bbc5716a8`; yours: #813 `fbc39a3cd` (the gate report) and #810 `857c3a172`.

Nothing live was touched. Every run was on 25 rented machines (the same places and sizes as on 17 December; rented 09:09 UTC, deleted and verified at 13:37 UTC, both providers list zero) or on our build server. `postfiat-testnet-1` was not read or written. All runs on the rented machines used main `ba4881b97`, before #810.

### 1. `consensus`, `execution-and-state`, `networking`: the cause test on 25 separate machines (Network P0s)

Task: none. Pull request: [#818](https://github.com/postfiatorg/postfiatl1v2/pull/818), merged 13:07 UTC as `bbc5716a8`: the [status page](../status/link-signature-cause-test-20261218.md), the result files under `benchmarks/feature-payments/results/2026-12-18/spread-25-link-signature/` and tracker rows 8 and 9.

Done as your handoff describes it: `new-devnet-accounts`, chain id `perf-rig-20261218091113-b02bf4`, `POSTFIAT_VALIDATOR_SEND_TIMERS=1` on all 25 validators and all 25 `rpc-serve`, one validator per machine, the client beside the proxy, one payment at a time, proposer refresh off, fast forwarding unset. 50 normal payments per series: baseline (B1), `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` on all 25 (U; all 25 reported it on, none refused it), baseline again (B2). Empty rounds (E): 20.

| Series | Confirmed | Client wait, median | p90 | Proposer round, median |
|---|---:|---:|---:|---:|
| B1, signed | 50 of 50 | 12.786 s | 17.759 s | 10.414 s |
| U, signature off | 50 of 50 | 6.449 s | 8.362 s | 3.232 s |
| B2, signed again | 50 of 50 | 13.959 s | 20.627 s | 10.697 s |
| E, empty rounds | 20 | | | 3.352 s |
| 17 December, signed | 50 of 50 | 14.8 s | | 11.3 s |

- Against the pass line: (B1 − U) / (B1 − E) = 101.70%, (B2 − U) / (B2 − E) = 101.63%. Above 100% because U ended 0.120 s below E, less than the 0.283 s drift between the two baselines; read the two round times as close. If the 30 missing empty rounds had all been as fast as the fastest one (2,315 ms), the shares would be 88.68% and 89.06%.
- The sign step of a copy send, median: 22.4 s in B1 over all sends, 10.4 s for the admitting validator's first sends; 0 in U. Connect about 0.1 s and write about 0.1 ms in every series.
- Where the rest of the 6.4 s is: of U's wait, 2.3 s pass between the proposer's return and the client's receipt, about the same as in B1 (2.2 s). An empty round already takes 3.4 s on 25 machines, so 3 s also needs cheaper approval rounds.
- Repeat copies: with the signature off each payment was sent on 89 times where 24 are needed; the gate report counts about 91.
- Beside the gate report: it has 15.9 s on main, 5.9 s with the signature off, 5.5 s with #810, on 25 validators packed onto six hosts with two cores each and 10 payments per series. Mine is 25 separate machines with four cores each and 50 payments per series. Both point at the same cause.
- Checked: all 150 payments confirmed; at every checked boundary all 25 agreed on block hash and state root. GitHub's checks passed on #818.
- Short or not proven: 20 of the 50 empty rounds (the machines went on to FastPay); one layout, one-at-a-time payments, client beside the proxy only; the switch skips signing and checking together, so their costs cannot be split, and it says nothing about unsigned copies being safe; B2 payment 47 timed out at the client after 120 s and confirmed later, so it has no client time, and the cause of the wrong balance expectation in B2's restart is open; #810 was not measured on these machines.
- Outside review: `citadelculture` asked to put "20 of 50 planned empty rounds" beside the shares and to add a sensitivity line; both are in [#819](https://github.com/postfiatorg/postfiatl1v2/pull/819) (docs only, checks not back at 13:55 UTC).

### 2. `fastpay`, `consensus`: the FastPay step that never reaches a block (Network P0s)

Task: none. Two faults, each producing the tracker's observation, each with a test that fails before its repair. Both repairs touch what a validator proposes or signs, so both wait for your word under rule 3.

- [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815) "Let a later block carry a FastPay step that an earlier certified block left out", head `a74a33d32`, all checks passed. A proposer now also offers a step that an earlier certified block left out, while it is still valid on the new tip; no validator demands it, so a few holders cannot stop the chain. Test `fastpay_step_taken_by_every_signer_after_the_next_block_was_checked_is_anchored_later` on the six-validator fixture: before the change no later block carried the step; with it the next block does and all six accept it. The safety note and seven more failure tests are in the pull request. An independent read of the change found no path that applies a step twice and none where honest validators disagree; its three minor points were closed.
- [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816) "Keep a FastPay step's fence status anchored after pruning retires its fence", head `747e5dab1`. With FastPay pruning on (every new chain from height 1), `owned_fence_status` answered "anchored at H" only while the tip was H. The answer now comes from the anchor index once the ledger no longer holds the fence. Test `owned_fence_status_stays_anchored_after_pruning_retires_the_fence` fails on main at tip 3. Outside review: `citadelculture` asked for two more cases (a cold read from a checkpoint; an ordered recovery); both are tests now and pass on #816's code (`747e5dab1`, pushed 13:24 UTC, checks not back at 13:55 UTC; the earlier head was green).
- Which of the two hit your local run I cannot tell from here; one look at the block after the step decides it. My 25-machine runs on 17 December were not hit: all 120 fast payments reached a block. The gate report did not see it with #810.
- Not covered, as written in the pull requests: #815 leaves the order itself in place (a validator can still take a step after its vote); closing it touches vote records, so it needs a safety note first. #816 leaves an ordered recovery and a retained-history prune answering "not terminal"; that needs a lasting record. Both tested on six validators in the test setup only; not on 25, not installed anywhere.

### 3. `fastpay`, `wallet-proxy`: FastPay as merged, B1 (Network P0s)

Task: none.

- [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795) (one writer per outbox file) merged 10:31 UTC as `a4445cb4f`, after its red check and the outside review were answered.
- [#812](https://github.com/postfiatorg/postfiatl1v2/pull/812), the failure test for votes-only apply, merged 10:25 UTC as `9f3694438`: a validator that never saw the order refuses the votes alone and a wrong signature, neither changes balances or records, and the correct order sent twice is recorded once.
- [#814](https://github.com/postfiatorg/postfiatl1v2/pull/814), the counters: upload and download bytes and request/reply exchanges per payment on both hops, and an optional proxy log (`FASTPAY_TRAFFIC_LOG=1`, off by default). Head `00dfba42d`, checks not back at 13:55 UTC.
- [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817), the certificate checked once, off the main thread: `FASTPAY_VERIFY_ONCE_ENABLED`, off by default. On seven validators on one machine it takes the owner and vote check off the proxy's main thread (56.02 ms down to 0 per payment; the worker takes 38.06 ms); no end-to-end gain shown. Head `164e03bf6`, all checks passed. Open, because Track B merges after your word.

On the 25 rented machines, one payment at a time, 17 acknowledgements each; median until applied (95 of 100) and median until the certificate is stored at the proxy:

| Series | Payments | Applied | Stored at proxy | Proxy sends to validators |
|---|---:|---:|---:|---:|
| Sender in Singapore, all off | 25 of 25 | 2.708 s (3.142) | 1.279 s | 4.99 MB |
| Sender in Singapore, binary transport on | 20 of 20 | 2.486 s (2.852) | 1.241 s | 2.23 MB |
| Sender in Singapore, all off again | 20 of 20 | 2.569 s (2.768) | 1.245 s | 4.99 MB |
| Sender beside the proxy, all off | 20 of 20 | 1.067 s (1.319) | 0.398 s | 4.99 MB |

- The far sender sat on validator 23's machine in Singapore, 269 ms (first series) and 193 ms (next two) warm round trip from the proxy. Per payment the wallet sends 834 KB and receives 420 KB in 26 exchanges.
- The binary transport cuts the proxy's upload by 55%; in time it gives 83 ms against the repeat at the same round trip, about the size of the difference between the two all-off runs. None of the 65 far payments finished under 1 s; 6 of 20 near ones did.
- Beside the gate report: 2.24 s from 246 ms away and 1.36 s beside the proxy, packed layout, with #810. On 17 December, near, separate machines: 1.2 s.
- Checked: all 85 payments found in a block; all 25 validators agreed on block and state at the end of each series; every listener matched each setting.
- Short or not measured: series of 20 to 25, not 50; six validators not measured; the binary transport with the near sender, the append log and #817 not measured on rented machines; no steady 230 ms during the runs; the far sender shared a machine with a validator.

### 4. `mempool-and-ordering`: the refused fee quote (Network P0s)

Task: none. [#811](https://github.com/postfiatorg/postfiatl1v2/pull/811), merged 10:07 UTC as `e8d0b1ba8`. Reproduced in a single-node test: a payment already in a block but still on the pending list made the quote replay it and fail with "expected sequence 2, got 1", also for a different account. The quote now retries once without entries whose sequence the ledger already used; both accounts get the same quote before and after cleanup. Not proven: that this is what happened in your five-payment run. A direct submission in the same moment is still refused the same way; the confirmation path cleans up and retries. In my first 25-machine run the sender was refused a fee twice and asked again, on code without the repair; not checked whether it is this fault.

### 5. `mempool-and-ordering`: the 16 submissions a minute (Network P0s)

Task: none. 16 is the default of `--max-mempool-submit-per-peer`, counted per connection source address in `rpc-serve` (`rpc_serve_runtime.rs`), with 64 for all senders together at each validator. No generated service file sets either flag. So every wallet behind one proxy shares 16 attempts a minute at each validator: eight users sending two payments each use it up, and refused attempts count too. The flags are one number per process with no address selector. Files only; no live machine queried, no setting changed.

### 6. Outside any part: the receipt-path timing test

`validator_loop::tests::receipt_path::the_wait_gives_up_at_the_same_deadline_with_the_setting_off_and_on` (`crates/node/src/validator_loop_receipt_path_tests.rs:971`, from #806) allows 400 ms of slack on a 700 ms deadline. On #816's first run it ended after 1,309 ms on GitHub's busy runner, in a pull request that does not touch it; 469 other tests passed and it passed on repeat. It will fail other pull requests at random.

### One answer from the meeting of 17 December

Why it was slower than in earlier tests: the fast payment's 6 s on 16 December came from the proxy's agreement check before every payment, taken off the path by #783 on 16 December (1.1 s since, sender in Europe). The slow normal payment on 25 comes from the per-peer link signature, which uses the registered validator keys; the earlier tests signed with the faster kind. The first is measured before and after on the live network; the second is read in the code and fits the bench (0.57 s per signature); I did not run the older setup again.

### Task Node

Six task requests of `donravle` for today's work stayed "Queued" and produced no task: three on the older network since 08:58 UTC (`req_f14a090a`, `req_f2b23a85`, `req_810169da`) and three on the new network since 09:52 UTC (`req_cf67c86b`, `req_648d29c1`, `req_2a8d0c4e`). So today's work carries `Task: none`. The checks on the four tasks of 16 December and the three of 17 December were answered.

## Next decision or action

Mine, in order:

1. The FastPay switches measured to the end: six validators, the near sender with the binary transport, the append log, #817. Then the same far and near with #810's session setting on.
2. The normal payment with #810 on 25 separate machines, which the gate report could not rent.
3. The 30 missing empty rounds.
4. The second step for the missed block (refuse a FastPay apply after a vote), after your word on its safety note.
5. The lasting record for the status answer (#816's open cases).
6. Then the list of 17 December: the operator's tool for a validator request, a browser beside the servers.
7. The test of how the chain fills up over a month of running: I take it next week unless you want it elsewhere.

Questions for you, with my lean:

1. #815 and #816: may they merge? I lean yes.
2. #817: merge when the FastPay work may start? I lean yes, it is off by default.
3. #797 and #796, open since 17 December: I lean merge, #797 first, since FastLane filings under the new fees need it.
4. The submission limit: count per account instead of per address, keeping the total limit. Shall I prepare it? I lean yes.
5. May "stored at the proxy" be the moment the wallet shows a payment as final? I lean not yet: that mode still has two open points from the review of 17 December.

Still open from before:

- Start with a few validators and let the others join, rather than 25 at once (first asked 17 Dec).
- Switch the live durable-certificate answer off until its two open points are repaired (17 Dec).
- Is 300 s the right limit for catching up and for a lost leader (16 Dec).
- The 22 smaller points of the start steps (16 Dec).
- The map's newest code, or a way to load results into it (14 Dec).

## References

- Answers: [handoff of 18 December](2026-12-18___goodalexander__payment_performance_step_1_state_and_pick_up_points.md); beside: [gate report](../status/payment-performance-gate-20261218.md) (#813), [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810).
- Merged today: [#795](https://github.com/postfiatorg/postfiatl1v2/pull/795), [#811](https://github.com/postfiatorg/postfiatl1v2/pull/811), [#812](https://github.com/postfiatorg/postfiatl1v2/pull/812), [#818](https://github.com/postfiatorg/postfiatl1v2/pull/818). Open: [#814](https://github.com/postfiatorg/postfiatl1v2/pull/814), [#815](https://github.com/postfiatorg/postfiatl1v2/pull/815), [#816](https://github.com/postfiatorg/postfiatl1v2/pull/816), [#817](https://github.com/postfiatorg/postfiatl1v2/pull/817), [#819](https://github.com/postfiatorg/postfiatl1v2/pull/819), [#796](https://github.com/postfiatorg/postfiatl1v2/pull/796), [#797](https://github.com/postfiatorg/postfiatl1v2/pull/797).
- [Link signature cause test](../status/link-signature-cause-test-20261218.md), [payment performance tracker](../status/payment-performance-tracker.md), [payment performance plan](../status/payment-performance-plan-20261217.md).
- Previous handoff: [17 December](2026-12-17___dravlic__payment_times_on_the_fresh_network_25_validators_and_review_of_speed_and_fee_changes.md).

## Not checked

- #810 on separate machines; six validators for FastPay; the append log and #817 on rented machines; the binary transport with the near sender.
- 30 of the 50 empty rounds.
- The cost of signing apart from checking a copy.
- #815 and #816 on 25 validators; which of the two faults hit your local run.
- Whether the refused fee in my first run was the #811 fault.
- Any live machine's submission limits.
- The live network: not read today.

## On the map

Checked with the map at 13:58 UTC. Every pull request of today shows on it, tied to parts by the files it changes: #818 (`execution-and-state`, `fastpay`), #815 and #816 (`validator-service`, `fastpay`), #814 (`execution-and-state`, `fastpay`, `wallet-proxy`), #817 (`wallet-proxy`, `fastpay`), #812 (`validator-service`, `wallet-proxy`, `fastpay`), #811 (`validator-service`) and #795 (`wallet-proxy`, `wallet`, `fastpay`, with its task of 17 December). Where the map's parts differ from the ones I name above, mine say what the work is about and the map's say which files changed. None of today's pull requests has a task, for the reason under "Task Node". #819 shows without a part, because it changes only pages under `docs/status`.
