# Release 17.1 live, payment speed floor and the overnight test

- **Operator:** Alex Good (`goodalexander`)
- **Date:** 2026-12-28 UTC

## BLUF

`postfiat-testnet-1` runs release 17.1 on all six validators since 26 December. A setting that makes payments faster is now on at all six, and the best measured payment time is the floor for every later release ([#894](https://github.com/postfiatorg/postfiatl1v2/pull/894)). An overnight test runs the main functions of the white paper on six and on 25 validators. Its first results are below; the long run had not finished when this page was written.

## Current state

### Network

- **Last observed state:** six validators on one release, blocks moving, height 14,269 (operator log, 28 December, 00:47 UTC).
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
| Six live validators | Normal | 2.96 s (5 payments) | 2.88 s | 6.25 s | 50 |
| Six live validators, client far away | Normal | none on this layout | 2.24 s | 5.53 s | 52 |
| Six live validators, client far away | FastPay | 1.68 s (4 payments, 17 December) | 1.77 s | 2.87 s | 52 |
| 25 validators | Normal | 4.45 s | 4.78 s | 6.14 s | 50 |
| 25 validators | Five normal at once | 14.9 s | 8.7 s | not recorded | 5 rounds |

How to read the table:

- The layouts differ. The earlier live result had its client beside the proxy; the new one had a more distant client.
- The new 25-validator results come from one shared test machine with its data in memory. The earlier 4.45 s came from [25 separate machines](../status/payment-speed-25-validators-20261222.md), the 14.9 s from [six hosts](../status/payment-performance-gate-20261218.md).
- The live median meets the target of 3.5 s. The 95% target of 5.0 s is missed. No payment was lost in the live series.
- FastPay on 25 validators has no result yet. Four of 50 attempts broke off before a certificate, so the series has to be repeated.

### Overnight test, 27 to 28 December

These are separate test chains, not the live network. A pass there is no statement about `postfiat-testnet-1`. One agent runs each case, and a separate scorekeeper decides from the validators' own blocks and receipts.

| Function | 25 validators | Six validators |
|---|---|---|
| Validators approve rule changes | passed: 17 of 25 accepted, 16 refused | passed |
| Cobalt removes a validator, admits one and changes a key | passed | passed |
| FastPay: two orders for one coin never both win | passed | passed |
| Each payment has exactly one receipt | 365 of 365 | passed |
| 1, 8, 9 and all validators stopped | passed: with 9 stopped, blocks wait and then go on | not run |
| NAVCoin: created up to the proved reserve, one more refused | not reached | passed |
| USDC deposit credited once | not reached | passed |
| Load limit and six hours of load | not reached | not run |

These tests ran a development build with rules that are not active on the live network.

### Not tested

- 25 independent operators, and slow lines between cities.
- A power cut on the test machines.
- The development build on the live network.

## Next decision or action

1. Finish the overnight run and add its results, including what failed or was not reached.
2. Find the cause of the slow tail of live payments and measure 50 normal and 50 FastPay payments again.
3. Write the automatic check `release_speed_floor` named in rule R4.
4. Bring the network status pages up to date with a fresh reading.
5. Take in the two small proposals from [#885](https://github.com/postfiatorg/postfiatl1v2/pull/885#issuecomment-7989468982): a named constant for the 8,192-block renewal term, and one line in the operator runbook.

## References

- [Payment latency spec, rule R4](../specs/payment-latency-v1.md)
- [Payment speed on 25 validators, 22 December](../status/payment-speed-25-validators-20261222.md)
- [Payment performance gate, 18 December](../status/payment-performance-gate-20261218.md)
- [Session copies of payments, #810](https://github.com/postfiatorg/postfiatl1v2/pull/810)
- [Previous handoff, 23 December](2026-12-23___dravlic__changed_review_tests_checked_main_check_repaired_and_six_new_scripts_for_the_long_test.md)
