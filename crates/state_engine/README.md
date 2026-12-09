# Standalone ledger state engine

The default API implements Part S for raw key/value state. A caller supplies the pinned origin, a local 32-byte seal key and a deterministic historical interpreter. The engine authenticates the rows, folds the SHA3-384 tree, checks due roots and owns durable publication. [Part S at the build revision](https://github.com/postfiatorg/postfiatl1v2/blob/39e6a33704b2031d9c50bd37636798ed67d086ac/docs/specs/ledger-state-by-key-v1.md)

## Opening and writing

1. Build a `Config` from the independently pinned `Origin` and local `Limits`. Set the record limit high enough for every legal historical and active record. Set the staging limit and the engine memory budget, maximum reader leases and the minimum free disk space. The budget counts engine-owned memory only: 160 bytes per row of the published index, the decoded state the host reports with `set_host_state_bytes`, and live reservations. It does not sample process RSS, so unrelated host allocations cannot halt the engine. Interpreter implementations must bound their own allocations and resolve their staged writes before consulting the parent.
2. Initialize a fresh directory with `Engine::create`. Use `create_sorted` for a stream ordered by the 48-byte tagged key hash. Open an existing directory with `Engine::open`. Both paths check the pinned root when verifying genesis.
3. Call `submit(height, id, evidence)` to verify and append a new block. Publication follows the segment fsync and optional witness advancement. Only the exact evidence for the current positive tip can succeed as a retry. Reopen after an uncertain write, sync or witness response.
4. Use `engine.view()?` for a leased immutable snapshot. Its `get` distinguishes a missing key from a present empty value. Its `visit` streams canonical rows in path order. Drop the snapshot to release the lease.

## Checkpoint and recovery

At a published due tip above the installed cut, call `begin_checkpoint(reserve)` and run the handle's `build` on a worker. The writer can continue on the synced successor. Each closed WAL segment contributes one immutable evidence file under `archive/`. The worker verifies those records against the installed base, writes the path-ordered rows and PFCHK3 manifest, and builds the replacement index while copying verified seals. The worker applies accumulated post-cut edits to that index. Pass the result to `finish_checkpoint`. After the pointer is durable the writer publishes the replacement under all post-cut edits, including deletes. Call `collect()` to reclaim retired files after old readers finish.

Ordinary reopening checks CURRENT, the pack, and every archived height from pinned genesis. A separately provisioned `Anchor` can identify a previously fully verified cut. S12 requires a seal check for every row, a file checksum and an independent fold before either kind of open returns. Run `scrub_archive` to check historical availability. Replay periodically copies reachable rows to a fresh scratch file when discarded records exceed the live pack size. A witness that predates the anchor requires a full replay. The original genesis generation and installed archive are retained for this purpose.

For rollback detection, provision a failure-independent authenticated `Witness` for the store and domain. Its compare-and-advance must be durable, monotonic and idempotent. Reopening requires the witnessed pair on the verified chain. An exact retry in witness mode queries witness availability and tip identity. A damaged final append can only be discarded with separate authenticated confirmation binding the verified tip, exact segment boundary, size and digest. Interpreters report independently detected invalid evidence with `InvalidData`. Other errors, including temporary interpreter failures, stop recovery without consulting damaged-append confirmation. The default witness implementation refuses repair.

Use `Engine::rebuild_pfchk2` with a distinct, fresh destination to migrate a PFCHK2 store. It verifies the old genesis, archive and pack against independent execution, replays the WAL suffix, and installs the reconstructed directory. Keep the configured witness available during migration.

## Tests and growth measurements

Run `cargo test --locked -p postfiat-state-engine`. The workspace split includes the engine's ordinary tests. The checked-in WAL and checkpoint fixtures come from the independently executable Part S vectors. The process-exit tests keep the witness and acknowledgement oracle on a separate filesystem. Set `STATE_ENGINE_ACK_DIR` to exercise a second mounted device.

On Linux with 4 KiB pages, run `scripts/test-state-engine-growth SCRATCH NEW_OUTPUT`. Alternatively set `STATE_ENGINE_SCRATCH` and `STATE_ENGINE_SAMPLES` and run `cargo test --locked -p postfiat-state-engine --test growth cold_growth_qualification -- --ignored --exact`. The script builds its executable under scratch unless `CARGO_TARGET_DIR` is set. Allow 100 GiB of local scratch and 64 GiB of RAM for the three-size run. Pass `--one-million` for a single-size smoke run that also exercises 4,100 changes. The table shows latency and growth gates. CSVs retain every sample and `gate.json` lists every failure. To reuse prebuilt genesis on the same filesystem, pass `--prepared DIRECTORY` or set `STATE_ENGINE_PREPARED` for the ignored test. Each size directory contains `base` and `positions`. Each timed process still verifies the pack, rebuilds its index and controls page residency. The output includes all samples, fresh-process startup, phase timings, two deliberate scans and two concurrent compactions at each size.

The qualification uses seed `706f737466696174` (hex), eight compute workers, a dedicated 32-thread read pool with offset-sorted io_uring batches of up to 128 reads and a positioned-read fallback, a 64 MiB record limit, 1 GiB staging limit, 48 GiB engine memory budget and 16 reader leases. Cold samples evict the packed rows and the synced WAL, verify the selected pages with mincore and require physical reads covering those pages. The queued path measures reads during the isolated value-read phase, including kernel worker I/O charged to the process. The fallback measures the dedicated reader threads. Warm controls preload the same old values. The process measures synthetic storage commits through fsync.

## Candidate roots and durable tip reads

`preview_wrapped_root(version, changes)` stages the candidate against the current parent and returns the wrapped SBK1 root. Its tree and encoded record are temporary. Publishing still requires independent evidence verification through `submit`.

`verify_durable_tip()` returns the published height, block ID and wrapped root after checking the witness (if configured), the on-disk generation pointers, selected manifest, packed length, active segment length and, above the installed cut, the exact bytes of the published tip record. It compares against the authenticated writer state. Earlier records and untouched packed values retain their normal reopen, scrub and authenticated-read checks.

## Local checkpoint copies

`export_checkpoint(fresh_destination)` writes the installed cut, including its origin generation and the evidence archive through the cut. It verifies the copy from genesis and publishes the directory by no-replace rename. A newer live WAL suffix stays with the source. To export the current due tip, install its checkpoint first. This administrative copy holds the writer borrow while it runs.

`import_checkpoint(source, fresh_destination, expected_cut, config, verify, witness)` verifies the copied files, replays the history and checks the expected identity before installing the destination. Supply the original store's local seal and independently known cut identity. The copy contains no seal key. This supports local backup and restore. Transferring trust or seal keys between validators needs a separate deployment policy.
