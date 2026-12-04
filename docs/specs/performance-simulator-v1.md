# Performance Simulator v1

**Status:** built, and run on one machine. The command of Section 9 exists in this repository and LOCAL mode has run end to end (Section 11). MACHINES mode is written and unit-tested and has never been run on machines. No number in this document is a benchmark result: every run it reports is a LOCAL run, labelled as such.
**Version scope:** `postfiatl1v2` `main` at `bdf79d75d`. Every cited file, constant and command is read at that commit, plus the files this change adds.
**Component:** networking, consensus and validator-service. The simulator measures them; it changes none of their code.
**Answers:** the owner's ask of 4 December 2026 for a standing tool, "performance simulation", with default templates such as 25 validators, that is run again whenever something changes (a new signature type, a new vote format) and whose results later feed a KPI view. It is repair R5 of [Network Benchmark v1](network-benchmark-v1.md) ("the benchmark command and its record in this repository") and the first part of R7 (the senders for the order-book swap and the NAV proof).
**Relation to Network Benchmark v1:** that document defines the benchmark: the measures M1 to M11, the transaction types T1 to T7, the loads L0 to L5, the worst cases W1 to W7 and the record of a run. This document defines the tool that runs it. Where the two differ, Section 3 says so line by line; everywhere else Network Benchmark v1 rules.

**Labels.** Network Benchmark v1 names things by a letter and a number, and this document uses the same names. M1 to M11 are measures (M1 is the time to confirm). T1 to T7 are transaction types. L0 to L5 are loads (L0 is one sender, L1 is twenty). W1 to W7 are worst cases (W6 is the long run). B1 to B5 are proposed budgets (B5 is a setting, the wait before a dead proposer is skipped, so results fill in B1 to B4), R1 to R11 repairs that must be merged before a number counts, D1 to D7 decisions for the owner. This document adds two of its own: C1 to C10 are its pass and fail checks (Section 8) and O1 to O14 its open items (Section 12).

**What can be relied on today.** From a LOCAL run: the size of a block, the memory of a validator, the time for one payment, swap or NAV submit sent alone, whether transactions are answered at all, and the correctness checks of Section 8. From a LOCAL run compared with two earlier runs of the old code on the same machine: whether a change made blocks bigger, validators heavier, or a time slower by more than that machine's measured spread. Not yet: any number on separate machines, any time at 25 validators, and capacity.

**What waits for the owner.** (1) Whether this tool is the benchmark command meant by R5, under this name. (2) Rented machines for the first MACHINES run (open item O1). (3) The four budgets of Section 8.3, already asked in Network Benchmark v1 (its decision D2). (4) Whether the block loop learns to propose governance and shielded batches, which the four types that cannot be sent wait for (its decision D7). Nothing else in this document needs a decision.

## 1. What the simulator is

One command makes a new test chain of N validators, sends transactions of each type that can be sent, measures the chain while it works, stops it and writes one result file. A second command compares result files number by number. A template fixes N and the loads, so the same run can be repeated on a later commit.

```
scripts/performance-simulation run --build
scripts/performance-simulation compare runs/<new run> runs/<earlier run> --old-repeat runs/<second earlier run>
```

It has two modes that share every step except how a command reaches a validator:

- **LOCAL.** The N validators are processes on the machine that runs the command. It needs no other machine; the `local-6` template took about 20 minutes on the busy 32-CPU machine of Section 11. It is the quick check before a pull request is merged. A bare `run` is LOCAL mode with `local-6`.
- **MACHINES.** The N validators are N machines from an inventory file, reached over SSH, one validator per machine. It is the mode that produces the numbers Network Benchmark v1 asks for.

### 1.1 Limits, stated first

- **A LOCAL run is not the 25-machine baseline.** All validators share one machine's CPUs and disk and talk over loopback, so there is no network delay and no per-machine CPU limit. Its numbers are compared only with other LOCAL runs of the same template on the same machine. Every LOCAL result says so in its first line, which `--label` can add to and cannot replace, and carries `"counted": false`.
- **MACHINES mode has not been run.** Every command it sends is the command LOCAL mode runs, wrapped in `ssh`; the wrapping, the copying, the preflight and the inventory rules are covered by unit tests with a recording runner (Section 10). No machine was rented or contacted. Its first real run is a rehearsal by definition, and its first line says REHEARSAL.
- **Three of the seven transaction types are sent; four are stubs.** The normal payment, the order-book swap and the NAVCoin reserve proof have senders. The fast payment, governance, the Solana bridge and the private payment cannot reach a chain whose validators run the block loop (Network Benchmark v1, Section 4.2), so each has a stub that states the reason (Section 5). The Solana bridge is one type with two directions, in and out, and each direction has its own stub and its own row in a result: eight rows, three sent and five stubbed. Every result, every summary, every comparison and the last lines of the run's log carry one line that says so, for example "3 of 8 transaction types measured (5 stubbed: …; nav_reserve_submit without proof check)".
- **The NAVCoin proof is measured without its proof check.** The sender uses the `ledger-transparent` profile, which Network Benchmark v1 Section 4.4 allows and asks to be reported as such. Its status in a result is `measured_without_proof_check`, never `measured`.
- **Senders talk straight to a validator's RPC.** No wallet proxy is started, so the proxy's part of the time to confirm is not measured.
- **Two settings differ from a live validator.** Each validator signs inside its own process, not through a separate signer service; and the chain's one key file, which `init-consensus-v2` writes with every validator's own key in it, is copied to every validator. Each validator still signs with its own key, with the same algorithm and key size as a live one, so the signing work per vote is the live one; what is missing is the round trip to the signer service, so a vote here costs a little less than on a live validator, by an amount this version does not measure (open item O3). The shared file is acceptable only because the chain is thrown away. Every result lists both under `settings_changed_from_defaults`.

## 2. What is measured

The owner named eight things. Each maps to a measure of Network Benchmark v1 and to a field of the result file (Section 7).

| Asked for | Measure | How the simulator reads it | Result field, per step |
| --- | --- | --- | --- |
| Time for one payment | M1 under L0 | one sender, each transaction sent after the last is answered; from the first try to the answer that says the transaction is in a final block | `time_to_confirm_s` |
| Time with many users at once | M1 under L1 | 20 senders at once, each a closed loop | `time_to_confirm_s` |
| Finality | M2 | from the first try to the `block` event the proposer's loop writes for the block that holds the transaction | `time_until_final_s` |
| Block time | M3 | the gap between two consecutive blocks under load, and the proposer's time to make a block (`round_ms`) with its phases | `blocks.gap_s`, `blocks.make_block_s`, `blocks.phase_median_ms` |
| Block size | M4 | the stored record of every block, read over RPC and counted as `scripts/block-byte-account` counts it, with the votes each of its three vote sets keeps | `blocks.one_transaction_fewest_votes_record_bytes`, `blocks.record_bytes` |
| Memory per validator | M10 | per service the larger of the kernel's high-water mark of its main process and the largest sampled resident memory of the service with its children; the two services added | `validators[].memory_peak_kb`, `memory_per_validator_mb` |
| Transactions per second | M8 | confirmed transactions divided by the step's duration | `throughput_tps` |
| Whether per-block time holds over a long run | W6 | the long-run step and the rule of Section 8.2 | `long_run` |

Also measured: transactions that were not confirmed, by kind and code (M9), CPU seconds per block and threads per service (M6 and M10 in part), the growth of each validator's data folder per block (M10), failed proposals and view changes per step.

**The time to confirm counts every transaction sent.** A transaction ends in one of four ways: `confirmed`; `refused` (it is in a final block and the chain's receipt says no); `abandoned` (no final answer when the template's deadline passed, 180 s in `local-6`, whatever the last refusal was); `not_sent` (the client could not sign it). The time to confirm is taken over all of them: one that was not confirmed enters at the time the sender gave up on it, a lower bound of what a user waited. So a step in which most transactions fail cannot show a fine median. The same numbers over confirmed transactions alone are in `time_to_confirm_confirmed_only_s`.

**A percentile needs enough values.** The 95th percentile of ten values is the largest of them, and between two runs of the same code it moved by 54 %. A result gives no 95th percentile under 40 values and no 99th under 200; the field is empty and `too_few_for` names it. A summary prints "too few".

**Block size is taken where it repeats.** A block's size depends on how many votes each of its three vote sets happened to keep: at four validators the same one-transaction block was 105,418 bytes with three votes per set and 117,022 or 123,950 with more. The number compared between runs is the median size of one-transaction blocks with the fewest votes, the quorum in each set. The median over all blocks is reported and never decides anything.

**Transactions per second is not capacity.** Every load of version 1 is a closed loop: a sender waits for its last transaction before it sends the next. So the figure is about the number of senders divided by the time to confirm, and more senders give a higher figure until blocks fill. For the same reason, under one sender the gap between blocks is the sender's pace and not the chain's, and under many senders a stall is seen once per sender, so percentiles understate it. What the chain can carry is the highest arrival rate at which the time to confirm stays within budget; that needs the open-loop load L3 and is not measured (open item O5). Every summary repeats this above its table.

**The client's own share.** The time to confirm includes the sender's quote request and its signature, made by starting a binary. A result reports that share per step as `client_before_submit_s`, and the time the answer needs to come back after the block is final as `answer_return_s`. Durations are taken on the client's monotonic clock.

"Final" has the one meaning Network Benchmark v1 gives it: the block has its precommit certificate. Percentiles are by the nearest-rank method, the one method that document fixes.

**Not measured by version 1:** bytes sent (M5), vote spread (M7), recovery (M11), the wallet proxy's part of M1, the loads L2 to L5, the worst cases W1 to W5 and W7, capacity, and fast-payment state in the long run. Every result file lists them under `not_measured`, each with its reason, so a reader never takes a missing number for a zero.

## 3. Where this extends or narrows Network Benchmark v1

| Topic | Network Benchmark v1 | This simulator |
| --- | --- | --- |
| The command | `scripts/network-benchmark run --profile … --hosts … --size 25 --commit …` (Section 9.2), "does not exist yet" | `scripts/performance-simulation run`, the owner's name for it. It accepts `--profile`, `--hosts`, `--size` and `--commit` as other names for `--template`, `--inventory`, `--validators` and the commit check. `summary` and `compare` exist as written there; `stop` and `plan` are added |
| Where it runs | rented machines only | adds LOCAL mode, which that document does not have |
| Sizes | 25, and a curve of 6, 12, 16 and 35 | templates for 25 (the default in MACHINES mode), 20 and 30, as the owner asked on 4 December; `--validators N` runs any template at any size, so 6, 12, 16 and 35 need no template of their own |
| The record | a folder: `manifest.json`, `tx.jsonl`, `validators/`, `blocks/`, `summary.md` | the same folder, plus `result.json`: one machine-readable file with the build, the template and every number, which a KPI view reads without parsing the folder |
| M1, the time to confirm | over all confirmed transactions of a step | over every transaction sent; unconfirmed ones at their give-up time (Section 2). The confirmed-only figure is beside it |
| M2, the time until final | ends at the proposer's `block` event | the same event. It is written after the block is applied and the mempool pruned, so it is later than the moment the precommit certificate exists, by about the apply time |
| M3, the time to make a block | "from the proposal to the finished certificates" | the loop's `round_ms`, which also holds the resume of the outbox before the proposal and the local apply after the certificates. The phases are reported apart in `blocks.phase_median_ms` |
| Percentiles | median, 95th, 99th of every step | no 95th under 40 values, no 99th under 200 |
| Memory | "memory peak per service" inside M10 | the same, as a true peak, also reported as one figure per validator, because the owner asked for it by name |
| CPU | control-group counters every 0.5 s | `/proc` counters of each service's main process at the sample interval (5 s on machines) |
| Long run W6 | L1 for 60 minutes; the slope of M3, of the apply time and of the data folder's growth | the same in the machine templates; LOCAL templates end the step after a block count. Adds a verdict rule (Section 8.2), which that document leaves open |
| Loads | L0 to L5 | L0, L1 and the long run |
| Worst cases | W1 to W7 | W6 only |
| Types | T1 to T7 | T1, T3 as an order-book offer (its decision D6) and T5 on the `ledger-transparent` profile; T2, T4, T6 and T7 are stubs |
| Client path | through the wallet proxy, then straight to one RPC | straight to the RPC only; sender `i` uses validator `i mod N` |
| Signer and store | a separate signer per validator; the staged defaults | a key file in the validator process; the transactional store from block 2 (Section 6.1) |
| The manifest | the round-trip matrix between machines; clock offsets at start and end | clock offsets at start and end, measured from the client (Section 6.2); no round-trip matrix (open item O12) |

Nothing in this table changes a definition silently. A number the simulator reports under a name of Network Benchmark v1 is measured as that document defines it, or the table above says how it differs.

## 4. Templates

A template is a JSON file in `benchmarks/performance-simulator/templates/`. It fixes the validator count, the mode it is meant for, the node settings, the steps in order, the share of unconfirmed transactions a step may have, and the long-run rule. The result records the template's SHA-256, and `compare` refuses results made from different templates.

| Template | Validators | Meant for | Steps |
| --- | --- | --- | --- |
| `default-25` | 25 | MACHINES | transfer L0 (1 sender, 50 transfers) and L1 (20 senders, until 1,000 transfers are sent or 600 s have passed); swap L0 and L1 with the same counts; NAV proof L0 (10); long run: 20 senders for 60 minutes |
| `validators-20` | 20 | MACHINES | the steps of `default-25` |
| `validators-30` | 30 | MACHINES | the steps of `default-25` |
| `local-6` | 6 | LOCAL | transfer L0 (50) and L1 (20 senders, 400); swap L0 (30) and L1 (10 senders, 200); NAV proof L0 (10); long run: 4 senders for 600 blocks |
| `local-4-smoke` | 4 | LOCAL | a few transactions of each type; it checks the simulator, no number is read from it, and it has no long-run check |
| `local-4-json-control` | 4 | LOCAL | the positive control of check C6 (Section 10): the validators stay on the JSON files, 260 blocks; the run is expected to fail C6 |

**The default and the guard.** `run` with no template uses `local-6` in LOCAL mode and `default-25` in MACHINES mode. A template is refused in a mode it is not meant for unless `--force-template` is given, so a bare `run`, or `--template default-25` typed on a developer's machine, never starts 25 validators there for over 90 minutes.

The loads L0 and L1 are those of Network Benchmark v1 Section 6: closed loops, one account per sender. The machine templates use its counts. `local-6` departs from those counts so that a run stays short: its L1 steps send 400 transfers and 200 swaps and not 1,000, its swap L1 has 10 senders and not 20, and its long run has 4 senders and ends after 600 blocks, not 20 senders for 60 minutes. Its L1 and long-run numbers are therefore not L1 and W6 numbers of Network Benchmark v1. It runs six validators because the live chain has six.

The long-run step pays a new address with every transfer, so the ledger grows by one account per transfer. A run on a new chain does not rebuild the live chain's fast-payment state, which is the measured cause of the live slowdown (#506). Network Benchmark v1 lists that as its open item O4; here it is open item O9, and Section 8.2 says what it means for the verdict.

## 5. Transaction types

| # | Type | State | What the sender does, or why there is none |
| --- | --- | --- | --- |
| T1 | Normal payment (transfer) | sent | `transfer_fee_quote`, sign with `postfiat-node wallet-sign-transfer`, `mempool_submit_signed_transfer_finality` |
| T3 | Order-book swap | sent | one issuer creates two assets; a maker rests one large offer that gives the second asset for the first; each measured transaction is a taker's `offer_create` at the same price through `offer_fee_quote` and `mempool_submit_signed_offer_transaction_finality`, so it crosses the book and settles a swap. After the step the run reads the book and checks that the resting offer was filled by exactly the confirmed amount, no less and no more |
| T5 | NAVCoin reserve proof | sent, without the proof check | one NAV asset per sender on the `ledger-transparent` profile; each transaction is the `nav_reserve_submit` of the next epoch through `asset_fee_quote` and `mempool_submit_signed_asset_transaction_finality`. The chain checks the reserve account's balance, not an SP1 proof; proving time and the proof check are outside these numbers |
| T2 | Fast payment | stub | it needs an active fast payment recovery committee, which only a governance batch sets up, and the block loop proposes transparent batches only |
| T4 | Governance | stub | a governance batch has no RPC; it is carried by a hand-started certified round, which collides with the loop |
| T6 | Solana bridge in and out | two stubs | in: each credit needs a real deposit in a Solana vault and a GPU-made proof (186 s each) against a route that governance activates. Out: the burn needs that route and a credited balance |
| T7 | Private payment | stub | while the loop runs, the RPC refuses `private_action_submit` and `shield_batch_finality` |

Each stub is an entry in `python/postfiat_perfsim/senders.py` with its reason and what it needs. A template that names a stubbed type is refused before anything starts. All four need repair R6 of Network Benchmark v1 (the loop proposes governance and shielded batches) first. For the fast payment, governance and the private payment R6 is the only thing missing on the chain's side. The Solana bridge needs more: a real deposit and a GPU-made proof for each credit, recorded before the run. When a sender replaces a stub, the type's row in every later result changes from `stubbed` to `measured`.

A sender retries. A refusal by the chain (a stale quote after a block landed) gets a new quote and a new signature; a failure of the client's connection resends the same signed bytes. Every retry is inside the time to confirm, as M1 defines. After a refusal the sender signs a new transaction while the first may, in principle, still be pending; if both landed, check C2 would fail the run. That has not happened in any run and is not exercised by a test (open item O10).

Found while writing the swap sender: `wallet-sign-offer-transaction` refuses a quote for an offer with `expiration_height` 0, because the quote answer leaves the field out. The sender uses a far height. The fault is not repaired here and has no issue number yet; the pull request that adds this document reports it.

## 6. How a run works

1. **Identity.** Before anything starts, the binary is asked what it is: it makes a throwaway genesis and reports the revision it was built from. The run is named after that revision, `<UTC time>-<mode>-<validators>-<binary revision>`, and the result records the revision and the SHA-256 of the binary that ran. If the revision is not the checkout's commit, or the checkout has uncommitted changes to tracked files, the run refuses to start. `--allow-mismatch` overrides that; the result's first words are then "THE BINARY IS NOT THE CHECKOUT'S BUILD", with the reason, and `compare` refuses the result. So a stale binary cannot produce a clean result named after a commit it was not built from. `--build` builds `postfiat-node` and `postfiat-rpc-sdk` from the checkout in release mode with `--locked`.
2. **Ports and state.** In LOCAL mode the run reserves a port range below 32768 with a lock file held until it ends, so two runs started together cannot pick the same ports. It writes `run-state.json`, which names every host and service, before anything is started.
3. **Preflight (MACHINES).** Section 6.2.
4. **Genesis.** `init-consensus-v2`, `snapshot-export` and `topology-consensus-v2` make a new chain with consensus v2 and heartbeat blocks from block 1. The faucet key stays on the client.
5. **Deploy.** Each validator gets the snapshot, the topology and the key file, checks the binary's SHA-256, and imports the snapshot. In MACHINES mode the files travel by `scp` into a folder only the login user can read, and size `n` takes the first `n` hosts of the inventory, so a smaller size is inside a larger one.
6. **Start.** Each validator runs two services on one data folder, as the staged units do: `transport-validator-node` (the transport and the block loop, with the node's default timers) and `rpc-serve`. Each service runs in its own session under `timeout`, with a limit taken from the template's steps (2 hours 35 minutes for `default-25`). In MACHINES mode the RPC binds to the validator's loopback and the client reaches it through an SSH forward, which is used only once it accepts a connection.
7. **Store.** Section 6.1. Then five blocks are made before anything is measured, so the first step does not find every service cold.
8. **Steps.** For each step the sender prepares its accounts (funding, trust lines, the resting offer, the NAV asset), then the load runs. Set-up transactions are outside the step's time window and outside its numbers.
9. **End.** The run waits until every validator reports one height and one state root, stops the samplers, reads every block over RPC, and then cleans up (Section 6.3).

### 6.1 The store

A live validator keeps its state in the transactional (redb) store. A new chain starts on JSON files. A first LOCAL trial with four validators on the JSON files showed the time to apply a block rising from 57 ms at block 1 to about 190 ms at block 73; four validators on the transactional store stayed between 14 and 31 ms from block 16 to block 151 (read at every fifteenth block). A long-run verdict on the JSON files would report a rise that no live validator has. Section 10 uses exactly that rise as a positive control.

So a run moves every validator to the transactional store before the first step: block 1 is made on the JSON files, every service stops, `storage-rebuild-transactional` builds each validator's store at the shared tip, the services start again, and block 2 activates the store (`--storage-activation-height 2`). The run fails unless every validator then reports `transactional_active`. A template may set `"storage": "json"` to skip this; the result then says so.

### 6.2 What MACHINES mode checks before and around a run

- **Pinned host keys.** Every host of the inventory must carry `host_key`, the machine's public SSH host key. The run writes them to a known-hosts file of its own and connects with `StrictHostKeyChecking=yes`: a machine that answers with another key is refused. The inventory may not set `StrictHostKeyChecking` or `UserKnownHostsFile` itself.
- **Preflight, read-only, before any file is copied.** Each host must be reachable; have a machine id no other host of the run has (two names for one box are refused); match the inventory's `machine_id_sha256` when it gives one; run no `postfiat-node` process (a typo that names a live validator's machine stops here); have the tools a run needs, free disk, free ports and an empty run folder. Any failure ends the run with the list.
- **Reachability.** After the start, each validator tries the p2p port of every other; an unreachable pair ends the run.
- **Clocks.** M2 mixes the client's clock with each proposer's. At the start and the end of the run the client asks each host for its time and notes its own time before and after; the offset is known to within half that round trip. Unless every host's offset plus its uncertainty is within 50 ms both times, M2 and the answer-return time are withheld: their fields are empty and carry the reason. Over SSH from another continent the round trip alone can pass 50 ms, so on a wide test network M2 will be withheld until clocks are read another way (open item O8).
- **Same machines.** `compare` refuses two MACHINES runs that did not use the same machines, by machine id, in the same order.

None of this has met a real machine. It is tested with a recording runner and, for the preflight script, on the local machine.

### 6.3 How a run ends, whatever ends it

A run can end by its last step, by an error, by Ctrl-C, by SIGTERM (which is also what `timeout` sends) or by SIGHUP (a closed terminal, a dropped SSH session to the client). All five go through one path:

1. Every service the run started is stopped on every host: TERM to the service's session, a wait, then KILL. Each host and each phase is guarded on its own and has its own time limit; a command that hangs counts as a failed command. A host that hangs or is gone costs its own records and nothing else.
2. Each validator's event log, samples and service logs are fetched. In MACHINES mode the run's folder is then deleted on each machine.
3. A result file is written. After an interrupt it carries `"interrupted": "<signal>"`, `"pass": false`, the steps and transactions recorded so far, and its summary says INTERRUPTED. A second signal during the clean-up does not cut the clean-up short.
4. What could not be stopped or removed is listed under `clean_up` with the host and the phase, fails check C10, and the log prints the `stop` command to try again.
5. The chain's keys and every wallet seed are deleted from the run folder; a passing LOCAL run also deletes the validators' data folders, a failed one keeps them. `--keep-data` keeps everything.

Two cases cannot go through that path. A simulator killed with SIGKILL, or a client machine that loses power, stops nothing. For those, `scripts/performance-simulation stop <run folder>` stops every service from `run-state.json` alone; and with nobody there to run it, each service ends by itself at its `timeout` limit.

## 7. The result file

One file per run, `runs/<run id>/result.json`, schema `postfiat-performance-simulator-result-v1`. Nothing in it is typed by hand.

| Field | What it holds |
| --- | --- |
| `label`, `types_headline`, `mode`, `counted`, `rehearsal`, `rehearsal_reason` | what kind of run this is, in words and as flags; how many of the eight type rows it measured |
| `error`, `interrupted`, `signals_received`, `clean_up` | how the run ended; what could not be stopped or removed |
| `build` | the binary's own revision and profile, the SHA-256 of both binaries, the checkout's commit and whether it had uncommitted changes, `identity_ok`, `identity_problems`, `mismatch_allowed` |
| `template` | name, SHA-256 and the whole template |
| `chain` | chain id, genesis hash, validator count, faults tolerated, signature scheme, store, the services' time limit |
| `settings_changed_from_defaults` | every setting that differs from the node's default: value, default and reason |
| `client` | CPU model, CPU count, memory, a hash of the machine id, and the load average at the start and the end |
| `clocks` | each validator's clock offset and its uncertainty at the start and the end; `m2_withheld` with the reason, or null |
| `transaction_types` | the eight rows of Section 1.1: `measured`, `measured_without_proof_check`, `not_in_template` or `stubbed` with reason and need |
| `steps[]` | per step: transactions attempted, confirmed, refused, abandoned, not sent, the unconfirmed share and its limit, refusals by code; `time_to_confirm_s`, `time_to_confirm_confirmed_only_s`, `time_until_final_s`, `answer_return_s`, `client_before_submit_s` (count, minimum, median, 95th, 99th, maximum, mean, `too_few_for`); `throughput_tps`; blocks made, transactions per block, gap, time to make a block, phase medians, block record bytes, the one-transaction block at the fewest votes, failed proposals and view changes |
| `validators[]` | per validator: memory peak of each service and of both, the sampled peaks beside them, threads, open files, CPU seconds per block, data folder growth per block, samples that found a service down, the machine's CPU model, cores, memory and machine id hash |
| `memory_per_validator_mb` | the memory peaks of all validators as one summary |
| `long_run` | Section 8.2: the three tested series with their numbers, failed proposals by half, data folder growth by quarter, the scope note, the verdict, and the per-block series (height, time to make the block, apply time, transactions) |
| `chain_end` | each validator's final height, whether heights and state roots agree, blocks made, failed proposals, view changes |
| `checks[]`, `budgets_proposed[]`, `pass` | Section 8 |
| `not_measured[]` | Section 2 |

Beside it the run folder holds `manifest.json`, `tx.jsonl` (one line per transaction: type, sender, first try, each refusal with its code, submit, confirmation or give-up, block height), `validators/<name>/` (the loop's event log, the samples, the service logs), `blocks/`, `run-state.json` and `summary.md`. `summary.md` is made from `result.json` alone, so the two cannot disagree.

A KPI view reads `result.json` files: finality from `steps[].time_until_final_s`, degradation over many blocks from `long_run.series`, performance from the rest. A view must read `transaction_types[].status` and `types_headline` with it: `measured_without_proof_check` is not `measured`. The schema name carries a version; a field is added without a new version and is never renamed or removed inside one.

## 8. Pass and fail

A run passes when it was not interrupted, ended without an error, and every check below passes. `run` exits 0 on a pass, 1 on a fail and 130 after an interrupt.

### 8.1 Correctness

C1 to C4 are the rules of Network Benchmark v1 Section 8.1. The others are this tool's own.

| Check | Rule | How it is read |
| --- | --- | --- |
| C1 | No stop | inside a load step, every gap between two blocks is shorter than the view timeouts of the views the later block spans (30 s for view 0, doubling) plus one round timeout of 15 s; and the time from a step's last block to the step's end is under 45 s, so a chain that stops for good is caught too |
| C2 | Nothing lost, nothing twice | every transaction the driver saw confirmed has an id and is in exactly one block of the chain, the block the driver was told; no sender's sequence on the chain advanced by more than its confirmed transactions; and every sender's sequence could be read (an unread sender fails the check, it is not skipped) |
| C3 | One state | at the end every validator reports the same height and state root |
| C4 | No crash | no service was found stopped at the end, no block loop started more often than the run started it, and no sample found either service of a validator down |
| C5 | Every step confirmed transactions | a step that confirmed nothing measured nothing |
| C7 | A type's own check | for the swap: the resting offer was filled by exactly the confirmed amount |
| C8 | Transactions are answered | in each step, refused, abandoned and unsent transactions together are at most the step's limit: none under one sender, 1 % under many (`max_unconfirmed_pct` in the template) |
| C9 | The records are complete | every validator's event log and samples were fetched and are not empty, the end state was read, and as many blocks were read as the chain is high. Without this a run with a missing log would pass on empty numbers |
| C10 | Clean-up | present only when something could not be stopped, fetched or removed; fails when a host could not be stopped or its folder removed |

### 8.2 The long run

Check C6: over the long-run step the chain does not slow down. Three series are tested, each with one value per block:

- **the time to make a block**, the proposer's own `round_ms`;
- **the time to apply a block**, a part of the first. State growth shows here first, and apply is about a tenth of the round, so the round alone can hide it;
- **the gap between blocks**. Time lost to failed rounds is in no block's own round time; it is in the gap.

Each series gets two tests, and either one says `rises`:

- **The step.** The median of the last quarter of the blocks is more than 20 % above the median of the first quarter.
- **The trend.** The series is cut into at most 60 runs of blocks and the median of each is taken. The Mann-Kendall test finds a rising trend with p below 0.01, and the Theil-Sen slope, carried over 1,000 blocks, is more than 20 % of the first-quarter median. This limit is a rate, so it means the same for 300 blocks and for 3,000. A steady rise of 19 % over 600 blocks passes the step test and fails this one (about 32 % per 1,000 blocks).

The verdict is `rises` when any of the three series rises, or when the second half of the step has more failed proposals than the first half by more than two. It is `too_few_blocks` under 200 blocks. Only `holds` passes. The data folder's growth per block is reported for the first and the last quarter and does not decide. All limits are in the template, and all are proposals: they rest on the runs of Sections 10 and 11 (open item O2).

**Why C6 decides in LOCAL mode.** It compares parts of one run with each other, minutes apart on the same machine, and by medians, which one slow block does not move. Section 11 gives the figures of three runs of the same code on a busy machine and Section 10 those of the positive control. On a shared machine a `rises` is still repeated before it is believed.

**What `holds` does not say.** The verdict covers the state the run itself builds: accounts, offers, blocks. The live chain slowed down because one table of fast-payment records grew to 88 % of the ledger (#506), and the simulator sends no fast payment, so a `holds` here does not show that the live slowdown is gone. Every result carries this sentence in `long_run.scope_note` and in the detail of C6, and every summary prints it under the verdict (open item O9).

### 8.3 Budgets and comparison

**Budgets do not gate.** Network Benchmark v1 Section 8.2 proposes four: B1, a transfer confirms within 6 s at the 95th percentile; B2, a block is made within 1.5 s at the 95th percentile; B3, a block with one transfer is under 250 KB; B4, a validator sends under 350 GB a month. They wait for the owner and are set at 16 validators on separate machines. Every result fills them in under `budgets_proposed` with `"gating": false` and with the load each was read under; B1 read from a template without an L1 step says "NOT under L1". When the owner sets a budget, it becomes a check.

**`compare` has four verdicts**, and its exit code follows them: PASS 0, FAIL 1, NOT DECIDED 3, NOT COMPARABLE 4. It takes one or more runs of the new binary and one or more runs of the old one.

| Kind of number | When it decides | Limit | Why this limit |
| --- | --- | --- | --- |
| Size: the one-transaction block at the fewest votes, per step | always | 1 % | COMPARE_SIZE_EVIDENCE |
| Memory per validator, median | always | 5 % | COMPARE_MEMORY_EVIDENCE |
| Failed proposals and view changes in the run | always | from none to some | no run of Sections 10 and 11 had one |
| A time or a rate (medians and 95th percentiles of the time to confirm, the time until final, the time to make a block, the gap; transactions per second) | only with two or more runs of the old binary | twice the spread of that number between the repeats, and at least 10 % | the spread is measured on the machine and at the time of the comparison; Section 11 shows it differs by number and by load |
| The same, with one run on each side | a median more than 100 % worse fails; anything else is `not decided` | 100 % | COMPARE_GROSS_EVIDENCE |
| Block record, median over all blocks | never | | it depends on the votes and transactions blocks happened to hold |

- **NOT DECIDED is not a pass.** With one run on each side, sizes, memory and counts are judged, and every time is listed as `not decided`. The verdict is then NOT DECIDED, the exit code is 3, and the headline says which runs are missing. A comparison is PASS only when every number was judged.
- **A missing number fails.** A number, or a whole step, that the old run has and the new run lacks is `missing` and fails the comparison. A percentile that neither side has, because the step is too short for it, is not missing.
- **NOT COMPARABLE.** Runs that differ in mode, template or validator count; LOCAL runs from different machines (by machine id); MACHINES runs on different machines; repeats that were not made with one binary; an old run that failed or was interrupted; any run whose binary was not its checkout's build.
- **Same binary.** When both sides ran the same binary, the comparison says so in its head: every difference is then spread, not the effect of a change.
- A new run that itself failed a check fails the comparison.
- `run --against OLD --against OLD2` runs the comparison at the end of a passing run and exits with its code, so one command can go red on speed.

### 8.4 What counts

No run counts yet. A LOCAL run never counts. A MACHINES run counts once the five repairs Network Benchmark v1 puts before the transfer's numbers are merged (R1 the transport fix #492, R2 the read summary #491, R3 the wallet proxy's queue #505, R4 the RPC submit limits, R5 this command) and the owner has accepted this simulator as R5; until then every result carries `"rehearsal": true` with the reason. On `main` today a chain of 16 or more validators on separate machines stops within minutes, which R1 (#492) repairs, so `default-25` in MACHINES mode is expected to fail check C1 on `main` until R1 is merged.

## 9. The commands

```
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

`RUN`, `NEW` and `OLD` are each a run folder or a `result.json` file. `run` also accepts the flag names of Network Benchmark v1 Section 9.2: `--profile` for `--template`, `--hosts` for `--inventory`, `--size` for `--validators`. `--commit` refuses to run unless the checkout is at that commit.

`plan` prints every command MACHINES mode would send to each host, in order, and contacts nothing: the preflight, the folder, each copy, the binary check and snapshot import, the start of each service with its `timeout`, the store rebuild, the sampler, the reachability check, the forward, each stop and kill, each fetch, and the removal of the run's folder. The inventory is a JSON file with an ordered `hosts` list (name, address, `host_key`, and the provider, place and CPU class Network Benchmark v1 Section 5.2 asks the record to hold) and SSH settings; `benchmarks/performance-simulator/inventory.example.json` is an example with documentation addresses and placeholder keys. The login key comes from the operator's agent or a key file path; the simulator reads, writes and logs no secret, and hosting credentials never enter it.

The code is `python/postfiat_perfsim/`, standard library only, on top of the repository's own `python/postfiat_rpc` client and its own binaries for signing.

## 10. How it was checked

- **Unit tests:** `python/tests/test_performance_simulator.py`, 87 tests, run by the repository's Python test job.
    - **The checks are tested through the function that computes them.** `metrics.evaluate` takes what a run collected (transaction records, the loops' events, the blocks, the samples, the end state) and returns every number and every check; a run calls it with its real records. Each test builds a small passing run as raw records, changes one record, and asserts that exactly the expected check fails: a transaction at another height than the driver was told (C2), a sample that found the RPC service down (C4), 19 of 20 transfers abandoned (C8, with the time to confirm then 180 s and not 1 s), a missing event log (C9), an apply time that triples inside a round that barely moves (C6), a gap that widens (C6), a steady 19 % over 600 blocks (C6), and so on for every clause of Section 8.1.
    - **Killing the command is tested by killing it.** A real `Run.execute` starts real detached processes (the node replaced by `sleep`, each with a child of its own, under `timeout`), and the test sends SIGTERM, SIGINT and SIGHUP to the command. After each: no process of the run is left, the exit code is 130, and the result says `interrupted` with the steps recorded so far. A fourth test kills the command with SIGKILL, finds the services still running, and ends them with `stop` from the run folder alone.
    - **A dead machine is tested with a runner that never answers for one host.** The other hosts are still stopped, killed, fetched from and removed; the dead one is named under `hosts_not_cleaned`.
    - Also covered: the comparison (a chain three times slower fails; one run on each side is never PASS; times against a measured spread; sizes at 1 %; missing numbers; every NOT COMPARABLE case; exit codes through the command), the identity rule, the label, the mode guard, the inventory and pinned host keys, the preflight rules and its script on this machine, port reservations across two processes, the full list of `plan`, a service ended by its time limit, the sampler against a real process, and a sender's four endings.
- **Killing a real run.** The same three signals were sent to real `local-4-smoke` runs with the real binary, mid-step: 16 service processes before, none after, exit code 130, a result marked interrupted with two steps recorded, no clean-up problem. After SIGKILL 24 processes were left, each under `timeout`; `stop` ended them all.
- **LOCAL mode end to end:** the runs of Section 11, and `local-4-smoke` while the tool was written.
- **A positive control for C6.** A check that never fails proves nothing, so the long-run rule was put in front of a slowdown that is known to be there. On the JSON files a validator's cost per block grows with the chain (Section 6.1). The template `local-4-json-control` keeps four validators on those files; its long-run step ends once 260 blocks are made. CONTROL_RESULT
- **Not checked:** MACHINES mode against any machine, including its preflight, pinned keys, clocks and forwards; the steps of `default-25` at any size; a run at 20 or 30 validators; a run that fails C1 on a real chain (that rule fails only in unit tests); a comparison that correctly fails on a real slower binary (the comparison was run on real results of one binary only); whether the node treats a resent signed transaction as the same transaction; the spread between runs on an idle machine.

## 11. The first runs: samples, not a baseline

SAMPLE_SECTION

## 12. Open items

- O1. The first MACHINES run, at 6 validators, to shake out what unit tests cannot: SSH timing, the preflight on a real image, clocks, a returning forward. It needs rented machines and the owner's word.
- O2. The limits of C6 (20 % as a step, 20 % per 1,000 blocks as a trend, p below 0.01) and of `compare` (1 %, 5 %, twice the spread and at least 10 %, 100 % with no repeats) are proposals resting on the runs of Sections 10 and 11, all on one busy machine. They need runs on an idle machine and on separate machines.
- O3. The separate signer service per validator, so the signing path is the live one.
- O4. The four stubbed types, after R6 of Network Benchmark v1; then the mixed load L5.
- O5. The worst cases W1 to W5 and W7, the loads L2 to L4 (L3 gives capacity), bytes sent (M5) and the wallet proxy path.
- O6. The NAVCoin proof on the `sp1-groth16` profile with proofs made before the run.
- O7. Where result files are kept so a KPI view can read every run; the samples are in `benchmarks/performance-simulator/samples/`.
- O8. Clocks between machines. The offset is measured over SSH and is known only to within half the round trip, so M2 is withheld whenever that passes 50 ms. Reading each machine's own NTP state would lift this.
- O9. The live chain's state in the long run: a step that first builds the fast-payment records the live slowdown came from (#506), so that C6 tests the cause that was measured. It needs the fast payment sender (O4).
- O10. After a refusal the sender signs a new transaction while the first may still be pending. If both land, C2 fails the run: a false failure, not a silent one. Not exercised.
- O11. A dropped SSH forward is not reopened; one drop in a 60-minute run fails the run.
- O12. The manifest has no round-trip matrix between machines, which Network Benchmark v1 Section 9.1 asks for; CPU is read from `/proc` and not from control groups.
- O13. Old run folders are never pruned. A failed LOCAL run keeps its validators' data folders (150 MB for the smoke template, several GB for `local-6`).
- O14. The port check is TCP only; the simulator does not know whether the transport also uses UDP. LOCAL "same machine" is the machine id; a restored image keeps its id.

## 13. How to check this document

- The commands of Section 9 run from a checkout: `scripts/performance-simulation templates` lists the six templates, the default of each mode and the five stubs.
- `PYTHONPATH=python python3 -m pytest python/tests/test_performance_simulator.py` runs the tests of Section 10 in under a minute, the kill tests included.
- The numbers of Sections 10 and 11 are in the committed result files they name; `scripts/performance-simulation summary <file>` prints each, and the `compare` line of Section 11 repeats the comparison.
- `scripts/performance-simulation run --build` repeats the run. It was run on one machine only (Linux 6.8, 32 CPUs, Python 3.12); it needs Linux, because the sampler reads `/proc`.
