# Validated rerun machine and process observations

Shared 32-thread AMD EPYC (16 cores), 122 GiB RAM, Linux 6.8.0-55-generic, attached ext4 cloud volume. rustc 1.95.0 and redb 4.2.0. One configuration at a time. The commands, cache, workload and durability options are in the parent README. The main store continued into retained warm and cold. Physical stores were deleted after their final use.

| Configuration | Process elapsed (s) | Peak RSS (KiB) |
|---|---:|---:|
| main | 5257.91 | 2766832 |
| retain-1024-warm | 1935.44 | 1142204 |
| retain-1024-cold | 591.28 | 1104108 |
| sha-384 | 247.63 | 1747164 |
| in-place | 210.24 | 1725736 |

Bulk load, measured groups and retained warmup progress follow. Times in the main log include concurrent host activity.

```text
main
loaded 11000 entries in 0.4 s
measured 11000 entries, 10 touched per block (prune_after median nodes: 0)
measured 11000 entries, 100 touched per block (prune_after median nodes: 0)
measured 11000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 110000 entries in 3.9 s
measured 110000 entries, 10 touched per block (prune_after median nodes: 0)
measured 110000 entries, 100 touched per block (prune_after median nodes: 0)
measured 110000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 1100000 entries in 177.6 s
measured 1100000 entries, 10 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 100 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 11000000 entries in 3105.2 s
measured 11000000 entries, 10 touched per block (prune_after median nodes: 0)
measured 11000000 entries, 100 touched per block (prune_after median nodes: 0)
measured 11000000 entries, 1000 touched per block (prune_after median nodes: 0)
retain-1024-warm
loaded 11008310 entries in 0.0 s
warmed up with 1024 blocks of 1000 writes in 1645.4 s
measured 11000000 entries, 10 touched per block (prune_after median nodes: 4414)
measured 11000000 entries, 100 touched per block (prune_after median nodes: 4420)
measured 11000000 entries, 1000 touched per block (prune_after median nodes: 4416)
retain-1024-cold
loaded 11272620 entries in 0.0 s
measured 11000000 entries, 10 touched per block (prune_after median nodes: 4422)
measured 11000000 entries, 100 touched per block (prune_after median nodes: 4422)
measured 11000000 entries, 1000 touched per block (prune_after median nodes: 4424)
sha-384
loaded 11000 entries in 0.4 s
measured 11000 entries, 10 touched per block (prune_after median nodes: 0)
measured 11000 entries, 100 touched per block (prune_after median nodes: 0)
measured 11000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 110000 entries in 3.0 s
measured 110000 entries, 10 touched per block (prune_after median nodes: 0)
measured 110000 entries, 100 touched per block (prune_after median nodes: 0)
measured 110000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 1100000 entries in 123.5 s
measured 1100000 entries, 10 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 100 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 1000 touched per block (prune_after median nodes: 0)
in-place
loaded 11000 entries in 0.4 s
measured 11000 entries, 10 touched per block (prune_after median nodes: 0)
measured 11000 entries, 100 touched per block (prune_after median nodes: 0)
measured 11000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 110000 entries in 3.3 s
measured 110000 entries, 10 touched per block (prune_after median nodes: 0)
measured 110000 entries, 100 touched per block (prune_after median nodes: 0)
measured 110000 entries, 1000 touched per block (prune_after median nodes: 0)
loaded 1100000 entries in 94.9 s
measured 1100000 entries, 10 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 100 touched per block (prune_after median nodes: 0)
measured 1100000 entries, 1000 touched per block (prune_after median nodes: 0)
```
