# Performance Simulator v1

**Status:** built, and run on one machine. The command of Section 9 exists in this repository and LOCAL mode has run end to end (Section 11). MACHINES mode is written and unit-tested and has never been run on machines. No number in this document is a benchmark result: the two runs it reports are LOCAL runs, labelled as such.
**Version scope:** `postfiatl1v2` `main` at `bdf79d75d`. Every cited file, constant and command is read at that commit, plus the files this change adds.
**Component:** networking, consensus and validator-service. The simulator measures them; it changes none of their code.
**Answers:** the owner's ask of 4 December 2026 for a standing tool, "performance simulation", with default templates such as 25 validators, that is run again whenever something changes (a new signature type, a new vote format) and whose results later feed a KPI view. It is repair R5 of [Network Benchmark v1](network-benchmark-v1.md) ("the benchmark command and its record in this repository") and the first part of R7 (the senders for the order-book swap and the NAV proof).
**Relation to Network Benchmark v1:** that document defines the benchmark: the measures M1 to M11, the transaction types T1 to T7, the loads L0 to L5, the worst cases W1 to W7 and the record of a run. This document defines the tool that runs it. Where the two differ, Section 3 says so line by line; everywhere else Network Benchmark v1 rules.

**Labels.** Network Benchmark v1 names things by a letter and a number, and this document uses the same names. M1 to M11 are measures (M1 is the time to confirm). T1 to T7 are transaction types. L0 to L5 are loads (L0 is one sender, L1 is twenty). W1 to W7 are worst cases (W6 is the long run). B1 to B5 are proposed budgets (B5 is a setting, the wait before a dead proposer is skipped, so results fill in B1 to B4), R1 to R11 repairs that must be merged before a number counts, D1 to D7 decisions for the owner. This document adds two of its own: C1 to C7 are its pass and fail checks (Section 8) and O1 to O9 its open items (Section 12).

**What can be relied on today.** From a LOCAL run: the size of a block, the memory of a validator, the time for one payment, swap or NAV submit sent alone, and the correctness checks of Section 8. From two LOCAL runs on a shared machine: whether a change made blocks bigger or validators heavier. Not yet: any number on separate machines, any time at 25 validators, times under many senders on a shared machine, and capacity.

**What waits for the owner.** (1) Whether this tool is the benchmark command meant by R5, under this name. (2) Rented machines for the first MACHINES run (open item O1). (3) The four budgets of Section 8.3, already asked in Network Benchmark v1 (its decision D2). (4) Whether the block loop learns to propose governance and shielded batches, which the four types that cannot be sent wait for (its decision D7). Nothing else in this document needs a decision.

## 1. What the simulator is

One command makes a new test chain of N validators, sends transactions of each type that can be sent, measures the chain while it works, stops it and writes one result file. A second command compares two result files number by number. A template fixes N and the loads, so the same run can be repeated on a later commit.

```
scripts/performance-simulation run --template local-6 --build
scripts/performance-simulation compare runs/<new run> runs/<earlier run>
```

It has two modes that share every step except how a command reaches a validator:

- **LOCAL.** The N validators are processes on the machine that runs the command. It needs no other machine; the `local-6` template took 18 minutes on the 32-CPU machine of Section 11. It answers "did this change make the chain slower or bigger on the same machine", and it is the quick check before a pull request is merged; Section 8.3 says how far its comparison can be trusted today.
- **MACHINES.** The N validators are N machines from an inventory file, reached over SSH, one validator per machine. It is the mode that produces the numbers Network Benchmark v1 asks for.

### 1.1 Limits, stated first

- **A LOCAL run is not the 25-machine baseline.** All validators share one machine's CPUs and disk and talk over loopback, so there is no network delay and no per-machine CPU limit. Its numbers are compared only with other LOCAL runs of the same template on the same machine. Every LOCAL result says so in its first line and carries `"counted": false`.
- **MACHINES mode has not been run.** Every command it sends is the command LOCAL mode runs, wrapped in `ssh`; the wrapping, the copying and the inventory rules are covered by unit tests with a recording runner (Section 10). No machine was rented or contacted. Its first real run is a rehearsal by definition.
- **Three of the seven transaction types are sent; four are stubs.** The normal payment, the order-book swap and the NAVCoin reserve proof have senders. The fast payment, governance, the Solana bridge and the private payment cannot reach a chain whose validators run the block loop (Network Benchmark v1, Section 4.2), so each has a stub that states the reason (Section 5). The Solana bridge is one type with two directions, in and out, and each direction has its own stub and its own row in a result: eight rows, three sent and five stubbed.
- **The NAVCoin proof is measured without its proof check.** The sender uses the `ledger-transparent` profile, which Network Benchmark v1 Section 4.4 allows and asks to be reported as such.
- **Senders talk straight to a validator's RPC.** No wallet proxy is started, so the proxy's part of the time to confirm is not measured.
- **Two settings differ from a live validator.** Each validator signs inside its own process, not through a separate signer service; and the chain's one key file, which `init-consensus-v2` writes with every validator's own key in it, is copied to every validator. Each validator still signs with its own key, with the same algorithm and key size as a live one, so the signing work per vote is the live one; what is missing is the round trip to the signer service, so a vote here costs a little less than on a live validator, by an amount this version does not measure (open item O3). The shared file is acceptable only because the chain is thrown away. Every result lists both under `settings_changed_from_defaults`.

## 2. What is measured

The owner named eight things. Each maps to a measure of Network Benchmark v1 and to a field of the result file (Section 7).

| Asked for | Measure | How the simulator reads it | Result field, per step |
| --- | --- | --- | --- |
| Time for one payment | M1 under L0 | one sender, each transaction sent after the last is confirmed; from the first try to the answer that says the transaction is in a final block | `time_to_confirm_s` |
| Time with many users at once | M1 under L1 | 20 senders at once, each a closed loop | `time_to_confirm_s` |
| Finality | M2 | from the first try to the `block` event the proposer's loop writes for the block that holds the transaction | `time_until_final_s` |
| Block time | M3 | the gap between two consecutive blocks under load, and the proposer's time to make a block (`round_ms`) with its phases | `blocks.gap_s`, `blocks.make_block_s`, `blocks.phase_median_ms` |
| Block size | M4 | the stored record of every block, read over RPC and counted as `scripts/block-byte-account` counts it; one block per step is kept whole with its byte account | `blocks.record_bytes`, `blocks.one_transaction_record_bytes` |
| Memory per validator | M10 | resident memory of both services of each validator, sampled on the validator; the peak | `validators[].memory_peak_kb`, `memory_per_validator_mb` |
| Transactions per second | M8 | confirmed transactions divided by the step's duration | `throughput_tps` |
| Whether per-block time holds over a long run | W6 | the long-run step and the rule of Section 8.2 | `long_run` |

Also measured, because they cost nothing more: refusals by code and transactions without an answer (M9), CPU seconds per block and threads per service (M6 and M10 in part), the growth of each validator's data folder per block (M10), failed proposals and view changes.

**Transactions per second is not capacity.** Every load of version 1 is a closed loop: a sender waits for its last transaction before it sends the next. So the figure is about the number of senders divided by the time to confirm (one sender at 1.334 s gives 0.749 per second in Section 11), and more senders give a higher figure until blocks fill. What the chain can carry is the highest arrival rate at which the time to confirm stays within budget; that needs the open-loop load L3 and is not measured (open item O5).

**The client's own share.** The time to confirm includes the sender's quote request and its signature, made by starting a binary. A result reports that share per step as `client_before_submit_s`, and the time the answer needs to come back after the block is final as `answer_return_s`.

"Final" has the one meaning Network Benchmark v1 gives it: the block has its precommit certificate. Percentiles are by the nearest-rank method, the one method that document fixes.

**Not measured by version 1:** bytes sent (M5), vote spread (M7), recovery (M11), the wallet proxy's part of M1, the loads L2 to L5 and the worst cases W1 to W5 and W7. Every result file lists them under `not_measured`, each with its reason, so a reader never takes a missing number for a zero.

## 3. Where this extends or narrows Network Benchmark v1

| Topic | Network Benchmark v1 | This simulator |
| --- | --- | --- |
| The command | `scripts/network-benchmark run --profile … --hosts … --size 25 --commit …` (Section 9.2), "does not exist yet" | `scripts/performance-simulation run`, the owner's name for it. It accepts `--profile`, `--hosts`, `--size` and `--commit` as other names for `--template`, `--inventory`, `--validators` and the commit check. `summary` and `compare` exist as written there |
| Where it runs | rented machines only | adds LOCAL mode, which that document does not have |
| Sizes | 25, and a curve of 6, 12, 16 and 35 | templates for 25 (default), 20 and 30, as the owner asked on 4 December; `--validators N` runs any template at any size, so 6, 12, 16 and 35 need no template of their own |
| The record | a folder: `manifest.json`, `tx.jsonl`, `validators/`, `blocks/`, `summary.md` | the same folder, plus `result.json`: one machine-readable file with the build, the template and every number, which a KPI view reads without parsing the folder |
| Memory | "memory peak per service" inside M10 | the same samples, also reported as one figure per validator, because the owner asked for it by name |
| Long run W6 | L1 for 60 minutes; the slope of M3, of the apply time and of the data folder's growth | the same in the machine templates; LOCAL templates end the step after a block count. Adds a verdict rule (Section 8.2), which that document leaves open |
| Loads | L0 to L5 | L0, L1 and the long run |
| Worst cases | W1 to W7 | W6 only |
| Types | T1 to T7 | T1, T3 as an order-book offer (its decision D6) and T5 on the `ledger-transparent` profile; T2, T4, T6 and T7 are stubs |
| Client path | through the wallet proxy, then straight to one RPC | straight to the RPC only; sender `i` uses validator `i mod N` |
| Signer and store | a separate signer per validator; the staged defaults | a key file in the validator process; the transactional store from block 2 (Section 6.1) |

Nothing in this table changes a definition. A number the simulator reports under a name of Network Benchmark v1 is measured as that document defines it, or the table above says how it differs.

## 4. Templates

A template is a JSON file in `benchmarks/performance-simulator/templates/`. It fixes the validator count, the node settings, the steps in order and the long-run rule. The result records the template's SHA-256, and `compare` refuses two results made from different templates.

| Template | Validators | Meant for | Steps |
| --- | --- | --- | --- |
| `default-25` | 25 | MACHINES | transfer L0 (1 sender, 50 transfers) and L1 (20 senders, until 1,000 transfers are sent or 600 s have passed); swap L0 and L1 with the same counts; NAV proof L0 (10); long run: 20 senders for 60 minutes |
| `validators-20` | 20 | MACHINES | the steps of `default-25` |
| `validators-30` | 30 | MACHINES | the steps of `default-25` |
| `local-6` | 6 | LOCAL | transfer L0 (50) and L1 (20 senders, 400); swap L0 (30) and L1 (10 senders, 200); NAV proof L0 (10); long run: 4 senders for 600 blocks |
| `local-4-smoke` | 4 | LOCAL | a few transactions of each type; it checks the simulator, and no number is read from it |
| `local-4-json-control` | 4 | LOCAL | the positive control of check C6 (Section 10): the validators stay on the JSON files, 260 blocks; the run is expected to fail C6 |

The loads L0 and L1 are those of Network Benchmark v1 Section 6: closed loops, one account per sender. The machine templates use its counts. `local-6` departs from those counts so that a run stays short (18 minutes on the machine of Section 11): its L1 steps send 400 transfers and 200 swaps and not 1,000, its swap L1 has 10 senders and not 20, and its long run has 4 senders and ends after 600 blocks, not 20 senders for 60 minutes. Its L1 and long-run numbers are therefore not L1 and W6 numbers of Network Benchmark v1. It runs six validators because the live chain has six.

The long-run step pays a new address with every transfer, so the ledger grows by one account per transfer. A run on a new chain does not rebuild the live chain's fast-payment state, which is the measured cause of the live slowdown (#506). Network Benchmark v1 lists that as its open item O4; here it is open item O9, and Section 8.2 says what it means for the verdict.

## 5. Transaction types

| # | Type | State | What the sender does, or why there is none |
| --- | --- | --- | --- |
| T1 | Normal payment (transfer) | sent | `transfer_fee_quote`, sign with `postfiat-node wallet-sign-transfer`, `mempool_submit_signed_transfer_finality` |
| T3 | Order-book swap | sent | one issuer creates two assets; a maker rests one large offer that gives the second asset for the first; each measured transaction is a taker's `offer_create` at the same price through `offer_fee_quote` and `mempool_submit_signed_offer_transaction_finality`, so it crosses the book and settles a swap. After the step the run reads the book and checks that the resting offer was filled by exactly the confirmed amount |
| T5 | NAVCoin reserve proof | sent, without the proof check | one NAV asset per sender on the `ledger-transparent` profile; each transaction is the `nav_reserve_submit` of the next epoch through `asset_fee_quote` and `mempool_submit_signed_asset_transaction_finality`. The chain checks the reserve account's balance, not an SP1 proof; proving time and the proof check are outside these numbers |
| T2 | Fast payment | stub | it needs an active fast payment recovery committee, which only a governance batch sets up, and the block loop proposes transparent batches only |
| T4 | Governance | stub | a governance batch has no RPC; it is carried by a hand-started certified round, which collides with the loop |
| T6 | Solana bridge in and out | two stubs | in: each credit needs a real deposit in a Solana vault and a GPU-made proof (186 s each) against a route that governance activates. Out: the burn needs that route and a credited balance |
| T7 | Private payment | stub | while the loop runs, the RPC refuses `private_action_submit` and `shield_batch_finality` |

Each stub is an entry in `python/postfiat_perfsim/senders.py` with its reason and what it needs. A template that names a stubbed type is refused before anything starts. All four need repair R6 of Network Benchmark v1 (the loop proposes governance and shielded batches) first. For the fast payment, governance and the private payment R6 is the only thing missing on the chain's side. The Solana bridge needs more: a real deposit and a GPU-made proof for each credit, recorded before the run. When a sender replaces a stub, the type's row in every later result changes from `stubbed` to `measured`.

A sender retries. A refusal by the chain (a stale quote after a block landed) gets a new quote and a new signature; a failure of the client's connection resends the same signed bytes, so a retry cannot land twice. Every retry is inside the time to confirm, as M1 defines. A transaction with no confirmation after the template's deadline (180 s in `local-6`) ends as failed and fails check C2.

Found while writing the swap sender: `wallet-sign-offer-transaction` refuses a quote for an offer with `expiration_height` 0, because the quote answer leaves the field out. The sender uses a far height. The fault is not repaired here and has no issue number yet; the pull request that adds this document reports it.

## 6. How a run works

1. **Build.** `--build` builds `postfiat-node` and `postfiat-rpc-sdk` in release mode from the checkout; otherwise `--bin` names the node binary. The result records the commit, whether the checkout had uncommitted changes, the binaries' SHA-256 and the revision the binary reports about itself.
2. **Genesis.** `init-consensus-v2`, `snapshot-export` and `topology-consensus-v2` make a new chain with consensus v2 and heartbeat blocks from block 1. The faucet key stays on the client.
3. **Deploy.** Each validator gets the snapshot, the topology and the key file, checks the binary's SHA-256, and imports the snapshot. In MACHINES mode the files travel by `scp`, and size `n` takes the first `n` hosts of the inventory, so a smaller size is inside a larger one.
4. **Start.** Each validator runs two services on one data folder, as the staged units do: `transport-validator-node` (the transport and the block loop, with the node's default timers) and `rpc-serve`. In MACHINES mode the RPC binds to the validator's loopback and the client reaches it through an SSH forward.
5. **Store.** Section 6.1.
6. **Steps.** For each step the sender prepares its accounts (funding, trust lines, the resting offer, the NAV asset), then the load runs. Set-up transactions are outside the step's time window and outside its numbers.
7. **End.** The run waits until every validator reports one height and one state root, reads every block over RPC, stops the services, fetches each validator's event log and samples, and writes the record. In MACHINES mode it then deletes its folder on each machine; in LOCAL mode it deletes the validators' data folders after a passing run and keeps them after a failed one.

### 6.1 The store

A live validator keeps its state in the transactional (redb) store. A new chain starts on JSON files. A first LOCAL trial with four validators on the JSON files showed the time to apply a block rising from 57 ms at block 1 to about 190 ms at block 73; four validators on the transactional store stayed between 14 and 31 ms from block 16 to block 151 (read at every fifteenth block). (The six validators of Section 11 apply a block in about 80 ms. That run differs from the trial in validator count, block size and machine load at once, so the two levels are not compared; the point of the trial is the rise.) A long-run verdict on the JSON files would report a rise that no live validator has.

So a run moves every validator to the transactional store before the first step: block 1 is made on the JSON files, every service stops, `storage-rebuild-transactional` builds each validator's store at the shared tip, the services start again, and block 2 activates the store (`--storage-activation-height 2`). The run fails unless every validator then reports `transactional_active`. A template may set `"storage": "json"` to skip this; the result then says so.

## 7. The result file

One file per run, `runs/<run id>/result.json`, schema `postfiat-performance-simulator-result-v1`. Nothing in it is typed by hand. The run id is `<UTC time>-<mode>-<validators>-<commit>`.

| Field | What it holds |
| --- | --- |
| `label`, `mode`, `counted`, `rehearsal`, `rehearsal_reason` | what kind of run this is, in words and as flags |
| `build` | commit, uncommitted changes or not, SHA-256 of both binaries, the revision the binary reports, and whether it matches the commit |
| `template` | name, SHA-256 and the whole template |
| `chain` | chain id, genesis hash, validator count, faults tolerated, signature scheme, store |
| `settings_changed_from_defaults` | every setting that differs from the node's default: value, default and reason |
| `client` | CPU model, CPU count, memory and the load average at the start and the end |
| `transaction_types` | the eight rows of Section 1.1: `measured`, `not_in_template` or `stubbed` with reason and need |
| `steps[]` | per step: transactions attempted, confirmed, refused and failed, refusals by code; `time_to_confirm_s`, `time_until_final_s`, `answer_return_s` (count, minimum, median, 95th, 99th, maximum, mean); `throughput_tps`; blocks made, transactions per block, gap, time to make a block, phase medians, block record bytes |
| `validators[]` | per validator: memory peak of each service and of both, threads, open files, CPU seconds per block, data folder growth per block, the machine's CPU model, cores and memory |
| `memory_per_validator_mb` | the memory peaks of all validators as one summary |
| `long_run` | Section 8.2: the numbers behind the verdict and the per-block series (height, time to make the block, apply time, transactions) |
| `chain_end` | each validator's final height, whether heights and state roots agree, blocks made, failed proposals, view changes |
| `checks[]`, `budgets_proposed[]`, `pass` | Section 8 |
| `not_measured[]` | Section 2 |

Beside it the run folder holds `manifest.json`, `tx.jsonl` (one line per transaction: type, sender, first try, each refusal with its code, submit, confirmation, block height), `validators/<name>/` (the loop's event log, the samples, the service logs), `blocks/` and `summary.md`, as Network Benchmark v1 Section 9.1 lists them. `summary.md` is made from `result.json` alone, so the two cannot disagree.

A KPI view reads `result.json` files: finality from `steps[].time_until_final_s`, degradation over many blocks from `long_run.series`, performance from the rest. The schema name carries a version; a field is added without a new version and is never renamed or removed inside one.

## 8. Pass and fail

A run passes when every check below passes. `run` exits 0 on a pass and 1 on a fail.

### 8.1 Correctness: the rules of Network Benchmark v1 Section 8.1

| Check | Rule | How it is read |
| --- | --- | --- |
| C1 | No stop | inside a load step, every gap between two blocks is shorter than the view timeouts of the views the later block spans (30 s for view 0, doubling) plus one round timeout of 15 s; and the time from a step's last block to the step's end is under 45 s, so a chain that stops for good is caught too |
| C2 | Nothing lost, nothing twice | no submitted transaction ended without an answer; every transaction the driver saw confirmed is in exactly one block of the chain, the block the driver was told; no sender's sequence on the chain advanced by more than its confirmed transactions |
| C3 | One state | at the end every validator reports the same height and state root |
| C4 | No crash | no service stopped, no block loop started more often than the run started it, no sample found a validator down |
| C5 | Every step confirmed transactions | a step that confirmed nothing measured nothing |
| C7 | A type's own check | for the swap: the resting offer was filled by the confirmed amount |

### 8.2 The long run

| Check | Rule |
| --- | --- |
| C6 | Over the long-run step, the median time to make a block in the last quarter of the blocks is at most 20 % above the median in the first quarter, and the step made at least 200 blocks |

The verdict is `holds`, `rises` or `too_few_blocks`; only `holds` passes. The time to make a block is the proposer's own `round_ms`, so the client's pace is not in it. The same comparison for the apply time and for the gap between blocks, and the least-squares slope in ms per block, are reported beside the verdict and do not decide it: one slow block moves a slope, a median of a quarter of the blocks ignores it. The limits (20 %, 200 blocks) are in the template.

**Why C6 decides in LOCAL mode when times in `compare` do not.** `compare` sets one run against another, made at another time under another load. C6 sets two halves of one run against each other: two medians of 150 blocks each, minutes apart, on the same machine. In the two same-code runs of Section 11 that figure was +3.06 % and -6.59 % (during the second, the machine's load average went from 9 to 25); in the positive control of Section 10 it was +98.67 %. The 20 % limit lies between the two with room on both sides, but it is a proposal resting on those three runs (open item O2). On a shared machine a `rises` is therefore repeated before it is believed; a `holds` under rising load, as in the sample, needs no repeat.

**What `holds` does not say.** The verdict covers the state the run itself builds: accounts, offers, blocks. The live chain slowed down because one table of fast-payment records grew to 88 % of the ledger (#506), and the simulator sends no fast payment, so a `holds` here does not show that the live slowdown is gone. It shows that transfers alone do not slow a chain over the measured blocks (open item O9).

### 8.3 Budgets and comparison

- **Budgets do not gate.** Network Benchmark v1 Section 8.2 proposes four: B1, a transfer confirms within 6 s at the 95th percentile; B2, a block is made within 1.5 s at the 95th percentile; B3, a block with one transfer is under 250 KB; B4, a validator sends under 350 GB a month. They wait for the owner and are set at 16 validators on separate machines. Every result fills them in under `budgets_proposed` with `"gating": false`. When the owner sets a budget, it becomes a check.
- **`compare` judges what repeats, and reports the rest.** It refuses two runs that differ in mode, template or validator count, and two LOCAL runs from different machines. Otherwise it lists every compared number of every step with its change in percent and marks a number `worse` when it moved in the bad direction by more than the tolerance, 10 % by default. Which numbers decide its exit code follows the evidence of Section 11:
    - **Block sizes and memory per validator always decide.** Between two runs of the same code they repeated within 0.04 % and 1.6 %.
    - **Times and rates decide in MACHINES mode. In LOCAL mode they are listed and marked but do not decide**, because on a shared machine 23 of 48 of them moved by more than 10 % between two runs of the same code. `--gate-times` makes them decide; it is for two runs on an idle machine.
    - A new run that itself failed a check of Sections 8.1 or 8.2 always fails the comparison.

  The 10 % tolerance is a proposal; for times it rests on no measurement on an idle machine yet (open item O2).

### 8.4 What counts

No run counts yet. A LOCAL run never counts. A MACHINES run counts once the five repairs Network Benchmark v1 puts before the transfer's numbers are merged (R1 the transport fix #492, R2 the read summary #491, R3 the wallet proxy's queue #505, R4 the RPC submit limits, R5 this command) and the owner has accepted this simulator as R5; until then every result carries `"rehearsal": true` with the reason. On `main` today a chain of 16 or more validators on separate machines stops within minutes, which R1 (#492) repairs, so `default-25` in MACHINES mode is expected to fail check C1 on `main` until R1 is merged. (On one machine 25 validators did not stop in the 77 blocks of Section 11, and issue #356 ran 25 on one machine too; the stop was seen on separate machines.)

## 9. The commands

```
scripts/performance-simulation run [--template NAME] [--mode local|machines] [--validators N]
                                   [--inventory FILE] [--build | --bin PATH] [--out DIR]
                                   [--commit HASH] [--keep-data] [--keep-remote]
scripts/performance-simulation summary RUN
scripts/performance-simulation compare NEW OLD [--tolerance-pct 10] [--gate-times]
scripts/performance-simulation templates
scripts/performance-simulation plan --inventory FILE [--template NAME] [--validators N]
```

`RUN`, `NEW` and `OLD` are each a run folder or a `result.json` file. `run` also accepts the flag names of Network Benchmark v1 Section 9.2: `--profile` for `--template`, `--hosts` for `--inventory`, `--size` for `--validators`. `--commit` refuses to run unless the checkout is at that commit.

`plan` prints every command MACHINES mode would send to each host and contacts nothing. The inventory is a JSON file with an ordered `hosts` list (name, address, and the provider, place and CPU class Network Benchmark v1 Section 5.2 asks the record to hold) and SSH settings; `benchmarks/performance-simulator/inventory.example.json` is an example with documentation addresses. SSH keys come from the operator's agent or a key file path; the simulator reads, writes and logs no secret, and hosting credentials never enter it.

The code is `python/postfiat_perfsim/`, standard library only, on top of the repository's own `python/postfiat_rpc` client and its own binaries for signing.

## 10. How it was checked

- **Unit tests:** `python/tests/test_performance_simulator.py`, 50 tests, run by the repository's Python test job. They cover the percentile method, the long-run rule, every check failing on its own, the comparison, the templates, the inventory rules, the retry rule of a sender, and every command MACHINES mode sends: the `ssh`, `scp` and forward commands, the deploy order (the binary is checked before the snapshot is imported), that no faucet key or wallet seed is copied to a machine, and that clean-up deletes only the run's own folder. The sampler script is run against a real process.
- **LOCAL mode end to end:** the two runs of Section 11, and the four-validator `local-4-smoke` template while the tool was written.
- **A positive control for C6.** A check that never fails proves nothing, so the long-run rule was put in front of a slowdown that is known to be there. On the JSON files a validator's cost per block grows with the chain (Section 6.1). The template `local-4-json-control` keeps four validators on those files; its long-run step ends once 260 blocks are made, and 261 were. Result: the time to make a block went from 901 ms (first quarter, median) to 1,790 ms (last quarter), +98.67 %, 4.7 ms more per block; the apply time from 278 ms to 733 ms. C6 said `rises` and the run ended FAIL on C6 alone, with C1 to C5 passing. The result file is committed as `2026-12-04-local-4-json-control.expected-fail.result.json`. Against it stands the sample of Section 11 on the transactional store: -6.59 % over 602 blocks, `holds`.
- **Not checked:** MACHINES mode against any machine; the steps of `default-25` at any size; a run at 20 or 30 validators; 25 validators for longer than the 77 blocks of Section 11; a run that fails C1 on a real chain (that rule fails only in unit tests); the spread between two runs on an idle machine (Section 11 has it for a shared one).

## 11. The first runs: a sample, not a baseline

The sample is one LOCAL run of `local-6` on 4 December 2026: six validators as processes on one machine (AMD EPYC Processor, 32 CPUs, 122 GB), ML-DSA-65 signatures, the transactional store from block 2. The node was built from `a1ceaabb5`, which is `main` at `bdf79d75d` plus the simulator's own files; no node source differs between the two, and the binary reports `a1ceaabb` about itself. The result file is [`benchmarks/performance-simulator/samples/2026-12-04-local-6-a1ceaabb5.result.json`](../../benchmarks/performance-simulator/samples/2026-12-04-local-6-a1ceaabb5.result.json); the summary, the transaction record (`tx.jsonl`) and the byte account of one block are committed beside it. The simulator that made it is the one at `a1ceaabb5`; the later commits of this change add the last clause of C1 (which a passing run cannot trip) and the deletion of data folders after a run, and change no number.

**Read these numbers as a sample of the format and as this machine's local reference, nothing more.** The machine was shared with other work during the run (load average 9.03 at the start, 25.33 at the end, on 32 CPUs), all six validators shared its CPUs and disk, and no network lay between them. They say nothing about 25 validators on 25 machines; the runs of Network Benchmark v1 Section 2.1 remain the only numbers from separate machines.

The run took 18.2 minutes, made 863 blocks and ended **PASS**: checks C1 to C6 all hold, and C7 holds for both swap steps; 0 failed proposals, 0 view changes.

| Step | Senders | Confirmed of sent | Time to confirm, median / 95th / 99th | Time until final, median / 95th | Per second | Blocks | Time to make a block, median / 95th | Block record, median bytes |
| --- | ---: | ---: | --- | --- | ---: | ---: | --- | ---: |
| transfer-L0 (T1) | 1 | 50 of 50 | 1.334 / 1.682 / 2.091 s | 1.09 / 1.497 s | 0.749 | 50 | 0.734 / 0.837 s | 165,774 |
| transfer-L1 (T1) | 20 | 400 of 400 | 3.187 / 7.968 / 11.75 s | 2.932 / 7.148 s | 5.074 | 46 | 1.179 / 1.763 s | 166,666 |
| swap-L0 (T3) | 1 | 30 of 30 | 1.351 / 1.632 / 1.876 s | 1.122 / 1.405 s | 0.736 | 30 | 0.702 / 0.92 s | 165,801 |
| swap-L1 (T3) | 10 | 200 of 200 | 2.908 / 5.518 / 8.154 s | 2.549 / 4.366 s | 2.993 | 47 | 1.085 / 1.544 s | 166,098 |
| nav-L0 (T5) | 1 | 10 of 10 | 1.405 / 2.05 / 2.05 s | 1.165 / 1.247 s | 0.689 | 10 | 0.767 / 0.832 s | 165,801 |
| long-run (T1) | 4 | 1,133 of 1,133 | 2.344 / 3.686 / 4.761 s | 1.988 / 2.826 s | 1.642 | 602 | 0.836 / 1.125 s | 165,900 |

- **Memory per validator** (both services, peak): median 306 MB, largest 319.9 MB; the validator service 266 to 276.9 MB, the RPC service 41.6 to 55 MB.
- **CPU per block** of the validator service, over the whole run: 0.238 to 0.243 s. **Data folder growth:** 722.14 to 728.05 KB per block, 4.4 times the block record; Network Benchmark v1 Section 10 reports about five times on six machines (0.9 MB per block), a known fault it lists, not a result of this tool.
- **Block size:** a block with one transfer is 165,774 bytes as a stored record (the median of the 50 blocks of the first step; blocks with five votes per set differ by a few tens of bytes, and the few that keep all six votes are about 184,300 bytes), with the quorum's 5 votes of 6 in each vote set (823 of the run's 863 blocks keep 5 votes, 40 keep all 6). Network Benchmark v1 Section 2 gives 165,424 bytes for the same block on six separate machines on 2 December: the two agree within 0.3 %, which checks the simulator's byte count against an independent one. The one block of that step kept whole is block 4, 165,747 bytes. Of those, 150,687 (91 %) are the three sets of five ML-DSA-65 votes (the block certificate 34,659, the prepare and the precommit set about 58,000 each) and 11,595 are the proposal; the byte account is committed beside the result as `2026-12-04-local-6-a1ceaabb5.one-transfer-block.md`.
- **The client's share of the time to confirm:** in the one-sender transfer step the quote and the signature take 91 ms at the median and 153 ms at the 95th percentile before the first submit, about 7 % of the 1.334 s; the answer comes back 215 ms at the median after the proposer logs the block as final. Both are read from the committed `2026-12-04-local-6-a1ceaabb5.tx.jsonl`; results made after this sample carry the first as `client_before_submit_s`.
- **Refusals:** 174 of the 1,823 transactions were retried at least once, 305 refusals in all. All 305 are one known fault: a fee quote is refused while the sender's last transaction is still pending on a validator that has not yet applied its block (Network Benchmark v1, Section 10: "fee quotes fail on a validator one block behind and are retried"). No transaction ended without an answer.
- **Long run:** 602 blocks with 4 senders, each transfer to a new address. Time to make a block: first quarter median 895 ms, last quarter 836 ms, change -6.59 %, slope -0.11 ms per block: **holds**. Apply time: 78.72 to 80.43 ms (2.17 %). Gap between blocks: 1,188 to 1,096 ms (-7.74 %).

**Two runs of the same node code.** The same template had run once before on the same machine, 17:50 to 18:07 UTC, on the binary built from `bdf79d75d` (PASS). Its result file is committed beside the sample as `2026-12-04-local-6-bdf79d75d.earlier-run.result.json`, so `scripts/performance-simulation compare` on the two files repeats every figure of this paragraph. `compare` of the sample against it: the 12 block sizes agree within 0.04 % and memory per validator within 1.59 %. Of the 48 time and rate numbers, 23 differ by more than 10 %, the largest by 61.23 % (the 95th percentile of the time to confirm under twenty senders, 4.942 s against 7.968 s). The one-sender steps of the transfer and the swap (50 and 30 transactions) stay within 6.53 %; the one-sender NAV step, with 10 transactions, does not (its median time to confirm moved by 21.65 %, its 95th percentile by 54.02 %): ten transactions are too few for a percentile to repeat. The machine's load average rose from 9.03 to 25.33 during the sample. So sizes and memory repeat on a shared machine; times under one sender nearly repeat when the step has 30 or more transactions; times under many senders do not, and need an idle machine or several runs before a difference is blamed on a change. That is why `compare` lets only sizes and memory decide in LOCAL mode (Section 8.3). The spread on an idle machine is not measured: this machine is shared with other work that this change does not control (open item O2).

**The default size, once.** To exercise the tool at 25 validators, the steps of `local-4-smoke` ran with `--validators 25` in LOCAL mode: 25 validators as 50 processes on the same machine, 77 blocks in 4.5 minutes, every check passed. The run is too short for a time to be read. Two numbers do not depend on its length. A one-transfer block with the quorum's 17 votes per set is 528,345 bytes at the median, against 527,194 bytes in Network Benchmark v1 Section 2 for 25 separate machines: within 0.3 %, a second agreement with an independent count. And memory per validator is 277 MB at the median and 357 MB at most. The time to make a block was between 2.0 and 2.4 s at the median of each step, with 25 validators sharing 32 busy CPUs; that says nothing about 25 machines. The steps of `default-25` itself (twenty senders, the 60-minute long run) have not run in any mode. The result is committed as `2026-12-04-local-25-smoke.result.json`; like the positive control, it was made by this change's code before its last commit, so its `build.commit_dirty` is true; the node binary is the sample's, built from `a1ceaabb5`.

## 12. Open items

- O1. The first MACHINES run, at 6 validators, to shake out what unit tests cannot: SSH timing, clocks, a returning forward. It needs rented machines and the owner's word.
- O2. The spread between two runs of one commit, in each mode, so that the 10 % tolerance of `compare` and the 20 % limit of C6 rest on a measurement.
- O3. The separate signer service per validator, so the signing path is the live one.
- O4. The four stubbed types, after R6 of Network Benchmark v1; then the mixed load L5.
- O5. The worst cases W1 to W5 and W7, the loads L2 to L4, bytes sent (M5) and the wallet proxy path.
- O6. The NAVCoin proof on the `sp1-groth16` profile with proofs made before the run.
- O7. Where result files are kept so a KPI view can read every run; the sample is in `benchmarks/performance-simulator/samples/`.
- O8. The clock offset between machines: MACHINES mode records what each machine reports, and does not yet refuse M2 above 50 ms as Network Benchmark v1 Section 5.3 asks.
- O9. The live chain's state in the long run: a step that first builds the fast-payment records the live slowdown came from (#506), so that C6 tests the cause that was measured. It needs the fast payment sender (O4).

## 13. How to check this document

- The commands of Section 9 run from a checkout: `scripts/performance-simulation templates` lists the six templates and the five stubs.
- `PYTHONPATH=python python3 -m pytest python/tests/test_performance_simulator.py` runs the tests of Section 10.
- The numbers of Section 11 are in the committed result file it names; `scripts/performance-simulation summary <that file>` prints them.
- `scripts/performance-simulation run --template local-6 --build` repeats the run. It was run on one machine only (Linux 6.8, 32 CPUs, Python 3.12); it needs Linux, because the sampler reads `/proc`.
