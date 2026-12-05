| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.68 ms | 0.24 ms | 0.74 ms | 0.00 ms | 27.32 ms | 28.65 ms | 47.12 ms | 346 | 40 | 0.00 ms |
| 11000 | 100 | 3.48 ms | 1.80 ms | 4.19 ms | 0.00 ms | 78.18 ms | 94.82 ms | 274.27 ms | 2166 | 311 | 0.00 ms |
| 11000 | 1000 | 22.60 ms | 15.36 ms | 19.18 ms | 0.00 ms | 327.10 ms | 393.26 ms | 896.99 ms | 11219 | 2242 | 0.00 ms |
| 110000 | 10 | 1.45 ms | 0.43 ms | 2.12 ms | 0.00 ms | 19.77 ms | 24.15 ms | 38.25 ms | 470 | 49 | 0.00 ms |
| 110000 | 100 | 7.51 ms | 2.76 ms | 9.89 ms | 0.00 ms | 108.73 ms | 129.73 ms | 246.45 ms | 3452 | 402 | 0.00 ms |
| 110000 | 1000 | 48.76 ms | 18.61 ms | 48.35 ms | 0.00 ms | 768.92 ms | 903.59 ms | 1697.51 ms | 22092 | 3158 | 0.00 ms |
| 1100000 | 10 | 0.94 ms | 0.21 ms | 1.31 ms | 0.00 ms | 30.23 ms | 32.61 ms | 44.80 ms | 600 | 56 | 0.00 ms |
| 1100000 | 100 | 10.08 ms | 2.93 ms | 12.68 ms | 0.00 ms | 188.80 ms | 211.63 ms | 271.98 ms | 4658 | 480 | 0.00 ms |
| 1100000 | 1000 | 67.11 ms | 20.17 ms | 77.83 ms | 0.00 ms | 1342.21 ms | 1623.46 ms | 2672.63 ms | 34101 | 3955 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Prototype flat hash pass |
|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25959 | 14.9 (25) | 801 (1299) | 9.0 µs | not run |
| 110000 | 0.54 GB | 164773 | 17.4 (28) | 922 (1443) | 13.2 µs | not run |
| 1100000 | 4.31 GB | 1514739 | 20.7 (27) | 1077 (1395) | 9.4 µs | not run |
