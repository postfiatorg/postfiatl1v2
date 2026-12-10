# PFCHK3 shared-volume measurements

The 21M pack's cold reads can exceed the 250 ms block ceiling on this host. A standalone probe issued only the 3,075 old-value preads needed for a 4,100-change mix. Six repetitions at each worker count used disjoint pages, checked residency and measured physical bytes on the issuing threads. With 32 workers the cold median was 321.3 ms and the warm median was 53.4 ms. With 128 workers the cold median was 318.4 ms. A second run measured 312.9 and 316.2 ms cold. The probe performs no tree update, cryptography, journal append or fsync. [Probe source](read_probe.py) · [First run](read-only.csv) · [Repeat](read-only-repeated.csv)

## Replaying the earlier executable

The historical PFCHK2 executable, SHA-256 `9c7cf38637527df93e097f22fd9ffaacc0a2836b10d4844b9be7a2246df5b596`, ran again on the same shared Linux KVM guest and ext4 volume. Each process opened a fresh genesis directory. The 90 historical-mix blocks reproduced their original roots, journal lengths and tree work. The original 11M median fell from 241.04 to 88.59 ms with the same executable, key trace, eviction method and page checks. The replay ran during a separate compaction qualification. The original run had no per-phase clocks to attribute its individual outliers. [Original samples](../shared-server-20261205/) · [Matched replay](legacy-replay.csv)

| Entries | Original median / worst ms | Same executable replay median / worst ms |
|---:|---:|---:|
| 1M | 155.45 / 851.13 | 102.51 / 934.11 |
| 11M | 241.04 / 423.36 | 88.59 / 892.04 |
| 21M | 99.30 / 860.79 | 101.58 / 872.69 |

## Where block time went

At `f875fa7d4` the cold historical medians at 1M, 11M and 21M were 86.53, 88.45 and 90.56 ms. The 1M worst took 716.56 ms, of which 680.42 ms was authenticated old-value retrieval, 3.64 ms was the tree phase and 18.35 ms was fsync. The 11M exact-work outlier took 817.80 ms. The read workers spent 764.75 ms on 750 disjoint packed pages, with exactly 3,072,000 physical bytes. Encoding took 5.10 ms, the tree phase took 6.67 ms and fsync took 23.32 ms. Page eviction and residency inspection happened outside the measured interval. That block had no old values in the WAL. The 21M 4,100-change median was 419.24 ms, including a median 312.95 ms in authenticated value retrieval. Fsync reached 148.43 ms on its worst block. [Per-block clocks and counters](phase-control.csv)

The frozen prototype's 21M historical cold series measured a 96.73 ms median and 135.35 ms worst. Its mean read, hash/update/framing and append/sync times were 43.40, 38.15 and 17.43 ms. The prototype used four compute workers, sixteen blocking readers, its own journal, and cold hints on the value pack. The engine also evicts the synced WAL. The same-executable replay and read-only controls isolate substantial shared-volume variation. Parallelizing new-value sealing also reduced a measurable CPU cost. In the 1M historical series, median encoding fell from 28.92 ms at `71ab2a610` to 6.39 ms at `f875fa7d4`. The gate keeps all latency misses. [Prototype measurements](https://github.com/postfiatorg/postfiatl1v2/blob/d9341af3c/benchmarks/state-speed/results/summary.md)

The measurement host provided 32 logical EPYC CPUs and 122 GiB of RAM. The workload used eight compute workers, 32 read workers, 4 KiB pages and seed `706f737466696174`. Store limits were 64 MiB per record, 1 GiB staging, 48 GiB resident, 16 leases and 16 MiB minimum free disk, raised to 128 MiB during compaction. Initial fixture preparation, diagnostics and concurrent jobs on the shared host affected elapsed time. All evidence here concerns synthetic standalone storage.

## Ready-head acceptance test

The checked-in Cargo acceptance test ran on implementation commit `6286023085422ccc7853d669afab95df9a111e7a`. The release example SHA-256 was `f3d7377db9b7a96955c6dc45b704b146f29ca7e1a00971b2d91b3306c421ccf1`. The cold historical blocks reproduced all 90 published roots. All 301 cold samples started with zero selected pages resident and issued enough physical reads on the dedicated old-value workers. The 301 warm controls reproduced the same roots, row counts and journal lengths. [Raw measurements](qualification/)

| Cold workload | 1M median / worst ms | 11M median / worst ms | 21M median / worst ms |
|---|---:|---:|---:|
| 10 changes | 8.15 / 11.10 | 8.95 / 12.06 | 7.79 / 12.32 |
| 1,000 historical | 92.16 / 130.47 | 85.88 / 139.64 | 84.88 / 102.63 |
| 1,000 exact + 100 absent reads | 88.25 / 112.33 | 88.62 / 109.11 | 85.34 / 100.69 |
| 4,100 distinct | — | — | 432.70 / 517.81 |
| 10,000 stress | — | — | 1,135.42 / 1,135.42 |

All 270 matched cold commits met 250 ms. Every one of the 30 cold 4,100-change commits missed that ceiling. Their median authenticated read phase was 313.42 ms, median tree phase 17.25 ms and median fsync 32.27 ms. Both deliberate whole-store scan controls tripped the foreground traversal limit.

The pinned historical sequence also produced overlapping old-value pages in 22, four and one blocks respectively. In the first 1M block, synthetic keys 80366 and 877789 occupy sealed half-open byte ranges [305380412,305382461) and [305385374,305387423), which both touch 4 KiB page 74556. The gate rejects those blocks while preserving the published roots. The exact-work and ten-change traces used 750 and eight disjoint pages per block.

All six live checkpoints passed, each with one pinned reader and zero old archive access events. At 21M they installed in 498.265 and 523.265 seconds while 1,994 and 2,094 additional blocks committed. The larger peak process high-water mark was 21.62 GiB against the 48 GiB cap. The test compared every canonical row and the independent root after each checkpoint and again after full reopen.

The Cargo test failed after 5,110.85 seconds. There were 57 failing samples, the 30 latency misses and the 27 published-page overlaps. Run the following command from the repository root to check the recorded results. It exits with status 1. [Complete gate result](qualification/gate.json)

```sh
scripts/test-state-engine-growth --check-only . benchmarks/state-engine/pfchk3-shared-20261205/qualification
```

### All measured cohorts and size ratios

| Cache | Initial entries | Requested changes | Blocks | Median / p95 / worst ms | Median physical read B | Median WAL B | Ceiling misses |
|---|---:|---|---:|---:|---:|---:|---:|
| cold | 1M | 1,000 historical | 30 | 92.16 / 128.94 / 130.47 | 4,325,376 | 1,592,857 | 0 |
| cold | 1M | 1,000 exact + 100 absent reads | 30 | 88.25 / 109.41 / 112.33 | 3,076,096 | 1,207,547 | 0 |
| cold | 1M | 10 | 30 | 8.15 / 9.48 / 11.10 | 36,864 | 17,089 | 0 |
| cold | 11M | 1,000 historical | 30 | 85.88 / 121.83 / 139.64 | 4,313,088 | 1,597,127 | 0 |
| cold | 11M | 1,000 exact + 100 absent reads | 30 | 88.62 / 103.11 / 109.11 | 3,076,096 | 1,207,547 | 0 |
| cold | 11M | 10 | 30 | 8.95 / 11.87 / 12.06 | 36,864 | 17,089 | 0 |
| cold | 21M | 1,000 historical | 30 | 84.88 / 100.50 / 102.63 | 4,333,568 | 1,597,127 | 0 |
| cold | 21M | 1,000 exact + 100 absent reads | 30 | 85.34 / 97.25 / 100.69 | 3,076,096 | 1,207,547 | 0 |
| cold | 21M | 10 | 30 | 7.79 / 9.47 / 12.32 | 36,864 | 17,089 | 0 |
| cold | 21M | 4,100 distinct | 30 | 432.70 / 473.00 / 517.81 | 17,752,064 | 6,546,047 | 30 |
| cold | 21M | 10,000 stress | 1 | 1135.42 / 1135.42 / 1135.42 | 43,155,456 | 15,965,831 | — |
| warm | 1M | 1,000 historical | 30 | 35.44 / 40.51 / 41.68 | 0 | 1,592,857 | — |
| warm | 1M | 1,000 exact + 100 absent reads | 30 | 38.18 / 72.59 / 86.85 | 0 | 1,207,547 | — |
| warm | 1M | 10 | 30 | 5.51 / 6.47 / 6.94 | 0 | 17,089 | — |
| warm | 11M | 1,000 historical | 30 | 40.65 / 59.18 / 64.68 | 0 | 1,597,127 | — |
| warm | 11M | 1,000 exact + 100 absent reads | 30 | 36.69 / 59.61 / 62.03 | 0 | 1,207,547 | — |
| warm | 11M | 10 | 30 | 7.58 / 12.60 / 13.35 | 0 | 17,089 | — |
| warm | 21M | 1,000 historical | 30 | 45.89 / 52.34 / 52.44 | 0 | 1,597,127 | — |
| warm | 21M | 1,000 exact + 100 absent reads | 30 | 45.19 / 49.63 / 51.06 | 0 | 1,207,547 | — |
| warm | 21M | 10 | 30 | 6.73 / 8.84 / 11.27 | 0 | 17,089 | — |
| warm | 21M | 4,100 distinct | 30 | 127.30 / 154.81 / 263.25 | 0 | 6,546,047 | — |
| warm | 21M | 10,000 stress | 1 | 266.40 / 266.40 / 266.40 | 0 | 15,965,831 | — |

| Cold cohort | Measure | 11M / 1M | 21M / 11M | 21M / 1M |
|---|---|---:|---:|---:|
| 10 | ms | 1.098 | 0.870 | 0.955 |
| 10 | physical_read | 1.000 | 1.000 | 1.000 |
| 10 | nodes | 1.187 | 1.026 | 1.217 |
| 10 | hashes | 1.165 | 1.024 | 1.193 |
| 1,000 historical | ms | 0.932 | 0.988 | 0.921 |
| 1,000 historical | physical_read | 0.997 | 1.005 | 1.002 |
| 1,000 historical | nodes | 1.234 | 1.050 | 1.295 |
| 1,000 historical | hashes | 1.184 | 1.041 | 1.232 |
| 1,000 exact + 100 absent reads | ms | 1.004 | 0.963 | 0.967 |
| 1,000 exact + 100 absent reads | physical_read | 1.000 | 1.000 | 1.000 |
| 1,000 exact + 100 absent reads | nodes | 1.229 | 1.049 | 1.289 |
| 1,000 exact + 100 absent reads | hashes | 1.185 | 1.041 | 1.234 |

| Entries | Fresh cold open | Startup physical read B | Startup peak GiB |
|---:|---:|---:|---:|
| 1M | 6.510s | 1,061,376,000 | 0.44 |
| 11M | 81.443s | 11,675,004,928 | 4.77 |
| 21M | 145.966s | 22,288,642,048 | 9.10 |

| Entries | Cut | Post-cut blocks | Peak queue | Build + publish s | Archive B | Pinned readers | Peak process GiB | Old archive events |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1M | 1 | 128 | 6 | 31.771 | 61 | 1 | 1.03 | 0 |
| 1M | 130 | 106 | 4 | 27.250 | 3,194 | 1 | 1.03 | 0 |
| 11M | 1 | 1097 | 2 | 274.017 | 61 | 1 | 11.17 | 0 |
| 11M | 1099 | 1023 | 6 | 255.515 | 26,450 | 1 | 11.19 | 0 |
| 21M | 1 | 1994 | 9 | 498.265 | 61 | 1 | 21.40 | 0 |
| 21M | 1996 | 2094 | 4 | 523.265 | 47,978 | 1 | 21.62 | 0 |
