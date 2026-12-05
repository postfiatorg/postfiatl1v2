# Existing execution on keyed ledger rows

The opt-in Cargo feature `postfiat-node/keyed-ledger` exposes a lossless projection and change journal for the current `LedgerState`. The default node keeps its existing Rust collections, execution, root and commit. This slice has no genesis or activation.

## Row contract

The exhaustive inventory is in [keyed_ledger/mod.rs](../../crates/types/src/keyed_ledger/mod.rs). A key starts with a fixed one-byte field tag. A vector appends its unsigned eight-byte big-endian position. A map appends its exact UTF-8 key, including an empty key. A present option has no suffix. An absent option and an empty collection contribute no rows. Each value is compact JSON from the typed Rust serializer using the pinned dependencies. The decoder rejects noncanonical encodings, unknown tags, gaps, malformed suffixes and orphan certificates.

Tags 30 and 31 store recovery reveal and fence metadata as ordered tuples. Tags 54 and 55 store the embedded certificate at the same position. A reveal requires a certificate. A fence can have none. [certificates.rs](../../crates/types/src/keyed_ledger/certificates.rs) specifies the tuple order. Existing checkpoint certificates each occupy a row of tag 40.

Position keys preserve every vector order, duplicate identity and swap-removal result. A middle `Vec::remove` changes the positions of the surviving suffix. Its write count can grow with the length of that suffix. An account lookup by address still uses the existing execution lookup. This format commits vector order even where the historical root sorted a collection.

## Change detection

`Mirror::new` folds the initial state and arms the collections. `Mirror::advance` compares final bytes at journaled positions or map keys, emits sorted net inserts, updates and deletions, then marks the next parent. The journal travels with a speculative clone. A failed branch can be dropped. An assigned or deserialized replacement has a different epoch and only its field namespace needs a full comparison. The Solana client option participates in the journal. The fixed-shape recovery policy and activation height are checked each block. The in-memory mirror holds one encoded copy of the ledger.

The [generated transaction inventory](transaction-fields.csv) follows the existing Rust dispatch arms and ledger-taking helpers. It lists candidate writes over branches, including fees. The runtime journal uses the actual mutable access. Bridge actions change the separate bridge domain. Shielded, governance and ordered-history state also have independent commitments.

A count of collection names does not bound the number of rows. For example, one bucket impairment changes the sender account, the bucket and all newly impaired eligible receipts in that bucket. With R such receipts its net delta is R + 2 when both the fee account and bucket change. Legacy NFT activation can migrate every existing NFT before applying a transparent batch. The isolated-transaction measurements report observed maxima only.

## Replay and timing

Use an imported, unpruned public archive through `POSTFIAT_LEDGER_ARCHIVE`. Put `TMPDIR` on a filesystem with room for both scratch databases. From the repository root run:

```sh
cargo test --locked -p postfiat-types --features keyed-ledger --test keyed_ledger
cargo test --release --locked -p postfiat-node --lib --features keyed-ledger \
  keyed_ledger_replay::archived_ledger_rows -- --ignored --exact --nocapture > keyed.log
```

The test opens the archive read-only, checks historical execution and constructs a separate engine at genesis. Each submit consumes the locally executed delta through a test-only callback. The historical block ID identifies the evidence. The old certificates do not sign SBK1 roots. The callback and journal used here are for one uninterrupted measurement, not crash replay. At every height the test authenticates every engine row and compares its bytes and the row count against a fresh full mapping. Four sample heights additionally compare the independently folded bare root and decode the ledger.

The keyed timer runs from net-change calculation through durable submit. Journal marking during execution, transaction execution itself, the full-map oracle and historical root checking are outside it. The paired storage timer uses main's authenticated parent read and decode, pretty-size check, compact encode, prepared-value comparison and authenticated two-phase durable redb write for the ledger alone. The primary historical root timer includes the other state domains and excludes subsequent historical fallback attempts.

To collect independent measurements with main's original collection types, export the pinned main source and add just the timing probes:

```sh
python3 benchmarks/ledger-engine/prepare-main.py "$MAIN_EXPORT"
(cd "$MAIN_EXPORT" && cargo test --release --locked -p postfiat-node --lib \
  block_replay_wallet::measure_main_ledger_work -- --ignored --exact --nocapture) > main.log
python3 benchmarks/ledger-engine/join-replay.py "$UNPACKED_SNAPSHOT" keyed.log main.log "$RESULTS"
```

Set `POSTFIAT_MAIN_LEDGER_SCRATCH` to a new directory path with an existing parent before the baseline run. Use the same Cargo profile, filesystem and CPU constraints for both binaries. These component timers exclude sidecar publication, other ledger reads for signing, network, and end-to-end validator latency.

Regenerate the source inventory with `python3 benchmarks/ledger-engine/transaction-fields.py > benchmarks/ledger-engine/transaction-fields.csv` in a Python environment with `tree-sitter` and `tree-sitter-rust`. The generator checks dispatch coverage against the Rust enums.
