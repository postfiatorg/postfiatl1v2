# Ledger state by key v1: slice 0 benchmark

Data behind section 6.2 of `docs/specs/ledger-state-by-key-v1.md`. The program is `crates/state_tree_prototype` (binary `state-tree-bench`). It is a prototype and is not wired into the node.

These are the runs of the second text of the spec. The first text's runs were made without two-phase commit, without per-row integrity tags and without retained stale nodes; the security review of pull request #520 (S4) required those settings, so the earlier data folders were removed and replaced so that no two tables use incompatible settings.

## Settings of every run

- Every durable commit uses the node's settings: immediate durability, two-phase commit and quick repair (`begin_durable_write` in `crates/storage/src/transactional.rs`).
- Every stored row, entry or tree node, carries the store's integrity tag (one version byte and a 48-byte HMAC-SHA3-384 over table, key and payload) and is checked on every read.
- The hash is fixed at build time: SHA3-384 by default, or SHA-384 with `--features sha-384`.
- The store's cache is 1 GiB. Medians are true medians of 30 timed blocks.
- All runs ran on the server's attached cloud volume (ext4), one configuration at a time, to keep 30+ GB database files off the root disk.

## What it does

It grows one store through a list of sizes. Every size holds one account for ten fast-payment entries. An account value is 2,000 bytes and a fast-payment value is 840 bytes: the sizes of an account and of a fence without its certificate on the live chain at height 2,259 (`benchmarks/ledger-growth-profile-20261204/` in pull request #506).

At each size it applies 30 blocks for each number of touched entries (10, 100, 1,000). Of the touched entries half change an existing account, a quarter change an existing fast-payment entry and a quarter are new. For every block it times:

- `read`: reading the touched entries by key (checking each row's integrity tag), as execution would;
- `values`: sealing and writing the new values and hashing each key and value;
- `tree`: updating the tree nodes (opening/sealing each node's integrity tag) and computing the root;
- `prune`: deleting the nodes the block replaced, when pruning is inside the block;
- `commit`: the durable two-phase commit;
- `prune after`: with `--prune-after true`, a separate durable two-phase commit transaction after each block that deletes what was replaced `--retain` blocks earlier (`prune_after_nodes` in `blocks.tsv` records the exact node count deleted on each block).

Then it makes and checks 400 proofs (half for keys that are not in the store) and runs one hash pass over every entry, checking each row's integrity tag, which is today's method for the state root. The sizes in the sizes table are the target sizes at the start of each stage: the 90 timed blocks add 8,310 entries before the pass runs, and the pass prints the exact entry count it hashed.

The load between sizes is not timed as block work. It uses chunks of 200,000 new entries without a durable commit, followed by one durable commit when entries were loaded. With `--warmup-blocks 1024`, the untimed warmup applies 1,024 blocks of 1,000 writes without pruning, flushing durably every 64 blocks and on block 1,024 so all 1,024 retained versions are durable on disk before timing begins.

## Files

| Folder | What |
|---|---|
| `main/` | SHA3-384, sizes 11,000 to 11,000,000, attached cloud volume, pruning inside the block, one tree version kept |
| `retain-1024-warm/` | The `main/` store at 11,000,000 entries, resumed with 1,024 untimed warmup blocks of 1,000 writes without pruning (`--warmup-blocks 1024`), then pruning after each block in its own durable transaction keeping 1,024 versions (`--retain 1024`; median 4,414–4,420 old nodes deleted per pruning transaction) |
| `retain-1024-cold/` | The same store resumed with `--cold true`: OS page cache dropped via `posix_fadvise(POSIX_FADV_DONTNEED)` before every block and again before every pruning transaction (median 4,422–4,424 old nodes deleted per pruning transaction) |
| `sha-384/` | Built with `--features sha-384`, sizes 11,000 to 1,100,000, attached cloud volume |
| `in-place/` | SHA3-384, one tree version kept in place (`--in-place true`), sizes 11,000 to 1,100,000, attached cloud volume |
| `machine.txt` | Machine specs, timings, peak memory and exact commands |

## To repeat

```bash
cargo build --release -p postfiat-state-tree-prototype
target/release/state-tree-bench --dir <new empty dir>
cargo test --release -p postfiat-state-tree-prototype
cargo test --release -p postfiat-state-tree-prototype --features sha-384
```

The other commands are in `machine.txt`. The 11 million entry store peaked at about 33 GB on disk; keep at least 50 GB free.

## Limits

- **Attached cloud volume, not local NVMe/SSD.** All runs used an attached cloud volume (`ext4`), whose fsync and random-read latency are several times slower than a local NVMe validator SSD.
- **Shared busy server, not a validator machine.** Shared 32-thread server with 122 GB RAM under heavy concurrent load (load average 12 to 66), not pinned to a core. One run per configuration.
- **Cold drops OS cache only.** `--cold` drops the operating system's cached pages of `state.redb` before every block and before every pruning transaction, not redb's own 1 GiB in-process cache. It is not a run on an 8 GB validator machine.
- **No sustained-load contention.** Blocks are timed one at a time; the separate pruning transaction is timed after each block, not while racing the next block's commit.
- **Omitted real-node costs.** The store has no `fastpay_fenced_input` entries (+10M entries for 10M fast payments), its leaf nodes do not hold their keys, and its block transaction writes no block, receipt or history index.
- **Untuned prototype overhead.** The prototype puts HMAC-SHA3-384 on every tree-node read and write (redundant because tree nodes are already authenticated by parent hashes), recomputes all 15 inner positions of each 16-way node it touches, and reads entries and tree nodes serially (queue depth 1).
- **Single redb file.** Values and tree sit in one redb file with default page size; file layout was not tuned.
