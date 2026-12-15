# r11 checked on all six, gates for 25, fee and Cobalt review, and live round times

- **Operator:** Domagoj Ravlić (`dravlic`)
- **Date:** 2026-12-15 UTC

## BLUF

I checked r11 on all six validators: every running program matches the signed release build, and all six agree on the block ID and state root at 7,007, 7,015, 7,119 and 7,382. The live genesis has no compact recovery height, so the chain stops at seven active validators; I propose the nine gates below for the 25-validator payment run and would run it on a separate network. I repeated all 14 fee cases and the Cobalt commands on a second machine: sizes and minimum fees match, and two Cobalt findings block 25. Counted in processor time, which the clock had hidden, the AssetOrchard swap and private exit are the most expensive operations, 1,400 to 1,700 times a plain payment, ahead of the NAVCoin reserve check, and the tested paths accept zero fee. The first live numbers of the six validators are measured: over 382 empty rounds since the r11 roll, the median time to agree on a block is 1.86 s and the p90 is 2.60 s, with all six online and no view change. This answers sections 5 and 6.E of the [handoff of 15 December](2026-12-15___antigravity__r10_rollout_solbridge_r11_tih_multimodel_and_0730_cet_overnight_plan.md) and the meeting's action on live benchmarks. The six validators were only read; nothing live was changed and no payment was sent.

| # | Work | Part on the map | State | What it needs next |
|---|---|---|---|---|
| 1 | Live performance reader and first numbers of the six validators | `networking`; Network P0s, Live System Spec & Benchmark Coverage | measured on the six live validators; [#761](https://github.com/postfiatorg/postfiatl1v2/pull/761) merged (`212a95791`) | me: the numbers onto the map. You: the map's current code on GitHub, or a way for me to load results into it |
| 2 | r11 check and the gate list for 25 | `release-and-ops`, `validator-service`, `consensus`; Network P0s | read and compared; gates proposed | you: the r11 records, and separate network or growing the six |
| 3 | Fee review on a second machine, with processor time | `execution-and-state` | measured; no fee value changed; [#767](https://github.com/postfiatorg/postfiatl1v2/pull/767) merged (`2dc207248`) | you: agree to price the proof checks first; the founder packet and the Hive import steps |
| 4 | Cobalt review | `consensus`, `validator-service` | run again; 171 of 171 passed | you: the list behind 199 |
| 5 | The map and the first click-through on my side | `wallet`, `wallet-proxy` | wallet 404 reproduced and fixed locally; click-through not started | you: the map at `ed941c9`, starter funds, funded FastPay rewards, a second test wallet |
| 6 | Follow-up tests for #677 | `networking` | four of five cases in [#762](https://github.com/postfiatorg/postfiatl1v2/pull/762), merged (`d209595da`); the fifth with a small repair in [#763](https://github.com/postfiatorg/postfiatl1v2/pull/763), merged (`7cf47de5b`) | me: nothing more; #763 reaches the validators with the next release |
| 7 | The port repair of #745 for the other test files | `validator-service` | [#764](https://github.com/postfiatorg/postfiatl1v2/pull/764), merged (`38d432b33`) | nothing more |

## Current state

Live network, read 15 December 10:22 to 10:25 UTC, one validator at a time, read only: all six run `pq-testnet-1-r11` (`v0.6.3-testnet1`, commit `4a05d74e6`, [release build 49451131558](https://github.com/postfiatorg/postfiatl1v2/actions/runs/49451131558)) with the same topology file and release genesis as on 14 December. The later merges #753, #755, #756 and #758 are on main (`e365836f6`) and not in r11 ([compare](https://github.com/postfiatorg/postfiatl1v2/compare/4a05d74e6...95e4ca606)). For the network's state of record, see [Current State](../status/chain-state-current.md). I did not read the two read replicas. A second read only pass for the live numbers ran 10:38:48 to 10:39:26 UTC. No payment was sent, nothing was written, restarted or installed.

### 1. `networking`: live performance numbers of the six validators (the meeting's action)

Task: `task_6b466a8f0820ed36a3b0e89ece5f0fe1`. Pull request: [#761](https://github.com/postfiatorg/postfiatl1v2/pull/761), merged (`212a95791`). Branch `live-network-benchmark`.

`benchmarks/live-network/run` is a read only reader. It reads each validator's status one at a time, compares the block ID and state root at the lowest common tip, and takes the proposer round timings from each validator's loop event log (`<data_dir>/validator-loop/events.jsonl`). It takes the validator list from outside the repository, so the same reader works unchanged for 25 validators. Replica status and block sizes are optional reads. It writes one JSON line per measurement in the record shape of the benchmark rows (`benchmark_id`, `topology_profile`, `summary`, `metrics`). The row names, the profile and the targets are inputs, so the names of the system that loads the records stay outside this repository. An empty-round result needs at least 100 rounds. Offline tests: `python3 benchmarks/live-network/test_run.py` passes. The page `docs/status/live-network-performance-20261215.md` gives the distributions, limits and how to repeat the read.

All six answered between 10:38:48 and 10:39:26 UTC with the same tip, 7,399, and the same block ID and state root. Over 03:52:38 to 10:38:48 UTC, 382 empty rounds: median 1.8615 s, p90 2.604 s, p99 3.553 s, maximum 5.584 s, inside the targets given for the run (median 3.0 s, p90 3.5 s); the proposer's own apply step median 108.59 ms. The median gap between blocks was 63.47 s over 379 pairs, because the network waits a minute when idle. Zero view changes and zero timeout votes. Heights 7,020 and 7,072 have no proposer timing record (they are the blocks of the two Solana re-anchors of section 6.B), so no interval crosses them. Replica lag and block growth are not in this run: I had no confirmed replica endpoint, and the block store shares one database with state and indexes.

A second read at 12:41 UTC, same window start: 497 empty rounds, median 1.870 s, p90 2.536 s, p99 3.492 s, all six online, at most one block apart during the read, the same block ID and state root at 7,514, zero view changes. I have these numbers in a local preview of the map.

Loading into SuperStructure: my login cannot load benchmark results, so for now the numbers are a file. A reading counts as live there only for a short time, so the useful step is the reader running from the map's side on a schedule. GitHub's `superstructure-mvp` is at `8ebd83a` of 9 December and the running map is at `ed941c9`, so I cannot wire it in or run the same map here yet.

### 2. `release-and-ops`, `validator-service`, `consensus`: the r11 check and the gates for 25 (5.1, 6.E.3)

Task: `task_f8f78893947fcc51a14e8e8892138198`. No pull request; nothing in the code was changed.

What I compared against: the [handoff, section 6.B](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/handoffs/2026-12-15___antigravity__r10_rollout_solbridge_r11_tih_multimodel_and_0730_cet_overnight_plan.md#L172-L176), the [release build 49451131558](https://github.com/postfiatorg/postfiatl1v2/actions/runs/49451131558) (14 of 14 jobs passed), the [r10 runbook](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/ops/testnet-1/r10-rollout-runbook.md#L59-L184) for the record names, and the six validators themselves. On each validator I read the status answer, the running program's command line, the SHA-256 of the running executable, the installed binary, `topology.json` and the release `genesis.json`, then the block headers at four common heights.

| Validator | Read | Process started | NRestarts | Release / RPC revision | Process / disk | Topology / genesis | Manifest / verified | Tip | Tip ID / state root (prefixes) | Max view (ms) |
|---|---|---|---:|---|---|---|---|---:|---|---:|
| 0 | 10:22:17 | 03:58:10 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7383 | ba916b6bdf97f36f / 2dc315aeab3cc8da | 300000 |
| 1 | 10:22:51 | 03:44:20 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7384 | e277644240c8e969 / 708f1b0e7afd9ad6 | 300000 |
| 2 | 10:22:57 | 03:44:51 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7384 | e277644240c8e969 / 708f1b0e7afd9ad6 | 300000 |
| 3 | 10:23:06 | 03:50:13 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7384 | e277644240c8e969 / 708f1b0e7afd9ad6 | 300000 |
| 4 | 10:23:13 | 04:53:03 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7384 | e277644240c8e969 / 708f1b0e7afd9ad6 | 300000 |
| 5 | 10:23:19 | 03:51:48 | 0 | r11 / 4a05d74e | B / B | T / G | M / true | 7384 | e277644240c8e969 / 708f1b0e7afd9ad6 | 300000 |

- B: SHA-256 of the running and the installed executable, `fc1225a317f2dd68be68d05ce4f900ec427fa3c755a7645abf6dba5d7796cefc`
- T: SHA-256 of `topology.json`, `e15e324d8d4d5ad54b9da2b5cfe8c4d0f8fd03b94246d672bd3da9013708e6a7`
- G: SHA-256 of the release `genesis.json`, `f1349c04a6e22b090de48eae6553f3127d2444c916c005a37ff4b61b512dac59`
- M: `deployment_manifest_sha256` from status, `9ca106cf5e4bfb9d2ef8044ab179a550579b9a54dd901dab26d9fc8b287e2f6a`
- All six report `postfiat-testnet-1`, protocol 1, validator count 6, and RPC genesis hash `80f4659518a4c8addc1e265a2c26bfab4cf055e75d5b66cf17342df897e5c614d8023a818c839002286ff7dd05171a98` (the chain's id, not a file checksum).
- All six run with `--timeout-ms 90000 --heartbeat-ms 60000 --view-timeout-ms 120000 --max-view-timeout-ms 300000 --poll-ms 250 --round-timeout-ms 60000`, and the service sets `POSTFIAT_VALIDATOR_SESSION_HELLO=v2` and `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session`.

Common history, read 10:22:38 to 10:25:18 UTC. I compared the full header fields in all 24 replies:

| Height | Validators agreeing | Block ID (`header.block_hash`) | State root (`header.state_root`) |
|---:|---|---|---|
| 7007 | 0–5 (6/6) | `4b79baf5e3e81be24a68e4a2b10d84b7a47b9fe32e752cf9c16aefda6d4491494f11aed84c424d8dd208527ae4385eea` | `15e5ae27f2a85875cdc3ae325cf5d3287b931370694bcb7e3e7eb3444fea15935d5f7465b2c2198864362bf6da8ac50f` |
| 7015 | 0–5 (6/6) | `cb4ebd6afcc4a9553eb6f6c930c97b8e27b89225e34e1086811b6d4e7245ae074a392d2d899433b4771e3b52c980ed68` | `090599498e4f090900183c3734cd0381208363bf97f2351729552bccc5a34003eb7ab39919fcfa19c2077c07a72ef48d` |
| 7119 | 0–5 (6/6) | `7d2e59a632b77ce40316f264645908cd61b392f7a06dac4ba20549aed1d1cefca8be17870c3cd726cdca0b15cfd830c1` | `0609b860c5b543b75a81516eae2e099558d85ab39956314dc3df4b6f94dd7fb4f82b87b876ea435391d582edb72560b3` |
| 7382 | 0–5 (6/6) | `69230361b937db196dacb64e9c10459c0b00e9283d5684cf820eb770a94366932b79da67818a4f9986c4ebda5e887c8d` | `b2fbf0cefd19bd8d37750fce3f9255bae8e9544321bf02be76b56077424c97fc7a79a69869b516c55258c5cafefc0832` |

Where the records and the chain differ, or I could not confirm:

- Replay: the handoff records 7,007 of 7,007 blocks replayed with matching tip and state root. I confirmed agreement at 7,007; I did not repeat the replay or see its output. The [build's replay step](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/.github/workflows/release-build.yml#L118-L151) uses devnet-2 and the default binary.
- Roll timing: the handoff records 03:42:11 to 03:52:38 UTC. The processes on validators 0 and 4 started at 03:58:10 and 04:53:03, after that window, while all six restart counters read zero. I could not find why. The stored blocks agree today, but they cannot show the roll times, zero downtime or replica lag.
- Records: I found no signed r11 release manifest, raw `verify-blocks` output or per-validator roll records in the repository. I would compare the signed manifest and the r11 equivalents of `admission.json`, `rollout.json` and the six `validator-N-after.json` (the runbook's names). A node's deployment check alone cannot verify the release signature.
- Validator limit: the release genesis has neither `fastpay_compact_recovery_activation_height` nor `fastpay_pruning_v1_activation_height` (presence checked separately from the value), and no status answer reports a compact recovery height. The [cap](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/core_chain.rs#L424-L436) is [7 until compact recovery activates, then 25](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/validator_profile.rs#L20-L21), checked at the admission's [effective height](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/validator_profile/changes.rs#L434-L440). `compact_vote_activation_height = 1` and `fastpay_recovery_v2_activation_height = 1` are different switches and do not change it. So the live chain admits a seventh validator and never an eighth. The [Task Node FastPay wallet](https://github.com/postfiatorg/tasknode/blob/e53ec16817bfa6f9435f87bfa0ccf317408f6ffb/src/features/wallet/l1/lib/fastpay.js#L8-L10) also refuses committees above 7 and more than 16 inputs.

What I would require for 25. I propose these numbers for agreement. The [benchmark plan, section 8](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L188-L213) sets the correctness rules and proposes performance targets for 16; it leaves 25 as a comparison. Rows 1 to 7 clear before the measured run; rows 8 and 9 are agreed up front and decide whether to expand. The transfer limits round the 4 December results; the five-minute recovery limit gives some margin over the six-city test and is separate from the configured timeout. No fault tests on live Testnet-1.

| Check | What I would count as a pass | Where | Who | Evidence so far |
|---|---|---|---|---|
| 1. Release and history | One verified signed release, 12/12 matching hashes, replay 7,007/7,007 with exact tip and root, 6/6 rollout records and 2/2 replicas caught up | Live six, existing records | You supply records, I compare | Bytes and 4/4 common heights confirmed. [Original records](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/ops/testnet-1/r10-rollout-runbook.md#L59-L184) still needed. |
| 2. Validator limit | 25/25 accept one genesis and the same roster, 17 votes certify a block. For a fresh chain set compact recovery at block 1. For expansion prove the rule change on a copy before admitting number 8. | Separate 25 | You approve chain rules, I verify | Live genesis omits `fastpay_compact_recovery_activation_height`. [The cap](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/core_chain.rs#L424-L436) is [7 until activation, then 25](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/validator_profile.rs#L20-L21), checked at the [effective height](https://github.com/postfiatorg/postfiatl1v2/blob/4a05d74e6/crates/types/src/validator_profile/changes.rs#L434-L440). Compact voting at block 1 does not change it. |
| 3. Payment path | Confirm one ordinary transfer. If using Task Node FastPay, also send and unwrap once with a 17/25 certificate and ≤16 inputs. Check receipts and balances. | Separate 25 | Task Node wallet updated, I test | [Task Node](https://github.com/postfiatorg/tasknode/blob/e53ec16817bfa6f9435f87bfa0ccf317408f6ffb/src/features/wallet/l1/lib/fastpay.js#L8-L10) rejects committees above 7 and caps inputs at 16. This blocks that wallet path even on a 25-capable chain. |
| 4. Live baseline | One sender, 50 ordinary payments through the chosen route with approval. Require 50/50 confirmations, zero lost or double confirmations, 6/6 matching end state. Record send and confirmation rates, retries, median/p95/p99 waits, bytes per block, disk growth and CPU per block. | Live six | You approve traffic, I measure | [Local execution timings](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/status/empirical-fee-sizing-and-soak-20261215.md) exclude network wait and disk growth. This read sent zero payments. |
| 5. Steady rounds | 25/25 agree over ≥20 minutes, zero stalls, unexpected restarts or view changes. Repeat the 5 s heartbeat comparison and record the intended run settings separately. | Separate 25 | I run it | [10 Dec](2026-12-10___dravlic__round_time_measured_on_6_and_25_machines_and_the_checks_on_main_sorted.md) with activation at 1 gave 117 empty blocks in 20.2 min, [round median 3.115 s, p90 4.757 s](https://github.com/postfiatorg/postfiatl1v2/blob/d521d143d/docs/research/validator-round-time/2026-12-10-round-after-wave-4.md#L219-L223). No payment timing. |
| 6. Recovery across regions | Two leader losses in different regions with the live timers, next final block within 300 s each time, returning validator voting again within 300 s of return, 25/25 agree. Record longest client wait. | Separate 25 only | Me | My six-city r9/r10 rehearsal on 14 Dec took 247 and 248 s. A forced mixed-version case took 32 min 21 s. [Local Cobalt](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/status/cobalt-bft-fault-tolerance-20261215.md) did not time recovery across regions. |
| 7. Change membership while running | One 24→25 admission under ordinary background load. All 25 apply it at the same height and agree through 10 more blocks, zero conflicting decisions. Rehearse 7→8 too if growing the six. | Separate 25 only | You authorize the change, I verify | [Cobalt](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/status/cobalt-bft-fault-tolerance-20261215.md) checked fixed groups and a returning member. [Adding a member](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L174-L186) remains untested here. |
| 8. Load and confirmation | [50 payments from one sender, then 1,000 from 20](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L163-L170). ≥99% confirmed in each step, every refusal explained, zero lost or duplicated, 25/25 agree. For transfers I propose p95 ≤7 s then ≤11 s, loaded p99 ≤12 s. Record median, maximum, retries and payments/s. | Separate 25 | You set targets, I run | [4 Dec](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L44-L66) median/p95 4.22/6.87 s and loaded median/p95/p99 7.29/10.71/12.00 s. Earlier build, higher request limits and changed proxy settings. |
| 9. Growth and CPU | For transfers I propose ≤530,000 bytes for a comparable one-transfer block. Over 60 min at steady load record bytes per block, disk growth per payment and median/p95 CPU seconds per block on 25/25. Zero size rejections and no growing backlog. | Separate 25, compare with six | I measure, you review limits | [4 Dec](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L44-L66) stored 527,559 bytes for one transfer. [Block size, disk growth and CPU](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f6/docs/specs/network-benchmark-v1.md#L68-L86) need separate readings. |

I would time transfers from first submission to final confirmation, retries included. For FastPay I would time the first signing request to the applied certificate and report the later block separately, use the six-validator sample to agree separate FastPay time and growth limits, and keep the proxy and request limits fixed and recorded with the results.

My lean on where to run it: a separate network of 25. It can start with compact recovery at block 1 and lets us test recovery and membership changes without interrupting Testnet-1. Growing the live six needs a rule change through an activation height first (row 2).

### 3. `execution-and-state`: the fee review (5.2, 6.E.4)

Task: `task_64cab94b56d6f5f3e44952d2b7388afe` (together with block 4). Pull request: [#767](https://github.com/postfiatorg/postfiatl1v2/pull/767), merged (`2dc207248`, the processor time in the fee benchmark). No fee value is changed or proposed.

What I reviewed: the fee benchmark and baseline of [#756](https://github.com/postfiatorg/postfiatl1v2/pull/756) (`23b8e39a4`), run at main `e365836f6` (same benchmark code). Second machine: Linux 7.0.0-44-generic, AMD EPYC-Genoa under KVM, 16 logical CPUs, rustc 1.95.0, nothing else heavy running (checked before and during the run). The runner uses eight Rayon workers, one test thread, locked release builds with `new-devnet-accounts` and `PFT_TEST_ROOT_ACCOUNTS=1` for execution, default features for the node.

```bash
export CARGO_TARGET_DIR="$PWD/target" TMPDIR="$PWD/target/track1b-tmp"
mkdir -p "$TMPDIR"
benchmarks/fee-sizing/run > fee-sizing.jsonl
```

Result: 10:22:22 to 10:35:37 UTC, exit 0, 795 s. The execution test group passed 5, the node library 3, the node binary 1. Output: 14 rows and 560 timed successes, SHA-256 `3b913a766eda8ce33befb29ebdeda2a36c8918b9c53657a0e1392263b3508b3d`; the published baseline is `8046640ea1a656993051a48ecf2b0020d172a26038ea761ebf8575aa689e61d4`. All 14 floors, payload sizes and state changes match the baseline. The nine slowest cases keep their order. Both NFT cases moved above NAVCoin mint and the everyday payment. The largest shifts: NFT mint +64.2%, NAVCoin mint −46.9%. FastPay certificate p95 nearly doubled while its median ratio moved 1%.

Each pair reads published / repeat. Time is in milliseconds. Work is the median divided by the plain payment median on the same machine; change compares the unrounded ratios. The floor is the minimum in atoms under the tested rules, which can differ from the fee signed. State is the change in the encoded size of the saved data. Fair: no clear shortfall. Work: the time multiplier exceeded the fee multiplier (floor ÷ 22) in at least one run. Storage: the clearest gap is the data left behind. Free: the tested path accepted zero.

| Operation | Floor | Payload B | State Δ B | Median ms | p95 ms | Work vs plain | Change | Verdict |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Plain payment (ML-DSA-65) | 22 | 11,022 | -1 | 0.217 / 0.232 | 0.240 / 0.253 | 1.00× / 1.00× | +0.0% | Fair |
| Everyday payment (ML-DSA-87) | 30 | 14,986 | +48 | 0.294 / 0.306 | 0.324 / 0.358 | 1.35× / 1.32× | -2.2% | Fair |
| Root payment | 266 | 69,684 | +17 | 1.734 / 1.748 | 1.771 / 2.070 | 7.99× / 7.54× | -5.6% | Fair |
| FastPay certificate | 35 | 48,577 | +49,436 | 1.486 / 1.572 | 1.578 / 3.070 | 6.85× / 6.78× | -1.0% | Storage |
| FastPay unwrap | 28 | 44,696 | +41,600 | 1.333 / 1.337 | 1.358 / 1.375 | 6.14× / 5.77× | -6.1% | Storage |
| FastSwap settlement | 2 | 183,049 | +9,405 | 19.541 / 16.566 | 23.173 / 31.002 | 90.04× / 71.47× | -20.6% | Work |
| NAVCoin reserve submission | 37 | 14,801 | +4,965 | 325.363 / 328.124 | 328.150 / 350.834 | 1,499.19× / 1,415.56× | -5.6% | Work |
| NAVCoin mint | 23 | 11,465 | +3,901 | 0.654 / 0.371 | 0.710 / 0.481 | 3.01× / 1.60× | -46.9% | Work |
| Orchard native action | 0 | 18,929 | +4,010 | 19.866 / 17.706 | 33.455 / 19.773 | 91.54× / 76.38× | -16.6% | Free |
| AssetOrchard swap v5 | 0 | 20,999 | +4,063 | 77.690 / 87.846 | 95.089 / 97.643 | 357.97× / 378.97× | +5.9% | Free |
| AssetOrchard private exit v3 | 0 | 16,488 | +67 | 77.478 / 66.145 | 82.943 / 77.622 | 357.00× / 285.35× | -20.1% | Free |
| NFT mint | 32 | 11,264 | +892 | 0.243 / 0.426 | 0.287 / 0.464 | 1.12× / 1.84× | +64.2% | Work |
| NFT offer acceptance | 22 | 11,205 | -207 | 0.264 / 0.431 | 0.421 / 0.483 | 1.22× / 1.86× | +52.8% | Work |
| Signed governance amendment | 0 | 22,538 | +23,160 | 1.478 / 1.491 | 3.118 / 1.561 | 6.81× / 6.43× | -5.6% | Free |

Flagged fees, the clearest first:

- NAVCoin reserve submission: an authorised operator can ask every validator to check an expensive proof for less than two plain payments (1,416 to 1,499 times the work at 37 atoms against 22). I would price the reserve check separately from minting and charge for the packet once.
- NAVCoin mint: an issuer can mint against a finalised reserve for one atom above a plain payment, including the first key binding in this example.
- FastSwap: two parties settle for one atom each while validators handle 183,049 bytes, 16.6 times a plain payment's payload, and verify and save two five-vote certificates.
- FastPay certificate: 35 atoms for replacing one input with one output; five vote checks and 49,436 bytes left behind.
- FastPay unwrap: 28 atoms; five vote checks and 41,600 bytes left behind.
- NFT offer acceptance: the plain payment floor for payment and ownership change, at 1.22 to 1.86 times the work.
- NFT mint: 1.45 times the plain fee; only the repeat exceeded that at 1.84 times the work. I would retest this row before changing its price.
- Native Orchard: a zero-value action still needs proof verification and adds 4,010 bytes at zero fee.
- AssetOrchard swap: two funded notes trigger a swap proof check and two encrypted outputs at zero fee in this test.
- AssetOrchard exit: a costly exit proof check, while the recorded state grows by only 67 bytes.
- Signed governance amendment: adds 23,160 bytes with no relay fee. I would limit signed batches separately, because ordinary senders cannot authorise them.

#### Processor time

The clock hides work that several threads share, and the runner uses eight. [#767](https://github.com/postfiatorg/postfiatl1v2/pull/767) also records the processor time of the whole process for each sample. I ran all 14 cases twice more on the same machine, with eight workers and with one. Times are medians in milliseconds; work divides the processor median by the plain payment's in the same run. All floors, payload sizes and state changes match the earlier runs.

| Operation | Clock ms, 8 | CPU ms, 8 | Clock ms, 1 | CPU ms, 1 | Work vs plain by CPU, 8 / 1 | Floor |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| AssetOrchard private exit v3 | 77.281 | 382.565 | 361.736 | 361.691 | 1,715.28× / 1,417.27× | 0 |
| AssetOrchard swap v5 | 81.339 | 381.113 | 391.611 | 391.515 | 1,708.77× / 1,534.13× | 0 |
| NAVCoin reserve submission | 330.488 | 330.429 | 324.046 | 324.039 | 1,481.52× / 1,269.73× | 37 |
| Orchard native action | 20.139 | 87.188 | 62.560 | 62.565 | 390.92× / 245.16× | 0 |
| FastSwap settlement | 15.062 | 5.806 | 21.670 | 11.290 | 26.03× / 44.24× | 2 |
| Root payment | 1.738 | 1.748 | 1.757 | 1.766 | 7.84× / 6.92× | 266 |
| FastPay certificate | 1.556 | 1.563 | 1.516 | 1.521 | 7.01× / 5.96× | 35 |
| Signed governance amendment | 1.517 | 1.521 | 1.546 | 1.551 | 6.82× / 6.08× | 0 |
| FastPay unwrap | 1.427 | 1.432 | 1.356 | 1.361 | 6.42× / 5.33× | 28 |
| NAVCoin mint | 0.683 | 0.694 | 0.703 | 0.714 | 3.11× / 2.80× | 23 |
| NFT mint | 0.677 | 0.688 | 0.619 | 0.630 | 3.08× / 2.47× | 32 |
| Everyday payment (ML-DSA-87) | 0.315 | 0.319 | 0.305 | 0.310 | 1.43× / 1.21× | 30 |
| NFT offer acceptance | 0.238 | 0.242 | 0.239 | 0.243 | 1.09× / 0.95× | 22 |
| Plain payment (ML-DSA-65) | 0.219 | 0.223 | 0.251 | 0.255 | 1.00× / 1.00× | 22 |

- The two AssetOrchard checks move ahead of the NAVCoin reserve check in both runs. With eight workers the private exit takes 77 ms on the clock and 383 ms of processor time. I would budget and price these proof checks first.
- With one worker the clock and the processor agree within 1.8% in 13 of 14 cases. FastSwap is the exception, because it waits for local storage.
- For native Orchard I would use the one-worker value; with eight workers the process used 39% more processor time, part of it possibly waiting threads.
- One verdict changes: the everyday payment moves from Fair to a repeat, at 1.21 to 1.43 times the work for 1.36 times the fee.
- A thread that starts and ends between two readings can be missed, and waiting threads count as work.

#### Limits

What these measurements cannot show:

- Each run covers verification and application on one machine. The first table is clock time, the second adds processor time. FastSwap includes storage and signing.
- Each case starts from small reset data with three warm-ups and 40 successes; the median is sample 20 and p95 is sample 38.
- FastPay uses the legacy profile and signs 100 atoms in both cases; the 35 and 28 floors are calculated. The plain and everyday cases sign 1,000 each and root signs 5,000.
- Native Orchard starts from an empty tree with zero value and a real proof. The two asset cases use funded notes, and the swap skips price and governance checks.
- Payload excludes the block's own wrapping. State size excludes history, indexes and actual disk writes; FastSwap uses CBOR and the others JSON.
- No run measures sustained traffic, confirmation delay across regions or growth over time.

On the Hive points of 6.E.4: median ratios as starting weights, agreed, taken from processor time and not from the clock, keeping the range across machines. p95 for block budgets, agreed for a first check, but full mixed blocks under load must be tested first, because adding single p95 times does not give a block p95. Separate rates for payload bytes and positive retained state, agreed, after measuring retention. Fixed fee inputs and one activation height, agreed: transaction type, signature and proof counts, exact byte encoding and state changes from the same parent, switched at one block height so every validator replays the same fee without a clock.

Evidence packet: the team export at `e365836f6` matched its own SHA-256 (`5727b34b2ae2531037514d4242b5a4e8eb05391770222cef691d3d10b25c40db`); it covers readiness and has no raw fee samples. I could not verify the frozen founder JSON at `95e4ca606` (expected `cc3cde658eac3f149d149767733bb794b9fb7304f19d8deb958850c910f03e2f`); I need that file and the Hive import steps and destination. Nothing was imported.

### 4. `consensus`, `validator-service`: the Cobalt review (5.2)

Task: `task_64cab94b56d6f5f3e44952d2b7388afe` (together with block 3). No pull request; nothing in the code was changed.

What I reviewed: the fault tests and quorum tests of [#753](https://github.com/postfiatorg/postfiatl1v2/pull/753) (`ca6173ae4`) and its [report](https://github.com/postfiatorg/postfiatl1v2/blob/e365836f605e8e2ef0bd8ae362c3a6e97274657b/docs/status/cobalt-bft-fault-tolerance-20261215.md), run at main `e365836f6` on the same second machine (no change to those tests since #753).

```bash
cargo test --offline --lib -p postfiat-consensus-cobalt -p postfiat-network -p postfiat-mempool-dag
cargo test --offline -p postfiat-node --lib --bin postfiat-node -- cobalt_fault_tolerance block_vote_equivocation_evidence silent_view_zero oversized_json_stops cobalt_pq_block wan_devnet2_
cargo test --offline -p postfiat-node --lib --features new-devnet-accounts council_nonce_and_signature
```

Result: 10:35:53 to 10:41:33 UTC, exit 0, 340 s including builds; the test runners report 45.73 s of test time. 171 distinct tests passed, none failed or ignored: 153 (109 Cobalt, 21 mempool, 23 network), 17 (16 node library, 1 binary) and 1 (council). The eight `wan_devnet2_` cases are included. SHA-256 of the sorted list of passing test lines: `4f2c6ffe28a329beafb29400063417bc8ba16ef2e81d8c8ee1829a41371f060a`. #753 and the handoff report 199; the 28 I cannot account for need the original test list or the extra commands. All six named scenarios passed. All seven findings come from local tests; I saw no consensus failure.

| Finding | What the test showed | Lab evidence | Verdict | Why |
| --- | --- | --- | --- | --- |
| Quorum safety | In a fixed group, any two sets of 5 of 6 share at least 4 signers. Two sets of 17 of 25 share at least 9. Both exceed the assumed 1 and 8 faulty signers. | `cobalt_fixed_roster_quorums…` used the same list on both sides of each check. | Blocks 25 | Even if all six stay, 17 of the 19 newcomers could sign without any of the original six. I need evidence for the actual change. |
| Conflicting votes | A second vote was refused locally. A copy of the store let the same signer vote for a different proposal at the same height and round. The evidence verified. The node refused mixed votes and committed the original batch with the other five signatures. | `block_vote_equivocation_evidence…` with six local identities and legacy votes | Holds | The test checks both rejection of the mixed certificate and the identity of the block committed. |
| Request and batch limits | The reader accepted the byte limit and read only two extra bytes on overflow. Broken JSON and a wrong batch ID produced no proposal or change to the chain tip. | `oversized_json_stops…` in memory and `malformed_or_inconsistent_batches…` on local files | Needs measurement | The read limit holds. I still need the CPU and memory cost of repeated refusals while valid payments wait. |
| Proof work and fees | The Orchard meter allowed 16 bundles at 128 units total and refused the 17th before decoding. Native and atomic builders caught underpayment. The separate PQ test admitted four proofs to the meter, refused a fifth and a fee one unit short before verification, and checked unit overflow. | `orchard_meters…`, `native_orchard_builders…` and `cobalt_pq_block…` | Needs measurement | A count limit says little about the time to verify a full block. The early Orchard check applies to builders. Execution still checks balances and state. |
| Silent proposer | Without the first leader, three of four signers certified the timeout, prepared and precommitted the next leader's block. Two votes were insufficient. | `silent_view_zero…` with four local Consensus V2 stores | Holds | The next round reached precommit without the silent signer. The test supplied timeout votes directly, so it sets no recovery deadline. |
| Returning validator | Five of six certified three blocks. The sixth matched height, tip hash and state root after each replay, then signed a vote at height four. | `offline_validator_replays…` used staged local data and legacy votes. | Blocks 25 | Files were ready for replay. No peer fetch, network delay or time to catch up was measured. |
| Governance and bridge | A stale council nonce and a bad signature left governance and the ledger unchanged. A bad witness signature and an unknown route left bridge state unchanged. | `council_nonce_and_signature…` and `bridge_witness_and_unknown_route…` | Holds | Both tests compare the affected state before and after each refusal and also check valid input. |

Before expansion I would require two things. A change of signers: check the proposed lists and thresholds at each step, rehearse the last old block and the first new block with late votes from the old group, and show that only one history can be accepted (separate tests already cover one replacement in a group of seven and refusal of an old list after activation in a smaller case). Recovery across regions: with the intended voting rules and payments running, time a leader change and a returning validator from reconnection to its first valid vote, and check it fetched the missing blocks and stayed caught up, against a maximum delay agreed first.

To measure next, Orchard first: the block limit counts a native bundle as 8 units and an AssetOrchard swap as 16, but in the fee runs the swap took 3.91 times as long as the native case (published) and 4.96 times (mine), and the native case carries zero value with two actions. Full blocks of swaps against full blocks of maximum-size native bundles decide whether the weights fit. Then repeated full blocks with the slow proofs next to ordinary payments and refused requests, recording CPU per proof and refusal, memory, queue length, confirmation times, block bytes and disk growth. None of these tests sustained that load.

### 5. `wallet`, `wallet-proxy`: the map and the first click-through on my side (5.3, 6.E.1)

Task: none. No pull request; nothing in the code was changed.

The wallet 404: I reproduced it locally. Without the wallet build the proxy answers 404 for `/` (it serves `WALLET_STATIC_DIR` or `../wallet-web/dist`, `wallet-proxy/server.js:97`). After `(cd wallet-proxy && npm ci) && (cd wallet-web && npm ci && npm run build)` it answers 200 with the built `index.html`. I have not checked the original host.

The map: GitHub's `superstructure-mvp` is at `8ebd83a` of 9 December and `ed941c9` is not on GitHub, so I cannot run the same map yet. A branch or an archive with `ed941c9` solves it.

The click-through: I traced the Task Node steps in the code and have not run them. I link an L1 wallet in Task Node, then request a new task, because an old task keeps its original payment route. Then the reward in FastPay, a FastPay send to a second wallet, an unwrap there, and both wallets' balances, fees and receipt IDs against Activity, then the Solana USDC, NAVCoin and NFT receipts against the screens. It needs starter funds working, FastPay rewards enabled and funded on `postfiat-testnet-1`, and a second activated test wallet I can operate.

### 6. `networking`: the follow-up tests for #677 (promised for today in the handoff of 14 December)

Task: none. Pull requests: [#762](https://github.com/postfiatorg/postfiatl1v2/pull/762) (tests only, branch `test/validator-session-relay-follow-ups` from `e365836f6`) and [#763](https://github.com/postfiatorg/postfiatl1v2/pull/763) (the fifth case with its repair, branch `fix/validator-session-busy-store`, on top of #762).

The five cases that the review of #677 left without a test: a resend into a filled vote slot costs no relay budget; the cache entry is evicted when a socket signer is registered; the two start checks (registered links, hello v2 for `session`) fail the start through the real start path; a relayed late vote is recorded through the session path on a real chain; a busy refusal comes from a store lease that is really held. Each test is shown to fail with its guarded line switched off.

Four cases are in #762: the resend, the socket signer eviction, both start checks through the real start path, and a late vote carried into the next block over one session between four validators. Each test failed once with its guarded line switched off. 18 block-clock tests and 33 transport tests pass on the build server.

The fifth case could not be tested as it was. When another writer really held the store at the first peer check of a request, the validator sent the busy reply and then closed the session, so the next request had to reconnect. No vote is lost by it. #763 keeps the session open in that case; an identity mismatch or any other error at that check still closes it, and nothing on the wire changes. Its test holds the receiver's store busy for the second of three requests and fails without the change. #763 is merged (`7cf47de5b`). It is not in r11 and reaches the validators with the next release.

### 7. `validator-service`: the port repair of #745 for the remaining test files

Task: none. Pull request: [#764](https://github.com/postfiatorg/postfiatl1v2/pull/764), branch `fix/test-ports-below-ephemeral-range`. Tests only, no production code.

#745 kept the crash-restart tests from failing with "Address already in use" by taking their ports from a pool below the system's range for outgoing connections. The same kind of failure hit `b23_facility_offer_finality` on main on 13 December (rpc port 37176). #764 gives the rule to the other tests that release a port before a service binds it: 17 test files now share one helper, `crates/node/tests/common/ports.rs` (pool 20,000 to 32,767, a start slot per process, a guard socket per block of 16 ports). Tests that keep their listener, or connect to a closed port on purpose, are unchanged.

Checked on the build server: the six b23 tests three times, the five active crash-recovery tests and the other changed targets pass; 12 processes forced onto the same start slot got 1,128 distinct ports below 32,768; fmt, clippy and the test split check pass, and GitHub's checks are green. Not run: the ignored tests. One ignored AtomicSwap test fails the same way on the unchanged file; I did not look into it.

### The USDC round trip (6.E.2)

Not started on my side. The `pfusdc-bridge` withdrawal service is not deployed, and where it runs is your decision; once it runs, I can check the active route.

## Next decision or action

Mine, in order:

1. The live numbers onto the map, once its current code is on GitHub or I have a way to load results; until then the numbers are a file.
2. The first rows of the gate list on a separate network of 25, once you agree.
3. The test for a repeated confirmation promised on #688.
4. The #604 follow-ups.

Yours, each with the date first asked:

- A separate network of 25, or growing the live six to 25? My lean: separate (15 December). It decides how gates 2 and 7 run.
- Price the proof checks first: the AssetOrchard swap and private exit, and the NAVCoin reserve check apart from minting? My lean: yes (15 December).
- The r11 records for the repository: the signed admission record, the replay output and the per-validator roll records (15 December). Gate 1 waits for them.
- The map's current code on GitHub (`ed941c9`), or a way for me to load results into it (14 December). The live numbers wait for it.
- For the click-through: starter funds, FastPay rewards enabled and funded, a second test wallet (15 December).
- The frozen founder evidence packet and the Hive import steps (15 December). The fee check in Hive waits for them.
- The list behind the 199 Cobalt tests (15 December).
- Still open from before: which items of the Tier A, B, C list you want from me (10 December); whether the activations after r9 (`orchard_delivery` #660 and others) were done (11 December); the prover or verifier pins of the lane export program after #685 and #604 (11 December); the bridge questions, ML-DSA-87 first or the next Lean suites, and holding the deploy of #586 and #608 (9 December).

## References

- The handoff this answers: [2026-12-15 antigravity](2026-12-15___antigravity__r10_rollout_solbridge_r11_tih_multimodel_and_0730_cet_overnight_plan.md), sections 5, 6.B, 6.D and 6.E.
- r11: [release build 49451131558](https://github.com/postfiatorg/postfiatl1v2/actions/runs/49451131558), `4a05d74e6`, `ops/testnet-1/r10-rollout-runbook.md`, `crates/types/src/core_chain.rs`, `crates/types/src/validator_profile.rs`, `crates/types/src/validator_profile/changes.rs` (at `4a05d74e6`).
- Gates: `docs/specs/network-benchmark-v1.md` (at `e365836f6`).
- Fees: [#756](https://github.com/postfiatorg/postfiatl1v2/pull/756), `benchmarks/fee-sizing/`, `docs/status/empirical-fee-sizing-and-soak-20261215.md`.
- Cobalt: [#753](https://github.com/postfiatorg/postfiatl1v2/pull/753), `docs/status/cobalt-bft-fault-tolerance-20261215.md`.
- Live numbers: branch `live-network-benchmark`, `benchmarks/live-network/run`, `docs/status/live-network-performance-20261215.md`, pull request [#761](https://github.com/postfiatorg/postfiatl1v2/pull/761).
- Follow-ups: [#762](https://github.com/postfiatorg/postfiatl1v2/pull/762), [#763](https://github.com/postfiatorg/postfiatl1v2/pull/763), [#764](https://github.com/postfiatorg/postfiatl1v2/pull/764).
- Processor time: [#767](https://github.com/postfiatorg/postfiatl1v2/pull/767), `benchmarks/fee-sizing/processor-time-20261215.jsonl`.
- Map: [#766](https://github.com/postfiatorg/postfiatl1v2/pull/766).
- Wallet: `wallet-proxy/server.js`, `wallet-web`.
- Priority page: "Network P0s", "Live System Spec & Benchmark Coverage".

## Not checked

- The two read replicas (no confirmed endpoint); the signed r11 admission record, the raw replay output and the roll records; why validators 0 and 4 started after the roll window.
- The live numbers: replica lag, block growth per block or per day, payment times, continuous availability, 25 validators; whether the map's importer accepts the reader's file.
- Fees: full block size, disk growth, sustained load; the founder packet; nothing imported into Hive.
- Cobalt: 28 of the reported 199 tests; an actual roster change; recovery across a network; a full archive replay.
- The click-through: not run; the original host of the wallet 404; the map at `ed941c9`.
- No fault test, load test or membership change on the live network.

## On the map

Checked on the live map on 15 December at 14:01 UTC, before this handoff was merged:

- The live performance work shows under `networking` through its task. #761 itself still shows under no part: #766, merged into `superstructure/manifests` at 12:28 UTC (`d3756e655`), adds `benchmarks/live-network` to the networking component, and the live map had not picked it up at that time.
- #762 and #763 show under `validator-service` and `networking`, and #764 under `validator-service`, `fastpay` and `fastswap` (its test files). They have no task, as said above. The map still shows #763, #764 and #766 as open; all three are merged.
- #767 was merged minutes before this check and is not on the map yet.
- The tasks of the r11 check and of the two reviews show without a part: their result is this handoff, and a handoff belongs to no part.
- On `superstructure/manifests` two checks fail with or without #766: `docs/handoffs/index.md` is stale there, and `crates/types/src/consensus_v2_types.rs` does not match the hash its proof inventory expects. The versions on main match.
