| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 6.61 ms | 0.29 ms | 19.90 ms | 0.00 ms | 7.48 ms | 34.41 ms | 54.68 ms | 714 | 64 | 0.00 ms |
| 11000000 | 100 | 39.48 ms | 2.06 ms | 105.77 ms | 0.00 ms | 41.20 ms | 186.54 ms | 322.21 ms | 5839 | 561 | 0.00 ms |
| 11000000 | 1000 | 275.11 ms | 19.81 ms | 631.32 ms | 0.00 ms | 254.13 ms | 1177.51 ms | 1623.57 ms | 46001 | 4773 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 27.90 GB | 14733440 | 23.9 (33) | 1233 (1683) | 1209 | 15.8 µs | not run |
