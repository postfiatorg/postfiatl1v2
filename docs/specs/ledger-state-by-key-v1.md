# Part S. Ledger state by key

1. The engine keeps the current value of each named entry.
2. Two machines given the same entries must get the same fingerprint.
3. An empty value and a missing entry mean different things.
4. A block can change several entries or the same entry several times.
5. Readers see all of a block at once.
6. The engine waits for the journal to reach durable storage before publishing the block.
7. After a crash it checks the evidence and repeats the changes before serving reads.
8. It can repack old files while readers continue to use their original view.
9. A faster disk can help. A warm cache can also hide the cost of reading a larger ledger.
10. You can build and test this engine with supplied bytes before the payment and voting rules are finished.

## Boundary and trust

This is a proposed **new-chain** engine contract. Its input is a pinned origin (chain ID bytes, 48-byte genesis digest, initial protocol version, genesis parent ID, uniquely keyed canonical genesis rows and their expected wrapped root). The genesis authority supplies those bytes. S rejects duplicate raw keys, hash collisions and a mismatched root. It never guesses how allocations, votes or fees work. The engine can initialize a synthetic origin by this same API.

A caller supplies one deterministic function, `verify_execute(parent_view, evidence)`. On success it returns height, parent and child IDs, protocol version, previous certified checkpoint (height and wrapped root), due flag and expected optional signed state root, ordered receipt byte strings and an ordered stream of raw Put/Delete operations. It must independently check all signed input, receipt, change and effects commitments and derive the active schedule and authority from the verified parent. The only authority it may read beyond the evidence is the pinned origin and previously verified state. Failure aborts the stage. In storage-only tests this function reads a deterministic test tape. In a node it is [Part R](ledger-rows-and-execution-v1.md) plus [Part B](block-and-vote-format-v1.md). Neither a disk checksum nor a manifest implements this function.

## Exact encodings — tree and state transition

`H` is raw SHA3-384. Prefixes 00 through 04 below each denote **one octet**. Integers are unsigned big-endian. Quoted literals are ASCII without terminators. B(x) is u32(length in octets) followed by x. Optional T is 00 for absent or 01 followed by T. No padding, alternate integer widths, or trailing data. Reject arithmetic overflow, truncated input, unrepresentable counts/lengths and lengths exceeding the bounded input before allocation. Physical offsets, checksums and seal keys never enter the tree.

```text
p = H(03 || key)                 v = H(02 || value)
leaf = H(00 || p || v)           branch(l,r) = H(01 || l || r)
T(empty,d) = 48 zero octets
T({one row},d) = leaf
T(multiple,d) = branch(T(rows with bit d of p = 0,d+1),
                       T(rows with bit d of p = 1,d+1))
tree_root = T(live rows,0)
wrapped = H(04 || "postfiat.state.sbk1" || u16(len(chain_id)) || chain_id
            || genesis_digest || u32(protocol_version) || tree_root)
```

Bits run most significant first, from 0 through 383. Test equality of key bytes at an occupied path before mutation, even across intermediate writes. Only a singleton lifts. Two leaves sharing 383 bits produce 384 branches. A missing delete does nothing. Insertion order, grouping, identical puts and a create followed by delete at an absent key leave the same final root. Preserve present empty bytes. On delete collapse a sole remaining **leaf**, never lift a branch through an empty sibling.

One writer pins the parent. Apply operations in order to a private view, resolve subsequent reads there first, compare its final bytes with each key's authenticated parent bytes, omit net no-ops, and sort net ops by unsigned raw key bytes. Capture each old value hash (None if absent). Reject a second child of the same height in the published chain. Identical already-committed (height, ID) is an idempotent success after identity verification. Readers pin a generation and immutable root/index pair until release. A point read checks the seal, expected key/value hash and membership path up to that pinned root. For absence follow the path to an authenticated empty child or different singleton. Do not treat an index miss as authenticated absence. Hash-colliding distinct keys fail closed.

Maintain a local bare root at **every** height, even if the block carries no whole-state root. This permits an incremental implementation now with no overlay trust gap. A later optimization may fold verified per-height deltas at a due height if every read and root is equivalent. At a due height require Some(wrapped) in the verified evidence. At other heights require None. Derive the prior checkpoint from the last verified due block, or the origin at zero. Never feed a block's own ID or resulting wrapped root back into its input rows.

## Exact encodings — durable block

This local format uses one record in an already created, directory-synced journal segment per block. Segments start at a named first height. A format/machine migration may repack verified bytes. The verifier always checks the evidence using its historical rules.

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

Kind 1 puts a value. Kind 2 deletes a present value. Apply one op per net change. Require equality of key, old hash, operation and exact unsealed new bytes against independent execution, including sorted order, cardinality and no surplus. Match all outer metadata, both optional roots' presence and bytes, and every receipt. An older correctly sealed row for the same key still fails. Enforce configured memory/record budgets before staging. A node profile must accommodate its largest legal record, including the 49-byte seal and all length fields.

Append the complete record, handling short writes, then fsync the segment **once**. Only on success may the writer atomically publish its new view and return success. On uncertain write or sync error stop the writer, reopen and reconcile before retry. Stage, pack building, signer safety writes and archival replication have separate lifetimes. The one-sync claim covers the state journal in steady state. Pre-create and dir-sync successor segments before switching. Hold the writer barrier across selecting the cut, pinning the cut view and switching to the successor at cut+1.

## Recovery and rollback

Start at the pinned origin. For a local pack at C, independently replay the parent-linked evidence 1..C from the immutable archive specified below. At each height derive authority, version, fees and schedule from the verified parent including due activations, then verify and apply. The block activating roster B uses B as derived from the prior authorized schedule. A later return to A reuses its authenticated member bytes. A parameter-only change also goes through replay. Compare the independently built state row by row and root by root with the pack at C. No network snapshot import or shortcut by signatures over an epoch list. An implementation may use a separately trusted local anchor only under an explicitly different trust policy.

Scan the contiguous suffix from C+1, using the same function and exact journal comparison. Validate checksums, seals, record boundaries and parent links. Rebuild all visible indexes from verified bytes. A complete valid final record may have reached disk just before a crash prevented its acknowledgement. Replay it once. Never skip a damaged complete record or an interior gap. A short last record in the highest active segment may be truncated to the last good boundary **only under the durability assumption below or after witness reconciliation**. Sync the truncation before appending. A malformed complete length, unsupported format, corrupt immutable generation, or ambiguity about the last durable height stops service for authenticated replay/repair. Never silently select a shorter generation after corruption.

**Durability assumption.** Ordinary mode assumes a successful fsync and the previously synced directory entries survive the specified failure. A local rollback to an otherwise valid shorter prefix is undetectable from that prefix. Signer state is a separate obligation. In rollback-detecting mode each writer (including followers) uses a failure-independent, authenticated, monotonic witness per store/domain. After journal sync and before publication or returning acknowledgement, compare-and-advance its (height, ID) from the verified parent to the child. An equal pair succeeds idempotently. On uncertain witness response stop and query it. On reopen require the witnessed pair on the verified chain. Missing acknowledged bytes require certified repair through that height, same-height disagreement fences the store, and an unavailable witness prohibits serving or acknowledging a tip. Advance the witness for any verified durable descendant before publication. Provision the origin once, never reset an existing witness from local disk. This mode adds a durable external round trip.

## Exact encodings — checkpoint and compaction

A local cut is genesis or a certified **due** height. Local compactions may skip many due heights. Pin the cut's immutable mapping under the writer barrier. Writers use copy-on-write roots and hold references to old segments. Enumerate only that pinned mapping, including rows later deleted, using cut-time offsets. This avoids any union of independently changing key lists. Verify the seal and recomputed digest of every row, strict raw key hash order, unique keys, exact count, and fold the whole pack against the cut root. Keep readers' old generation and all its backing files leased until their last read ends.

In an immutable generation directory, write these files once. Define `tip_id(0)` as the genesis parent. `prior_checkpoint` for the next block at a cut is (C, wrapped(C)).

```text
rows = concatenation of B(key) || B(sealed) in increasing key_hash order
archive = exactly C consecutive B(evidence), one per height starting at 1
manifest = "PFCHK2" || genesis_digest:48 || u64(C) || tip_id(C):48 ||
  u32(version_at_C) || bare(C):48 || wrapped(C):48 || u64(row_count) ||
  u64(len(rows)) || SHA256(rows) || u64(len(archive)) || SHA256(archive)
CURRENT = SHA256(manifest)                      # raw 32 octets, exact EOF
```

The directory name is lowercase hex of the manifest hash. The archive includes each complete certified block and all evidence required by the verifier. At zero it is empty, with no fabricated header/certificate. Verify files against lengths, exact EOF, checksums, and replay. Copying the previous immutable archive and appending the new prefix in the **new** generation is sufficient. Reflinks or immutable shared extents are local optimizations. Reserve space for both generations, growing suffix, temp files and leased readers. Backpressure or abort compaction before exhausting that reserve. Archive growth is independent of live-state compaction.

Fsync all new files and the temp directory, rename the directory to its final hash, fsync the parent, then write a temporary CURRENT, fsync it, rename over CURRENT and fsync its directory. A pre-existing final directory is reusable only after full verification. Before the pointer rename the old CURRENT and its immutable files still work. After a crash during pointer installation use the intact old or new CURRENT selected by the filesystem. Both can reach the published tip through retained segments. Do not guess the winner from directory names. Only after durable publication and lease release may the writer unlink segments wholly covered by C and superseded files, then sync the containing directory. Modern tips may still reference old offsets. Rebase their unchanged pointers under the writer barrier using the new index plus every verified post-cut mutation before releasing their leases. A crash at any step permits retry; temp or orphan files carry no authority.

## Storage vectors

Use chain bytes ASCII T, genesis digest zero ×48, version 1. Keys a,b and value v below are single ASCII octets. The independent test origin is empty. For this fixture only, the parent ID is zero ×48. A test interpreter returns ID 11 hex ×48, height 1 due, no receipts and Put(a,empty) for evidence ASCII X. The seal key is octets 00..1f. These inputs do not purport to be signed blocks.

| Action or bytes checked | Expected hex |
|---|---|
| Start empty or delete the last key | 00 repeated 48 times |
| Put(a,empty) | 06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866 |
| Then Put(b,v), or insert the pair in reverse | 22869d07be2393d3591d5ae6ec0434a12af583e43ebbe61d0575e9cb196830c29b59e7ed790c50272c3596af9a1fd0a2 |
| Delete(b), absent Delete(b), wrapped singleton | 342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd |
| MAC for (a, empty) | f976bc590f9f977c3429471ccf13225441c9d349036a9c81ba42aa24fb79f252d65d62010bdbaee62e78cabc96a1cfcd |
| SHA-256 of complete 377-byte height-one record including checksum | 53c53a68ae2c1b42f05a2885fc2349c6edfb639707e3dfef83947677c87f5762 |

Test collision and 383-shared-bit cases by injecting paths at the tree primitive. Compare all rebuilds with an independent sorted recursive fold. In recovery tests record returned acknowledgements on an independent device. Interrupt each append, sync, switch, copy, rename and directory sync; include a fully valid uncertain tail, an omitted acknowledged tail, stale same-key seal, non-due surplus op, pinned reader delete/recreate, corruption at equal witness height and second compaction across A→B→A. Restore old CURRENT after syncing the new archive. At each restart either reproduce the complete verified state or refuse it. A witnessed rollback must never publish the shorter prefix. These are engine acceptance tests, not claims about an existing implementation.

## Growth test and evidence

A quiet Ryzen 5950X with four logical CPUs on two cores, a resident index and local SN850X measured lookup through journal fsync. Cold-value median/p95/worst for 1,000 requested changes were 22.95/27.76/31.86 ms at 1M, 31.03/38.76/99.44 at 11M, and 37.90/54.21/91.54 at 21M. Cold median read bytes rose 1.063×, elapsed time 1.652× and journal bytes stayed at 1,544,046. At 21M the allocated index estimate began at 2.312 decimal GB and median process RSS was 2.19 GiB. At 4,100 distinct changes the worst of 30 cold commits was 235.045 ms. One cold 10,000-change commit took 407.54 ms. Measurements cover synthetic values and host-to-device flushes, with no power-cut qualification. [Measurements and reproduction](https://github.com/postfiatorg/postfiatl1v2/tree/d9341af3c/benchmarks/state-speed)

Freeze machine, engine revision, generator seed, budgets, cache method and value-size trace before running. Use the published 500-account/250-fence/250-insert generator for comparison, with 30 cold and 30 warm blocks per size at 1M, 11M and 21M. Report requested, distinct and net keys separately. Also run 30 ten-change blocks per size, 30 cold distinct 4,100-change blocks and a 10,000-change stress probe at 21M. For an exact-work cohort use 1,000 disjoint keys/block (500 existing updates, 250 inserts and 250 present deletes), alternating 2,000/840-byte values by key ordinal, and issue 100 additional absent reads. For integrated qualification add actual largest legal retained certificates.

Reopen in a fresh process, rebuild the index, then evict clean values before each cold block. Use disjoint file pages for sampled old values, independently count required pages and demand evidence of physical reads covering those pages. Preload identical keys on the warm control. Record cold/warm roots, actual read/write bytes, page counts, hashes, entries traversed, logical sizes, journal length, peak memory and syncs. Pass the matched cold 1,000-change series only with all commits ≤250 ms, 21M/1M median time ≤2.0 and physical read bytes ratio ≤1.25. Publish both intermediate ratios and all samples. At fixed encodings net record bytes must be exactly explained at each size. Require zero whole-map or index walks in foreground and one journal sync per new block. Inject a whole-value scan and, separately, a whole-index scan in the tested path. The gate must reject both even at 1M. Compare unsealed canonical rows, counts and roots independently after reopen, checkpoint and two completed compactions under write load. Report archive size, reader leases, queue growth and cold startup separately.

For release, run the actual node with signed, legal blocks and independent execution/row comparison at each height. Measure a 20-minute run at four offered blocks/s (4,800 offered), publish completed certified blocks/s, queue delay, submit-to-durable finality p95/worst, compulsory, exit and ordinary load, two observed compactions, and crash/power-loss results. Qualify 6, 16 and the selected launch roster at enforced hardware limits. No measured chain-valid cap or validator SLA follows from the storage series.

## Fixed at genesis

| Status | Scope |
|---|---|
| OPEN P1/P2 | Launch limits and future root cadence authority. Both choices start with a root at every height. See [Part R's cross-part register](ledger-rows-and-execution-v1.md#fixed-at-genesis). |
| OPEN G7 in the [genesis specification](https://github.com/postfiatorg/postfiatl1v2/pull/553) | Ratify the proposed chain digest profile. S1 as specified and vectored here is SHA3-384. A different choice requires a different profile and vectors. |
| Specified for S1 | Key/value identity, sparse fold, empty root and domain wrapper. Existing bytes always keep their historical interpretation. |
| Local, replaceable | Seal key, disk layout, archive packing, compaction schedule and rollback witness. Lossless migration preserves every verified row and historical commitment. |
