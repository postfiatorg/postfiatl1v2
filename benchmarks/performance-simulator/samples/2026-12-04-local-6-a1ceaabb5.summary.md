# Performance simulation 20261204T181037Z-local-6-a1ceaabb5

**LOCAL run: 6 validators as processes on one machine. Not the 25-machine baseline; compare only with local runs on the same machine.**

- Result: **PASS**
- Counted: no (rehearsal: a LOCAL run never counts: every validator shares one machine and loopback)
- Build: commit `a1ceaabb53782af592a9d24a616a862745078cf1`; node binary sha256 `94ea8a757ca88aca91b659157a8e53eed12840dd33dd7c6738a18f96c7be9058`
- Template: `local-6`; validators: 6; mode: local; signatures: ML-DSA-65
- Client machine: AMD EPYC Processor, 32 CPUs, 125,778 MB; load average at start [9.03, 10.93, 11.77], at end [25.33, 18.94, 16.87]
- From 2026-12-04T18:10:37Z to 2026-12-04T18:28:51Z (1,094.8 s)

## Steps

Times are median / 95th / 99th percentile / maximum, by nearest rank.

| Step | Type | Senders | Confirmed of sent | Time to confirm (M1) | Time until final (M2) | Per second (M8) | Blocks | Gap between blocks | Time to make a block | Block record, median bytes |
| --- | --- | ---: | ---: | --- | --- | ---: | ---: | --- | --- | ---: |
| transfer-L0 | T1 transfer | 1 | 50 of 50 | 1.334 / 1.682 / 2.091 / 2.091 s | 1.09 / 1.497 / 1.965 / 1.965 s | 0.749 | 50 | 1.33 / 1.519 / 2.18 / 2.18 s | 0.734 / 0.837 / 1.599 / 1.599 s | 165,774 |
| transfer-L1 | T1 transfer | 20 | 400 of 400 | 3.187 / 7.968 / 11.75 / 13.543 s | 2.932 / 7.148 / 11.53 / 13.231 s | 5.074 | 46 | 1.515 / 2.316 / 8.759 / 8.759 s | 1.179 / 1.763 / 2.016 / 2.016 s | 166,666 |
| swap-L0 | T3 order_book_swap | 1 | 30 of 30 | 1.351 / 1.632 / 1.876 / 1.876 s | 1.122 / 1.405 / 1.428 / 1.428 s | 0.736 | 30 | 1.348 / 1.631 / 1.653 / 1.653 s | 0.702 / 0.92 / 0.983 / 0.983 s | 165,801 |
| swap-L1 | T3 order_book_swap | 10 | 200 of 200 | 2.908 / 5.518 / 8.154 / 8.47 s | 2.549 / 4.366 / 6.951 / 7.364 s | 2.993 | 47 | 1.379 / 1.924 / 1.973 / 1.973 s | 1.085 / 1.544 / 1.689 / 1.689 s | 166,098 |
| nav-L0 | T5 nav_reserve_submit | 1 | 10 of 10 | 1.405 / 2.05 / 2.05 / 2.05 s | 1.165 / 1.247 / 1.247 / 1.247 s | 0.689 | 10 | 1.404 / 1.97 / 1.97 / 1.97 s | 0.767 / 0.832 / 0.832 / 0.832 s | 165,801 |
| long-run | T1 transfer | 4 | 1133 of 1133 | 2.344 / 3.686 / 4.761 / 6.63 s | 1.988 / 2.826 / 3.909 / 6.497 s | 1.642 | 602 | 1.113 / 1.487 / 1.918 / 2.308 s | 0.836 / 1.125 / 1.602 / 1.886 s | 165,900 |

## Transaction types

| Id | Type | State | Note |
| --- | --- | --- | --- |
| T1 | transfer | measured | each sender pays one address of its own, created by its first transfer |
| T3 | order_book_swap | measured | two issued assets with trust lines; one fill per transaction |
| T5 | nav_reserve_submit | measured | ledger-transparent profile: the chain checks the reserve accounts' balances, not an SP1 proof; the proof check and the proving time are not in these numbers |
| T2 | fast_payment | stubbed | needs an active fast payment recovery committee, which only a governance batch sets up; on a chain whose validators run the block loop, the loop proposes transparent batches only (network-benchmark-v1, Section 4.2), so the committee cannot be created |
| T4 | governance | stubbed | a governance batch has no RPC and is carried by a certified round with `--batch-kind governance`; on a chain whose validators run the block loop, the loop proposes transparent batches only (network-benchmark-v1, Section 4.2), and a hand-started round collides with the loop |
| T6 | solana_bridge_in | stubbed | each credit needs a real deposit in a Solana vault and an SP1 Groth16 proof made on a GPU prover (186 s each), checked against a route that a governance batch activates |
| T6 | solana_bridge_out | stubbed | the burn needs an active Solana route and a credited balance; the route is activated by governance; on a chain whose validators run the block loop, the loop proposes transparent batches only (network-benchmark-v1, Section 4.2) |
| T7 | private_payment | stubbed | while the block loop runs, the RPC refuses `private_action_submit` and `shield_batch_finality`, and the loop proposes no shielded batch |

## Validators

Memory per validator (both services, peak of the samples): median 306 MB, largest 319.9 MB.

| Validator | Memory peak, node MB | Memory peak, RPC MB | Threads peak, node | CPU s per block, node | Data folder growth per block, KB |
| --- | ---: | ---: | ---: | ---: | ---: |
| validator-0 | 271.2 | 52.2 | 27 | 0.242 | 722.14 |
| validator-1 | 273.1 | 55 | 23 | 0.238 | 724.48 |
| validator-2 | 272 | 54.1 | 22 | 0.239 | 723.99 |
| validator-3 | 266 | 50.7 | 24 | 0.24 | 726.12 |
| validator-4 | 276.9 | 45.4 | 25 | 0.242 | 725.42 |
| validator-5 | 274.3 | 41.6 | 22 | 0.243 | 728.05 |

## Long run

- Time to make a block: 602 blocks; first quarter median 895 ms, last quarter 836 ms, change -6.59 %; slope -0.11 ms per block; verdict `holds`
- Apply time: 602 blocks; first quarter median 78.72 ms, last quarter 80.43 ms, change 2.17 %; slope 0.008 ms per block; verdict `holds`
- Gap between blocks: 601 blocks; first quarter median 1,188 ms, last quarter 1,096 ms, change -7.74 %; slope -0.132 ms per block; verdict `holds`
- Verdict (on the time to make a block, limit 20 %): **holds**

## Checks

| Id | Rule | Pass |
| --- | --- | --- |
| C1 | no stop | yes |
| C2 | nothing lost, nothing twice | yes |
| C3 | one state | yes |
| C4 | no crash | yes |
| C5 | every step confirmed transactions | yes |
| C6 | the per-block time does not rise over the long run | yes |
| C7 | swap-L0: every confirmed offer crossed the resting offer | yes |
| C7 | swap-L1: every confirmed offer crossed the resting offer | yes |
| I1 | informative: failed proposals and view changes (not a pass mark) | yes |

## Proposed budgets (not gating)

| Id | Budget | Measured | Holds | Note |
| --- | --- | --- | --- | --- |
| B1 | a transfer confirms within 6 s at the 95th percentile, under L1 | 7.968 s | no | measured straight at the validator RPC, not through the wallet proxy |
| B2 | time to make a block under 1.5 s at the 95th percentile | 1.763 s | no |  |
| B3 | a block with one transfer under 250 KB (set for the new formats) | 165,774 bytes | yes | today's formats; the validators here keep the quorum's votes, not every vote |
| B4 | a validator sends under 350 GB a month at one block every 3 s | not measured  | not measured | bytes sent (M5) are not measured by version 1 of the simulator |

## Settings changed from the node's defaults

- `rpc_submit_per_peer` = 1000000 (default: 16): R4 of network-benchmark-v1: at the default the load is refused at the RPC, not measured
- `rpc_submit_total` = 1000000 (default: 64): R4 of network-benchmark-v1: at the default the load is refused at the RPC, not measured
- `signer` = --unsafe-devnet-file-signer with one shared key file (default: a separate signer service per validator (--finality-signer-socket)): version 1 of the simulator starts no signer service; the signing work is done in the validator process
- `storage activation` = block 1 on the JSON files, the transactional (redb) store from block 2 (default: a live validator's store is transactional throughout): a new chain made by `init-consensus-v2` starts on the JSON files; the run rebuilds each validator's store after block 1
- `rpc max-requests` = 1000000 (default: 100 (100000 in the example unit)): the RPC service must outlive the run; it stops after this many requests

## Not measured

- M5 data sent: needs per-peer packet counters on each validator; on one machine every byte crosses loopback
- M7 vote spread: the proposer's round files are pruned by the loop and are not copied by version 1
- M11 recovery and worst cases W1 to W5 and W7: version 1 switches no validator off; the long run (W6) is the one worst case it runs
- the wallet proxy's part of M1: senders talk straight to a validator's RPC; no wallet proxy is started
- loads L2 to L5: the templates run L0, L1 and the long run
