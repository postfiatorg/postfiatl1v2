# Ledger state by key v1: slice 0 benchmark

Data behind section 6.2 of `docs/specs/ledger-state-by-key-v1.md`. The program is `crates/state_tree_prototype` (binary `state-tree-bench`). It is a prototype and is not wired into the node.

## What it does

It grows one store through a list of sizes. Every size holds one account for ten fast-payment entries. An account value is 2,000 bytes and a fast-payment value is 840 bytes: the sizes of an account and of a fence without its certificate on the live chain at height 2,259 (`benchmarks/ledger-growth-profile-20261204/` in pull request #506).

At each size it applies 30 blocks for each number of touched entries (10, 100, 1,000). Of the touched entries half change an existing account, a quarter change an existing fast-payment entry and a quarter are new. For every block it times:

- `read`: reading the touched entries by key, as execution would;
- `values`: writing the new values and hashing each key and value;
- `tree`: updating the tree nodes and the root;
- `prune`: deleting the nodes the block replaced;
- `commit`: the durable commit (redb, immediate durability).

Then it makes and checks 400 proofs (half for keys that are not in the store) and runs one hash pass over every entry, which is today's method for the state root.

The load between sizes is not timed as block work. It uses blocks of 200,000 new entries without a durable commit.

## Files

| File | What |
|---|---|
| `local-disk-sha3-384/summary.md`, `blocks.tsv` | The main run: SHA3-384, sizes 11,000 to 11,000,000, on the server's local disk |
| `local-disk-sha3-384-no-prune/summary.md`, `blocks.tsv` | The main run's store at 11,000,000 entries, continued with pruning left out of the block (`--resume true --keep-versions 1000000000`) |
| `local-disk-sha3-384-prune-after/` | A second store at 11,000,000 entries: pruning after each block in a durable transaction of its own, timed in the last column (`--keep-versions 1000000000 --prune-after true`) |
| `local-disk-sha3-384-cold/` | The same store with the operating system's cached pages of the file dropped before every block (`--cold true`), pruning inside the block |
| `local-disk-sha3-384-cold-prune-after/` | Cold, with pruning after each block in its own transaction |
| `local-disk-sha3-384-in-place/` | A third store, all four sizes, with one version of the tree kept in place (`--in-place true`): nothing to prune |
| `local-disk-sha3-384-in-place-cold/` | That store at 11,000,000 entries, cold |
| `local-disk-sha-384/summary.md`, `blocks.tsv` | The same as the main run with SHA-384, sizes to 1,100,000 |
| `network-volume-sha3-384/summary.md`, `blocks.tsv` | SHA3-384 on the server's network volume, sizes to 1,100,000 |
| `machine.txt` | The machine and the commands |

## To repeat

```bash
cargo build --release -p postfiat-state-tree-prototype
target/release/state-tree-bench --dir <a new empty folder>          # sizes 11000,110000,1100000,11000000
STATE_TREE_HASH=sha-384 target/release/state-tree-bench --dir <another> --sizes 11000,110000,1100000
cargo test --release -p postfiat-state-tree-prototype
STATE_TREE_HASH=sha-384 cargo test --release -p postfiat-state-tree-prototype
```

The full run took 19 minutes, most of it the load, and needs about 35 GB of disk. It writes `summary.md` and `blocks.tsv` into the folder.

## Limits

- `--cold` drops the operating system's cache, not the store's own 1 GiB cache, and the server's disk is not a validator's. It is not a run on an 8 GB machine.
- Blocks are timed one at a time. The separate pruning transaction is timed after each block, not while racing the next block's commit.

- A shared 32-thread server, busy with other work, not pinned to a core. Not a validator machine.
- The operating system's page cache held the file. No cold run.
- One run per configuration.
- The prototype hashes all 15 inner positions of each 16-way node it touches. Keeping the inner hashes would roughly halve the hash count.
- The tree and the values are in one redb file with default page size. File size was not tuned.
