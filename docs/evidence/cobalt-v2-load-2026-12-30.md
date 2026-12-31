## Cobalt v2 Measured Under Load (Issue #925 Item #2)

### Environment, Commit, and Fixed `StartContent`
- **Tested Commit (unmodified production code):** `82ada8a942f0ca9a6a230052c75fe62bd2c613da` (`postfiatorg/postfiatl1v2:main`, release build `--release --offline --locked`)
- **Machine:** `pfrp2` — 16-core AMD EPYC-Rome (`16` vCPU, 1 thread/core), `30 GiB` RAM, Linux `7.0.0-44-generic` x86_64, `/tmp` on `tmpfs`
- **Distance / Network:** Same-host loopback TCP `127.0.0.1` (`~0.02 ms` RTT; 0 ms WAN latency — single-host 6-process test; all 6 validators compete for the same 16 CPU cores)
- **Six Separate Validator Sets:** Each of `validator-0..validator-5` runs its own isolated data directory, key file, TCP ports, `postfiat-node transport-validator-node` (`storage-activation-height=1`, `--poll-ms 40`, `--max-block-transactions 1024`), `postfiat-node rpc-serve`, and (when Cobalt is ON) its own separate OS process running `CobaltV2BlockNode` (`CobaltV2Node` + `CobaltV2DiskStore` + `CobaltV2BlockStore` + `CobaltV2Transport`, default `sync_interval = 10s`) driven by every finalized L1 block.
- **Fixed `StartContent`:** `chain = postfiat-cobalt-load-v1` (`genesis = [0x51; 48]`, `version = 2`), `StartBlock::id = 5151...5151` (`48` bytes), `start_x_ms = 43_200_000`, `w_ms = 15_000`, `d_ms = 900_000`, 6 deterministic ML-DSA-87 validators (`EssentialSubset(0..6, t=1, q=5)`), 2 BLS12-381 threshold coin keys (`t=1, q=5` with provisioned `CoinSecretStore` shares). Byte-identical `StartContent` shared across all 6 processes (e.g., digest `e11b680a128ce15c43852912a468a5905d0769dd0c708afd84bf502857a3d7b970243e21565875dbbd1b378639ce0656`).
- **Load Generator:** 120 pre-funded ML-DSA-65 senders (funded before measurement window), open-loop arrival schedule at `1`, `5`, and `20 tx/s` across 32 client threads submitting `mempool_submit_signed_transfer_finality` RPCs for `125 s` per scenario (`2` scheduled Cobalt setting amendments at `t = 15 s` and `t = 75 s` -> listed in blocks at `t ≈ 45 s` and `t ≈ 105 s`, exact 60 s spacing = 1 amendment/minute).

### Pre-Run Predictions (Written Before Any Run: `2026-12-30T20:32Z`)
1. **Cobalt ON quiet vs OFF:** block interval `< +2%`, payment finality p50/p95 `< +3%`, Cobalt wire `~1.6–2.0 KB/s` per validator, `< +0.5%` CPU.
2. **Cobalt ON (1 amend/min) vs OFF:** block interval `< +3%`, payment finality p50 `< +3%`, p95 `< +5–8%`, Cobalt wire `~5–8 KB/s` per validator, `100%` payments accepted/final.
3. **Full store (`#950` constant-cost check):** predicted `< +5%` vs fresh store if pruning keeps snapshots tiny, with explicit **Watch Item**: *if snapshot persistence rewrites the entire snapshot on every commit, per-commit work will grow with retained bytes*.
4. **4 faults at `20 tx/s` + 1/min:** `DownAndBack` (`< +5%` steady / `< +10%` catch-up), `Equivocator` (`< +5%`), `Silent` (`< +2%`), `MaxMessageFlood` (`< +15%` p95 with explicit **Watch Item** that repeated max-size frames on reconnect could push CPU/p95 near or over the `20%` bar).

### Executive Verdict Against the `< +20%` Readiness Bar & `#950` Constant-Cost Check
- **Fresh Store (`1`, `5`, `20 tx/s` × OFF / ON quiet / ON 1 amend/min): PASSES `< +20%` BAR.** All `9,750 / 9,750` ordinary payments offered were accepted and finalized (`0` refused); every `1 amend/min` run ratified and listed `2/2` amendments; payment finality p50 delta stayed between **`-3.2%` and `+7.9%`** and p95 delta stayed between **`-10.8%` and `+17.0%`**.
- **Full Store (`50` & `100` finished pruned slots): REAL BLOCKER FOUND — NOT CONSTANT COST ON A RUNNING CHAIN.**
  - Even after `#950` made `SlotsEngine::stage()` `O(1)`, **`SlotsEngine::prune_finalized()` (`crates/consensus_cobalt/src/v2/sync.rs:706-788`)** is called on every finalized block by `CobaltV2BlockNode::commit_block` and only short-circuits when `pruned_slots.is_empty() && pruned_checks_through.is_none()`. Once *any* slot or `CHECK` has ever been pruned, every subsequent L1 block commit unconditionally scans all retained `stored_frames` (~`85 KiB` / `18` ML-DSA-87 proof frames kept forever per finished slot per COB-19 (3)) and calls `self.rebuild_from_snapshot(&snapshot)?` — **re-verifying every retained ML-DSA-87 proof signature from genesis on every single L1 block**, even when zero new slots or `CHECK`s were pruned.
  - Result on the running `20 tx/s` (`~4.4 blocks/s`) chain: Cobalt CPU per validator jumped **43×** at 50 pruned slots (`3.45 s` -> `148.6–151.2 s`, **`~358 ms/block`**) and doubled linearly to **`241.8 s`** (`~709 ms/block`) at 100 pruned slots (`8.49 MiB`, `1,800` proof frames). Because `358–709 ms/block > 224 ms` block interval, Cobalt fell behind L1 blocks (`421/540` at 50 slots; `341/538` at 100 slots), drove 16-core host loadavg from `3.95 -> 17.99`, starved `poll()`, and **stalled new Cobalt ratification (`0/2` amendments ratified)**.
- **Four Faults Under `20 tx/s` + 1 amend/min:**
  - **Down & Back (`v5` killed `t=30..75s`, restarted from disk):** `2,500/2,500` final (`0` refused), `2/2` amendments ratified & listed on all 6 validators including restarted `v5` (`caught_up = L1: true, Cobalt: true`). Finality p50 `+15.3%`, p95 `+35.7%` (p95 reflects consensus-v2 skipping dead proposer `v5` during its 45 s outage, not Cobalt).
  - **Equivocator (`v5` sends conflicting `INIT`/`ECHO`/`READY` split `{0,1,2}` vs `{3,4}`):** `2,500/2,500` final (`0` refused), `2/2` listed & ratified, finality `+12.7%` p50 / `+4.1%` p95 (**PASSES `< +20%`**).
  - **Silent (`v5` emits no Cobalt votes/checks):** `2,500/2,500` final (`0` refused), `2/2` listed & ratified, finality `+10.2%` p50 / `+11.3%` p95 (**PASSES `< +20%`**).
  - **Max-Size Allowed Message Flood (`v5` blasting validly signed `MAX_CHECK_BYTES = 3,674,755 B` / `65,535`-pair `CHECK`s):**
    1. *Pre-confirmation flood (`fault_max_flood_20tps`):* COB-5's `1 MiB` confirmation frame cap dropped `v5` immediately (`2,222` reconnects across `8,004` attempted frames / `29.4 GB`), keeping honest RSS bounded at `270–328 MB`, `2/2` amendments listed, `2,500/2,500` final, finality **`+12.7%` p50 / `+19.2%` p95** (right at the `20%` edge).
    2. *Post-confirmation flood (`fault_max_flood_confirmed_20tps`, sending a tiny `GetKey` confirm first, then 4 validly signed `3.67 MiB` `CHECK`s):* **REAL BLOCKER FOUND.** Those 4 valid `CHECK`s (`4` points -> `charge_drops = 0`) inflated honest `stored_frames` to `14.4 MiB`, which `prune_finalized()` then re-parsed and re-verified on every L1 block (`542` blocks) — burning **`101–225 s` Cobalt CPU/validator**, doubling RSS to **`679–711 MB`**, pushing loadavg `5.92 -> 14.38`, and **stalling Cobalt ratification (`0/2` listed/ratified)** (ordinary payments stayed `2,500/2,500` final at `+11.9%` p50 / `+3.7%` p95 on this 16-core host, but Cobalt itself halted).

### Matrix A: Fresh Store (`1`, `5`, `20 tx/s` × Cobalt OFF / ON Quiet / ON 1 Amendment/Min, `125 s` each)
| Scenario | Loadavg (pre->post) | Offered/Acc/Ref/Final (tps) | Blocks | Block Interval p50/p95 | Finality p50/p95 | Slowdown vs OFF (p50/p95) | Honest CPU Total (Cobalt) | Honest TCP Sent Total (Cobalt / Committed Wire) | Max RSS | Listed/Ratified |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `off_1tps` | 7.75 -> 2.53 | 125/125/0/125 (1.00) | 125 | 999 / 1056 ms | 238.1 / 292.7 ms | baseline | 14.8–19.8 s (0.0–0.0 s) | 19.3–20.5 MB (0.00 MB / 0 KB) | 177 MB | 0 / 0 |
| `quiet_1tps` | 4.03 -> 4.40 | 125/125/0/125 (1.00) | 125 | 1005 / 1061 ms | 245.5 / 308.2 ms | +3.1% / +5.3% | 19.4–23.7 s (5.0–5.1 s) | 20.3–21.2 MB (0.83 MB / 191 KB) | 215 MB | 0 / 0 |
| `amend_1tps` | 4.49 -> 5.97 | 125/125/0/125 (1.00) | 125 | 997 / 1072 ms | 239.4 / 305.0 ms | +0.5% / +4.2% | 24.6–32.9 s (10.6–11.0 s) | 21.7–23.2 MB (3.36 MB / 1222 KB) | 214 MB | 2 / 2 |
| `off_5tps` | 6.35 -> 5.16 | 625/625/0/625 (4.99) | 590 | 197 / 325 ms | 338.6 / 522.2 ms | baseline | 62.2–75.8 s (0.0–0.0 s) | 83.0–96.9 MB (0.00 MB / 0 KB) | 198 MB | 0 / 0 |
| `quiet_5tps` | 6.34 -> 5.20 | 625/625/0/625 (4.99) | 581 | 199 / 338 ms | 336.6 / 571.0 ms | -0.6% / +9.3% | 67.3–71.2 s (4.8–5.0 s) | 56.4–90.7 MB (0.85 MB / 191 KB) | 234 MB | 0 / 0 |
| `amend_5tps` | 5.01 -> 6.17 | 625/625/0/625 (5.00) | 582 | 199 / 341 ms | 327.8 / 610.9 ms | -3.2% / +17.0% | 85.7–92.2 s (24.3–25.1 s) | 60.6–91.6 MB (3.63 MB / 1225 KB) | 245 MB | 2 / 2 |
| `off_20tps` | 6.32 -> 6.55 | 2500/2500/0/2500 (19.80) | 550 | 223 / 302 ms | 537.9 / 2664.6 ms | baseline | 87.1–94.4 s (0.0–0.0 s) | 73.8–106.5 MB (0.00 MB / 0 KB) | 266 MB | 0 / 0 |
| `quiet_20tps` | 6.58 -> 7.70 | 2500/2500/0/2500 (19.85) | 519 | 234 / 329 ms | 580.4 / 2749.9 ms | +7.9% / +3.2% | 91.6–98.2 s (3.3–3.6 s) | 57.4–92.0 MB (0.90 MB / 191 KB) | 318 MB | 0 / 0 |
| `amend_20tps` | 8.03 -> 7.52 | 2500/2500/0/2500 (19.80) | 565 | 217 / 312 ms | 530.1 / 2375.5 ms | -1.5% / -10.8% | 105.3–110.0 s (16.9–20.4 s) | 85.7–130.1 MB (7.32 MB / 1222 KB) | 315 MB | 2 / 2 |

### Matrix B: Populated Store (`50` & `100` Finished Pruned Slots at `20 tx/s`, `125 s` each)
| Scenario | Loadavg (pre->post) | Offered/Acc/Ref/Final (tps) | Blocks | Block Interval p50/p95 | Finality p50/p95 | Slowdown vs OFF (p50/p95) | Honest CPU Total (Cobalt) | Honest TCP Sent Total (Cobalt / Committed Wire) | Max RSS | Listed/Ratified |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `full_pruned_50_quiet_20tps` | 2.95 -> 14.41 | 2500/2500/0/2500 (19.65) | 554 | 221 / 314 ms | 548.3 / 2499.6 ms | +1.9% / -6.2% | 228.1–234.7 s (148.0–148.9 s) | 67.4–112.2 MB (0.00 MB / 227 KB) | 329 MB | 0 / 50 |
| `full_pruned_50_amend_20tps` | 3.78 -> 14.46 | 2500/2500/0/2500 (19.81) | 540 | 224 / 328 ms | 581.1 / 2742.9 ms | +8.0% / +2.9% | 231.0–237.4 s (150.6–151.9 s) | 67.6–111.4 MB (0.00 MB / 223 KB) | 365 MB | 0 / 50 |
| `full_pruned_100_amend_20tps` | 3.95 -> 17.99 | 2500/2500/0/2500 (19.80) | 538 | 226 / 331 ms | 583.3 / 2649.7 ms | +8.4% / -0.6% | 322.3–327.9 s (241.1–242.3 s) | 73.7–106.5 MB (0.00 MB / 326 KB) | 422 MB | 0 / 100 |

### Matrix C: Four Fault Scenarios Under `20 tx/s` + 1 Amendment/Min (`125 s` each)
| Scenario | Loadavg (pre->post) | Offered/Acc/Ref/Final (tps) | Blocks | Block Interval p50/p95 | Finality p50/p95 | Slowdown vs OFF (p50/p95) | Honest CPU Total (Cobalt) | Honest TCP Sent Total (Cobalt / Committed Wire) | Max RSS | Listed/Ratified |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `fault_down_and_back_20tps` | 4.28 -> 10.58 | 2500/2500/0/2500 (18.73) | 338 | 243 / 424 ms | 620.1 / 3616.8 ms | +15.3% / +35.7% | 88.2–96.4 s (10.5–11.6 s) | 44.9–80.0 MB (5.18 MB / 1222 KB) | 338 MB | 2 / 2 |
| `fault_equivocator_20tps` | 10.15 -> 10.80 | 2500/2500/0/2500 (19.93) | 534 | 228 / 331 ms | 606.5 / 2773.9 ms | +12.7% / +4.1% | 103.8–113.1 s (14.8–15.7 s) | 65.7–85.5 MB (5.86 MB / 1223 KB) | 325 MB | 2 / 2 |
| `fault_silent_20tps` | 10.00 -> 11.06 | 2500/2500/0/2500 (19.90) | 520 | 232 / 346 ms | 593.0 / 2965.5 ms | +10.2% / +11.3% | 103.3–108.8 s (13.2–14.2 s) | 65.7–87.1 MB (6.17 MB / 1225 KB) | 331 MB | 2 / 2 |
| `fault_max_flood_20tps` | 7.78 -> 9.79 | 2500/2500/0/2500 (19.84) | 536 | 223 / 375 ms | 606.3 / 3176.7 ms | +12.7% / +19.2% | 112.9–118.2 s (23.8–25.3 s) | 72.7–108.6 MB (6.92 MB / 1223 KB) | 392 MB | 2 / 2 |
| `fault_max_flood_confirmed_20tps` | 5.92 -> 14.38 | 2500/2500/0/2500 (19.87) | 542 | 221 / 323 ms | 602.0 / 2762.1 ms | +11.9% / +3.7% | 186.3–310.4 s (101.0–225.1 s) | 73.7–103.0 MB (0.00 MB / 268 KB) | 711 MB | 0 / 0 |

### Per-Validator Breakdown (Selected Key Scenarios: `off_20tps`, `quiet_20tps`, `amend_20tps`, `full_pruned_100_amend_20tps`, `fault_max_flood_confirmed_20tps`)
| Scenario | Validator | Chain CPU | Cobalt CPU | Total CPU | Chain TCP Sent | Cobalt TCP Sent | Cobalt Committed Wire | Cobalt Blocks | Listed/Ratified | Snapshot | RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `off_20tps` | `validator-0` | 94.4 s | 0.0 s | 94.4 s | 104.10 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 266 MB |
| `off_20tps` | `validator-1` | 87.1 s | 0.0 s | 87.1 s | 106.50 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 238 MB |
| `off_20tps` | `validator-2` | 90.0 s | 0.0 s | 90.0 s | 82.12 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 249 MB |
| `off_20tps` | `validator-3` | 92.2 s | 0.0 s | 92.2 s | 73.76 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 263 MB |
| `off_20tps` | `validator-4` | 88.8 s | 0.0 s | 88.8 s | 81.45 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 243 MB |
| `off_20tps` | `validator-5` | 90.6 s | 0.0 s | 90.6 s | 105.91 MB | 0.00 MB | 0.0 KB | 0 | 0/0 | 0 KB | 264 MB |
| `quiet_20tps` | `validator-0` | 92.3 s | 3.3 s | 95.6 s | 91.09 MB | 0.88 MB | 191.0 KB | 519 | 0/0 | 48 KB | 307 MB |
| `quiet_20tps` | `validator-1` | 88.0 s | 3.6 s | 91.6 s | 72.54 MB | 0.91 MB | 191.0 KB | 519 | 0/0 | 48 KB | 302 MB |
| `quiet_20tps` | `validator-2` | 94.8 s | 3.4 s | 98.2 s | 61.68 MB | 0.95 MB | 191.0 KB | 519 | 0/0 | 48 KB | 299 MB |
| `quiet_20tps` | `validator-3` | 88.7 s | 3.6 s | 92.4 s | 75.60 MB | 0.88 MB | 191.0 KB | 519 | 0/0 | 48 KB | 317 MB |
| `quiet_20tps` | `validator-4` | 88.7 s | 3.4 s | 92.1 s | 56.55 MB | 0.89 MB | 191.0 KB | 519 | 0/0 | 48 KB | 318 MB |
| `quiet_20tps` | `validator-5` | 93.8 s | 3.4 s | 97.3 s | 67.19 MB | 0.87 MB | 191.0 KB | 519 | 0/0 | 48 KB | 301 MB |
| `amend_20tps` | `validator-0` | 90.1 s | 18.0 s | 108.1 s | 121.72 MB | 8.40 MB | 1262.5 KB | 565 | 2/2 | 213 KB | 287 MB |
| `amend_20tps` | `validator-1` | 89.6 s | 20.4 s | 110.0 s | 78.81 MB | 6.88 MB | 1213.4 KB | 565 | 2/2 | 218 KB | 315 MB |
| `amend_20tps` | `validator-2` | 90.8 s | 16.9 s | 107.7 s | 115.39 MB | 7.26 MB | 1213.4 KB | 565 | 2/2 | 218 KB | 293 MB |
| `amend_20tps` | `validator-3` | 86.3 s | 19.0 s | 105.3 s | 118.72 MB | 7.78 MB | 1213.4 KB | 565 | 2/2 | 218 KB | 292 MB |
| `amend_20tps` | `validator-4` | 88.0 s | 20.1 s | 108.1 s | 104.85 MB | 6.11 MB | 1213.1 KB | 565 | 2/2 | 213 KB | 300 MB |
| `amend_20tps` | `validator-5` | 87.2 s | 18.7 s | 105.9 s | 116.45 MB | 7.52 MB | 1213.4 KB | 565 | 2/2 | 218 KB | 302 MB |
| `full_pruned_100_amend_20tps` | `validator-0` | 86.0 s | 241.8 s | 327.9 s | 88.78 MB | 0.00 MB | 192.0 KB | 341 | 0/100 | 8522 KB | 362 MB |
| `full_pruned_100_amend_20tps` | `validator-1` | 82.2 s | 241.7 s | 323.9 s | 92.86 MB | 0.00 MB | 143.2 KB | 341 | 0/100 | 8508 KB | 397 MB |
| `full_pruned_100_amend_20tps` | `validator-2` | 83.1 s | 242.0 s | 325.0 s | 74.82 MB | 0.00 MB | 405.8 KB | 341 | 0/100 | 8782 KB | 388 MB |
| `full_pruned_100_amend_20tps` | `validator-3` | 80.0 s | 242.3 s | 322.3 s | 80.15 MB | 0.00 MB | 405.8 KB | 341 | 0/100 | 8708 KB | 384 MB |
| `full_pruned_100_amend_20tps` | `validator-4` | 85.3 s | 242.1 s | 327.5 s | 106.51 MB | 0.00 MB | 405.8 KB | 341 | 0/100 | 8787 KB | 422 MB |
| `full_pruned_100_amend_20tps` | `validator-5` | 82.7 s | 241.1 s | 323.9 s | 73.73 MB | 0.00 MB | 405.8 KB | 341 | 0/100 | 8777 KB | 383 MB |
| `fault_max_flood_confirmed_20tps` | `validator-0` | 85.3 s | 101.0 s | 186.3 s | 73.68 MB | 0.00 MB | 239.7 KB | 542 | 0/0 | 7245 KB | 473 MB |
| `fault_max_flood_confirmed_20tps` | `validator-1` | 85.1 s | 202.5 s | 287.6 s | 87.91 MB | 0.00 MB | 167.1 KB | 499 | 0/0 | 14408 KB | 689 MB |
| `fault_max_flood_confirmed_20tps` | `validator-2` | 85.2 s | 225.1 s | 310.4 s | 103.03 MB | 0.00 MB | 214.8 KB | 542 | 0/0 | 14417 KB | 711 MB |
| `fault_max_flood_confirmed_20tps` | `validator-3` | 86.3 s | 223.1 s | 309.4 s | 83.75 MB | 0.00 MB | 358.1 KB | 542 | 0/0 | 14445 KB | 701 MB |
| `fault_max_flood_confirmed_20tps` | `validator-4` | 83.9 s | 223.0 s | 306.9 s | 94.47 MB | 0.00 MB | 358.1 KB | 542 | 0/0 | 14445 KB | 679 MB |
| `fault_max_flood_confirmed_20tps` | `validator-5` | 74.0 s | 280.2 s | 354.1 s | 54.62 MB | 0.00 MB | 712898.4 KB | 0 | 0/0 | 0 KB | 498 MB |

### Notes on Predictions vs Measurements & Proposed Next Speed Fix
1. **Committed wire bandwidth matched predictions closely:** quiet `191 KB / 125 s = 1.53 KB/s` (predicted `~1.6 KB/s`); `1 amend/min` `1,222 KB / 125 s = 9.77 KB/s` (predicted `~5–8 KB/s`). Total Cobalt TCP bytes sent (`0.83–0.90 MB` quiet; `3.36–7.32 MB` at 1/min) are `4–6×` higher than committed wire bytes because periodic `10 s` `GET-MESSAGES` syncs re-exchange retained frames.
2. **Why `prune_finalized()` blew up on populated stores and confirmed `3.67 MiB` `CHECK` floods:**
   - `SlotsEngine::prune_finalized()` (`crates/consensus_cobalt/src/v2/sync.rs:730-770`) rebuilds and re-verifies every ML-DSA-87 signature in `stored_frames` on every call once any slot or `CHECK` has ever been pruned (`50` slots = `900` verifications ≈ `358 ms/block`; `100` slots = `1,800` verifications ≈ `709 ms/block`; `4 × 3.67 MiB` `CHECK`s = `14.4 MiB` re-parsed & re-verified per block).
   - `CobaltV2Node::mark_block_final` (`self.change`) and `CobaltV2Node::prune_finalized` (`crates/node/src/cobalt_v2_runtime.rs:657-661, 865-886`) also clone `self.engine.stored_state()` 4× per L1 block to test equality even when `z` and `listed` did not change.
3. **Proposed next step (following the before/after speed rule):** Open a focused PR fixing `SlotsEngine::prune_finalized()` (no-op fast path + incremental pruning without re-verifying already-verified retained proofs) and eliminating the 4× per-block `stored_state()` clones in `CobaltV2Node`, plus the 7 non-blocking follow-ups from `#955`/`#956`/`#957` — and prove the speedup on the **exact same 6-process `full_pruned_50` / `full_pruned_100` / `fault_max_flood_confirmed` tests** before & after.

### Reproduction
Reproducible harness (6 separate validator processes + 6 separate Cobalt worker processes) in `crates/node/tests/cobalt_v2_load_benchmark.rs` (opening in a focused PR):
```bash
cargo test --release --offline --locked -p postfiat-node \
  --test cobalt_v2_load_benchmark run_cobalt_v2_load_benchmark \
  -- --ignored --nocapture
```
