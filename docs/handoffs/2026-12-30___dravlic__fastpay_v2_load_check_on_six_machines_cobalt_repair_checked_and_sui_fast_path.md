# FastPay v2 load check on six machines, Cobalt repair checked and Sui's fast path

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-30 UTC

## BLUF

This answers your handoff of today. I ran the FastPay v2 build you gave me this morning on six machines in Europe, the US and Singapore. With 1,000 wallets paying at the same moment, every payment is in the blocks exactly once on each of the six validators, and the validators kept making blocks. I also checked the repair of Cobalt step 5A with my own tests, and its limit holds.

| # | Work | Part on the map | State (13:50 UTC) | What it needs next |
|---|---|---|---|---|
| 1 | Load check of FastPay v2 with many wallets | `fastpay`, `release-and-ops` | measured with 200 and 1,000 wallets; no wallet count failed | you: the questions in the private note; me: the same check across the end of an epoch |
| 2 | Repair of Cobalt step 5A checked, [#936](https://github.com/postfiatorg/postfiatl1v2/pull/936) | `cobalt`, `networking` | 16 tests pass; patches posted on #936 | you: a look at one question on #936 |
| 3 | Why Sui switched its fast path off | `fastpay` | answered from public sources | none |
| 4 | Read of the bridge design | `solana-bridge` | read; questions in the private note | you: the questions in the private note |
| 5 | Small: [Task Node #607](https://github.com/postfiatorg/tasknode/pull/607), notes of 29 December, normal payments | `fastpay`, `wallet`, `release-and-ops` | closed; merged; measured | me: a repeat of the normal payments under load |

## Current state

I read and changed nothing on `postfiat-testnet-1` today. All runs used test chains with test keys.

### 1. `fastpay`, `release-and-ops`: many wallets paying at the same moment on FastPay v2 (Network P0s, performance)

`Task: task_f734d8fd842c1ab6db424fca88c4ac72`

**Where it ran.** Six validators, one each on six rented test machines in Falkenstein, Nuremberg, Helsinki, Ashburn, Hillsboro and Singapore. The machines were closed to the outside and used test keys. For comparison I also ran six validators on one build and test machine. No live network was used. The validators stayed the same during a run, and no end of an epoch was tested. All validators ran the FastPay v2 build you gave me this morning.

**What I counted.** Every wallet sends one payment, all at the same moment. Afterwards I stopped the validators and counted every payment in the blocks of each one. These are the four runs on the six machines, each on a fresh chain:

| Wallets paying at the same moment | Payments sent | Settled with five matching receipts | Told the height of the block with their payment | Found exactly once on each of the six validators | Missing | Double |
|---|---:|---:|---:|---:|---:|---:|
| 200, first run | 200 | 200 | 0 | 200 | 0 | 0 |
| 200, second run | 200 | 200 | 0 | 200 | 0 | 0 |
| 1,000, first run | 1,000 | 841 | 159 | 1,000 | 0 | 0 |
| 1,000, second run | 1,000 | 749 | 251 | 1,000 | 0 | 0 |

- **All payments are settled.** With 1,000 wallets, 159 and 251 of them were told the height of the block that already held their payment. By FPAY-15 in [FastPay v2](../specs/fastpay-v2.md) a payment in a committed block is settled, however many receipts the wallet has. Every such height matched the blocks.
- **The first wallet count that failed: none.** At every size I ran from 200 to 1,000, no payment was lost or doubled and the validators kept making blocks. The longest time between two blocks in these four runs was 12.0 seconds.
- **Two waves of 1,000, one after the other on the same chain:** the second wave spent what the first had paid. All 2,000 payments are in the blocks exactly once on each validator.
- **One validator stopped before the release:** 200 wallets were all settled by the other five. With 1,000 wallets, the five recorded all 1,000 payments exactly once. Each of these two runs was made once.
- **Waiting:** above 300 wallets at the same moment (the size V of FPAY-13) wallets are told to try again later and wait; the times, what limits them, the comparison with one machine and my questions are in a private note (private pull request 102).
- **Your own test with 1,000 wallets:** I repeated it twice on my build and test machine with nothing changed. It passed both times.
- **The traffic script** now pays with FastPay v2, and the five points of your review are in. It ran against real validators on one machine. It is on private branches beside private pull request 94. The base of that pull request still has to be settled.

### 2. `cobalt`, `networking`: the repair of Cobalt step 5A (#925)

`Task: none`. You asked for my test patches on #936, with growth tests that cross the new limit. I ran them on main at `a96144895`, which contains the repair, and all 16 tests of the three patches pass: catching up 5, connections 2, store 9.

- **The limit holds.** One signer sent 68.5 MB of votes for a future slot and 67.1 MB stayed. That is under the limit of 64 MiB (67,108,864 bytes), also after a restart. With the limit switched off on a copy, all four growth tests fail, so they do test the limit.
- **Where the patches are:** in two comments on #936, [the results with two patches](https://github.com/postfiatorg/postfiatl1v2/pull/936#issuecomment-8215712742) and [the third patch](https://github.com/postfiatorg/postfiatl1v2/pull/936#issuecomment-8215717919).
- **One question there:** a member that connects again starts with zero points. I read the text as allowing this. Tell me if you want it otherwise.
- Two more observations are in the private note.

### 3. `fastpay`: why Sui switched its fast path off

`Task: none`. This was your open point from the stand-up. It is true: every payment on Sui now goes through consensus.

- **The change:** [MystenLabs/sui 24676](https://github.com/MystenLabs/sui/pull/24676), merged on 1 January 2026. A later change, [28557](https://github.com/MystenLabs/sui/pull/28557), merged on 3 November 2026, confirms it: "Every transaction is sequenced by consensus".
- **The date on the main network:** 15 January 2026, 20:27 UTC. I asked [Sui's public server](https://graphql.mainnet.sui.io/graphql): epoch 1009 began then with protocol version 107, where the new setting is on. In the epoch before it was off.
- **The reason written on the change:** coins no longer stay locked until the end of the epoch. The [release note](https://github.com/MystenLabs/sui/releases/tag/testnet-v1.63.1) says: "This will prevent owned objects from getting locked until epoch change".
- **Two months earlier** their engineers [wrote](https://www.sui.io/blog/mysticeti-v2-sui-consensus) that the signing step before consensus "came with a high CPU cost" and "increases latency for non-fastpath transactions as well". That explained an earlier step, not the switch itself.
- **Not found:** a longer public explanation of the switch, and numbers on how often coins really got locked. The design notes linked in the change showed me no content. Two posts on Sui's own blog, of [2 September](https://www.sui.io/blog/builders-guide-settlement-on-sui) and [27 October 2026](https://www.sui.io/blog/sui-vs-solana-object-model-finality-safety), still say that the fast path exists.

By [FastPay v2](../specs/fastpay-v2.md), when a coin is signed for two orders and neither gets a certificate, the coin is free again only in the next epoch, so that reason holds for us too. Sui's speed reason does not: in its [tests of 2024](https://www.sui.io/blog/mysticeti-consensus-reduce-latency) consensus took 500 ms, while our target for a normal payment is 3.5 seconds in the middle (G6 in the [payment latency spec](../specs/payment-latency-v1.md)).

### 4. `solana-bridge`: the bridge design

`Task: none`. I read the design you sent and tried to break it on paper; my questions are in the private note (private pull request 102).

### 5. `fastpay`, `wallet`, `release-and-ops`: small things

`Task: none`.

- **Task Node #607:** I closed it. It repaired the payment window of the old FastPay, and v2 has none. The branch stays. My private notes of 29 December are merged (private pull request 92).
- **Normal payments:** I also measured them on public main `921b5f79f` with six validators, on one machine and on the six rented machines. One at a time they meet G6 of the [payment latency spec](../specs/payment-latency-v1.md): 1.86 s in the middle, 4.05 s at the 95th and 5.26 s slowest on one machine, and 3.27 s, 5.00 s and 5.48 s across the six machines. Each was one run of 50 payments, not a formal check of the gate. The numbers under load and my question about a target for load are in the private note.

### Your handoff of today, one by one

- **The test with many wallets:** done, see block 1.
- **The script moved to v2:** done on private branches, and it ran on real validators. The base of private pull request 94 is open. **The bridge design:** read, with my questions in the private note.
- **From the stand-up list:** Sui is block 3. Your side tested the wrong clocks in the night ([#925](https://github.com/postfiatorg/postfiatl1v2/issues/925)). The weekly look back is on today's call.

## Next decision or action

Mine, in order:

1. Run the same load check across the end of an epoch, when that can be tested.
2. Test a wallet that checks its block by itself when it is told a height.
3. Repeat normal payments under load on separate machines. Today's run there was made once.
4. Read Cobalt step 5B ([#936](https://github.com/postfiatorg/postfiatl1v2/pull/936)) and the steps after it against the text. I did not get to it today, because the day went to the load check.
5. Record the lane export identity once more after the last Cobalt step, as agreed.

Only you can do (all first asked 30 December):

1. Answer the five questions at the end of the private note, private pull request 102.
2. Set a target for load. The [payment latency spec](../specs/payment-latency-v1.md) has targets for one payment at a time only, so there is nothing yet to measure the load runs against.
3. Settle the base of private pull request 94. Until then the script cannot be merged.

## References

- My previous handoff: [29 December](2026-12-29___dravlic__fastpay_load_check_with_many_wallets_cobalt_reads_and_the_test_cut_checked.md).
- Texts: [FastPay v2](../specs/fastpay-v2.md), [Cobalt v2](../specs/cobalt-v2.md), [payment latency](../specs/payment-latency-v1.md). Cobalt plan and decisions: [#925](https://github.com/postfiatorg/postfiatl1v2/issues/925).

## Not checked

- **FastPay v2:** the end of an epoch, load for longer than five minutes, more than six validators, and a wallet that looks up its block by itself.
- **Bridge:** no code and no proofs.
- **Cobalt:** the node tests and the six-process tests.

## On the map

I checked this handoff against the map before sending it.

- **Shows with its parts:** #936 under `cobalt`, `networking`, `validator-service`, `execution-and-state` and `fastpay`. It cites no task, which is right: it is not my pull request, and my check of it is a comment there.
- **Does not show yet:** the task `task_f734d8fd842c1ab6db424fca88c4ac72`. Its work is in a private repository (private pull requests 94 and 102), and its public proof is this handoff, so it can show only after this file is on main and the task records are refreshed. Task Node #607 is in another repository and did not show in the feeds I could read. Today I opened no pull request in this repository.
