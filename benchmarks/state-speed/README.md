# Ledger state commit benchmark

This standalone Rust crate measures 1,000 changes to a populated ledger. It imports the research prototype from commit `50bfc614eaca37428fdfd0953ecff6fb50816eac`. Its binaries run independently of the validator. See the [measured results](results/summary.md) and [per-block samples](results/).

At 21M initial entries, the resident binary SHA3-384 index and key/value journal committed 30 cold-value blocks in 96.73 ms median, 126.63 ms p95 and 135.35 ms worst. Each block had 1,000 changes. An independent full-tree calculation matched the final root over 21,007,500 entries. The run covered ledger state and immediate durability. Sustained checkpointing and the complete validator path remain open.

## Reproduce

Use an empty scratch directory on the benchmark filesystem, Linux with strace, and enough disk space for one full engine at a time. The data volume needs about 35 GiB free. Fixture construction uses an anonymous in-memory file for the original chunked redb loader. Its completed native file is copied and synced to disk before profiling. During the untimed engine handoff a 29.51 GB native image and 14.62 GB logical export coexist in anonymous RAM. Allow roughly 45 GiB of spare RAM for that step. Set `CARGO_TARGET_DIR` on the build volume and `SPEED_DATA` to the scratch directory. Run these commands from this directory in a clone that contains the pinned prototype commit.

```sh
git fetch https://github.com/postfiatorg/postfiatl1v2.git 50bfc614eaca37428fdfd0953ecff6fb50816eac
mkdir "$SPEED_DATA"
touch "$SPEED_DATA/.state-speed-run"
mkdir "$SPEED_DATA/tests"
export TMPDIR="$SPEED_DATA/tests"
python3 prepare.py
cargo build --locked --release --bins
cargo test --locked --release --lib --bin tree
python3 seed.py
python3 -u run.py profile floor matrix evidence
python3 analyze.py
```

The runner executes the configurations serially and limits timed processes to four logical CPUs. Each raw observation carries the 1-, 5- and 15-minute load averages. Times are wall-clock milliseconds. The analyzer computes percentiles from whole blocks and checks the 11M binary SHA3-384 roots against the measured prototype at every height. Integrated runs also replay each persisted record from the original digest index and check every resulting root.

## What each binary measures

- **profile** keeps the upstream generator, authenticated path reader, tree writer, immediate two-phase redb commit, quick repair and in-block pruning. Timing hooks separate tree-table lookups, value-table lookups, hashes including row MACs, and table mutations. Commit includes redb bookkeeping, writes and barriers. The runner counts and times fsync/fdatasync system calls within the measured interval. Capture and control costs appear in the residual. Counters based on Linux process I/O report bytes in 4 KiB equivalents. The redb file-backend trace separately counts distinct logical file pages written.
- **storage** replays the same captured rows, including old-node retirement, pruning and root metadata. The export restores each key's pre-block value from its first undo record and merges that with the final sorted redb tables. SQLite and Fjall each receive a 1 GiB engine-cache budget and the entire original baseline, then perform the captured node/value lookup sequence before each timed batch. Namespaces use a one-byte table prefix. Readback checks the final value or absence of every touched key after reopening. A standalone write-ahead record carries the same mutations, a length and SHA-256 checksum. It is issued as one buffered append and one fsync.
- **tree** builds a real digest and value-location index over all 11M or 21M original entries. Keys have all their digest bits. Sort order and singleton lifting preserve the specified logical binary root. A 20-bit prefix selects a sorted leaf bucket. Before accepting a change it recomputes all touched old buckets and their cached ancestor paths against the prior root. It then rebuilds the dirty buckets and updates the ancestors for the new root. The radix-16 alternative hashes an occupancy bitmap and the ordered occupied child digests. The sorted-bucket alternative hashes a count and sorted key/value-hash pairs under a binary upper tree. Both alternatives define new roots. SHA-256 uses 32-byte digests throughout. All variants use identical raw keys and values.
- The integrated candidate reads tagged values by location from a packed checkpoint or its own WAL, checks the original SHA3-384 local row MAC and the committed value hash, applies the entire block, appends the changed values and both roots, and fsyncs. The node index is reconstructible from the checkpoint and journal. The warm condition preloads the exact old values. The cold condition hints eviction of the whole clean checkpoint before every block and records physical reads. The accounts condition pins checkpoint account bytes in application memory and issues the same cold hint for other checkpoint values. Sixteen blocking readers and four compute workers share the four logical CPUs. The memory-only condition stages input value bytes in RAM outside timing and performs no storage calls on the timed path.

The durable samples measure ledger state only. Persistent historical proofs, production indexes, checkpointing under concurrent load, process-kill recovery, admission, consensus and finality require separate measurements.
