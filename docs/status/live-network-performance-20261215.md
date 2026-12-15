# Live network performance

15 December 2026 · Testnet-1 · Six validators · `pq-testnet-1-r11` · `4a05d74e6`

**All six validators answered at height 7,119 at 05:42:59 UTC.** Both read replicas were level with them. The [release handoff, section 6B](../handoffs/2026-12-15___antigravity__r10_rollout_solbridge_r11_tih_multimodel_and_0730_cet_overnight_plan.md) reports matching state roots across all eight machines. It gives no block IDs for that check.

| Measure | Observation | Current target | Result |
| --- | ---: | ---: | --- |
| Validators answering | 6 of 6 (100%) | At least 5 | Pass |
| Difference between highest and lowest validator | 0 blocks | At most 2 | Pass |
| Lag on both read replicas | 0 blocks | At most 2 | Pass |
| Time per height from two observations | About 63.7 s | — | Estimate |
| Empty proposer round, median / p90 | Unmeasured | ≤ 3.0 s / ≤ 3.5 s | Open |

The chain advanced from 7,015 at 03:52:38 UTC to 7,119 at 05:42:59 UTC. Dividing 6,621 seconds by 104 heights gives a rough average that includes idle time. These two observations cannot tell us how long voting took, how many blocks were empty or whether any contained payments.

`benchmarks/live-network/baseline-20261215.jsonl` records those published observations as historical aggregates. The reader has only been tested offline. There are no individual round, block interval, local application, view change, timeout or block size samples in this baseline. It gives no continuous uptime, payment confirmation time, CPU cost or 25-validator result. No payment was sent for this benchmark.

## Collect a fresh sample

Run `python3 benchmarks/live-network/test_run.py` for the offline fixture. For an authorized read, supply a private JSON inventory outside the checkout. Its `validators` array has one object per validator with `ssh` (user and destination), `port` (integer local RPC port) and `data_dir` (absolute path). Optional `replicas` entries need only `ssh` and `port`. Use known SSH hosts and a read-only account. Supply the actual release, commit, start time and topology for the run.

```sh
benchmarks/live-network/run --inventory "$INVENTORY" --identity "$IDENTITY" \
  --since 2026-12-15T03:52:00Z --release pq-testnet-1-r11 \
  --commit 4a05d74e6 --profile live-wan-6v-3c > observation.jsonl
```

The reader visits one machine at a time. A status sample records the start of each read. A height spread can include progress during the scan. The reader compares block IDs and state roots at the lowest responding tip and uses each replica's reported lag. Each JSON line includes a UTC window, summary and filtered samples indexed by inventory position.

Proposer events come from `validator-loop/events.jsonl` under the data directory. The window ends just before the first status read. The empty-round score uses only zero-transaction blocks. The wider distributions include every observed block, including reproposals with unknown transaction counts. Intervals use increasing timestamps at consecutive heights and depend on clock agreement between proposers. The reader counts distinct height and view pairs for view changes and timeout votes. It uses the ordinary median and nearest-rank upper percentiles.

For optional growth sampling, set `block_byte_account` on the first validator to an already installed, verified read-only `scripts/block-byte-account` path. The reader samples at most ten evenly spaced records and scales their mean size by the observed height rate. The estimate excludes separate transaction batches, indexes and file overhead. A single append-log size cannot supply a per-block distribution.

For 25 validators, change the inventory and topology profile. The reader leaves six-validator timing targets and the six-validator round ID off that run.
