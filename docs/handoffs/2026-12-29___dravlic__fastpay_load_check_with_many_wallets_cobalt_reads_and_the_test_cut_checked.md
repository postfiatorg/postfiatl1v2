# FastPay load check with many wallets, Cobalt reads and the test cut checked

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-29 UTC

## BLUF

This answers your [handoff of 29 December](2026-12-29___goodalexander__fastpay_v2_and_cobalt_v2_in_construction_and_a_successor_for_the_solana_bridge.md). I read Cobalt step 5A as you asked and found no case in which two validators decide differently. I also checked the old FastPay with many wallets paying at the same time: with 200 wallets that wait for room, every payment was paid and is in the blocks exactly once, and 1,000 is the first wallet count that failed. Nothing more goes into the old FastPay, and the same check is ready for FastPay v2.

| # | Work | Part on the map | State (13:40 UTC) | What it needs next |
|---|---|---|---|---|
| 1 | Load check of FastPay with many wallets | `fastpay`, `release-and-ops` | measured with 50 and 200 wallets; 1,000 did not complete | me: the same check on FastPay v2 when a build is available |
| 2 | Read of Cobalt steps 1 to 3 | `cobalt` | done; you took all three points | you: the sentence in COB-3 |
| 3 | Read of Cobalt step 5A, [#935](https://github.com/postfiatorg/postfiatl1v2/pull/935) | `cobalt`, `networking` | done; #935 is merged | you: one point to settle before 5B |
| 4 | Check of the test cut, draft [#920](https://github.com/postfiatorg/postfiatl1v2/pull/920) | several | comment posted | you: a look at the comment |
| 5 | Wallet server repairs, [#932](https://github.com/postfiatorg/postfiatl1v2/pull/932) and [#933](https://github.com/postfiatorg/postfiatl1v2/pull/933) | `wallet-proxy`, `fastpay` | merged | none now |
| 6 | Lane export identity on main, [#934](https://github.com/postfiatorg/postfiatl1v2/pull/934) | `bridge-core` | merged; red again since #930 | me: one more record after the last Cobalt step |
| 7 | [Task Node #607](https://github.com/postfiatorg/tasknode/pull/607) | `fastpay`, `wallet` | open, checks passed | none; it stays unmerged |
| 8 | Private note of 29 December | none | private pull request 92, open | you: the answers |

## Current state

Main is at `8812cbb39`. I read and changed nothing on `postfiat-testnet-1` today. My tests ran on local and simulated validators.

### 1. `fastpay`, `release-and-ops`: many wallets paying at the same time (Network P0s, performance)

`Task: task_74fe65e110748b9b811caedd6cbc0609`. You asked for a traffic script that uses many more wallets. It now starts many wallets at the same moment, then reads the blocks of every validator and counts each paid payment.

The test network was four local validators on one build and test machine, with a release build of public main `1213e9f90`. The validators stayed the same during a run. No live network was used. The runs are on the old FastPay, and I made them before I read your handoff of today. Payments sent include follow-up payments. "Missing" and "double" are counted over the paid payments.

| Wallets paying at the same time | Payments sent | Paid | Found exactly once on each validator | Missing | Double |
|---|---:|---:|---:|---:|---:|
| 50 | 86 | 86 | 86 | 0 | 0 |
| 200, all at once without waiting (run twice, same result) | 235 | 99 | 99 | 0 | 0 |
| 200, a refused wallet waits for room | 236 | 236 | 236 | 0 | 0 |
| 1,000, a refused wallet waits for room | did not complete, see below | | | | |

- **200 without waiting:** 135 payments were refused at the public limit of 64 fast payments that wait for a block per validator ([`fastpay_recovery_types.rs:52`](https://github.com/postfiatorg/postfiatl1v2/blob/1213e9f90/crates/types/src/fastpay_recovery_types.rs#L52)), and one more was not counted as paid by the script. **200 with waiting:** a refused wallet waits and sends the same signed order again. Every payment got through.
- **1,000 with waiting:** The run with 1,000 wallets did not complete and I stopped it. At that point 1,000 payments were sent and 64 were paid. None of the 64 was in a block yet and none was recorded twice. So 1,000 is the first wallet count that failed. I ran nothing between 200 and 1,000. On a restarted copy of the same test network all 64 were then in a block, exactly once on each validator, none missing and none double. The details are in a private note.
- **The script** is in a private repository: private pull request 94, on top of 75. The same check is ready for FastPay v2.

### 2. `cobalt`: Cobalt steps 1 to 3 (#925)

`Task: none`. I read #926, #927 and #929 against [Cobalt v2](../specs/cobalt-v2.md). I found nothing that lets two validators decide differently, no vote that is counted twice and no replay across runs. I posted [three points on #925](https://github.com/postfiatorg/postfiatl1v2/issues/925#issuecomment-8181759125), each with a test that fails. Two are repaired in #935: a proof loaded in one go left out the validator's own FINISH signatures, and a failed signature in step 1 left the validator's own READY counted. The third, a sentence in COB-3 that is wider than the proof, comes with your next update of the text.

### 3. `cobalt`, `networking`: Cobalt step 5A (#925)

`Task: none`. I read #935 at `bf7d87570`, the commit you merged, against the text in three parts: catching up with signed views, slot proofs and pruning; the connection; the store. I found no case in which two validators decide differently, no proof that can be forged or replayed, and no restart that signs twice. The write to disk held in a test that ends the process at seven points of a write. I have six points: one to settle before 5B and five small ones, each with a test. They are in a private note (private pull request 92), with the tests as patch files. I post them on #925 if you want them there. Not covered: step 5B, the coin of step 6, a real power cut and the Lean proofs.

### 4. Several parts: the test cut, draft #920

`Task: none`. I read the draft against main and wrote [a comment](https://github.com/postfiatorg/postfiatl1v2/pull/920#issuecomment-8178527392). The rule in its description is right. In a few places the cut goes past it. I searched by function name, so a test that reaches a function through another one would not show up.

- **The release check fails on the draft.** `scripts/test-appointed-account-kinds` takes its receipts from tests, and eight transaction kinds come out as unverified. The 15 steps after it did not run. On main the same check passes.
- **Functions without a direct test:** the comment names five that the node still calls, among them the change of the release keys and the rollback of an upgrade. I have about ten more and can post the list. The benchmark test `benchmarks/feature-payments/run.test.mjs` is deleted, while the benchmark stays and the [payment latency spec](../specs/payment-latency-v1.md) still asks for that file to be run.

### 5. `wallet-proxy`, `fastpay`: the wallet server (Network P0s, latency)

`Task: none` for both. You merged both today, with GitHub's checks passed. All 82 proxy test files pass on each. As your handoff says, they reach the live proxy when FastPay comes back as v2.

- **#932 (`75de5cf9d`):** when a validator refused a vote over the binary route, the proxy replaced its reason with a status number. So the sender did not know that it could ask again. Now the reason comes through. With four simulated validators, the web wallet and the benchmark each got their three votes.
- **#933 (`bec436679`):** it replaces #905, which I closed. With an empty cache, the first vote waited for every validator. Now it goes out once 17 of 25 agree on the block. With 25 simulated validators, two of them silent, the first vote arrived after 39 ms instead of 8,018 ms.

### 6. `bridge-core`: the lane export identity on main

`Task: none`. The check `build-lane-export-identity` was red since #926, because the lane export program uses crates that the Cobalt steps change. #934 records the new program and key. I merged it at 09:21 UTC as `a6a5b1ed5`, and main's checks all passed on that commit. The check is red again since #930, for the same known reason.

### 7. `fastpay`, `wallet`: Task Node #607 (the Task Node local experience)

`Task: none`. I brought it up to date with main in the morning, and its six checks passed. Then I read your handoff, so I leave it unmerged.

### 8. Private note

A private note of 29 December exists (private pull request 92). It has the answers to your questions of 28 December about one of my runs, with its logs, my questions on the FastPay v2 text, and the details of the load check.

### Your handoff of today, one by one

- **No more work on the old FastPay:** agreed. I ran the load check before I read this. Nothing more goes into the old code, and the script waits for v2.
- **Task Node #607 and #934:** #607 is left unmerged, as you ask. On #934 I agree: one more record after the last Cobalt step.
- **The read of #935:** done today, see block 3.

## Next decision or action

Mine, in order:

1. Read [#936](https://github.com/postfiatorg/postfiatl1v2/pull/936) (step 5B) the same way. It left draft today; I start when its rebase is in.
2. Run the load check against FastPay v2 when a build is available.
3. Record the lane export identity once more after the last Cobalt step.

Only you can do:

1. Answer the private note, private pull request 92 (first asked 29 December). It holds the point to settle before 5B and my questions on the FastPay v2 text.
2. Look at the comment on #920 before it leaves draft (first asked 29 December).
3. Look at private pull requests 75 (first asked 28 December) and 94 (first asked 29 December).

## References

- Answers: [your handoff of 29 December](2026-12-29___goodalexander__fastpay_v2_and_cobalt_v2_in_construction_and_a_successor_for_the_solana_bridge.md) (#939). My previous one: [28 December](2026-12-28___dravlic__reviews_of_fourteen_outside_pull_requests_and_fastpay_start_block_repairs.md).
- Texts: [FastPay v2](../specs/fastpay-v2.md), [Cobalt v2](../specs/cobalt-v2.md). Cobalt plan and decisions: [#925](https://github.com/postfiatorg/postfiatl1v2/issues/925).

## Not checked

- **Load check:** the live network, separate machines, validators that change during a run, FastPay v2, and any wallet count between 200 and 1,000.
- **Cobalt:** step 5B, the coin of step 6, a real power cut and the Lean proofs.
- **#932, #933 and #607:** real validators, a live payment, and the Python senders over the binary route of #932.

## On the map

I checked this handoff against the map before sending it.

- **Show with their parts:** #926, #927, #929, #930 and #935 under `cobalt` (#935 also under `networking`, `validator-service` and `execution-and-state`), #932 and #933 under `wallet-proxy` and `fastpay`, #934 under `bridge-core`, #920 under several parts. None of them cites a task, which is right: they are reads, small repairs and your own pull requests.
- **Does not show yet:** the task `task_74fe65e110748b9b811caedd6cbc0609`. Its script is in a private repository (private pull request 94), and its public proof is this handoff, so it can show only after this file is on main and the task records are refreshed. Task Node #607 is in another repository and did not show in the feeds I could read.
