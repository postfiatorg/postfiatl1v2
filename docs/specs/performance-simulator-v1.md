# Performance Simulator v1

**Status:** built and run on one machine. LOCAL mode runs end to end, but it is not yet a reliable merge gate on a busy shared machine: its long-run check C6 failed three of five runs of one unchanged binary, and the cause is not established. Every comparison of real results so far ended NOT DECIDED; none has ended PASS or FAIL. MACHINES mode, which would produce the numbers that count, is written and unit-tested and has never been run on any machine. No number in this document is a benchmark result: every run it reports is a LOCAL run, labelled as such. The second review of this tool (rv-521-2, 4 December) found ten limits in how a run is cleaned up and how its result is judged; each is repaired and has a test (Section 10.2).

**Version scope:** `postfiatl1v2` `main` at `bdf79d75d`. Every cited file, constant and command is read at that commit, plus the files this change adds.

**Component:** networking, consensus and validator-service. The simulator measures them. It changes none of their code.

**Purpose:** this answers the owner's ask of 4 December 2026 for a standing tool, "performance simulation", with default templates such as 25 validators. The tool can be rerun when something changes, such as a signature type or vote format. Its results can later feed a KPI view. It is repair R5 of [Network Benchmark v1](network-benchmark-v1.md), "the benchmark command and its record in this repository". It is also the first part of R7, the senders for the order-book swap and the NAV proof.

**Relation to Network Benchmark v1:** that document defines the benchmark. It defines measures M1 to M11, transaction types T1 to T7, loads L0 to L5, worst cases W1 to W7 and the record of a run. This document defines the tool that runs it. Section 3 lists every difference. Network Benchmark v1 rules everywhere else.

**Labels.** Network Benchmark v1 names things by a letter and a number, and this document uses those names where it needs them: M1 is the time to confirm, M4 the block size, W6 the long run, R5 this tool and R6 the repair that lets the block loop propose governance and shielded batches. This document adds two names of its own: C1 to C10 are its pass and fail checks (Section 8) and O1 to O17 its open items (Section 12).

**What works today**, from a LOCAL run on one machine:

- Block size, validator memory, and the time for one payment, swap or NAV submit sent alone are recorded and can be checked against an earlier run.
- A run passes only if every step ran its whole workload and its records cover the run.
- Between two LOCAL runs of the same template on the same machine, `compare` judges size, memory and counts, and catches a chain twice as slow.

**What does not work yet:**

- A bare `run` fails most of the time on a busy shared machine, on check C6, for reasons not yet known (Sections 8.2 and 11.8).
- No real comparison has ended PASS or FAIL. A smaller timing change is reported as NOT DECIDED, not enough evidence, because few times rest on enough observations and earlier runs do not agree closely enough (Sections 8.3 and 11.9).
- MACHINES mode has never been run, so there is no number from separate machines, no time at 25 validators and no measurement of capacity.
- Three of eight transaction-type rows are measured and five are stubbed; the NAV proof is measured without its proof check.

**What waits for the owner:**

1. Rented machines for the first MACHINES run, at 6 validators (open item O1).
2. A quiet machine for a few runs, to settle whether the apply-time rise behind the C6 failures is the chain's own (open item O2).
3. The four budgets of Section 8.3, already requested by Network Benchmark v1 decision D2.
4. Whether this tool is the benchmark command meant by R5, under this name.
5. Whether the block loop will learn to propose governance and shielded batches, which the four stubbed types need (decision D7).

**Recommended path.** Settle C6 on a quiet machine first: until a bare `run` passes on unchanged code, its FAIL says little. Then rent six machines for the first MACHINES run and go on to 25. The stubbed types wait for repair R6. Nothing else in this document needs a decision.


## 1. What the simulator is

One command creates a new test chain of N validators. It sends every transaction type that the selected template can send. It measures the chain, stops it and writes one result file.

A second command compares result files number by number. A template fixes N and the loads so the same run can be repeated on a later commit.

```text
scripts/performance-simulation run --build
scripts/performance-simulation compare runs/<new run> runs/<earlier run> --old-repeat runs/<second earlier run>
```

The two modes use the same steps. They differ only in how commands reach validators.

| Mode | Operation | Current status |
| --- | --- | --- |
| LOCAL | Runs N validator processes on the machine that runs the command. | Run end to end on one machine, but not reliable as a gate there (see the status above). A bare `run` uses `local-6`, which took 17 to 18 minutes on the busy 32-CPU machine of Section 11. |
| MACHINES | Runs N validators on N inventory machines over SSH, one validator per machine. | Written and unit-tested, never run. This is the mode intended to produce the numbers requested by Network Benchmark v1. |


### 1.1 Limits

- **LOCAL is not the 25-machine baseline.** All validators share one machine's CPUs and disk. They communicate over loopback. There is no network delay or per-machine CPU limit. LOCAL results may be compared only with LOCAL results from the same template on the same machine. Every LOCAL result says this in its first line. `--label` may add text but cannot replace it. Every LOCAL result carries `"counted": false`.

- **A result is named after a commit only when both binaries are proven to be that commit's build.** The node reports the revision from which it was built. The SDK signs asset and offer transactions but reports no revision. `--build` writes a record beside both binaries. The record contains the checkout commit, whether the checkout was clean and each file's SHA-256. A run refuses binaries if the record does not name them, if they came from a dirty or different checkout, or if no record exists because they were built by hand. `--allow-mismatch` permits the run, but `compare` refuses its result.

- **MACHINES mode has never been run.** It wraps the same commands used by LOCAL mode in `ssh`. Unit tests cover the wrapping, copying, preflight and inventory rules with a recording runner. No machine was rented or contacted. The first real run is a rehearsal by definition. Its first line says REHEARSAL.

- **Three of eight transaction-type rows are measured.** Normal payment, order-book swap and NAVCoin reserve proof have senders. Fast payment, governance, Solana bridge and private payment cannot reach a chain whose validators run the block loop, as described in Network Benchmark v1 Section 4.2. The Solana bridge has separate in and out rows. Results therefore contain eight rows: three measured and five stubbed. Every result, summary, comparison and run log ends with a line such as: "3 of 8 transaction types measured (5 stubbed: …; nav_reserve_submit without proof check)".

- **The NAVCoin proof is measured without its proof check.** The sender uses the `ledger-transparent` profile allowed by Network Benchmark v1 Section 4.4. Its result status is `measured_without_proof_check`, never `measured`.

- **Senders connect directly to validator RPCs.** The simulator does not start a wallet proxy. The wallet proxy's part of the time to confirm is not measured.

- **Two validator settings differ from live operation.**
  - Each validator signs inside its process instead of using a separate signer service.
  - The chain's one key file, written by `init-consensus-v2`, contains every validator's key and is copied to every validator.
  
  Each validator still signs with its own key, algorithm and key size. The missing signer-service round trip makes a vote cost slightly less than on a live validator. This version does not measure that difference, open item O3. The shared key file is acceptable only because the chain is discarded. Every result lists both differences under `settings_changed_from_defaults`.


## 2. What is measured

| Asked for | Measure | How the simulator reads it | Result field, per step |
| --- | --- | --- | --- |
| Time for one payment | M1 under L0 | One sender. Each transaction is sent after the previous transaction is answered. Time runs from the first try to the answer that says the transaction is in a final block. | `time_to_confirm_s` |
| Time with many users at once | M1 under L1 | 20 concurrent closed-loop senders. | `time_to_confirm_s` |
| Finality | M2 | From the first try to the `block` event written by the proposer's loop for the block containing the transaction. | `time_until_final_s` |
| Block time | M3 | The gap between consecutive blocks under load, and the proposer's `round_ms` with its phases. | `blocks.gap_s`, `blocks.make_block_s`, `blocks.phase_median_ms` |
| Block size | M4 | The stored block record read over RPC and counted as `scripts/block-byte-account` counts it, including the votes retained by all three vote sets. | `blocks.one_transaction_fewest_votes_record_bytes`, `blocks.record_bytes` |
| Memory per validator | M10 | For each service, the larger of the kernel high-water mark of the main process and the largest sampled resident memory of the service with its children. The two services are added. | `validators[].memory_peak_kb`, `memory_per_validator_mb` |
| Transactions per second | M8 | Confirmed transactions divided by step duration. | `throughput_tps` |
| Whether per-block time holds over a long run | W6 | The long-run step and the rule in Section 8.2. | `long_run` |

The simulator also records:

- Unconfirmed transactions by kind and code, M9.
- CPU seconds per block.
- Threads per service.
- Data-folder growth per block.
- Failed proposals.
- View changes.


### 2.1 Transaction outcomes and time to confirm

Every sent transaction ends as one of four states.

| State | Meaning |
| --- | --- |
| `confirmed` | The transaction is in a final block and succeeded. |
| `refused` | The transaction is in a final block and the receipt says no. |
| `abandoned` | No final answer arrived before the template deadline. The deadline is 180 s in `local-6`. The record keeps the last refusal. |
| `not_sent` | The client could not sign the transaction. |

`time_to_confirm_s` includes all four states. An unconfirmed transaction enters at the time the sender gave up. That is a lower bound on the user's wait. A step in which most transactions fail therefore cannot report a misleadingly fine median.

`time_to_confirm_confirmed_only_s` contains the same statistics for confirmed transactions only.


### 2.2 Percentiles

A 95th percentile is omitted when there are fewer than 40 values. A 99th percentile is omitted when there are fewer than 200 values. The field is empty and `too_few_for` names the missing percentile. A summary prints "too few".

The rule avoids treating the largest of ten values as a stable 95th percentile. Even 400 values can move on a busy machine. In Section 11, the 95th percentile for time to confirm under twenty senders is 6.541 s in run 2 and 5.764 s in run 4 on one binary.

Percentiles use the nearest-rank method fixed by Network Benchmark v1.


### 2.3 Block size

Block size depends on the votes retained by the block's three vote sets. At six validators, the 50 one-transaction blocks in the one-sender transfer step of Section 11's run 4 range from 165,734 to 195,895 bytes.

A result groups one-transaction blocks by vote tuple in `blocks.one_transaction_record_bytes_by_votes`. The tuple `5/5/5` means five certificate votes, five prepare votes and five precommit votes.

A summary shows the size for blocks with the fewest votes: quorum in every set. The median over all blocks is reported but never decides a comparison.

`compare` judges size only at a vote tuple present in every run. It does not compare each run's independently smallest block.


### 2.4 Workload completeness

Every claimed send must have a record.

| Step target | Completion rule |
| --- | --- |
| Transaction count | Exactly that count was sent, and every send has a record. |
| Block count | The chain reached the requested height. |
| Time limit only | The time limit ended the step. |

A sender failure cannot shorten a step silently. Its claim gets a record, other senders stop and the error becomes the run's error.

C5 fails an incomplete step. `compare` fails when a new run did not send the workload sent by its references.

Each step stores its workload in `steps[].workload`. A block-target step also records the requested and observed heights in `steps[].block_target`.


### 2.5 Resource windows

Samplers start after the first blocks and stop before the last blocks are read. CPU seconds per block and data-folder growth per block use the blocks between each validator's own first and last sample.

The window is recorded in:

- `validators[].cpu_window`
- `validators[].data_dir_kb.window`

Memory is reported in two ways:

| Field | Meaning |
| --- | --- |
| `memory_peak_kb.both` | Adds each service's peak, even if the peaks occurred at different times. |
| `memory_peak_kb.both_at_one_sample` | The largest sampled sum of both services at one time. |


### 2.6 Throughput and capacity

Version 1 uses closed-loop loads. Each sender waits for its previous transaction before sending the next. `throughput_tps` therefore reflects sender count divided by time to confirm. It is not capacity.

Under one sender, block gaps follow the sender's pace. Under many senders, a stall is seen once per sender, so percentiles understate it.

Capacity requires the open-loop load L3. L3 is not measured, open item O5. Every summary states this above its table.


### 2.7 Client time

Time to confirm includes the sender's quote request and signature. The signature is made by starting a binary.

| Field | Meaning |
| --- | --- |
| `client_before_submit_s` | Client time before the first submission. |
| `answer_return_s` | Time from the proposer's final-block event until the answer reaches the client. |

Client durations use the client's monotonic clock.

"Final" means that the block has its precommit certificate, as defined by Network Benchmark v1.


### 2.8 Not measured

Version 1 does not measure:

- Bytes sent, M5.
- Vote spread, M7.
- Recovery, M11.
- The wallet proxy's part of M1.
- Loads L2 to L5.
- Worst cases W1 to W5 and W7.
- Capacity.
- Fast-payment state in the long run.

Every result lists these under `not_measured` with a reason. Missing numbers are null, never 0.


## 3. Where this extends or narrows Network Benchmark v1

| Topic | Network Benchmark v1 | This simulator |
| --- | --- | --- |
| The command | `scripts/network-benchmark run --profile … --hosts … --size 25 --commit …` in Section 9.2, marked "does not exist yet". | `scripts/performance-simulation run`. It accepts `--profile`, `--hosts`, `--size` and `--commit` as aliases for `--template`, `--inventory`, `--validators` and the commit check. `summary` and `compare` exist as written there. `stop` and `plan` are added. |
| Where it runs | Rented machines only. | Adds LOCAL mode. |
| Sizes | 25, plus 6, 12, 16 and 35 for a curve. | Templates for 25, 20 and 30. `--validators N` runs any template at any size, so 6, 12, 16 and 35 need no separate template. |
| The record | `manifest.json`, `tx.jsonl`, `validators/`, `blocks/`, `summary.md`. | The same folder plus `result.json`, which a KPI view can read without parsing the folder. |
| M1 | Confirmed transactions only. | Every sent transaction, using give-up time for unconfirmed transactions. The confirmed-only figure is also recorded. |
| M2 | Ends at the proposer's `block` event. | Uses the same event. It occurs after block application and mempool pruning, so it is later than the precommit certificate by about the apply time. |
| M3 | From proposal to finished certificates. | Uses `round_ms`, which also includes outbox resume before proposal and local apply after certificates. Phases are separate in `blocks.phase_median_ms`. |
| Percentiles | Median, 95th and 99th for every step. | No 95th below 40 values and no 99th below 200. |
| Memory | Peak per service in M10. | The same true peak, plus one figure per validator. |
| CPU | Control-group counters every 0.5 s. | `/proc` counters for each service's main process at the sample interval, 5 s on machines. |
| Long run W6 | L1 for 60 minutes, with slopes for M3, apply time and data-folder growth. | The same in machine templates. LOCAL templates end after a block count. Section 8.2 adds a verdict rule. |
| Loads | L0 to L5. | L0, L1 and the long run. |
| Worst cases | W1 to W7. | W6 only. |
| Types | T1 to T7. | T1, T3 as an order-book offer under decision D6, and T5 on `ledger-transparent`. T2, T4, T6 and T7 are stubs. |
| Client path | Wallet proxy, then one RPC. | Direct RPC. Sender `i` uses validator `i mod N`. |
| Signer and store | Separate signer per validator and staged defaults. | Key file in the validator process and transactional store from block 2. |
| The manifest | Round-trip matrix and clock offsets at start and end. | Client-measured clock offsets at start and end under Section 6.2. No round-trip matrix, open item O12. |

A Network Benchmark v1 name keeps that document's meaning unless this table says otherwise.


## 4. Templates

Templates are JSON files in `benchmarks/performance-simulator/templates/`. A template fixes:

- Validator count.
- Intended mode.
- Node settings.
- Ordered steps.
- Maximum unconfirmed share per step.
- Long-run rule.

The result records the template's SHA-256. `compare` refuses results made from different templates.

| Template | Validators | Meant for | Steps |
| --- | ---: | --- | --- |
| `default-25` | 25 | MACHINES | Transfer L0 with 1 sender and 50 transfers. Transfer L1 with 20 senders until 1,000 transfers or 600 s. Swap L0 and L1 with the same counts. NAV proof L0 with 10. Long run with 20 senders for 60 minutes. |
| `validators-20` | 20 | MACHINES | The steps of `default-25`. |
| `validators-30` | 30 | MACHINES | The steps of `default-25`. |
| `local-6` | 6 | LOCAL | Transfer L0 with 50. Transfer L1 with 20 senders and 400. Swap L0 with 30. Swap L1 with 10 senders and 200. NAV proof L0 with 10. Long run with 4 senders for 600 blocks. |
| `local-4-smoke` | 4 | LOCAL | A few transactions of each supported type. It checks the simulator. No number is read from it. It has no long-run check. |
| `local-4-json-control` | 4 | LOCAL | The positive control for C6 in Section 10. Validators stay on JSON files for 260 blocks. The run is expected to fail C6. |

A bare `run` uses `local-6` in LOCAL mode and `default-25` in MACHINES mode. A template is refused in the wrong mode unless `--force-template` is given. This prevents a bare `run`, or `--template default-25` on a developer machine, from starting 25 validators there for over 90 minutes.

L0 and L1 follow Network Benchmark v1 Section 6. They are closed loops with one account per sender.

`local-6` uses smaller workloads:

- Transfer L1 sends 400 instead of 1,000.
- Swap L1 sends 200 instead of 1,000.
- Swap L1 uses 10 senders instead of 20.
- The long run uses 4 senders for 600 blocks instead of 20 senders for 60 minutes.
- It uses six validators because the live chain has six.

Its L1 and long-run results are not Network Benchmark v1 L1 and W6 results.

The long-run step pays a new address on every transfer. The ledger grows by one account per transfer. It does not rebuild the live chain's fast-payment state, which is the measured cause of the live slowdown in #506. This is Network Benchmark v1 open item O4 and this document's open item O9.


## 5. Transaction types

| # | Type | State | Sender or reason |
| --- | --- | --- | --- |
| T1 | Normal payment | sent | Calls `transfer_fee_quote`, signs with `postfiat-node wallet-sign-transfer`, then calls `mempool_submit_signed_transfer_finality`. |
| T3 | Order-book swap | sent | One issuer creates two assets. A maker rests one large offer. Each measured transaction submits a taker's `offer_create` at the same price through `offer_fee_quote` and `mempool_submit_signed_offer_transaction_finality`. The run then checks that the resting offer was filled by exactly the confirmed amount. |
| T5 | NAVCoin reserve proof | sent, without the proof check | Creates one NAV asset per sender on `ledger-transparent`. Each transaction submits the next epoch through `asset_fee_quote` and `mempool_submit_signed_asset_transaction_finality`. The chain checks the reserve-account balance, not an SP1 proof. |
| T2 | Fast payment | stub | Requires an active fast-payment recovery committee. Only a governance batch can create one, and the block loop proposes transparent batches only. |
| T4 | Governance | stub | A governance batch has no RPC. It is carried by a hand-started certified round, which collides with the loop. |
| T6 | Solana bridge in and out | two stubs | In requires a real Solana-vault deposit and a GPU-made proof, 186 s each, against a governance-activated route. Out requires the route and a credited balance. |
| T7 | Private payment | stub | While the loop runs, RPC refuses `private_action_submit` and `shield_batch_finality`. |

Each stub is an entry in `python/postfiat_perfsim/senders.py`. It states the reason and the required repair. A template naming a stubbed type is refused before anything starts.

All four types require repair R6 of Network Benchmark v1. Fast payment, governance and private payment require no other chain-side change. Solana bridge credits also require a real deposit and GPU-made proof recorded before the run.

When a sender replaces a stub, later results change that row from `stubbed` to `measured`.

A sender retries:

- A chain refusal, such as a stale quote after a block landed, causes a new quote and signature.
- A client-connection failure resends the same signed bytes.
- Every retry stays inside M1 time to confirm.

After a refusal, the sender may sign a new transaction while the first remains pending. If both land, C2 fails. This has not happened in any run and is not exercised by a test, open item O10.

The swap sender uses a far `expiration_height`. An earlier signer refused a quote for an offer with `expiration_height` 0, because the quote answer leaves the field out; #523, merged to main on 5 December, changed the signer to sign such a quote when the request that was sent asks for it. The sender keeps the far height and gives the signer the `offer_fee_quote` request through `--quote-request`, which works with the signer from before #523 as well.


## 6. How a run works

1. **Identity.** The node binary creates a throwaway genesis and reports its revision. The value is an eight-character git HEAD. It cannot distinguish a modified checkout from a clean build of the same commit, and the SDK reports no revision. The `--build` record must therefore name both binaries, their SHA-256 values, the checkout commit and whether it was clean. The run records these in `build.binaries`. The run name is `<UTC time>-<mode>-<validators>-<binary revision>`. Without `--allow-mismatch`, the run refuses an unproven binary, a dirty checkout, another checkout or a mismatched revision. With `--allow-mismatch`, the first words are "THE BINARY IS NOT THE CHECKOUT'S BUILD", followed by the reasons. `compare` refuses that result. `--build` builds `postfiat-node` and `postfiat-rpc-sdk` in release mode with `--locked`.

2. **Folder, ports and state.** A run creates its own folder under `--out`. Two runs begun in the same second receive different names because the second takes the next second. A refused run also gets its own result folder. LOCAL reserves a port range below 32768 with a lock file held until the run ends. `run-state.json` is rewritten atomically at each state change. It records hosts, folders created by the run, services started and not stopped, and client forwards.

3. **Preflight in MACHINES mode.** Section 6.2 applies. A refused preflight changes nothing on any machine.

4. **Genesis.** `init-consensus-v2`, `snapshot-export` and `topology-consensus-v2` create a consensus-v2 chain with heartbeat blocks from block 1. The faucet key remains on the client.

5. **Deploy.** Each validator receives the snapshot, topology and key file. It checks the binary SHA-256 and imports the snapshot. MACHINES mode uses `scp` into a folder readable only by the login user. Size `n` uses the first `n` inventory hosts.

6. **Start.** Each validator runs `transport-validator-node` and `rpc-serve` on one data folder. Each service has its own session under `timeout`. The limit comes from the template and is 2 hours 35 minutes for `default-25`. In MACHINES mode, RPC binds to loopback and the client uses an SSH forward after it accepts a connection.

7. **Store.** Section 6.1 applies. Five blocks are made before measurement.

8. **Steps.** The sender prepares accounts, funding, trust lines, resting offers and NAV assets before each measured step. Set-up transactions are outside step measurements. The step's block range runs from its first confirmed transaction's block through its last confirmed transaction's block. `steps[].bound_by` is `height`. If no transaction names a block, the step uses event times and says `time`.

9. **End.** The run waits until every validator reports one height and state root. It stops samplers, reads every block over RPC and performs the cleanup in Section 6.3.


### 6.1 The store

A live validator uses the transactional redb store. A new chain begins on JSON files.

Before measured steps, a normal run:

1. Makes block 1 on JSON files.
2. Stops every service.
3. Runs `storage-rebuild-transactional` at the shared tip.
4. Restarts services.
5. Activates the store at block 2 with `--storage-activation-height 2`.
6. Fails unless every validator reports `transactional_active`.

A template may set `"storage": "json"` to skip this. The result records that setting.


### 6.2 What MACHINES mode checks before and around a run

**Pinned host keys**

- Every inventory host must have `host_key`.
- The run writes its own known-hosts file.
- It uses `StrictHostKeyChecking=yes`.
- `ssh`, `scp` and forwards use `-F /dev/null`.
- They use no system-wide known-hosts file and no connection created outside the run.
- The inventory may not set `StrictHostKeyChecking`, `UserKnownHostsFile`, `GlobalKnownHostsFile`, `KnownHostsCommand`, `HostKeyAlias`, `VerifyHostKeyDNS`, `ControlMaster`, `ControlPath` or `ControlPersist`.
- `p2p_address` must be a host name or IP address.

**Read-only preflight**

Before copying any file, every host must:

- Be reachable.
- Have a machine id not used by another host in the run.
- Match `machine_id_sha256` when the inventory provides it.
- Run no `postfiat-node` process.
- Have the required tools.
- Have enough free disk.
- Have free ports.
- Have no run folder yet.

A probe that cannot count processes, list ports through `ss` or `netstat`, or read free disk is refused. Free disk is checked on the nearest existing folder above the planned run folder.

Any failure ends preflight. Nothing is copied, fetched or removed.

**Reachability**

After start, every validator tests every other validator's p2p port. Each answer must name every other validator and the final check must include every pair. A missing answer or pair fails the run.

**Clocks**

At the start and end, the client asks each host for its time. The client records its own time before and after. Offset uncertainty is half the round trip.

Unless every host's offset plus uncertainty is within 50 ms at both readings:

- M2 is withheld.
- Answer-return time is withheld.
- The fields are empty and include the reason.

The readings also align validator events to the client clock. `clocks.error_ms_at_most` records the remaining maximum error. Over SSH from another continent the round trip alone can pass 50 ms, so on a wide test network M2 will be withheld until clocks are read another way (open item O8).

A time comparison is decided only when the error is small enough:

| Check | Required clock accuracy |
| --- | --- |
| C1 | Under one second against limits of 45 seconds. |
| C6 gap series | Under a tenth of the gap. |
| Data-folder growth by quarter | Under half a second. |

Otherwise the check is `undecidable` under Section 8.1.

**Same machines**

`compare` refuses MACHINES results unless they used the same machine ids in the same order.

None of this has met a real machine. Unit tests use a recording runner, the preflight script on this machine and an sshd of the test's own on a loopback port.


### 6.3 How every run ends

Normal completion, an error, Ctrl-C, SIGTERM and SIGHUP all use the same path.

1. Stop every service started by the run. Send TERM to its session, wait, send KILL, then verify that no session process remains. Match the pid, start time and session before signalling. Report a survivor, missing identity or timed-out command.

2. Fetch each validator's event log, samples and service logs only from folders created by the run. MACHINES mode then removes those folders. Report a folder that remains. Close the run's forwards and report a port that remains held.

3. Write the result. An interrupted result carries `"interrupted": "<signal>"`, `"pass": false`, recorded partial steps and an INTERRUPTED summary. A second signal does not stop cleanup.

4. Record cleanup failures under `clean_up`. Fail C10. Print the `stop` command.

5. Delete chain keys and wallet seeds. Delete validator data folders after a passing LOCAL run. Keep them after a failed run. `--keep-data` keeps everything.

SIGKILL and client power loss cannot use that path. For those cases:

```text
scripts/performance-simulation stop <run folder>
```

`stop` reads `run-state.json`, matches pid, start time and session, and removes only folders marked as created by the run. Services also end at their `timeout` limit. `stop` refuses a state file that names no service it may signal.


## 7. The result file

Each run writes `runs/<run id>/result.json` with schema `postfiat-performance-simulator-result-v1`. Nothing is typed by hand.

| Field | Contents |
| --- | --- |
| `label`, `types_headline`, `mode`, `counted`, `rehearsal`, `rehearsal_reason` | Run kind, flags and the number of measured transaction-type rows. |
| `error`, `interrupted`, `signals_received`, `clean_up` | How the run ended and what could not be stopped or removed. |
| `outcome`, `undecidable`, `pass` | Gate values. `outcome` is `PASS`, `FAIL`, `NOT DECIDED` or `INTERRUPTED`. `pass` covers the run's own checks. |
| `comparison` | Verdict, exit code, compared run ids, regressions, undecided values and all rows when `--against` was used. |
| `build` | Binary paths, SHA-256 values, self-reports, proof status, `build_record`, checkout commit, checkout cleanliness, `identity_ok`, `identity_problems` and `mismatch_allowed`. |
| `template` | Name, SHA-256 and full template. |
| `chain` | Chain id, genesis hash, validator count, tolerated faults, store, service timeout, protocol version, `signature_scheme`, `signature_algorithms`, `vote_format` and `benchmark_edition`. Unknown formats use null. |
| `settings_changed_from_defaults` | Changed settings with value, default and reason. |
| `client` | CPU model, CPU count, memory, machine-id hash and start/end load averages. |
| `clocks` | Offsets, uncertainty, client reading times, `error_ms_at_most` and `m2_withheld`. |
| `transaction_types` | Eight rows with `measured`, `measured_without_proof_check`, `not_in_template` or `stubbed`. |
| `steps[]` | Transaction outcomes, limits, refusals, workload, `bound_by`, `block_target`, timing distributions, `throughput_tps`, blocks, phase times, sizes, failed proposals and view changes. |
| `validators[]` | Memory, sampled peaks, threads, files, CPU, data growth, sample windows, service-down samples and machine facts. |
| `memory_per_validator_mb` | Summary of validator memory peaks. |
| `long_run` | Section 8.2 series, tests, failed proposals, data growth, scope note and verdict. Missing apply time is null, never 0. |
| `chain_end` | Final heights, state-root agreement, blocks, failed proposals and view changes. |
| `checks[]`, `budgets_proposed[]`, `pass` | Section 8 results. |
| `not_measured[]` | Section 2 omissions and reasons. |

The run folder also contains:

- `manifest.json`
- `tx.jsonl`
- `validators/<name>/`
- `blocks/`
- `run-state.json`
- `summary.md`

`tx.jsonl` has one record per transaction. It includes type, sender, first try, refusals and codes, submission, confirmation or give-up, and block height.

`summary.md` is generated only from `result.json`.

A KPI view reads finality from `steps[].time_until_final_s`, degradation over many blocks from `long_run.series` and performance from the rest. It must use:

1. `outcome`, not only `pass`.
2. `transaction_types[].status` and `types_headline`.
3. `steps[].workload.complete`.
4. Null as missing, withheld or unreported, never 0.

Fields may be added within this schema version. They are not renamed or removed.


## 8. Pass and fail

A run passes only when:

- It was not interrupted.
- It ended without an error.
- Every applicable check passed.
- No check was undecidable.

`run` exits 0 on PASS, 1 on FAIL, 3 on NOT DECIDED and 130 after an interrupt.

Checks are computed from raw records. Stored completion or pass flags are not trusted.


### 8.1 Correctness

C1 to C4 come from Network Benchmark v1 Section 8.1.

| Check | Rule |
| --- | --- |
| C1 | During a load step, each of three waits must be shorter than the relevant view timeouts plus one 15 s round timeout: consecutive-block gaps, step start to first block, and last block to step end. View 0 is 30 s and later view timeouts double. A step with no submission expects no block. |
| C2 | Every confirmed transaction has an id, is counted once and appears in exactly the reported block. Each sender's chain sequence advances by exactly that sender's confirmed transactions. Every sender sequence must be readable. |
| C3 | Every validator reports the same final height and the same state root, and every one of them reports a root. |
| C4 | No service is stopped at the end. The block loop does not start more often than the run started it. No sample finds a service down. |
| C5 | Every step completes its requested workload and confirms at least one transaction. |
| C7 | The swap's resting offer is filled by exactly the confirmed amount. |
| C8 | Refused, abandoned and unsent transactions stay within `max_unconfirmed_pct`: none under one sender and 1 % under many. |
| C9 | Event logs and samples are present, non-empty and cover the run. Every loop log has its start event. Every chain block has an event. Samples span all steps without a hole. End state and every block are read. |
| C10 | Cleanup succeeded. This check is present only when something could not be stopped, fetched or removed. |

A cross-machine time check becomes `undecidable` when clocks are not accurate enough under Section 6.2. Undecidable is neither pass nor fail. The run outcome is `NOT DECIDED`, and `run` exits 3.


### 8.2 The long run

C6 tests whether the chain slows during the long-run step.

It tests three per-block series:

| Series | Meaning |
| --- | --- |
| Time to make a block | The proposer's `round_ms`. |
| Time to apply a block | The apply part of the round. |
| Gap between blocks | Includes time lost to failed rounds. |

Each series receives two tests.

| Test | Rule |
| --- | --- |
| Step | The last-quarter median is more than 20 % above the first-quarter median. |
| Trend | Split the series into at most 60 runs of blocks. Take each run's median. Mann-Kendall must find a rising trend with p below 0.01, and the Theil-Sen slope over 1,000 blocks must exceed 20 % of the first-quarter median. |

A steady 19 % rise over 600 blocks passes the step test but fails the trend test at about 32 % per 1,000 blocks.

C6 is `rises` if:

- Any series rises under either test; or
- The second half has more than two additional failed proposals compared with the first half.

C6 is `too_few_blocks` below 200 blocks.

C6 is `undecidable` when no measured series rises but the gap cannot be judged because clock error exceeds a tenth of the gap. Make-block and apply times remain judgeable because each is read on one machine.

Only `holds` passes.

Data-folder growth per block is reported for the first and last quarter. It does not decide C6.

The limits are template values and proposals under open item O2.

On a busy shared machine, C6 is not stable enough to make a bare `run` a reliable gate. Section 11 shows five runs of one unchanged binary. Two held and three rose. The rises were in apply time. Their cause is not established. A `rises` result must be repeated before it is believed.

A `holds` result covers only the state built by the run. The live chain slowdown came from a fast-payment table that grew to 88 % of the ledger in #506. This simulator sends no fast payment. Every result repeats this limit in `long_run.scope_note` and in C6 detail (open item O9).


### 8.3 Budgets and comparison

Budgets do not gate.

| Budget | Proposal |
| --- | --- |
| B1 | Transfer confirmation within 6 s at the 95th percentile. |
| B2 | Block creation within 1.5 s at the 95th percentile. |
| B3 | One-transfer block below 250 KB. |
| B4 | Validator traffic below 350 GB per month. |

They wait for the owner and are set at 16 validators on separate machines. Results store them under `budgets_proposed` with `"gating": false`. B1 from a template without L1 says "NOT under L1".


#### Comparison verdicts

| Verdict | Exit code | Meaning |
| --- | ---: | --- |
| PASS | 0 | Every required number was judged and none regressed. |
| FAIL | 1 | At least one number regressed, disappeared or used a different workload. |
| NOT DECIDED | 3 | No regression was found, but at least one number lacked enough evidence. |
| NOT COMPARABLE | 4 | The runs cannot be compared under the compatibility rules. |

Every new and old repeat must be a separate run. A new run that fails its own checks fails the comparison.


#### Decision rules

The times and rates compared are the medians and 95th percentiles of the time to confirm, the time until final, the time to make a block and the gap between blocks, and the transactions per second.

| Kind of number | When it decides | Limit | Why this limit |
| --- | --- | --- | --- |
| Size: a one-transaction block at a vote tuple that every run has | Always. With no tuple common to every run the step is not judged: the blocks are not the same block. | 1 % | A count of bytes. At one vote tuple it repeats to the byte between runs of one binary (Section 11). |
| Memory per validator, median | Always. | 5 % | Between the two passing runs of one binary in Section 11 it moved by 1.01 %. |
| Transactions sent, in a step with a fixed count | Always. | The same count in every run. | Otherwise the runs measured different work, and no time of that step means the same thing in both. |
| Failed proposals, view changes and transactions not confirmed | Always. | From none to some. | A passing run in Sections 10 and 11 had none. |
| A time or a rate, with enough evidence | At least two separate earlier runs, at least 40 observations behind the number in every run, and earlier runs that differ so little that the limit comes to 50 % or less. | Four times the spread of the earlier runs, and at least 10 %. | The spread is measured on the machine and at the time of the comparison, so it is that machine's and nobody else's. Section 11 gives it for its runs. |
| The same, with ten or more observations but not enough evidence | Only a gross change: more than twice as slow as the slowest earlier run, with no observation of the new run as fast as that run's median. A rate only when it is under half the fastest earlier rate. | 100 % | Measured against the slowest earlier run, so that earlier runs far apart cannot make a regression of unchanged code (Section 10.9). |
| The same, under ten observations in any run | Never. | | The median of so few values is one or two observations (Section 10.9). |
| A step that has no one-transaction block in one of the runs | Never. | | Under many senders such a block comes by chance (Section 11). |

- **Not enough evidence is neither a pass nor a failure.** When a time is not judged, the comparison is NOT DECIDED, the exit code is 3, and the report lists which numbers and why (`not_enough_evidence`). This is not a pass.
- **The spread is the earlier runs' own, read over all their numbers.** The new run cannot widen the limit it is judged by. Nor can two earlier runs that land close together on one number by chance narrow it: a number's spread between the earlier runs is its range divided by the mean range of that many runs of one code (two runs range over 1.13 times it), and it is never taken as less than the median over all their numbers of 40 or more observations.
- **Why 40 observations, and 50 %.** The median of few values moves far between two runs of one code (Section 10.9). Forty is the count from which a 95th percentile is given (Section 2). Above a limit of 50 % a comparison could not see a change smaller than that limit, and a limit that hides what it names to detect is no evidence of anything.
- **Separate, complete references.** Every repeat must be a separate run: one file given twice is one measurement, and the comparison is NOT COMPARABLE. A number that one earlier run has and another lacks is not judged. An earlier run that lacks a step makes the comparison NOT COMPARABLE.
- **A missing number fails.** A number, or a whole step, that the earlier runs have and the new run lacks is `missing` and fails. Three things are not missing: a percentile that neither side has, because the step is too short for it; a number the new run withheld for a stated reason, which is `not decided`; and a step without a one-transaction block in one of the runs. A step with no block at all in the new run is missing.
- **Same binary.** When both sides ran the same binaries, the comparison says so in its head: every difference is then spread, not the effect of a change. The head also names the signature algorithm each side's chain used, read from its blocks.

#### When runs cannot be compared

A comparison is NOT COMPARABLE (exit code 4) when:

- The runs differ in mode, template or validator count.
- LOCAL runs come from different machines, or MACHINES runs did not use the same machines in the same order.
- Repeats were not made with one pair of binaries.
- An earlier run failed or was interrupted, or lacks a step.
- One file is supplied twice.
- A run's binaries are not proven to be its checkout's build.

#### Reading a result back

A result file that disagrees with itself is refused, with exit code 2: counts that do not add up, a step that passed without completing its workload, or a `pass` flag that contradicts the checks.

#### Recording the comparison

`run --against OLD --against OLD2` makes the comparison at the end of a passing run and exits with its code. The comparison goes into four files of the run folder, so that whatever reads the result cannot miss it:

- `result.json`: the verdict, the exit code and the ids of the earlier runs, under `comparison`. `outcome` takes the comparison's verdict.
- `comparison.json`: the comparison in full.
- `summary.md` and `manifest.json`: the verdict and the headline.

The earlier runs are read and checked before anything starts, so a reference that cannot be used stops the run at once.


### 8.4 What counts

No run counts yet. LOCAL never counts.

A MACHINES run can count only after:

- R1, transport fix #492.
- R2, read summary #491.
- R3, wallet proxy queue #505.
- R4, RPC submit limits.
- R5, this command.
- Owner acceptance of this simulator as R5.

Until then, results carry `"rehearsal": true` with the reason.

On `main`, a chain of 16 or more validators on separate machines stops within minutes. R1, #492, repairs this. `default-25` in MACHINES mode is expected to fail C1 on `main` until R1 is merged.


## 9. The commands

```text
scripts/performance-simulation run [--template NAME] [--mode local|machines] [--validators N]
                                   [--inventory FILE] [--build | --bin PATH] [--out DIR]
                                   [--against RESULT]... [--label TEXT] [--commit HASH]
                                   [--allow-mismatch] [--force-template] [--keep-data] [--keep-remote]
scripts/performance-simulation summary RUN
scripts/performance-simulation compare NEW OLD [--old-repeat RUN]... [--new-repeat RUN]... [--json]
scripts/performance-simulation stop RUN_FOLDER [--remove-remote]
scripts/performance-simulation templates
scripts/performance-simulation plan --inventory FILE [--template NAME] [--validators N]
```

`RUN`, `NEW` and `OLD` may be a run folder or `result.json`.

Aliases from Network Benchmark v1 Section 9.2 are supported:

| Alias | Meaning |
| --- | --- |
| `--profile` | `--template` |
| `--hosts` | `--inventory` |
| `--size` | `--validators` |

`--commit` refuses to run unless the checkout is at that commit.

| Command result | Exit code |
| --- | ---: |
| `run` PASS | 0 |
| `run` FAIL | 1 |
| `run` NOT DECIDED | 3 |
| Interrupted `run` | 130 |
| `compare` PASS | 0 |
| `compare` FAIL | 1 |
| `compare` NOT DECIDED | 3 |
| `compare` NOT COMPARABLE | 4 |
| Invalid or inconsistent result file | 2 |

With `--against`, a passing run exits with the comparison code. Earlier runs are checked before the workload starts.

`plan` prints every command MACHINES mode would send, in order, without contacting a host. It includes preflight, folder creation, copies, binary checks, import, host facts, service start and identity, polls, forwards, reachability, store rebuild, clock probes, sampling, liveness checks, stopping, fetching and folder removal.

The inventory is JSON with an ordered `hosts` list. Each host has name, address, `host_key`, provider, place and CPU class. `benchmarks/performance-simulator/inventory.example.json` uses documentation addresses and placeholder keys.

The login key comes from the operator's agent or a key-file path. The simulator does not read, write or log hosting credentials.

The implementation is in `python/postfiat_perfsim/`. It uses the standard library, the repository's `python/postfiat_rpc` client and repository binaries for signing.


## 10. How it was checked


### 10.1 Unit tests

`python/tests/test_performance_simulator.py` contains 139 tests. The repository's Python test job runs them.

Of the 137 test functions, 58 are new for the second review and 27 have changed text; others changed through a shared fixture. Run against the code the review was made of, `77dd3a3fc`, 82 of the 139 cases fail and 57 pass. Of the 57 that pass, 51 are tests whose text and fixtures did not change, 5 are tests whose text moved only, and 1 is the wrong-host-key test against a real sshd, which the first version's client refuses as well when no other file holds the machine's key. On this branch all 139 pass.


### 10.2 The ten review findings and their tests

The second review (rv-521-2) made ten findings. Each is repaired; each has a test in `python/tests/test_performance_simulator.py`.

| # | Finding | What changed | Test |
| ---: | --- | --- | --- |
| 1 | Blocker. Clean-up could modify another run: a refused preflight still deleted the folder that caused the refusal, and two runs of one second shared an id | A run owns a folder only once it has made it, exclusively. A host's folder is created, not entered: one that is already there refuses the run and is never touched. Only the folders and services named in `run-state.json` are fetched, stopped or removed (Section 6) | `test_a_refused_preflight_changes_nothing_on_any_machine`, `test_two_runs_of_one_second_never_share_a_folder`, `test_a_run_fetches_and_removes_only_the_folders_it_made` |
| 2 | Blocker. A truncated workload could pass: a worker's exception never reached the run | Every send a step claims is a record, and a sender's error is the run's error. C5 needs the whole workload. A result file that disagrees with itself is refused when it is read (Sections 2.4 and 8.1) | `test_a_sender_that_breaks_off_cannot_shorten_the_workload_without_a_trace`, `test_c5_fails_when_the_records_of_a_step_go_missing_after_it_ran`, `test_an_inconsistent_result_file_is_refused_when_it_is_read_back` |
| 3 | High. The comparison gave false alarms and false confidence: a size was judged on blocks that had kept different votes, one file given twice counted as two references, the new run widened its own limit, and the comparison was only printed | Section 8.3 | `test_compare_sizes_at_one_vote_tuple_that_every_run_has`, `test_compare_refuses_one_result_given_twice_as_two_references`, `test_the_new_run_cannot_widen_the_limit_it_is_judged_by`, `test_run_against_writes_the_comparison_into_the_result_file` |
| 4 | High. Stop and recovery could not tell which processes they stopped: a bare pid could be reused, and removal ended in `true` | A service is known by its pid, its start time and its session. KILL and removal are followed by a check (Section 6.3) | `test_stop_never_signals_a_pid_that_now_belongs_to_another_process`, `test_stop_says_when_a_service_survives_and_removal_says_when_a_folder_stays` |
| 5 | High before MACHINES. The preflight and the host pins did not enforce what they promise: an unread probe passed, and the clients still consulted system-wide trusted hosts | Section 6.2 | `test_preflight_refuses_a_host_whose_probes_did_not_all_answer`, `test_a_wrong_pin_is_refused_by_the_real_ssh_scp_and_forward`, `test_reachability_does_not_pass_a_host_that_did_not_answer` |
| 6 | High for the KPI. Missing observations looked healthy: all block events gone passed, and a short sender hid behind a long one | Section 8.1 | `test_c9_fails_when_the_block_events_are_gone_but_the_logs_are_not_empty`, `test_c2_fails_when_one_sender_is_a_transaction_short_however_the_sum_turns_out`, `test_c3_does_not_call_one_state_of_equal_heights_with_no_state_root` |
| 7 | High for build-to-build attribution. Only the node's revision was checked, the SDK's hash was recorded without proof, and the signature scheme was a literal | Sections 1.1 and 7 | `test_the_sdk_must_be_proven_by_a_build_record`, `test_binaries_built_from_a_modified_checkout_are_refused_after_the_checkout_is_restored`, `test_the_signature_scheme_is_read_from_the_votes_and_not_assumed` |
| 8 | Medium. Clocks still affected checks after M2 was withheld | Sections 6.2 and 8.1 | `test_a_validator_whose_clock_runs_ahead_is_corrected_and_the_checks_pass`, `test_checks_that_rest_on_two_machines_clocks_are_undecidable_when_they_moved` |
| 9 | Medium. Resource rates used different windows, and the sum of two peaks looked like one peak | Section 2.5 | `test_cpu_and_data_rates_are_divided_by_the_blocks_of_their_own_window`, `test_memory_peak_uses_the_high_water_mark_of_both_services` |
| 10 | Lower. The operator plan omitted commands and changed their order | Section 9 | `test_the_plan_is_what_a_run_sends_in_the_order_it_sends_it`, `test_the_plan_lists_every_command_in_the_order_a_run_sends_them` |

Three more faults were found by the real runs of this round and are repaired:

- A step with a block target never stopped at it (Section 10.6).
- Two false alarms of the comparison on unchanged code, on the samples of Section 11 (Section 10.9).
- The offer signer needed its request once #523 was merged (Section 10.8).


### 10.3 Check computation

`metrics.evaluate` receives raw transaction records, loop events, blocks, samples and final state. It returns every number and check used by a run.

Tests begin with a small passing record set. Each test changes one record and expects exactly one check to fail. Covered mutations include:

- A transaction at a different height, C2.
- A sample showing RPC down, C4.
- 19 of 20 transfers abandoned, C8.
- Time to confirm of 180 s rather than 1 s for those abandoned transfers.
- A missing event log, C9.
- Apply time tripling while the full round barely moves, C6.
- A widening block gap, C6.
- A steady 19 % rise over 600 blocks, C6.
- Every clause of Section 8.1.


### 10.4 Cleanup and kill tests

A real `Run.execute` starts detached processes under `timeout`. The node is replaced by `sleep`, and each process has a child.

Tests send SIGTERM, SIGINT and SIGHUP. After each signal:

- No process remains.
- Exit code is 130.
- The result records `interrupted`.
- Partial steps remain recorded.

A fourth test sends SIGKILL. Services remain until `stop` ends them from the run folder alone.

A runner that never answers simulates one dead machine. Other hosts are still stopped, killed, fetched and removed. The dead host appears under `hosts_not_cleaned`.

Other cleanup tests cover:

- Two runs begun in one second receiving separate folders.
- Refused preflight doing no copy, fetch or removal.
- A pre-existing remote folder receiving only the refused creation attempt.
- `stop` signalling only named services.
- `stop` removing only folders created by the run.
- Reused pids not being signalled.
- Services surviving KILL being reported.
- Folders that remain being reported.


### 10.5 Sampler tests

The sampler is tested with services started under `timeout`, as a real run starts them.

The earlier direct-process test did not expose that the sampler could read the wrapper. Real results then showed no CPU, three open files and a 1,792 KB memory high-water mark. The corrected test starts two services under `timeout` and fails the old sampler with `assert 0 > 0`.


### 10.6 Workload and record tests

Tests cover:

- A sender that raises after a successful send.
- One record for every claim.
- Fifteen of sixteen records removed.
- A fixed count not fully claimed.
- A block target ending for another reason.
- A time target ending for another reason.
- Empty block-event logs.
- Logs cut short.
- Samples starting late.
- Samples ending early.
- Sample holes.
- One sender short while another is ahead.
- A transaction counted twice.

A real run exposed a block-target polling defect. The stop condition read a reused name, every height poll failed silently, and the step reached its time limit with 216 transactions where 24 blocks were requested. `steps[].block_target` now records the requested and observed heights, and failed polls are counted.


### 10.7 MACHINES-mode tests

A test starts its own sshd on a loopback port and uses the simulator's real host objects.

With the correct pin:

- `ssh` works.
- `scp` works.
- A forward works.

With the wrong pin:

- Each is refused.
- Nothing runs.

`ssh -G` confirms that the run uses its own known-hosts file and no other source of trust.

A complete MACHINES run is also driven through a stand-in runner. The commands sent to one host, in order, must match `plan`.

Clock tests shift one validator's events and samples by ten seconds. Start and end readings correct them. If movement exceeds a tenth of the block gap, the C6 gap series is `undecidable` while make-block and apply remain judged. With a reading missing, C1 and C6 are `undecidable`, and the run is NOT DECIDED.

### 10.8 Identity and signer tests

Identity tests refuse:

- No build record.
- A record naming another file.
- A dirty checkout.
- An earlier commit.
- A checkout changed during the build.

`--build` writes the required record.

The offer sender writes the `offer_fee_quote` request and gives it to `wallet-sign-offer-transaction` through `--quote-request`. #523 made this required. The far `expiration_height` remains compatible with the earlier signer.


### 10.9 The comparison on real results

Three runs of `local-4-smoke` on one binary, one after another, made by the committed code from a clean checkout (`42e73bcf8`, the commit the samples of Section 11 were made with). All three passed their own checks. The third was compared at its end with the first two, through `run --against`.

| Result | Value |
| --- | --- |
| Verdict | NOT DECIDED |
| Exit code | 3 |
| Rows | 68 |
| Numbers judged | 43 |
| Regressions | None |
| Time and rate numbers not judged | 25 |
| Of these, on fewer than ten observations | 17 |
| Of these, on fewer than forty observations | 8 |
| Size at the vote tuple `3/3/3` | Same to the byte in all five steps |
| Memory per validator | Differs by 0.58 % |

The verdict and the ids of the two earlier runs are in the third run's `result.json`. The runs are of one binary, and their times show why they are not judged. The median time to confirm of the six-transaction swap step was 2.454 s, 1.358 s and 1.137 s: the first is 116 % above the third, on the same code, and in another three runs made the same morning from the same node source it moved by 149 %. The five-transaction transfer step's transactions per second were 0.951, 0.588 and 1.052. The machine's load average moved between 8.98 and 22.92.

Two copies of the third run were then compared with the first two:

| Copy | Result |
| --- | --- |
| Every measured time multiplied by 3 and every rate divided by 3 | FAIL, exit code 1. Eight numbers are a gross change, in the steps of 16 and 26 transactions: their medians of the time to confirm are 176 % and 185 % above the earlier runs' and their rates are under half the fastest earlier rate. |
| Fifteen of the sixteen records of the step of 16 transactions taken away, and the run added up again from what is left through the function a run uses | FAIL, exit code 1. The unmodified replay reproduces the run's steps exactly. Without the records the step's workload says 16 claimed and 1 recorded, C5 fails and the run does not pass. |
| The same loss as the review made it: the records gone and the counts edited by hand, the `pass` flag as it was | Refused when the file is read, exit code 2. |

The samples of Section 11 showed two false alarms of the first rule on unchanged code, and both are repaired:

- Run 2 against run 4 was FAIL because the transfer step of twenty senders has a one-transaction block in run 4 and none in run 2, and that was taken for a missing number. It is NOT DECIDED now.
- With twice the earlier runs' own spread, the median time to make a block of the one-sender transfer step is a regression in run 3: 10.7 % above runs 1 and 2, which agree within 3.2 %. Over all their numbers of 40 or more observations the spread of those two runs is 7.8 %, while seven of their 42 numbers lie within 3 % of each other. With four times the spread over all numbers (31 %) it is not a regression.

### 10.10 Killing real LOCAL runs

SIGTERM, SIGINT and SIGHUP were sent to real `local-4-smoke` runs from a clean checkout.

Before each signal there were 8 node services and 27 to 28 run processes. After each signal there were none. Exit code was 130. Each result was interrupted with two recorded steps, both binaries proven and no cleanup problem.

After SIGKILL, 28 processes remained under `timeout`. `stop` ended all of them.


### 10.11 Store and C6 positive control

A LOCAL trial with four validators on JSON files showed apply time rising from 57 ms at block 1 to about 190 ms at block 73. Four validators using the transactional store stayed between 14 and 31 ms from block 16 to block 151, sampled every fifteenth block.

The committed positive control is:

`benchmarks/performance-simulator/samples/2026-12-05-local-4-json-control-42e73bcf.expected-fail.result.json`

It uses `local-4-json-control`, four validators, JSON files and 260 requested blocks. The binaries and commit match the Section 11 runs. Machine load average was 7.33 to 11.01.

| Series | First quarter | Last quarter | Change | Trend per 1,000 blocks |
| --- | ---: | ---: | ---: | ---: |
| Time to make a block | 770 ms | 1,568 ms | 103.64 % | 496.56 % |
| Apply time | 238.164 ms | 598.163 ms | 151.16 % | — |
| Gap | 1,149 ms | 2,321 ms | 102 % | — |

The result covered 261 blocks. C6 reported `rises` for make-block, apply and gap under both tests. The run ended FAIL on C6 alone.

The largest quarter-to-quarter change in the transactional-store runs of Section 11 is 12.66 %, in a run that failed C6 on trend.


### 10.12 Other checks and limits

Also covered:

- Every NOT COMPARABLE case.
- Exit codes through the command.
- Comparison data written by `run --against`.
- Labels.
- Mode guard.
- Inventory rules.
- Preflight on this machine.
- Reachability answers.
- Port reservations across two processes.
- Full `plan` output.
- Service timeout.
- Sender outcomes.
- Signature algorithm and benchmark edition from block records.

A local merge of main and the branch, never pushed, ran `local-4-smoke` and passed. The branch SDK built before #523 also passed.

Not checked:

- MACHINES mode on any machine.
- Real-host preflight, clocks or forwards.
- Any `default-25` step at any size.
- A run at 20 or 30 validators.
- Real-chain C1, C7 or C8 failures.
- A different signature binary on a real chain.
- A measured-spread comparison on real `local-6` results.
- Whether the node treats resent signed bytes as the same transaction.
- Spread on an idle machine.

On real chains, C6 failed three runs used by Sections 10 and 11. The positive control also failed C6 as intended.


## 11. The runs: samples, not a baseline


### 11.1 Run set

Five `local-6` LOCAL runs were made one after another on 2026-12-05 UTC.

| Property | Value |
| --- | --- |
| Machine | AMD EPYC Processor |
| CPUs | 32 |
| Memory | 123 GB |
| Validators | Six processes |
| Signature | ML-DSA-65 |
| Vote format | `postfiat-consensus-vote-v2` |
| Store | Transactional from block 2 |
| Commit | `42e73bcf8` |
| Reported node revision | `42e73bcf` |
| Node SHA-256 | `f0103fbc5c382046…` |
| SDK SHA-256 | `088bc0398d9c0f57…` |

Both binaries were built by `run --build` from a clean checkout. Every result marks them as proven.

`42e73bcf8` is `main` at `bdf79d75d` plus the simulator files. Two simulator files changed before this section was added: `report.py` for comparisons and `txkit.py` for the offer signer's request. Neither changes the measurement path.

Committed results are in `benchmarks/performance-simulator/samples/`:

- `2026-12-05-local-6-42e73bcf.run-1.failed-c6.result.json`
- `2026-12-05-local-6-42e73bcf.run-2.result.json`
- `2026-12-05-local-6-42e73bcf.run-3.failed-c6.result.json`
- `2026-12-05-local-6-42e73bcf.run-4.result.json`
- `2026-12-05-local-6-42e73bcf.run-5.failed-c6.result.json`

Run 4 also has its summary.


### 11.2 Scope and machine load

These are format samples and a local reference for this machine. They are not benchmark results.

All validators shared one busy machine. They shared its CPU and disk, and no network separated them.

| Run | Start load average | End load average |
| ---: | ---: | ---: |
| 1 | 21.22 | 15.84 |
| 2 | 15.84 | 11.74 |
| 3 | 11.2 | 7.53 |
| 4 | 9.09 | 10.5 |
| 5 | 10.62 | 7.79 |

These runs say nothing about 25 validators on 25 machines. Network Benchmark v1 Section 2.1 remains the source for separate-machine numbers.


### 11.3 Outcomes

| Run | Outcome | Failed check |
| ---: | --- | --- |
| 1 | FAIL | C6 |
| 2 | PASS | — |
| 3 | FAIL | C6 |
| 4 | PASS | — |
| 5 | FAIL | C6 |

Run 4 took 17.0 minutes and made 871 blocks. It had 0 failed proposals and 0 view changes.

It measured 3 of 8 transaction types. The five stubbed rows were fast_payment, governance, solana_bridge_in, solana_bridge_out and private_payment. `nav_reserve_submit` ran without its proof check.


### 11.4 Run 4 steps

| Step of run 4 | Senders | Confirmed of sent | Not confirmed | Time to confirm, median / 95th / 99th | Time until final, median / 95th | Per second | Blocks | Time to make a block, median / 95th | One-transfer block at the fewest votes, bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| transfer-L0 (T1) | 1 | 50 of 50 | 0 | 1.24 / 1.7 / too few s | 1.045 / 1.312 s | 0.781 | 50 | 0.672 / 0.779 s | 165,761 |
| transfer-L1 (T1) | 20 | 400 of 400 | 0 | 2.829 / 5.764 / 8.216 s | 2.57 / 5.096 s | 5.989 | 47 | 1.01 / 1.332 s | 165,761 |
| swap-L0 (T3) | 1 | 30 of 30 | 0 | 1.246 / too few / too few s | 1.08 / too few s | 0.769 | 30 | 0.686 / too few s | 165,788 |
| swap-L1 (T3) | 10 | 200 of 200 | 0 | 2.658 / 5.147 / 6.311 s | 2.266 / 4.391 s | 3.237 | 49 | 0.928 / 1.248 s | 165,788 |
| nav-L0 (T5) | 1 | 10 of 10 | 0 | 1.157 / too few / too few s | 1.013 / too few s | 0.851 | 10 | 0.679 / too few s | 165,788 |
| long-run (T1) | 4 | 1,131 of 1,131 | 0 | 2.162 / 3.559 / 4.613 s | 1.871 / 2.623 s | 1.762 | 602 | 0.788 / 0.956 s | 165,788 |

"too few" means the step lacks enough observations under Section 2.

Every workload completed. The long run ended at its block target after 619 height polls. None failed.


### 11.5 Run 4 resources and transactions

| Item | Result |
| --- | --- |
| Memory per validator | Median 320.9 MB; largest 338.5 MB. |
| Validator service memory | 267.9 to 277.0 MB. |
| RPC service memory | 40.9 to 61.6 MB. |
| Both services at one sample | 302.9 to 316.0 MB. |
| Other run medians | 319.0, 317.7, 318.2 and 317.9 MB. |
| Validator CPU per block | 0.2605 to 0.2671 s. |
| CPU sample window | 864 blocks; the run made 871. |
| Data-folder growth | 724.13 to 727.94 KB per block. |
| Transactions sent | 1,821. |
| Transactions not confirmed | 0. |
| Transactions retried at least once | 215. |
| Refusals | 221 `rpc_transfer_fee_quote_failed` and 24 `rpc_error`. |
| One-sender transfer client time | 90 ms median before first submit. |
| Answer-return time | 158 ms median after the proposer logs finality. |

Network Benchmark v1 Section 10 records about five times the block record per block as a known fault.

The refusals match the known stale-fee-quote fault when the selected validator is one block behind.


### 11.6 Block size evidence

A one-transfer block at `5/5/5` is 165,761 bytes. A one-swap or one-NAV block at `5/5/5` is 165,788 bytes.

Network Benchmark v1 Section 2 reports 165,424 bytes for the same block on six separate machines on 2 December. The independent counts agree within 0.2 %.

In run 4, the 50 one-transaction transfer blocks range from 165,734 to 195,895 bytes.

| Vote tuple | Bytes | Blocks |
| --- | ---: | ---: |
| `5/5/5` | 165,761 | 39 |
| `5/5/6` | 177,364 | 7 |
| `6/6/5` | 184,292 | 3 |
| `6/6/6` | 195,895 | 1 |

The twenty-sender transfer step had a one-transaction block only in run 4.

For the ten-sender swap step:

| Run | One-transaction block |
| ---: | --- |
| 1 | 177,393 bytes, with one additional precommit vote |
| 2 | 165,788 bytes |

This is why `compare` uses only a vote tuple common to every run.


### 11.7 Observation counts

Run 4 timing counts are:

| Step | Transactions |
| --- | ---: |
| One-sender transfer | 50 |
| Twenty-sender transfer | 400 |
| One-sender swap | 30 |
| Ten-sender swap | 200 |
| NAV | 10 |
| Long run | 1,131 |

Block-gap counts are one fewer.

The NAV times are never judged. The three small steps can be judged only for a gross change. Small timing changes in `local-6` are judgeable only in steps with 200 or more transactions, subject to the reference requirements in Section 8.3.


### 11.8 Long-run results

Each run requested 600 blocks with 4 senders. Every transfer paid a new address.

| Run | Blocks | Make block: first / last quarter, step change, trend per 1,000 | Apply: first / last quarter, step change, trend per 1,000 | Gap: first / last quarter, step change, trend per 1,000 | Failed proposals: first / second half | Data growth: first / last quarter | Verdict |
| ---: | ---: | --- | --- | --- | --- | --- | --- |
| 1 | 602 | 795 / 827 ms, 4.03 %, 5.72 % | 68.075 / 76.695 ms, 12.66 %, 26.69 % | 1,067 / 1,098 ms, 2.91 %, 4.59 % | 0 / 0 | 717.54 / 714.97 KB | **rises** (apply, by the trend) |
| 2 | 603 | 772 / 787 ms, 1.94 %, -2.72 % | 70.941 / 69.374 ms, -2.21 %, 5.07 % | 1,017 / 1,045 ms, 2.75 %, -0.84 % | 0 / 0 | 709.59 / 710.88 KB | **holds** |
| 3 | 602 | 790 / 808 ms, 2.28 %, 6.96 % | 72.238 / 78.512 ms, 8.69 %, 21.81 % | 1,043 / 1,059 ms, 1.53 %, 3.33 % | 0 / 0 | 715.61 / 713.4 KB | **rises** (apply, by the trend) |
| 4 | 602 | 787 / 779 ms, -1.02 %, -1.2 % | 73.83 / 72.662 ms, -1.58 %, -3.75 % | 1,047 / 1,026 ms, -2.01 %, -5.79 % | 0 / 0 | 715.7 / 711.21 KB | **holds** |
| 5 | 601 | 815 / 823 ms, 0.98 %, 1.86 % | 73.445 / 79.096 ms, 7.69 %, 25.36 % | 1,072 / 1,073 ms, 0.09 %, 3.11 % | 0 / 0 | 715.47 / 713.72 KB | **rises** (apply, by the trend) |

The step test did not fire. The largest first-to-last-quarter change was 12.66 %, below 20 %. Make-block time and gap changed by no more than 4.03 %.

The apply-time trend test fired in runs 1, 3 and 5.

| Run | Trend per 1,000 blocks | p |
| ---: | ---: | ---: |
| 1 | 26.69 % | 0.0024 |
| 3 | 21.81 % | 0.0047 |
| 5 | 25.36 % | 0.0063 |

The thresholds were 20 % and 0.01.

Runs 2 and 4 were flat:

| Run | Trend per 1,000 blocks | p |
| ---: | ---: | ---: |
| 2 | 5.07 % | 0.30 |
| 4 | -3.75 % | 0.68 |

C6 therefore failed three of five runs of one unchanged binary on 5 December.

Between the first and the last quarter the apply time rose by 7.69 to 12.66 %, under the step limit of 20 %. The test that fired was the trend test, which puts that rise at 13 to 16 % over 600 blocks. Whether it is the chain's own doing or the machine's is not established.

Possible chain-side evidence is that every transfer creates one account. Machine-side evidence is inconclusive. Load fell from 11.2 to 7.53 during run 3 and from 10.62 to 7.79 during run 5 while apply time rose. This argues against load but does not rule it out.

The limits require testing on an idle machine under open item O2. Failed runs cannot serve as `compare` references.


### 11.9 Real comparisons

The committed comparison command is:

```text
scripts/performance-simulation compare benchmarks/performance-simulator/samples/2026-12-05-local-6-42e73bcf.run-4.result.json benchmarks/performance-simulator/samples/2026-12-05-local-6-42e73bcf.run-2.result.json
```

Both runs passed and used the same binaries.

| Result | Value |
| --- | --- |
| Verdict | **NOT DECIDED** |
| Exit code | 3 |
| Judged numbers | 19 |
| Regressions | 0 |
| Unjudged rows | 43 |
| Unjudged time and rate rows | 42 |
| Memory difference | 1.01 % |
| Size at `5/5/5` | Same to the byte |

The twenty-sender transfer size was not judged because run 4 had a one-transaction block and run 2 did not.

Time and rate differences ranged from 0.05 % to 43.6 %. The largest was `transfer-L0: time to confirm, p95 s`. Among medians, the largest was 8.67 % for `swap-L1: time to make a block, median s`.

The reverse comparison is also NOT DECIDED.

No real comparison of unmodified results has ended PASS or FAIL. All ended NOT DECIDED.

A comparison using two earlier `local-6` runs to exercise measured spread was not made. Three of the five runs failed C6, and failed runs cannot be references. Across numbers with 40 or more observations, two of these five runs are 2.6 % to 7.8 % apart.


## 12. Open items

- O1. Run MACHINES mode for the first time at 6 validators. This must test SSH timing, real-image preflight, clocks and a returning forward. It needs rented machines and the owner's word.
- O2. Confirm the proposed limits: C6 at 20 % by step, 20 % per 1,000 blocks by trend and p below 0.01; `compare` at 1 %, 5 %, four times earlier-run spread and at least 10 %, 40 observations, a maximum 50 % timing limit and twice as slow for a gross change. Current evidence comes from one busy machine. C6 failed three of five runs on 5 December, each on the apply time's trend. The limits need runs on an idle machine and on separate machines, and the owner's word on whether a rise of 8 to 13 % in the apply time between quarters is a fault.
- O3. Use a separate signer service per validator.
- O4. Implement the four stubbed types after Network Benchmark v1 R6, then add mixed load L5.
- O5. Add W1 to W5 and W7, L2 to L4, capacity through L3, bytes sent through M5 and the wallet proxy path.
- O6. Measure NAVCoin on `sp1-groth16` with proofs made before the run.
- O7. Choose storage for result files so a KPI view can read every run. Samples are in `benchmarks/performance-simulator/samples/`.
- O8. Improve machine-clock reading. SSH gives uncertainty of half the round trip, and M2 is withheld above 50 ms.
- O9. Build the fast-payment state that caused the live slowdown in #506 before the long-run check.
- O10. Test the case where a refused transaction and its replacement both land.
- O11. Reopen a dropped SSH forward instead of failing the run.
- O12. Add the round-trip matrix required by Network Benchmark v1 Section 9.1. CPU currently comes from `/proc`, not control groups.
- O13. Prune old run folders. A failed LOCAL run keeps 150 MB for the smoke template and several GB for `local-6`.
- O14. Check UDP use. Current port checks are TCP only. LOCAL machine identity uses machine id, which survives image restoration.
- O15. Improve evidence for short steps. Three `local-4-smoke` steps have fewer than ten observations. Its other two steps and `local-6` steps with 10 to 50 transactions have fewer than 40. A timing comparison then reports NOT DECIDED unless it finds a gross slowdown. Judging a smaller change needs hundreds of transactions, at least two passing earlier runs and earlier-run agreement within 12.5 %.
- O16. A block-target step polls one validator's height about once a second. If RPC does not answer, the step continues until its time limit and fails C5. `steps[].block_target` records failed polls.
- O17. `build.binaries` stores the absolute binary path from the machine that made the run.


## 13. How to check this document

- Run `scripts/performance-simulation templates` from a checkout. It lists six templates, both mode defaults and five stubs.
- Run `PYTHONPATH=python python3 -m pytest python/tests/test_performance_simulator.py`. It runs the Section 10 tests in about a minute on a quiet machine, including kill tests and the test-owned sshd. The wrong-host-key test is skipped when the user cannot start sshd.
- Read the committed Section 11 results with `scripts/performance-simulation summary <file>`.
- Repeat the committed comparison with the Section 11 `compare` command.
- The three smoke results from Section 10 are not committed. Their files and comparison output remain with the work record on the machine that made them.
- Run `scripts/performance-simulation run --build` to repeat the LOCAL run.
- The tool has run on one machine only: Linux 6.8, 32 CPUs and Python 3.12.
- The sampler requires Linux because it reads `/proc`.
