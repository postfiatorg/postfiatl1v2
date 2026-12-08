# Validator Set Size v1

**Status:** Part A (limits L1 to L13) describes code that exists at the commit below and the runs that measured it. Part B (rules S1 to S7) is **proposed, not implemented**: the default build has no cap on the validator list, and the tests Part B names as proposed do not exist yet. The root-key profile caps the validator set at 7 since #568, merged on 7 December 2026 as `1d01597dc` (`FASTPAY_LAUNCH_COMMITTEE_CAP`, `crates/types/src/fastpay_recovery_types.rs:56`; Section 4.3); PR_CODE, a draft not merged, raises that cap to 25 with a compact recovery filing.
**Scored** on 4 December 2026 by the Text Improvement Harness at commit `91efe096c`: screen 86, then the full run 86.67/100 (Claude Fable 5.1 86.40, GPT-6 Astra Pro 85.60, GLM 5.3 88.00). The score checks the writing, not the design. Changed after the score and not scored again: the Version scope, Answers and Measured-with lines, Sections 1, 1.1 and 2 (2.1 new; 2.2 and 2.3 the earlier table and its notes), the rows L2, L3, L7, L8, L9 and L10 of Part A, Part B and Sections 4.1, 4.2, 5, 6, 7 and 8. They add the runs of 4 December at 16, 25 and 35 and propose 35 instead of 25 as the cap. **Changed on 7 December 2026 and not scored yet:** the cap is 25 for now (Status, Answers, Section 1, L11, S1, S2, Sections 4.2 and 4.3 (new), 5, 6 and 7). **Changed on 8 December 2026 and not scored yet:** the Status, Version scope and Answers lines, Section 1, the summary after the Part A table, S2, Section 4.3, C5 and O9, for the compact recovery filing.
**Version scope:** `postfiatl1v2` `main` at `b55e4f0a2`. Every cited file, line, constant, function and test is read at that commit, except where the text says "on #492", which means branch `fix/transport-slot-per-request-20261203` at `1bf1fe2f1`, or "in #490", which means branch `consensus/compact-vote-v1-20261203` at `3ce093b12`. #492 was merged to `main` on 5 December 2026 as `ed1ec35fb`; its constants of L2 are on `main` since (`cli_dispatch.rs:363, 368` at `f3eba7dcd`), the rest of "on #492" was not read again on `main`. Section 4.3 cites #568 at `1d01597dc` (branch `main`) and `fast-lanes-v1.md` on `superstructure/manifests` at `67fc13bbd`; it also cites PR_CODE, branch `fastpay-compact-recovery-filing` at HEAD_CODE, whose codec is `59bd8d710`, and reads the rest of the fast payment path at `main` `81c0a4587`. The runs of 4 December used #492 at `076cf7ab1`, whose example units set `TasksMax=4096`.
**Component:** consensus and networking; validator-service for the service units.
**Answers:** in section 4 of the [Network P0s page](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/big_milestone/pillars/12-network-p0s.md) (branch `superstructure/manifests`), the items "Find where the proposer's time goes at 25 validators" (in part: Section 3, L9 and L10) and "Baseline at 6, 12, 16 and 25 validators on separate machines" (6, 16, 25 and 35 measured; 12 not run). On 3 December 2026 the owner asked for the validator list to be capped, with 25 working today and 35 to be tested against 25; on 4 December 2026, with the runs of Section 2.1 in hand, the owner capped the list at 25 for now. This spec sets 25 as the cap (S2, C1), keeps the measured price of 35 against 25 as the record for a later raise (Section 4.2), and records what the fast payment committee needs to reach 25 on the new chain, which stays open until PR_CODE merges (Section 4.3, C5).
**Measured with:** the runs of 3 and 4 December 2026 on rented machines (Section 2); how a run is made and recorded from now on is [Network Benchmark v1](network-benchmark-v1.md).

## 1. What this spec does, and its limits

Every validator added makes a block larger, makes the network send more per block and gives the proposer more votes to check. Some limits in the code are fixed numbers that stop the chain or refuse a block when crossed; others grow slowly until a budget is missed. This spec lists both kinds (Part A), with the measurements that show them, and proposes a cap on the validator list and the rule that sets and raises it (Part B).

The short answer: at `b55e4f0a2`, before #492, the chain stopped making blocks at 16 validators and above (L1). With the repair #492, merged on 5 December 2026 as `ed1ec35fb`, it ran at 16, 25 and 35 on the same machines without a stop (Section 2.1). Counted from the code for a block without a view change and without fast payment effects, the next fixed limit is the 4 MiB frame that carries a block, at 70 to 104 validators (L4), or 65 if one of the committees of at most 64 must equal the validator set (L6, not checked). Two things could fill that frame at 25 already and are open: fast payment effects, which have no cap (a full batch, the 1,713,362 bytes of effects live block 1941 carried and 17 votes per set make 4,225,725 bytes, above 4,194,304), and a block after a view change at the code's bound (L12). Separately, handler threads that are joined only at the end of a pass run out of memory maps after some thousands of blocks at any size (L13). What grows with every validator is the block, the bytes sent, the proposer's work and the time under load. From 25 to 35 on 2-vCPU machines: one transfer at a time confirms 17 % slower at the median (4.22 to 4.95 s), 20 senders 32 % slower (7.29 to 9.63 s), a block with one transfer is 40 % larger, the network sends 89 % more bytes per block, and the proposer's round under 20 senders takes 3.89 s at the median, against the 3 s between blocks the Network P0s page assumes. This spec sets 25 as the cap for now (S2); 35 stays measured, with that price, for a later raise. On the new chain the fast payment committee must be the whole validator set. `main` caps it at 7 (#568); PR_CODE, a draft not merged, gives the recovery filing a compact form that fits 25 validators at 64 inputs with 10 % spare and raises the cap to 25 (Section 4.3).

### 1.1 Limits, stated first

- **All measurements are on ML-DSA-65 and today's vote format.** ML-DSA-87 signatures are larger and slower to check; no validator vote on ML-DSA-87 exists yet, so its cost at scale is arithmetic only (L4, L7).
- **The runs are short and few.** Each size ran once, 14 to 18 minutes on 4 December (Section 2.1) and about 17 minutes on 3 December; no proposer was switched off, no validator restarted, and only machines with 2 vCPUs were used on 4 December.
- **L2, L3, L12 and L13 are from reading the code and from arithmetic**, not from a run at that size.
- **"Proposer CPU per block" comes from 0.5 s samples of the service groups**, split by the windows between blocks (Section 2.3); it is approximate under load.

## 2. What was measured by size

### 2.1 4 December: 16, 25 and 35 on the same machines

Runs of 4 December 2026 with #492 at `076cf7ab1` (`main` at `b55e4f0a2` merged in): one validator per machine on 35 rented machines at two hosting companies, 31 with shared and 4 with dedicated CPUs, every one with 2 vCPUs; 20 in Europe, 9 in North America and 6 in Asia-Pacific. Sizes 16 and 25 used the first 16 and 25 of the same machines, ordered so that each keeps the mix of the 35. The client (load driver and `main`'s wallet proxy, its warm-up and keep-alive off) ran on its own machine. Each size: a new chain, the persistent vote streams on, one sender for 240 s, then 20 senders up to 1,000 transfers or 600 s; each size ran once, 14 to 18 minutes. Percentiles are by the nearest rank. Source: the run record of 4 December, kept with the raw records and not published.

| Measure | 16 | 25 | 35 | 35 against 25 |
| --- | --- | --- | --- | --- |
| Quorum `q` and validators that may be off `f` | 11 and 5 | 17 and 8 | 24 and 11 | |
| Blocks made; failed proposals; view changes | 202; 0; 0 | 185; 0; 0 | 168; 0; 0 | no stop at any size |
| Longest gap between two blocks, 20 senders | 4.8 s | 6.7 s | 9.3 s | +2.6 s |
| One transfer at a time, submit to confirmed, median / 95th | 3.31 / 4.78 s | 4.22 / 6.87 s | 4.95 / 6.96 s | median +17 %, 95th +1 % |
| 20 senders, submit to confirmed, median / 95th / 99th | 6.14 / 8.54 / 10.45 s | 7.29 / 10.71 / 12.00 s | 9.63 / 12.68 / 14.24 s | median +32 %, 95th +18 %, 99th +19 % |
| Transfers confirmed per second, 20 senders | 2.41 | 2.03 | 1.63 (995 confirmed in 610 s) | -20 % |
| Stored record of a block with one transfer | 346,547 bytes | 527,559 bytes | 738,617 bytes | +40 % |
| Round per block at the proposer, 20 senders, median / 95th | 2.12 / 2.99 s | 2.77 / 3.77 s | 3.89 / 4.97 s | median +40 % |
| Round per block at the proposer, one sender, median | 1.86 s | 2.48 s | 3.12 s | +26 % |
| Of that round, proposal to both certificates, 20 senders, median | 1.49 s | 1.65 s | 2.18 s | +32 % |
| Of that round, time outside the measured phases, 20 senders, median | about 0.56 s | about 1.03 s | about 1.60 s | not explained |
| Bytes the whole network sends per block, one sender / 20 senders | 11.9 / 33.0 MB | 26.4 / 72.4 MB | 49.8 / 138.0 MB | +89 % / +91 % (a square would give +96 %) |
| Bytes one validator sends per block, 20 senders, median | 2,140 KB | 3,057 KB | 4,182 KB | +37 % |
| CPU per block, 20 senders, the proposer / each other validator, median | 1.97 / 1.07 s | 2.95 / 1.35 s | 4.63 / 1.74 s | proposer +57 % |
| Cores the proposer keeps busy over its round, 20 senders, of 2 | 0.93 | 1.06 | 1.19 | |
| Transport memory, highest peak of the validators | 659 MiB | 928 MiB | 944 MiB | flat |
| Transport threads, most seen on a watched validator | 40 | 56 | 55 | flat |
| Refusals of kind `connection`, all validators | 0 | 0 | 0 | |

From 25 to 35, per added validator: one transfer at a time +73 ms at the median (+101 ms from 16 to 25), 20 senders +234 ms (+128 ms), the round under 20 senders +112 ms (+72 ms), the block +21 KB (+20 KB), the network's bytes per one-transfer block +2.3 MB (+1.6 MB), the proposer's CPU under 20 senders +168 ms (+109 ms). The block grows in a straight line; the bytes sent, the proposer's work and the time under load grow faster than the number of validators. The wallet proxy's global cap of 16 transfers in flight was met 2,225, 2,947 and 3,908 times at 16, 25 and 35, and those transfers were retried; it shapes the confirmed-per-second row more than the chain does.

### 2.2 3 December: 6, 16 and 25

All rows of this table except those of #356 (one 16-CPU machine) are from runs on 3 December with one validator per machine, on the first 6, 16 or 25 machines of one list of 26 in 13 places on four continents (2 or 3 vCPUs, 4 GB), the client (load driver and wallet proxy) on its own machine. Sources: the [3 December handoff](../handoffs/2026-12-03___dravlic__sixteen_validators_stop_on_separate_machines_the_compact_vote_and_the_read_summary.md), the [run comment on #492](https://github.com/postfiatorg/postfiatl1v2/pull/492#issuecomment-7378747292) for the rows marked #492, and issue [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356). Figures marked † come from the run record of 3 December, which is kept with the raw records and is not published.

| Measure | 6 | 16 | 25 |
| --- | --- | --- | --- |
| Keeps making blocks, `main` `8564eb18d` | yes: 227 blocks in 30 minutes | no: 4 stops in 4 runs, within 2 to 4 minutes | no: about 16 blocks after each restart |
| Keeps making blocks, #492 at `38a52f099` | (not run) | yes: 211 blocks | yes: 179 blocks |
| One transfer at a time, submit to confirmed, median / 95th | 3.77 s (`main`) | 4.70 / 5.97 s (#492) | 5.02 / 7.16 s (#492) |
| 20 senders, about 1,000 transfers, median / 95th / 99th | 6.60 / 11.42 / 90.06 s (`main`, 1,011 transfers, one 4-minute stall of the RPC reads included) | 7.84 / 10.59 / 12.52 s (#492) | 8.15 / 11.52 / 12.87 s (#492) |
| Round, median / 95th (#492, all blocks) | 2.17 s median (`main`, 199 blocks under load) | 2.65 / 3.47 s† | 3.25 / 4.47 s† |
| Stored record of a block with one transfer (`main`) | 165,424 bytes | 346,356 bytes | 527,194 bytes |
| Sent per block with one transfer, whole network, median (`main`)† | (not measured) | 12.6 MB | 26.7 MB |
| Sent per block with one transfer, per validator, mean (`main`)† | (not measured) | 810 KB | 1,076 KB |
| Proposer CPU per block, one sender, median (`main`)† | (not measured) | 1.22 s (21 blocks) | 1.83 s (15 blocks) |
| Transport threads per validator, highest sample every 60 s, 20 senders (#492)† | (not measured) | 38 | 44 |
| Time to make a block, median / 95th, separate machines (`main`)† | 1.89 / 2.37 s (20 senders) | 1.98 / 2.19 s (one sender) | 2.13 / 3.15 s (one sender) |
| Time to make a block, median / 95th, one 16-CPU machine (#356) | 0.44 / 0.58 s | 0.86 / 1.29 s | 1.40 / 2.05 s |
| CPU of proposing, on top of what every validator spends per block, one 16-CPU machine (#356) | 0.40 s (on top of 0.17 s) | 1.39 s (on top of 0.39 s) | 2.62 s (on top of 0.56 s) |

### 2.3 How to read the tables

- `q = floor(2n / 3) + 1` (`bft_quorum_threshold`, `crates/ordering_fast/src/lib.rs:345`) and `f = n - q`, the number of validators that can be off while a quorum is left.
- Times are from the client's submit to its confirmation, through `main`'s wallet proxy with its FastPay warm-up and upstream keep-alive switched off, and with the RPC's submit limits raised, on both days (both explained in Network Benchmark v1, Section 2.2).
- In Section 2.2, the `main` rows at 16 and 25 come from the minutes before a stop, and the #492 rows are from the binary of `38a52f099`. The two days differ in binary, machines and places, so their numbers are not compared with each other; each table compares sizes within one day.
- The one-machine rows of #356 put 25 validators on 16 cores. The page's "2.62 s of a 3 s gap" is #356's extra CPU of proposing; with the 0.56 s every validator spends, the proposer's total there is 3.18 s. On separate machines the proposer's total at 25 was 1.83 s with one sender† and 2.40 s under 20 senders on 3 December, and 2.95 s under 20 senders on 4 December.
- **How the rows marked † were measured.** The round is the gap between two consecutive `block` events of the loop (M3 of Network Benchmark v1). CPU per block is the CPU time of the transport, RPC and signer services from 0.5 s samples of their control groups, a block's window running from the previous block's end to its own; the medians rest on 21 blocks at 16 and 15 at 25 with one sender, and on 195, 13 and 14 blocks at 6, 16 and 25 under 20 senders. Bytes sent are all traffic of each machine's network interface, the client's included, from 0.5 s samples between blocks less than 60 s apart.
- There is no fixed block time. The loop makes a block when it has transactions and an empty heartbeat block after five idle minutes (`DEFAULT_HEARTBEAT_INTERVAL_MS`, `crates/node/src/validator_loop.rs:43`). "One block every 3 s" is the Network P0s page's assumption for the monthly figures; at 35 the proposer's round under 20 senders, 3.89 s at the median, is longer.

## 3. Part A: the limits today

A **fixed limit** is a constant that, once crossed, stops the chain or refuses a block or a connection. A **growing cost** has no constant: it rises with every validator until a budget is missed.

| # | Limit | Kind | Where (at `b55e4f0a2` unless noted) | How it grows with `n` | Where it binds | What shows it |
| --- | --- | --- | --- | --- | --- | --- |
| L1 | **Request slots, on `main`.** A validator's transport service answers 16 requests at once, and each open connection holds a slot for its whole life. Every validator that has proposed keeps one pooled vote stream open to each peer, so `n - 1` slots are held | fixed | `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT = 16`, `crates/node/src/main_parts/cli_dispatch.rs:352`; the slot is taken after `accept` and moved into the handler thread, `crates/node/src/transport_runtime.rs:1086-1109`; the pool, `transport_vote_stream_pool`, `:3111` | `n - 1` held slots | at 16 one slot is left for everything else, and every run at 16 stopped; from 17 none. One stop at 16 came with two or three slots still free and is not explained | the runs of 3 December: 4 stops in 4 runs at 16, a stop about 16 blocks after each restart at 25; with the vote streams off, 16 ran 30 minutes. Test on #492: `idle_open_connections_leave_request_slots_free` (`crates/node/src/transport_runtime_tests.rs:710` on #492), which fails on `main` |
| L2 | **Open connections, on #492.** #492 holds a slot only while a request is answered, caps open connections at 256 and closes one idle for 10 s | fixed | `TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS = 256` and `TRANSPORT_VALIDATOR_IDLE_CLOSE_MS = 10_000`, `cli_dispatch.rs:363, 367` on #492; checked at `transport_runtime.rs:1100` on #492 | pooled streams, catch-up sessions and single messages: at most `3(n - 1)` at once by reading | `3(n - 1) > 256` from 87: one more connection is refused and redialled, the chain does not stop | 211 blocks at 16 and 179 at 25 on 3 December, and 202, 185 and 168 blocks at 16, 25 and 35 on 4 December, without a stop and without a `connection` refusal; tests on #492: `connection_over_the_open_cap_gets_a_rejection_line` (`:834`), `connection_past_the_open_cap_is_refused_by_the_accept_loop` (`:1008`), `more_requests_at_once_than_slots_are_all_answered` (`:1059`) |
| L3 | **Threads per validator process.** One thread per open connection, plus threads per peer when the validator leads a round (prepare, precommit, deliveries, attendance, the per-peer queue) | fixed | `TasksMax=1024` in `systemd/postfiat-validator-node.service.example:43`, `systemd/postfiat-validator-transport.service.example:42` and the unit written by `crates/node/src/batch_snapshot.rs:2604` | about `C + S + k(n - 1)`: `S` open connections (at most 256 on #492), `C` about 64 other threads, `k` 2 to 6 threads per peer by reading, 7 with a margin for overlap | 236 at `k = 3`, 142 at `k = 5`, 119 at `k = 6` (914 threads at 100), 102 at `k = 7`. From reading only | highest samples on three validators under 20 senders on #492: 38 threads at 16 and 44 at 25 on 3 December (every 60 s); 40, 56 and 55 at 16, 25 and 35 on 4 December, with #492 at `076cf7ab1`, whose two example units raise `TasksMax` to 4096 (the unit written by `batch_snapshot.rs:2604` still sets 1024). Samples that far apart miss short-lived threads, so they do not bound the peak. No test counts threads |
| L4 | **One frame per block.** The certified send carries a block's batch and its certificate file in one frame of at most 4 MiB; the batch is capped apart, the certificates are not | fixed | `MAX_NODE_TRANSPORT_FRAME_BYTES = 4 * 1024 * 1024`, `crates/node/src/lib.rs:312`; `DEFAULT_MAX_BLOCK_BYTES = 2_000_000` and `MAX_VALIDATOR_LOOP_BLOCK_BYTES = 3_000_000`, `crates/node/src/validator_loop.rs:96, 99`; the sender checks the batch and the certificate file each against the cap (`crates/node/src/transport_cli.rs:1829-1836`); rule A12 and Section 8.4 of `consensus-compact-vote-v1.md` (#490) | about 30,139 bytes per validator whose votes are kept, the three vote sets together; `q` votes per set in the runs of 3 December, up to `n` when a set keeps every vote collected in its round; late votes for earlier heights ride beside the sets in the same file. Fast payment effects ride in the same certificate file and have no cap of their own: live block 1941 carried 1,713,362 bytes of them (#490, Section 8.4) | with a full 2 MB batch: 104 validators when each set holds `q` votes, 70 when it holds all `n`; with the 3 MB cap, 56 and 38. On ML-DSA-87 (arithmetic): 77 and 52 at 2 MB, 41 and 28 at 3 MB. A view change adds a timeout certificate and up to `n` earlier prepare certificates (`crates/ordering_fast/src/consensus_v2.rs:1081`), which lowers every count, and so do fast payment effects | #490's model reproduces the measured blocks at 6, 16 and 25 to the byte; no block near the cap was ever sent, and no test sends one |
| L5 | **The fast payment committee.** It must hold exactly the active validators, and it holds at most 128 | fixed | `MAX_FASTPAY_RECOVERY_VALIDATORS = 128`, `crates/types/src/fastpay_recovery_types.rs:54`, refused at `:213`; "committee members must be exactly the active validators", `crates/node/src/fastpay_committee_prepare.rs:228-229` | the committee is the validator set | at 129 no fast payment committee can be formed, so fast payments cannot be set up; whether anything else stops was not checked | `fastpay_quorum_equals_consensus_quorum_for_every_size` (`fastpay_committee_prepare.rs:815`) covers 1 to 128; no test that 129 is refused |
| L6 | **Other committees of at most 64.** The FastSwap committee holds 4 to 64 validators; an Ethereum checkpoint certificate takes at most 64 votes; the proof committee of `pftl_uniswap_proofs` holds at most 64 members; the Cobalt shadow service refuses a set above its `max_peers` of 64 (that module is disconnected from block ordering) | fixed | `FASTSWAP_MAX_VALIDATORS = 64`, `crates/types/src/fastswap_types.rs:17`, range check at `:233`; `crates/types/src/ethereum_bridge_types.rs:178`; `MAX_COMMITTEE_MEMBERS = 64`, `crates/pftl_uniswap_proofs/src/lib.rs:21`; `crates/node/src/cobalt_shadow.rs:109` | the committee size | at 65, for each of these that must equal the validator set (not checked, O7) | `committee_domain_requires_exact_bft_quorum_for_every_supported_size` (`fastswap_types.rs:2379`) |
| L7 | **The block record.** Each validator in the quorum adds one vote to each of the three vote sets: 6,929 + 11,577 + 11,579 bytes of JSON | growing | `BlockHeader` (`crates/types/src/core_chain.rs:903`): `certificate` at `:929` and `consensus_v2_commit` at `:931`, carried in `BlockRecord` (`:936`); the byte account of #490 | linear in `q`: 30,147.5 bytes per added quorum member from 6 to 25, about 19 KB per added validator. #490's 30,139.4 per added validator is 6,930.8 + 11,580.9 + 11,582.9 in votes (one vote of each set, 6,929 + 11,577 + 11,579 bytes at 6, plus the larger chain's longer chain id and names) and 44.6 in the certificates' other fields, and 0.2 elsewhere; the measured 30,147.5 is per added quorum member, from records that hold `q` votes | budget B3 of Network Benchmark v1 (250 KB at 16 on the new formats); 346,356 bytes at 16 today | 165,424 / 346,356 / 527,194 bytes at 6 / 16 / 25 (3 December). The line through 6 and 25 gives 346,309 at 16 and about 738,200 at 35; 4 December measured 738,617 bytes at 35 |
| L8 | **Bytes sent.** The proposer sends the batch and the certificate file to each of `n - 1` peers, and every validator sends its votes to the others | growing | deliveries, one thread per peer, `crates/node/src/transport_runtime.rs:5460` | per block for the whole network, close to the square of `n`; for the proposer, `(n - 1)` times batch plus certificate file | a link's bandwidth. For scale, take a 100 Mbit/s link and one block every 3 s: the proposer passes it from 43 validators with one-transfer blocks (an 11,167-byte batch, the certificate file's fixed 15,846 bytes and `q` votes of 30,139 bytes, #490 Section 2) and from 17 with full 2 MB batches (arithmetic; escaping on the wire moves both lower) | whole network per block with one transfer: 11.9, 26.4 and 49.8 MB at 16, 25 and 35 on 4 December (+89 % for +40 % validators); 12.6 and 26.7 MB at 16 and 25 on 3 December†. Budget B4 (350 GB a month per validator) |
| L9 | **The proposer's work.** It checks each vote it receives and each certificate it builds, one ML-DSA-65 check per vote at several places | growing | receipt `transport_runtime.rs:2912`; certify `crates/ordering_fast/src/consensus_v2.rs:621`; the certificate check `:649`; the commit check `:1108-1109`; block certificate votes `crates/node/src/consensus_artifacts.rs:779` | linear in `n` per block | no fixed point: at 35 the proposer's CPU per block under 20 senders was 4.63 s and it kept 1.19 of its 2 cores busy over its round; CPU seconds are not seconds of the round, so the round (L10) is the measure that decides | proposer CPU per block, median, 20 senders: 1.97 / 2.95 / 4.63 s at 16 / 25 / 35 (4 December, #492, 2 vCPUs); 0.97 / 1.61 / 2.40 s at 6 / 16 / 25 (3 December, `main`). One 16-CPU machine (#356), total of the proposer: 0.57 / 1.78 / 3.18 s |
| L10 | **The round.** Two wide-area vote round trips, plus the proposer's work and the slowest quorum member | growing | the loop's phases, `crates/node/src/validator_loop.rs` | about 0.07 s per added validator from 16 to 25 and 0.11 s from 25 to 35, under 20 senders (4 December) | no budget of its own; B1 (6 s to confirm at the 95th percentile at 16) holds for one transfer at a time and not under 20 senders (Network Benchmark v1, Section 8.2) | at the proposer, under 20 senders, median / 95th: 2.12 / 2.99, 2.77 / 3.77 and 3.89 / 4.97 s at 16, 25 and 35 (4 December) |
| L11 | **No cap on the count.** Neither the consensus sets nor genesis nor the registry limit the number of validators; the quorum has no maximum. #568, merged on 7 December 2026 as `1d01597dc`, adds a cap of 7 for the root-key chain profile only (Section 4.3) | none | `ValidatorSet::try_new`, `crates/ordering_fast/src/lib.rs:61-65`, and `ConsensusV2ValidatorSet::try_new`, `consensus_v2.rs:64-96`, check that the set is not empty and has no duplicate, and the v2 set also checks each name's text and a 1,952-byte public key (`consensus_v2.rs:67-68`), which ties it to ML-DSA-65 keys today; `bft_quorum_threshold`, `lib.rs:345-353` | | none | `computes_supermajority_quorum_thresholds` (`lib.rs:2286`, 1 to 64); `canonicalizes_validator_set_and_rotates_leaders` (`:2302`). The compact vote codec of #490 decodes at most 1,024 validators (`COMPACT_VOTE_SET_MAX_COMMITTEE`, `crates/types/src/compact_vote.rs:23` in #490) |
| L12 | **A block after a view change, in one frame** (reasoned). Such a block carries a timeout certificate of up to `n` votes and up to `n` earlier prepare certificates, each of at least `q` votes | fixed | the bound on earlier certificates, `crates/ordering_fast/src/consensus_v2.rs:1081`; #490, Section 8.4 | at its bound, about `n × q` votes | at the bound, the votes alone pass the frame at 25: 25 × 17 × 11,577 = 4,920,225 bytes against 4,194,304, with an empty batch. How many earlier certificates a real view change carries was not checked (O2) | live block 1941 carried one timeout certificate of 56,250 bytes; no test |
| L13 | **Handler threads joined only at the end of a pass** (reasoned, a fault older than #492). A finished thread that is not joined keeps its stack mapped until the pass of 100,000 accepted connections ends. It binds in time, at every size, not at a count of validators | fixed, in time | handles pushed at `crates/node/src/transport_runtime.rs:1108`, joined at `:1148`; `DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS = 100_000`, `crates/node/src/validator_loop.rs:53` | accepted connections per block about `1 + (n - q) + 2`: a delivery, the attendance messages, two redialled vote streams; 4 at 6, 11 at 25, 14 at 35 | the Linux default of 65,530 memory maps allows about 32,000 such threads, fewer than a pass holds at any size: about 8,000 blocks at 6, 2,900 at 25 and 2,300 at 35 (O4) | reasoned from the code, not run; no test |

Not limits on the count, although they shape the numbers: the wait before validators move past a proposer that is off is 30 s at view 0 and doubles per view up to 300 s (`DEFAULT_VIEW_TIMEOUT_MS` and `DEFAULT_MAX_VIEW_TIMEOUT_MS`, `validator_loop.rs:46-47`; the 32 to 33 s measured on 2 December is that wait plus the next round); the RPC's submit limits and the wallet proxy's caps do not depend on `n`.

**So, today.** At `b55e4f0a2`, before #492, L1 stopped the chain at 16. With #492, counted for a block without a view change and without fast payment effects, the lowest fixed limit that surely applies is L4 at 70 to 104 on today's formats with a 2 MB batch; L6 binds at 65 only for a committee that must equal the validator set (O7); then L3 at 102 to 236 by reading, and L5 at 129. Fast payment effects (O8) and L12 could fill the frame at 25 and are open; L13 binds in time at every size. L2 refuses and redials from 87 without stopping the chain. Below those, what grows is the block (L7), the bytes sent (L8), the proposer's work (L9) and the round (L10).

## 4. Part B: the cap (proposed, not implemented)

| # | Rule |
| --- | --- |
| S1 | **The validator list has a cap.** `max_active_validators` is a parameter of the first block of the new chain. A genesis whose `validator_count` (`crates/types/src/core_chain.rs:353`) or initial registry is larger is refused, and a validator registry update that would make the active set longer is refused when it is admitted and again when it activates. A cap can be changed only by a governance amendment (S4). On the new chain the cap is no higher than the cap of the fast payment committee, because that committee must be the whole active set (L5, Section 4.3). |
| S2 | **The cap is 25, for now.** 25 ran without a stop on 3 and 4 December (Sections 2.1 and 2.2). On ML-DSA-65 it meets S3 (b) for L1 to L6 with #492 merged, with the batch cap at 2,000,000 bytes and, by half a validator, at 3,000,000; on ML-DSA-87 it needs the batch cap kept at 2,000,000 or the compact vote format (Section 4.1). It holds only with #492 installed on every validator and with L13 repaired (O4). Not shown yet, and each a condition before the cap is final: a counted run at 25 that passes S3 (a), with its worst cases (the 4 December run is a rehearsal, because R1 to R5 of Network Benchmark v1 are not merged); ML-DSA-87 at 25 (O5); numbers for L12 and the fast payment effects of L4 (O2, O8); and the merge of PR_CODE, without which the fast payment committee caps the new chain at 7 (Section 4.3, C5). 35 ran without a stop at the price of Section 4.2; a raise to 35 goes through S4. |
| S3 | **The rule that sets the cap.** The cap is the largest `n` that meets both: (a) a counted run of Network Benchmark v1 at `n` passes every correctness condition of its Section 8.1 and every budget the owner has set; (b) every fixed limit of Part A binds only above `1.5 n`, counted with the chain's signature scheme, its vote format, its batch cap and all `n` votes in each vote set. L12 and the fast payment effects of L4 have no number yet (O2, O8); until they do, every cap is provisional. L13 does not depend on `n`, so it is not counted here: its repair is a condition of any cap. The margin of 1.5 lets the cap rise by one step of about 1.4 times, as from 25 to 35, without meeting a fixed limit first. All `n` votes, not `q`, because a set may hold every vote collected in its round, up to `n` (rule A6 of `consensus-compact-vote-v1.md`); the late votes for earlier heights ride beside the three sets in the same certificate file. |
| S4 | **Raising the cap.** An amendment that raises the cap names a counted run at the new `n` (its summary, Network Benchmark v1 Section 9) and this spec's Section 4.1 recomputed at the commit the validators run. |
| S5 | **A change that moves a fixed limit re-applies S3 before it activates.** A new signature scheme, a new vote format, a higher batch cap or a smaller committee cap is checked against the cap in force. |
| S6 | **Each fixed limit that depends on `n` has a test that fails when it binds below `1.5` times the cap** (Section 5, rows marked proposed); L13 has a test that a pass joins its finished threads. |
| S7 | **Each measurement of Section 2 is made again by the benchmark command** at every release, and a number this spec cites without a run or a test says so. |

### 4.1 The fixed limits at 25 and at 35

S3 (b) needs every fixed limit above 37.5 for a cap of 25 and above 52.5 for a cap of 35. With #492 merged, L1 is gone; L2 refuses and redials but does not stop the chain (from 87); L3 binds at 102 or later by reading; L5 at 129; L6 at 65 where it applies. L12 and the fast payment effects are open, and L13 is a condition of any cap (S2, S3). L4, with all `n` votes kept, decides:

| Scheme and vote format | Batch cap | L4 binds at | Cap 25 (needs above 37.5) | Cap 35 (needs above 52.5) |
| --- | --- | ---: | --- | --- |
| ML-DSA-65, today's format | 2,000,000 | 70 | passes | passes |
| ML-DSA-65, today's format | 3,000,000 | 38 | passes, by half a validator | fails |
| ML-DSA-87, today's format | 2,000,000 | 52 | passes | fails, by half a validator |
| ML-DSA-87, today's format | 3,000,000 | 28 | fails | fails |
| ML-DSA-87, compact vote format (#490, format (c)) | 2,000,000 | 117 | passes | passes |
| ML-DSA-87, compact vote format (#490, format (c)) | 3,000,000 | 63 | passes | passes |

The counts are from Section 8.4 of `consensus-compact-vote-v1.md` (#490), with no view change and no fast payment effects. So 35 on the new chain's ML-DSA-87 needs the compact vote format, or the batch cap kept at 2,000,000 and the margin of S3 lowered. On ML-DSA-65 with a 2,000,000-byte batch cap and #492 merged, both 25 and 35 pass L1 to L6; L12 and the fast payment effects are open for both, and L13 must be repaired for both.

### 4.2 The price of 35 against 25

Kept as the record for a later raise under S4. Measured on 4 December on the same machines, under the same load (Section 2.1):

| What | 25 | 35 | Change |
| --- | --- | --- | --- |
| One transfer at a time, submit to confirmed, median | 4.22 s | 4.95 s | +17 % |
| 20 senders, submit to confirmed, median | 7.29 s | 9.63 s | +32 % |
| Stored record of a block with one transfer | 527,559 bytes | 738,617 bytes | +40 % |
| Bytes the whole network sends per one-transfer block | 26.4 MB | 49.8 MB | +89 % |
| The proposer's round per block under 20 senders, median | 2.77 s | 3.89 s | +40 %; above the 3 s between blocks the Network P0s page assumes |
| The proposer's CPU per block under 20 senders, median | 2.95 s | 4.63 s | +57 %; 1.19 of 2 cores busy over the round |

The 95th percentile of one transfer at a time barely moves (6.87 to 6.96 s). The compact vote format of #490 shrinks the votes, which make up most of each block and of the bytes sent (+40 % and +89 % here); the proposer's checks per vote, whose CPU grew most (+57 %), stay. Above 35 this spec proposes no step without that format and a new run.

### 4.3 The fast payment committee on the new chain (open until PR_CODE merges)

On `main` the fast payment committee must be exactly the active validators (L5; also `fastpay_committee_rules_v1` in `crates/node/src/consensus_artifacts.rs:3679` at `f3eba7dcd`), and `fast-lanes-v1.md` Section 6.3 carries that rule to the new chain until a committee-overlap or checkpoint-authority proof is qualified. A cap on the committee is then a cap on the validator list, and S5 re-applies S3 to it. The caps:

| Cap | What it limits | Where | Why |
| --- | --- | --- | --- |
| 7 validators, 16 inputs, on `main` | the validator set of the root-key chain profile, which is its fast payment committee: refused at genesis, at admission, when the committee is prepared, in recovery and at the RPC | `FASTPAY_LAUNCH_COMMITTEE_CAP = 7`, `crates/types/src/fastpay_recovery_types.rs:56` on `main` (#568, merged as `1d01597dc`); checked at `crates/types/src/validator_profile.rs:235` and `crates/types/src/validator_profile/changes.rs:64` | a recovery filing signed by 5 of 7 with ML-DSA-87 measured 106,120 B to reveal and 117,682 B to cancel (120,312 B with the longest fields), inside the 131,072 B request limit ([#568 comment of 7 December](https://github.com/postfiatorg/postfiatl1v2/pull/568#issuecomment-7473456487)) |
| 16, supported ceiling 22 | the fast payment committee, equal to the active validator set | `fast-lanes-v1.md` Section 6.3 on `superstructure/manifests` (#569) | the earlier planned compact encoding; superseded by the row below once PR_CODE merges |
| 25 validators, 64 inputs, in PR_CODE (draft, not merged) | the same as the 7 of `main` | `FASTPAY_LAUNCH_COMMITTEE_CAP`, `FASTPAY_PROFILE_COMMITTEE_CEILING` and the new `FASTPAY_PROFILE_INPUT_CAP` in `fastpay_recovery_types.rs`, at HEAD_CODE | the recovery filing has a compact binary form that expands back to the exact signed bytes (codec at `59bd8d710`), and the transaction id is taken over those compact bytes; at 25 validators and 64 inputs it fits with 10 % spare |

`main` stays at 7 validators and 16 inputs until PR_CODE merges.

**Filing sizes, long strings** (255-byte ids, 8 outputs, 4 memos; the larger of reveal and cancel; source: the measurements and formulas of the compact codec's report of 8 December, not published). The sizes are measured at 7 validators or fewer and computed above; each largest `n` rests on a computed size and is marked so.

| Form | 16 inputs: largest `n` under 131,072 B / under 117,964 B (10 % spare) | 64 inputs: largest `n` under 131,072 B / under 117,964 B | Cancel at 25, 64 inputs |
| --- | --- | --- | --- |
| Today's form on `main` (every signature and key as hex text) | 7 / 5 (computed) | 4 / 2 (computed) | 360,144 B (computed) |
| The earlier planned form (`fast-lanes-v1.md` Section 6.3: binary votes, one shared attestation header) | 20 / 16 (computed) | 19 / 14 (computed) | 149,344 B (computed) |
| The compact form (PR_CODE) | 29 / 25 (computed) | 28 / 25 (computed) | 116,425 B (computed) |

At 7 validators and 64 inputs the compact form measured 57,790 B to reveal and 57,805 B to cancel, against 113,571 B to reveal in today's form, whose cancel of 152,568 B (computed) its encoder refuses. Under S3 (b) the filing limit would have to bind above 37.5; it binds at 28 (computed), so the cap of 25 rests on the 10 % spare, not on the margin of 1.5 (C2).

**Checked and not binding at 25** (from reading the code at `81c0a4587`; time from the measured ML-DSA-87 check of 255.8 µs):

- The committee-overlap proof: not needed while the committee equals the validator set; two quorums of 17 of 25 share 9 = `f + 1` at any `n`.
- The committee rules at install (`verify_fastpay_committee_rules_v1`, `consensus_artifacts.rs:3796`): only the quorum and a minimum of 4 members depend on `n`.
- Verification units per batch (3,072 usable of 4,096): a reveal costs 36 at 17 signers, a cancel 770 at any `n`.
- Fees: nothing in `fastpay_minimum_fee_atoms` grows with `n`.
- Time: a reveal at 17 signers takes 4.6 ms of checks, a cancel up to 9.2 ms, a worst-case block about 0.7 s, against deadlines of 15 s and more (computed).
- The signer guard: it keeps one entry per input, not per member.
- Consensus: L4 binds at 63 or 117 with compact ML-DSA-87 votes, L5 at 129, L6 at 65.
- The batch's 786,432 B of JSON: about 3 reveals or 2 cancels per batch at 25; it costs throughput and does not refuse a filing.

**The next limits.** A block after a view change (L12) is estimated to fill its frame near 27 validators with the root profile's batch of about 1 MiB (computed; O2). The fast payment effects anchored per block have a count cap of 64 (`MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK`) but no byte cap (O8). 30 validators need a further step: the compact cancel at 30 is 135,965 B (computed), over the limit, and the only changes that bring it inside the 10 % spare are outputs that name a 48-byte digest instead of the 2,592-byte key (a new order version, 115,613 B (computed)) or a higher request limit.

Nothing in this section was measured on a chain: every run of Section 2 used ML-DSA-65 and today's vote format, and no filing above 7 validators has been built yet; the bound test of PR_CODE at 25 replaces the computed sizes once it runs.

## 5. Rule-to-evidence table

| Rule or limit | Function or constant | Test | State |
| --- | --- | --- | --- |
| L1 | `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT`, the accept loop in `transport_runtime.rs:1086-1109` | `idle_open_connections_leave_request_slots_free` on #492: fails on `main`, passes on #492 | exists on #492 |
| L2 | `TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS` on #492 | `connection_over_the_open_cap_gets_a_rejection_line`, `connection_past_the_open_cap_is_refused_by_the_accept_loop` on #492 | exists on #492; proposed: `open_connections_stay_under_the_cap_with_three_streams_per_peer_at_one_and_a_half_times_the_validator_cap` |
| L3 | `TasksMax=1024` in the units | `deployment_validator_unit_stage_is_canonical_and_non_overwriting` (`crates/node/src/tests/snapshot_deployment.rs:3072`) checks only that the unit has the line | proposed: `transport_threads_at_a_leader_turn_stay_under_tasks_max_at_one_and_a_half_times_the_cap`, counting the process's threads at the peak of a round with that many peers |
| L4 | `MAX_NODE_TRANSPORT_FRAME_BYTES`, `DEFAULT_MAX_BLOCK_BYTES`; the checks at `transport_cli.rs:1829-1836` | none sends a block near the cap | proposed: `a_full_batch_with_every_vote_fits_one_frame_at_one_and_a_half_times_the_cap`, building the certificate file for that many validators, each allowed scheme and the configured batch cap, and checking the frame against the cap |
| L5 | `MAX_FASTPAY_RECOVERY_VALIDATORS` | `fastpay_quorum_equals_consensus_quorum_for_every_size` (1 to 128) | proposed: `fastpay_committee_holds_one_and_a_half_times_the_validator_cap` |
| L6 | `FASTSWAP_MAX_VALIDATORS`, `MAX_COMMITTEE_MEMBERS`, the checkpoint vote cap, `max_peers` | `committee_domain_requires_exact_bft_quorum_for_every_supported_size` | proposed only for a committee that must be the validator set (O7) |
| L7, L8, L9, L10 | measured | the runs of Section 2; from now on the benchmark command of Network Benchmark v1 | measured at 6, 16, 25 and 35 |
| L11 | `ValidatorSet::try_new`, `ConsensusV2ValidatorSet::try_new`, `bft_quorum_threshold` | `computes_supermajority_quorum_thresholds`, `canonicalizes_validator_set_and_rotates_leaders` | exists |
| L12 | the bound on earlier certificates in `verify_consensus_v2_commit` | none | proposed: `a_view_change_block_at_the_bound_of_earlier_certificates_fits_one_frame_at_the_cap`, once O2 gives the real bound |
| L13 | the handle list of the accept loop | none | proposed: `a_pass_joins_finished_handler_threads_before_the_memory_map_limit`, written with the repair of the older fault |
| S1 | proposed | proposed: `a_genesis_longer_than_the_cap_is_refused`, `a_registry_update_past_the_cap_is_refused_at_admission_and_at_activation` | proposed |
| S2 | proposed | the runs of 4 December at 16, 25 and 35 (a rehearsal); then the conditions and open points of S2: #492 installed, the L13 repair with its test, the batch cap at 2,000,000, a counted run at 25 with its worst cases, ML-DSA-87 at 25, numbers for L12 and the fast payment effects (O2, O8), and an answer to C5 | proposed |
| S3, S4, S5, S6 | proposed | the tests of L1 to L6 and L12 at the cap in force, the L13 test, and a counted run | proposed |
| S7 | proposed | the benchmark command of Network Benchmark v1 (its repair R5) at every release | proposed |

## 6. Decisions for the owner

| # | Decision | Our proposal |
| --- | --- | --- |
| C1 | The cap's value | 25 for now, as the owner decided on 4 December 2026, with the conditions and the open points of S2. 35 is measured (Section 4.2) and is the candidate for a later raise under S4 |
| C2 | The margin of S3 (b) | 1.5 |
| C3 | Where the cap lives | a parameter of the first block, changed only by a governance amendment (S1, S4) |
| C4 | Whether the batch cap may rise above 2,000,000 bytes on the new chain | not while today's vote format is used: at 3,000,000 and ML-DSA-87 L4 binds at 28 |
| C5 | How the fast payment committee and the new chain's validator list are capped | the root-key profile's fast payment committee equals the validator set, and both are capped at 25 by PR_CODE; open until PR_CODE merges (Section 4.3) |

## 7. Open items

- O1. **The runs of 4 December** used #492 at `076cf7ab1`; any later change to #492 was not run on machines. Each size ran once.
- O2. **A view change in one frame (L12).** How many earlier prepare certificates a real view change carries was not checked. If it can reach the code's bound, a byte cap on a block's certificates is needed before any cap can hold.
- O3. **The peak thread count** at a leader's turn was not measured (L3).
- O4. **Handler threads joined only at the end of a pass (L13).** Reasoned from the code, not run, and binding at every size. The W6 long run of Network Benchmark v1 lasts about 1,200 blocks at one block every 3 s, so it does not reach it; the repair, with a test that a pass joins finished threads, is a condition of any cap.
- O5. **ML-DSA-87 at scale.** No validator vote on ML-DSA-87 exists; its CPU cost per block (L9) is not known.
- O6. **12 validators** were not run.
- O7. **Whether the committees of L6 must equal the validator set** was not checked.
- O8. **Fast payment effects in the frame have no cap of their own** (L4). Until they do, no count of L4 includes them.
- O9. **The fast payment committee on the new chain** (Section 4.3, C5) caps the validator list at 7 on `main` until PR_CODE merges. Its filing sizes above 7 validators are computed until the bound test of PR_CODE runs at 25, and no run used the new signature profile.

## 8. How to check this spec

- Every constant, function and test of Sections 3 and 5 is found at `b55e4f0a2` with `git grep -n` on its name; those marked "on #492" with `git grep -n <name> 1bf1fe2f1`.
- The frame counts of L4 and Section 4.1 are in Section 8.4 of `consensus-compact-vote-v1.md` and are reproduced with its `scripts/compact-vote-size-model` (#490).
- The measurements of Section 2.2 are in the 3 December handoff, the run comment on #492 and issue #356; the figures marked † are in the run record of 3 December. Those of Section 2.1 are in the run record of 4 December. Neither record is published.
- The arithmetic of L3, L7, L8, L9 and L10 is shown in the row it belongs to.
