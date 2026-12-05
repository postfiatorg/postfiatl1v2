# Shared-server Part S qualification, 2026-12-05

**The candidate failed the 250 ms ceiling.** All 90 cold and all 90 warm roots in the published 1,000-change cohort reproduced the independent [prototype series](https://github.com/postfiatorg/postfiatl1v2/tree/d9341af3c/benchmarks/state-speed/results/quiet). Every cold block demonstrated physical reads covering its independently counted old-value pages. All measured new blocks had one journal sync, the exact predicted journal length and zero whole-index traversals in the ordinary workloads.

| Live entries | Cold published mix, median / p95 / worst ms | Median physical read / write bytes | Fresh cold open, seconds | Startup peak GiB |
|---:|---:|---:|---:|---:|
| 1,000,000 | 155.45 / 231.13 / 851.13 | 4,327,424 / 1,597,440 | 23.76 | 0.44 |
| 11,000,000 | 241.04 / 376.22 / 423.36 | 4,313,088 / 1,601,536 | 112.95 | 4.77 |
| 21,000,000 | 99.30 / 318.26 / 860.79 | 4,333,568 / 1,601,536 | 191.02 | 9.09 |

The 21M cold 4,100-change series took 510.61 / 651.18 / 947.74 ms. Its median physical read/write counts were 17,666,048 / 6,549,504 bytes. The 10,000-change stress block took 1,792.73 ms. At 21M, 20 warm samples lost at least one preloaded page before timing. One sample also lost residency before the post-block check. The raw files include these failed controls. Across the three sizes, 16 of 90 published cold blocks and 11 of 90 exact-work cold blocks exceeded 250 ms. All 30 cold 4,100-change blocks exceeded that time. The 90 ten-change cold blocks stayed below it.

The cold 1M whole-index injection visited 2,888,351 nodes in 111.47 ms. The whole-value injection visited 2,889,109 nodes and read 1,062,957,056 physical bytes. The work gate rejected both, including the index scan that finished within the time ceiling.

| Published 1,000-change cold series | 11M / 1M | 21M / 11M | 21M / 1M |
|---|---:|---:|---:|
| Median time | 1.551 | 0.412 | 0.639 |
| Median physical read bytes | 0.997 | 1.005 | 1.001 |
| Median index nodes visited | 1.234 | 1.050 | 1.295 |
| Median tree hashes | 1.179 | 1.040 | 1.226 |

## Reproduction and scope

- [Foreground measurement revision](https://github.com/postfiatorg/postfiatl1v2/commit/46ecd13ee216cf96138268a01983a0a340cd1866). The measurement binary SHA-256 was `9c7cf38637527df93e097f22fd9ffaacc0a2836b10d4844b9be7a2246df5b596`. Measurements use PFWAL2 and the PFCHK2 candidate from [the original spec pin](https://github.com/postfiatorg/postfiatl1v2/blob/77d9c1603abb2e1c77709f15e79a2f41e78e1be2/docs/specs/ledger-state-by-key-v1.md). Later PR changes and PFCHK3 require separate qualification.
- Shared Linux KVM guest, 32 logical EPYC CPUs, 122 GiB RAM, ext4 on a virtual block volume, 4 KiB pages, Rust 1.95.0 release profile. CPU and disk were shared. Fixture construction, background compaction and other machine workloads overlapped some measurements. The latency ratios reflect that variation.
- The fixed seed was hex `706f737466696174`. The foreground run used eight Rayon compute workers and a 32-thread value-read pool. Record limit 64 MiB, staging limit 1 GiB. The earlier 1M trial used the compute pool for value reads and a 256 MiB staging limit. Its samples are labeled `initial`.
- Each cache arm opened a fresh store and rebuilt the index from disk. The harness evicted clean backing pages before cold blocks, checked the independent page set with mincore and measured process physical I/O through /proc/self/io. Warm arms read the same old-value extents before timing. The exact-work generator selects disjoint old-value pages. The published generator preserves its original key trace and independently counts the union of pages, including overlaps. CSV columns give requested, distinct and net keys, elapsed time, physical I/O, pages, journal bytes, root, tree hashes, visited nodes, sync count, sealed old-value bytes, peak KiB and live-row count.
- Use `scripts/test-state-engine-growth SCRATCH NEW_OUTPUT`. The full run also compares independently generated canonical rows and roots after reopening and across two compactions under write load. Synthetic tapes exercise the storage interface. They do not establish signed-node throughput or power-loss durability.

## Cold and warm samples

### Cold samples

| Entries | Cohort | Blocks | Median / p95 / worst ms | Median physical read B | Median physical write B | Median journal B |
|---:|---|---:|---:|---:|---:|---:|
| 1,000,000 | 1,000 published mix | 30 | 155.45 / 231.13 / 851.13 | 4,327,424 | 1,597,440 | 1,592,857 |
| 1,000,000 | 1,000 exact + 100 absent reads | 30 | 158.91 / 250.35 / 257.40 | 4,171,776 | 1,212,416 | 1,207,547 |
| 1,000,000 | 10 changes | 30 | 15.05 / 31.25 / 39.88 | 53,248 | 20,480 | 17,089 |
| 11,000,000 | 1,000 published mix | 30 | 241.04 / 376.22 / 423.36 | 4,313,088 | 1,601,536 | 1,597,127 |
| 11,000,000 | 1,000 exact + 100 absent reads | 30 | 219.92 / 302.25 / 308.64 | 4,165,632 | 1,212,416 | 1,207,547 |
| 11,000,000 | 10 changes | 30 | 6.81 / 8.60 / 10.35 | 49,152 | 20,480 | 17,089 |
| 21,000,000 | 1,000 published mix | 30 | 99.30 / 318.26 / 860.79 | 4,333,568 | 1,601,536 | 1,597,127 |
| 21,000,000 | 1,000 exact + 100 absent reads | 30 | 92.27 / 133.72 / 190.69 | 4,177,920 | 1,212,416 | 1,207,547 |
| 21,000,000 | 10 changes | 30 | 14.39 / 157.16 / 184.68 | 51,200 | 20,480 | 17,089 |
| 21,000,000 | 4,100 distinct | 30 | 510.61 / 651.18 / 947.74 | 17,666,048 | 6,549,504 | 6,546,047 |
| 21,000,000 | 10,000 stress | 1 | 1,792.73 / 1,792.73 / 1,792.73 | 43,245,568 | 15,970,304 | 15,965,831 |

### Warm samples

| Entries | Cohort | Blocks | Median / p95 / worst ms | Median physical read B | Median physical write B | Median journal B |
|---:|---|---:|---:|---:|---:|---:|
| 1,000,000 | 1,000 published mix | 30 | 112.22 / 171.91 / 177.67 | 0 | 1,597,440 | 1,592,857 |
| 1,000,000 | 1,000 exact + 100 absent reads | 30 | 52.38 / 113.69 / 125.05 | 0 | 1,212,416 | 1,207,547 |
| 1,000,000 | 10 changes | 30 | 11.87 / 21.66 / 27.02 | 0 | 20,480 | 17,089 |
| 11,000,000 | 1,000 published mix | 30 | 62.66 / 314.11 / 339.50 | 0 | 1,601,536 | 1,597,127 |
| 11,000,000 | 1,000 exact + 100 absent reads | 30 | 54.31 / 59.62 / 779.40 | 0 | 1,212,416 | 1,207,547 |
| 11,000,000 | 10 changes | 30 | 5.95 / 9.42 / 19.99 | 0 | 20,480 | 17,089 |
| 21,000,000 | 1,000 published mix | 30 | 65.11 / 197.66 / 215.79 | 0 | 1,601,536 | 1,597,127 |
| 21,000,000 | 1,000 exact + 100 absent reads | 30 | 64.13 / 82.94 / 172.24 | 0 | 1,212,416 | 1,207,547 |
| 21,000,000 | 10 changes | 30 | 7.32 / 11.53 / 19.08 | 0 | 20,480 | 17,089 |
| 21,000,000 | 4,100 distinct | 30 | 204.75 / 404.65 / 457.48 | 0 | 6,549,504 | 6,546,047 |
| 21,000,000 | 10,000 stress | 1 | 413.83 / 413.83 / 413.83 | 24,576 | 15,970,304 | 15,965,831 |
