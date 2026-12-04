| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 2.23 ms | 0.45 ms | 3.39 ms | 0.00 ms | 22.96 ms | 29.16 ms | 111.90 ms | 717 | 64 | 1169.79 ms |
| 11000000 | 100 | 72.32 ms | 3.56 ms | 96.47 ms | 0.00 ms | 67.24 ms | 251.45 ms | 1119.36 ms | 5875 | 562 | 2267.47 ms |
| 11000000 | 1000 | 608.35 ms | 31.68 ms | 842.10 ms | 0.00 ms | 517.22 ms | 2032.44 ms | 3216.44 ms | 46130 | 4774 | 2373.76 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 32.19 GB | 19367564 | 24.1 (35) | 1243 (1779) | 14.0 µs | not run |
