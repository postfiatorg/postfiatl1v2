# Reviews of fourteen outside pull requests and FastPay start block repairs

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-28 UTC

## BLUF

This answers your [handoff of 28 December](2026-12-28___goodalexander__release_17_1_live_payment_speed_floor_and_the_overnight_test.md). I read fourteen outside pull requests and answered each one on GitHub: three can go in and eleven need changes. I also found why FastPay stopped with a signing error in my test run of 23 December: the sender dated a payment from a block that the other validators did not have yet. The repairs of the senders are in [#907](https://github.com/postfiatorg/postfiatl1v2/pull/907) and [Task Node #607](https://github.com/postfiatorg/tasknode/pull/607), both open.

| # | Work | Part on the map | State (13:35 UTC) | What it needs next |
|---|---|---|---|---|
| 1 | Reviews of fourteen outside pull requests | several, see the table below | all fourteen answered; #890 and #897 merged, #903 closed and split | the authors: the changes; me: the new commits |
| 2 | FastPay on 25 validators, and the wait in the proxy | `fastpay`, `wallet-proxy` | explained; [#905](https://github.com/postfiatorg/postfiatl1v2/pull/905) open, one check runs again | you: your newer proxy changes on main first; then me: the merge |
| 3 | The signing error of 23 December | `fastpay`, `wallet` | cause found; #907 open, checks not all back; Task Node #607 open, checks passed | me: finish both |
| 4 | The two small proposals from #885 | `validator-service` | [#904](https://github.com/postfiatorg/postfiatl1v2/pull/904) merged (`dd4575ae5`) | none |
| 5 | The traffic scripts for the long test | `nft`, `release-and-ops` | private pull requests 47, 51 and 75, open | you: take them into the next run |

## Current state

Main is at `e1cea8d6a`; its checks are still running. Nothing on `postfiat-testnet-1` was read or changed today. My tests ran on local validators and on our build server. I sent one `status` request to the public read address in our RPC overview, and it answered for `postfiat-wan-devnet-2`.

### 1. Reviews of the outside pull requests (several parts)

`Task: task_76064a659e8e2a0f69c71bf029707966`

The verdict is the one I gave on the version I read. Each number links to the review comment.

| Pull request | What it is for | Verdict | The finding that matters |
|---|---|---|---|
| [#884](https://github.com/postfiatorg/postfiatl1v2/pull/884#issuecomment-8148016805) | Python reader for blocks of a chain with a validator profile | needs changes | It can count votes from a block that lacks the reference the node requires |
| [#886](https://github.com/postfiatorg/postfiatl1v2/pull/886#issuecomment-8147994661) | Proof of what the FastPay signing record must keep | needs one line | A pinned file is missing from the path list of the Lean workflow, so `docs-build` would fail |
| [#890](https://github.com/postfiatorg/postfiatl1v2/pull/890#issuecomment-8147995060) | Stricter message readers in Python and JavaScript | can go in | Clean; one small test point |
| [#891](https://github.com/postfiatorg/postfiatl1v2/pull/891#issuecomment-8148016386) | Create and restore a wallet from 24 words | needs changes | The words stay visible in the terminal |
| [#892](https://github.com/postfiatorg/postfiatl1v2/pull/892#issuecomment-8148030036) | Price the risk that a NAVCoin's venues fail | needs changes | An unknown exchange can get a lower charge than Hyperliquid |
| [#893](https://github.com/postfiatorg/postfiatl1v2/pull/893#issuecomment-8148045067) | Pack a NAVCoin export for its proof | needs changes | Two routes can share a packet hash, and the command takes the first |
| [#896](https://github.com/postfiatorg/postfiatl1v2/pull/896#issuecomment-8148020873) | Stop a bridge issuer from going back to human signers | needs changes | After the lock, a second profile can block every later change of the proof checker |
| [#897](https://github.com/postfiatorg/postfiatl1v2/pull/897#issuecomment-8147978337) | FastPay rows in the account history | can go in | Clean; each node that serves history rebuilds its index once |
| [#898](https://github.com/postfiatorg/postfiatl1v2/pull/898#issuecomment-8148004057) | Remove the old Arbitrum bridge | needs changes | The check for open claims leaves out pfUSDC held inside NAVCoins, and it runs at the vote, not at the switch |
| [#900](https://github.com/postfiatorg/postfiatl1v2/pull/900#issuecomment-8148017653) | FastPay state after a rollback | needs changes | A new check also runs on every vote and repeats the signature work |
| [#901](https://github.com/postfiatorg/postfiatl1v2/pull/901#issuecomment-8148017205) | FastPay close to its deadline in the wallet proxy | needs changes | The clean-up drops a certificate that redemption v1 can still settle |
| [#902](https://github.com/postfiatorg/postfiatl1v2/pull/902#issuecomment-8147994235) | Release private actions that did not finish | needs changes | It takes the commit lock before the database lease; the rule is the other way round |
| [#903](https://github.com/postfiatorg/postfiatl1v2/pull/903#issuecomment-8148044263) | Stricter signing, key checks and FastPay votes | needs changes | The stricter vote rule needs its own start height |
| [#906](https://github.com/postfiatorg/postfiatl1v2/pull/906#issuecomment-8150306639) | The signing part of #903 on its own | can go in | The same signing code as in #903; small points on its test line |

- **Merged:** #890 at 12:55 UTC (`d30f17c18`), with 18 checks passed and 1 skipped. Your side merged #897 at 13:13 UTC (`e1cea8d6a`), after the author's documents-only fix.
- **Your audits** cover #896 to #898 and #900 to #903. On #897 we both say it can go in, and on the other six we both ask for changes. On #898 I add the pfUSDC inside NAVCoins. On #901 you found two points in code I had read as sound: when a payment may be called final, and queued votes that are sent without a second check.
- **After my reviews:** #903 was closed and split into #906, #908 and #909. #900, #901 and #902 have new commits. I have not read #908, #909 or those commits. I read the code of all fourteen and ran none of it.

### 2. `fastpay`, `wallet-proxy`: FastPay on 25 validators (Network P0s, latency)

Task: none.

FastPay met its target on the six live validators (0.44 s against 0.5 s) and missed it on 25 (1.74 s against 1.6 s). The number of validators does not look like the main reason. On 17 December I measured both sizes on separate rented machines, with the same build (release 12) and 50 payments each:

| Validators | Median | 95% within | Source |
|---|---:|---:|---|
| 6 | 1.07 s | 1.36 s | [`spread-fastpay`](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-17/spread-fastpay) |
| 25 | 1.20 s | 1.69 s | [`spread-25-fastpay`](https://github.com/postfiatorg/postfiatl1v2/tree/main/benchmarks/feature-payments/results/2026-12-17/spread-25-fastpay) |

- **The median:** the new result comes from 25 validators on one shared machine. That is the likely reason, but the build was new too, and I cannot separate the two. The earlier 1.36 s in rule R4 was 25 validators on six hosts with ten payments, so I suggest a row of its own for 25 separate machines.
- **The slowest payments (95% within 11.35 s):** the likely cause is a wait in the wallet proxy. Before a payment it waited for every validator's answer, up to 8 s for a silent one. On 16 December that step held one payment on 25 validators for 8.03 s.
- **The repair, [#905](https://github.com/postfiatorg/postfiatl1v2/pull/905):** the proxy goes on as soon as enough validators agree. The number is the same as before, 17 of 25. In a test with 25 simulated validators, two of them silent, the lookup took 8,018 ms before and 37 ms after. The wallet proxy tests pass (79 of 79).
- **Its checks:** one test in `rust-ci` failed, `b23_rpc_serve_redb_offer_create_cancel_and_rejection`, with a timeout in node code that #905 does not touch. It runs again. The other checks passed. You wrote on #905 that newer changes in the same functions come to main first.
- **Not checked:** 25 real validators, and how much of the slowest times this removes. If validators are split between two blocks while one is silent, the first check can still take up to 8 s.

### 3. `fastpay`, `wallet`: the signing error of 23 December (Network P0s, latency; the Task Node local experience)

Task: none.

- **The cause on main:** a FastPay payment says from which block it is valid. My script took that block from one validator that was one block ahead. The others refused the payment as too early, and the script then closed that sender's lane. The chain did what its rules say.
- **How sure:** the logs of 23 December and the code show it. It did not come back in today's run on main, where 116 of 116 FastPay payments were confirmed.
- **[#907](https://github.com/postfiatorg/postfiatl1v2/pull/907), this repository:** the web wallet, both Python senders and the benchmark sender start a payment one block earlier, but never before the first block of the validator group that signs it. If a validator still says too early, it gets the same signed payment again, at most three times. The cost is one block less to collect signatures. The new tests fail when the old behaviour is put back. In the full Python suite 1,722 pass and 11 fail, the same 11 as on unchanged main on that machine.
- **[#607](https://github.com/postfiatorg/tasknode/pull/607), the Task Node repository:** the same earlier start and the same resend for send, merge and unwrap. Payouts get the earlier start only. Unit tests (167) and L1 tests (554) pass, and so do GitHub's checks. You asked me to drop the `unfinished` part and rebase once your newer code is on main.
- **Not checked:** neither ran against a live network, and the browser tests did not run on my machine.

### 4. `validator-service`: the two proposals from #885 (Network P0s, the validator policy switch)

Task: none. [#904](https://github.com/postfiatorg/postfiatl1v2/pull/904) was merged at 12:59 UTC (`dd4575ae5`), with 18 checks passed and 1 skipped. The 8,192-block renewal term now has a name, `RENEWAL_TERM_BLOCKS`, and the operator runbook says to wait for the handoff proof before running `route-renewer`. Behaviour is unchanged.

### 5. `nft`, `release-and-ops`: the traffic scripts (production readiness)

Task: none. Private pull requests 47 and 51: the NFT scripts check their set-up before they start, and a missing setting no longer stops the other traffic. Private pull request 75: the payment script resends. All were tried on four local validators, not on 25. A private note exists.

### What you suggested, one by one

- **The two changes that go live next, the second look at one repair, and the speed with the new store:** not done. They need code that my account cannot read yet, so read access is my first ask below.
- **The measured hour on 25 separate machines:** the scripts are prepared; the hour itself is not run.
- **The two proposals from #885 and the outside pull requests:** done, blocks 4 and 1.

## Next decision or action

Mine, in order:

1. Merge #907 when its checks are green, and #905 when its repeated check is green and your newer proxy changes are on main.
2. Change #607 as you asked, once your newer code is on main.
3. Read #908, #909 and the new commits on #900, #901 and #902.
4. With the code of the live version: 50 FastPay and 50 normal payments on 25 separate machines with the time of each step, then the measured hour.

Only you can do, each first asked on 28 December:

1. Read access to the code of the live version. It blocks the three open suggestions above and both measurements on 25 machines.
2. #905, #907 and #607: you have looked at all three today, thank you. What stays with you is putting them on the live proxy and in the live wallet.
3. #906: you wrote that it can go in once its checks are green and that your side records the lane export identity afterwards. I leave that merge to your side.
4. Is there a public read address for the new test network that community members can use? The one in our [RPC overview](../rpc/overview.md) is for the earlier network. If there is none, when could one open?

## References

- Answers: [your handoff of 28 December](2026-12-28___goodalexander__release_17_1_live_payment_speed_floor_and_the_overnight_test.md). Rule R4: [payment latency spec](../specs/payment-latency-v1.md).
- Your replies of today: [#905](https://github.com/postfiatorg/postfiatl1v2/pull/905#issuecomment-8151939173), [#907](https://github.com/postfiatorg/postfiatl1v2/pull/907#issuecomment-8151939637), [Task Node #607](https://github.com/postfiatorg/tasknode/pull/607#issuecomment-8151940179). The proposals: [#885](https://github.com/postfiatorg/postfiatl1v2/pull/885#issuecomment-7989468982).
- Previous handoff: [23 December](2026-12-23___dravlic__changed_review_tests_checked_main_check_repaired_and_six_new_scripts_for_the_long_test.md).

## Not checked

- The live network and the code of the live version. My code findings are about public main.
- The outside pull requests by running them; #908, #909 and the new commits on #900, #901 and #902.
- #905 and the traffic scripts on 25 real validators; #907 and #607 against a real chain.

## On the map

- #904, #905 and #907 show under their parts (`validator-service`; `wallet-proxy` and `fastpay`; `wallet` and `fastpay`) without a task, as their text says `Task: none`.
- The fourteen reviewed pull requests show under their parts. The review task is tied to this handoff and not to a pull request of mine, because the reviews are comments.
- Task Node #607 does not show on my copy of the map, which has no checkout of the Task Node repository.
