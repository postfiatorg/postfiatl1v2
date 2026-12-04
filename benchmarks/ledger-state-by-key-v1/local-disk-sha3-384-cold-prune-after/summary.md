| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 5.16 ms | 0.15 ms | 14.36 ms | 0.00 ms | 2.30 ms | 21.82 ms | 48.49 ms | 712 | 63 | 6.45 ms |
| 11000000 | 100 | 38.57 ms | 2.17 ms | 103.90 ms | 0.00 ms | 15.14 ms | 156.87 ms | 230.67 ms | 5867 | 563 | 48.04 ms |
| 11000000 | 1000 | 287.84 ms | 21.62 ms | 564.47 ms | 0.00 ms | 122.05 ms | 1005.78 ms | 1393.98 ms | 46069 | 4771 | 324.33 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 26.36 GB | 14744972 | 24.0 (30) | 1236 (1539) | 1211 | 25.7 µs | not run |
