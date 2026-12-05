| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.14 ms | 0.24 ms | 0.81 ms | 0.24 ms | 21.04 ms | 22.60 ms | 32.08 ms | 346 | 40 | 0.00 ms |
| 11000 | 100 | 1.14 ms | 5.39 ms | 8.72 ms | 1.35 ms | 105.68 ms | 128.01 ms | 576.32 ms | 2165 | 312 | 0.00 ms |
| 11000 | 1000 | 25.10 ms | 36.90 ms | 36.43 ms | 7.90 ms | 429.62 ms | 553.77 ms | 1644.57 ms | 11064 | 2232 | 0.00 ms |
| 110000 | 10 | 0.15 ms | 0.27 ms | 1.19 ms | 0.43 ms | 32.42 ms | 35.70 ms | 52.70 ms | 470 | 48 | 0.00 ms |
| 110000 | 100 | 1.20 ms | 6.20 ms | 16.85 ms | 3.08 ms | 124.46 ms | 160.44 ms | 308.23 ms | 3470 | 404 | 0.00 ms |
| 110000 | 1000 | 21.36 ms | 38.99 ms | 80.33 ms | 15.72 ms | 968.92 ms | 1112.03 ms | 2411.79 ms | 22050 | 3134 | 0.00 ms |
| 1100000 | 10 | 0.22 ms | 0.29 ms | 1.52 ms | 0.59 ms | 40.87 ms | 47.30 ms | 163.33 ms | 593 | 56 | 0.00 ms |
| 1100000 | 100 | 2.65 ms | 6.62 ms | 22.03 ms | 7.95 ms | 223.55 ms | 267.88 ms | 1269.55 ms | 4657 | 481 | 0.00 ms |
| 1100000 | 1000 | 28.28 ms | 49.90 ms | 157.30 ms | 49.95 ms | 1445.63 ms | 1775.03 ms | 4000.89 ms | 34004 | 3959 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Whole-state hash pass (today's method) |
|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25970 | 14.8 (21) | 798 (1107) | 7.6 µs | 325 ms over 19310 entries, 19.5 MB |
| 110000 | 0.54 GB | 164473 | 17.6 (24) | 932 (1251) | 9.2 µs | 1815 ms over 118310 entries, 119.8 MB |
| 1100000 | 4.43 GB | 1514671 | 20.5 (26) | 1074 (1347) | 10.1 µs | 36699 ms over 1108310 entries, 1122.0 MB |
