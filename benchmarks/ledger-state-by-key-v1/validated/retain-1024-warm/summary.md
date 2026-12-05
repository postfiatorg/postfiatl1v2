| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 11.23 ms | 0.47 ms | 3.02 ms | 0.00 ms | 18.85 ms | 36.78 ms | 156.34 ms | 717 | 64 | 2435.26 ms |
| 11000000 | 100 | 121.97 ms | 2.47 ms | 14.50 ms | 0.00 ms | 71.31 ms | 216.30 ms | 517.76 ms | 5875 | 562 | 2310.59 ms |
| 11000000 | 1000 | 1178.45 ms | 39.56 ms | 90.58 ms | 0.00 ms | 565.06 ms | 1864.42 ms | 3425.03 ms | 46130 | 4774 | 2276.39 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Prototype flat hash pass |
|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 33.02 GB | 19367564 | 24.1 (35) | 1243 (1779) | 12.0 µs | not run |
