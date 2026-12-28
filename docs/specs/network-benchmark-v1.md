# Network Benchmark v1

**Status:** a plan. No benchmark has run under it yet. It defines what the benchmark measures, for which transaction types, at which validator counts, on which machines, under which loads and worst cases, what passes, the record every run leaves, and the repairs that must be in before a number counts. Every number in Section 2 comes from earlier runs and is the baseline the benchmark is compared with, not one of its results. The budgets of Section 8 are the proposals of the Network P0s page and wait for the owner's decision.
**Scored** on 4 December 2026 by the Text Improvement Harness at commit `91efe096c`: screen 86, then the full run 87.87/100 (Claude Fable 5.1 86.60, GPT-6 Astra Pro 87.60, GLM 5.3 89.40). The score checks the writing, not the design. Changed after the score and not scored again: Section 2 adds the runs of 4 December at 16, 25 and 35 (Section 2.1); Sections 1.1, 5.2, 10, 11 and 14, R1, R10 and B1 give the state those runs leave.
**Version scope:** `postfiatl1v2` `main` at `b55e4f0a2`. Every cited file, line, constant and command is read at that commit unless the text names a pull request or a branch.
**Component:** networking and consensus. Every component that sends one of the transaction types of Section 4 is measured, not changed.
**Answers:** the item "The plan is written: what is measured, on which machines, at which sizes, and what passes" in section 4 of the [Network P0s page](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/big_milestone/pillars/12-network-p0s.md) (branch `superstructure/manifests`), and the plan half of its STEP 2. The section 2 item "Measure time to confirm at the median, 95th and 99th percentile on separate machines, for a transfer, a fast payment and a swap" is part of this plan. The validator set size is specified apart, in [Validator Set Size v1](validator-set-size-v1.md).
**Asked for:** on 3 December 2026 the owner asked for a description of the network with benchmarks at 25 validators (speed, finality, block size and the worst case) for every main transaction type, taken after the needed repairs, with a record of each run and the code that repeats it.

## 1. What this plan does, and its limits

The plan has one main size, 25 validators, and a curve of 6, 12, 16 and 35 around it. At 25 each transaction type of Section 4 runs under the loads Section 4.4 gives it; the worst cases of Section 7 run with the transfer, the proposer-off case W1 also runs under the steady load of each type that has one, and the full-block case W4 also runs with Orchard payments. On the curve, the transfer alone is measured, so the cost of each added validator can be read off. Every run leaves the record of Section 9, made by one command, so that a later run on a later commit is compared number by number.

A number counts only when the repairs of Section 10 that come before it are merged. Before that, a run is a rehearsal: its numbers are recorded and labelled as such.

### 1.1 Limits, stated first

- **No number here is a benchmark result.** Section 2 quotes runs of 2 and 3 December 2026 on `main` at `8564eb18d` and on the branch of #492, and runs of 4 December on #492 at `076cf7ab1`. They used a test toolkit that is not in this repository and two settings changed from the defaults (Section 2.2).
- **Two editions.** Edition 1 is the baseline on today's formats: ML-DSA-65 signatures and today's vote format. Edition 2 repeats the same plan on the formats of the new chain: ML-DSA-87 and the compact vote format of `consensus-compact-vote-v1.md` (#490), once they are wired into validators. The owner decided on 2 December that signatures come first and that every number is measured again after they land. Edition 1 can run for the transfer once the repairs R1 to R5 of Section 10 are merged; edition 2 waits for the signature work.
- **The toolkit sends one type of seven: the transfer.** Four of the others cannot reach a chain whose validators run the block loop (Section 4.2). Section 4 says what each type needs, and that decides how long the benchmark takes (Section 11).
- **The chain's time and the outside world's time are kept apart.** Solana's own confirmation, the proving time of a NAV proof and the client's time to build an Orchard proof are measured and reported beside the chain's numbers, never inside them.
- **Shared cloud machines vary.** Every run records each machine's CPU model and class (Section 5), and a comparison between two runs is made only on the same list of machines.
- **The budgets are proposals.** Section 8 copies the Network P0s page's proposals. The owner sets the real figures.

## 2. What exists today: the baseline

All runs below, except the rows from #356 (one machine), put one validator on each machine, with its separate signer, `transport-validator-node` with `main`'s defaults, and a heartbeat from block 1. The client (the load driver and `main`'s wallet proxy) ran on its own machine in London. "One transfer at a time" is one sender that sends the next transfer only after the last one is confirmed. "20 senders" is twenty such senders at once, about 1,000 transfers in all. Times are from the client's submit to its confirmation. Sources: the handoffs of [2 December](../handoffs/2026-12-02___dravlic__one_validator_off_on_six_machines_and_the_overnight_changes_checked.md) and [3 December](../handoffs/2026-12-03___dravlic__sixteen_validators_stop_on_separate_machines_the_compact_vote_and_the_read_summary.md), the [run comment on #492](https://github.com/postfiatorg/postfiatl1v2/pull/492#issuecomment-7378747292) of 3 December for every figure marked #492, and issue [#356](https://github.com/postfiatorg/postfiatl1v2/issues/356). Figures marked † come from the run record of 3 December, which is kept with the raw records and is not published.

| Measure | 6 validators | 16 validators | 25 validators |
| --- | --- | --- | --- |
| Keeps running, `main` `8564eb18d` | yes: 227 blocks in 30 minutes | no: stopped in 4 runs of 4, within 2 to 4 minutes | no: about 16 blocks after each restart |
| Keeps running, #492 at `38a52f099` | (not run) | yes: 211 blocks, no stop | yes: 179 blocks, no stop |
| One transfer at a time, median / 95th percentile | 3.77 s (`main`) | 4.70 / 5.97 s (#492) | 5.02 / 7.16 s (#492) |
| 20 senders through the proxy, median / 95th / 99th | 6.60 / 11.42 / 90.06 s (`main`, 1,011 transfers; the 99th percentile includes one 4-minute stall of the RPC reads that R2 repairs, and is 24.77 s over the 953 transfers after the restart that ended it†) | 7.84 / 10.59 / 12.52 s (#492) | 8.15 / 11.52 / 12.87 s (#492) |
| The validators' own round, median (`main`) | 2.17 s (199 blocks) | 2.83 s (14 blocks) | 3.15 s (15 blocks) |
| Stored record of a block with one transfer (`main`) | 165,424 bytes (5 votes per set) | 346,356 (11 per set) | 527,194 (17 per set) |
| Proposer CPU per block under 20 senders, median (`main`, 2 or 3 vCPU) | 0.97 s | 1.61 s | 2.40 s |
| Time to make a block, median / 95th, separate machines (`main`)† | 1.89 / 2.37 s (20 senders) | 1.98 / 2.19 s (one sender) | 2.13 / 3.15 s (one sender) |
| Time to make a block, median / 95th, one 16-CPU machine (#356) | 0.44 / 0.58 s | 0.86 / 1.29 s | 1.40 / 2.05 s |
| CPU of proposing, on top of what every validator spends per block, one 16-CPU machine (#356) | 0.40 s (on top of 0.17 s) | 1.39 s (on top of 0.39 s) | 2.62 s (on top of 0.56 s) |

Worst cases measured so far, all at 6 validators on `main` (2 December): with the next proposer switched off, the chain made its next block at view 1 after 32 to 33 s in 10 runs of 10, and the client through the proxy waited 85 to 96 s in 4 of them. With two validators off the chain stops, loses nothing and makes its first block 30 s after one returns. One sender that sent 50 transfers at once had 1 finalised and 49 refused.

### 2.1 4 December: 16, 25 and 35 on the same machines

On 4 December the transfer ran at 16, 25 and 35 validators with #492 at `076cf7ab1`, on 35 rented machines of 2 vCPUs each at two hosting companies (31 with shared, 4 with dedicated CPUs), sizes 16 and 25 on the first machines of the same list, chosen to keep its mix. Each size ran once, 14 to 18 minutes, with the same load: one sender for 240 s, then 20 senders up to 1,000 transfers or 600 s. Percentiles are by the nearest rank. The full table is Section 2.1 of [Validator Set Size v1](validator-set-size-v1.md); its source is the run record of 4 December, which is not published.

| Measure | 16 | 25 | 35 |
| --- | --- | --- | --- |
| Blocks made; failed proposals; view changes | 202; 0; 0 | 185; 0; 0 | 168; 0; 0 |
| One transfer at a time, median / 95th | 3.31 / 4.78 s | 4.22 / 6.87 s | 4.95 / 6.96 s |
| 20 senders, median / 95th / 99th | 6.14 / 8.54 / 10.45 s | 7.29 / 10.71 / 12.00 s | 9.63 / 12.68 / 14.24 s |
| Round per block at the proposer, 20 senders, median / 95th | 2.12 / 2.99 s | 2.77 / 3.77 s | 3.89 / 4.97 s |
| Stored record of a block with one transfer | 346,547 bytes | 527,559 bytes | 738,617 bytes |
| Bytes the whole network sends per one-transfer block | 11.9 MB | 26.4 MB | 49.8 MB |

The two days differ in binary, machines and places, so their numbers are compared only within one day.

Nothing has been measured above 35 validators, at 12 on separate machines, with full blocks, for a validator returning after time off, or for any transaction type other than the transfer.

### 2.2 How these runs differ from a counted run

- **Two settings were changed from the staged defaults.** `rpc-serve` takes 16 transfers a minute from one peer and 64 in total (`DEFAULT_RPC_MEMPOOL_SUBMIT_PER_PEER` and `DEFAULT_RPC_MEMPOOL_SUBMIT_TOTAL`, `crates/node/src/main_parts/cli_dispatch.rs:340-341`), and a wallet proxy is one peer for each validator; the runs raised both to 1,000,000. The proxy's FastPay route warm-up and its upstream keep-alive (`FASTPAY_ROUTE_WARMUP_ENABLED` and `ENABLE_UPSTREAM_KEEPALIVE`, `wallet-proxy/server.js:774, 784`) were switched off: on `main` the route refresh holds each validator's store and, without R2, stalls the chain. With both on, the proxy confirmed 18 transfers and failed 74 in 4.5 minutes at 6 validators; with #491 and the same settings, 221 and 10.
- **Two ways of computing a percentile were used.** The #492 figures were recomputed from the raw records; the run's own table† gives 4.68 / 6.14 s at 16 for the same 72 transfers. Section 9 fixes one method.
- **At 16 and 25, the rows marked `main`** come from the few minutes the chain ran before a stop.
- **The runs of 4 December** used the same two changed settings and the same wallet proxy; its global cap of 16 transfers in flight was met 2,225, 2,947 and 3,908 times at 16, 25 and 35, and those transfers were retried.

## 3. What is measured

Every measure is taken for every run. "Final" has one meaning in this plan: the block that holds the transaction has its precommit certificate, the only commit boundary of consensus v2 (`durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary`, `crates/ordering_fast/src/consensus_v2/tests.rs`).

| # | Measure | Definition | Where it is read | Reported as |
| --- | --- | --- | --- | --- |
| M1 | Time to confirm | From the client's first try to submit to the answer that says the transaction is in a final block, as the client sees it. Refusals that the client retries are inside the time | the driver's record of each transaction (Section 9) | median, 95th and 99th percentile, maximum |
| M2 | Time until final | From the client's first try to the proposer's `block` event of the block that holds the transaction. M1 minus M2 is the time the answer needs to reach the client | the driver's record and the proposer's event log, joined by height; the clocks of Section 5.3 | median, 95th and 99th percentile, maximum |
| M3 | Round and time to make a block | Round: the gap between two consecutive blocks under load. Time to make a block: from the proposal to the finished certificates, from the loop's phase timings | the event log of each validator | median, 95th and 99th percentile |
| M4 | Block size | The stored record of a block, counted part by part with `scripts/block-byte-account` (added by #490); the batch beside it; the frame of the certified send that carries both | one block per load step, kept with the run | bytes |
| M5 | Data sent | Bytes sent per block by each validator and by the whole network | per-peer packet counters on each validator | bytes per block; per validator per month at one block every 3 s |
| M6 | CPU per block | CPU seconds of the transport, RPC and signer services per block, for the proposer and for the others | the services' control-group counters, sampled every 0.5 s | median and 95th percentile |
| M7 | Vote spread | From the first to the last prepare vote that reaches the proposer in a block | the proposer's round files, copied by the run before the loop prunes them | median and 95th percentile |
| M8 | Throughput | Transactions confirmed per second at a load; and the highest arrival rate at which M1 stays within budget (load L3) | the driver's record | per second |
| M9 | Refusals and losses | Every refusal and failure by its code; transactions lost (submitted, never confirmed, never refused) and transactions confirmed twice | the driver's record and a scan of the chain at the end | counts |
| M10 | Resources | Memory peak per service, threads per process, open connections, and the growth of each validator's data directory per block | samples every 5 s on each validator (samples every 60 s on 3 December missed short-lived threads) | peaks and growth per block |
| M11 | Recovery | For W1: time from the proposer going off to the next block, and the client's longest wait. For W3: time from a validator's return to its first vote in a final block | the event logs and the driver's record | seconds |

M1 and M2 start and end as written above for every type whose submit is one RPC call: T1, T3 as an offer, T5, T6 and T7 (Section 4). T2 and FastSwap are final when their certificate is applied, outside any block: M1 and M2 both run from the first signing request to the applied certificate, and the block that later anchors the effects is reported apart. T4 has no client: M2 runs from queuing the assembled governance batch to the block that carries it being final, the activation height that follows is reported apart, and M1 is not defined. For T6 out, M1 and M2 end with the burn's block; the payout on Solana is reported apart.

## 4. Transaction types

### 4.1 The seven types, and what can be sent today

The owner named four types: consensus changes, NAVCoin proofs, the Solana bridge in and out, and Orchard payments. The Network P0s page names three more: the transfer, the fast payment and the swap. "Sent today" means the test toolkit used on 2 and 3 December can send the type under load to a test chain; it sends one type, the transfer.

| # | Type | What it is in the code | How a client sends it | Outside the chain | Sent today |
| --- | --- | --- | --- | --- | --- |
| T1 | Transfer | `execute_transfer` (`crates/execution/src/entrypoints.rs:175`) | `transfer_fee_quote`, then `mempool_submit_signed_transfer_finality` | nothing | yes |
| T2 | Fast payment | an owned-object payment outside blocks: validators sign the order (`owned_sign_v3`), the certificate is applied (`owned_apply_v3`), the effects are anchored in a later block | `send_fastpay` (`python/postfiat_rpc/wallet.py:1491`); funding through `mempool_submit_fastlane_primary_finality` | nothing, but the chain needs an active fast payment recovery committee, which a governance batch sets up (`fastpay_recovery_bootstraps`, `crates/types/src/shielded_bridge_governance.rs:2650`) | no |
| T3 | Swap | three readings (decision D6): an order-book offer, `offer_create`, executed by `execute_offer_transaction` (`entrypoints.rs:2263`); a FastSwap, a two-owner swap outside blocks (`fastswap_*` methods); the wallet's swap screen, the NAVCoin primary market | offer: `offer_fee_quote`, then `mempool_submit_signed_offer_transaction_finality`; FastSwap: `fastswap_preview`, `prepare`, `commit`, `apply` | offer: two issued assets and trust lines; FastSwap: a committee set up by governance (`fastswap_bootstraps`, `shielded_bridge_governance.rs:2648`) | no |
| T4 | Consensus changes | a governance batch (`GovernanceActionBatch`, `shielded_bridge_governance.rs:2637-2658`): parameter amendments and validator registry updates (decision D4) | no RPC: authorisations signed by the validators, the batch assembled (`governance-amendment-assemble`, `validator-registry-update-assemble`) and carried by a certified round with `--batch-kind governance` | nothing | no |
| T5 | NAVCoin proofs | the asset operation `nav_reserve_submit`; the chain checks an SP1 Groth16 proof for the `sp1-groth16` profile | the signed asset path: `asset_fee_quote`, then `mempool_submit_signed_asset_transaction_finality` | a GPU prover: one NAV proof took 18 minutes (`docs/navcoins/navcoin-create-and-swap-spec.md:689`); each asset and epoch takes exactly one proof, so every submit needs a new one | no |
| T6 | Solana bridge in and out | in: the asset operation `solana_bridge_proof_v1`, an SP1 Groth16 proof checked against an active Solana route; out: `vault_bridge_burn_to_redeem`, settled later on Solana and recorded by a governance amendment | the signed asset path, as T5 | a Solana vault, a real deposit for each credit, and a GPU prover (186 s per proof, `docs/specs/pfusdc-solana-alpenglow-ingress-spec.md:44`); the route itself is activated by governance | no |
| T7 | Orchard payments | a shielded action in a shielded batch (`orchard_action_v1` and the `asset_orchard_*` actions, `shielded_bridge_governance.rs:698-729`) | `private_action_submit` or `shield_batch_finality` | a Halo2 proof made by the wallet (an Asset-Orchard swap proof took 5.780 s on a 32-vCPU host, `docs/whitepaper.md:263`; a plain spend is not measured in the docs) | no |

### 4.2 Four types cannot reach a chain that runs the block loop

Since #374 a validator can make blocks with its own block loop, and the runs of 2 and 3 December used it, as `main`'s staged units do. The loop proposes transparent batches only: `propose` builds every new batch with `create_mempool_batch_with_max_bytes_retaining_pending` and names it `"transparent"` (`crates/node/src/validator_loop.rs:2391-2410`), and the file never names a governance or a shielded batch. While the loop runs, the RPC refuses `shield_batch_finality` (`validator_loop.rs:2782-2792`) and `private_action_submit` (`crates/node/src/private_action_rpc.rs:159-166`). The runbook for a committee's next epoch says that a hand-started round collides with the loop (`docs/runbooks/fastpay-committee-next-epoch.md:97-99`).

So on a loop chain T4 and T7 cannot be sent at all, and T2, the FastSwap reading of T3, and the route of T6 cannot be set up, because each needs a governance batch first. W7 (a validator added under load) is a governance batch too. Two ways out, and decision D7 is between them:

- **The loop proposes governance and shielded batches** (repair R6). Then every type runs on the same path as the transfer, and numbers can be compared. It is a change to consensus timing and touches the Orchard path.
- **These types run on a chain without the loop**, whose blocks are started by finality submits (`docs/rpc/methods.md:184`). That is a different block path: its numbers cannot be put beside the transfer's on a loop chain.

### 4.3 Telling the types apart in a run

A block's header names its batch kind but not the kinds of the transactions in it (`BlockHeader`, `crates/types/src/core_chain.rs:903-933`), receipts carry no kind, and the loop's `block` event gives only a total. The ordered batch keeps one list per family (`TransactionBatch`, `crates/types/src/transactions_mempool_receipts.rs:5733-5757`) and is read with `batch_archive`. So a run counts the types of each block from `batch_archive`, and the types that do not travel one by one in blocks (T2 and FastSwap) from the driver's own record.

### 4.4 How each type is loaded

| Type | Load at 25 | Note |
| --- | --- | --- |
| T1 | L0, L1, L2, L3, L4 | the curve type |
| T2 | L0, L1, L2 | one owner per sender, each payment spending the change of the last |
| T3 | L0, L1 | |
| T4 | L0, plus one batch under L1 of T1 | rare by nature: the question is whether one goes through under load and what it does to the round, not how many fit |
| T5 | L0 with 10 transactions, each with a proof made before the run for a newer epoch; the chain's checking cost per proof | proving is outside the chain (Section 1.1); a profile without a prover (`ledger-transparent`) measures the chain without the proof check and is reported as such |
| T6 | in: L0 with 10 transactions whose proofs were recorded before the run; out: L0 and L1 of the burn | each credit needs its own deposit and proof, so the inbound leg cannot be loaded like a transfer |
| T7 | L0, L1, L4 with actions proven before the run | the largest transactions; the full-block case |

L0 is 50 transactions unless a row says otherwise. This table is the only list of which loads each type runs.

Shares of the mixed load L5 (proposal, open item O1): T1 50 %, T2 20 %, T3 15 %, T7 10 %, T5 and T6 together 5 %, and one T4 batch.

## 5. Sizes, machines and places

### 5.1 Sizes

| Size | Why | What runs |
| --- | --- | --- |
| 25 | the size the owner asked for; the Network P0s page measures to 25 "to show the margin" | each type under its loads of Section 4.4; W1 to W7 with the transfer; W1 also under L1 of each type that runs at L1; W4 also with T7 |
| 6 | the live chain's size today | the transfer under L0 and L1, and W1 |
| 12 | the launch minimum of the validator program, on the Network P0s page's list of sizes | the transfer under L0 and L1, and W1 |
| 16 | the size the Network P0s page gates on ("Every budget holds at 16 validators on separate machines") | the transfer under L0 and L1, and W1 |
| 35 | the size the owner asked to compare with 25 | the transfer under L0 and L1, and W1 |

The curve is the transfer at 6, 12, 16, 25 and 35 under L0 and L1, with W1 at each size.

### 5.2 Machines and places

- **One validator per machine**, with its signer and its RPC service on the same machine, as on the live validators. Every validator machine of the curve has 2 vCPUs and 4 GB of memory, the class used on 2 and 3 December (on 3 December a few had 3 vCPUs; the record names each machine's class).
- **The client on its own machine**: the load driver and the wallet proxy. A second client machine is added when the first one's CPU passes 70 % during a run; the run records it.
- **One ordered host list.** Size `n` uses the first `n` lines of the list, so the 6 are inside the 16, the 16 inside the 25 and the 25 inside the 35, as on 3 December. The list spreads the machines over at least 10 places on at least three continents; the 3 December list had 13 places on four continents.
- **One run at 35 on validators with 4 vCPUs**, beside the 2-vCPU curve, shows what more cores change: at 35 the proposer kept 1.19 of its 2 cores busy over its round on 4 December ([Validator Set Size v1](validator-set-size-v1.md), S2).
- **One class of CPU per comparison.** As of 4 December the two hosting accounts used give 32 two-core machines on shared CPUs, so 35 validators and a client (36 machines) need some machines with dedicated CPUs. A dedicated core is faster than a shared one. So when 35 is run on a mix, 25 is run again on the same mix, and only runs on the same mix are compared.
- **The test chain is new for every run**, made from a genesis file the run keeps, with the binary built from the commit under test; the same binary, checked by its SHA-256, on every machine.

### 5.3 Clocks and the network between machines

- Every machine keeps its clock in sync with NTP. The run records each machine's offset at its start and end; a run with an offset above 50 ms is marked, and its M2 is not reported.
- The run records the round-trip time between every pair of machines (on 3 December, 8 to 244 ms between validators at 6†).

## 6. Load

The loads are closed loops (a sender sends its next transaction only when the last one is confirmed or refused) except L3, which sends at a fixed rate whatever comes back. Each sender has its own account and its own token at the proxy. Every load except L4 runs first through the wallet proxy and then straight to one validator's RPC, so the proxy's part of M1 can be told apart from the chain's. Section 4.4 says which loads each type runs.

| # | Load | Shape | What it shows |
| --- | --- | --- | --- |
| L0 | One at a time | 1 sender, 50 transactions | the floor of M1 and M2: a block per transaction, no queue |
| L1 | Steady | 20 senders, 1,000 transactions | the comparison point with 3 December |
| L2 | Large | 50 senders, 5,000 transactions | a 99th percentile that rests on 50 transactions, not 10; the run that later runs on later commits are compared with |
| L3 | Rising rate | open loop at 1, 2, 5, 10, 20 and 50 transactions a second, 3 minutes each, with the transfer; stopped at the first step where M1's 95th percentile passes twice B1 (the proposed 6 s until the owner sets B1; the summary says which) or more than 1 % fail | the throughput limit M8 |
| L4 | Full blocks | 200 senders sending straight to the RPC of every validator, with the RPC's submit limits raised (R4); a signed transfer is about 11 KB (#490, Section 2), so a full batch holds about 180; a step counts when its batch reaches 95 % of `DEFAULT_MAX_BLOCK_BYTES`, 2,000,000 bytes (`crates/node/src/validator_loop.rs:96`); 100 such blocks | M3, M4 and M5 at the largest block the proposer builds; whether the frame of 4,194,304 bytes (`MAX_NODE_TRANSPORT_FRAME_BYTES`, `crates/node/src/lib.rs:312`) holds a full batch with its certificates |
| L5 | Mixed | after each type has run alone: all types at once, in the shares of Section 4.4, 20 senders, 2,000 transactions | what one type does to another's M1 |

## 7. Worst cases

W2, W3 and W5 to W7 run at 25 under L1 with the transfer, and W4 is L4: they test the consensus and the transport, which carry every type the same way. W1 runs at every size of the curve with the transfer, and at 25 also under L1 of each type that runs at L1 (T2, T3, T6 out, T7), because a type's own path from the client, through the proxy or a committee, can react to a missing proposer in its own way. W4 also runs with T7, the largest transactions. Each worst case starts after 5 minutes of steady load and ends 5 minutes after the last change, so the run shows the state before, during and after.

| # | Worst case | What is done | What is measured |
| --- | --- | --- | --- |
| W1 | The proposer off | the validator that proposes the next block is switched off | M11: time to the next block (the view timeout is 30 s, `DEFAULT_VIEW_TIMEOUT_MS`, `crates/node/src/validator_loop.rs:46`); the client's longest wait; M9 |
| W2 | One validator off | the validator farthest from the others, not the next proposer, is switched off for 10 minutes | M1, M3, M7 against the minutes before |
| W3 | A validator returning | the validator of W2 is switched on again | M11: time to its first vote in a final block; bytes it fetches to catch up; M1 and M3 of the others while it catches up |
| W4 | Full blocks | L4 | M3, M4, M5, M6; the largest frame sent |
| W5 | The most validators off | `f` validators off at once, `f = floor((n - 1) / 3)` (`bft_fault_tolerance`, `crates/ordering_fast/src/lib.rs:338`), 8 at 25, then one more for 2 minutes, then all back | blocks continue with `f` off; with `f + 1` off the chain stops and loses nothing; time to the first block after enough return |
| W6 | Long run | L1 for 60 minutes | the slope of M3, of the apply time per block and of M10's data directory growth over the hour |
| W7 | A validator added under load | a validator is added to the set by a registry update while L1 runs (a consensus change, T4; needs R6) | M3 and M1 across the activation height; that every validator applies the new set at the same height |

## 8. What passes

A run passes when every correctness condition holds and every budget the owner has set holds.

**FastPay T2 release gate.** At L0, require 50/50 sends through the wallet proxy with **p50 ≤ 500 ms and p95 ≤ 1,000 ms**. Fail if either limit is exceeded. Flag each send over 1 s as unacceptable and retain its trace. Use nearest ranks 25 and 48. Time from the first parallel `owned_sign_v3` request through the `owned_apply_v3` response with a distinct signed committee quorum (5/6 or 17/25), including retries. Report the Task Node route separately under the same limits. Separate each committee size, route and load. Record the maximum, convergence wait, proxy enqueue, durable quorum and terminal write times. Report block anchoring apart. The [six-validator WAN baseline](fast-lanes-v1.md#4-speed-and-the-receipt-being-timed) measured 563.8 ms median for both rounds, so this median gate is stricter.

### 8.1 Correctness: every run, no exceptions

- **No stop.** While at most `f` validators are off, every gap between two blocks while a transaction is waiting is shorter than the view timeouts of the views it spans plus one round timeout: 30 s for view 0, doubling with each further view (`DEFAULT_VIEW_TIMEOUT_MS`, `crates/node/src/validator_loop.rs:46`), plus 15 s (`DEFAULT_LOOP_ROUND_TIMEOUT_MS`, `:49`).
- **Nothing lost, nothing twice.** Every submitted transaction is confirmed or refused with a code (M9 shows zero lost); none is confirmed twice.
- **One state.** At the end every validator reports the same height and state root.
- **No crash.** No service restarts during the run, except those the worst case does on purpose.

### 8.2 Budgets: proposals that wait for the owner

These are the Network P0s page's proposals, copied as they stand. They are set at 16 validators, the page's gate; the page says the runs at 25 "show the margin and do not gate". This plan reports each budget at every size.

| # | Budget (proposed) | Measure | Measured so far | Holds so far |
| --- | --- | --- | --- | --- |
| B1 | A transfer through the wallet proxy confirms within two block gaps, 6 s, at the 95th percentile, at 16 validators | M1 | at 16, one at a time: 5.97 s (3 December) and 4.78 s (4 December); 20 senders: 10.59 s and 8.54 s (#492) | at L0 yes, at L1 no |
| B2 | Time to make a block under 1.5 s at the 95th percentile, at 16 validators | M3 | at 16, 1.29 s on one machine (#356); 2.19 s on separate machines with one sender, on `main` before a stop† | no, on separate machines |
| B3 | A block with one transfer under 250 KB at 16 validators on the new formats | M4 | at 16, 346,356 bytes on today's formats with 11 votes per set; the compact vote format on ML-DSA-87 gives 307,785 bytes with all 16 votes per set and 215,145 with 11 (#490, Section 8.3) | no on today's formats; the compact format with 11 votes per set would meet it (edition 2) |
| B4 | A validator sends under 350 GB a month at one block every 3 s | M5 | at 16, about 700 GB by the page's arithmetic on today's code | no |
| B5 | The wait before validators skip a proposer that is off, kept until the runs show a shorter value is safe. The setting is 30 s (`DEFAULT_VIEW_TIMEOUT_MS`); the page's "32 s" is the wait measured | M11 | at 6, 32 to 33 s to the next block (2 December) | a setting, not a pass mark |

Two of B1's numbers show why the budget needs a stated load: one transfer at a time meets 6 s at 16, twenty senders do not. This plan proposes that B1 is read under L1.

The other types have no budget yet. Edition 1 measures them; the owner sets their budgets from those numbers.

## 9. The record of a run, and the one command

### 9.1 The record

Every run writes one folder, `runs/<run id>/`, and nothing in it is typed by hand:

| File | What it holds |
| --- | --- |
| `manifest.json` | the commit and the binary's SHA-256; the genesis file and its hash; every flag, environment value and setting that differs from the defaults, each with its reason; the host list (provider, place, CPU model, vCPU count, memory, shared or dedicated); the clock offsets and the round-trip matrix; the load and worst-case steps with their start and end times in UTC |
| `tx.jsonl` | one line per transaction: type, sender, first try, each refusal with its code, submit, confirmation, the height of its block |
| `validators/<name>/` | the event log, the CPU samples, the packet counters per peer, the thread and connection samples, the data directory sizes |
| `blocks/` | one stored block per load step and the output of `scripts/block-byte-account` for it |
| `summary.md` | every measure of Section 3 for every step, made from the files above by the summary command, and the budget table of Section 8 filled in |

- **Percentiles** are by the nearest-rank method, computed only by the summary command: over all confirmed transactions of a step for M1 and M2, refusals included in their time, and over all blocks of a step for M3, M6 and M7.
- **The summary of a counted run is published** as `docs/reports/benchmarks/<date>-<size>-<commit>.md`, with the SHA-256 of the archive of its run folder. The archive is kept outside git (tens of megabytes per size).
- **A rehearsal** (a run before its repairs are merged) is recorded the same way, with `rehearsal` in its manifest and its summary's first line.

### 9.2 The one command

```
scripts/network-benchmark run --profile <profile file> --hosts <host list> --size 25 --commit <commit>
scripts/network-benchmark summary runs/<run id>
scripts/network-benchmark compare runs/<run id> runs/<earlier run id>
```

`run` builds the binary, makes the genesis file, prepares and starts the validators, runs the profile's loads and worst cases in order, fetches every file of Section 9.1, writes the summary and stops the services. The profile names the transaction types, the loads, the worst cases and the settings that differ from the defaults. Hosting credentials come from the environment and never enter the run folder. `compare` puts two summaries side by side, measure by measure.

**This command does not exist yet.** Today the toolkit is a set of scripts with one command per step, kept outside this repository. Bringing it in as this command is repair R5 of Section 10.

## 10. Repairs before a number counts

In order. The transfer's numbers count once R1 to R5 are merged. Every other type's numbers also need its sender (R7); those of T2, T4, T6, T7, FastSwap and W7 also need R6. W3 also needs R8, W5 needs R9, size 35 needs R10, and edition 2 needs R11. Before that, a run is a rehearsal (Section 9.1).

| # | Repair | Why the benchmark needs it | State on 4 December 2026 |
| --- | --- | --- | --- |
| R1 | The transport request slots: a slot is held per request, not per open connection ([#492](https://github.com/postfiatorg/postfiatl1v2/pull/492)) | without it the chain stops at 16 validators and above | draft; the [re-review of its head `076cf7ab1`](https://github.com/postfiatorg/postfiatl1v2/pull/492#issuecomment-7408766128) of 4 December asks for changes; with that head, 16, 25 and 35 ran on machines without a stop (Section 2.1); to be corrected, then merged |
| R2 | The read summary for `rpc-serve`: answers that do not take the store's writer lease ([#491](https://github.com/postfiatorg/postfiatl1v2/pull/491)) | without it the RPC's reads starve the validator and the chain stands for minutes under load (4 to 6 minutes at 6 validators) | draft; read three times; a failing test and a conflict with `main` to close, then merged |
| R3 | The wallet proxy's own queue: one request at a time per validator, and one cap of 16 mutations in flight for all wallets (`wallet-proxy/rpc-routing.js:512-590`, `wallet-proxy/server.js:680-684`) | with the defaults the proxy, not the chain, decides M1's tail: the 95th percentile was 31 to 43 s while the validators' round stayed at 2.0 s | not written; in work |
| R4 | The RPC's submit limits sized for a proxy: 16 a minute per peer and 64 in total, while a proxy is one peer for each validator | at the defaults L1 is refused at the RPC, not measured | open, no pull request; until it is decided every run raises them and records it in its manifest |
| R5 | The benchmark command and its record in this repository (Section 9) | the owner asked for a record of each run and the code that repeats it | not started |
| R6 | The block loop proposes governance and shielded batches (Section 4.2), or decision D7 takes the other path | without it T4 and T7 cannot be sent and T2, T3 as FastSwap, T6 and W7 cannot be set up on a loop chain | not started |
| R7 | A sender for each type the toolkit cannot send: T2 to T7 (Section 4.4) | without it the type is not measured | not started; T3 as an order-book offer and T5 need no change to the chain |
| R8 | The catch-up of a returning validator: a total deadline on the direct catch-up path ([#406](https://github.com/postfiatorg/postfiatl1v2/pull/406)) and a byte budget with a start-up race closed ([#409](https://github.com/postfiatorg/postfiatl1v2/pull/409)) | needed for W3 | drafts; review points of 1 December open |
| R9 | A loop that restarts at view 0 while its signer's round floor is above view 0 cannot help change view (seen once on 3 December after a restart of all validators) | needed for W5's recovery and any step that restarts validators | open; cause not yet traced in the code |
| R10 | 36 machines for the run at 35 | needed for size 35 | done on 4 December: 35 validators and a client on two hosting companies, 4 of them with dedicated CPUs |
| R11 | The new chain's formats: ML-DSA-87 signatures and the compact vote format wired into validators | needed for edition 2 | the compact vote's spec and codec are in #490, not wired; the [signatures spec](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/signatures-multischeme-v1.md) (#480, on branch `superstructure/manifests`) is written and scored |

Faults that show in the numbers but do not block a run, listed so a reader of a summary knows them: one sender's burst is refused by sequence when its transactions arrive out of order (the loads send one transaction per sender at a time); a far validator that misses a block delivery waits 15 s for its peers' acknowledgement (`DEFAULT_LOOP_ROUND_TIMEOUT_MS`, `crates/node/src/validator_loop.rs:49`); fee quotes fail on a validator one block behind and are retried; a validator's data directory grows about five times the block record per block (0.9 MB per block at 6 validators).

## 11. How long it takes

Estimates, from the times of 1 to 3 December: one size on rented machines with its measurements takes 25 to 30 minutes after 20 minutes of set-up; a repair with its failing test first about an hour; a second read up to 25 minutes; GitHub's checks 60 to 90 minutes.

| Step | Needs first | Estimate |
| --- | --- | --- |
| R5, the benchmark command and its record, built from the scripts used on 3 December | nothing | 1 to 2 days |
| T1 on the curve (6, 12, 16, 25 and 35 under L0 and L1, with W1 at each size), and at 25 under L2, L3 and L4 with W2, W4 and W6 | R1 to R5 merged | 1 day of runs |
| One run at 35 on 4-vCPU validators, under L0 and L1 | R1 to R5 merged | about an hour of runs |
| W3 and W5 | R8 and R9 | half a day of runs once they are in |
| T3 as an order-book offer, and T5 with 10 proofs made before the run (18 minutes each on the GPU prover) | R5 | 1 day |
| R6, with its tests and two reads | D7 | 2 to 3 days |
| T2, T4, T6 and T7: senders, set-up and runs; then L5 and W7 | R6 | 2 to 3 days |

So the transfer at 6, 12, 16, 25 and 35 with W1, W2, W4 and W6 can be shown about three working days after R1 to R4 are merged, with T3 and T5 a day later; W3 and W5 follow R8 and R9, whose dates are not known. All seven types take about 7 to 10 working days, most of it in R6 and the four types that wait for it.

## 12. Decisions for the owner

| # | Decision | Our proposal |
| --- | --- | --- |
| D1 | Is this the benchmark asked for: the measures of Section 3, the types of Section 4, 25 with the curve of 6, 12, 16 and 35, the loads and the worst cases | yes; if no answer comes, edition 1 runs as written |
| D2 | The budgets of Section 8.2, and a budget per transaction type | set B1 under L1; set the per-type budgets after edition 1 |
| D3 | Where the gate sits: at 16, as the Network P0s page says, or at 25, the size this benchmark is asked at | report both; gate at 16 until the owner moves it |
| D4 | What "consensus changes" covers (Section 4) | the registry updates that change the validator set, and the governance amendments that change a consensus parameter |
| D5 | For the bridges and NAV proofs, the chain's part alone counts against a budget; the outside parts are reported beside it | yes |
| D6 | Which swap T3 is: the order-book offer, FastSwap, or the wallet's NAVCoin market | the order-book offer in edition 1, because it runs on a loop chain after a small set-up; FastSwap beside the fast payment once R6 is in |
| D7 | How the four types of Section 4.2 are measured: the loop learns to propose governance and shielded batches (R6), or they run on a chain without the loop | R6, so that every type runs on the block path the validators use. Its shielded half changes the Orchard path, so it is agreed with the owner before it is written |

## 13. Open items

- O1. The shares of the mixed load L5 are a proposal; real shares come from the live chain's history once it carries all types.
- O2. Where the archives of run folders are kept (Section 9.1).
- O3. Whether a run on the live chain's own machines is ever wanted: this plan uses rented machines only and never touches the live validators.
- O4. The live slowdown: the long run W6 starts from a new chain, which has no fast payment history. The cause of the live chain's slowdown is studied apart; when it is known, W6 gets a step that builds the same state first.
- O5. Whether the live chain's validators run the block loop since their move to `train-a-r10`: `docs/status/chain-state-current.md` says the earlier release did not. If they do not, governance and Orchard reach the live chain by a path this plan does not measure.

## 14. How to check this plan

- Every constant and line cited is read at `b55e4f0a2`; `git grep -n` on the names in Sections 2.2, 6, 7 and 10 finds them.
- The numbers of Section 2 are in the two handoffs it links, the run comment on #492 and issue #356; the figures marked † are in the run record of 3 December, and those of Section 2.1 in the run record of 4 December. Neither record is published.
- The budgets of Section 8.2 are in the Network P0s page at `9f48fdbc` of the branch `superstructure/manifests`, sections 2, 3 and 4.
