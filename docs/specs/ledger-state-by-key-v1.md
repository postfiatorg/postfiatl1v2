# New-chain ledger state: commitment, validator qualification and migration

## Decision

A validator should be able to update a balance and prove it to a wallet without reading the rest of the ledger. The proposed tree does that in an isolated prototype. Three decisions follow.

1. **Proceed with the commitment vectors.** Encode one value per key. Have two independent implementations produce identical roots, proofs and snapshots under **raw SHA3-384** and, separately, **raw SHA-384**. Agreement is required within each pair of implementations. SP1 is the proving system used to measure the cost of verifying a proof in a guest program; test maximum depth before choosing either hash.
2. **Hold the validator port.** Replacing the node's whole-ledger reads and durable writes depends on an engine meeting the latency target at **both** the 11M-entry control and the real 21M-entry workload. The best 11M run took 7.46 times the 250 ms allowance. Approve the workload before testing the next engine.
3. **Hold launch.** FastPay lets a recipient spend a payment before an ordered block anchors it. The tree can prove inclusion once that block exists. It cannot show that an omitted payment was never acknowledged. The consensus owner must settle that promise before enabling it; migration also requires a verified signing roster and evidence for each carried claim.

### What the storage experiment shows

The existing node spends more time even on unchanged state as its ledger grows. In PR #506’s 2,259-block archive, the median sum of four-record decode, root, encode and write rose from 20.155 ms to 584.007 ms. Fences, the records that guard inputs after a FastPay decision, occupied 41,502,134 of 47,262,406 ledger JSON bytes (87.8%). A keyed tree replaces that whole-ledger work with updates along touched paths. Its separate problem is getting those writes durably onto disk. [Source measurements](https://github.com/postfiatorg/postfiatl1v2/tree/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204)

**The prototype misses both proposed latency budgets.** The founder’s starting targets are 250 ms for 1,000 updates (N1) and 20 ms for ten (N2). The table shows median milliseconds for 1,000 updates. “Block” sums the timed phases within each sample, as in the original experiment. The revised read-to-durable timer also includes the time between phases, from first read through commit return. The last column adds each block’s own separate prune before taking the median.

| Configuration | Original block | Revised block | Revised read through durable commit | Block / 250 ms, original → revised | Paired block + prune, original → revised |
|---|---:|---:|---:|---:|---:|
| Prune in block | 2,775.70 | 2,696.68 | 2,697.63 | 11.10× → 10.79× | 2,775.70 → 2,696.68 |
| Retain 1,024, warm | 2,032.44 | 1,864.42 | 1,864.79 | 8.13× → 7.46× | 4,534.27 → 4,214.58 |
| Retain 1,024, OS eviction hint | 4,451.75 | 4,791.32 | 4,792.18 | 17.81× → 19.17× | 8,568.49 → 9,618.12 |

The revision removes tree-row integrity tags, authenticates child preimages and groups synchronous reads by depth in redb, the embedded transactional database. Values keep their integrity tags. The warm result improved; the cold-hint result worsened. In the in-block configuration durable commit alone took 1,580.97 ms, over six entire budgets. Eliminating the 98.55 ms tree construction phase would still leave it far outside the target. The revised ten-update medians missed their 20 ms target by 3.26×, 1.84× and 7.29×.

Both experiments used the shared 32-thread AMD EPYC host, attached ext4 disk, 1 GiB database cache, immediate two-phase commits and 30 samples per group. The 1,080 revised samples cover the same 36 groups as the original. The 11M file grew from 32.91 to 33.02 decimal GB. At 11M, 400 mixed proofs averaged 1,236 bytes; verifying a prehashed fold took a median 24.3 µs. Neither strict proof verification nor full validator execution ran. [All size groups and measurement boundaries](../../benchmarks/ledger-state-by-key-v1/README.md#measured-workload-and-results)

Next measure on **dedicated 4 vCPU, 8 GB RAM and 200 GB local NVMe**, at about 21M real entries. Count flushes, physical bytes per logical update and cache misses while the pruner competes with block, payload and receipt writes. Time admission through durable commit. Compare coalesced writes, bounded reclamation and, if necessary, a WAL/LSM engine one change at a time. Preserve roots and durability. Sign the service, tail, backlog and recovery limits before timing. If no candidate passes, qualify a new founder-approved cap or machine, or stop the port.

### Why a full block changes the payment question

Consider payment P. A quorum acknowledges it, the recipient spends its output in child C, and the next block is full. If deferral is legal, the block commits only its named effects; the signers must still honor P and C. If mandatory inclusion is selected, a voter must reject an omission when the reserved slot is due. The existing node’s rollback assumes unconditional omission veto. D2 asks which promise the new chain can support.

The old chain keeps its existing rules until a versioned activation. In particular, retain all speculative evidence while those rules can still read it. [Ledger-growth proposal, step 2](https://github.com/postfiatorg/postfiatl1v2/blob/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/docs/architecture/ledger-growth-and-consensus-state.md)

### Why use a keyed tree?

The flat commitment is simple to audit: enumerate and encode every entry. Its block cost grows even when the block leaves almost everything unchanged. A point store can avoid rewriting unchanged values, but needs a separate authenticated structure to prove what belongs to a particular signed root. The sparse tree supplies membership and absence proofs and limits updates to touched paths. It does not prove which live offer has the best price; a validator maintains the ordered index in R2 for that purpose.

The tree commits to a logical set. Grouping four levels per database row and choosing between copy-on-write redb and a write-ahead-log or log-structured engine are physical choices. Only the stated tree configurations and flat scan have been timed. A candidate engine has to reproduce the same roots, crash boundary and pruning behavior.

### Which budget does the next run test?

The 250 ms allocation, 60 decimal GB state allowance and 4-vCPU, 8 GB, 200 GB validator are proposed service and affordability constraints. The founder and engineering owners must approve them before qualification. Repeat the nominal 11M case as a controlled comparison. The service test then uses the actual inventory: ten million fences with one fenced-input guard each, plus a million accounts, already produce about 21M entries. At the 11M file’s observed bytes per nominal entry, linear scaling gives roughly **63 GB** (33.02 × 21/11), above the 60 GB allowance. Record sizes, stale versions and freed pages can change that ratio. The 21M measurement decides whether state fits in 60 GB while leaving room for history, recovery and snapshots.

## Commitment and state model

A state entry is `(key, value)`.

A key starts with a two-byte big-endian namespace. Each fixed-width identifier component follows as raw bytes; each variable-width component is a four-byte big-endian length followed by its bytes. Addresses, object identifiers, and lock identifiers are decoded from textual hex at the boundary and stored only as raw bytes. The namespace list is fixed at genesis; adding one requires a versioned activation.

A value starts with one version byte and then its canonical binary payload. Integers are fixed-width big-endian. Byte strings use a four-byte length. Lists use a four-byte count and type-defined order. An optional field uses tag `0` or `1`; an enum uses one tag byte. Encodings contain no padding or trailing bytes. JSON is never committed state.

A present zero value differs from absence. A zero-balance account retains its sequence number; a zero-balance trustline retains limits and authorization. Physical row addresses, stale-node lists, archives, and a signer’s private obligation journal are outside the commitment.

### Commitment algorithm

`H` is the selected raw 48-byte hash. Every hash preimage begins with one tag byte:

```text
key_hash   = H(0x03 || namespace || id)
value_hash = H(0x02 || committed_value_bytes)
leaf       = H(0x00 || key_hash || value_hash)
inner      = H(0x01 || left || right)
empty      = 48 zero bytes
```

Treat `key_hash` as 384 bits. Bit zero is the most significant bit of byte zero; bit `i` is bit `7 − (i mod 8)` of byte `i / 8`.

For entries sharing their first `d` bits:

```text
T(empty, d)       = empty
T(singleton, d)   = its leaf hash
T(S, d), |S| > 1  = H(0x01 || T(S0, d+1) || T(S1, d+1))
```

`S0` and `S1` split on bit `d`. The bare root is `T(all entries, 0)`. A singleton remains its leaf at any depth; it is not repeatedly hashed with empty siblings.

The database may group four binary levels into one physical row. A branch then contains up to sixteen typed children and represents at least two entries. Within the row, fold pairs twice using the same lifting behavior: two empty sides yield empty; one leaf and one empty side preserve the lone leaf; otherwise hash the pair. Physical grouping and version addresses do not change the bare root.

The signed header field is:

```text
state_root = H(
  0x04 ||
  "postfiat.state.sbk1" ||
  u16be(len(chain_id)) ||
  chain_id ||
  genesis_hash ||
  u32be(protocol_version) ||
  tree_root
)
```

The fixed ASCII string is 19 bytes without a terminator. `chain_id` is UTF-8 and its length counts bytes. `genesis_hash` and `tree_root` are raw 48-byte values. Encode `state_root` as 96 lowercase hexadecimal characters.

A proof contains a big-endian `u16` sibling count, that many 48-byte siblings from root to terminal, and a terminal tag. Tag `0` ends at empty. Tag `1` adds a 48-byte key hash and 48-byte value hash. The maximum proof is **18,531 bytes**: `2 + 384×48 + 1 + 96`. Presence requires the requested leaf. Absence requires either empty or a different leaf that shares every supplied path bit.

### Snapshot construction

A snapshot at height `h` contains entries sorted by `key_hash`, partitioned into 4,096 chunks by the first twelve bits. Its manifest identifies `h`, block id, header, finality certificate, tree root, and one summary per chunk:

- `Empty`: no entry; contributes the empty subtree.
- `SingleLeaf { key_hash, value_hash }`: exactly one entry; the receiver checks the twelve-bit prefix and computes the tagged leaf.
- `Subtree { hash }`: at least two entries; the hash equals `T(chunk entries, 12)` and cannot be empty.

Fold summaries pairwise with the commitment’s singleton-lifting rule. A count is insufficient because a peer could describe an arbitrary root as one item. A malicious peer can sometimes label a leaf as `Subtree` without changing the manifest fold, but cannot produce two valid entries matching that leaf hash. Import therefore verifies canonical rows, strict ordering, prefixes, summary shape, each chunk root, the folded bare root, and the wrapped header before publishing the staged database.

## Rules and acceptance cases

**Vector** marks rules two independent encoders can test now. **Port** marks proposed behavior for storage and node qualification. **Owner decision** marks a conditional rule that needs the specified authority before activation. The [owner register](ledger-state-by-key-v1-sources.md#founder-and-lane-decisions) defines Q1–Q19, including hash selection, offer ordering, storage cost and validator budgets.

Existing code locations refer to `bdf79d75d`. The source inventory maps keyed entries to current readers. [Node source inventory](ledger-state-by-key-v1-sources.md)

### R1–R10. Execution and commitment

**R1. Bounded tree work.** *Port.* Separately meter logical reads, changed paths, and cryptographic work. For `r` reads, `k` canonical changed entries, and touched depth `D ≤ 96` nibbles, visit at most `O((r+k+1)(D+1))` logical positions, sharing batch prefixes. Check: uniform keys, deletes, splits, and keys sharing 383 leading bits match the reference root and the bound.

**R2. Ordered offers.** *Owner decision, market and protocol owners.* Index each directed asset pair by exact residual-price ratio, comparing `u64` values through `u128` cross-products, then created height, owner sequence, and offer id. Subject to the market and protocol owners approving ordered-index behavior (Q9 in the owner register), a fee-authorized maintenance request may remove a bounded expired prefix and refund escrow and reserve even if a separate taker fails; invalid blocks publish no cleanup. Check: ties, repricing, exhaustion, repeated cleanup, failed takers, and crossed residuals preserve order and never post a crossing remainder. Light-client best-price claims additionally require a range proof.

**R3. Reusable staged roots.** *Port.* Key a staged execution by domain, protocol version, parent id and commitment, height, and a digest covering every state-affecting header field, clock fact, ordered payload, witness, evidence item, and rule version. Revalidate its write set before reuse; recompute after mismatch, eviction, or restart. Check: among five competing proposals, only the byte-identical stage hits.

**R4. Canonical tree.** *Vector.* Compute the consensus bare root exactly as `T(all entries, 0)`, including the 48-zero-byte empty root and unlifted singleton. Write order, block grouping, historical versions, pruning, and physical tree shape cannot affect it. Check: randomized histories ending in the same entry set match an independent set-recursive implementation.

**R5. Deletion and absence.** *Vector.* Deleting a present entry produces the same root as never inserting it; deleting an absent key and proving absence are logical no-ops. Check: absent delete, same-block insert/delete, and final-leaf deletion yield the expected unchanged or empty root without residual committed state.

**R6. Canonical value encoding.** *Vector.* Accept a typed value only if decoding and re-encoding reproduce identical bytes. Reject JSON, floating point, unspecified map order, padding, trailing bytes, and unknown versions. Check: every decoder has round-trip, rejection, and fuzz vectors satisfying `encode(decode(b)) = b`.

**R7. Lossless projection.** *Owner decision, migration and asset owners.* Destination keys are injective, and export audits live object-id uniqueness across every creator before conversion. Preserve owners, balances, sequences, order, evidence digests, and replay facts; a source collision stops migration until a lossless key exists. Check: multiple versions, framed-key collisions, and owner changes preserve all semantics except separately approved offer, recovery, genesis, and lane transformations.

**R8. Presence and deletion.** *Vector.* Keep zero distinct from absence and permit deletion only through a namespace-specific rule. The namespace inventory records creation and deletion behavior. Check: zero-balance accounts still reject old sequence numbers, zero-balance trustlines retain policy, and only explicitly deletable entries disappear.

**R9. Hash framing.** *Vector.* Use only the exact tags and preimages above: leaf and inner preimages are each 97 bytes; bit and nibble traversal is most-significant first. The generic crypto helper is prohibited because it adds a domain and zero byte. Check: two implementations agree for both candidate raw hashes on empty, singleton, non-nibble split, wrapper, and proof vectors.

**R10. Signed root.** *Vector.* Put the exact wrapper in the block header as 96 lowercase hex characters; the block id and votes continue to bind that field. Check: consensus vectors reject uppercase, wrong-width, differently framed, or non-tree-derived roots.

### R11–R18. Accounting, durability and proof verification

**R11. Supply and NAV conservation.** *Port.* Use checked wide integers and keep separate native, asset and family totals.

1. For each touched total, sum each eligible custody delta once. Include accounts, trustlines, open escrows, offer collateral and reserves, owned objects, bridge/lane holds, bonds, private fees, route custody and PQ/Orchard reserves. Reject unknown or duplicate assets.
2. Recompute native supply as prior supply minus independently executed fast pre-state burns and transaction-receipt burns. Count fee-bearing failures. Native supply cannot grow or exceed genesis supply.
3. Enforce applicable asset and family `max_supply` even when only a cap changes. Finalized net asset value (NAV) supply cannot exceed `circulating_supply`.

For example, with prior native supply 100 atoms, a 2-atom pre-state burn and a failed transaction charging 1 atom yield 97. Reject 98 even if someone also increased a balance so the stored balance sum matches 98. Test custody-only transfers, family minting, zero fees and a cap reduction independently.

**R12. Point replay guards.** *Port.* Use bounded keyed lookups for every replay identity, including object versions, fences, reveals, anchored FastPay effects, batches, late votes, deposits, NFT serials, nullifiers, and lane claims. Check: semantic lookup counts remain constant across store cardinalities.

**R13. Atomic block commit.** *Port.* Commit values, tree nodes, stale records, root record, block, receipts, tip, and verification metadata in one durable transaction. A split backend must provide an equivalent recoverable protocol. Check: process kills at every phase expose all of `h` or all of `h−1`, never a mixture; rejected blocks change nothing.

**R14. Bounded startup trust.** *Port.* Read finalized identity, height, bare root, and header together; recompute the parent-linked header identity and wrapper against the trusted pin. At genesis, verify the operator-trusted file and separately specified bare root. This is not a full row audit. Check: substituting any root, height, id, or genesis offset disables signing.

**R15. Independent state audit.** *Port.* `verify-state` recomputes the bare root from entries without tree nodes and independently rebuilds supplies, counters, replay indexes, offer order, and all derived indexes. Check: changing, adding, or removing one entry—or corrupting one total, counter, or index—identifies and fails the affected invariant.

**R16. Root-preserving pruning.** *Port.* Pruning cannot alter logical entries or any retained root. Every retained later tree remains complete; with retention zero, only live-tree nodes remain. Check: roots and reachable nodes agree before and after full and partial pruning, with no unreachable history under zero retention.

**R17. Strict proof verification.** *Vector.* Reject more than 384 siblings, terminal tags other than `0` or `1`, truncated data, trailing bytes, and wire encodings above 18,531 bytes. A tag-1 absence proof must verify the differing leaf’s supplied prefix against the queried key before folding. Check: tampering with root, key, value, sibling, prefix, terminal, or framing never yields present or absent.

**R18. Consumer trust boundary.** *Owner decision, checkpoint operators.* Verify chain id, genesis hash, protocol version, namespace, id, value or absence, bare root, wrapper, and accepted height or age. Genesis anchors in the trusted genesis file; later headers require an authenticated certificate under the actual signing roster. Check: wrong-domain, stale-height, modified-value, and wrong-roster proofs fail.

### R19–R26. Work limits, evidence and import

**R19. Deterministic work meter.** *Owner decision, consensus and storage owners.* Derive the final write set by last-write-wins, removing unchanged puts and absent deletes. Charge once for each canonical nibble-prefix position in the union of all changed keys’ pre- and post-state paths, including root through lifted terminal or first empty slot, counting a shared prefix once across all changed keys. Charge delete bytes as `1+4+key length` and put bytes as `1+4+key length+4+value length`. Separately meter reads, writes, absent reads, intermediate no-ops and bytes, range candidates, worst-case signatures, certificates, and canonical wire bytes. For parent leaf prefix `0` and inserted key prefix `8`, insertion and inverse each charge `{root, slot 8}`. Numeric limits require signed owner approval. Check: independent engines report identical charges at each boundary and abort one unit above it.

**R20. Versioned recovery projection.** *Owner decision, D4.* A reveal supplies signed evidence for a FastPay recovery decision. Dispatch by the active recovery version, subject to D4. V1 preserves certificate identity because signer subsets can change confirmation. The V2 alternative verifies repeats, deduplicates by `(lock,order digest)`, retains the first certificate digest, records conflicting orders, and blocks ambiguity.

Preserve every distinct `(input id,version,reveal identity)` overlap edge while any source reader needs it; unrelated terminal locks cannot clear it.

Retry checks preserve owner, expiry, versions, and recovery conditions. Confirmed recovery uses the verified owner; cancellation requires every advanced object at the expected version under the requester.

The pre-anchor digest binds domain, epoch, lock, order, operation, inputs, decision, and evidence identity; only a detached proof binds eventual anchor id and height. Check: both versions, changed owners, signer subsets, repeats, conflicts, closed reveals, imported status, and checked `version+1` preserve exact source semantics.

**R21. Bounded records.** *Owner decision, protocol and lane owners.* Cap every value at 64 KiB while separating import maxima from new-admission maxima. Partition larger legal source structures by input ordinal, committee member, signer, or `(route,id)`, preserving counts and parent digests. Required reconstructions include 2,048 `(32-byte id,u64 version)` inputs at 80 KiB, next versions at 160 KiB, 128×2,592-byte records at 324 KiB, fifteen 4,627-byte signatures at 69,405 bytes, and 8,192 route nonces at 256 KiB. Check: each reconstructs exactly; only newly admitted rows exceeding their applicable cap fail.

**R22. State pricing.** *Owner decision, founder.* Before genesis the founder signs usable state bytes, the growth horizon, a minimum cost in burned fees and/or locked capital to exhaust that space, and an affordable ordinary workload. Include growth of existing values, permanent indexes and compulsory writes. Keep room and service for exits and cleanup when state is full. Distinguish refundable reserves from burned fees and reclaimed from resident bytes.

At 10⁶ atoms/PFT, a hypothetical 21 atoms per 2,700 bytes exhausts 200 decimal GB for about 1,556 PFT, roughly 0.0000016% of 100 billion PFT. Today's ML-DSA-65 transfer public key and signature hex alone use 10,522 bytes, or at least 21 fee quanta of 512 bytes, before the 10-atom creation fee and funded reserve. A new recipient starts without a stored key. FastPay charges 25 plus byte, input and net-new-object charges.

Test the cheapest legal mix of account creation, updates and system writes against the signed floor. Fail qualification if a cheaper mix can fill the disk or if a legitimate exit cannot progress at the cap.

**R23. Authenticated reads.** *Port.* Pin tip, bare root, and wrapper for each execution or RPC snapshot, then authenticate membership, absence, and value digest. A valid row MAC is insufficient. Check: missing rows, extra rows, stale valid-MAC values, damaged paths, and commit/prune races fail or return a consistent pinned result.

**R24. Snapshot publication.** *Port.* Export one immutable snapshot and verify all 4,096 prefixes, canonical bytes, strict order, summary shape, manifest fold, and full recomputation. Locally cap encoded bytes, expanded bytes, rows, chunks, row size, temporary disk, and concurrent downloads; peer counts are hints only. Check: concurrent export, interrupted import, and a fold-valid but unservable mislabeled singleton never publish partial state.

**R25. Nonrecursive genesis.** *Owner decision, migration and consensus owners.* Derive genesis from a closed source manifest and bare entry root. Neither the resulting genesis hash nor any recursively dependent digest appears in its inputs. Ordered history starts after genesis. Roster digests cover version, epoch, ordered members, algorithms, keys, and threshold inputs but exclude chain identity, which verification binds separately. Pre-genesis registration signs the old checkpoint/domain, target parameters, and unique claim; post-genesis claims sign the final destination genesis. Never edit old signed bytes. Check: independent nested-preimage recomputation and cross-domain roster replay accept only the correctly bound result.

**R26. Independent import audit.** *Owner decision, migration and lane owners.* Verify a closed manifest from pinned old genesis through F using the original registry lineage and certified full history. Refuse missing prefixes, substituted registries and missing page, batch or wallet bodies. The independent auditor enumerates the verified source independently of the exporter and derives the complete sorted destination set, indexes, supplies, allocations, unclaimed custody, ownership, and replay constraints. Inclusion proves one holder, not completeness. Carry open escrow, collateral and reserve, trustlines, NFT used serials, NAV attestor/packet and vault challenge bonds, fast-lane holds, route custody, native external remainder, and both private reserves. Identify unmatched claims, authorized mappings and named allocations. Check: any altered, unknown, duplicate, or omitted signer, owner, guard, allocation, page, batch, obligation, or key prevents publication.

### R27–R31. Certification, voting and admission

A quorum certificate (QC) authenticates a message under a signing roster. A prepare lock constrains later votes even while a certificate is in flight. Late votes record historical attendance. F is the certified old freeze height; G is the new genesis height.

**R27. Self-contained certified replay.** *Owner decision, D6.* Replay from the pinned parent with an empty local QC graph and a bounded bundle containing canonical block and header, certificate, prepare/precommit and timeout evidence, referenced QCs, exact transactions, FastPay effects, and witnesses. Local files may locate bytes but cannot repair validity. Reject missing, duplicate, out-of-scope, oversized, or wrong-domain references and recompute payload hashes and signed block id. Check: warm and history-free nodes produce identical roots, receipts, acceptance, and rejection.

**R28. Exact voting parent.** *Owner decision, consensus owner.* A signer possesses the exact committed parent and verifies chain, genesis, version, scheduled activation, full-verification marker, parent hash, finalized height, ordered tip, and cleared obligation journal. Check: wrong parent at the correct height, missing marker, stale ordered tip, or incomplete restart reconciliation keeps voting disabled.

**R29. Durable payment promise.** *Owner decision, D2/D3.* After acknowledgement, preserve full evidence, promised spendable result, conflicts, and dependency closure across omission, certification, restart, recovery, and roster change. Neither height nor omission discharges the promise.

An outstanding vote, prepare lock, or unsent signature that could certify a conflicting result blocks admission. For mandatory inclusion, that includes omission at the reserved height.

Under deferral, rebuild the spendable overlay from each certified parent while retaining unserved ancestors and children. Contradictions preserve evidence and fence signing. Only D2’s explicit terminal proof releases the obligation. Check: `P` and child `C` remain spendable through several omitting blocks and restart, then anchor without a conflicting certified outcome.

**R30. Checkpoint signing roster.** *Owner decision, D5.* Subject to D5, derive height `h`’s signing roster after due pre-execution activations and before governance execution, for both registry updates and numbered-set amendments. Store immutable ordered keys and quorum inputs independently from the post-block roster.

Recompute the canonical header id from the signed fields and compare it with the trusted `(height,id)` pin before trusting its root. A QC valid only under the post-block roster fails; overlapping signatures pass only when they independently satisfy the actual height-`h` roster. Check: six-to-five transitions, key rotation, checkpoint boundaries, and late attendance select the authenticated historical roster.

**R31. Composite admission capacity.** *Owner decision, D2/D3.* Reserve every resource dimension for the complete dependency closure and compulsory non-payment work, including rows, supplies, counters, clock, committee transitions, evidence, and transport. Bounds hold for every permitted parent until anchoring unless a parent is immutably scheduled. One effect with 2,048 inputs, eight outputs, one fence, and guards produces 4,105 enumerated writes; 64 produce 262,720 before other work. Check: an otherwise valid closure exactly at every agreed limit fits. Reject before signing if any dimension exceeds its cap, including one byte above the current 4 MiB transport envelope.

One possible admission mechanism is a reservation in an earlier certified block. It assigns an exclusive (height, slot) to an operation and its evidence digest, locks the complete read/write conflict set and debits all dimensions of a common capacity ledger. This costs an ordered round. A separate admission certificate would need equivalent agreement, availability and interlock with outstanding votes. Test two signers concurrently attempting to reserve the same slot: at most one payment can earn a promise against it. Domagoj must determine whether either mechanism meets the service promise.

### R32–R36. Counters, keys and tree storage

**R32. Explicit counters.** *Port.* Represent every collection-length and per-owner cap as an atomically updated counter entry and recompute it during audit. Check: the legal boundary uses constant reads at different database sizes; the next item fails without a scan.

**R33. Unambiguous keys.** *Vector.* Freeze namespace ids, the native-asset sentinel and canonical address prefixes with per-field byte vectors before activation. Encode fixed-width components as raw bytes and variable-width components with a four-byte big-endian length. Reject textual or uppercase-hex alternatives before storage. Check: two component sequences that collide under bare concatenation produce distinct framed keys.

**R34. Single database owner.** *Port.* One node process owns the open state database and serves execution and RPC through in-process snapshots so the engine cache persists across blocks. Check: concurrent RPC readers remain consistent and the exact voted stage becomes the committed root.

**R35. Safe historical proofs.** *Port.* Pin watermark, root-by-height, and traversal in one read snapshot. The transaction performing the first destructive deletion must also advance the watermark and retire affected roots. Hash-only historical proofs may survive without bytes; old value bytes require archive or verified replay. Check: readers survive partial prune and crashes, retained roots remain traversable, and unavailable old bytes fail explicitly.

**R36. Local tree validation.** *Port.* Starting from an authenticated bare root, derive every consumed child’s kind and hash from a tagged leaf or branch preimage. For lifted leaves verify the full key prefix and slot. Reject empty or singleton internal branches, excessive depth, missing rows, future versions, and parent/preimage disagreement; apply identical checks during deletion promotion. Equal historical hashes do not authorize row retirement. Check: kind, slot, stale-row, missing-row, promotion, reopen, and prune corruptions fail.

### R37–R44. Clock, signing recovery and release qualification

**R37. Lagged block identity and clock (D1, D5).** *Owner decision, D1/D5.* The candidate retains time and roster data at h while delaying storage of `id(h)` until the next block.

1. Authenticate the proposal’s parent link. For the first block, map its parent marker to the new domain's genesis-parent digest and start with an empty clock. This also applies at nonzero genesis. D1 must settle the marker and initial time under both height conventions.
2. Stage the exact proposed time and late votes before execution. Require increasing time if the parent has a timestamp. Only a voter applies its local future-drift check. A late vote at v requires an active clock, admissible time, the D5 attendance roster, `G < v < h`, `h−v ≤ 64` and a fresh (v, validator), including duplicates in the same block.
3. Check v = h−1 against the authenticated parent link and earlier v against stored history. Validate h−64 before eviction. Fill the former tip's id from the link, retire expired seen keys, and keep each referenced roster until its final reader expires.
4. Commit (h, time, signing-roster reference, attendance-roster reference, id absent). Then wrap the state and compute the header id. At G = 0, height 1 stores no id(1); height 2 can fill it from its authenticated parent link. No signed row is patched.

Repeat the first two blocks at G = F. Accept valid votes at h−1 and h−64, reject h−65 and duplicate votes, and obtain the same root after restart or snapshot replay.

**R38. Crash-safe admission and reproposal.** *Owner decision, D2/D3.*

1. Authenticate the proposal, epoch, ancestors, inputs, outputs and absence claims. Compute the bounded ready queue in deterministic order. Reserve ancestors first and allocate distinct slots to parent and child.
2. Check the full conflict set, including absent output ids, balances, caps, policy, supply and governance. Refuse admission when a lock or reservation is unknown, or when the promised delay is no longer achievable under the approved synchrony assumption.
3. Before sending any acknowledgement or vote, durably record its decision and bindings under the same barrier as vote and prepare locks. On restart or timeout, include recorded but unsent decisions. A delayed prepare certificate cannot override this check.
4. Exercise a child arriving first with one slot left, a delayed certificate, an output collision, a locked reproposal and crashes on either side of the journal write. No case may release an incompatible signature.

**R39. Cross-epoch drain or handoff.** *Owner decision, D3.*

1. Close admission and in-flight signing, then fence the outgoing keys by epoch. Obtain a signed complete inventory or authenticated empty inventory from every signer in every still-capable epoch. Each seal binds the domain, epoch, cutoff, sequence and retrievable evidence.
2. Verify continuity from the prior seal. Take the union of all records, including minority acknowledgements, ancestors, locks and unsent signatures. A missing signer, journal, body or predecessor seal stops the handoff. The alternative is a replicated backlog with a completeness proof approved under D3.
3. For rotation, drain all promises or have the incoming signers durably adopt the sealed union, spendable effects, conflict vetoes and reservations **before the first vote**. For the freeze, require matching terminal receipts for the full union. A minority record clears only on positive proof that confirmation is impossible and its dependants are cleared.
4. Test an off-ledger quorum payment at cutoff, an unavailable archive, a lost journal, a restored disk and a successor committee with no common members. An affected signer stays fenced until independently verified reconstruction, drain or complete handoff and explicit authority to resume.

**R40. Imported spendability and backing (D4, D8).** *Owner decision, D4/D8.* Audit each subsystem, or lane, through its first post-migration use. Orchard is the existing shielded-note pool; the PQ pool is the separate post-quantum payment system.

- **FastPay.** Carry the original signed bytes, old domain and roster/epoch, order or decision digest, true certified anchor height/id, typed import identity and spent-input guards. The SDK verifies genesis membership or later certified membership under its own new-chain tuple. A valid imported claim must work after old validators retire. Reject forged provenance, cross-domain receipt reuse and repeated execution. Current V2 requires `0 < anchor ≤ observation` and binds the old domain in its registry digest. Select a versioned import proof or authorized old-domain settlement.
- **Private pools.** Verify the post-quantum (PQ) pool’s immutable page chain, rebuilt indexes, old anchors, spent serials, wallet discovery bodies and reserve backing. The lane owner must demonstrate discovering and spending or exiting a carried note and rejecting an already spent note. Make an explicit carry/exit decision for Orchard as well.
- **Bridges.** Give every pending deposit and exit exactly one settlement domain. Independently verify backing in both directions, including observed, released, unallocated and burned-but-unsettled claims.

Test a height-zero import followed by an authorized owner spend, a spent private note and an in-flight exit at the cutoff. Missing evidence or lane-owner approval requires a drain or postponement.

**R41. Typed height migration.** *Owner decision, migration and consensus owners.*

1. Inventory every local deadline, duration, zero sentinel, historical anchor, activation, foreign height and signed record at the old certified freeze height F. Classify each before choosing a convention.
2. For continuation, set G = F and evaluate carried local deadlines at F+1. For reset, set G = 0: for a local deadline D greater than F, use checked G+(D−F); explicitly mark an already eligible state. Preserve zero where it means “never,” as well as durations, foreign heights and historical provenance.
3. Preserve signed bytes. An old permit needs original-domain verification and one-time migration authorization, authorized reissue, or old-domain settlement.
4. Exercise just before, at and after expiry for offers and refunds, live escrows, challenges, exits and signed orders under both conventions. A mature conditional escrow still requires an authorized finish or cancel transaction.

**R42. Signed qualification profile.** *Owner decision, founder and storage owner.* Use the 11M run as the controlled comparison and the 21M run as the service test. Require the same 250 ms and 20 ms medians at both cardinalities. Only the integrated 21M run can qualify the validator. Before timing, publish payments per second `P`, maximum acknowledgement-to-anchor delay, N1 median `≤250 ms` for 1,000 updates, N2 median `≤20 ms` for ten, tail percentile and timeout, duration `T`, pruning backlog and growth, recovery allowance, and disk reserves; an empty field fails. Run the control and candidate on dedicated 4-vCPU, 8 GB, 200 GB local NVMe against about 21M real rows, completing at least `P×T` payments with six and sixteen validators. Include dependencies, counters, history, evidence, inserts/deletes, competing pruning, memory, categorized disk, restart, kill recovery, and identical durability. Permit final drain only inside the signed lag. Any missed gate rejects the engine/profile and requires a smaller cap, larger validator, or stopped port.

**R43. Reproducible measurements.** *Port.* Publish nominal and actual cardinalities, build, settings, units, raw samples, retention, proof scope, cache state, and timed paths. Use identical seeds and operations, 30 samples per size/update pair, medians of per-block sums, and paired block-plus-prune observations. Every ratio names its denominator. Check: regenerate reports from raw rows; missing samples, mismatched denominators, or substituting the 1,533.025-second prototype flat scan for node timing invalidates the report.

**R44. Exhaustive dependency inventory.** *Owner decision, lane owners.* For every enabled execution, admission, signing, replay, and challenge path, enumerate reads, writes, signed preimages, and retention horizons. Replace each historical dependency with a bounded keyed lookup, authenticated bundle input, or authorized lane retirement. Only a D4-approved projection may strip recovery certificates; all other attestations remain through their last reader, including PQ pages, ordered history, vote guards, and bridge activation/redemption evidence. Check: with whole-state tables, caches, local history, or still-required signatures removed, each path succeeds from declared evidence or fails closed.

## Implementation order

1. Build two independent encoders, proof verifiers and snapshot folds for each hash. Publish vectors from empty to maximum depth, including malformed proofs. Measure SP1 guest cycles before selecting the primitive.
2. Survey every state and historical evidence reader. Fix each namespace’s byte codec and validate legal import sizes, account identities and typed migration cases before freezing bytes.
3. Qualify candidate engines against R42, including crash recovery and authenticated reads. Select an engine only after it passes the proposed hardware and service profile. Resolve admission, clock and roster choices before shadowing consensus behavior.
4. Compare exact receipts and approved state projections on complete old history and on boundary fixtures. Add an offline Python CLI for verifying state and inspecting checkpoints. Its user interface should show the same verified tip and reason a signer is fenced. Operators need both during recovery: the CLI can inspect a stopped node, while the interface can show a running node’s sync progress.
5. Rehearse R26 from the closed manifest with an independent implementation. Before publishing genesis, demonstrate integrated service and recovery on the selected engine, prove backing and spendability for each carried lane, and obtain the named approvals.

## For the consensus owner (Domagoj)

Domagoj owns consensus, vote formats and transport. Decide **D1/D5/D6 first**: these determine whether two independently restored nodes can authenticate the same block. Decide **D2/D3/D4 together before issuing a pre-anchor receipt**: the admission rule, signer overlap and retry identity define one promise. Close **D7/D8 before freezing the genesis inputs and proof formats** with the ordering, bridge and wallet owners. The founder and lane-owner signoffs, including projected disk exhaustion and the abort authority for a disputed freeze, are in the [owner register](ledger-state-by-key-v1-sources.md#founder-and-lane-decisions).

**D1. Clock and block identity.** Will the protocol use R37’s one-block-lagged historical id, or bounded authenticated historical-header witnesses? Define genesis-parent mapping, height-one behavior for `G=0` and `G=F`, timestamp initialization, future-drift voting checks, activation handling, and timeout reproposal facts.
Source: `crates/ordering_fast/src/consensus_v2.rs:343–360`; `crates/node/src/block_finality.rs:4504–4518`; `crates/node/src/block_clock.rs:141–177,409–447,789`; `crates/node/src/consensus_v2_finality.rs:533`.

**D2. FastPay service protocol.** Will pre-anchor spendability use **mandatory inclusion**, where every voter knows the dependency-closed admitted set and omission is invalid, or **bounded deferral**, where a certified ordered queue reserves non-overlapping service slots and carries `P`, `C`, their ancestors, locks, and spendable overlay across omissions? Define evidence distribution, maximum delay or synchrony assumption, minority release, backpressure, and terminal proof.
Source: `crates/node/src/block_replay_wallet.rs:2816–2843,3016–3024,3042–3063`; `crates/execution/src/owned_transfer.rs:591–598`.

**D3. Cross-epoch authority and journal completeness.** Which signers may acknowledge FastPay and vote on conflicting ordered work across every epoch pair? For identical unit-weight sets, require `q_apply + q_vote > n + f`; for different weighted sets, prove honest overlap or require R39 drain/handoff. Choose all-signer sealed journals or a threshold-backed replicated backlog with a completeness proof, and define cutoff, predecessor seals, minority handling, and lost-journal restoration.
Source: `crates/node/src/consensus_v2_finality.rs:115–125`; `crates/node/src/block_replay_wallet.rs:3016–3063`; `crates/execution/src/owned_transfer_recovery.rs:1397–1416`.

**D4. Recovery projection.** Will the chain preserve version-dispatched V1/V2 certificate behavior, or adopt V2 order-digest deduplication with explicit conflict records? Define pre-anchor and anchored digest preimages, reveal-edge lifetime including closed reveals, imported status, owner and expiry proof, and when original certificates may be removed.
Source: `crates/execution/src/fastpay_recovery_v2_tests.rs:555–589`; `crates/execution/src/owned_transfer_recovery.rs:934–939,1142–1180`; `crates/node/src/fastpay_recovery_node.rs:2537–2554`; `crates/rpc_sdk/src/main.rs:1950–1978`.

**D5. Signing and attendance rosters.** Will both governance transition paths remain enabled under one pre-execution signing-roster derivation, or will one path be prohibited? Decide whether late attendance uses the boundary QC’s signing roster or a distinct committed historical roster, including ordered keys and due activations.
Source: `crates/node/src/governance.rs:2823–2836`; `crates/types/src/shielded_bridge_governance.rs:1602–1607`; `crates/node/src/block_clock.rs:141–177`; `crates/node/src/tests/solana_exit.rs:1712–1727`.

**D6. Certified evidence transport.** Must self-contained replay evidence be inline, or may a content-addressed bundle arrive separately but be complete before verification? Enumerate every QC, timeout, payload, witness, and signed preimage, and set the maximum frame including envelopes. Missing dependencies must stall assembly or catch-up, never change validity according to local files.
Source: `crates/node/src/consensus_v2_finality.rs:355–410,445–457`; `crates/ordering_fast/src/consensus_v2.rs:1086–1107`; `crates/types/src/core_chain.rs:936–941`; `crates/node/src/lib.rs:316`.

**D7. Ordered-batch replay identity.** One distinct new batch per second would add about 31.5 million guard entries per year. Can every new-chain batch id bind parent id and height from the first block, with at most one admissible batch per slot, or must `ordered_batch` replay guards remain? Include genesis offsets and the old-history transition in the proof.
Source: `crates/storage/src/transactional.rs:1011–1040`; `crates/storage/src/ordered_history.rs:28–45`; `crates/node/src/consensus_v2_finality.rs:533`.

**D8. Imported authority and limits.** Will imported FastPay and bridge status use a roster digest independent of the new genesis, explicit old/new domain pins, and a typed new-domain membership proof, or require authorized old-domain settlement? Approve version activation, evidence retention, and exact wire, input, and service limits before any admission is signed.
Source: `crates/types/src/fastpay_recovery_types.rs:223–256,1811–1820,1990–1999`; `crates/node/src/fastpay_recovery_node.rs:2105–2119,3321–3356`.
