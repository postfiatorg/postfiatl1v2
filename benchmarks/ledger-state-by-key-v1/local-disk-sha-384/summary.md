| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.01 ms | 0.06 ms | 0.20 ms | 0.13 ms | 3.45 ms | 3.84 ms | 4.82 ms | 346 | 41 |
| 11000 | 100 | 0.08 ms | 0.54 ms | 1.29 ms | 0.76 ms | 8.70 ms | 11.35 ms | 20.22 ms | 2173 | 313 |
| 11000 | 1000 | 1.04 ms | 6.87 ms | 8.05 ms | 4.74 ms | 46.73 ms | 66.63 ms | 109.78 ms | 11089 | 2236 |
| 110000 | 10 | 0.04 ms | 0.18 ms | 0.83 ms | 0.59 ms | 3.81 ms | 5.54 ms | 7.74 ms | 470 | 49 |
| 110000 | 100 | 0.16 ms | 0.65 ms | 2.16 ms | 1.36 ms | 14.59 ms | 18.93 ms | 61.52 ms | 3472 | 405 |
| 110000 | 1000 | 1.31 ms | 6.54 ms | 15.25 ms | 9.26 ms | 94.82 ms | 131.21 ms | 155.02 ms | 22061 | 3136 |
| 1100000 | 10 | 0.10 ms | 0.14 ms | 0.74 ms | 0.57 ms | 7.80 ms | 8.70 ms | 12.66 ms | 596 | 57 |
| 1100000 | 100 | 0.53 ms | 0.76 ms | 3.26 ms | 2.34 ms | 23.19 ms | 30.22 ms | 42.48 ms | 4660 | 481 |
| 1100000 | 1000 | 4.28 ms | 8.42 ms | 24.15 ms | 18.08 ms | 199.19 ms | 255.00 ms | 295.72 ms | 34005 | 3960 |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Compact proof bytes, mean | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25970 | 14.8 (21) | 798 (1107) | 772 | 3.8 µs | 72 ms over 19310 entries, 19.5 MB |
| 110000 | 0.27 GB | 164473 | 17.6 (24) | 932 (1251) | 902 | 10.1 µs | 468 ms over 118310 entries, 119.8 MB |
| 1100000 | 4.29 GB | 1514671 | 20.5 (26) | 1074 (1347) | 1052 | 5.4 µs | 5641 ms over 1108310 entries, 1122.0 MB |
