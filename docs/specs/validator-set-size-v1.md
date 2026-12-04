# Validator Set Size v1

**Status:** Part A (limits L1 to L11) describes code that exists at the commit below and the runs that measured it. Part B (rules S1 to S7) is **proposed, not implemented**: no cap on the validator list exists in the code today, and the tests Part B names as proposed do not exist yet.
**Version scope:** `postfiatl1v2` `main` at `b55e4f0a2`. Every cited file, line, constant, function and test is read at that commit, except where the text says "on #492", which means branch `fix/transport-slot-per-request-20261203` at `1bf1fe2f1`, or "in #490", which means branch `consensus/compact-vote-v1-20261203`.
**Component:** consensus and networking; validator-service for the service units.
**Answers:** in section 4 of the [Network P0s page](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/big_milestone/pillars/12-network-p0s.md) (branch `superstructure/manifests`), the items "Find where the proposer's time goes at 25 validators" (in part: Section 3, L7) and "Baseline at 6, 12, 16 and 25 validators on separate machines" (6, 16 and 25 measured; 12 not run). The owner decided on 3 December 2026 to cap the validator list, with 25 working today and 35 to be tested and compared with 25.
**Measured with:** the runs of 2 and 3 December 2026 on rented machines (Section 2); how a run is made and recorded from now on is [Network Benchmark v1](network-benchmark-v1.md).

## 1. What this spec does, and its limits

Every validator added makes a block larger, makes the network send more per block and gives the proposer more votes to check. Some limits in the code are fixed numbers that stop the chain or refuse a block when crossed; others grow slowly until a budget is missed. This spec lists both kinds (Part A), with the measurements that show them, and proposes a cap on the validator list and the rule that sets and raises it (Part B).

The short answer today: on `main` the chain stops making blocks at 16 validators and above (L1). With the repair #492 it ran at 16 and at 25 without a stop. The next fixed limits are far above 25. What grows with every validator is the block, the bytes sent and the proposer's work; at 25 the proposer's CPU per block is 1.83 s on a 2-vCPU machine with one transfer per block.

### 1.1 Limits, stated first

- **All measurements are on ML-DSA-65 and today's vote format.** ML-DSA-87 signatures are larger and slower to check; no validator vote on ML-DSA-87 exists yet, so its cost at scale is arithmetic only (L4, L5).
- **The runs at 16 and 25 are short.** About 15 minutes each with #492 (211 and 179 blocks); no proposer was switched off, no validator restarted.
- **35 validators are not measured yet.** A run on 4 December measures 35 against 25 on the same machines; its numbers go into the 35 column of Section 2 (open item O1).
- **The fixed limits of L2 and L3 are from reading the code and from arithmetic**, not from a run at that size.
- **"Proposer CPU per block" comes from 0.5 s samples of the service groups**, split by the windows between blocks (Section 2.1); it is approximate under load.

## 2. What was measured by size

All rows are from runs with one validator per machine on 2-vCPU or 3-vCPU, 4 GB machines in 13 places on four continents, the client (load driver and wallet proxy) on its own machine. Sources: the [3 December handoff](../handoffs/2026-12-03___dravlic__sixteen_validators_stop_on_separate_machines_the_compact_vote_and_the_read_summary.md), the run report of 3 December kept with the raw records outside this repository, and issue [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356) for the one-machine rows.

| Measure | 6 | 16 | 25 | 35 |
| --- | --- | --- | --- | --- |
| Quorum `q` and validators that may be off `f` | 5 and 1 | 11 and 5 | 17 and 8 | 24 and 11 |
| Keeps making blocks, `main` `8564eb18d` | yes: 227 blocks in 30 minutes | no: 4 stops in 4 runs, within 2 to 4 minutes | no: about 16 blocks after each restart | pending (4 December) |
| Keeps making blocks, #492 at `38a52f099` | (not run) | yes: 211 blocks | yes: 179 blocks | pending (4 December) |
| One transfer at a time, submit to confirmed, median / 95th | 3.77 s (`main`) | 4.70 / 5.97 s (#492) | 5.02 / 7.16 s (#492) | pending (4 December) |
| 20 senders, 1,000 transfers, median / 95th / 99th | 6.60 / 11.42 / 90.06 s (`main`) | 7.84 / 10.59 / 12.52 s (#492) | 8.15 / 11.52 / 12.87 s (#492) | pending (4 December) |
| Round, all blocks, median / 95th (#492) | 2.17 s median (`main`) | 2.65 / 3.47 s | 3.25 / 4.47 s | pending (4 December) |
| Stored record of a block with one transfer (`main`) | 165,424 bytes | 346,356 bytes | 527,194 bytes | about 738,000 (arithmetic, Section 3 L5) |
| Sent per block with one transfer, whole network, median (`main`) | (not measured) | 12.6 MB | 26.7 MB | pending (4 December) |
| Sent per block with one transfer, per validator, mean (`main`) | (not measured) | 810 KB | 1,076 KB | pending (4 December) |
| Proposer CPU per block, one sender, median (`main`) | (not measured) | 1.22 s | 1.83 s | pending (4 December) |
| Transport threads per validator, highest sample, 20 senders (#492) | (not measured) | 38 | 44 | pending (4 December) |
| Time to make a block, median, one 16-CPU machine (#356) | 0.44 s | 0.86 s | 1.40 s | |
| Proposer CPU per block, one 16-CPU machine (#356) | 0.40 s | 1.39 s | 2.62 s | |

### 2.1 How to read the table

- `q = floor(2n / 3) + 1` (`bft_quorum_threshold`, `crates/ordering_fast/src/lib.rs:345`) and `f = n - q`, the number of validators that can be off while a quorum is left.
- Times are from the client's submit to its confirmation, through `main`'s wallet proxy with its FastPay warm-up and upstream keep-alive switched off, and with the RPC's submit limits raised (both explained in Network Benchmark v1, Section 2.1).
- The `main` rows at 16 and 25 come from the minutes before a stop. The #492 rows are from the binary of `38a52f099`, before the corrections that led to `1bf1fe2f1`.
- The one-machine rows of #356 put 25 validators on 16 cores. The page's "2.62 s of a 3 s gap" is that row; on separate 2-vCPU machines the proposer's CPU per block at 25 was 1.83 s with one sender and 2.40 s under 20 senders.
- There is no fixed block time. The loop makes a block when it has transactions and an empty heartbeat block after five idle minutes (`DEFAULT_HEARTBEAT_INTERVAL_MS`, `crates/node/src/validator_loop.rs:43`). "One block every 3 s" is the Network P0s page's assumption for the monthly figures, and the round at 25 is already longer than 3 s.

## 3. Part A: the limits today

A **fixed limit** is a constant that, once crossed, stops the chain or refuses a block or a connection. A **growing cost** has no constant: it rises with every validator until a budget is missed.

| # | Limit | Kind | Where (at `b55e4f0a2` unless noted) | How it grows with `n` | Where it binds | What shows it |
| --- | --- | --- | --- | --- | --- | --- |
| L1 | **Request slots, on `main`.** A validator's transport service answers 16 requests at once, and each open connection holds a slot for its whole life. Every validator that has proposed keeps one pooled vote stream open to each peer, so `n - 1` slots are held | fixed | `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT = 16`, `crates/node/src/main_parts/cli_dispatch.rs:352`; the slot is taken after `accept` and moved into the handler thread, `crates/node/src/transport_runtime.rs:1086-1109`; the pool, `transport_vote_stream_pool`, `:3111` | `n - 1` held slots | at 16 one slot is left for everything else; from 17 none. The chain stops | the runs of 3 December: 4 stops in 4 runs at 16, a stop about 16 blocks after each restart at 25; with the vote streams off, 16 ran 30 minutes. Test on #492: `idle_open_connections_leave_request_slots_free` (`crates/node/src/transport_runtime_tests.rs:710` on #492), which fails on `main` |
| L2 | **Open connections, on #492.** #492 holds a slot only while a request is answered, caps open connections at 256 and closes one idle for 10 s | fixed | `TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS = 256` and `TRANSPORT_VALIDATOR_IDLE_CLOSE_MS = 10_000`, `cli_dispatch.rs:363, 367` on #492; checked at `transport_runtime.rs:1100` on #492 | pooled streams, catch-up sessions and single messages: at most `3(n - 1)` at once by reading | `3(n - 1) > 256` from 87: one more connection is refused and redialled, the chain does not stop | 211 blocks at 16 and 179 at 25 without a stop and without a `connection` refusal; tests on #492: `connection_over_the_open_cap_gets_a_rejection_line` (`:834`), `connection_past_the_open_cap_is_refused_by_the_accept_loop` (`:1008`), `more_requests_at_once_than_slots_are_all_answered` (`:1059`) |
| L3 | **Threads per validator process.** One thread per open connection, plus threads per peer when the validator leads a round (prepare, precommit, deliveries, attendance, the per-peer queue) | fixed | `TasksMax=1024` in `systemd/postfiat-validator-node.service.example:43`, `systemd/postfiat-validator-transport.service.example:42` and the unit written by `crates/node/src/batch_snapshot.rs:2604` | about `C + S + k(n - 1)`: `S` open connections (at most 256 on #492), `C` about 64 other threads, `k` 2 to 6 threads per peer by reading | 236 at `k = 3`, 142 at `k = 5`, 119 at `k = 6` (914 threads at 100), 102 at `k = 7`. From reading only | highest samples, taken every 60 s on three validators under 20 senders on #492: 38 threads at 16, 44 at 25. Samples that far apart miss short-lived threads, so they do not bound the peak. No test counts threads |
| L4 | **One frame per block.** The certified send carries a block's batch and its certificate file in one frame of at most 4 MiB; the batch is capped apart, the certificates are not | fixed | `MAX_NODE_TRANSPORT_FRAME_BYTES = 4 * 1024 * 1024`, `crates/node/src/lib.rs:312`; `DEFAULT_MAX_BLOCK_BYTES = 2_000_000` and `MAX_VALIDATOR_LOOP_BLOCK_BYTES = 3_000_000`, `crates/node/src/validator_loop.rs:96, 99`; rule A12 and Section 8.4 of `consensus-compact-vote-v1.md` (#490) | about 30,139 bytes per vote kept, for each of the three vote sets together; `q` votes per set today, up to `n` when late votes are carried | with a full 2 MB batch: 104 validators when each set holds `q` votes, 70 when it holds all `n`; with the 3 MB cap, 56 and 38. On ML-DSA-87 (arithmetic): 77 and 52 at 2 MB, 41 and 28 at 3 MB. A view change adds a timeout certificate and up to `n` earlier prepare certificates (`crates/ordering_fast/src/consensus_v2.rs:1081`), which lowers every count | #490's model reproduces the measured blocks at 6, 16 and 25 to the byte; no block near the cap was ever sent; `certified_send_job_rejects_corrupt_and_oversized_records` (`crates/node/src/transport_protocol.rs:4397`) checks that an oversized file is refused, not where the cap binds |
| L5 | **The fast payment committee.** It must hold exactly the active validators, and it holds at most 128 | fixed | `MAX_FASTPAY_RECOVERY_VALIDATORS = 128`, `crates/types/src/fastpay_recovery_types.rs:54`; "committee members must be exactly the active validators", `crates/node/src/fastpay_committee_prepare.rs:228-229` | the committee is the validator set | at 129 no fast payment committee can be formed | `fastpay_quorum_equals_consensus_quorum_for_every_size` (`fastpay_committee_prepare.rs:815`) covers 1 to 128; no test that 129 is refused |
| L6 | **The FastSwap committee.** It holds 4 to 64 validators | fixed | `FASTSWAP_MAX_VALIDATORS = 64`, `crates/types/src/fastswap_types.rs:17`, range check at `:233` | the committee size | at 65, if that committee must be the validator set (not checked) | the range loop at `fastswap_types.rs:2380` |
| L7 | **The block record.** Each validator in the quorum adds one vote to each of the three vote sets: 6,929 + 11,577 + 11,579 bytes of JSON | growing | `BlockRecord`, `crates/types/src/core_chain.rs:924-929`; the byte account of #490 | linear in `q`: 30,147.5 bytes per added quorum member from 6 to 25, about 19 KB per added validator | budget B3 of Network Benchmark v1 (250 KB at 16 on the new formats); 346,356 bytes at 16 today | 165,424 / 346,356 / 527,194 bytes at 6 / 16 / 25. The line through 6 and 25 gives 346,309 at 16, 47 bytes from the measured |
| L8 | **Bytes sent.** The proposer sends the batch and the certificate file to each of `n - 1` peers, and every validator sends its votes to the others | growing | deliveries, one thread per peer, `crates/node/src/transport_runtime.rs:5460` | per block for the whole network, close to the square of `n`; for the proposer, `(n - 1)` times batch plus certificate file | a link's bandwidth: with quorum votes and one block every 3 s the proposer sends more than 100 Mbit/s from 44 validators; with full 2 MB batches, from 20 (arithmetic) | whole network per block with one transfer: 12.6 MB at 16, 26.7 MB at 25 (2.1 times for 1.56 times the validators); per validator 810 KB and 1,076 KB. Budget B4 (350 GB a month per validator) |
| L9 | **The proposer's work.** It checks each vote it receives and each certificate it builds, one ML-DSA-65 check per vote at several places | growing | receipt `transport_runtime.rs:2912`; certify `crates/ordering_fast/src/consensus_v2.rs:621`; the certificate check `:649`; the commit check `:1108-1109`; block certificate votes `crates/node/src/consensus_artifacts.rs:779` | linear in `n` per block | a straight line through the three medians under 20 senders reaches 3.0 CPU seconds per block near 34 validators (arithmetic); CPU seconds on 2 vCPUs are not seconds of the round, so the round (L10) is the measure that decides | proposer CPU per block, median, 20 senders: 0.97 / 1.61 / 2.40 s at 6 / 16 / 25 (`main`); one sender: 1.22 / 1.83 s at 16 / 25. One 16-CPU machine (#356): 0.40 / 1.39 / 2.62 s |
| L10 | **The round.** Two wide-area vote round trips, plus the proposer's work and the slowest quorum member | growing | the loop's phases, `crates/node/src/validator_loop.rs` | about 0.07 s per added validator from 16 to 25 with #492 | budget B2 (time to make a block under 1.5 s at the 95th percentile at 16) and B1 (6 s to confirm at the 95th percentile at 16) | median / 95th of all blocks with #492: 2.65 / 3.47 s at 16, 3.25 / 4.47 s at 25 |
| L11 | **No cap on the count.** Neither the consensus sets nor genesis nor the registry limit the number of validators; the quorum has no maximum | none | `ValidatorSet::try_new`, `crates/ordering_fast/src/lib.rs:61-63`, and `ConsensusV2ValidatorSet::try_new`, `consensus_v2.rs:64-93`, check only that the set is not empty and has no duplicate; `bft_quorum_threshold`, `lib.rs:345-353` | | | `computes_supermajority_quorum_thresholds` (`lib.rs:2286`, 1 to 64); `canonicalizes_validator_set_and_rotates_leaders` (`:2302`). The compact vote codec of #490 decodes at most 1,024 validators (`COMPACT_VOTE_SET_MAX_COMMITTEE`, `crates/types/src/compact_vote.rs:23` in #490) |

Not limits on the count, although they shape the numbers: the wait before validators move past a proposer that is off is 30 s at view 0 and doubles per view up to 300 s (`DEFAULT_VIEW_TIMEOUT_MS` and `DEFAULT_MAX_VIEW_TIMEOUT_MS`, `validator_loop.rs:46-47`; the 32 to 33 s measured on 2 December is that wait plus the next round); the RPC's submit limits and the wallet proxy's caps do not depend on `n`.

**So, today.** On `main` L1 stops the chain at 16. With #492 the lowest fixed limit is L4 at 70 to 104 on today's formats with a 2 MB batch, then L3 near 100 by reading, then L5 at 129. Below those, what grows is the block (L7), the bytes sent (L8), the proposer's work (L9) and the round (L10).

## 4. Part B: the cap (proposed, not implemented)

| # | Rule |
| --- | --- |
| S1 | **The validator list has a cap.** `max_active_validators` is a parameter of the first block of the new chain. A genesis file whose validator list is longer is refused, and a validator registry update that would make the active set longer is refused when it is admitted and again when it activates. A cap can be changed only by a governance amendment (S4). |
| S2 | **The cap starts at 25.** 25 is the largest size measured to run without a stop (179 blocks and 1,000 transfers under 20 senders with #492). It passes S3 (b) on today's chain and on the new chain with ML-DSA-87 at a 2,000,000-byte batch cap (Section 4.1). |
| S3 | **The rule that sets the cap.** The cap is the largest `n` that meets both: (a) a counted run of Network Benchmark v1 at `n` passes every correctness condition of its Section 8.1 and every budget the owner has set; (b) every fixed limit of Part A (L1 to L6) binds only above `1.5 n`, counted with the chain's signature scheme, its vote format, its batch cap and all `n` votes in each vote set. The margin of 1.5 lets the cap rise by one step, as from 25 to 35 (1.4 times), without meeting a fixed limit first. All `n` votes, not `q`, because late votes ride in the certificate file. |
| S4 | **Raising the cap.** An amendment that raises the cap names a counted run at the new `n` (its summary, Network Benchmark v1 Section 9) and this spec's Section 4.1 recomputed at the commit the validators run. |
| S5 | **A change that moves a fixed limit re-applies S3 before it activates.** A new signature scheme, a new vote format, a higher batch cap or a smaller committee cap is checked against the cap in force. |
| S6 | **Each fixed limit has a test that fails when it binds below `1.5` times the cap** (Section 5, rows marked proposed). |
| S7 | **Each measurement of Section 2 is made again by the benchmark command** at every release, and a number this spec cites without a run or a test says so. |

### 4.1 The rule applied to 25 and to 35

S3 (b) needs every fixed limit above 37.5 for a cap of 25 and above 52.5 for a cap of 35. L1 is gone with #492; L2 refuses and redials but does not stop the chain (from 87); L3 binds at 102 or later by reading; L5 at 129; L6 at 65 if it applies. L4, with all `n` votes kept, decides:

| Scheme and vote format | Batch cap | L4 binds at | Cap 25 (needs above 37.5) | Cap 35 (needs above 52.5) |
| --- | --- | ---: | --- | --- |
| ML-DSA-65, today's format | 2,000,000 | 70 | passes | passes |
| ML-DSA-65, today's format | 3,000,000 | 38 | passes, by half a validator | fails |
| ML-DSA-87, today's format | 2,000,000 | 52 | passes | fails, by half a validator |
| ML-DSA-87, today's format | 3,000,000 | 28 | fails | fails |
| ML-DSA-87, compact vote format (#490, format (c)) | 2,000,000 | 117 | passes | passes |
| ML-DSA-87, compact vote format (#490, format (c)) | 3,000,000 | 63 | passes | passes |

The counts are from Section 8.4 of `consensus-compact-vote-v1.md` (#490), with no view change and no fast payment effects. So 35 on the new chain's ML-DSA-87 needs the compact vote format, or the batch cap kept at 2,000,000 and the margin of S3 lowered. On today's chain (ML-DSA-65, 2,000,000) both 25 and 35 pass S3 (b); 35 still needs S3 (a), its own counted run.

## 5. Rule-to-evidence table

| Rule or limit | Function or constant | Test | State |
| --- | --- | --- | --- |
| L1 | `TRANSPORT_VALIDATOR_MAX_IN_FLIGHT`, the accept loop in `transport_runtime.rs:1086-1109` | `idle_open_connections_leave_request_slots_free` on #492: fails on `main`, passes on #492 | exists on #492 |
| L2 | `TRANSPORT_VALIDATOR_MAX_OPEN_CONNECTIONS` on #492 | `connection_over_the_open_cap_gets_a_rejection_line`, `connection_past_the_open_cap_is_refused_by_the_accept_loop` on #492 | exists on #492; proposed: `open_connections_stay_under_the_cap_with_three_streams_per_peer_at_one_and_a_half_times_the_validator_cap` |
| L3 | `TasksMax=1024` in the units | `deployment_validator_unit_stage_is_canonical_and_non_overwriting` (`crates/node/tests/snapshot_deployment.rs:3072`) checks only that the unit has the line | proposed: `transport_threads_at_a_leader_turn_stay_under_tasks_max_at_one_and_a_half_times_the_cap`, counting the process's threads at the peak of a round with that many peers |
| L4 | `MAX_NODE_TRANSPORT_FRAME_BYTES`, `DEFAULT_MAX_BLOCK_BYTES` | `certified_send_job_rejects_corrupt_and_oversized_records` refuses an oversized file | proposed: `a_full_batch_with_every_vote_fits_one_frame_at_one_and_a_half_times_the_cap`, building the certificate file for that many validators, each allowed scheme and the configured batch cap, and checking the frame against the cap |
| L5 | `MAX_FASTPAY_RECOVERY_VALIDATORS` | `fastpay_quorum_equals_consensus_quorum_for_every_size` (1 to 128) | proposed: `fastpay_committee_holds_one_and_a_half_times_the_validator_cap` |
| L6 | `FASTSWAP_MAX_VALIDATORS` | the range loop of `fastswap_types.rs:2380` | proposed only if the FastSwap committee must be the validator set (open item) |
| L7, L8, L9, L10 | measured | the runs of Section 2; from now on the benchmark command of Network Benchmark v1 | measured at 6, 16 and 25; 35 below |
| L11 | `ValidatorSet::try_new`, `ConsensusV2ValidatorSet::try_new`, `bft_quorum_threshold` | `computes_supermajority_quorum_thresholds`, `canonicalizes_validator_set_and_rotates_leaders` | exists |
| S1 | proposed | proposed: `a_genesis_longer_than_the_cap_is_refused`, `a_registry_update_past_the_cap_is_refused_at_admission_and_at_activation` | proposed |
| S3, S4, S5 | proposed | the tests of L1 to L6 at the cap in force, and a counted run | proposed |

## 6. Decisions for the owner

| # | Decision | Our proposal |
| --- | --- | --- |
| C1 | The cap's value | 25 now. 35 once a counted run at 35 passes and, on ML-DSA-87, once the compact vote format is in (Section 4.1) |
| C2 | The margin of S3 (b) | 1.5 |
| C3 | Where the cap lives | a parameter of the first block, changed only by a governance amendment (S1, S4) |
| C4 | Whether the batch cap may rise above 2,000,000 bytes on the new chain | not while today's vote format is used: at 3,000,000 and ML-DSA-87 L4 binds at 28 |

## 7. Open items

- O1. **35 validators.** The 35 column of Section 2 is filled from the run of 4 December, which also repeats 25 on the same mix of machines with #492's final head.
- O2. **A view change in one frame.** A block after a view change carries a timeout certificate and up to `n` earlier prepare certificates (`consensus_v2.rs:1081`), each of at least `q` votes. At that bound the votes alone are about `n × q × 11,577` bytes, more than the frame at 25 even with an empty batch. How many earlier certificates a real view change carries was not checked; live block 1941 carries one timeout certificate of 56,250 bytes.
- O3. **The peak thread count** at a leader's turn was not measured (L3).
- O4. **Handler threads are joined only at the end of a pass** of 100,000 accepted connections (`DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS`, `validator_loop.rs:53`), a fault older than #492. At about 11 accepted connections per block at 25 validators (one delivery, about `n - q` attendance messages, two redialled vote streams), a pass lasts about 9,000 blocks. A finished thread that is not joined keeps its stack mapped, and the Linux default of 65,530 memory maps allows about 32,000 such threads, reached after about 2,900 blocks at 25. Reasoned from the code, not run.
- O5. **ML-DSA-87 at scale.** No validator vote on ML-DSA-87 exists; its CPU cost per block (L9) is not known.
- O6. **12 validators** were not run.
- O7. **Whether the FastSwap committee must equal the validator set** (L6) was not checked.

## 8. How to check this spec

- Every constant, function and test of Sections 3 and 5 is found at `b55e4f0a2` with `git grep -n` on its name; those marked "on #492" with `git grep -n <name> 1bf1fe2f1`.
- The frame counts of L4 and Section 4.1 are in Section 8.4 of `consensus-compact-vote-v1.md` and are reproduced with its `scripts/compact-vote-size-model` (#490).
- The measurements of Section 2 are in the 3 December handoff, issue #356 and the run report of 3 December kept with the raw records.
- The arithmetic of L3, L7, L8, L9 and L10 is shown in the row it belongs to.
