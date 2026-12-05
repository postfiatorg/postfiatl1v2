# Standalone ledger state engine

The default library exposes the SHA3-384 S1 bare root and domain wrapper in [Part S at the build revision](https://github.com/postfiatorg/postfiatl1v2/blob/77d9c1603abb2e1c77709f15e79a2f41e78e1be2/docs/specs/ledger-state-by-key-v1.md). The caller owns canonicalization, historical execution, evidence authentication and the signed root schedule.

## Storage candidate awaiting specification corrections

The independent review of the pinned revision found five open storage rules. The optional `storage-candidate` feature exposes the research implementation used for crash and growth measurements. The revised [Part S at 39e6a3370](https://github.com/postfiatorg/postfiatl1v2/blob/39e6a33704b2031d9c50bd37636798ed67d086ac/docs/specs/ledger-state-by-key-v1.md) changes the retry contract, checkpoint format, tail classification, archive and segment lifecycle. The candidate implements the earlier PFCHK2 format.

## Exercising the candidate

1. Construct `Config::new(origin, limits, local_seal_key)`. Supply the independently pinned wrapped genesis root. Choose byte limits for the largest legal record, interpreter output, authenticated old values and copy-on-write branches. The branch reservation allows up to 384 branches per net mutation. Size the resident index separately.
2. Call `Engine::create` with a fresh directory, the configuration, an iterator of raw key/value pairs, the verifier and the optional witness. `create_sorted` accepts strictly increasing SHA3-384 key paths and streams the pack. Keep the local seal key available across restarts. `Engine::open` exclusively locks the store and verifies it before returning a writer.
3. Implement `Fn(&View, &[u8]) -> io::Result<Block>`. Check the evidence against the pinned parent and the historical rules. Constrain decoding and allocation inside the callback. Return the derived metadata, ordered receipts and ordered changes. A present empty value is a put of an empty vector.
4. Use `commit(height, id, evidence)` when the caller knows the identity, including for retries. `apply(evidence)` verifies the next child. A successful new commit includes one journal fsync. A write, sync or witness-advance error requires reopening the writer.
5. Clone `engine.view()?` to pin a published root and its backing files. `get` returns verified bytes or authenticated absence. `visit` enumerates that snapshot in path order. The foreground block path only visits touched paths.
6. At genesis or a verified due height, call `begin_checkpoint(free_space_reserve)`. Run the returned handle's `build()` on a worker. Continue writing. Pass the result to `finish_checkpoint` under the writer lock. It replays the suffix against the new backing files and installs CURRENT. Call `collect` after older readers finish. The original genesis pack stays available for historical replay.

Ordinary durability depends on successful fsync and directory persistence. For rollback detection, bind a failure-independent authenticated implementation of `Witness` to this store before opening it. Provision its origin once. Its compare-and-advance must be atomic, durable, monotonic and idempotent. Supply the same witness policy on every open. An unavailable or divergent witness prevents serving a new tip. Recovery can require certified evidence from outside the store when acknowledged bytes are missing.

The workspace test split runs `cargo test --locked -p postfiat-state-engine --features storage-candidate`. The golden binary fixture comes from the independent Python specification script. The subprocess crash tests use a separate acknowledgment filesystem. Set `STATE_ENGINE_ACK_DIR` to a mounted second device to run them across devices.

## Growth qualification

On Linux with 4 KiB pages, set `CARGO_TARGET_DIR` and run `scripts/test-state-engine-growth SCRATCH NEW_OUTPUT` from the repository root. Supply existing scratch space for the genesis packs, two generations under load, retained journal segments and streaming replay. The command writes individual samples, cold-start timings, the two deliberately injected scans, compaction observations and a gate report. `--check-only SCRATCH OUTPUT` rechecks existing samples.

The generator uses seed `706f737466696174` (hex), the published account/fence sizes and the three pinned prototype genesis roots. The default qualification uses eight compute workers and 32 blocking read workers. Each cache arm opens its own store in a fresh process. Cold reads require nonresident sampled pages before each block, residency after it, and physical read coverage for the independently calculated page union. Warm controls preload those same bytes. The engine's diagnostic feature counts tree hashes, visited paths and enumeration work. The signed-node, power-cut and validator-throughput qualifications belong to later slices.
