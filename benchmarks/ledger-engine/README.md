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

The measured public snapshot has SHA-256 `4b8ebb30853f5a7bac00665510cbf517235a25c9d98e4588a0d1249e39144430`. Point `POSTFIAT_LEDGER_ARCHIVE` at its imported, unpruned store. Put `TMPDIR` on a filesystem with room for both scratch databases. Both measured binaries used Rust 1.95.0, the optimized test profile below, and ext4 on the same x86-64 AMD EPYC host. Other tests shared the host. From the repository root run

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_DEV_OPT_LEVEL=2 RAYON_NUM_THREADS=4
cargo test --locked -p postfiat-types --features keyed-ledger --test keyed_ledger
cargo test --locked -p postfiat-node --lib --features keyed-ledger \
  keyed_ledger_replay::archived_ledger_rows -- --ignored --exact --nocapture > keyed.log
```

The test opens the archive read-only, checks historical execution and constructs a separate engine at genesis. Each submit consumes the locally executed delta through a test-only callback. The historical block ID identifies the evidence. The old certificates do not sign SBK1 roots. The callback and journal used here are for one uninterrupted measurement, not crash replay. At every height the test authenticates every engine row and compares its bytes and the row count against a fresh full mapping. Four sample heights additionally compare the independently folded bare root and decode the ledger.

The keyed timer runs from net-change calculation through durable submit. Journal marking during execution, transaction execution itself, the full-map oracle and historical root checking are outside it. The paired storage timer uses main's authenticated parent read and decode, pretty-size check, compact encode, prepared-value comparison and authenticated two-phase durable redb write for the ledger alone. The primary historical root timer includes the other state domains and excludes subsequent historical fallback attempts.

To collect independent measurements with main's original collection types, export the pinned main source and add just the timing probes:

```sh
python3 benchmarks/ledger-engine/prepare-main.py "$MAIN_EXPORT"
(cd "$MAIN_EXPORT" && cargo test --locked -p postfiat-node --lib \
  block_replay_wallet::measure_main_ledger_work -- --ignored --exact --nocapture) > main.log
python3 benchmarks/ledger-engine/join-replay.py "$UNPACKED_SNAPSHOT" keyed.log main.log "$RESULTS"
```

Set `POSTFIAT_MAIN_LEDGER_SCRATCH` to a new directory path with an existing parent before the baseline run. Use the same Cargo profile, filesystem and CPU constraints for both binaries. These component timers exclude sidecar publication, other ledger reads for signing, network, and end-to-end validator latency.

Regenerate the source inventory with `python3 benchmarks/ledger-engine/transaction-fields.py > benchmarks/ledger-engine/transaction-fields.csv` in a Python environment with `tree-sitter` and `tree-sitter-rust`. The generator checks dispatch coverage against the Rust enums.

## Archived chain result

Both replays verified all 2,259 blocks. Every authenticated engine entry and count matched the full mapping after every block. The final archived ledger contains 3,981 rows. Its bare SBK1 digest is `e8177fe238fdc89bb54d0aefd7a0205186a3e8f84151b0ceb8878800cbc66430c103373cfc0523ba372fed1a79a3dc62`.

| Height | Changed rows | Diff + engine commit (ms) | Main ledger storage (ms) | Main primary state root (ms) | Main sum (ms) |
|---:|---:|---:|---:|---:|---:|
| 100 | 0 | 4.427 | 62.323 | 7.725 | 70.048 |
| 1,000 | 3 | 12.597 | 108.271 | 39.509 | 147.780 |
| 2,000 | 2 | 125.824 | 1,653.596 | 492.520 | 2,146.116 |
| 2,259 | 2 | 9.065 | 1,393.439 | 497.290 | 1,890.729 |

[All block measurements](blocks.csv) include the paired storage and root observations from the keyed binary. The [single-transaction measurements](isolated-transactions.csv) cover 2,090 blocks without pre-state effects. The largest isolated observation was 39 rows for `vault_bridge_bucket_impair` at height 792. Block 1,941 had the largest net block delta at 99 rows. The main sum adds ledger storage and primary multi-domain root time.

## Isolating height 2,000

Set `POSTFIAT_LEDGER_HEIGHT_2000_CAPTURE` to a fresh directory and run the ignored archive test above. This mode checks all historical blocks and retains the parent rows and the two executed writes at height 2,000. It skips the redb timing pass, compares every row at heights 100, 1,000, 1,999, 2,000 and 2,259, and samples the full SBK1 fold at four of those heights. Leave the variable unset for the original every-height full-row comparison.

`LEDGER_PHASE_US` gives height, changed keys, projection, interpreter setup, authenticated path lookup, parent value checks, record encoding, tree staging, append, sync, and total microseconds. Capture-file writes are excluded. Phase durations include scheduling and work between the named engine events.

Keep the same capture directory and run:

```sh
cargo test --locked -p postfiat-node --lib --features keyed-ledger \
  keyed_ledger_replay::repeated_height_2000_storage -- --ignored --exact --nocapture
```

This second test alternates the captured delta with its inverse on a scratch engine. It times 60 forward commits, checks every wrapped root, and reports the seven engine phases and total microseconds. The first forward sample reads from a fresh pack. Subsequent samples update the same keys on a warm engine. It uses a local fixture identity and excludes transaction execution, signatures and transport.
