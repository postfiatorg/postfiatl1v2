| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.03 ms | 0.14 ms | 0.37 ms | 0.21 ms | 13.99 ms | 14.63 ms | 19.83 ms | 347 | 40 |
| 11000 | 100 | 0.19 ms | 2.06 ms | 4.03 ms | 1.72 ms | 74.78 ms | 82.49 ms | 105.35 ms | 2166 | 311 |
| 11000 | 1000 | 1.34 ms | 20.07 ms | 17.17 ms | 5.01 ms | 307.73 ms | 352.10 ms | 418.31 ms | 11245 | 2243 |
| 110000 | 10 | 0.03 ms | 0.17 ms | 0.58 ms | 0.31 ms | 18.49 ms | 19.54 ms | 37.35 ms | 471 | 49 |
| 110000 | 100 | 0.30 ms | 2.18 ms | 6.48 ms | 3.14 ms | 103.43 ms | 115.62 ms | 274.06 ms | 3458 | 402 |
| 110000 | 1000 | 2.09 ms | 21.13 ms | 23.21 ms | 9.65 ms | 737.03 ms | 792.20 ms | 964.65 ms | 22096 | 3161 |
| 1100000 | 10 | 0.12 ms | 0.24 ms | 1.14 ms | 0.72 ms | 24.64 ms | 26.91 ms | 35.15 ms | 601 | 57 |
| 1100000 | 100 | 0.93 ms | 2.34 ms | 9.05 ms | 4.64 ms | 190.05 ms | 204.72 ms | 996.87 ms | 4660 | 480 |
| 1100000 | 1000 | 6.39 ms | 17.79 ms | 29.53 ms | 18.55 ms | 1177.21 ms | 1254.78 ms | 2006.47 ms | 34102 | 3956 |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25959 | 14.9 (25) | 801 (1299) | 773 | 14.4 µs | 73 ms over 19310 entries, 19.5 MB |
| 110000 | 0.27 GB | 164773 | 17.4 (28) | 922 (1443) | 893 | 18.1 µs | 505 ms over 118310 entries, 119.8 MB |
| 1100000 | 4.29 GB | 1514739 | 20.7 (27) | 1077 (1395) | 1049 | 19.6 µs | 5633 ms over 1108310 entries, 1122.0 MB |
