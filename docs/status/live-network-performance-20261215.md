# Live network performance

15 December 2026 · Testnet-1 · Six validators · `pq-testnet-1-r11` · `4a05d74e6` · All times UTC

**All six validators agreed on the block ID and state root at height 7,399.** The sequential status check ran from 10:38:48.614 to 10:39:26.086. Six replies and a spread of zero blocks met the targets of at least five replies and at most two blocks apart.

**Empty rounds met both timing targets** with 382 samples, above the minimum of 100. The log window ran from the [end of the r11 rollout](../handoffs/2026-12-15___antigravity__r10_rollout_solbridge_r11_tih_multimodel_and_0730_cet_overnight_plan.md) at 03:52:38 until the first status read at 10:38:48.614.

| Measure (samples) | Median | p90 | p99 | Maximum | Target median / p90 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Empty round (382) | 1.8615 s | 2.604 s | 3.553 s | 5.584 s | ≤ 3.0 s / ≤ 3.5 s |
| Local apply (382) | 108.59 ms | 141.20 ms | 166.81 ms | 210.05 ms | — |
| Between blocks (379) | 63.470 s | 64.378 s | 66.734 s | 107.395 s | — |

The proposer's `round_ms` includes proposing the block, collecting votes and applying the result locally. The `local_apply_ms` timer measures that last step within the round. With no pending work, `--heartbeat-ms 60000` makes the validator wait a minute before proposing an empty block. The 63.47-second median between blocks includes that wait.

From heights 7,016 through 7,399, validators 0–5 logged 63, 64, 64, 64, 63 and 64 proposer `block` events respectively. Each observed height appeared once. Heights 7,020 and 7,072 had no timing record. The validator loops started with those blocks already applied. All 382 recorded blocks were empty and in the first view. The six logs showed **zero view changes and zero timeout votes**.

Timestamps increased in height order and no validator reported a clock warning. This checks ordering only. Intervals use adjacent heights and skip both gaps. The reader uses the ordinary median and nearest-rank p90 and p99.

**Unmeasured.** Neither replica had a confirmed endpoint for this read. No verified byte tool was available and the active database combines blocks, state and indexes, so its size cannot give bytes per block or per day. This snapshot does not measure continuous uptime, payment confirmation or performance with 25 validators. No payment was sent.

## Reproduce the read

`benchmarks/live-network/baseline-20261215.jsonl` contains the status and timing records with samples indexed by inventory position. Run `python3 benchmarks/live-network/test_run.py` for offline tests.

For an authorized scan, pipe a private JSON inventory to stdin. Each entry in `validators` needs `ssh` (user and destination), `port` (local RPC port) and `data_dir` (absolute path). Optional `replicas` entries need only `ssh` and `port`. Use known SSH hosts and read-only access. Set the start time, release and revision for the deployment. Supply the profile and row names expected by the system that loads the records. The example uses the targets from this run.

```sh
benchmarks/live-network/run --inventory - --identity "$IDENTITY" \
  --since 2026-12-15T03:52:38Z --release pq-testnet-1-r11 \
  --commit 4a05d74e6 --profile "$PROFILE" \
  --validators-id "$VALIDATORS_ID" --rounds-id "$ROUNDS_ID" \
  --replica-lag-id "$REPLICA_LAG_ID" --round-targets-ms 3000,3500 \
  --min-validators-up 5 --max-height-skew 2 > observation.jsonl
```

The default row names are `validators-online`, `empty-round-time` and `replica-lag`. The profile defaults to `six-validators` for six validators and uses the count otherwise, for example `25-validators`. Omit target options to record measurements without judging them. Use `--max-replica-lag` to set a limit in blocks when reading replicas.

The reader visits one machine at a time and compares the lowest responding tip across validators. Only zero-transaction rounds count toward the target. Other distributions include all observed proposer blocks. The reader reports both raw event counts and distinct height/view pairs for view changes and timeout votes.

For a compatible file-based store, `block_byte_account` on the first validator can name an installed, verified read-only `scripts/block-byte-account`. It samples up to ten records and estimates daily growth at the observed block rate, excluding batches, indexes and file overhead. For 25 validators, change the inventory and use the names and targets for that deployment.
