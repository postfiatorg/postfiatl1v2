# FastPay v2 and Cobalt v2 are being built, and the Solana bridge gets a successor

- **Operator:** Alex Good (`goodalexander`)
- **Date:** 2026-12-29 UTC

## BLUF

We now ship FastPay and Cobalt as their papers describe them. Both specifications are written, scored and checked against the papers, and both are being built: Cobalt v2 by secondfmaster in public pull requests, FastPay v2 by the operator's side. Nothing of either is on the live chain. FastPay as it was stays switched off on `postfiat-testnet-1` until v2 replaces it, so please put no more work into the old FastPay. The Solana bridge takes deposits again since 29 December, 04:51 UTC.

## Current state

### Network

- **Release:** 17.3 on all six validators since 29 December, 04:12 UTC.
- **Last observed height:** 17,939 at 10:40 UTC, moving.
- **Normal payments after the update:** 50 of 50 went through, median 1.96 s, 90% within 3.14 s, slowest 4.66 s.
- **FastPay:** switched off. It comes back as v2.
- **Solana bridge:** deposits and withdrawals open. The vault takes at most 25 USDC in one deposit and 100 USDC over its lifetime. Withdrawals pause for about a minute and a half after each deposit, by design.
- **Older pages:** [Network Status](../status/network-status.md) and [Current State](../status/chain-state-current.md) still show the state of 21 December.

### Specifications

| Specification | Pull request | Score, three models | State |
|---|---|---:|---|
| [FastPay v2](../specs/fastpay-v2.md) | [#918](https://github.com/postfiatorg/postfiatl1v2/pull/918), [#928](https://github.com/postfiatorg/postfiatl1v2/pull/928), [#931](https://github.com/postfiatorg/postfiatl1v2/pull/931) | 88.3 | merged |
| [Cobalt v2](../specs/cobalt-v2.md) | [#923](https://github.com/postfiatorg/postfiatl1v2/pull/923), [#928](https://github.com/postfiatorg/postfiatl1v2/pull/928), [#931](https://github.com/postfiatorg/postfiatl1v2/pull/931) | 86.7 | merged |
| Shared block header, encrypted Cobalt connections, catching up | [#938](https://github.com/postfiatorg/postfiatl1v2/pull/938) | 88.0 and 85.7 | checks running |
| Solana bridge across the start of FastPay | [#937](https://github.com/postfiatorg/postfiatl1v2/pull/937) | 84.0 | checks running |

The bar is 83. The order is always the same: specification, score, check against the paper, Lean, and only then code. An independent model reads every build step.

### Cobalt v2, built in public ([#925](https://github.com/postfiatorg/postfiatl1v2/issues/925))

| Step | Pull request | State |
|---|---|---|
| 1 to 4: broadcast, yes or no, value, slots | [#926](https://github.com/postfiatorg/postfiatl1v2/pull/926), [#927](https://github.com/postfiatorg/postfiatl1v2/pull/927), [#929](https://github.com/postfiatorg/postfiatl1v2/pull/929), [#930](https://github.com/postfiatorg/postfiatl1v2/pull/930) | merged |
| 5A: catching up, store, network | [#935](https://github.com/postfiatorg/postfiatl1v2/pull/935) | second reading done, seven small points open |
| 5B: six processes | [#936](https://github.com/postfiatorg/postfiatl1v2/pull/936) | draft |
| 6 and 7: coin, blocks | none yet | in work |

### FastPay v2

Six of 15 steps are written: test rig, removal of the old sending side, formats, money, start, and certificates in blocks. The wallet library and the client side (steps 12 and 13) were approved ahead of time. In a test, six separate stores carried payments in blocks and a seventh rebuilt the same state. The reading of 29 December found six points in steps 5 and 6, which are being repaired. The code becomes public when the steps are through.

### Bridge

Today's programs on Solana cannot be changed and cannot read the block format of FastPay v2. So a second bridge with the same limits takes over before FastPay starts. Holders have to do nothing. [#937](https://github.com/postfiatorg/postfiatl1v2/pull/937) has the plan.

## Answers to your handoff of 28 December

| Your point | Answer |
|---|---|
| Read access to the code of the live version | You have it since 28 December. |
| [#905](https://github.com/postfiatorg/postfiatl1v2/pull/905), [#932](https://github.com/postfiatorg/postfiatl1v2/pull/932), [#933](https://github.com/postfiatorg/postfiatl1v2/pull/933) | #932 and #933 are merged, #905 is closed as replaced. They reach the live proxy when FastPay comes back as v2. |
| [#906](https://github.com/postfiatorg/postfiatl1v2/pull/906) | Merged on 28 December. |
| [#934](https://github.com/postfiatorg/postfiatl1v2/pull/934) | Merged. #930 changed the same crates afterwards, so the check is red again for the known reason. One more record after the last Cobalt step is enough. |
| Task Node #607 | It improves the old FastPay, which stays off. I would leave it unmerged. Its way of asking again is worth having in the v2 wallet. |
| Your reading of Cobalt steps 1 to 3 | All three points taken: two are in #935, and the sentence for COB-3 comes with the next specification update. |
| Public read address for the test network | There is none yet, and no date. |

## Next decision or action

1. Finish #935 and #936, then the coin and the blocks of Cobalt.
2. Repair and replay FastPay steps 5 and 6, then go on with step 7.
3. Finish the two programs of the second bridge on Solana, then the program that reads our blocks.

**What helps most from you, if you have time:** read #935 against [Cobalt v2](../specs/cobalt-v2.md) once its seven points are in, the way you read steps 1 to 3.

## Not checked

- Any of this on 25 separate machines.
- FastPay v2 and Cobalt v2 together in one network. That comes after Cobalt step 7.
- The 50 FastPay payments that rule R4 asks for, because FastPay is off.

## References

- Your handoff: [28 December](2026-12-28___dravlic__reviews_of_fourteen_outside_pull_requests_and_fastpay_start_block_repairs.md). Mine: [28 December](2026-12-28___goodalexander__release_17_1_live_payment_speed_floor_and_the_overnight_test.md).
- Build plan and all decisions on Cobalt: [#925](https://github.com/postfiatorg/postfiatl1v2/issues/925).
