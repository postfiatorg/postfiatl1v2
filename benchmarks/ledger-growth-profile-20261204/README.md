# Ledger growth profile of the devnet-2 replay, 4 December 2026

> **Internal engineering record.** Measured under the conditions below. These
> numbers describe this replay on this machine. They are not live network state.

The question: why does applying a block on `postfiat-wan-devnet-2` get slower as
the chain runs? `verify-blocks` replayed all 2,259 blocks of a store imported from
the public snapshot (tip `37e32467…`, state root `14c5088ac2ae9861…`). The opt-in
profile timed, for each block: execution, the state root, and the encode, decode,
redb write and fsynced file write of the ledger, governance, shielded and bridge
records. At the tip it also timed the validator's whole-ledger reads (`tip.tsv`).

Result: the cost of the state root and of the record encode, decode and write grows
in a straight line with the ledger's bytes. Execution does not. The ledger grew from
4.4 MB (height 1915) to 47.3 MB (height 2059 onward) because of
`fastpay_version_fences` (43 fences at height 1925, 777 from 2050; 87.8 % of the
record at the tip). See `summary.md`.

## Files

| File | What it is |
|---|---|
| `blocks.tsv` | run 2, one row per block: height, receipts, FastPay effects, state-root version, `execute_ms`, `state_root_ms`, `loop_ms`, `profile_ms`, then for each record `bytes`, `encode_ms`, `decode_ms`, `redb_write_ms`, `file_write_ms` |
| `blocks-run1.tsv` | the same profile from run 1 |
| `fields.tsv` | run 2: every top-level ledger field's element count and JSON bytes, every 25 blocks and at the tip |
| `tip.tsv` | run 2: the validator's whole-ledger operations on the store at the tip, 5 repeats each (median, min, max ms) |
| `summary.md` | `summarise.py` output for run 2: fits, medians, fields, tip operations, run 2 against run 1 |
| `summarise.py` | the summary (Python stdlib only) |
| `runs.sh` | the timed runs: `verify-blocks` without and with the profile, then `status` three times, pinned to one core |
| `machine.txt` | CPU, load and memory before and after each run, for both runs |
| `redb-tables-tip.tsv` | the imported store's redb tables at the tip (entries, bytes) and the size of each `current_state_v1` value |
| `redb_stats.rs` | the program that printed `redb-tables-tip.tsv` (dependency `redb = "=4.2.0"`) |
| `sha3-ledger.txt`, `sha3_bench.rs` | SHA3-384 over the tip ledger record's 47,262,406 bytes (dependency `sha3 = "=0.11.0"`). This approximates the HMAC check that every store read and write of the ledger pays |
| `fence-certificate-sizes.txt`, `fence_sizes.py` | the compact JSON size of every FastPay fence in the tip ledger and of its certificate (777 fences, certificates 40.8 of 41.5 MB) |

## Code

The profile was added in commit `704888314` and the tip probes in `dd6082853`, both on
`perf/ledger-growth-profile-20261204` from `b55e4f0a2`. The profile code is in
`crates/node/src/replay_profile.rs`. It is on only when
`POSTFIAT_REPLAY_PROFILE_DIR` names a folder. `POSTFIAT_REPLAY_PROFILE_FIELDS_EVERY`
sets the field sampling (default 25). Encode and decode use the store's own
`encode_json` and `decode_json`. The redb write uses the store's durable write
transaction and authenticated envelope, on a scratch file in the profile folder. The
file write uses `atomic_write`.

`POSTFIAT_REPLAY_PROFILE_DIR` is meant for `verify-blocks` only. While it is set,
every replay in the process reads it, including the payment-finality, export-proof
and storage-migration replays. Because of that, the profile has three guards:

- It takes only a folder that does not exist or is empty. It refuses a node's data
  folder by name, and refuses any other non-empty folder too.
- It names its files apart from a node's: `blocks.tsv`, `fields.tsv`, `tip.tsv`,
  `record-<record>.json`, `current-state-probe.redb` and `current-state-probe.key`.
  The tip's FastPay sidecar goes under `sidecar-probe/`.
- With the profile on, an error inside the profile fails the replay.

Runs 1 and 2 in this packet were made before these guards were added, by `704888314` and
`dd6082853`. Those builds wrote the record files as `<record>.json`.

## Repeat

From a checkout of `dd6082853` or later, on Linux with `taskset` and GNU `time`:

```
cargo +1.95.0 build --locked --release -p postfiat-node --bin postfiat-node
cp target/release/postfiat-node ./node-profile
# Download the public snapshot named by
# https://archive.testnet.postfiat.org/l1v2/snapshot/latest.json, check its SHA-256
# and the pinned publisher key, import it, and replay it once without the profile:
python3 scripts/release-replay-check ./node-profile --work-dir replay
# Baseline, profiled replay into out/profile, and status x3, pinned to core 15:
benchmarks/ledger-growth-profile-20261204/runs.sh ./node-profile replay/store out 15
python3 benchmarks/ledger-growth-profile-20261204/summarise.py out/profile \
  --runs out/baseline.json out/profiled.json \
  --compare benchmarks/ledger-growth-profile-20261204/blocks.tsv
```

`release-replay-check` takes the snapshot that `latest.json` names when it runs.
These runs used `postfiat-wan-devnet-2-h2259-20261203T083010Z.tar` (sha256
`bd30ce67…c68631c`). A later snapshot has a higher tip, so its last rows will differ.

## Machine, load and runs

- **Machine:** 16 vCPU AMD EPYC-Genoa, 31 GB RAM. Every run was pinned to core 15. Other
  work shared the machine, including other sessions' builds and a replica node. CPU,
  load and memory before and after each run are in `machine.txt`.
- **Binaries:** run 1 used a build of `704888314`, run 2 a build of `dd6082853`. Both
  were built with `cargo +1.95.0 build --locked --release`.
- **Results:** every `verify-blocks` run reported `verified: true` for 2,259 blocks,
  with the tip and state root of the snapshot's `latest.json`.

| Run | What ran | Wall | Load at start → end |
|---|---|---|---|
| 1 | baseline, no profile | 434.6 s | 7.28 → 4.26 |
| 1 | profiled (`blocks-run1.tsv`) | 676.3 s (240.4 s of it profile steps) | 4.26 → 10.69 |
| 2 | profiled with tip probes (`blocks.tsv`, `fields.tsv`, `tip.tsv`) | 715.1 s (252.2 s of it per-block profile steps) | 17.52 → 6.71 |

In `summary.md`, "baseline" means run 1's baseline: run 2 ran only the profiled replay.

Run 2 against run 1, medians of the last 50 blocks: every component is within
−4.6 % to +0.3 %. For blocks 100–150 every component is within 10 %, except the state
root (2.80 → 3.10 ms, +10.9 %) and the four records' file write (11.24 → 12.98 ms,
+15.5 %).
