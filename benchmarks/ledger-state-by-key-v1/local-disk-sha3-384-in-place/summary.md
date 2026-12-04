| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.02 ms | 0.15 ms | 0.44 ms | 0.00 ms | 3.39 ms | 3.98 ms | 5.53 ms | 347 | 40 | 0.00 ms |
| 11000 | 100 | 0.13 ms | 1.29 ms | 2.50 ms | 0.00 ms | 9.57 ms | 13.40 ms | 22.29 ms | 2166 | 311 | 0.00 ms |
| 11000 | 1000 | 0.85 ms | 12.14 ms | 10.19 ms | 0.00 ms | 44.02 ms | 68.34 ms | 88.74 ms | 11245 | 2243 | 0.00 ms |
| 110000 | 10 | 0.02 ms | 0.11 ms | 0.47 ms | 0.00 ms | 2.57 ms | 3.24 ms | 4.12 ms | 471 | 49 | 0.00 ms |
| 110000 | 100 | 0.20 ms | 1.11 ms | 3.73 ms | 0.00 ms | 15.52 ms | 21.12 ms | 41.47 ms | 3458 | 402 | 0.00 ms |
| 110000 | 1000 | 1.33 ms | 9.69 ms | 19.90 ms | 0.00 ms | 91.20 ms | 124.14 ms | 149.28 ms | 22096 | 3161 | 0.00 ms |
| 1100000 | 10 | 0.11 ms | 0.14 ms | 0.93 ms | 0.00 ms | 6.99 ms | 8.18 ms | 15.84 ms | 601 | 57 | 0.00 ms |
| 1100000 | 100 | 0.68 ms | 1.27 ms | 5.60 ms | 0.00 ms | 27.00 ms | 34.99 ms | 61.84 ms | 4660 | 480 | 0.00 ms |
| 1100000 | 1000 | 5.36 ms | 14.93 ms | 40.21 ms | 0.00 ms | 198.28 ms | 260.97 ms | 321.68 ms | 34102 | 3956 | 0.00 ms |
| 11000000 | 10 | 0.15 ms | 0.20 ms | 1.57 ms | 0.00 ms | 7.97 ms | 9.97 ms | 23.27 ms | 709 | 64 | 0.00 ms |
| 11000000 | 100 | 1.52 ms | 1.86 ms | 11.21 ms | 0.00 ms | 45.79 ms | 60.57 ms | 87.79 ms | 5864 | 558 | 0.00 ms |
| 11000000 | 1000 | 11.78 ms | 20.91 ms | 83.24 ms | 0.00 ms | 272.93 ms | 378.12 ms | 433.02 ms | 45947 | 4754 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25959 | 14.9 (25) | 801 (1299) | 773 | 7.5 µs | not run |
| 110000 | 0.27 GB | 164773 | 17.4 (28) | 922 (1443) | 893 | 14.2 µs | not run |
| 1100000 | 4.29 GB | 1514739 | 20.7 (27) | 1077 (1395) | 1049 | 12.2 µs | not run |
| 11000000 | 28.98 GB | 14721863 | 24.0 (35) | 1236 (1779) | 1210 | 9.8 µs | not run |
