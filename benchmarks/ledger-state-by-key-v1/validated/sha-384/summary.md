| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 10 | 0.40 ms | 0.16 ms | 0.48 ms | 0.20 ms | 32.20 ms | 34.03 ms | 49.83 ms | 346 | 40 | 0.00 ms |
| 11000 | 100 | 3.67 ms | 2.03 ms | 4.21 ms | 1.16 ms | 103.89 ms | 115.21 ms | 182.14 ms | 2165 | 312 | 0.00 ms |
| 11000 | 1000 | 24.95 ms | 14.34 ms | 15.58 ms | 5.44 ms | 393.56 ms | 470.41 ms | 836.33 ms | 11064 | 2232 | 0.00 ms |
| 110000 | 10 | 1.09 ms | 0.33 ms | 1.40 ms | 0.51 ms | 22.12 ms | 25.80 ms | 35.95 ms | 470 | 48 | 0.00 ms |
| 110000 | 100 | 6.05 ms | 2.38 ms | 7.55 ms | 2.29 ms | 102.27 ms | 126.24 ms | 211.68 ms | 3470 | 404 | 0.00 ms |
| 110000 | 1000 | 34.31 ms | 15.26 ms | 32.69 ms | 11.14 ms | 795.89 ms | 899.29 ms | 1739.24 ms | 22050 | 3134 | 0.00 ms |
| 1100000 | 10 | 1.06 ms | 0.25 ms | 1.11 ms | 0.53 ms | 32.39 ms | 35.20 ms | 89.51 ms | 593 | 56 | 0.00 ms |
| 1100000 | 100 | 8.26 ms | 2.63 ms | 9.59 ms | 3.80 ms | 218.36 ms | 241.11 ms | 456.19 ms | 4657 | 481 | 0.00 ms |
| 1100000 | 1000 | 47.44 ms | 16.72 ms | 53.48 ms | 20.84 ms | 1384.66 ms | 1520.27 ms | 2070.45 ms | 34004 | 3959 | 0.00 ms |

| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Prototype flat hash pass |
|---:|---:|---:|---:|---:|---:|---:|
| 11000 | 0.07 GB | 25970 | 14.8 (21) | 798 (1107) | 3.9 µs | 149 ms over 19310 entries, 19.5 MB |
| 110000 | 0.54 GB | 164473 | 17.6 (24) | 932 (1251) | 9.1 µs | 938 ms over 118310 entries, 119.8 MB |
| 1100000 | 4.45 GB | 1514671 | 20.5 (26) | 1074 (1347) | 5.4 µs | 9891 ms over 1108310 entries, 1122.0 MB |
