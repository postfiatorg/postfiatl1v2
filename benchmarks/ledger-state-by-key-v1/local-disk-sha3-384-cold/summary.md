| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 5.43 ms | 0.23 ms | 18.30 ms | 2.93 ms | 6.59 ms | 34.19 ms | 48.08 ms | 714 | 65 | 0.00 ms |
| 11000000 | 100 | 40.88 ms | 2.05 ms | 104.74 ms | 20.28 ms | 45.94 ms | 219.50 ms | 284.75 ms | 5868 | 562 | 0.00 ms |
| 11000000 | 1000 | 274.22 ms | 15.30 ms | 556.88 ms | 130.24 ms | 299.93 ms | 1278.31 ms | 1698.56 ms | 46058 | 4771 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 26.36 GB | 14733444 | 23.8 (31) | 1229 (1587) | 1208 | 19.0 µs | not run |
