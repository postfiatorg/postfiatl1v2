# State commit on a quiet Ryzen and local NVMe

**Yes. The specified binary SHA3-384 tree committed 1,000 changes within 250 ms in all 180 blocks across 1M, 11M and 21M entries.** At 21M with cold values, median was 37.90 ms, p95 54.21 ms and worst 91.54 ms. That leaves **158.46 ms** even on the slowest of those 30. The slowest 1,000-change SHA3-384 block across all sizes and both cache conditions took 99.44 ms, leaving 150.56 ms.

**Use 4,100 changes per block as the largest tested cap for the storage step on this machine.** All 30 cold confirmation blocks fit, with 208.72 ms median, 226.89 ms p95 and 235.045 ms worst. The worst left **14.955 ms**, about 6% of the budget. One 2,048-input payment would consume the whole cap at the supplied fan-out. A 10,000-change block took 407.54 ms cold and 315.63 ms warm. For a 250 ms deadline covering the whole validator, only the storage portion has been measured.

**Growth.** With 21 times as many entries, cold median time rose from 22.95 to 37.90 ms (1.65×). Median journal size stayed at 1,544,046 bytes (1.00×). The larger index costs RAM and more time to authenticate and rebuild touched paths. At 21M the same cold block took 96.73 ms median on the shared machine.

## What the disk acknowledged

The rental exposed one 4 TB WD Black SN850X, firmware 624361WD. The root was a 300 GiB Docker overlay with `rw,relatime` and lower, upper and work directories. The host upper directory was outside the container's mount namespace. The visible Docker bind mount was XFS on `nvme0n1p3` with `rw,relatime,attr2,inode64,logbufs=8,logbsize=32k,prjquota`. XFS sysfs identified that same partition, its write counters advanced during the overlay probes, and cgroup I/O accounting identified the parent NVMe. These observations point to that XFS partition beneath the overlay. Linux reported `write back` and force-unit-access support. The container lacked a controller device node for a direct NVMe volatile-cache feature query.

**I trust these times as host-to-device flush measurements. Power-cut durability remains unverified.** Each of 360 synchronous appends coincided with exactly one completed NVMe flush and a rise in the partition's written sectors. All 120 buffered controls recorded zero flushes and zero sectors inside their timed interval. The counters cover the device as a whole. The 16 KiB append plus fsync reproduced the preliminary 0.46 ms median at **0.477 ms**. Reopening the state journals also recovered every root.

A datacentre SSD with documented full power-loss protection can preserve acknowledged writes held in its cache using stored energy. I would expect a smaller or more consistent fixed flush cost for small appends on a comparable drive. Large appends still pay to transfer the data. The SN850X product sheet gives no equivalent in-flight power-loss guarantee. The latency of a particular protected drive needs measurement on that drive. [Micron power-loss protection white paper](https://www.micron.com/content/dam/micron/global/public/products/white-paper/ssd-power-loss-protection-white-paper-lo.pdf) · [SN850X data sheet](https://documents.sandisk.com/content/dam/asset-library/en_us/assets/public/western-digital/product/internal-drives/wd-black-ssd/data-sheet-wd-black-sn850x-nvme-ssd.pdf)

Each cell below is median / p95 / worst wall time in ms for 30 growing-file appends. Each append used one buffered write followed immediately by the named sync, or one synchronous write for O_DSYNC. The buffered control was synced after its timer. Cases were interleaved in seeded random order on the same overlay. File creation, payload generation and directory sync happened before timing.

| Record bytes | Buffered write | write + fsync | write + fdatasync | O_DSYNC write |
| --- | --- | --- | --- | --- |
| 4,096 | 0.008 / 0.014 / 0.015 | 0.496 / 0.591 / 1.245 | 0.467 / 0.525 / 0.525 | 0.479 / 0.567 / 0.871 |
| 16,384 | 0.012 / 0.020 / 0.021 | 0.477 / 0.531 / 2.992 | 0.480 / 0.520 / 0.532 | 0.451 / 0.528 / 0.533 |
| 1,500,000 | 0.465 / 0.513 / 0.552 | 1.352 / 1.712 / 8.572 | 1.351 / 1.547 / 1.794 | 1.335 / 1.907 / 3.169 |
| 7,000,000 | 2.137 / 2.587 / 3.653 | 4.370 / 4.638 / 5.926 | 4.366 / 4.489 / 5.969 | 4.363 / 5.974 / 11.346 |

## Whole blocks and where the time went

Each row contains 30 blocks of 1,000 changes. The timer starts before hashing the requested keys and fetching the old values. It stops after the journal fsync returns. The three rightmost columns are arithmetic means. The paths phase includes authenticating old paths, hashing new values, making tagged rows, updating the tree and framing the journal. The append phase includes its checksum. p95 uses nearest rank, the 29th of 30 samples.

| Start | Tree hash | Cache | Median ms | p95 ms | Worst ms | Read + check mean ms | Paths + tree + frame mean ms | Append + sync mean ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1M | SHA3-384 | cold | 22.95 | 27.76 | 31.86 | 8.57 | 12.98 | 2.19 |
| 1M | SHA3-384 | warm | 20.50 | 27.33 | 40.02 | 5.41 | 14.52 | 2.74 |
| 11M | SHA3-384 | cold | 31.03 | 38.76 | 99.44 | 10.97 | 20.63 | 2.29 |
| 11M | SHA3-384 | warm | 30.86 | 37.80 | 41.55 | 5.40 | 23.58 | 2.89 |
| 21M | SHA3-384 | cold | 37.90 | 54.21 | 91.54 | 11.05 | 27.47 | 2.12 |
| 21M | SHA3-384 | warm | 45.22 | 53.03 | 53.20 | 5.21 | 35.64 | 2.72 |
| 1M | SHA-256 | cold | 13.93 | 17.03 | 19.58 | 7.01 | 5.43 | 2.04 |
| 1M | SHA-256 | warm | 11.08 | 13.08 | 13.13 | 3.49 | 5.53 | 2.31 |
| 11M | SHA-256 | cold | 16.48 | 21.37 | 53.95 | 8.73 | 7.29 | 2.15 |
| 11M | SHA-256 | warm | 12.69 | 14.65 | 21.30 | 3.56 | 7.38 | 2.22 |
| 21M | SHA-256 | cold | 17.98 | 31.67 | 59.94 | 8.89 | 9.10 | 2.23 |
| 21M | SHA-256 | warm | 14.33 | 17.61 | 27.30 | 3.71 | 9.13 | 2.22 |

The warm-value run at 21M saved 5.84 ms on the mean read phase with SHA3-384. Its mean paths phase took 8.17 ms longer, leaving the warm median above the cold median. The samples do not establish a cause for the difference in tree time. Cold and warm ran in separate serial groups. SHA-256 changed the tree and value digests to 32 bytes and kept the original SHA3-384 row authentication. It changes the root and is included for comparison only.

## Resident memory and block I/O

All columns below are per-block medians. RSS is process resident memory sampled immediately after each timed block. Tagged bytes are the actual prior value rows fetched. OS read and write bytes are Linux process I/O counters. Journal bytes are the exact record length. Filesystem rounding and metadata can make the device and process write counts differ. NAND-level traffic was outside the container's visibility.

| Start | Tree hash | Cache | RSS GiB | Tagged bytes read | OS read bytes | Journal bytes | OS write bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1M | SHA3-384 | cold | 0.24 | 1,246,750 | 4,048,896 | 1,544,046 | 1,548,288 |
| 1M | SHA3-384 | warm | 0.24 | 1,246,750 | 0 | 1,544,046 | 1,548,288 |
| 11M | SHA3-384 | cold | 1.21 | 1,246,750 | 4,319,232 | 1,544,046 | 1,548,288 |
| 11M | SHA3-384 | warm | 1.23 | 1,246,750 | 0 | 1,544,046 | 1,548,288 |
| 21M | SHA3-384 | cold | 2.19 | 1,246,750 | 4,302,848 | 1,544,046 | 1,548,288 |
| 21M | SHA3-384 | warm | 2.24 | 1,246,750 | 0 | 1,544,046 | 1,548,288 |
| 1M | SHA-256 | cold | 0.17 | 1,246,750 | 4,048,896 | 1,544,014 | 1,548,288 |
| 1M | SHA-256 | warm | 0.18 | 1,246,750 | 0 | 1,544,014 | 1,548,288 |
| 11M | SHA-256 | cold | 0.85 | 1,246,750 | 4,319,232 | 1,544,014 | 1,548,288 |
| 11M | SHA-256 | warm | 0.86 | 1,246,750 | 0 | 1,544,014 | 1,548,288 |
| 21M | SHA-256 | cold | 1.53 | 1,246,750 | 4,302,848 | 1,544,014 | 1,548,288 |
| 21M | SHA-256 | warm | 1.54 | 1,246,750 | 0 | 1,544,014 | 1,548,288 |

The 5950X provided 16 physical cores and 32 hardware threads. Linux reported 125.68 GiB RAM and a 120.65 GiB cgroup limit. Timed runs used two physical cores and their SMT siblings (CPUs 0, 1, 16 and 17), four compute workers and sixteen blocking readers. The shared run had the same physical and logical CPU allowance. Untimed checkpoint generation used 24 workers. Host one-minute load was 0.12 at login and 3.63–6.15 during the block matrix, which includes our own setup and workers.

The container mounted `/proc/sys` read-only. Before each cold block the benchmark issued `POSIX_FADV_DONTNEED` for the entire clean packed checkpoint, as on the shared machine. The resident index and recent journal pages stayed resident or cacheable. Every cold block charged physical reads. The warm control preloaded the exact old rows and recorded zero timed physical reads throughout. Device-internal caches were outside these controls.

## Growth from 1M to 21M

Each ratio divides the 21M median by the 1M median under the same conditions.

| Tree hash | Cache | Block time | OS read bytes | Journal bytes | OS write bytes | Process RSS |
| --- | --- | --- | --- | --- | --- | --- |
| SHA3-384 | cold | 1.652× | 1.063× | 1.000× | 1.000× | 9.293× |
| SHA3-384 | warm | 2.206× | 0 B at both | 1.000× | 1.000× | 9.243× |
| SHA-256 | cold | 1.291× | 1.063× | 1.000× | 1.000× | 8.818× |
| SHA-256 | warm | 1.294× | 0 B at both | 1.000× | 1.000× | 8.592× |

The 20-bit prefix table has fixed overhead at 1M. Its touched buckets contain more entries as the population grows. For SHA3-384 the median paths phase grew 2.13× cold and 2.85× warm. The per-block update stream retained its mix of 500 existing account writes, 250 existing fence writes and 250 inserts. To reproduce the shared workload, the 1,000-change generator samples existing keys with replacement. The observed range was 994–1,000 distinct keys at 1M and 999–1,000 at 21M. Both cap sizes below enforce distinct keys.

## Large blocks at 21M

Each requested probe starts at the original root and commits one block with the same account/fence/insert proportions. The cold and warm versions replay identical logical changes. A 4,100-change block represents the supplied storage fan-out of one 2,048-input payment. Payment construction, validation, signatures and consensus are outside the timer.

| Distinct changes | Cache | Total ms | Read + check ms | Paths + tree + frame ms | Append + sync ms | OS read bytes | Journal bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 4,100 | cold | 206.52 | 79.86 | 105.87 | 20.79 | 17,494,016 | 6,329,792 |
| 4,100 | warm | 139.88 | 16.90 | 102.40 | 20.58 | 0 | 6,329,792 |
| 10,000 | cold | 407.54 | 126.73 | 251.33 | 29.48 | 42,758,144 | 15,436,876 |
| 10,000 | warm | 315.63 | 41.09 | 244.73 | 29.81 | 0 | 15,436,876 |

An additional fresh process ran 30 consecutive cold 4,100-change blocks. Median was **208.72 ms**, p95 **226.89 ms**, worst **235.045 ms**. 30/30 finished within 250 ms. The first root matched the single-block probe. Every subsequent root was verified by reopening and replaying the journal.

## Shared machine versus quiet machine

These are matched integrated runs at 21M with 1,000 changes. No comparable integrated shared-machine samples were recorded at 1M or 11M. The old 11M results for the resident tree timed the in-memory path only. CPU model and filesystem changed together, so the speedup cannot be attributed solely to the NVMe.

| Tree hash | Cache | Shared median / p95 / worst ms | Quiet median / p95 / worst ms | Median speedup |
| --- | --- | --- | --- | --- |
| SHA3-384 | cold | 96.73 / 126.63 / 135.35 | 37.90 / 54.21 / 91.54 | 2.55× |
| SHA3-384 | warm | 77.60 / 104.43 / 108.17 | 45.22 / 53.03 / 53.20 | 1.72× |
| SHA-256 | cold | 92.58 / 106.39 / 108.98 | 17.98 / 31.67 / 59.94 | 5.15× |
| SHA-256 | warm | 50.86 / 70.63 / 157.99 | 14.33 / 17.61 / 27.30 | 3.55× |

## Evidence and scope

The release build used Rust 1.95.0 and the locked dependencies from the state-speed branch. All 15 prototype and three tree tests passed. All 11M SHA3-384 roots matched the original native redb run. All 21M, 1,000-change roots matched the shared run block for block for both hashes. Cold and warm roots matched at every size. A preliminary run used an older executable and was discarded in full. The reported matrix came from the rebuilt binary with per-block I/O counters. No validator, power-cut, sustained checkpointing, full workspace or Orchard test was run.

[Block samples](blocks.tsv) · [Cap confirmation](cap-4100.tsv) · [Sync samples](sync.tsv) · [Machine](machine.txt) · [Index sizes and initial roots](setup.txt) · [Shared samples](../trees.tsv) · [Reproduction instructions](../../README.md)
