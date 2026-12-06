# Part S. Ledger state by key

A block should pay for the entries it touches. The writer reads those entries, updates their paths to the root, appends one journal record and syncs it before acknowledging the block. A reader sees either the old block or the new one. A background checkpoint can walk all live entries. Neither the writer nor the checkpoint needs to walk all past blocks.

This is the proposed SBK1 storage contract for a new chain. A standalone engine can implement it with a test interpreter. A validator needs the signed-input interpreter in [Part R](ledger-rows-and-execution-v1.md) and [Part B](block-and-vote-format-v1.md). The published measurements at the end are from an earlier prototype.

## Carried-over profile

**R1. Block commitment.** Use the field order and checks of `replicated_state_root_v2` under `postfiat.replicated_state.v3`. Where v2 calls `append_ledger_state`, call `append_canonical_bytes_commitment(bytes, "ledger_engine_root", wrapped)` with the engine's raw 48-byte wrapped root. This helper emits the length and its domain-separated digest. Proposal, vote and precommit preview the candidate on its committed parent. Commit must reproduce that wrapped root and the certified v3 root.

**R1b. Validation.** Keep global supply, ordered-history domain and activation, and shielded domain checks. Explicitly validate every fallible ledger encoding the active v2 path uses, including beacon identity uniqueness, finality and campaign records, external lanes, Solana routes, FastLane records, FastPay committee ordering and versioned reveal and fence encodings.

**R2. Rows.** Project the ledger fields selected by `append_ledger_state` with flags `(true, true, false, false, true, false, false)`. Encode their typed records using R3. Authenticate predecessor links for vault receipts, buckets and deposits, PFTL Uniswap routes, FastPay recovery and FastSwap committees, FastLane checkpoint anchors, Ethereum/Arbitrum and Arc finality states, and fast ingress campaigns. Preserve execution order. Exclude data derived from the current block's own ID.

**R3. Codec.** Genesis records `ledger_engine_row_version = 1`. Version 1 is the identity-keyed row and certificate codec in PR #565 including route predecessor namespace 151 and its revised all-fields golden fixture. Any subsequent encoding change requires an activation height.

**R4. FastPay.** Pre-block transfers and their journal retain their existing user-visible behavior. Proposal, vote, precommit, certified commit and replay execute from the committed engine parent plus the block's own verified pre-state effects. Restart reconstructs the speculative view by applying journaled effects on that parent. Saved vector positions have no authority across views.

**R5. Genesis.** The new devnet sets `ledger_engine_activation_height`, `ordered_history_v2_activation_height` and `replicated_state_v2_activation_height` to 1. Reject all other engine activation or row-version combinations. Absent engine fields preserve legacy genesis bytes, roots and behavior. Initialize the height-zero engine from the typed genesis ledger, independently fold its rows and verify its wrapped root against the pinned genesis domain. No block certificate exists at height zero. The engine profile bypasses the whole-ledger JSON limit in `PreparedLedger::new`.

**R6. Durability.** Durably commit the certified block, replay inputs, receipts and non-ledger domains together in redb before engine submission. Before serving or signing, compare both stores' heights and identities. Verify and replay any durable redb suffix into the engine. Reject an engine ahead of redb, a conflicting parent or a mismatched certified root. The signing guard freshly authenticates the resulting parent.

**R7. Checkpoints.** Each activated block is due. The engine's `signed_root` is its wrapped root. Store the certificate and the other v3 inputs alongside it. Verify certificate authority from pinned genesis and authenticated committee history, and recompute the certified v3 root from those inputs and the independently authenticated wrapped root on open or import. A late join authenticates the engine and all non-ledger domains at the same certified height and block ID before publishing the cut.

## 1. From evidence to a published tip

**S1. Origin and authority.** Pin chain ID bytes (1–64 octets), a 48-byte genesis digest, u32 initial protocol version, 48-byte genesis parent ID, uniquely keyed canonical genesis rows and their expected wrapped root. Check the entire genesis fold. Height zero has no block evidence. A *due* block is one whose verified schedule requires a signed state root. Genesis serves as the first checkpoint for either schedule. Both proposed launch schedules start with every block due.

**S2. Interpreter.** `verify_execute(parent_view, evidence)` is deterministic. The immutable view exposes `height`, `tip_id`, `prev_checkpoint_height`, `prev_checkpoint_wrapped` (the latest due pair **through** that view, or genesis), and authenticated point reads returning Missing or Present(bytes). The interpreter resolves its own staged writes before reading the parent. Its only other authority is the pinned origin. It verifies the signed inputs, active authority and schedule and all receipt, change and effects commitments. It returns height, parent and child IDs, protocol version, previous checkpoint pair, due flag, optional expected signed root, ordered receipt bytes and ordered raw Put/Delete operations. Failure discards the stage.

**S3. Submit and retry.** Serialize `submit(h, id, evidence)` against the published tip. The caller's u64 height and 48-byte ID are claims. Apply these cases in order after checking request size:

| Request | Result |
|---|---|
| At a nonzero published tip, same height, ID **and exact evidence octets** | Return the existing tip. No interpreter call, append, sync or witness advance. |
| Any other height at or below tip, or a gap above tip | Reject. This includes genesis, stale retries, conflicting IDs and different encodings of evidence for the same tip ID. |
| Exactly tip + 1 (checked addition) | Run S2. Require returned height and child ID equal the claims, parent ID equal the tip and previous checkpoint pair equal the view's pair. Continue with S4–S7. |

Retain the latest verified evidence (or a size-bounded read of its pinned file location) across publication and reopen. The journal supplies it after a checkpoint and the manifest supplies it at a checkpoint. Reconcile an uncertain writer before accepting **any** submit, including a retry. A read pins one immutable generation, index and root until release.

## 2. Root and net changes

**S4. Bytes.** `H` is raw SHA3-384. Numeric hash tags 00–04 are single octets. Quoted literals are ASCII without terminators. All integers are unsigned big-endian. B(x) is u32(octet length) followed by x. An option is 00 for absent or 01 followed by its payload. Reject other tags, padding, trailing data, overflow and unrepresentable lengths or counts. Check every allocation against the remaining input and configured budgets. The raw storage API admits an empty key and a present empty value. Maximum key length is u32::MAX, maximum value length is u32::MAX−49 because B(sealed) includes a 49-byte prefix. Record and memory budgets may bind earlier.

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

Bits run most significant first, 0 through 383. A singleton contributes its leaf at any depth. On delete, lift a sole remaining leaf, never a branch through an empty sibling. Two leaves sharing 383 bits produce 384 branches. Point reads verify the seal, key, value hash and path to the pinned root. Prove absence with an authenticated empty child or different-path singleton. A missing index entry alone proves nothing.

**S5. Block transition.** Pin the parent. For every touched path retain its raw key identity from the parent and all operations in the block, including absent deletes and writes subsequently undone. If two distinct keys claim one path, reject before netting, in either order. Apply operations in execution order to a private view. A missing delete does nothing. Compare final bytes with authenticated parent bytes and omit net no-ops. Emit one op per changed key in ascending unsigned lexicographic **raw key** order (shorter prefix first). Capture the old v from S4, absent only on insert. Physical locations, checksums and seals never enter the root.

Compute the bare root every block using the resulting rows and wrap it using the returned version. At a due height require the interpreter's signed root to equal Some(wrapped), and publish (h, wrapped) as the new checkpoint pair. At a non-due height require None and carry the previous pair forward. Never feed a block's own ID or resulting root into its input rows.

## 3. Durable block

**S6. Journal bytes.** Each new block has one record in an already created and directory-synced segment. SHA256 below returns 32 raw bytes. Use one provisioned 32-octet local seal key throughout a store. Loss or mismatch of that key requires verified repair.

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

Kind 1 puts, kind 2 deletes a present key. Both roots are Some exactly when due. The minimum structural length is 220 bytes (non-due, empty evidence and lists). Fix a store maximum record length covering every historical and active legal record, including seals and framing. Check it before staging or allocating. On replay compare every outer field, count, receipt, sorted key, old hash, kind, and exact unsealed new bytes against S2–S5. Even a correctly sealed older value for the same key fails.

**S7. Commit.** Append the entire record, handling short writes, then fsync the segment once. In witness mode perform S13 next. Atomically publish the new view and tip evidence and return success only after those steps. An uncertain write, sync or witness response stops the writer until reopen and reconciliation. One sync describes the ordinary foreground append. Signer storage, directory operations at a cut and replication have their own costs.

## 4. Checkpoint and archive

A *cut* C is the durable tip selected for a local checkpoint. A *generation* is the immutable live-state pack for that cut. C may skip earlier due heights. The archive holds the original evidence in independent immutable segments.

**S8. Segment boundary.** Heights in filenames are 16 lowercase hex digits, zero-padded, no prefix. A file `wal/<first>` contains consecutive S6 records starting at first. Keep one writer and at most one compaction. On explicit new-store initialization create wal/, archive/ and gen/ and fsync their parent. Create and sync the empty segment at 1, sync its directory and install the genesis generation under S11 before serving. An existing store with a missing or invalid CURRENT requires repair.

Under the writer barrier select **the current, already synced and published due tip** C, strictly above the installed cut. Pin its exact view, switch the post-cut writes to a new index overlay, and create the empty successor at C+1. Fsync the empty file and its directory before using it or releasing the barrier. Never pre-create before C is durable. A crash or aborted compaction may already have left the empty successor at this exact height. Verify and reuse it. A cut never splits a record or a segment. If C+1 is unrepresentable, decline the cut. Writers can now append to the successor while the pack is built.

**S9. Archive only newly covered segments.** Outside the generation, `archive/<first>` corresponds to one *closed* WAL segment. Its bytes are B(evidence) for each consecutive height from first through the next WAL segment's first height minus one, no header or trailer. There are no empty archived segments. For an installed cut P and target C, process only whole closed WAL segments in P+1..C in increasing order. Replay those WAL records from the authenticated installed pack P using S2–S6 and extract the verified evidence. Compare the resulting cut metadata and state with the pinned cut. This replay never starts before P. Write each archive file once via a synced temp file, no-replace install at its final name and fsync the archive directory. Reuse an existing orphan at that name only after exact length and byte comparison with the closed WAL. A conflicting file stops publication.

Define A(0) as 32 zero octets. For each segment `s` spanning i..j compute:

```text
A(j) = SHA256("PFARC1" || A(i-1) || u64(i) || u64(j) || u64(len(s)) || SHA256(s))
```

Continue from the verified A(P). Archive segment boundaries are local to the store. During full replay, start at filename 1 and parse to exact EOF to derive j from the number of complete evidence blobs, then open j+1 until C. Reject gaps, empty files, framing errors, wrong heights, IDs or endpoint. For C=0 consume no archive files. Only files reached through C belong to that manifest. A crash before pointer installation can leave newer archive files. They do not advance the cut. Never delete any installed archive prefix when retiring a generation. No compaction, including orphan retry, copies or hashes the prefix through P.

**S10. Generation bytes.** Stream only the pinned cut mapping, using its offsets even for rows since deleted or recreated. Verify seals and value hashes and fold the entire pack against the pinned bare and wrapped roots. `rows` order is strictly increasing unsigned lexicographic order of the **48 raw path bytes p = H(03 || key)**. Reject duplicate paths, incorrect row count and trailing bytes. WAL ops still sort by raw key.

```text
rows = row_count repetitions of B(key) || B(sealed(key,value)) in increasing p order
manifest = "PFCHK3" || genesis_digest:48 || u64(C) || tip_id(C):48 ||
  u32(version_at_C) || bare(C):48 || wrapped(C):48 || u64(row_count) ||
  u64(len(rows)) || SHA256(rows) || A(C):32 || opt(B(tip_evidence))
CURRENT = SHA256(manifest)                      # raw 32 octets, exact EOF
```

The directory is `gen/<lowercase hex of CURRENT>/` and contains files named `rows` and `manifest`. At zero use the pinned genesis parent ID, version and rows, A(0) and None. At a positive cut require Some(exact evidence at C), including a present zero-length evidence blob if the interpreter accepts empty evidence. The checkpoint pair exposed for the next block is (C, wrapped(C)). PFCHK3 is a new local format. Rebuild earlier packs from verified sources; never interpret PFCHK2 as PFCHK3.

**S11. Publish, rebase, reclaim.** With the archive extension durable, fsync the new rows and manifest, fsync their temporary directory, rename it under `gen/` and fsync `gen/`. Reuse a hash-named directory only after verifying its manifest and rows against this cut. Write, fsync and close a temporary CURRENT in the store root, rename over CURRENT, then fsync the root directory. Any error with uncertain publication stops cleanup and requires reopen. Before that last sync keep both generations, the WAL back to the old cut and every leased backing file. After a crash open precisely the intact CURRENT selected by the filesystem. Never elect a generation by scanning directory names.

Build the replacement index off the writer path. Under the barrier atomically replace the base at C beneath the post-cut overlay, including its tombstones and all changes up to the current tip. Check the tip height, ID and bare root are preserved. No live-map walk at the barrier. New readers pin the rebased view. Old readers finish on their leased files. Only after durable CURRENT, successful rebase and last reference release may cleanup unlink covered WAL and superseded generation files. Fsync directories after unlink. Temp files have no authority.

Set finite local limits **before** starting: maximum reader leases, total resident memory (live and replacement indexes, overlays, leased views, buffers and staging), and disk reserve for both generations, unarchived evidence, new writes and retained files. Count all concurrent leases and working sets against the limits. Refuse a new lease at the cap. Stream rows and spill the replacement index to disk or decline compaction if it cannot fit. Reserve growth incrementally before allocating or appending. Apply backpressure before exhausting a limit; never revoke a pinned view or unlink data to meet a budget. The pack rewrites live rows once. The archive writes at most the newly covered evidence. Account separately for index construction and suffix execution from P. None of these steps reads archived heights 1..P.

## 5. Reopen before serving reads

**S12. Authenticate the starting view.** Load CURRENT exactly, check its manifest hash, filename, PFCHK3 grammar, pinned domain, cut metadata, every file length/hash, seal, row order, unique count and independent tree fold. In ordinary verification replay from the pinned genesis using S2–S5 on every archived block up to C, including scheduled authority/parameter changes. Check A(C), the exact tip evidence, due status at C>0, tip ID, version, both roots and equality of every canonical row at the cut. Full replay costs one pass over history plus execution.

A separately configured **trusted local anchor** may replace only that historical replay: provision outside the store an authenticated binding of chain ID, genesis digest, C, tip ID and exact CURRENT digest for a cut previously fully verified. Match all five fields or do full verification. Trust the manifest's archive commitment and tip evidence only within that binding. Still check every local generation condition above, recompute wrapped from the pinned domain, and perform the entire suffix and witness checks below. At zero compare with the pinned genesis itself. Never self-provision trust from CURRENT. This path reads the live pack plus the suffix; a separate full archive scrub is required to attest historical archive availability and integrity. A local anchor supplies no rollback witness.

**S13. Durability policy.** Ordinary mode assumes a successful fsync and previously synced directory entries survive the specified failure; local rollback to a valid shorter prefix is otherwise undetectable. In rollback-detecting mode every writer, including followers, uses an authenticated, failure-independent monotonic witness per store/domain. Provision genesis once. Between journal sync and publication compare-and-advance (parent height, ID) to (child height, ID). An equal child pair succeeds idempotently. Query on uncertain response. Never reset a witness from disk. On recovery require its pair on the verified chain, then advance it in parent-child steps through any surviving verified descendants before publication. If it predates a trusted cut, establish ancestry by full replay. Missing witnessed bytes require certified repair; a conflicting ID fences the store. An unavailable witness prohibits reads and acknowledgements.

**S14. Segment discovery.** Starting at the mandatory WAL segment C+1, replay consecutive records with S2–S6. WAL files starting at or below C are retired spans by the cut invariant. Ignore them on reopen and reclaim them under S11 even if cleanup was interrupted. For each later file require its named first height to equal the previous verified height + 1. A gap, overlap, empty interior segment or short interior record stops recovery. Exactly one empty **last** segment at tip+1 is legal, including at genesis. Fsync the file and its directory on reopen before the first new append there. Otherwise resume at the last verified record boundary in the final segment. A complete valid record is replayed exactly once even if its acknowledgement never returned.

**S15. Tail decision, in order.** At a record boundary clean EOF ends a segment. For nonempty remaining bytes:

1. Check that the available big-endian length prefix admits a total in [220, configured maximum]. As soon as all eight bytes exist, enforce both bounds **before** testing remaining < total. A complete zero length is corrupt.
2. Match every available octet of magic, expected next height, parent ID and prior checkpoint pair. Parse the available inner fields within total−32. Validate option/kind tags, minimal space for remaining fields, lengths/counts, ordering, available complete seals and any decidable contradictions. The end of the op list must coincide with total−32. Once evidence is complete run S2–S6 and compare every available byte to the canonical record they determine, including declared total and checksum prefix. Never require unseen bytes to decide a field that is still a possible prefix.
3. If total bytes are present, require full independent verification and checksum. Any contradiction in steps 1–3 is corruption, even at physical EOF. Ordinary mode halts on corrupt or zeroed headers; it never shortens them. In ordinary mode truncate a still-consistent **proper prefix** in the last segment to the previous good boundary. Sync the truncation before append.
4. In witness mode first locate the authenticated witnessed pair. Truncate a consistent short final append only after establishing that the verified prefix contains that pair. For a corrupt final append require independent authenticated reconciliation confirming the verified tip and that no acknowledged bytes follow it. If the append boundary or reconciliation is uncertain, halt for repair. Never skip interior damage or discard a witnessed height. Fsync the repair before accepting writes.

These rules assume one ordered writer, durable fsync and atomic same-directory rename on the selected filesystem. Qualify that failure model on the release hardware. Signer safety is a separate obligation.

## 6. Storage vectors

Use chain bytes ASCII T, genesis digest zero ×48, version 1. Keys a,b and value v below are single ASCII octets. The independent test origin is empty. For this fixture only, the parent ID is zero ×48. A test interpreter returns ID 11 hex ×48, height 1 due, no receipts and Put(a,empty) for evidence ASCII X. The seal key is octets 00..1f. For height 2 (ID 22 hex ×48, evidence Y, non-due), update a to v and insert (b,v), (d,empty), (e,x). At height 3 (ID 33 hex ×48, evidence Z, due), delete e. All keys, values and evidence letters here are ASCII. No receipts at any height. Cut at 1 and 3, so archive segments contain X and Y,Z respectively. WAL ops at 2 have key order a,b,d,e. Packed keys at 3 have path order d,a,b; raw-key order would be a,b,d and untagged hash order d,b,a. Run `scripts/test-ledger-state-spec -v` to reproduce the bytes.

| Action or bytes checked | Expected hex |
|---|---|
| Start empty or delete the last key | 00 repeated 48 times |
| Put(a,empty) | 06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866 |
| Then Put(b,v), or insert the pair in reverse | 22869d07be2393d3591d5ae6ec0434a12af583e43ebbe61d0575e9cb196830c29b59e7ed790c50272c3596af9a1fd0a2 |
| Wrapped root after deleting b from the pair (another delete leaves it unchanged) | 342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd |
| MAC for (a, empty) | f976bc590f9f977c3429471ccf13225441c9d349036a9c81ba42aa24fb79f252d65d62010bdbaee62e78cabc96a1cfcd |
| SHA-256 of complete 377-byte height-one record including checksum | 53c53a68ae2c1b42f05a2885fc2349c6edfb639707e3dfef83947677c87f5762 |
| SHA-256 of non-due update/insert record at 2 | 9adaa141637529cf301c6ee770efe1c4075b747c6d9b4cded4d8d0fe0329a8e0 |
| SHA-256 of due delete record at 3 | c7c5348adbd79485601be2fc7c14ecbd44b4cc1fc44621a94e2277f337e8add1 |
| Exact rows at 3 | 00000001640000003101667f4c427c296b7c53db41f9402944faa166afc240e5be62552e48c631f814fdc70ee4bcacfec78fa9364bae18a7da05000000016100000032012bdc60ee17d8ffceb9a088faaf5fb7fb48cf408306aec9212590685204b6f29391b11946d600ed0b6699becb172d04a17600000001620000003201ead7b9e773f7d22019d4d9ef3a469015742453515f55189085c54cbdda879e59f73512ccd9946a772a7f7bdfe8926a3c76 |
| A(3) for archive segments [1] and [2,3] | 7dfad557c483ded4c1848d7ff2bdb35488fd43e9ef0bba18c51a0e5aabe9ef6d |
| Exact PFCHK3 manifest at 3 | 504643484b33000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333300000001e931e7c8b9a1d932c28cb831d4749696d2b818c68eee6b53eabecf96ec57d6817fd4f9f828bc516dd353ad3487f62fc22e7b99740829cb74a4f4539afaa3fc8cc81063d3ce39dd483eb9f87603869f7f4aa0ad058825fe2687252152812b4540000000000000000300000000000000b0dc9858806211310e6a7cb068b52e0eed69b7f6c719d64d88b71f5a81407474577dfad557c483ded4c1848d7ff2bdb35488fd43e9ef0bba18c51a0e5aabe9ef6d01000000015a |
| Exact CURRENT at 3 (SHA-256 of manifest) | 655f8604ae4e20f5995c4acfe757a562b618b5eb4d45d14b45925a1daeda5ab6 |

For the height-one tape, ordinary recovery must give these results (maximum record size 1,024 bytes):

| Last segment at height 1 | Result |
|---|---|
| First 376 of the 377 correct bytes | Truncate to zero, sync, keep genesis. |
| Same 376 bytes, declared total changed to 378 | Halt. Complete X already determines length 377. |
| First 9 bytes with wrong first magic byte, or length alone equal to 0, 219 or 1,025 | Halt before considering truncation. |
| All 377 bytes, no caller acknowledgement | Replay once. Retrying (1, 11…11, X) returns that tip. |
| All 377 bytes and an empty successor named for 2 | Resume in segment 2. A successor named for 3 is a gap. |
| CURRENT selects cut 1, WAL starts at both 1 and 2 | Start at 2. Segment 1 is reclaimable after lease release. |

Inject paths at the tree primitive to test collisions in both delete/put orders and keys sharing 383 bits. Compare all rebuilds with an independent sorted recursive fold. In recovery tests record returned acknowledgements on an independent device. Interrupt each append, sync, switch, copy, rename and directory sync; include a fully valid uncertain tail, an omitted acknowledged tail, stale same-key seal, non-due surplus op, pinned reader delete/recreate, corruption at equal witness height and second compaction across A→B→A. Exercise the old-CURRENT outcome after syncing the new archive and before retiring any old WAL. At each restart either reproduce the complete verified state or refuse it. A witnessed rollback must never publish the shorter prefix. These are engine acceptance tests, not claims about an existing implementation.

## 7. Growth test and evidence

A quiet Ryzen 5950X with four logical CPUs on two cores, a resident index and local SN850X measured lookup through journal fsync. Cold-value median/p95/worst for 1,000 requested changes were 22.95/27.76/31.86 ms at 1M, 31.03/38.76/99.44 at 11M, and 37.90/54.21/91.54 at 21M. Cold median read bytes rose 1.063×, elapsed time 1.652× and journal bytes stayed at 1,544,046. At 21M the allocated index estimate began at 2.312 decimal GB and median process RSS was 2.19 GiB. At 4,100 distinct changes the worst of 30 cold commits was 235.045 ms. One cold 10,000-change commit took 407.54 ms. Measurements cover synthetic values and host-to-device flushes, with no power-cut qualification. [Measurements and reproduction](https://github.com/postfiatorg/postfiatl1v2/tree/d9341af3c/benchmarks/state-speed)

Freeze machine, engine revision, generator seed, budgets, cache method and value-size trace before running. Use the published 500-account/250-fence/250-insert generator for comparison, with 30 cold and 30 warm blocks per size at 1M, 11M and 21M. Report requested, distinct and net keys separately. Also run 30 cold and 30 warm ten-change blocks per size, 30 cold distinct 4,100-change blocks and a 10,000-change stress probe at 21M. For an exact-work cohort run 30 cold and 30 warm blocks at each size with 1,000 disjoint keys/block (500 existing updates, 250 inserts and 250 present deletes), alternating 2,000/840-byte values by key ordinal, and issue 100 additional absent reads. For integrated qualification add actual largest legal retained certificates.

Reopen in a fresh process, rebuild the index, then evict clean pages of both the packed rows and all synced WAL segments before each cold block. Use disjoint file pages for sampled old values, independently count the required distinct pages and verify their eviction. Each cold sample must have physical read bytes ≥ required pages × page size during the measured interval; unrelated I/O cannot count. Preload identical keys on the warm control. Record cold/warm roots, actual read/write bytes, page counts, hashes, entries traversed, logical sizes, journal length, peak memory and syncs. For each matched cold series (10 changes, published 1,000 changes, exact-work 1,000 changes), require all commits ≤250 ms, 21M/1M median time ≤2.0 and median physical read bytes ratio ≤1.25. Use the same positive old-read footprint across sizes for each series. At 21M require all 30 cold 4,100-change commits ≤250 ms; 10,000 changes is a reported stress point. Publish both intermediate ratios and all samples. At fixed encodings net record bytes must be exactly explained at each size. Require zero whole-map or index walks in foreground and one journal sync per new block. Inject a whole-value scan and, separately, a whole-index scan in the tested path. The gate must reject both even at 1M. Compare unsealed canonical rows, counts and roots independently after reopen, checkpoint and two completed compactions under write load. Fail if compaction reads or rewrites previously archived segments, peak process RSS exceeds the predeclared total memory cap, or lease count exceeds its configured maximum. Report archive size, reader leases, queue growth and cold startup separately.

For release, run the actual node with signed, legal blocks and independent execution/row comparison at each height. Measure a 20-minute run at four offered blocks/s (4,800 offered), publish completed certified blocks/s, queue delay, submit-to-durable finality p95/worst, compulsory, exit and ordinary load, two observed compactions, and crash/power-loss results. Qualify 6, 16 and the selected launch roster at enforced hardware limits. No measured chain-valid cap or validator SLA follows from the storage series.

## Fixed at genesis

| Status | Scope |
|---|---|
| OPEN P1/P2 | Launch limits and future root cadence authority. Both choices start with a root at every height. See [Part R's cross-part register](ledger-rows-and-execution-v1.md#fixed-at-genesis). |
| OPEN G7 in the [genesis specification](https://github.com/postfiatorg/postfiatl1v2/pull/553) | Ratify the proposed chain digest profile. This SBK1 tree profile uses SHA3-384. A different choice requires a different profile and vectors. |
| Specified for SBK1 | Key/value identity, sparse fold, empty root and domain wrapper. Existing bytes always keep their historical interpretation. |
| Local, replaceable | Seal key, disk layout, archive packing, compaction schedule and rollback witness. Lossless migration preserves every verified row and historical commitment. |
