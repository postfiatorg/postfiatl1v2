| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 10 | 0.10 ms | 0.16 ms | 1.36 ms | 0.00 ms | 3.46 ms | 5.12 ms | 6.84 ms | 714 | 64 |
| 11000000 | 100 | 1.78 ms | 1.59 ms | 9.00 ms | 0.00 ms | 14.43 ms | 26.35 ms | 54.40 ms | 5839 | 561 |
| 11000000 | 1000 | 13.98 ms | 16.56 ms | 67.76 ms | 0.00 ms | 100.38 ms | 198.59 ms | 286.37 ms | 46001 | 4773 |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000000 | 28.32 GB | 14883697 | 23.9 (33) | 1233 (1683) | 1209 | 9.8 µs | not run |
