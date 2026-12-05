# Ledger state by key benchmark

The five top-level configuration folders are the tagged controls from commit `0fb798210`. The matching folders in `validated/` contain the rerun. Each folder has the raw timed blocks and a summary. The design compares medians from the individual rows. [Specification and results](../../docs/specs/ledger-state-by-key-v1.md#storage-result-and-next-experiment)

| Configuration | Stages at entry | Settings |
|---|---|---|
| main | 11k, 110k, 1.1M, 11M | SHA3-384, versioned, prune inside the block |
| retain-1024-warm | Resume main at 11M | Apply 1,024 untimed 1,000-update blocks, flush every 64, then retire nodes 1,024 blocks back in a separate durable transaction |
| retain-1024-cold | Resume the warm store | Same retention. Issue a file-level POSIX_FADV_DONTNEED hint before each block and prune. Redb keeps its cache |
| sha-384 | 11k, 110k, 1.1M | Fresh versioned store, SHA-384 selected at build time |
| in-place | 11k, 110k, 1.1M | Fresh SHA3-384 store. Overwrite tree rows by path, retain current state only, skip flat pass |

Both experiments use redb 4.2.0, a 1 GiB cache, immediate two-phase commit and quick repair for each timed block and separate prune. All stores run on the attached ext4 volume of a shared 32-thread AMD EPYC host with 122 GiB RAM. Each configuration runs once. Comparisons combine code, disk/cache state and shared-host conditions. They cannot isolate an individual optimization.

## Workload

After each bulk load, apply 30 blocks each at 10, 100 and 1,000 updates. Half the slots select existing synthetic accounts (2,000 bytes), one quarter selects existing synthetic fences (840 bytes), and the remainder creates entries. Sampling with replacement can repeat keys. These sizes approximate a workload. Old JSON means and canonical new-chain row sizes are different quantities. Real terminal fences are normally appended. The largest main stage ends at 11,008,310 rows. The retained workload adds entries during warmup and sampling.

The control wraps values and tree rows in 49-byte HMAC-SHA3-384 envelopes. The validated version keeps value tags, stores typed hash preimages in child descriptors, and checks the consumed slot, kind, path and parent preimage. Each serialized child descriptor grows from 57 to 105 bytes, while the 49-byte envelope is removed once per tree node. The read timer now includes materializing the checked values and authenticating both their presence **and absence** against the same transaction’s root. It gathers and sorts a frontier of requested tree nodes by storage address before advancing to the next level. Redb serves synchronous point gets. Sorting a level does not imply concurrent device I/O. The writer can fetch an untouched sibling when lifting a leaf after deletion. State keys and values remain synthetic. Root pinning to an actual certified header, historical-value archives, multi-table crash recovery and malicious replacement of the local root/stale index are outside the prototype.

## Reading the data

- The comparable block time is the median of each row’s `read_ms + values_ms + tree_ms + prune_ms + commit_ms`. The columns cover value reads (plus authenticated paths in the rerun), sealing/writing values, tree update, pruning inside the transaction, and durable commit. The sum excludes some writer acquisition and setup. The validated TSV also gives `read_to_durable_ms` from immediately before the state read through return from the durable block call, before the separate prune.
- Compute paired block-plus-prune time by adding `prune_after_ms` to that **same block’s** component sum before taking the median. Sequential pruning does not measure contention with a following writer.
- `hashes` counts construction hashes (key/value writes and update folds). It excludes HMAC and read-side authentication hashes. `nodes_written` is the prototype’s write convention (within-block retirements netted in versioned mode). Neither counter is a portable block-validity meter.
- Each size summary reports 400 mixed present/absent plain proofs against prehashed keys, file size and a framed flat scan of tagged prototype rows. The historical heading “today’s method” denotes this comparison only. It never timed the node’s whole-record state-root algorithm. A full application verifier must decode, hash key/value, bind the header and verify finality. The limits, not the sample maximum, determine verifier provisioning.
- One binary launched each configuration with the settings in the machine records. Small summaries aggregate proof samples; per-proof measurements and RSS traces were not retained. Both runs omit fenced-input cardinality, canonical namespace codecs and leaf keys, real transactions, block/receipt writes, network certificates, SP1 work and a competing pruner.

## Reproduction

Build the default release binary and keep a copy as `bench-sha3`. Build with `--features sha-384` and keep a copy as `bench-sha384`. Point `store` at space on the selected test disk. Use fresh empty directories and enough headroom for the peak size plus growth by other workloads. Run the commands sequentially. A nonempty legacy tagged-node store cannot serve as the validated-format starting point.

```bash
cargo build --release --locked -p postfiat-state-tree-prototype
cargo build --release --locked -p postfiat-state-tree-prototype --features sha-384

bench-sha3 --dir "$store/main"
bench-sha3 --dir "$store/main" --resume true --sizes 11000000 --flat-max 0 --keep-versions 4000000000000000000 --prune-after true --retain 1024 --warmup-blocks 1024
bench-sha3 --dir "$store/main" --resume true --sizes 11000000 --flat-max 0 --keep-versions 4000000000000000000 --prune-after true --retain 1024 --cold true
# Save the three TSVs and summaries, then remove the disposable main database.
bench-sha384 --dir "$store/sha384" --sizes 11000,110000,1100000
# Save the output and remove the disposable SHA-384 database.
bench-sha3 --dir "$store/inplace" --in-place true --sizes 11000,110000,1100000 --flat-max 0
```

The committed control and validated directories contain text outputs only.

## Measured workload and results

The **control** used the original tree-row tags. The **rerun** used authenticated child preimages and level-by-level reads. All five configurations ran serially on the second, attached ext4 disk of the shared 32-thread AMD EPYC server with 122 GiB RAM. Both datasets used the same seed, size sequence, 30 blocks per update count, 1 GiB redb cache, immediate two-phase commit and quick repair. The five configurations together produce 36 size/update groups per dataset: main has 12 (four sizes × three update counts), SHA-384 and in-place have nine each (three sizes × three counts), and each retained run has three (11M × three counts). Thirty blocks per group give 1,080 timed rows. The control MAC approximates the production envelope, whose preimage also frames a domain and payload length. Metadata and the stale index were untagged. The rerun tags values, verifies their presence or absence against the same root and stores child hash preimages in untagged tree nodes. It reads each touched frontier in storage-key order before moving to the next level and authenticates the leaf type and slot. Redb still issues synchronous lookups. This comparison measures the **combined** layout, validation and read changes under shared load.

All timing pairs below are control / rerun milliseconds. “Block” is the comparable sum of timed phases. Block time sums the phases of each individual sample before taking the median. Paired time adds that block’s actual separate prune. The read-to-durable timer starts before reading the touched entries and ends after returning from the durable commit; only the rerun records it.

| Nominal 11M configuration | Updates | Median block, control / rerun | New read to durable | Separate prune, control / rerun | Paired block + prune, control / rerun |
|---|---:|---:|---:|---:|---:|
| main | 10 | 61.78 / 65.12 | 65.15 | 0.00 / 0.00 | 61.78 / 65.12 |
| main | 100 | 328.03 / 359.39 | 359.48 | 0.00 / 0.00 | 328.03 / 359.39 |
| main | 1,000 | 2,775.70 / 2,696.68 | 2,697.63 | 0.00 / 0.00 | 2,775.70 / 2,696.68 |
| retain-1024-warm | 10 | 29.16 / 36.78 | 36.83 | 1,169.79 / 2,435.26 | 1,199.84 / 2,463.14 |
| retain-1024-warm | 100 | 251.44 / 216.30 | 216.39 | 2,267.47 / 2,310.59 | 2,545.15 / 2,581.60 |
| retain-1024-warm | 1,000 | 2,032.44 / 1,864.42 | 1,864.79 | 2,373.76 / 2,276.39 | 4,534.27 / 4,214.58 |
| retain-1024-cold | 10 | 146.28 / 145.86 | 145.90 | 4,326.04 / 4,478.35 | 4,460.65 / 4,680.26 |
| retain-1024-cold | 100 | 665.05 / 700.60 | 700.69 | 3,399.06 / 3,876.98 | 4,079.42 / 4,674.72 |
| retain-1024-cold | 1,000 | 4,451.75 / 4,791.32 | 4,792.18 | 4,070.42 / 4,837.29 | 8,568.49 / 9,618.12 |

**The 250 ms N1 budget is missed.** At 1,000 updates the control missed by 11.10×, 8.13×, 17.81× and the rerun by **10.79×, 7.46×, 19.17×** (main, retained warm, retained cold). The read-to-durable column includes setup between phases; the rounded factors are unchanged. At ten updates the control took 3.09×, 1.46×, 7.31× the 20 ms N2 budget and the rerun took 3.26×, 1.84×, 7.29×. No validator-class budget has passed.

| Configuration at 1.1M, 1,000 updates | Median block, control / rerun (ms) | Worst, control / rerun (ms) |
|---|---:|---:|
| main | 1,410.73 / 1,569.19 | 2,086.02 / 3,724.15 |
| sha-384 | 1,775.03 / 1,520.27 | 4,000.89 / 2,070.45 |
| in-place | 1,340.31 / 1,623.46 | 2,082.17 / 2,672.63 |

The full comparison covers all 36 size/update groups, their worst block times, and separate and paired pruning. The comparison script also checks row counts and write/prune counts against the control. The TSVs preserve component timings. Recompute with `python3 benchmarks/ledger-state-by-key-v1/compare.py`. [All old/new timing pairs](validated/comparison.md) · [Workload and limitations](#reading-the-data)

The two main runs produced identical end-of-stage node counts and proof-size samples. Flat-scan times below are seconds for an identical row set at each stage.

| Nominal entries | End-of-stage nodes | File GB, control / rerun | Mean proof B (sample max) | Prehashed verify µs, control / rerun | Flat scan s, control / rerun |
|---:|---:|---:|---:|---:|---:|
| 11,000 | 25,959 | 0.07 / 0.07 | 801 (1,299) | 10.3 / 6.1 | 0.315 / 0.207 |
| 110,000 | 164,773 | 0.54 / 0.54 | 922 (1,443) | 12.3 / 12.2 | 5.574 / 2.308 |
| 1,100,000 | 1,514,739 | 4.39 / 4.44 | 1,077 (1,395) | 9.7 / 8.9 | 16.825 / 22.039 |
| 11,000,000 | 14,721,863 | 32.91 / 33.02 | 1,236 (1,779) | 17.0 / 24.3 | 1,533.025 / 1,724.294 |

**Counted work and proofs.** The control 100× comparison (110K to 11M) was 2.08× construction hashes and 1.50× written nodes. Its median block time grew 2.75× over those sizes and 1.97× over the final tenfold increase. The rerun measured 2.08× and 1.50×. These counters exclude value MACs and read-side authentication hashes. N3 is supported only for those counters. The birthday estimate for two keys sharing an 80-bit prefix concerns one pair. It gives no multiplier for the cost of a 1,000-update block. Construct shared paths to test deterministic meter bounds. N5/N6 describe 400 mixed present/absent samples and a mathematical fold over prehashed inputs. They exclude strict decoding, key/value hashing, header binding, finality and guest work. At 1.1M the control SHA3-384 / SHA-384 fold medians were 9.7 / 10.1 µs; rerun medians were 8.9 µs / 5.4 µs. A real all-depth verifier must handle R17’s ceiling.

**Retention and memory.** The nominal retained stage spans 11,264,312–11,280,930 actual rows. Individual blocks in both runs pruned 4,361–4,486 nodes. The control group medians ranged from 4,414 to 4,424. Control end-of-warm-stage counts of 19,367,564 nodes include stale nodes and new live entries. The tagged files measured 32.91 GB main and 32.19 GB retained. The last-stage bulk load took 2,298.4 s in the control and 3,105.2 s in the rerun. No experiment isolated free-page reuse. Control main/warm/cold peak RSS was 1.911 / 1.153 / 1.121 decimal GB (main 1.779 GiB). The rerun peaks were 2.833 / 1.170 / 1.131 GB. N7 has a configured cache and samples, with no proof of fixed total memory. N9 remains at risk: 55–60+ GB is an extrapolation to 21M rows. An actual 21M-row measurement is needed. Retained files in the rerun measured 33.02 GB warm and 33.02 GB cold. [Rerun machine observations](validated/machine.md)

**Workload calibration.** In PR #506 the 3.0–3.3 s voter figure is a sum of measured components, not an end-to-end node timer. The 2,000-byte account in this benchmark is synthetic. The archive’s 103 accounts occupy 233,561 JSON bytes (about 2,268 each). The synthetic 840-byte fence is the difference of mean JSON lengths, 53,412 bytes per fence less 52,572 per certificate. At that mean, ten million certificates need 525.72 decimal GB before other history.

**Limits and next measurement.** The 1,533.025 s control flat scan verified a tag and streamed framed key/value bytes for 11,008,310 entries (11,144.4 MB). That is a prototype scan. The source node decodes whole state records, orders protocol fields and hashes a different preimage. In both timed workloads synthetic fences are rewritten and some keys are drawn with replacement. The cold flag hints OS eviction before block and prune and retains redb’s cache; actual device misses were not measured. Shared load gives no causal estimate for the hash choice or disk type. Sequential paired pruning omits writer contention. N4/N8, node execution and validator throughput remain unmeasured. Next run R42 on dedicated 4-vCPU / 8 GB / 200 GB local NVMe with real input indexes and state sizes, competing pruning, block/receipt/payload writes, full admission-to-commit timing and restart. Freeze service and tail thresholds first.

## Qualification targets

| Budget | Proposed validator target |
|---|---|
| N1 | 1,000 updates at nominal 11M: median ≤250 ms. |
| N2 | Ten updates: median ≤20 ms. |
| N3 | From 110k to 11M: construction hashes and nodes written grow ≤2.5×. |
| N4 | One reusable staged-root computation per validator per block. |
| N5 | Mean single-entry proof ≤2,000 bytes. |
| N6 | Native verification ≤100 µs, including strict decoding and hashing. |
| N7 | 1 GiB cache within 8 GB total validator RAM. |
| N8 | Authenticate durable tip and become ready within 2 s without a full scan. |
| N9 | State and tree ≤60 decimal GB within a 200 GB validator disk. |

The prototype presently supports only N3’s counted construction work and N5’s sampled proof size. N4 and N8 are unmeasured; N6 covers only prehashed mathematical folds; N7 lacks a total-memory proof; N9 requires the 21M-row run.
