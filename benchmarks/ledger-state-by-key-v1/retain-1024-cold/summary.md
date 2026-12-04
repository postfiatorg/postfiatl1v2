| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 22.96 ms | 0.42 ms | 65.05 ms | 0.00 ms | 25.67 ms | 146.28 ms | 306.88 ms | 722 | 65 | 4326.04 ms |
| 11000000 | 100 | 213.29 ms | 4.11 ms | 363.88 ms | 0.00 ms | 60.48 ms | 665.05 ms | 1287.81 ms | 5860 | 560 | 3399.06 ms |
| 11000000 | 1000 | 1427.41 ms | 26.78 ms | 2418.66 ms | 0.00 ms | 528.09 ms | 4451.75 ms | 6144.90 ms | 46126 | 4769 | 4070.42 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 32.19 GB | 19131662 | 24.1 (35) | 1243 (1779) | 15.4 µs | not run |
