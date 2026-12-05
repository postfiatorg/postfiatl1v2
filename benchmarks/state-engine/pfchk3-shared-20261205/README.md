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
