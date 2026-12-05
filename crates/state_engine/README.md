# Standalone ledger state engine

The default API implements Part S for raw key/value state. A caller supplies the pinned origin, a local 32-byte seal key and a deterministic historical interpreter. The engine authenticates the rows, folds the SHA3-384 tree, checks due roots and owns durable publication. [Part S at the build revision](https://github.com/postfiatorg/postfiatl1v2/blob/39e6a33704b2031d9c50bd37636798ed67d086ac/docs/specs/ledger-state-by-key-v1.md)

## Opening and writing

1. Build a `Config` from the independently pinned `Origin` and local `Limits`. Set the record limit high enough for every legal historical and active record. Set staging and process resident byte limits, maximum reader leases and the minimum free disk space. Interpreter implementations must bound their own allocations and resolve their staged writes before consulting the parent.
2. Initialize a fresh directory with `Engine::create`. Use `create_sorted` for a stream ordered by the 48-byte tagged key hash. Open an existing directory with `Engine::open`. Both paths check the pinned root when verifying genesis.
3. Call `submit(height, id, evidence)` to verify and append a new block. Publication follows the segment fsync and optional witness advancement. Only the exact evidence for the current positive tip can succeed as a retry. Reopen after an uncertain write, sync or witness response.
4. Use `engine.view()?` for a leased immutable snapshot. Its `get` distinguishes a missing key from a present empty value. Its `visit` streams canonical rows in path order. Drop the snapshot to release the lease.

## Checkpoint and recovery

At a published due tip above the installed cut, call `begin_checkpoint(reserve)` and run the handle's `build` on a worker. The writer can continue on the synced successor. Each closed WAL segment contributes one immutable evidence file under `archive/`. The worker verifies those records against the installed base, writes the path-ordered rows and PFCHK3 manifest, and builds the replacement index. Pass the result to `finish_checkpoint`. After the pointer is durable the writer publishes the replacement under all post-cut edits, including deletes. Call `collect()` to reclaim retired files after old readers finish.

Ordinary reopening checks CURRENT, the pack, and every archived height from pinned genesis. A separately provisioned `Anchor` can identify a previously fully verified cut. Run `scrub_archive` to check its historical availability. A witness that predates the anchor requires a full replay. The original genesis generation and installed archive are retained for this purpose.

For rollback detection, provision a failure-independent authenticated `Witness` for the store and domain. Its compare-and-advance must be durable, monotonic and idempotent. Reopening requires the witnessed pair on the verified chain. An exact retry in witness mode queries witness availability and tip identity. A damaged final append can only be discarded with separate authenticated confirmation binding the verified tip, exact segment boundary, size and digest. The default witness implementation of that confirmation refuses repair.

Use `Engine::rebuild_pfchk2` with a distinct, fresh destination to migrate a PFCHK2 store. It verifies the old genesis, archive and pack against independent execution, replays the WAL suffix, and installs the reconstructed directory. Keep the configured witness available during migration.

## Tests and growth measurements

Run `cargo test --locked -p postfiat-state-engine`. The workspace split includes the engine's ordinary tests. The checked-in WAL and checkpoint fixtures come from the independently executable Part S vectors. The process-exit tests keep the witness and acknowledgement oracle on a separate filesystem. Set `STATE_ENGINE_ACK_DIR` to exercise a second mounted device.

On Linux with 4 KiB pages, set `CARGO_TARGET_DIR` and run `scripts/test-state-engine-growth SCRATCH NEW_OUTPUT`. Alternatively set `STATE_ENGINE_SCRATCH` and `STATE_ENGINE_SAMPLES` and run `cargo test --locked -p postfiat-state-engine --test growth cold_growth_qualification -- --ignored --exact`. Supply space for genesis, two additional generations, their WALs and archive replay. To reuse prebuilt genesis on the same filesystem, pass `--prepared DIRECTORY` or set `STATE_ENGINE_PREPARED` for the ignored test. Each size directory contains `base` and `positions`. Each timed process still verifies the pack, rebuilds its index and controls page residency. The output includes all samples, fresh-process startup, phase timings, two deliberate scans and two concurrent compactions at each size.

The qualification uses seed `706f737466696174` (hex), eight compute workers, 32 blocking read workers, a 64 MiB record limit, 1 GiB staging limit, 48 GiB process resident limit and 16 reader leases. Cold samples evict the packed rows and the synced WAL, verify the selected pages with mincore and require physical reads covering those pages on the dedicated old-value workers. Warm controls preload the same old values. The process measures synthetic storage commits through fsync.
