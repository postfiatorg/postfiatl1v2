| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.13 ms | 0.29 ms | 0.96 ms | 0.00 ms | 21.54 ms | 22.99 ms | 58.89 ms | 346 | 40 | 0.00 ms |
| 11000 | 100 | 1.10 ms | 6.45 ms | 9.27 ms | 0.00 ms | 84.48 ms | 99.86 ms | 125.92 ms | 2166 | 311 | 0.00 ms |
| 11000 | 1000 | 15.79 ms | 27.48 ms | 32.77 ms | 0.00 ms | 376.27 ms | 467.36 ms | 669.75 ms | 11219 | 2242 | 0.00 ms |
| 110000 | 10 | 0.15 ms | 0.31 ms | 1.42 ms | 0.00 ms | 24.37 ms | 27.04 ms | 45.86 ms | 470 | 49 | 0.00 ms |
| 110000 | 100 | 1.19 ms | 4.43 ms | 10.96 ms | 0.00 ms | 114.24 ms | 132.23 ms | 274.36 ms | 3452 | 402 | 0.00 ms |
| 110000 | 1000 | 21.52 ms | 51.29 ms | 87.25 ms | 0.00 ms | 802.40 ms | 964.11 ms | 1407.07 ms | 22092 | 3158 | 0.00 ms |
| 1100000 | 10 | 0.23 ms | 0.32 ms | 4.27 ms | 0.00 ms | 41.06 ms | 47.87 ms | 238.76 ms | 600 | 56 | 0.00 ms |
| 1100000 | 100 | 1.80 ms | 3.96 ms | 18.15 ms | 0.00 ms | 184.56 ms | 213.98 ms | 292.10 ms | 4658 | 480 | 0.00 ms |
| 1100000 | 1000 | 15.69 ms | 31.12 ms | 95.08 ms | 0.00 ms | 1169.77 ms | 1340.31 ms | 2082.17 ms | 34101 | 3955 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25959 | 14.9 (25) | 801 (1299) | 9.7 µs | not run |
| 110000 | 0.54 GB | 164773 | 17.4 (28) | 922 (1443) | 11.9 µs | not run |
| 1100000 | 4.34 GB | 1514739 | 20.7 (27) | 1077 (1395) | 13.3 µs | not run |
