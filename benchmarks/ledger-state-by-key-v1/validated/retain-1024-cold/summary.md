| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 111.41 ms | 0.49 ms | 3.32 ms | 0.00 ms | 26.05 ms | 145.86 ms | 292.08 ms | 722 | 65 | 4478.35 ms |
| 11000000 | 100 | 587.48 ms | 4.68 ms | 25.74 ms | 0.00 ms | 76.20 ms | 700.59 ms | 1179.71 ms | 5860 | 560 | 3876.98 ms |
| 11000000 | 1000 | 3971.00 ms | 28.81 ms | 94.87 ms | 0.00 ms | 598.87 ms | 4791.32 ms | 6767.09 ms | 46126 | 4769 | 4837.29 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Prototype flat hash pass |
|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 33.02 GB | 19131662 | 24.1 (35) | 1243 (1779) | 17.1 µs | not run |
