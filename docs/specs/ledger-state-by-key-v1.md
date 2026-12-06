# Part S. Ledger state by key

A block should pay for the entries it touches. The writer reads those entries, updates their paths to the root, appends one journal record and syncs it before acknowledging the block. A reader sees either the old block or the new one. A background checkpoint can walk all live entries. An incremental pack build visits only the WAL suffix since its installed parent pack. Portable full-history export and import also authenticate the historical evidence described in R7.

This is the proposed SBK1 storage contract for a new chain. A standalone engine can implement it with a test interpreter. A validator needs the signed-input interpreter in [Part R](ledger-rows-and-execution-v1.md) and [Part B](block-and-vote-format-v1.md). The published measurements at the end are from an earlier prototype.

## Carried-over profile

**R1. Block commitment.** Use the field order and checks of `replicated_state_root_v2` under `postfiat.replicated_state.v3`. Where v2 calls `append_ledger_state`, call `append_canonical_bytes_commitment(bytes, "ledger_engine_root", wrapped)` with the engine's raw 48-byte wrapped root. This helper emits the length and its domain-separated digest. Proposal, vote and precommit preview the candidate on its committed parent. Commit must reproduce that wrapped root and the certified v3 root.

**R1b. Validation.** Keep global supply, ordered-history domain and activation, and shielded domain checks. Explicitly validate every fallible ledger encoding the active v2 path uses, including beacon identity uniqueness, finality and campaign records, external lanes, Solana routes, FastLane records, FastPay committee ordering and versioned reveal and fence encodings.

**R2. Rows.** Project the ledger fields selected by `append_ledger_state` with flags `(true, true, false, false, true, false, false)`. Encode their typed records using R3. Authenticate predecessor links for vault receipts, buckets and deposits, PFTL Uniswap routes, FastPay recovery and FastSwap committees, FastLane checkpoint anchors, Ethereum/Arbitrum and Arc finality states, and fast ingress campaigns. Preserve execution order. Exclude data derived from the current block's own ID.

The complete typed NAV asset row includes `finalized_at_height`. For unordered collections the identity fixes lookup, and the order of insertion has no effect on the wrapped root.

**R3. Row codec version 1.** A key consists of its one-byte unsigned tag followed immediately by its identity. UTF-8 identities have no length prefix. Composite JSON identities are compact UTF-8 JSON arrays. Values are the compact JSON encoding of the typed record, in declaration order with the protocol type's Serde defaults and omission rules. Decode and re-encode must reproduce the bytes. Duplicate and orphan rows fail validation.

| Tag | Collection or value | Identity after tag |
|---:|---|---|
| 1–6 | accounts, asset definitions, trust lines, escrows, NFTs, offers | UTF-8 address, asset_id, trustline_id, escrow_id, nft_id, offer_id respectively |
| 7–13 | NAV assets, reserve packets, redemptions, proof profiles, YOLO registrations, YOLO receipts, NAV attestors | UTF-8 asset_id, packet_id, redemption_id, profile_id, registration_id, registration_id, address |
| 14 | Market Ops policy | JSON array of program_id, policy_hash, parameter_hash, venue_id, pool_config_hash, hook_code_hash, activation_epoch |
| 15–17 | Market Ops envelope, FX fix state, FX reservation | JSON [asset_id, epoch], UTF-8 packet.packet_hash, UTF-8 reservation_id |
| 18–21 | Vault bridge receipt, bucket, allocation, redemption | UTF-8 receipt_id, bucket_id, allocation_id, redemption_id |
| 22–24 | Vault deposit, PFTL route, PFTL source custody | JSON [asset_id, evidence_root], UTF-8 route_id, JSON [route_id, asset_id] |
| 25–27 | Collected private fees, PFTL receipt, owned object | UTF-8 map key, receipt_hash, id |
| 28–31 | FastPay recovery policy, recovery committee, reveal metadata, fence metadata | Empty suffix, big-endian committee_epoch, UTF-8 certificate_digest, UTF-8 lock_id |
| 32–37 | FastLane reserve, deposit, redeemed exit claim, asset rule, holder permit, FastSwap policy | Raw asset ID, deposit ID, claim ID, rule hash, permit ID, policy hash |
| 38–41 | FastSwap committee, FastLane prepare fence, checkpoint anchor, FastSwap activation height | Big-endian committee_epoch, concatenated big-endian committee_epoch and policy_epoch, raw first vote checkpoint ID, empty suffix |
| 42–45 | Ethereum/Arbitrum, Arc, beacon finality, Solana route | First three use JSON [route_profile_hash, route_epoch]. Solana uses an empty suffix |
| 46–48 | Additional Solana routes, fast ingress campaigns, external lanes | UTF-8 map key, JSON [route_profile_hash, route_epoch], UTF-8 lane_id |
| 49–53 | NFTs by ID, used NFT serials, collection policies, asset bridge holds, revoked FastLane permits | UTF-8 map key |
| 54–55 | Reveal and fence certificate bodies | UTF-8 certificate digest |

Optional singleton fields emit a row when present. Each predecessor tag is the data tag plus 128. Tags 146, 147, 150, 151, 157, 166, 168, 170, 171 and 175 use the same identity suffix as their data rows. The value is JSON `null` for the first item or the preceding suffix as a JSON byte array. Reconstruction requires a single chain covering every entry.

Tags 30 and 31 begin with byte 0 for an absent body or 1 followed by a four-byte big-endian length and UTF-8 digest for a present body. The remaining bytes are a compact JSON array. The reveal array contains schema, lock_id, order_digest, certificate_digest, revealed_at_height. The fence array contains schema, operation, origin, committee_epoch, registry_root, lock_id, inputs, decision, decided_at_height, next_versions. Each referenced body is a complete typed certificate in its own namespace.

For `crates/types/tests/fixtures/all_ledger_fields.json`, take SHA3-384 of all rows in ascending unsigned raw-key order, appending u32be(key length), key, u32be(value length), value per row. The digest is `fcae1f9439afff954b422b12df2ce664a581864dd89472f559f3c73ea0369e221908cc190569349d85122c84e6c0332a`. A different row codec requires an activation rule.

**R4. FastPay.** Pre-block transfers and their journal retain their existing user-visible behavior. Proposal, vote, precommit, certified commit and replay execute from the committed engine parent plus the block's own verified pre-state effects. Restart reconstructs the speculative view by applying journaled effects on that parent. Saved vector positions have no authority across views.

**R5. Genesis.** The new devnet sets `ledger_engine_activation_height`, `ordered_history_v2_activation_height` and `replicated_state_v2_activation_height` to 1. Reject all other engine activation or row-version combinations. Absent engine fields preserve legacy genesis bytes, roots and behavior. Initialize the height-zero engine from the typed genesis ledger, independently fold its rows and verify its wrapped root against the pinned genesis domain. No block certificate exists at height zero. The engine profile bypasses the whole-ledger JSON limit in `PreparedLedger::new`.

The chain ID is at most 64 UTF-8 octets. Height zero records the legacy v1 replicated state root in the chain tip. Certified successors use v3. Governance, shielded and bridge state must fit the ordinary state-file limits on proposal and commit. The optional growth-fixture build reserves the chain IDs `ledger-engine-growth-1`, `ledger-engine-growth-1000000` and `ledger-engine-growth-5000000`.

**R6. Live and replay execution parity.** Before the redb commit, independently execute the certified payload on its authenticated parent, including due registry activation and the block's own FastPay effects. Check the certificate, outgoing committee, export commitments, native custody transition, ordered receipts, keyed changes, non-ledger domains, wrapped root and v3 state root against the live candidate. The successor uses the activated committee. Report the height and differing field on a disagreement and refuse publication.

The same redb transaction commits the certified block, payload, non-ledger state, receipts and pending record. The pending record is CBOR with fields `evidence`, `changes` and `receipts`. It shares the 256 MiB current-state bound. The redb value envelope is version byte 1, a 48-byte HMAC-SHA3-384 and the payload. Its domain is `postfiat.transactional-store.value.v1`. The binding length-prefixes table name, key and payload with u16be, u32be and u64be. The table is `meta_v1` and the key is `engine-publication-pending-v1`.

During restart recovery, independently execute the missing suffix or verify the already-appended WAL. Compare the evidence, ordered changes and complete receipts to the pending record. Refuse publication on a mismatch, including a certificate, committee, supply or root failure. Restore the registry mirror from authenticated redb state. Clear the pending record only after engine and registry durability.

A parked writer releases its exclusive lock and holds the file descriptor for its `PARKED` token. Under the reacquired lock, reuse the writer only if the token's device and inode match that descriptor. Otherwise reopen and authenticate both stores. A background checkpoint may install only into the writer session that captured it.

Accepted bridge Domain and Pause receipts may repeat a domain ID across engine-profile blocks, up to 1,024 occurrences per ID. The occurrence metadata records `domain_edit`. An empty committed heartbeat on this profile is checked against the committed proposal identity.

**R7. Checkpoint format and restart recovery.** Every certified block binds the wrapped root. Publish the block before scheduling the background checkpoint. At height 1 and each subsequent multiple of 256, capture an immutable snapshot of the engine, domains and clock. A worker with an isolated verifier replays the closed suffix, builds the pack and writes its anchor. Under a short writer barrier it installs the checked pack, publishes its layout and advances the verifier base. Cold recovery of a pending commit may also schedule a cut. Explicit export waits for the selected cut.

At installation, clear the previous replay cursor and keep one immutable typed base bound to the installed block hash and wrapped root. The live ledger, row projection and checkpoint worker share unchanged collection nodes. The worker independently executes the closed suffix from that base. A cold reopen captures the base as it verifies the selected pack. Release the retired index off the commit path. On GNU/Linux the worker then asks glibc to return free allocator pages to the operating system before collection. Collect superseded packs and closed WAL segments after outstanding readers release them. Keep the origin pack, selected pack, live suffix, selected anchor chunks and historical evidence archive. Prune superseded anchor manifests and chunks with no selected reference. Reopen from the authenticated origin metadata and selected pack. Older anchors without origin metadata require the genesis fold.

| On disk | Contents and verification |
|---|---|
| `Evidence` | Compact JSON in field order `parent, post, block, archive, wrapped`. The first two fields are hex SHA3-384 under `postfiat.ledger_engine.replay_inputs.v1` over compact JSON with governance, shielded, bridge, history and registry in that order. The v1 JSON encoding ends in the reserved literal `"applied_updates":[]` for byte compatibility. Registry activation derives from governance and the authenticated registry. Historical embedded parent/post objects are accepted. The WAL or manifest checksum protects the encoding. The interpreter authenticates the certificate, replay and roots. |
| `RestartAnchor` | JSON with `height, block_hash, domains, clock, origin`. The clock holds recent certified block records. The optional origin object holds hex `genesis, faucet, wrapped, state`. The faucet digest uses `postfiat.ledger_engine.origin_faucet.v1` over the serialized public faucet input. Hydrate PQ indexes from their immutable pages. |
| `engine-anchor-<manifest>` | The suffix is lowercase hex of the selected PFCHK3 manifest SHA-256. The file contains an ordered JSON array of chunk tags. The final line is `pftmac1:<hex>`. The HMAC-SHA3-384 domain is `postfiat.storage.state-file.v1:engine-anchor-<manifest>`. Use the node-local integrity key. |
| Anchor chunks | Each filename is the hex HMAC-SHA3-384 of up to 1 MiB of raw anchor bytes under `engine-anchor-chunk-v1`. Verify the ordered tags before decoding the assembled anchor. Both anchor MACs separate the domain and payload with a zero octet. |
| `engine-publication-v1` | Authenticated JSON in redb `meta_v1` using the R6 value envelope. It binds height, block hash, genesis and installed manifest pointers, installed height, manifest limit and the lengths and SHA-256 digests of the live WAL segments. At admission, match the redb identity, read the actual pointers, check the manifest and packed-row digests, and verify suffix membership and contents. A concurrent checkpoint switch and layout publication exclude new read checks on that handle. A pending, missing or inconsistent engine side refuses the read across domains. A verified file digest may be reused only for the same device, inode, length and nanosecond change time. |
| Portable `cut.json` | Plain JSON serialization of `ChainTipState`. It carries no node-local MAC. Pin genesis, public faucet, genesis registry and expected state root independently. Authenticate each `{height:016x}.json` evidence file through replay from genesis, then compare the complete resulting tip to the cut before publishing the receiver. State-only import still requires a transferable row pack, authenticated cut committee and v3 inputs, recipient resealing and a retained-history boundary in redb. |

Each validation predicate keeps up to eight successful collection versions with their encoding. An exact match reuses the result. A journal descending from a successful version checks touched rows. Other inputs require a full pass. The issued-custody cap cache binds all eleven custody collection versions and the separate ordered Orchard and PQ asset balances. Failures add no entries.

The engine record limit is 134,217,728 bytes.

**Local measurements on implementation `8f975338747646c7225efb25d8e86137ec90a326`.** Six loopback signers certified 532 consecutive native transfers per starting size on a shared host. The ordinary median uses the 528 blocks outside the three cut heights and the restarted proposer's final block. Cut times cover the same signed round through all six acknowledgements. The harness waited for background installation after stopping the round clock. Restart timing starts at process launch and ends at the first persisted vote, with 19 blocks after the last cut.

| Starting accounts | Ordinary median (ms) | Height 1 (ms) | Height 256 (ms) | Height 512 (ms) | Restart to first vote (s) | Largest replica RSS high-water mark (GiB) |
|---|---:|---:|---:|---:|---:|---:|
| Fresh (1) | 1,195.0 | 1,265.4 (+5.9%) | 1,219.1 (+2.0%) | 1,210.2 (+1.3%) | 2.04 | 1.60 |
| 1,000,000 | 1,060.4 | 1,073.6 (+1.2%) | 1,048.4 (-1.1%) | 1,309.8 (+23.5%) | 10.26 | 2.47 |
| 5,000,000 | 1,006.2 | 1,006.4 (+0.0%) | 1,009.8 (+0.4%) | 1,142.6 (+13.6%) | 42.30 | 5.61 |

Eight of nine cut-height rounds stayed within 15% of their run's ordinary median. At one million accounts, height 512 exceeded it by 23.5%. The preceding 31 ordinary blocks had a 1,269.7 ms median. All six signers acknowledged the cut without a retry. At five million accounts, restart to first vote was 42.30 s against the 42.77 s target.

At all three cuts, all six replicas retained the fixed origin, one selected pack, one active WAL, one anchor manifest and its referenced chunks, and the historical archive. At five million accounts the selected pack occupied 968.19 MiB at each cut. The empty successor WAL reserved 16 MiB. Maximum replica RSS after installation was 3.95, 4.01 and 4.02 GiB at heights 1, 256 and 512. Independent replay and all six stored histories agreed through 512 heights in the separate mixed run, including a restart and a height-two join.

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
