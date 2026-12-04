| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 0.13 ms | 0.19 ms | 1.16 ms | 0.00 ms | 2.52 ms | 4.28 ms | 6.92 ms | 720 | 64 | 6.05 ms |
| 11000000 | 100 | 0.80 ms | 1.22 ms | 6.33 ms | 0.00 ms | 11.40 ms | 19.74 ms | 42.68 ms | 5868 | 557 | 28.11 ms |
| 11000000 | 1000 | 7.40 ms | 13.56 ms | 48.56 ms | 0.00 ms | 113.86 ms | 187.02 ms | 209.19 ms | 45956 | 4755 | 218.06 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 26.36 GB | 14721866 | 24.0 (33) | 1239 (1683) | 1210 | 9.9 µs | not run |
