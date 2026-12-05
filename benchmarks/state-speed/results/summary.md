# Ledger state results

Thirty blocks of 1,000 updates per configuration. Times are milliseconds. p95 is the nearest rank. Native redb read-to-durable and integrated 21M totals are observed wall time. Same-layout alternative-engine predictions reuse native CPU/control and the measured lookup and write batch for each identical block. The NVMe scenario keeps measured warm-read, cold update and shared-volume durable-write medians and varies achieved cold 4 KiB page throughput.

### Archived PR samples

| 11M / 1,000 | read p50 | values p50 | tree p50 | prune p50 | commit p50 | total p50 | p95 | max |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| main | 801.14 | 24.19 | 98.55 | 60.61 | 1,580.97 | 2,697.63 | 3,713.90 | 4,008.47 |
| retain-1024-warm | 1,178.45 | 39.56 | 90.58 | 0.00 | 565.06 | 1,864.79 | 2,326.09 | 3,426.07 |
| retain-1024-cold | 3,971.00 | 28.81 | 94.87 | 0.00 | 598.87 | 4,792.18 | 5,940.96 | 6,767.48 |

### Rerun exclusive clocks

| Phase | mean | p50 | p95 | max |
| --- | --- | --- | --- | --- |
| path_lookup_ms | 3,109.70 | 2,966.44 | 4,685.16 | 5,393.49 |
| value_lookup_ms | 1,589.74 | 1,466.19 | 2,049.78 | 2,390.36 |
| hash_ms | 177.64 | 176.39 | 200.29 | 204.64 |
| mutate_ms | 401.14 | 403.86 | 473.62 | 496.49 |
| commit_ms | 2,007.50 | 1,980.17 | 2,522.05 | 2,631.03 |
| sync_ms | 1,917.65 | 1,897.83 | 2,429.17 | 2,536.76 |
| total_ms | 7,350.84 | 6,960.36 | 9,649.29 | 11,070.61 |
| commit less sync | 89.85 | 88.00 | 111.38 | 115.83 |
| other | 65.13 | 64.63 | 72.08 | 85.64 |

### Exact mutation stream, same 30 blocks

| Store | batch mean | commit mean | lookup mean | write total p50 | write p95 | max | barriers min..max | barrier p50 | 4 KiB write equivalents p50 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| redb | 401.14 | 2,007.50 | 4,699.44 | 2,381.45 | 2,945.98 | 3,034.25 | 2..2 | 1,897.83 | 12,091.00 |
| wal | 9.82 | 53.80 | 0.00 | 55.95 | 168.34 | 172.00 | 1..1 | 35.72 | 1,638.00 |
| fjall | 8.72 | 65.10 | 2,414.84 | 71.87 | 90.71 | 97.39 | 1..1 | 33.68 | 1,698.50 |
| sqlite | 140.81 | 306.26 | 3,531.69 | 422.53 | 460.33 | 1,166.26 | 1..1 | 212.24 | 22,530.00 |

### Same-layout engine predictions at 11M

| Store | read mean | hash + control mean | batch + durable mean | predicted mean | p50 | p95 | max | within 250 / 30 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| redb | 4,699.44 | 242.76 | 2,408.64 | 7,350.84 | 6,960.36 | 9,649.29 | 11,070.61 | 0 |
| fjall | 2,414.84 | 242.76 | 73.82 | 2,731.42 | 2,586.14 | 3,609.26 | 4,589.00 | 0 |
| sqlite | 3,531.69 | 242.76 | 447.07 | 4,221.52 | 3,891.45 | 6,880.22 | 8,506.58 | 0 |

### Memory-only tree update

| Entries | Shape | Digest | read + authenticate p50 | hash/update p50 | hash/update p95 | max hash/update |
| --- | --- | --- | --- | --- | --- | --- |
| 11000000 | Binary | SHA3-384 | 3.01 | 24.75 | 25.55 | 25.61 |
| 11000000 | Radix | SHA3-384 | 2.88 | 23.58 | 24.02 | 24.20 |
| 11000000 | Bucket | SHA3-384 | 2.85 | 17.08 | 17.38 | 20.12 |
| 11000000 | Binary | SHA-256 | 0.81 | 6.25 | 7.07 | 7.33 |
| 11000000 | Radix | SHA-256 | 0.78 | 4.10 | 4.22 | 4.63 |
| 11000000 | Bucket | SHA-256 | 0.82 | 4.57 | 4.95 | 4.99 |
| 21000000 | Binary | SHA3-384 | 3.00 | 33.49 | 34.02 | 34.46 |
| 21000000 | Radix | SHA3-384 | 3.01 | 30.70 | 33.21 | 40.56 |
| 21000000 | Bucket | SHA3-384 | 3.91 | 23.86 | 30.93 | 31.55 |
| 21000000 | Binary | SHA-256 | 0.90 | 8.34 | 8.98 | 9.07 |
| 21000000 | Radix | SHA-256 | 0.89 | 5.39 | 5.71 | 6.15 |
| 21000000 | Bucket | SHA-256 | 0.86 | 4.54 | 5.06 | 5.15 |

### Integrated 21M durable run

| Shape | Digest | Value cache | read mean | hash/update + frame mean | append/sync mean | sum means | observed p50 | p95 | max | within 250 / 30 | median physical read KiB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Binary | SHA3-384 | warm | 13.82 | 51.24 | 16.69 | 81.74 | 77.60 | 104.43 | 108.17 | 30 | 0.00 |
| Binary | SHA3-384 | cold | 43.40 | 38.15 | 17.43 | 98.98 | 96.73 | 126.63 | 135.35 | 30 | 4,202.00 |
| Binary | SHA3-384 | accounts | 45.28 | 44.09 | 18.48 | 107.86 | 79.36 | 160.29 | 907.37 | 29 | 1,220.00 |
| Radix | SHA3-384 | warm | 16.32 | 49.23 | 17.63 | 83.17 | 82.24 | 102.19 | 102.99 | 30 | 0.00 |
| Radix | SHA3-384 | cold | 39.50 | 37.62 | 16.47 | 93.58 | 93.60 | 103.22 | 104.63 | 30 | 4,202.00 |
| Bucket | SHA3-384 | warm | 14.21 | 40.25 | 17.81 | 72.27 | 72.39 | 93.86 | 94.94 | 30 | 0.00 |
| Bucket | SHA3-384 | cold | 46.35 | 32.03 | 16.65 | 95.03 | 95.43 | 111.11 | 119.77 | 30 | 4,202.00 |
| Binary | SHA-256 | warm | 10.75 | 21.23 | 21.21 | 53.19 | 50.86 | 70.63 | 157.99 | 30 | 0.00 |
| Binary | SHA-256 | cold | 58.78 | 16.62 | 16.62 | 92.01 | 92.58 | 106.39 | 108.98 | 30 | 4,202.00 |
| Radix | SHA-256 | warm | 12.17 | 18.66 | 23.79 | 54.63 | 45.59 | 156.33 | 168.34 | 30 | 0.00 |
| Radix | SHA-256 | cold | 65.47 | 10.50 | 16.36 | 92.32 | 93.82 | 101.59 | 102.70 | 30 | 4,202.00 |
| Bucket | SHA-256 | warm | 8.53 | 11.00 | 21.76 | 41.29 | 36.06 | 46.98 | 160.03 | 30 | 0.00 |
| Bucket | SHA-256 | cold | 81.89 | 11.39 | 18.90 | 112.19 | 93.33 | 115.59 | 689.94 | 29 | 4,202.00 |

### Quiet local NVMe sensitivity at 21M

| Shape | Digest | Cold-value policy | warm-read + update + durable base ms | physical 4 KiB equivalents | at 60k/s ms | at 20k/s ms | break-even equivalents/s |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Binary | SHA3-384 | cold | 67.67 | 1,050.50 | 85.18 | 120.20 | 5762 |
| Binary | SHA3-384 | accounts | 73.98 | 305.00 | 79.06 | 89.23 | 1733 |
| Radix | SHA3-384 | cold | 68.60 | 1,050.50 | 86.11 | 121.13 | 5791 |
| Bucket | SHA3-384 | cold | 60.14 | 1,050.50 | 77.65 | 112.67 | 5533 |
| Binary | SHA-256 | cold | 42.47 | 1,050.50 | 59.97 | 94.99 | 5062 |
| Radix | SHA-256 | cold | 36.67 | 1,050.50 | 54.18 | 89.20 | 4924 |
| Bucket | SHA-256 | cold | 37.21 | 1,050.50 | 54.72 | 89.74 | 4937 |
