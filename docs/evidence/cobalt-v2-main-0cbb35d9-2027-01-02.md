## Cobalt v2 Real-Ext4 Verification at Commit `0cbb35d9` (Issue #925 Item #4)

Fresh real-`ext4` measurement on **unmodified `main` commit `0cbb35d9`** carrying both merged PR **#974** (`411d00f4`, 88-byte `final_x_ms` sidecar so `FinalXOnly` blocks no longer rewrite the full snapshot) and merged PR **#973** (`7dfd7843`, per-poll I/O budgets with FIFO priority/stranger queues, byte-aware repeated live-frame charging, and strict frame-prefix validation).

### Environment, Commit, Disk, Machine Load, and Reproduction Command
- **Tested Commit (unmodified production code):** `0cbb35d9adb343ab9af5e29e3e147585e635c236` (`postfiatorg/postfiatl1v2` `main`; ancestors include PR #974 `411d00f4` and PR #973 `7dfd7843`; release build `--release --offline --locked`)
- **Comparison Baselines:**
  - `e066ca43528ac9e77a64a7e3576026af0212b0f9` ([`docs/evidence/cobalt-v2-main-e066ca43-2026-12-31.md`](cobalt-v2-main-e066ca43-2026-12-31.md), PR #968, real `ext4`, pre-PR #964 / pre-#973 / pre-#974)
  - `82ada8a942f0ca9a6a230052c75fe62bd2c613da` ([`docs/evidence/cobalt-v2-load-2026-12-30.md`](cobalt-v2-load-2026-12-30.md), `/tmp` on `tmpfs`, pre-PR #962)
- **Machine:** test machine — 16-core AMD EPYC-Rome (`16` vCPU, 1 thread/core), `30 GiB` RAM, Linux `7.0.0-44-generic` x86_64
- **Disk / Filesystem:** Real **`ext4`** filesystem (`338G` total, `78G` available) via `TMPDIR="$EXT4_TMP"` (`mode 0700`, verified via `stat -c '%a'` and `df -Th "$EXT4_TMP"` prior to the run). Every Cobalt-on scenario recorded strictly positive physical disk writes (`cobalt_io_write_bytes > 0`: `447.5–1,133.2 MB`/honest validator), confirming real `ext4` rather than `tmpfs`.
- **Network / Topology:** Same-host loopback TCP `127.0.0.1` (`6` separate validator sets, each running `postfiat-node transport-validator-node`, `postfiat-node rpc-serve`, and when Cobalt is ON its own `CobaltV2BlockNode` OS process).
- **Machine Load (`/proc/loadavg`, `1m 5m 15m` before -> after each scenario, on `16` vCPU):**
  - `off_20tps`: `11.33 8.01 6.32 -> 10.84 8.93 6.87` (`1m`: `11.33 -> 10.84`)
  - `full_pruned_50_amend_20tps`: `4.66 6.63 6.42 -> 10.67 8.14 6.99` (`1m`: `4.66 -> 10.67`)
  - `full_pruned_100_amend_20tps`: `3.11 3.39 4.76 -> 11.09 6.46 5.73` (`1m`: `3.11 -> 11.09`)
  - `fault_max_flood_20tps`: `9.50 6.46 5.74 -> 10.94 8.07 6.43` (`1m`: `9.50 -> 10.94`)
  - `fault_max_flood_confirmed_20tps`: `9.17 7.91 6.43 -> 13.47 10.08 7.43` (`1m`: `9.17 -> 13.47`)
- **Load & Scenarios:** `125 s` per scenario at `20 tx/s` (`2,500` offered payments across 120 pre-funded ML-DSA-65 senders, 32 client threads; `2` scheduled Cobalt amendments at `t = 15 s` and `t = 75 s` = 1 amendment/min):
  - `off_20tps` (same-box real-`ext4` baseline for exact slowdown deltas)
  - `full_pruned_50_amend_20tps` (`50` finished pruned slots, `4.35 MB` / `4,245.4 KiB` pre-populated v6 snapshot, `898` stored frames)
  - `full_pruned_100_amend_20tps` (`100` finished pruned slots, `8.69 MB` / `8,484.2 KiB` pre-populated v6 snapshot, `1,799` stored frames)
  - `fault_max_flood_20tps` and `fault_max_flood_confirmed_20tps` — **harness equivalence note on unmodified `0cbb35d9`:** in `crates/node/tests/cobalt_v2_load_benchmark.rs` (lines `1169–1174` and `2777–2793`, unchanged since PR #960 `8287d388`), both scenarios select `FaultMode::MaxMessageFlood`, and `run_flooder_worker` unconditionally sends the small `GetKey` confirmation frame (`confirm_frame`) before blasting 4 validly signed `3.50 MiB` `CHECK`s (`3,674,714 B` payload / `3,674,734 B` wire each). Running both unmodified therefore produces **two independent 125 s real-`ext4` confirmed-flood replicates** rather than a separate unconfirmed pre-COB-5-confirmation test (unlike the historical `2026-12-30` `fault_max_flood_20tps` row recorded before `confirm_frame` was added to `run_flooder_worker`). No benchmark harness code was modified for this measurement.
- **Raw JSON artifacts:** `benchmarks/cobalt-v2-main-0cbb35d9-2027-01-02/{off_20tps,full_pruned_50_amend_20tps,full_pruned_100_amend_20tps,fault_max_flood_20tps,fault_max_flood_confirmed_20tps}.json`
- **Exact Reproduction Command (run from repo root on commit `0cbb35d9`):**
```bash
EXT4_TMP=/path/to/ext4-tmp
mkdir -p -m 0700 "$EXT4_TMP"
stat -c '%a %n' "$EXT4_TMP" && df -Th "$EXT4_TMP"
cargo test --release --offline --locked -p postfiat-node \
  --test cobalt_v2_load_benchmark --no-run
sleep 20
TMPDIR="$EXT4_TMP" \
COBALT_LOAD_DURATION_SECS=125 \
COBALT_LOAD_OUT_DIR="$PWD/benchmarks/cobalt-v2-main-0cbb35d9-2027-01-02" \
COBALT_LOAD_SCENARIOS="off_20tps,full_pruned_50_amend_20tps,full_pruned_100_amend_20tps,fault_max_flood_20tps,fault_max_flood_confirmed_20tps" \
cargo test --release --offline --locked -p postfiat-node \
  --test cobalt_v2_load_benchmark run_cobalt_v2_load_benchmark \
  -- --ignored --nocapture
```

### Timestamped Pre-Run Predictions (Recorded Before Running: `2027-01-02T05:52:00Z`)
1. **`off_20tps` (real-`ext4` baseline on `0cbb35d9`):** `2,500/2,500` finalized (`0` refused), ~`400–520` blocks, finality p50 `~550–850 ms`, p95 `~2,500–3,500 ms`, `cobalt_io_write_bytes == 0`, Cobalt CPU `0.0 s`.
2. **`full_pruned_50_amend_20tps` (50 finished pruned slots + 2 amendments, with PR #974 88-byte `final_x` sidecar):** `2,500/2,500` finalized, `2/2` new amendments ratified & listed (`52` total), Cobalt CPU `~10–22 s`/validator, physical Cobalt disk writes ~`15–45 MB`/validator.
3. **`full_pruned_100_amend_20tps` (100 finished pruned slots + 2 amendments, with PR #974 88-byte `final_x` sidecar):** `2,500/2,500` finalized, `2/2` new amendments ratified & listed (`102` total), Cobalt CPU `~12–25 s`/validator (near-flat vs 50 slots), physical Cobalt disk writes ~`25–85 MB`/validator.
4. **`fault_max_flood_20tps` (expected unconfirmed liar flood + 2 amendments):** `2,500/2,500` finalized, `2/2` amendments ratified & listed, Cobalt CPU `~15–28 s`/validator, low physical Cobalt disk writes (`~15–50 MB`/validator).
5. **`fault_max_flood_confirmed_20tps` (confirmed liar flood of 4x 3.50 MiB `CHECK`s + 2 amendments, with PR #973 + #974):** `2,500/2,500` finalized, Cobalt CPU `~15–30 s`/validator, physical Cobalt disk writes `~800–1,400 MB`/validator (~4–5x reduction vs `~4,900 MB` without #974), `1/2` or `2/2` ratified on real `ext4` (up from `0/2` on `e066ca43`).

*Prediction vs. outcome note (predictions above preserved verbatim):*
- `off_20tps` produced `376` blocks (predicted `~400–520`) and finality p50 `896.0 ms` (predicted `~550–850 ms`) under start load `11.33` (right after release compilation settled).
- Populated stores came in well below the pre-run CPU prediction: `3.7–4.0 s` (`50` slots) and `5.5–5.9 s` (`100` slots) vs predicted `10–25 s`. Physical Cobalt disk writes (`447.5–476.8 MB` at `50` slots and `854.4–1,080.5 MB` at `100` slots) were higher than the naive `15–85 MB` guess because each of the 2 scheduled amendments drives ~`94–104` non-`FinalXOnly` vote/CHECK/prune state commits (`~94–100 × 4.35–4.56 MB` at 50 slots; `~94–104 × 8.69–8.89 MB` at 100 slots), keeping total disk writes comparable to pre-`#964` `e066ca43` (`449.4–694.8 MB` and `800.5–949.1 MB`) while avoiding full snapshot rewrites on the ~`250` `FinalXOnly` blocks (which now write `88 B` each).
- `fault_max_flood_20tps` did not behave as an unconfirmed flood because unmodified `main` (`0cbb35d9`) runs the exact same confirmed `run_flooder_worker` for both `fault_max_flood_20tps` and `fault_max_flood_confirmed_20tps` (see harness equivalence note above); both runs reproduced `1/2` ratified, `14.7–21.9 s` Cobalt CPU, and `980.6–1,133.2 MB` physical Cobalt writes, directly inside the confirmed-flood prediction band.

### Five-Scenario Summary & Before/After Comparison (with Machine Load Beside Every Number)
Deltas (`p50 / p95`) are measured against each commit's own `off_20tps` baseline (`537.9 / 2,664.6 ms` on `82ada8a9`/`tmpfs`; `820.1 / 3,318.6 ms` on `e066ca43`/`ext4`; `896.0 / 3,483.8 ms` on `0cbb35d9`/`ext4`). Machine load is `/proc/loadavg` 1-minute load (`before -> after`) on `16` vCPU directly from each run's JSON. Units are explicit: decimal `MB` (`10^6` B) for disk writes and TCP bytes; binary `KiB` (`2^10` B) / `MiB` (`2^20` B) for snapshot size, committed wire, and RSS.

| Scenario | Build & Disk | Machine Load (`1m`: start -> end) | Offered/Acc/Ref/Final (tps) | Blocks (Cobalt Blks) | Finality p50 / p95 | Slowdown vs `off_20tps` (p50 / p95) | Honest Cobalt CPU | Honest Cobalt Disk Writes (`write_bytes`) | Honest Cobalt TCP Sent | Snapshot Size | Max RSS | Listed / Ratified / Pruned |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `off_20tps` | `82ada8a9` (`tmpfs`) | `6.32 -> 6.55` | 2500/2500/0/2500 (19.80) | 550 (0) | 537.9 / 2664.6 ms | baseline | 0.0 s | 0.0 MB | 0.00 MB | 0 KiB | 238–266 MiB | 0 / 0 / 0 |
| `off_20tps` | `e066ca43` (`ext4`) | `6.73 -> 10.02` | 2500/2500/0/2500 (19.54) | 400 (0) | 820.1 / 3318.6 ms | baseline | 0.0 s | 0.0 MB | 0.00 MB | 0 KiB | 243–266 MiB | 0 / 0 / 0 |
| `off_20tps` | **`0cbb35d9` (`ext4`)** | `11.33 -> 10.84` | 2500/2500/0/2500 (19.82) | 376 (0) | 896.0 / 3483.8 ms | baseline | 0.0 s | 0.0 MB | 0.00 MB | 0 KiB | 245–269 MiB | **0 / 0 / 0** |
| `full_pruned_50_amend_20tps` | `82ada8a9` (`tmpfs`) | `3.78 -> 14.46` | 2500/2500/0/2500 (19.81) | 540 (421) | 581.1 / 2742.9 ms | +8.0% / +2.9% | 150.6–151.9 s | 0.0 MB (`tmpfs`) | 0.00 MB | 4283–4422 KiB | 344–365 MiB | 0 / 50 / 50 *(stalled)* |
| `full_pruned_50_amend_20tps` | `e066ca43` (`ext4`) | `4.34 -> 11.25` | 2500/2500/0/2500 (19.57) | 375 (375) | 884.0 / 3305.7 ms | +7.8% / -0.4% | 3.8–4.3 s | 449.4–694.8 MB | 5.77–6.55 MB | 4443–4447 KiB | 318–339 MiB | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | **`0cbb35d9` (`ext4`)** | `4.66 -> 10.67` | 2500/2500/0/2500 (19.78) | 343 (**343**) | 912.9 / 3462.9 ms | **+1.9% / -0.6%** | **3.7–4.0 s** | 447.5–476.8 MB | 3.18–4.08 MB | 4443–4452 KiB | 332–356 MiB | **2 / 52 / 52** |
| `full_pruned_100_amend_20tps` | `82ada8a9` (`tmpfs`) | `3.95 -> 17.99` | 2500/2500/0/2500 (19.80) | 538 (341) | 583.3 / 2649.7 ms | +8.4% / -0.6% | 241.1–242.3 s | 0.0 MB (`tmpfs`) | 0.00 MB | 8508–8787 KiB | 362–422 MiB | 0 / 100 / 100 *(stalled)* |
| `full_pruned_100_amend_20tps` | `e066ca43` (`ext4`) | `4.43 -> 8.49` | 2500/2500/0/2500 (19.67) | 369 (369) | 891.8 / 3257.0 ms | +8.7% / -1.9% | 5.4–6.1 s | 800.5–949.1 MB | 3.06–8.92 MB | 8663–8686 KiB | 355–397 MiB | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | **`0cbb35d9` (`ext4`)** | `3.11 -> 11.09` | 2500/2500/0/2500 (19.75) | 361 (**361**) | 875.0 / 3438.6 ms | **-2.3% / -1.3%** | **5.5–5.9 s** | 854.4–1080.5 MB | 6.27–7.20 MB | 8677–8686 KiB | 386–408 MiB | **2 / 102 / 102** |
| `fault_max_flood_20tps` *(pre-confirm)* | `82ada8a9` (`tmpfs`) | `7.78 -> 9.79` | 2500/2500/0/2500 (19.84) | 536 (530–536) | 606.3 / 3176.7 ms | +12.7% / +19.2% | 23.8–25.3 s | 0.0 MB (`tmpfs`) | 5.88–7.91 MB | 180–578 KiB | 270–328 MiB | 2 / 1–2 / 1–2 |
| `fault_max_flood_20tps` | **`0cbb35d9` (`ext4`, confirmed worker)** | `9.50 -> 10.94` | 2500/2500/0/2500 (19.68) | 389 (**389**) | 916.7 / 3218.3 ms | **+2.3% / -7.6%** | **16.3–20.4 s** | 1033.2–1133.2 MB | 299.24–421.75 MB | 167–11504 KiB | 605–630 MiB | **1 / 1 / 0–1** |
| `fault_max_flood_confirmed_20tps` | `82ada8a9` (`tmpfs`) | `5.92 -> 14.38` | 2500/2500/0/2500 (19.87) | 542 (499–542) | 602.0 / 2762.1 ms | +11.9% / +3.7% | 101.0–225.1 s | 0.0 MB (`tmpfs`) | 0.00 MB | 7245–14445 KiB | 473–711 MiB | 0 / 0 / 0 *(stalled)* |
| `fault_max_flood_confirmed_20tps` | `e066ca43` (`ext4`) | `7.18 -> 11.69` | 2500/2500/0/2500 (19.80) | 388 (388) | 884.7 / 3511.9 ms | +7.9% / +5.8% | 9.1–10.4 s | 772.0–865.9 MB | 72.86–144.38 MB | 7779–7808 KiB | 612–632 MiB | 0 / 0 / 0 |
| `fault_max_flood_confirmed_20tps` | **`0cbb35d9` (`ext4`)** | `9.17 -> 13.47` | 2500/2500/0/2500 (19.82) | 358 (**358**) | 899.5 / 3435.4 ms | **+0.4% / -1.4%** | **14.7–21.9 s** | 980.6–1053.3 MB | 230.48–451.49 MB | 167 KiB | 587–646 MiB | **1 / 1 / 1** |

### Per-Validator Breakdown at Commit `0cbb35d9` (Real `ext4`)
| Scenario | Machine Load (`1m`) | Validator | Chain CPU | Cobalt CPU | Cobalt Blocks | Cobalt Disk Writes (`write_bytes`) | Cobalt TCP Sent | Committed Wire | Snapshot | Max RSS | Charge Drops / Dups | Listed / Ratified / Pruned |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `off_20tps` | `11.33 -> 10.84` | `validator-0` | 86.0 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 245 MiB | 0 / 0 | 0 / 0 / 0 |
| `off_20tps` | `11.33 -> 10.84` | `validator-1` | 88.5 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 269 MiB | 0 / 0 | 0 / 0 / 0 |
| `off_20tps` | `11.33 -> 10.84` | `validator-2` | 83.1 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 269 MiB | 0 / 0 | 0 / 0 / 0 |
| `off_20tps` | `11.33 -> 10.84` | `validator-3` | 82.3 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 255 MiB | 0 / 0 | 0 / 0 / 0 |
| `off_20tps` | `11.33 -> 10.84` | `validator-4` | 83.2 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 252 MiB | 0 / 0 | 0 / 0 / 0 |
| `off_20tps` | `11.33 -> 10.84` | `validator-5` | 87.1 s | 0.0 s | 0 | 0.0 MB | 0.00 MB | 0.0 KiB | 0 KiB | 246 MiB | 0 / 0 | 0 / 0 / 0 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-0` | 80.0 s | 4.0 s | 343 | 468.8 MB | 3.38 MB | 1089.0 KiB | 4443 KiB | 340 MiB | 0 / 364 | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-1` | 86.9 s | 3.7 s | 343 | 447.5 MB | 3.24 MB | 1041.1 KiB | 4443 KiB | 356 MiB | 0 / 422 | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-2` | 82.0 s | 4.0 s | 343 | 461.7 MB | 3.91 MB | 1041.1 KiB | 4447 KiB | 332 MiB | 0 / 442 | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-3` | 80.3 s | 3.7 s | 343 | 447.5 MB | 4.08 MB | 1041.1 KiB | 4443 KiB | 345 MiB | 0 / 445 | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-4` | 89.4 s | 3.9 s | 343 | 468.6 MB | 3.35 MB | 1041.1 KiB | 4447 KiB | 341 MiB | 0 / 532 | 2 / 52 / 52 |
| `full_pruned_50_amend_20tps` | `4.66 -> 10.67` | `validator-5` | 82.3 s | 3.8 s | 343 | 476.8 MB | 3.18 MB | 1041.1 KiB | 4452 KiB | 346 MiB | 0 / 363 | 2 / 52 / 52 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-0` | 84.4 s | 5.6 s | 361 | 854.4 MB | 6.32 MB | 1089.0 KiB | 8681 KiB | 391 MiB | 0 / 933 | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-1` | 81.1 s | 5.6 s | 361 | 1080.5 MB | 6.48 MB | 920.5 KiB | 8686 KiB | 408 MiB | 0 / 928 | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-2` | 83.7 s | 5.5 s | 361 | 867.5 MB | 7.20 MB | 1041.1 KiB | 8686 KiB | 402 MiB | 0 / 720 | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-3` | 83.3 s | 5.8 s | 361 | 951.3 MB | 6.87 MB | 1041.1 KiB | 8686 KiB | 386 MiB | 0 / 769 | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-4` | 84.7 s | 5.9 s | 361 | 902.8 MB | 6.27 MB | 1041.1 KiB | 8686 KiB | 400 MiB | 0 / 1193 | 2 / 102 / 102 |
| `full_pruned_100_amend_20tps` | `3.11 -> 11.09` | `validator-5` | 81.7 s | 5.6 s | 361 | 869.2 MB | 6.68 MB | 1041.1 KiB | 8677 KiB | 397 MiB | 0 / 1000 | 2 / 102 / 102 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-0` | 89.0 s | 16.3 s | 389 | 1033.2 MB | 321.21 MB | 781.0 KiB | 167 KiB | 605 MiB | 28 / 1333 | 1 / 1 / 1 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-1` | 82.3 s | 19.4 s | 389 | 1128.9 MB | 299.24 MB | 733.3 KiB | 167 KiB | 615 MiB | 43 / 1557 | 1 / 1 / 1 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-2` | 87.2 s | 20.4 s | 389 | 1034.7 MB | 421.75 MB | 733.0 KiB | 167 KiB | 630 MiB | 45 / 1405 | 1 / 1 / 1 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-3` | 88.4 s | 18.3 s | 389 | 1055.5 MB | 340.32 MB | 733.3 KiB | 167 KiB | 615 MiB | 36 / 1553 | 1 / 1 / 1 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-4` | 80.7 s | 20.3 s | 389 | 1133.2 MB | 389.23 MB | 756.9 KiB | 11504 KiB | 613 MiB | 44 / 1875 | 1 / 1 / 0 |
| `fault_max_flood_20tps` | `9.50 -> 10.94` | `validator-5` *(flooder)* | 70.8 s | 129.2 s | 0 | 0.0 MB | 2.46 MB | 19191872.5 KiB* | 0 KiB | 508 MiB | 0 / 0 | 0 / 0 / 0 (`5348` frames / `18742.1 MiB` (`19652.5 MB`) / `208` recon) |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-0` | 90.7 s | 14.7 s | 358 | 1015.7 MB | 230.48 MB | 660.6 KiB | 167 KiB | 646 MiB | 25 / 854 | 1 / 1 / 1 |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-1` | 84.7 s | 20.3 s | 358 | 1053.3 MB | 451.49 MB | 733.3 KiB | 167 KiB | 597 MiB | 50 / 1405 | 1 / 1 / 1 |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-2` | 87.7 s | 19.7 s | 358 | 980.6 MB | 301.85 MB | 733.0 KiB | 167 KiB | 644 MiB | 43 / 1606 | 1 / 1 / 1 |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-3` | 83.1 s | 20.1 s | 358 | 1038.7 MB | 390.57 MB | 733.3 KiB | 167 KiB | 596 MiB | 46 / 1409 | 1 / 1 / 1 |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-4` | 79.9 s | 21.9 s | 358 | 1008.2 MB | 338.79 MB | 733.3 KiB | 167 KiB | 587 MiB | 52 / 1517 | 1 / 1 / 1 |
| `fault_max_flood_confirmed_20tps` | `9.17 -> 13.47` | `validator-5` *(flooder)* | 67.4 s | 128.0 s | 0 | 0.0 MB | 0.00 MB | 20975410.4 KiB* | 0 KiB | 496 MiB | 0 / 0 | 0 / 0 / 0 (`5845` frames / `20483.8 MiB` (`21478.8 MB`) / `227` recon) |

*\*Note: for the flooder (`validator-5`), `cobalt_committed_wire_bytes` reports `flood_bytes_sent` (`19,652,477,432 B` in `fault_max_flood_20tps`; `21,478,820,230 B` in `fault_max_flood_confirmed_20tps`) rather than committed honest Cobalt frames.*

### Key Findings & Quantitative Basis for Spec Follow-Up
1. **PR #974 (`final_x_ms` 88-byte sidecar) keeps populated-store writes comparable to pre-`#964` `e066ca43` on real `ext4`:**
   - `full_pruned_50_amend_20tps` (`Load 1m: 4.66 -> 10.67`): `2,500/2,500` payments final (`19.78 tx/s`), finality `+1.9% / -0.6%` vs `off_20tps`, `3.7–4.0 s` Cobalt CPU (`100%` of `343` blocks tracked), **`447.5–476.8 MB`** physical Cobalt disk writes (comparable to pre-`#964` `e066ca43`'s `449.4–694.8 MB` and avoiding full snapshot rewrites on the ~`250` `FinalXOnly` blocks), and **`2/2` new amendments ratified & pruned (`52/52`)**.
   - `full_pruned_100_amend_20tps` (`Load 1m: 3.11 -> 11.09`): `2,500/2,500` payments final (`19.75 tx/s`), finality `-2.3% / -1.3%` vs `off_20tps` (note `off_20tps` started at higher `1m` load `11.33` vs `3.11–9.50` across the Cobalt-on runs, which contributes to the small/negative deltas), `5.5–5.9 s` Cobalt CPU (`100%` of `361` blocks tracked), **`854.4–1,080.5 MB`** physical Cobalt disk writes (comparable to pre-`#964` `e066ca43`'s `800.5–949.1 MB`, avoiding full rewrites on the ~`250` `FinalXOnly` blocks), and **`2/2` new amendments ratified & pruned (`102/102`)**.
2. **PR #973 + PR #974 restore confirmed-flood ratification and pruning from `0/2` (`e066ca43`) to `1/2` (`0cbb35d9`) on real `ext4`, keeping L1 payment finality well inside `< +20%` (`+0.4%` to `+2.3%` p50, `-1.4%` to `-7.6%` p95):**
   - Across both confirmed-flood runs (`fault_max_flood_20tps`, `Load 1m: 9.50 -> 10.94`; `fault_max_flood_confirmed_20tps`, `Load 1m: 9.17 -> 13.47`), all `2,500/2,500` payments finalized (`19.68` and `19.82 tx/s`, finality `+2.3% / -7.6%` and `+0.4% / -1.4%` vs `off_20tps`), honest validators enforced COB-20 duplicate charging (`28–45` and `25–52` `charge_drops`/honest validator vs `0` on `e066ca43`), and slot 1 ratified and pruned on disk (`snapshot` shrank from `7,779–7,808 KiB` stuck on `e066ca43` to **`167 KiB`** on `5/5` honest validators in `fault_max_flood_confirmed_20tps` and `4/5` in `fault_max_flood_20tps`).
3. **Why amendment #2 (`t = 75 s`) still misses the `125 s` cutoff on real `ext4` — measuring the two intentionally deferred spec effects:**
   - **Effect A — Reconnect resets a member's COB-20 points to zero:** Because PR #973 unblocked the `64 KiB` socket drain and enforced byte-aware duplicate drops (`25–52` drops/honest validator), `validator-5` was disconnected and immediately reconnected **`208` times** (`fault_max_flood_20tps`, `1.66` reconnects/s) and **`227` times** (`fault_max_flood_confirmed_20tps`, `1.82` reconnects/s) — vs `53` reconnects on `e066ca43` (`3.9–4.3×` more reconnects). Starting each reconnect at zero points allowed `validator-5` to push **`5,348` frames (`19,652.5 MB`)** and **`5,845` frames (`21,478.8 MB`)** over `125 s` (`4.3–4.7×` `e066ca43`'s `1,250` frames / `4,593.4 MB`), lifting honest Cobalt CPU from `9.1–10.4 s` (`e066ca43`) to `14.7–21.9 s` (`0cbb35d9`).
   - **Effect B — Large `CHECK`s re-exchanged on the `10 s` periodic sync (`230.5–451.5 MB` Cobalt TCP + `980.6–1,133.2 MB` `ext4` writes per honest validator):** While the liar's `3.50 MiB` `CHECK`s remain live in an open slot, honest validators re-send them across peer reconnects / `10 s` sync cycles (`299.24–421.75 MB`, mean `354.35 MB` in `fault_max_flood_20tps`; `230.48–451.49 MB`, mean `342.64 MB` in `fault_max_flood_confirmed_20tps` — **`97–101×`** the `3.52 MB` 6-validator mean in `full_pruned_50_amend_20tps` and **`52–53×`** the `6.63 MB` mean in `full_pruned_100_amend_20tps`), and every non-`FinalXOnly` state commit while those `CHECK`s sit in the store rewrites them to real `ext4` (`1,033.2–1,133.2 MB` and `980.6–1,053.3 MB`/honest validator, `5.39 GB` and `5.10 GB` aggregate across 5 honest validators in `125 s`).
   - Both effects are intentionally left unchanged in code and will be proposed next as specification text with these measured numbers.
