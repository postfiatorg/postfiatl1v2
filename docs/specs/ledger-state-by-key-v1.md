# Part S. Ledger state by key (SBK1 Core and SBK2 Target Architecture)

A block should pay only for the entries it touches, not for total chain size. Keyed storage on `public/main` replaced the legacy whole-ledger rewrite, yet leaves four scaling constraints (Section 1): linear RAM indexing, full-pack checkpoint rewrites, linear-time cold restarts, and synchronous critical-path commits with sibling-process writer stalls.

This specification has four parts:

1. **Verified Baseline (Section 1):** Live `crates/state_engine` and `crates/node/src/keyed_ledger/runtime.rs` behavior on `public/main` (`5e932d7f7`), plus earlier standalone prototype measurements (Section 6.1).
2. **Normative SBK1 Core (Section 2: S1–S5) and Target `SBK2` Consensus Extensions (Section 2b — not yet built):** Consensus state-root rules and companion Part R bounds, independent of local disk layout.
3. **Cross-Backend Safety and Legacy v1 Disk Profile (Section 3: S6–S15; Section 4 vectors):** Shared safety and log-recovery rules (S9, S12–S15) alongside the legacy `PFWAL2`/`PFCHK3` disk layout currently running on `main` (S6–S8, S10–S11).
4. **Target Storage and Execution Architecture (`SBK2`, Section 5 — designed, not yet built on `main`):** One unified append-only engine (`PFSEG1`), pre-block prefetching, 64-shard Merkleization, adaptive P2P state sync, and an optional LMDB secondary read index. All `SBK2` figures are analytical targets gated on Section 6's hardware qualification before uncapped mainnet launch.

A standalone engine implements SBK1 Core with a test interpreter. A validator pairs it with [Part R](ledger-rows-and-execution-v1.md) and [Part B](block-and-vote-format-v1.md).

### Key Terms Used in This Document

| Term | Meaning in Part S |
|---|---|
| **Due block** | A block whose schedule requires a consensus-signed state root (`C_root = 1` means every block is due). |
| **Cut (`C`)** | A durable, already-synced due tip chosen as the boundary for a local checkpoint. |
| **Barrier** | The brief exclusive lock around the single writer while switching segments or rebasing an index. |
| **Overlay** | In-memory map of writes and tombstones applied above the last installed checkpoint cut. |
| **Lease** | A pinned read-only handle keeping an immutable snapshot and its backing files alive until released. |
| **`PARKED`** | State where a sibling process (`rpc-serve`, `postfiat-node rpc`) acquires the engine lock and cancels an in-flight background cut. |
| **Fence** | A FastPay version-fence record retained in ledger state to prevent payment replay across heights. |

---

## 1. Verified Baseline: On Main Today

This section states the code-verified state of `public/main` (`5e932d7f7`) once so later sections do not repeat it.

- **Deployed crates:** `crates/state_engine` (PR #554 through #602) implements SBK1 (`PFWAL2`, `PFCHK3`, SHA3-384 sparse Merkle fold, HMAC-SHA3-384 seals) and runs live on `postfiat-testnet-1`.
- **Node limits (`crates/node/src/keyed_ledger/runtime.rs`):** `record = 128 MiB`, `stage = 256 MiB`, `resident = 8 GiB`, `leases = 16`, and `disk_reserve = 256 MiB`.
- **Resident DRAM wall (`crates/state_engine/src/tree.rs`):** Packed 16-row leaf buckets (`BUCKET = 16`) keep raw keys, 48-byte value hashes, file offsets, and upper branches entirely in DRAM. `Runtime` also retains a cloned `Arc<LedgerState>` and `Mirror` alongside `redb`. In the earlier 21M-key standalone prototype (Section 6.1), allocated index memory began at `2.312 decimal GB` (`110.10 B/entry`) and median RSS was `2.19 GiB` (`111.98 B/entry`). Monolithic `PFCHK3` compaction holds live and replacement indexes concurrently (`~220 B/entry` peak). Under `runtime.rs`'s `8 GiB` cap (`8,589,934,592 B`), validators hit a compaction ceiling near `25M–35M` keys (`35M x 220 B = 7.17 GiB`, leaving under `1 GiB` for overlays and `LedgerState`).
- **Checkpoints, stalls, and replay (`runtime.rs`, `checkpoint.rs`):** `Runtime::schedule_cut` targets a background cut every `256` blocks. When sibling processes open the engine, they park the writer (`PARKED`) and cancel in-flight cuts. A synchronous fallback (`sync_fallback`) then forces a cut when `installed == 0 && height >= 4`, when WAL lag reaches `>= 64` blocks past the 256-block target (bounding WAL suffix to `<= 319` blocks), or when `needs_restart_anchor && height - installed >= 4`. On reopen, `RestartAnchor` (in `redb`) skips genesis-to-cut archive replay, yet `Engine::open_wait` still reads 100% of `gen/<hash>/rows` and rebuilds the full RAM index (`O(N)`). Missing anchors fall back to genesis replay (`O(height)`). Likewise, `import_checkpoint` replays heights `1..=cut.height` sequentially from JSON (`O(height)`).
- **Read path (`crates/state_engine/src/reads.rs`):** Offset-sorted `tokio_uring` batches (`DEPTH = 128`, threshold `>= 32`) with rayon seal verification and `preadv` fallback run synchronously inside `submit` with eager per-block folding.

### Operational Runway on `main` Today

Until `SBK2` (Section 5) is built and qualified, any deployment on `PFWAL2`/`PFCHK3` must enforce a hard `<= 20M`-key live-state cap in Part R and isolate RPC traffic onto separate follower nodes. From genesis, that cap binds on the following schedule:

| Net New Live Keys / Day | Representative Workload | Time to Reach 20M-Key Cap |
|---|---|---|
| `10,000 / day` | Low-churn institutional accounts and reserves | `~5.5 years` (`2,000 days`) |
| `100,000 / day` | Active institutional accounts and orderbook | `~6.6 months` (`200 days`) |
| `500,000 / day` | Heavy FastPay fence accumulation or broad adoption | `~40 days` (`1.3 months`) |

---

## 2. Normative SBK1 Core (Consensus State Contract: S1–S5)

Sections S1–S5 define the consensus state-root and deterministic transition rules. They are strictly decoupled from local disk format.

### S1. Origin and authority

Pin chain ID bytes (1–64 octets), a 48-byte genesis digest, `u32` initial protocol version, 48-byte genesis parent ID, uniquely keyed canonical genesis rows, and their expected wrapped root. Verify the entire genesis fold on initialization. Height zero has no block evidence. Genesis serves as the first checkpoint for every schedule. Every block is due at launch (`C_root = 1`).

### S2. Interpreter

`verify_execute(parent_view, evidence)` is deterministic. The immutable view exposes `height`, `tip_id`, `prev_checkpoint_height`, `prev_checkpoint_wrapped` (the latest due pair **through** that view, or genesis), and authenticated point reads returning `Missing` or `Present(bytes)`. The interpreter resolves its own staged writes before reading the parent. Its only other authority is the pinned origin. It verifies signed inputs, active authority and schedule, and all receipt, change, and effects commitments. It returns height, parent and child IDs, protocol version, previous checkpoint pair, due flag, optional expected signed root, ordered receipt bytes, and ordered raw `Put`/`Delete` operations. Failure discards the stage.

### S3. Submit and retry

Serialize `submit(h, id, evidence)` against the published tip. The caller's `u64` height and 48-byte ID are claims. Apply these cases in order after checking request size against the configured record budget:

| Request | Result |
|---|---|
| At a nonzero published tip, same height, ID **and exact evidence octets** | Return the existing tip. No interpreter call, append, sync, or witness advance. |
| Any other height at or below tip, or a gap above tip | Reject. Includes genesis, stale retries, conflicting IDs, and different encodings of evidence for the same tip ID. |
| Exactly `tip + 1` (checked addition) | Run S2. Require returned height and child ID equal the claims, parent ID equal the tip, and previous checkpoint pair equal the view's pair. Continue with S4–S5 and local commit. |

Retain the latest verified evidence (or a size-bounded read of its pinned location) across publication and reopen. Reconcile an uncertain writer before accepting **any** submit, including a retry. A read pins one immutable snapshot and root until release.

### S4. Canonical bytes and sparse Merkle fold

`H` is raw SHA3-384 (48 bytes: 192-bit classical collision resistance, 128-bit quantum collision resistance under BHT, ~192-bit quantum preimage resistance under Grover). Numeric hash tags `00`–`04` are single octets. Quoted literals are ASCII without terminators. All integers are unsigned big-endian. `B(x)` is `u32(octet length)` followed by `x`. An option is `00` for absent or `01` followed by its payload. Reject other tags, padding, trailing data, overflow, and unrepresentable lengths or counts. Check every allocation against remaining input and configured budgets. The raw SBK1 v1 storage API admits an empty key and a present empty value, with structural ceilings `key <= u32::MAX` and `value <= u32::MAX - 49` because `B(sealed)` adds a 49-byte prefix. Protocol record and memory budgets bind earlier.

```text
p = H(03 || key)                 v = H(02 || value)
leaf = H(00 || p || v)           branch(l,r) = H(01 || l || r)
T(empty,d) = 48 zero octets
T({one row},d) = leaf
T(multiple,d) = branch(T(rows with bit d of p = 0,d+1),
                       T(rows with bit d of p = 1,d+1))
bare = T(live rows,0)
wrapped = H(04 || "postfiat.state.sbk1" || u16(len(chain_id)) || chain_id
            || genesis_digest || u32(protocol_version) || bare)
```

Bits run most significant first, `0` through `383`. A singleton contributes its leaf at any depth. On delete, lift a sole remaining leaf; never retain a branch through an empty sibling. Two leaves sharing 383 bits produce 384 branches. Point reads verify value authenticity, key identity, value hash `v`, and the Merkle path to the pinned `bare` root. Prove absence with an authenticated empty child or different-path singleton; a missing index entry alone proves nothing.

### S5. Block transition

Pin the parent. For every touched path retain its raw key identity from the parent and all operations in the block, including absent deletes and writes subsequently undone. If two distinct keys claim one path `p`, reject before netting in either order. Apply operations in execution order to a private view. A missing delete does nothing. Compare final bytes with authenticated parent bytes and omit net no-ops. Emit one op per changed key in ascending unsigned lexicographic **raw key** order (shorter prefix first). Capture the old `v` from S4, absent only on insert. Physical locations, checksums, seals, and encryption nonces never enter the root.

Compute `bare` every block using the resulting live rows and wrap it using the returned protocol version. At a due height require the interpreter's signed root to equal `Some(wrapped)` and publish `(h, wrapped)` as the new checkpoint pair. At a non-due height require `None` and carry the previous pair forward. Never feed a block's own ID or resulting root into its input rows.

### Section 2b. Target `SBK2` Consensus Extensions (Companion Rules for Part R — Not Yet Built)

These target consensus-layer rules accompany `SBK2` in Part R without changing S4's fold or S5's per-block `bare` and `wrapped` semantics:

1. **Protocol size caps:** Bound protocol-legal keys to `max_key_bytes = 256 B`, values to `max_value_bytes = 1 MiB` (governance ceiling `16 MiB`), and block records to `max_record_bytes = 64 MiB`.
2. **Insert-only dynamic quadratic depth fees and 96-bit breaker:** Maintain the live row count `N` in a reserved consensus system key (`"sys/row_count"`), updated each block by net inserts minus net deletes. Compute baseline depth `D_base(N) = max(24, ceil(log2(max(N, 1))) + 12)`, which equals `39` at 100M keys and `42` at 1B keys. Charge a quadratic gas surcharge proportional to `max(0, touched_depth - D_base(N))^2` strictly on `INSERT`, where `touched_depth` is the resulting leaf depth after insertion. Never charge this surcharge on `UPDATE` or `DELETE`, preventing griefing against existing keys. Because an attacker can still pre-grind prefixes against predictable future keys, Part R derives protocol-generated keys with domain salts. Deterministically reject any transaction inserting a key whose branch depth exceeds `96` bits; honest collision probability across 1B keys is `(10^9)^2 / 2^97 ≈ 6.3 x 10^-12`.
3. **Prior-root historical MMR system key:** At height `h > 0`, append the prior finalized pair `(h - 1, wrapped(h - 1))` into an append-only SHA3-384 Merkle Mountain Range (MMR) stored in reserved system key `"sys/root_mmr"` (encoded as `u64(leaf_count) || peak_count:u8 || peaks * 48`). Because only `h - 1` enters block `h`, S5's ban on self-referential roots stays intact while enabling stateless `O(log height)` historical verification against the latest finalized tip root.

---

## 3. Cross-Backend Safety and Legacy v1 Disk Profile (S6–S15)

Sections S6–S15 follow S1–S5 in strict numerical order. **S9, S12, S13, S14, and S15 apply across both v1 and `SBK2`** (S14 and S15 govern segment discovery and tail recovery for both `PFWAL2` and `PFSEG1`'s global log). Sections **S6–S8 and S10–S11** specify the legacy `PFWAL2`/`PFCHK3` disk layout running on `public/main` today, verified by Section 4's vectors and replaced by `PFSEG1` (Section 5) before uncapped mainnet.

### S6. Journal bytes (`PFWAL2` — Legacy v1 disk profile; `op` reused by `PFSEG1`)

Each new block has one record in an already created and directory-synced segment. `SHA256` returns 32 raw bytes. Use one provisioned 32-octet local seal key throughout a store; loss or mismatch requires verified repair.

```text
sealed(K,V) = 01 || HMAC-SHA3-384(local_key,
  "postfiat.transactional-store.value.v1" || 00 || u16(8) || "state_v1"
  || B(K) || u64(len(V)) || V) || V
op = kind:u8 || B(K) || opt(old_value_hash:48) || [B(sealed(K,V)) if kind=1]
record = u64(total bytes including length and checksum) || "PFWAL2" ||
  u64(height) || parent_id:48 || id:48 || u64(previous_checkpoint_height) ||
  previous_wrapped:48 || opt(due_bare:48) || opt(due_wrapped:48) ||
  B(evidence) || u32(receipts) || receipts * B(receipt) || u32(ops) || ops * op ||
  SHA256(all preceding record bytes, including length)
```

Kind `1` puts; kind `2` deletes a present key. Both roots are `Some` exactly when due. Minimum structural length is `220` bytes (`8 + 6 + 8 + 48 + 48 + 8 + 48 + 1 + 1 + 4 + 4 + 4 + 32 = 220`). Enforce a fixed store maximum record length before staging or allocating. On replay verify every outer field, count, receipt, sorted key, old hash, kind, and exact unsealed bytes against S2–S5; a stale sealed value for the same key fails.

### S7. Commit (Legacy v1 disk profile)

Append the complete record handling short writes, then `fsync` the segment once. In witness mode, perform S13 next. Atomically publish the new view and tip evidence only after those steps finish. Any uncertain write, sync, or witness response stops the writer until reopen and reconciliation.

### S8. Segment boundary (Legacy v1 disk profile)

Heights in filenames are 16 lowercase zero-padded hex digits. A file `wal/<first>` holds consecutive S6 records starting at `first`. Keep one writer and at most one compaction.

- **New-store initialization:** Create `wal/`, `archive/`, and `gen/`, then `fsync` their parent directory. Create and `fsync` empty segment `1`, sync `wal/`, and install the genesis generation under S11 before serving.
- **Cut boundary:** Under the writer barrier, select the current already-synced due tip `C` strictly above the installed cut. Pin its exact view and switch post-cut writes to a new overlay. Create and `fsync` the empty successor at `C+1`, then `fsync` `wal/` before releasing the barrier. Reuse an existing empty successor at `C+1` left by an aborted cut after verifying it is empty.

### S9. Immutable evidence archive `A(C)` (Applies to v1 and `SBK2`)

Outside live state, `archive/<first>` stores consecutive closed evidence blobs (`B(evidence)` per height, no header or trailer, no empty files) for one closed WAL or global `PFSEG1` log segment. For installed cut `P` and target `C`, archive only newly covered heights `P+1..C` in increasing order without rereading `1..P`. Write via synced temp file, no-replace rename, and directory `fsync`. Reuse an orphan only after exact byte match and halt on conflict. Define `A(0)` as 32 zero octets; for each segment `s` spanning `i..j`:

```text
A(j) = SHA256("PFARC1" || A(i-1) || u64(i) || u64(j) || u64(len(s)) || SHA256(s))
```

During full replay parse from filename `1` to exact EOF to derive `j`, opening `j+1` through `C`. Reject gaps, empty files, framing errors, or wrong endpoints. Never delete installed archive prefixes or rehash `1..P` during compaction.

### S10. Generation bytes (`PFCHK3` — Legacy v1 disk profile)

Stream the pinned cut mapping, verify seals and value hashes, and fold against pinned `bare` and `wrapped` roots. `rows` sort in strictly ascending unsigned lexicographic order of `p = H(03 || key)`; reject duplicate paths, wrong row counts, and trailing bytes. WAL ops sort by raw key.

```text
rows = row_count repetitions of B(key) || B(sealed(key,value)) in increasing p order
manifest = "PFCHK3" || genesis_digest:48 || u64(C) || tip_id(C):48 ||
  u32(version_at_C) || bare(C):48 || wrapped(C):48 || u64(row_count) ||
  u64(len(rows)) || SHA256(rows) || A(C):32 || opt(B(tip_evidence))
CURRENT = SHA256(manifest)                      # raw 32 octets, exact EOF
```

Store `rows` and `manifest` under `gen/<lowercase hex of CURRENT>/`. At zero use pinned genesis metadata, `A(0)`, and `None`; at `C > 0` require `Some(exact evidence at C)`. Never interpret `PFCHK2` as `PFCHK3`.

### S11. Publish, rebase, reclaim (Legacy v1 disk profile)

Follow these durability steps in strict order:

1. **Install generation:** After the archive extension is durable, `fsync` new `rows` and `manifest`, `fsync` their temp directory, rename it under `gen/`, and `fsync` `gen/`.
2. **Flip `CURRENT`:** Write, `fsync`, and close a temp `CURRENT`, rename it over `CURRENT`, and `fsync` the root directory. Any uncertain publication stops cleanup and requires reopen.
3. **Rebase index:** Build the replacement index off the writer path. Under the barrier, replace the base at `C` beneath the post-cut overlay without walking the live map, verifying that tip height, ID, and `bare` root match.
4. **Reclaim retired files:** Unlink covered WAL and superseded generations only after durable `CURRENT`, successful rebase, and release of the last reader lease, then `fsync` the directories.

Pre-declare finite caps for reader leases, total resident memory, and disk reserve. Refuse new leases at cap and apply backpressure without revoking pinned views. If a replacement index exceeds the resident memory cap, declining compaction lets WAL segments accumulate — a limitation removed by `SBK2`.

### S12. Authenticate the starting view (Applies to v1 and `SBK2`)

Load `CURRENT`, verify manifest digest, grammar, pinned domain, cut metadata, and tree fold. Ordinary full verification replays every archived block `1..C` from pinned genesis under S2–S5, checking `A(C)`, tip evidence, due status, tip ID, version, both roots, and canonical rows.

A separately provisioned **trusted local anchor** binding `(chain_id, genesis_digest, C, tip_id, CURRENT_digest)` for a previously verified cut replaces only genesis-to-`C` replay; never self-provision trust from `CURRENT`. On `main` today (`PFCHK3`), trusted-anchor reopen scans all `rows` (`O(N)`). Under `SBK2` (Section 5), reopen folds only the `2^r` persisted subtree descriptors (`O(subtrees)`) plus any uncheckpointed global log suffix (`O(log_suffix)`), auditing untouched cold segments asynchronously via a throttled background scrubber.

### S13. Durability and monotonic rollback witness (Applies to v1 and `SBK2`)

Ordinary mode assumes durable `fsync` and directory syncs survive the specified failure; silent local rollback to a valid shorter prefix is otherwise undetectable. In rollback-detecting mode, every writer (including followers) uses an authenticated, failure-independent monotonic witness per store/domain. Provision genesis once. Between local `fsync` and publication, compare-and-advance `(parent height, ID)` to `(child height, ID)` (an equal child succeeds idempotently). Query on uncertain response; never reset from disk.

On recovery, require the witnessed pair on the verified chain and advance through surviving verified descendants before publication. If the witness predates a trusted cut, prove ancestry via full replay. Missing witnessed bytes require certified repair, conflicting IDs fence the store, and an unavailable witness prohibits reads and acknowledgements.

### S14. Segment discovery (Applies to v1 `PFWAL2` and `SBK2` `PFSEG1` log)

Starting at mandatory segment `C+1`, replay consecutive records. Ignore segments starting `<= C` and reclaim under S11 (or `PFSEG1` compaction). Require each later segment's named height to equal `prev_height + 1`; halt on gaps, overlaps, empty interior segments, or short interior records. One empty **last** segment at `tip+1` is legal (`fsync` file and directory before append). Complete valid records replay once even if acknowledgement never returned.

### S15. Tail decision, in order (Applies to v1 `PFWAL2` and `SBK2` `PFSEG1` log)

At a record boundary, clean EOF ends a segment. For nonempty remaining bytes:

1. **Length bounds:** Once all 8 length bytes exist, verify the big-endian total lies in `[min_len, configured maximum]` (`min_len = 220` for `PFWAL2`; `270` for `PFSEG1`) before testing `remaining < total`. Zero length is corrupt.
2. **Prefix validation:** Match available octets of magic, expected height, parent ID, and header fields. Validate inner fields within `total - 32` (tags, space, ordering, seals, op-list alignment). Once evidence is complete, run S2–S6 and compare every available byte to the canonical record, including declared total and checksum prefix.
3. **Ordinary truncation:** If `total` bytes exist, require full verification and checksum. Any contradiction in steps 1–3 is corruption (halt; never shorten corrupt or zeroed headers). In ordinary mode, truncate a still-consistent **proper prefix** in the last segment to the previous good boundary and `fsync` before append.
4. **Witness reconciliation:** In witness mode, locate the witnessed pair first. Truncate a consistent short final append only if the verified prefix contains that pair. Corrupt final appends require independent authenticated reconciliation confirming the verified tip and no acknowledged trailing bytes; otherwise halt for repair. Never discard a witnessed height.

---

## 4. Storage Vectors (Byte-Exact SBK1 Reference)

Use chain bytes ASCII `T`, genesis digest zero x48, version `1`. Keys `a`, `b` and value `v` are single ASCII octets. Test origin is empty; parent ID for this fixture is zero x48. Test interpreter returns ID `11` hex x48, height `1` due, no receipts, `Put(a, empty)` for evidence ASCII `X`. Seal key is octets `00..1f`. Height `2` (ID `22` hex x48, evidence `Y`, non-due) updates `a` to `v` and inserts `(b, v)`, `(d, empty)`, `(e, x)`. Height `3` (ID `33` hex x48, evidence `Z`, due) deletes `e`. Cut at `1` and `3` (archive segments `X` and `Y, Z`). WAL ops at `2` sort `a, b, d, e`; packed keys at `3` sort `d, a, b` by path `p` (raw order `a, b, d`; untagged hash order `d, b, a`). Run `scripts/test-ledger-state-spec -v` to reproduce every byte.

| Action or bytes checked | Expected hex |
|---|---|
| Start empty or delete the last key | `00` repeated 48 times |
| `Put(a, empty)` | `06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866` |
| Then `Put(b, v)`, or insert the pair in reverse | `22869d07be2393d3591d5ae6ec0434a12af583e43ebbe61d0575e9cb196830c29b59e7ed790c50272c3596af9a1fd0a2` |
| Wrapped root after deleting `b` from the pair (another delete leaves it unchanged) | `342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd` |
| MAC for `(a, empty)` | `f976bc590f9f977c3429471ccf13225441c9d349036a9c81ba42aa24fb79f252d65d62010bdbaee62e78cabc96a1cfcd` |
| SHA-256 of complete 377-byte height-one record including checksum | `53c53a68ae2c1b42f05a2885fc2349c6edfb639707e3dfef83947677c87f5762` |
| SHA-256 of non-due update/insert record at 2 | `9adaa141637529cf301c6ee770efe1c4075b747c6d9b4cded4d8d0fe0329a8e0` |
| SHA-256 of due delete record at 3 | `c7c5348adbd79485601be2fc7c14ecbd44b4cc1fc44621a94e2277f337e8add1` |
| Exact `rows` at 3 | `00000001640000003101667f4c427c296b7c53db41f9402944faa166afc240e5be62552e48c631f814fdc70ee4bcacfec78fa9364bae18a7da05000000016100000032012bdc60ee17d8ffceb9a088faaf5fb7fb48cf408306aec9212590685204b6f29391b11946d600ed0b6699becb172d04a17600000001620000003201ead7b9e773f7d22019d4d9ef3a469015742453515f55189085c54cbdda879e59f73512ccd9946a772a7f7bdfe8926a3c76` |
| `A(3)` for archive segments `[1]` and `[2, 3]` | `7dfad557c483ded4c1848d7ff2bdb35488fd43e9ef0bba18c51a0e5aabe9ef6d` |
| Exact `PFCHK3` manifest at 3 | `504643484b33000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333300000001e931e7c8b9a1d932c28cb831d4749696d2b818c68eee6b53eabecf96ec57d6817fd4f9f828bc516dd353ad3487f62fc22e7b99740829cb74a4f4539afaa3fc8cc81063d3ce39dd483eb9f87603869f7f4aa0ad058825fe2687252152812b4540000000000000000300000000000000b0dc9858806211310e6a7cb068b52e0eed69b7f6c719d64d88b71f5a81407474577dfad557c483ded4c1848d7ff2bdb35488fd43e9ef0bba18c51a0e5aabe9ef6d01000000015a` |
| Exact `CURRENT` at 3 (SHA-256 of manifest) | `655f8604ae4e20f5995c4acfe757a562b618b5eb4d45d14b45925a1daeda5ab6` |

For the height-one `PFWAL2` tape, ordinary recovery must give these results (maximum record size `1,024` bytes):

| Last segment at height 1 | Result |
|---|---|
| First 376 of the 377 correct bytes | Truncate to zero, sync, keep genesis. |
| Same 376 bytes, declared total changed to 378 | Halt. Complete `X` already determines length 377. |
| First 9 bytes with wrong first magic byte, or length alone equal to `0`, `219`, or `1,025` | Halt before considering truncation. |
| All 377 bytes, no caller acknowledgement | Replay once. Retrying `(1, 11..11, X)` returns that tip. |
| All 377 bytes and an empty successor named for `2` | Resume in segment `2`. A successor named for `3` is a gap. |
| `CURRENT` selects cut `1`, WAL starts at both `1` and `2` | Start at `2`. Segment `1` is reclaimable after lease release. |

**Mandatory SBK1 v1 fault-injection suite:** Inject paths at the tree primitive to test collisions in both delete/put orders and keys sharing 383 bits. Compare all rebuilds against an independent recursive fold. Record acknowledgements on a separate device during crash tests. Interrupt every write, sync, switch, copy, rename, and directory sync; cover valid uncertain tails, omitted acknowledged tails, stale same-key seals, non-due surplus ops, pinned reader delete/recreate, corruption at equal witness height, second compaction `A -> B -> A`, and old-`CURRENT` recovery after archive sync. A witnessed rollback must never publish a shorter prefix.

---

## 5. Target Storage and Execution Architecture (`SBK2` — Not Yet Built on `main`)

`SBK2` replaces the legacy `PFWAL2`/`PFCHK3` disk layout before uncapped mainnet launch while reproducing bit-identical S4 `bare` and `wrapped` roots. Every `SBK2` latency and write-amplification figure below is an analytical design target rounded to two significant figures and gated on Section 6's hardware qualification.

### T1. Core Design Choices and Rejected Alternatives

1. **One unified append-only engine (`PFSEG1`) across all nodes:**
   Every validator and RPC node runs `PFSEG1`. It combines a single global sequential foreground log (`1` `fsync`/block, compatible with S9), 64 hash-prefix cold data shards compacted below `50%` live bytes, dynamically split 4 KiB `(p, v)` leaf-bucket pages below depth `r`, and a bounded leveled on-disk hybrid index adapted from [QMDB25].
   - *Why CoW B+Trees (LMDB/MDBX) are rejected as the primary authenticated store:* Uniformly hashed keys `p = H(03 || key)` destroy B+Tree spatial locality. Updating 4,100 cold hashed keys per 250 ms block writes `~12–23 TB/day` of **random 4 KiB pages** (and more if Merkle subtrees live in a second B+Tree). Although `PFSEG1`'s sequential volume is `~11–16 TB/day`, sustained random 4 KiB overwrites fragment the NVMe Flash Translation Layer (FTL) and induce tail-latency garbage-collection spikes even at comparable total byte volumes [QMDB25]. `PFSEG1` converts all writes into sequential append-only streams, and Section 6.2 gates steady-state tail latency directly on a preconditioned drive. Running one authenticated engine across all nodes also avoids auditing two crash-recovery stacks.
   - *Why internal sparse branches are omitted on disk and how bucket splitting defeats prefix stuffing:* S4 retains empty-sibling branches whenever two keys share prefix bits, making branch counts variable. Storing only sorted 96-byte `(p:48, v:48)` leaf pairs fits `42` leaves per 4 KiB page (`(4,096 - 64) / 96 = 42`). At `r = 22` and 100M keys (`~24` mean leaves per subtree), `> 99.9%` of honest subtrees fit in one page. Whenever any bucket exceeds `42` leaves — whether from random variance or adversarial depth-22 prefix stuffing — `PFSEG1` dynamically splits it into two child 4 KiB pages at depth `d + 1` (recursively up to Section 2b's 96-bit transaction rejection breaker, with no hard leaf cap). Every lookup and fold therefore stays strictly bounded to `<= 42` leaves (`1` 4 KiB page, `>= 47` SHA3-384 hashes for a 24-leaf bucket).
2. **Every-block signed roots (`C_root = 1`) with isolated pre-block prefetching:**
   Keeping S5 unchanged (`C_root = 1`) avoids execution-divergence detection lag and preserves immediate per-block bridge and ZK proofs [QMDB25]. Cold disk reads move off the critical path via strictly non-consensus pre-block asynchronous prefetching on mempool arrival and BFT proposal receipt [RainBlock21]. Prefetched data enters an isolated ring buffer so unconfirmed mempool spam cannot evict committed hot subtrees.
3. **Optional LMDB secondary read index for RPC range queries:**
   Consensus validators run strictly headless `PFSEG1`, ending sibling-process `PARKED` cut cancellations. Institutional RPC and audit nodes optionally attach a local read-only LMDB secondary index [Chu24] for multi-process MVCC prefix range scans without duplicating Merkle trees (specified in T5).
4. **Retained intentional divergences from reference literature:**
   - *Path-independent canonical SHA3-384 SMT root vs. append-order twig roots:* Decouples state roots from local compaction timing for clean auditing and lossless migration.
   - *48-byte SHA3-384 digests and sparse exclusion proofs vs. 32-byte hashes and `NextKey` pointers:* Preserves genesis post-quantum margins and avoids predecessor read/write amplification on inserts and deletes.
   - *Synchronous single-box `fsync` + optional external rollback witness (S13) vs. remote storage clusters or async DRAM twig flushes:* Authority-validated BFT finality cannot acknowledge unpersisted blocks or depend on untrusted remote storage clusters [RainBlock21]; linear finalized `tip + 1` commits avoid PoW multi-fork garbage collection.

### T2. Persisted Depth-`r` Subtree Roots and Pinned Memory Budget

Because S4 lifts singleton leaves upward past empty siblings, every persisted depth-`r` descriptor pairs a 2-bit cardinality tag (`00 = Empty`, `01 = Singleton leaf`, `10 = Multi-row branch`, `11 = Invalid`) with its 48-byte hash:

```text
combine((00, _), (00, _)) = (00, 0^48)
combine((01, h), (00, _)) = (01, h)               # singleton lifts past empty sibling
combine((00, _), (01, h)) = (01, h)
combine((10, l), (00, _)) = (10, H(01 || l || 0^48))
combine((00, _), (10, r)) = (10, H(01 || 0^48 || r))
combine((k1, l), (k2, r)) = (10, H(01 || l || r)) # for k1, k2 in {01, 10}
```

This fold reproduces S4 `T(live rows, 0)` byte-for-byte. Depth `r` scales with state size:

- **21M keys (`r = 20`):** `1,048,576` subtrees (`~20` leaves mean; `> 99.9%` stay unsplit at 1 page). Root array plus `256 KiB` bitmap is `48.25 MiB`; full upper tree is `96.25 MiB`; upper fold takes `~0.4 s` on 4 cores.
- **100M keys (`r = 22`):** `4,194,304` subtrees (`~24` leaves mean; `> 99.9%` stay unsplit at 1 page). Root array plus `1.0 MiB` bitmap is `193.0 MiB`; full upper tree is `385.0 MiB` (`0.38 GiB`); upper fold takes `~1.6 s` on 4 cores (`~0.8 s` on 8 cores).
- **1B keys (`r = 24`):** `16,777,216` subtrees (`~60` leaves mean; most buckets dynamically split once to depth `25` at `~30` leaves per 4 KiB page, preserving the `<= 42`-leaf single-page bound). Root array plus `4.0 MiB` bitmap is `772.0 MiB`; full upper tree is `1.50 GiB`.

All pinned memory structures are explicitly budgeted below:

- **Key-to-value index:** Compact Mode (`<= 100M` keys only) uses a collision-safe B-tree keyed by `(p[0..10], seg_id:u32, off_div_16:u32)` at `~21 B/entry` including B-tree fill overhead [QMDB25]. It persists as a synced `idx_snap` snapshot at cuts for fast sequential reload, plus a `64 MiB` compaction buffer. Multiple keys sharing a 10-byte prefix resolve deterministically by reading candidate `(p, key)` rows. Hybrid Mode (`> 100M` keys, up to 1B+) uses leveled immutable sorted on-disk offset runs (`<= 2` non-overlapping levels with per-run Bloom filters, bounding cold lookups to `<= +1` NVMe read) at `<= 4.0 B/entry` pinned heap plus a `64 MiB` in-memory dirty overlay.
- **Hot/dirty lower-subtree cache:** Holds the `10%` Zipfian hot subtree working set plus coalesced dirty pages (`512 MiB` at 21M; `2.0 GiB` at 100M covering `419K x 4 KiB = 1.60 GiB` hot subtrees plus `400 MiB` dirty writeback buffer; `4.0 GiB` at 1B), with a `20%` eviction hysteresis reserve so large 1–16 MiB values cannot thrash hot Merkle nodes [RainBlock21].
- **Runtime and offset tables:** Reserve `64 MiB` for the isolated prefetch ring, `64 MiB` across `16` concurrent reader lease buffers, and `2^r x 8 B` for the persisted `prefix_index` mapping each depth-`r` prefix to its `leaf_page` offset or split directory (`8 MiB` at `r = 20`; `32 MiB` at `r = 22`; `128 MiB` at `r = 24`).

| Live Entries | Earlier 21M Prototype / `PFCHK3` Scaling | `SBK2` `PFSEG1` Hybrid Mode Total Pinned RAM (incl. `64 MiB` overlay) | `SBK2` `PFSEG1` Compact Mode (`<= 100M`) Steady / Peak | Node `resident` Cap / OS Page Cache |
|---|---|---|---|---|
| **21M** (`r = 20`) | `2.19 GiB` / `~4.31 GiB` | `~0.87 GiB` (`96 MiB` tree + `80 MiB` idx + `64 MiB` ovl + `512 MiB` cache + `136 MiB` rt) | `~1.1 GiB` / `~1.2 GiB` (`+ 421 MiB` idx) | `8 GiB` cap / `4–8 GiB` OS cache |
| **100M** (`r = 22`) | `~10.4 GiB` / `~20.5 GiB` | `~3.0 GiB` (`0.38 GiB` tree + `0.37 GiB` idx + `0.06 GiB` ovl + `2.0 GiB` cache + `0.16 GiB` rt) | `~4.5 GiB` / `~4.6 GiB` (`+ 1.96 GiB` idx) | `8 GiB` cap / `16–32 GiB` OS cache |
| **1B** (`r = 24`) | `~104 GiB` / `~205 GiB` | `~9.6 GiB` (`1.50 GiB` tree + `3.73 GiB` idx + `0.06 GiB` ovl + `4.0 GiB` cache + `0.25 GiB` rt) | *N/A (use Hybrid)* | Raise cap to `16 GiB` / `32–64 GiB` OS cache |

### T3. `PFSEG1` On-Disk Grammar, Mechanics, Migration, and Write-Amplification Model

Foreground commits append to one global sequential log (`1` `fsync`/block, preserving S9's single segment stream and S14/S15 tail recovery). Background compaction routes surviving live rows into 64 hash-prefix cold shards (top 6 bits of `p`; cross-shard root fold is `63` hashes).

```text
# 1. Global foreground log: log/<first_height:016x> (64-256 MiB, single fsync)
#    Reuses `op` from S6; min structural length = 270 bytes; S14/S15 tail recovery.
log_record = u64(total_len) || "PFSEG1" || u64(height) || parent_id:48 || id:48 ||
  u32(protocol_version) || bare:48 || wrapped:48 || u64(live_row_count) ||
  B(evidence) || u32(receipts) || receipts * B(receipt) || u32(ops) || ops * op ||
  SHA256(all preceding bytes)

# 2. Fixed 4 KiB dynamically split leaf-bucket page: lpages/<shard:02x>/<gen:016x>
#    Stores sorted (p, v) pairs only (up to 42 leaves/page at depth d >= r).
#    If inserts push leaf_count > 42, split into two depth-(d+1) pages (zero hard cap).
leaf_page = "PFLP1" || u8(depth_d) || prefix_bits:12 || u16(leaf_count) ||
  leaf_count * (p:48 || v:48) || zero_pad_to_4092 || CRC32C(bytes[0..4092])

# 3. Hybrid leveled sorted-run index file: idx/<run_id:016x>
#    18-byte sorted entries (u32 seg_id matches manifest & SBK1-AtRestEnc);
#    leveled compaction keeps <= 2 active runs with per-run Bloom filters.
idx_entry = p_prefix:10 || u32(seg_id) || u32(offset_div_16)
idx_run   = "PFIX1" || u8(level) || u64(entry_count) || entry_count * idx_entry ||
  fence_array[ceil(entry_count / 227) * 18] || B(bloom_filter) || SHA256(all preceding bytes)

# 4. Base root + prefix_index snapshot (rebased every <= 16 cuts = 2,048 blocks)
#    plus chained per-cut incremental delta manifests (at most 16 chained deltas)
root_base = "PFRB1" || u8(r) || subtree_cardinalities_2bit[2^r / 4] ||
  subtree_roots[2^r * 48] || prefix_index[2^r * 8] || B(split_directory)
pfseg_manifest = "PFMAN1" || genesis_digest:48 || u64(C) || tip_id(C):48 ||
  u32(version_at_C) || bare(C):48 || wrapped(C):48 || u64(live_row_count) ||
  u8(r) || A(C):32 || opt(B(tip_evidence)) || SHA256(prev_manifest_or_root_base) ||
  u8(delta_chain_len) || u32(dirty_root_deltas) ||
  dirty_root_deltas * (u32(prefix_r) || u8(card) || hash:48 || u64(page_loc)) ||
  u32(cold_segments) || cold_segments * (u8(shard) || u32(seg_id) || u64(len) || SHA256) ||
  u32(lpage_files) || lpage_files * (u8(shard) || u64(gen) || SHA256) ||
  u32(index_runs) || index_runs * (u64(run_id) || SHA256) || opt(SHA256(compact_idx_snap))
CURRENT = SHA256(pfseg_manifest)                 # raw 32 octets, exact EOF
```

- **Foreground commit:** Append one `log_record` to the active global log file, `fsync` once, advance the optional witness (S13), and publish atomically. Successor log files are pre-allocated and directory-synced asynchronously off the writer barrier. Uncheckpointed log depth is bounded at `128` blocks target, `192` sync fallback, and `256` hard admission cap.
- **Flushes and delta rebasing:** Dirty 4 KiB `leaf_page` buckets flush sequentially in coalesced append batches on eviction or at each `128`-block cut. Each cut writes an incremental `pfseg_manifest` chaining from the prior cut (`delta_chain_len <= 16`). Every `2,048` blocks (`~8.5` minutes at 4 blocks/s), `PFSEG1` writes a fresh `root_base` (`~225 MiB / 2,048 ≈ 0.11 MiB/block`), capping worst-case chained delta replay at `<= 500 MiB` (`16 x ~525K x 61 B ≈ 490 MiB`, `< 0.25 s` sequential NVMe read).
- **Incremental `< 50%`-live compaction:** Background compaction (throttled `<= 25%` NVMe write bandwidth with writer backpressure) copies live entries out of closed cold data segments and `lpages` files below `50%` live bytes (`1.0x` rewrite). It updates `prefix_index`, writes a synced `pfseg_manifest`, atomically flips `CURRENT`, and unlinks retired files.
- **Crash recovery (`O(subtrees + log_suffix)`):** Load `CURRENT`, read `root_base` (`< 0.1 s`, restoring `subtree_roots` and `prefix_index`; Compact Mode also loads `compact_idx_snap` sequentially in `< 0.5 s`), apply `<= 16` chained deltas (`< 0.25 s`), fold the `2^r` roots (`~0.4 s` at `r = 20`; `~1.6 s` at `r = 22` on 4 cores), and replay the bounded global log suffix (`<= 1 s` for `<= 10` full blocks; `<= 9 s` at `128` full blocks; `<= 16 s` at `256` full blocks). Total reopen at 100M keys stays within `<= 4 s` (`<= 10` blocks), `<= 12 s` (`128` blocks), and `<= 20 s` (`256` blocks). Untouched cold segments are audited asynchronously by a throttled background scrubber.
- **Lossless `PFCHK3 -> PFSEG1` migration:** Following the pattern of `Engine::rebuild_pfchk2` on `main`, an offline migration tool streams verified `PFCHK3` `rows`, verifies `A(C)` and replays any `PFWAL2` suffix into a fresh `PFSEG1` directory, checks bit-identical `bare`, `wrapped`, and `row_count`, syncs `CURRENT`, and swaps directories before restarting the validator.
- **Analytical itemized write-amplification model (to be tested under `>= 100%` churn in Section 6.2):** For `~6 MiB/block` logical updates (from Section 6.1's `1.47 MiB` per 1,000 changes), counting all five write layers (global log, cold segment compaction, coalesced leaf-bucket flushes plus `< 50%`-live page compaction, leveled hybrid index compaction of `~0.5–1.5 MiB/block` across 100M–1B keys, and `root_base` plus chained deltas):
  - *Zipfian 90/10 workload (4,100 changes/block):* `~6 MiB` global log + `~6 MiB` data compaction + `~17 MiB` leaf-bucket flushes and page compaction (`~8.5 MiB x 2.0x`) + `~1 MiB` index + `~0.3 MiB` manifests/base = **`~30 MiB/block` (`~11 TB/day` at 4 blocks/s)**.
  - *Sustained 24/7 uniform 4,100-cold-change saturation:* `~6 MiB` log + `~6 MiB` compaction + `~31 MiB` leaf-bucket flushes and page compaction (`~15.5 MiB x 2.0x`) + `~1 MiB` index + `~0.3 MiB` manifests/base = **`~44 MiB/block` (`~16 TB/day`)**.
  - **Recommended validator NVMe:** Provision a `7.68 TB` 3-DWPD enterprise NVMe (`23.0 TB/day` rated 5-year endurance) for uncapped 4,100-change mainnet validators, giving `~2.1x` endurance margin on Zipfian 90/10 load and `~1.4x` margin under 24/7 uniform saturation. A `3.84 TB` 3-DWPD drive (`11.5 TB/day`) remains viable if Part R caps sustained uniform cold writes below `~2,800` changes/block.

### T4. Isolated Pre-Block Prefetching and 64-Shard Batched Merkleization

- **Non-consensus pre-block prefetching:** Local I/O-Helper workers (4–8 threads, offset-sorted `io_uring` `O_DIRECT` reads, queue depth `128`) run speculative dry-run pre-execution on mempool arrival and BFT proposal receipt [RainBlock21]. They warm cold values, hybrid index runs, and 4 KiB `leaf_page` buckets into the isolated `64 MiB` prefetch ring so unconfirmed mempool spam cannot evict committed hot Zipfian subtrees. Unannounced or dynamically divergent reads fall back to parallel intra-block fetches without affecting S2 validity; Part R prices worst-case cold reads deterministically.
- **64-shard batched Merkle folding (`C_root = 1`):** Stage all mutations in the 64 pointer-based shard trees without intermediate rehashing, memoize verified ancestors at depth `<= r` per pinned view, and fold dirty paths once bottom-up in parallel across 64 shards. For 4,100 all-cold changes at `r = 22` (`~24` leaves per subtree), recomputing touched subtrees from loaded `(p, v)` buckets plus deduplicated upper nodes totals `~220,000` SHA3-384 hashes (`~50 ms` on 8 cores or `~95 ms` on 4 cores at `~1.7 µs`/hash, dropping to `~15–25 ms` under Zipfian 90/10 where hot subtrees retain cached internal branches in RAM). Production 100M-key validators therefore target 8 compute cores.

| Pipeline Stage (4,100 Cold Changes, 250 ms Cadence) | Earlier 21M Prototype (2 Cores, Section 6.1) | `SBK2` `PFSEG1` Analytical Target (21M–100M Keys, 8 Cores, Gen4 NVMe) |
|---|---|---|
| Cold reads (index + 4 KiB leaf bucket + value) | Synchronous inside `submit` (part of `235.045 ms` full commit) | `8,200–12,300` 4 KiB NVMe reads (`~20–50 ms` NVMe time at 250K–500K IOPS), warmed pre-block on mempool/proposal arrival (intra-block fallback for unannounced reads) |
| 64-shard execution + SHA3-384 fold | Sequential eager fold | `~50–60 ms` all-cold on 8 cores (`~220K` hashes); `~15–25 ms` Zipfian 90/10 |
| Durable foreground commit (`fsync`) | Included in `235.045 ms` | `~5–15 ms` global sequential append (`~6 MiB/block`) |
| **Total foreground critical path** | **`235.045 ms` worst-of-30 full commit** | **`<= 120 ms` median / `<= 180 ms` worst (`>= 70 ms` BFT + PQ headroom)** |

### T5. Proofs, Adaptive P2P Sync, Optional LMDB Read Index, and At-Rest Encryption

- **`SBK1-MultiProof` (`retention_r`-compacted):** Serialize `(root_height, bare_root, retention_r:u8, m:u16, entries[m], boundary_cardinalities[], sibling_count:u32, unique_siblings[])` in canonical depth-first order so every shared sibling appears once. Each entry carries `(p:48, opt(v:48))` hashes; raw values are fetched separately and never count toward proof caps. Verifiers holding top `retention_r` levels omit siblings at depth `< retention_r` (`retention_r = 0` for stateless light clients) and decode singleton lifts from `boundary_cardinalities`. Caps for `retention_r = 0`: `m <= 4,100` keys, `sibling_count <= 96,000`, `payload <= 5.0 MiB` (fitting a full 4,100-key block at 100M keys where `64,000 x 48 B = 2.93 MiB`, and at 1B keys where `~76,000` siblings take `~3.48 MiB`).
- **`SubtreeSyncChunk` P2P sync:** Serving peers pin an immutable snapshot at a quorum-signed `root_base` cut `C` for a bounded 4-hour lease window (refreshed at `2,048`-block `root_base` rebases). Chunks transfer at depth-`r` subtree granularity (`r = 22` at 100M keys ≈ `24` rows / `~36 KiB` at average 1.5 KiB row size; `r = 24` at 1B keys ≈ `60` rows / `~90 KiB`; capped at `16 MiB` for a max-size value). Each chunk authenticates via one shared 6-bit shard proof (amortized per 64-shard bundle) plus the remaining `r - 6` intra-shard siblings with 2-bit cardinality tags. Per-peer quotas cap concurrency at `4` streams, `64` proof queries/s, and `20 MiB/s` egress.
- **Tip-anchored `SBK1-Archive`:** Opt-in archival nodes retain versioned `(prefix, height)` subtree diffs (prunable outside configured retention windows) and return `(historical_SBK1_MultiProof, mmr_inclusion_proof)` anchored to `"sys/root_mmr"` (Section 2b #3), enabling stateless historical NAV and TWAP verification against the latest tip root in `O(log height)` hashes.
- **Optional LMDB secondary ordered read index (RPC/audit nodes only):** Institutional RPC, explorer, and compliance nodes optionally attach a local read-only LMDB environment [Chu24] storing lightweight ordered raw-key sub-databases (`accounts`, `fastpay_fences`, `orderbook`, `navcoin_reserves`, `shielded_notes`, `bridge_transfers`, `governance`) materialized from `PFSEG1` committed net ops without duplicating Merkle state. Separate host processes read zero-copy multi-process MVCC range snapshots concurrently (`max_readers = 126`, `mdb_reader_check` every `60 s`, `<= 30 s` read-tx timeout, `75%` `map_size` alert, online `MDB_MAP_FULL` pause-resize, full Symas C API audit before build). Every range response carries `(height, tip_id, wrapped_root)`, health checks fail if lag exceeds `4` blocks, and crash recovery replays from a durable cursor reconciled against `PFSEG1`'s `CURRENT`.
- **Opt-in nonce-safe `SBK1-AtRestEnc` (regulated/TEE validators):** Replaces seal tag `01` with `02 || nonce:12 || AES-256-GCM(...)` using a fresh 96-bit CSPRNG random `nonce` stored in the header without altering `bare` or `wrapped`:
  - `key = HKDF-SHA3-384(master_key, "postfiat.state.atrest.seg.v2" || store_id || u32(seg_id) || u64(virtual_offset) || nonce:12)` and `AAD = B(K) || u64(write_height) || u32(seg_id) || u64(virtual_offset)`.
  - After any crash-tail truncation, roll to `seg_id + 1` before appending new records so no `(seg_id, virtual_offset)` is ever reused (`u32` holds 4.29 billion segments). Compaction re-encrypts surviving entries under their new `(seg_id, virtual_offset)` and fresh nonce.
  - In TEE mode, encrypt full storage pages across global log segments, cold data segments, `leaf_page` files, hybrid index runs, and archive blobs so raw keys and tree topology stay hidden from an untrusted host OS, and verify every TEE point read up to a TEE-RAM-pinned root.

**Additional `SBK2` fault-injection tests:** Extend Section 4's fault-injection suite to interrupt `PFSEG1` post-truncation `seg_id + 1` nonce rollover, dynamic leaf-bucket splits at `> 42` leaves, `root_base` rebasing, and LMDB secondary-index `MDB_MAP_FULL`/`MDB_MAP_RESIZED` under concurrent readers.

---

## 6. Growth Evidence and Qualification Gates

### 6.1 Earlier Prototype Baseline (Measured — Standalone Synthetic Storage)

A quiet Ryzen 5950X (4 logical CPUs on 2 cores, resident index, local SN850X NVMe) measured full lookup-through-journal-`fsync` commits on synthetic values (30-sample runs, host-to-device flushes only, no power-cut qualification). Because this was a single 2-core-limited synthetic run, `SBK2` gates below use rounded operational bounds validated on target validator hardware. [Measurements and reproduction](https://github.com/postfiatorg/postfiatl1v2/tree/d9341af3c/benchmarks/state-speed)

| Scale | 1,000 Cold Changes (median / p95 / worst) | 4,100 Cold Changes (worst of 30) | 10,000 Cold Changes (probe) | Index / RSS Footprint |
|---|---|---|---|---|
| **1M keys** | `22.95 / 27.76 / 31.86 ms` | — | — | — |
| **11M keys** | `31.03 / 38.76 / 99.44 ms` | — | — | — |
| **21M keys** | `37.90 / 54.21 / 91.54 ms` | `235.045 ms` (94.0% of 250 ms) | `407.54 ms` (163.0% of 250 ms) | `2.312 GB` alloc / `2.19 GiB` RSS |

From 1M to 21M keys, cold median read bytes rose `1.063x`, elapsed median time rose `1.652x`, and journal bytes stayed at `1,544,046` bytes.

### 6.2 Controlled Qualification Suite

Qualify `PFSEG1` (and the optional LMDB secondary read index on RPC nodes) on a preconditioned `7.68 TB` 3-DWPD enterprise NVMe drive (steady-state conditioned to defeat fresh-drive SLC caching and expose real FTL garbage collection) using frozen machine settings, revision, seed (`706f737466696174` hex), and value trace across **1M, 11M, 21M, and 100M keys** (plus a 1B-key leaf-bucket paging probe):

1. **Published & exact-work uniform cohorts:** (a) 500-account / 250-fence / 250-insert generator (30 cold, 30 warm per size); (b) 1,000 disjoint keys/block (500 updates, 250 inserts, 250 deletes, alternating 2,000/840-byte values) + 100 absent reads.
2. **Steady-state compaction churn & worst-case evicted-subtree cohort:** At 100M keys, execute `>= 100%` keyspace churn (`24,400` consecutive cold 4,100-change blocks = `100M` updates, or pre-fragmented `< 50%`-live segments and leaf-page files) so `< 50%`-live background compaction reaches steady-state write amplification. Include 30 worst-case 4,100-distinct-evicted-subtree blocks (each key in a distinct evicted lower subtree below depth `r`), measuring tail commit latency and steady-state physical NVMe bytes written via NVMe SMART `Data Units Written`.
3. **Adversarial & Zipfian (90/10) contention cohorts:** (a) 90% hot / 10% cold writes under `16` concurrent reader leases, live multi-process LMDB secondary-index queries, mempool prefetch spam (verifying zero eviction of committed hot subtrees), and concurrent compaction/scrubbing; (b) adversarial prefix-stuffing and collision probe verifying dynamic bucket splitting (`> 42` leaves), clamped insert-only quadratic depth fees (zero victim update surcharge), and 96-bit transaction rejection.
4. **Integrated certificate cohort:** Run with actual largest legal consensus and FastPay certificates.

**Cold-eviction and no-scan controls:** Reopen in a fresh process, evict clean pages via `posix_fadvise(POSIX_FADV_DONTNEED)` (plus `madvise(MADV_DONTNEED)` on the LMDB secondary index), verify eviction via `mincore`, and require physical read bytes `>= required_distinct_pages x page_size`. Require zero whole-map or whole-index scans in foreground and at most one foreground `fsync` per block; inject deliberate whole-value and whole-index scans as negative controls that must fail even at 1M keys.

### 6.3 Pass/Fail Mainnet Release Thresholds

| Metric | Current v1 Gate (21M) | `SBK2` Mainnet Gate (21M and 100M Keys) |
|---|---|---|
| Cold 10-change and 1,000-change commits | `<= 250 ms`; `21M/1M` median `<= 2.0` | `<= 100 ms` worst (21M and 100M); `100M/1M` median `<= 2.0` |
| Cold 4,100-change + 4,100-evicted-subtree commits (`>= 100%` churn) | `<= 250 ms` (21M uniform only) | `<= 120 ms` median and `<= 180 ms` worst (`>= 70 ms` BFT headroom); if unattained, cap Part R per-block cold changes to the highest passing rate |
| Zipfian 90/10 + 16 leases + mempool spam + compaction | Not measured | Commit `p95 <= 120 ms`, `worst <= 180 ms`; barrier pause `<= 10 ms`; zero `PARKED` cut cancellations; hot subtree cache hit ratio `>= 85%` |
| Total pinned RAM (tree + index + overlay + hot/dirty cache + runtime/offset) | Fits `8 GiB` cap on `main` | `<= 3.1 GiB` Hybrid / `<= 4.7 GiB` Compact at 100M keys (`r = 22`); zero 2x compaction spike |
| Trusted-anchor cold reopen | Reported only (`O(N)`) | `<= 4 s` (`r = 22` fold + `root_base` + `<= 16` deltas + `<= 10` full log blocks), `<= 12 s` (target `128` full blocks), `<= 20 s` (hard cap `256` full blocks) |
| NVMe write amplification & SSD endurance | Archive `1..P` never reread/rewritten | Steady-state physical NVMe writes `<= 35 MiB/block` (`<= 12.7 TB/day`) Zipfian 90/10 and `<= 48 MiB/block` (`<= 17.4 TB/day`) uniform 24/7 saturation, within a `7.68 TB` 3-DWPD NVMe's `23.0 TB/day` endurance; archive `1..P` never reread/rewritten |
| Power-cut & crash-consistency qualification | Not yet qualified | Mandatory before mainnet: `dm-flakey` / `blktrace` sync audit + `>= 100` physical NVMe power-loss cuts during active commits and compaction on target ext4/XFS hardware with zero silent corruption or acknowledged prefix loss |

For final mainnet release, run the live node with signed legal blocks and independent row comparison at every height across a `>= 6`-hour soak at 4 offered blocks/s (`>= 86,400` blocks, exercising multiple `root_base` rebases and a full 4-hour P2P sync lease) on 6, 16, and the selected launch validator roster, publishing completed certified blocks/s, queue delay, submit-to-durable finality `p95`/`worst`, compaction/scrub telemetry, and power-loss logs.

---

## Fixed at Genesis and Open Register

| Status | Scope |
|---|---|
| **Operational constraint (`On main today`)** | Enforce a hard `<= 20M`-key live-state cap in Part R and isolate RPC traffic onto separate follower nodes until `SBK2` clears Section 6.3's release gates. |
| **OPEN P1 / P2** | Launch caps (`256 B` key, `1 MiB` value default / `16 MiB` max, `64 MiB` record) and future root cadence authority (launch sets `C_root = 1`). See [Part R's cross-part register](ledger-rows-and-execution-v1.md#fixed-at-genesis). |
| **OPEN G7** | Ratify the chain digest profile in the [genesis specification](https://github.com/postfiatorg/postfiatl1v2/pull/553). SBK1 uses SHA3-384; another digest requires a new profile and vectors. |
| **Specified for SBK1 Core** | Key/value identity, SHA3-384 sparse Merkle fold, empty root, and domain wrapper (`0x04 \|\| "postfiat.state.sbk1"`). Historical bytes keep their historical interpretation. |
| **Target `SBK2` (designed, not yet built on `main`)** | Section 2b consensus extensions (`sys/row_count`, insert-only clamped quadratic depth fees, 96-bit breaker, `sys/root_mmr`), unified `PFSEG1` engine with dynamically split 4 KiB `(p, v)` leaf-bucket pages, persisted depth-`r` roots + 2-bit cardinality bitmap + `root_base` + bounded delta manifests, leveled hybrid index, lossless `PFCHK3 -> PFSEG1` migration, adaptive `SubtreeSyncChunk` P2P sync, isolated pre-block prefetch + 64-shard Merkleization, `SBK1-MultiProof`, tip-anchored `SBK1-Archive`, optional LMDB secondary read index, and nonce-safe `SBK1-AtRestEnc`. |
| **Local, replaceable** | Local storage backend (`PFWAL2`/`PFCHK3` or `PFSEG1`), optional LMDB secondary read index, seal/encryption keys, archive segment boundaries, compaction/scrub triggers, and rollback witness transport. Lossless migration preserves every verified row and historical commitment. |

## References

- **[QMDB25]** LayerZero Research, *QMDB: Quick Merkle Database*, arXiv:2501.05262, 2025. https://arxiv.org/pdf/2501.05262
- **[RainBlock21]** S. Ponnapalli, A. Shah, S. Banerjee, D. Malkhi, A. Tai, V. Chidambaram, M. Wei, *RainBlock: Faster Transaction Processing in Public Blockchains*, USENIX ATC '21, 2021. https://www.usenix.org/system/files/atc21-ponnapalli.pdf
- **[Chu24]** Howard Chu / Symas, *LMDB: Lightning Memory-Mapped Database Overview and Technical Documentation*, 2024. https://www.symas.com/lmdb
