# Release 17.1 live, payment speed floor and the overnight test

- **Operator:** Alex Good (`goodalexander`)
- **Date:** 2026-12-28 UTC

## BLUF

`postfiat-testnet-1` runs release 17.1 on all six validators since 26 December. A setting that makes payments faster is now on at all six, and the best measured payment time is the floor for every later release ([#894](https://github.com/postfiatorg/postfiatl1v2/pull/894)). An overnight test ran the main functions of the white paper on six and on 25 validators: rule changes, Cobalt and the USDC bridge passed at 25. The six-hour load run had not finished when this page was written (03:40 UTC).

## Current state

### Network

- **Last observed state:** six validators on one release, blocks moving, height 14,596 (operator log, 28 December, 02:40 UTC).
- **Deployed release:** 17.1, complete on 26 December, 17:54 UTC. Release 17 was live from 25 December, 20:22 UTC. The validators were updated one at a time.
- **After each update** a real FastPay payment was made. All six validators accepted it with the same result.
- **Live probe for this page:** none. The numbers come from the operator's records.
- **Older pages:** [Network Status](../status/network-status.md) and [Current State](../status/chain-state-current.md) still show the state of 21 December.

### Merged since 24 December

| Pull request | What it changes |
|---|---|
| [#894](https://github.com/postfiatorg/postfiatl1v2/pull/894) (`df04e570b`) | Adds rule R4 to the [payment latency spec](../specs/payment-latency-v1.md). Documentation only |

Rule R4 says that a release or a setting change is complete only when two things hold:

1. The required settings are read from the running processes, not from a file.
2. At least 50 different normal payments and 50 different FastPay payments go through without a failure, and the median is no more than 20% above the best earlier result on the same layout.

The automatic check `release_speed_floor` is not written yet. Until then the operator runs both series.

### Speed

`POSTFIAT_VALIDATOR_TX_SHARE=session` sends copies of a payment between validators without an extra slow signature. The code came with [#810](https://github.com/postfiatorg/postfiatl1v2/pull/810) and is off by default. It was switched on at the live validators one at a time and is on at all six since 27 December, 23:49 UTC. This answers the question on #810 in the [handoff of 23 December](2026-12-23___dravlic__changed_review_tests_checked_main_check_repaired_and_six_new_scripts_for_the_long_test.md).

| Layout | Payment | Best earlier median | New median | 95% within | Payments |
|---|---|---:|---:|---:|---:|
| Six live validators, client at another site | Normal | none on this layout | 2.88 s | 6.25 s | 50 |
| Six live validators, client beside the proxy | Normal | 2.96 s (5 payments) | **1.44 s** | 4.70 s | 52 |
| Six live validators, client beside the proxy | FastPay | 0.29 s (5 payments) | **0.44 s** | 0.75 s | 52 |
| Six live validators, client far away | Normal | none on this layout | 2.24 s | 5.53 s | 52 |
| Six live validators, client far away | FastPay | 1.68 s (4 payments, 17 December) | 1.77 s | 2.87 s | 52 |
| 25 validators | Normal | 4.45 s | 4.92 s | 6.55 s | 50 |
| 25 validators | Five normal at once | 14.9 s | 8.48 s | 10.85 s | 5 rounds |
| 25 validators | FastPay | 1.36 s | 1.74 s | 11.35 s | 50 |

How to read the table:

- Compare only equal layouts. The records of 16 December had the client beside the proxy, and so do the two rows marked that way.
- The new 25-validator results come from one shared test machine with its data in memory. The earlier 4.45 s came from [25 separate machines](../status/payment-speed-25-validators-20261222.md), the 14.9 s from [six hosts](../status/payment-performance-gate-20261218.md).
- With the client beside the proxy, both live series meet every target: 3.5 s and 5.0 s for normal payments, 0.5 s for FastPay. None of the live payments failed.
- FastPay on 25 validators misses its line of 1.6 s.

### Overnight test, 27 to 28 December

These are separate test chains, not the live network. A pass there is no statement about `postfiat-testnet-1`. One agent runs each case, and a separate scorekeeper decides from the validators' own blocks and receipts.

| Function | 25 validators | Six validators |
|---|---|---|
| Validators approve rule changes | passed: 17 of 25 accepted, 16 refused | passed |
| Cobalt removes a validator, admits one and changes a key, also under load and with the proposer down | passed | passed |
| FastPay: two orders for one coin never both win | passed | passed |
| FastPay: every applied transfer settles | failed once: a transfer sent in its last valid block did not settle, and the sender kept the coin | passed |
| Each payment has exactly one receipt | passed: 3,936 payments | passed |
| 1, 8, 9 and all validators stopped | passed: with 9 stopped, blocks wait and then go on | not run |
| NAVCoin: created up to the proved reserve, one more refused; swap of two coins | not reached | passed |
| USDC deposit credited once, withdrawal paid once and closed, with real proofs | passed | passed |
| Withdrawal cancelled or expired: coins refunded once, never paid | not run | passed |
| Load limit | 160 payments a minute, all seats on one machine | not run |
| Six hours at 80 payments a minute | running since 02:52 UTC | not run |

These tests ran a development build with rules that are not active on the live network.

### Not tested

- 25 independent operators, and slow lines between cities.
- A power cut on the test machines.
- The development build on the live network.

## Next decision or action

1. Finish the overnight run and add its results, including what failed or was not reached.
2. Reduce how often an idle validator writes its store to disk. First measurements on six test validators show clearly shorter payment times. Review it, then measure on 25.
3. Write the automatic check `release_speed_floor` named in rule R4.
4. Bring the network status pages up to date with a fresh reading.
5. Take in the two small proposals from [#885](https://github.com/postfiatorg/postfiatl1v2/pull/885#issuecomment-7989468982): a named constant for the 8,192-block renewal term, and one line in the operator runbook.
6. Refuse a FastPay order that is about to expire, so that the wallet makes a new one.

## References

- [Payment latency spec, rule R4](../specs/payment-latency-v1.md)
- [Payment speed on 25 validators, 22 December](../status/payment-speed-25-validators-20261222.md)
- [Payment performance gate, 18 December](../status/payment-performance-gate-20261218.md)
- [Session copies of payments, #810](https://github.com/postfiatorg/postfiatl1v2/pull/810)
- [Previous handoff, 23 December](2026-12-23___dravlic__changed_review_tests_checked_main_check_repaired_and_six_new_scripts_for_the_long_test.md)
