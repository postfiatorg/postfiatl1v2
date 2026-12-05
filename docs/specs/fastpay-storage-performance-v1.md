# FastPay storage performance v1

**Proposed · not built · no activation height set.** At archived height 2,259 the ledger was 47.26 MB. Just 777 settled payments occupied 87.8% of it. Even a block with no payments had to read their signatures. The change proposed here would let such a block read zero historical payment records. Its effect on block time has yet to be measured.

A **lock ID** identifies one payment order. A **fence** is the permanent decision for that lock. It records which coin versions were consumed or advanced. A **certificate** contains the order, its owner’s authorization and the validators’ signatures. Keeping the certificate inside every confirmed fence makes a cheap decision lookup carry an expensive proof.

## What exists and what is missing

| Payment path | Today | Proposed storage (not built) |
|---|---|---|
| Direct payment | A node can apply a signed payment before a block commits. The block that includes its effect gives it a certified **anchor**. | Keep the pending certificate in the local rollback journal. Once anchored, write the fence and certificate together under the lock ID. |
| Ordered recovery | A transaction **reveals** a complete certificate. A later decision can confirm a transfer to new owned coins, confirm an **unwrap** into an ordinary account balance, or cancel the lock. The direct anchor index excludes these decisions. | The decision stores the selected proof for either kind of confirmation. A cancelled lock needs only its fence. |
| Validator restore | A checkpoint embeds the old fences and certificates. Its ledger supplies the direct anchors for blocks already discarded. | The checkpoint carries the certified records by key. A fresh validator can answer the same late recovery requests as one with full history. |

A confirmed lock therefore has two authoritative records: one decision and one certificate. A spent-version index answers “may this coin be used again?” A digest index finds the proof for RPC clients. A count enforces the present limit of 65,536 terminal fences. Reveals are separate recovery evidence. Anchor references record when a direct effect entered certified history. A node distinguishes certified state from payments held only in its local journal.

**What the change buys.** Removing the certificate field projects the sampled ledger to 6.40 MB. The certificates themselves still occupy storage. Actually removing history-dependent block work requires keyed reads **and** a root that updates from touched keys. Keeping one full pass, as in the separate caching proposal, still makes each block pay for every old fence. The present-chain count limit also survives this change.

Suppose ordered recovery confirms coin C, version 7, at block 100. A validator joins from checkpoint 120 after block 100 has been pruned. At block 150 the original owner asks again, after the recipient has spent the output. The validator finds C:7 fenced and looks up the selected certificate by lock ID. Only that body identifies the original signer. A digest or a search of the retained blocks cannot supply it. [Certificate coverage investigation, PR #539](https://github.com/postfiatorg/postfiatl1v2/pull/539)

The **present chain** must replay its history under the rules in force at each height. The **new chain** starts with keyed state at genesis. Recovery v1 and v2 are decision rules. Fence encoder V1 and V2 are historical byte formats. Source lines below refer to [public/main at cd480946c](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). The primary protocol spec is [FastPay Payment Recovery v1](fastpay-payment-recovery-v1.md).

## Choices for the founder

| Decision | A | B | Recommendation |
|---|---|---|---|
| Spend before the first new-chain version commits a block? | Settle in the block. The recipient waits one finality interval before spending. | Permit early spending. It needs parent-bound quorum acknowledgements, a durable signing guard shared with voting, capacity reservations and a tested pause or handoff at rotation. | **A** for launch. Measure how often waiting for a block matters before taking on B. |
| Maximum inputs per new-chain fast payment? | Keep today's 2,048. Larger consolidations fit, but verification, fence bytes and worst-case writes grow. | Cap at 64. Larger consolidations need several payments and may pay more fees. | **B** to bound work. This is distinct from today's 64 pre-state effects per block (`crates/types/src/core_chain.rs:306` and `fastpay_recovery_types.rs:52`). |
| Serve older certificates from an archive? | Validators retain every confirmed body. Disk and checkpoint size grow, and late reads remain local. | Allow body retirement at a governed age. Keep the commitment and permanent spent guard. Fund replicated archives, retrieval proofs and restore tests. Late decisions must have a deterministic witness available even during an archive outage. | **A** for the first activation. B needs a separate availability rule, such as carrying a verifiable body in late requests. Age alone cannot authorize deletion. |

## Rules

### R1. A fence survives the payment (not built)

The compact fence retains every historical field except the body. A confirmation keeps the existing order and certificate digests. For a cancellation there is no digest or body. The input and successor lists stay in order. Each successor advances its input by exactly one version. Spending that successor never clears the guard on the original version.

For a direct payment the recorded decision height is its signed validity start. Only block evidence establishes the anchor height. A retained checkpoint can establish an upper bound on that height. [Fence fields and validation](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/types/src/fastpay_recovery_types.rs#L1482-L1568), [input guard](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L719-L741), [height check](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/block_replay_wallet.rs#L3093-L3104)

### R2. Confirmation is one durable write transaction (not built)

A validator takes the certificate from the supplied block effect for a direct payment, or from the selected reveal for an ordered decision. Under recovery v2 a second valid signer set for the same order does not replace the first selected reveal. Neither a retry nor a second writer may substitute a different certificate for a confirmed lock. [Selection in recovery v1](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L924-L968), [v2 selection and decision](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L1321-L1492)

One transaction checks the parent and publishes the payment effect, fence, body, indexes, root and new tip. If the body came from a reveal, that reveal now points to the certified row. Other reveals keep their own evidence. A cancellation writes no certified body.

Execution reads its own pending writes, so a second decision in the same block sees the first. Failed execution discards all changes. A crash exposes either the old tip or the complete new one. Main’s commit loop currently receives only the block’s direct effects. [Block admission](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/block_replay_wallet.rs#L3074-L3104), [commit writer](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/storage/src/transactional.rs#L1503-L1528)

“One copy” means one authoritative **finalized** certificate per lock. A pending payment still needs a durable local certificate and inverse effect before an acknowledgement leaves the node. If a certified block omits a local effect, existing rollback rules apply. That effect never enters certified storage by virtue of its local acknowledgement.

### R3. Read proof and decision from the same state (not built)

A reader starts at a certified height and looks up the lock. If given a certificate digest, it first resolves the digest to the lock. The reader checks the operation, inputs, lock, order digest and certificate digest before using the body. A missing confirmed body is a storage error, even if a local journal happens to have a copy.

Recovery v2 uses this lookup to recognize the owner of a confirmed payment. On a cancellation it checks the current owners of the successor versions instead. Recovery v1 retains its existing replay behavior. RPC clients can still request a full fence, and signed acknowledgements and statuses keep their V1 terminal digest. The [reader inventory](#reader-inventory) identifies the affected callers and distinguishes their certified, block and pending evidence.

### R4. A checkpoint carries the discarded history’s certificates (not built)

The writer takes one certified view at the checkpoint height. It exports every consensus key and value defined in the commitment format, the direct-anchor evidence needed by certified readers, and the existing protected files needed for unresolved pending payments. Pending files are not reclassified as certified rows. A signed manifest binds the chain, height, schema, record count and each chunk’s canonical byte length and hash. Local signing and rollback files retain their existing snapshot protections.

On a fresh restore, the validator verifies the manifest and certified boundary block, rebuilds the tree, and checks both directions: every confirmed lock has one matching body and every certified body has its confirmed lock. It then replays the retained suffix. Publication occurs only after all checks pass. Pruning can discard prefix blocks once their replacement checkpoint is durable and verified. The current writer selects only direct confirmations when it reconstructs anchors. [Checkpoint writer](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/storage/src/transactional/fastpay_index.rs#L169-L213)

**Checkpoint encoding (not built).** Add a descriptor to the signed snapshot’s file inventory for each exported certified view (checkpoint base and tip, if different). Its JSON fields are `schema = "postfiat.fastpay.checkpoint.v1"`, chain ID, genesis hash, height, block hash, state root, FastPay subtree root, record count, total stream bytes and the ordered chunk list. Each chunk has a sequence number, byte length and SHA3-384 digest. The existing publisher signature covers the manifest and thus the descriptor’s file hash. Verify the consensus-certified boundary independently. [Snapshot inventory](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/types/src/core_chain.rs#L860-L879), [signature verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/batch_snapshot.rs#L1892-L1942)

Stream the [key/value records](#commitment-format) in strictly increasing raw-key order. Encode each field as a u64 big-endian length and its bytes. Split the stream every 1 MiB; a record may cross a chunk boundary. The empty stream has no chunks. Check declared sizes against the enclosing inventory before allocation. Verify every chunk, count and record boundary, including the end of the stream. At a certified base, the presence of a direct fence in its verified state proves “anchored at or before this height.” Recover later exact anchor heights from the retained blocks. Retain the existing lock files and pending journal under their own snapshot entries. They never participate in the certified tree.

### R5. The root identifies the selected certificate (not built)

Today the **fence encoder** has two versions, independent of the **recovery decision** version. Encoder V1 includes the decision digests. Encoder V2 also includes canonical certificate bytes. Both validate the full confirmed fence first. Neither permits deleting the body in place. [Ledger selection](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/state_commitment.rs#L1800-L1842), [fence encoding](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/types/src/fastpay_recovery_types.rs#L1543-L1625)

After the switch the root binds two things at each confirmed lock: the compact decision and the complete canonical certificate. Check the signatures against the original committee and recovery window when admitting or reconstructing the payment. Sort votes by validator ID and reject duplicate IDs. A different signer set changes the body. Arrival order alone does not. The existing decision digest and the new tree value hash have different encodings; verify both. [Payment digest](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L669-L717), [envelope](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/types/src/fastpay_recovery_types.rs#L1322-L1362)

Under SHA3-384 collision resistance, two validators accepting the same root and lock must accept the same canonical certificate. A node that loses the bytes cannot answer the lookup. The [commitment format](#commitment-format) specifies the keys, bytes and hashing rule.

### R6. An ordinary block pays only for the FastPay records it touches (not built)

Proposal, vote, replay, commit and post-commit status all use point lookups. Index unresolved reveals by lock and by input version so finding a conflict does not open unrelated certificates. Authenticate the indexes at the same state version and verify completeness on rebuild. The validator maintains the spent-version guard, digest lookup, count and direct-anchor references as certified payments change. Pending work remains under the existing admission policy and is not part of the certified count. Unchanged branches of the tree supply cached hashes. The RPC sidecar, a local file used to share a view between processes, need only identify the certified generation.

This rule covers copying and hashing in memory as well as storage I/O. A committee rotation checks the invariants established at insertion. It cannot rescan confirmed payments. Full enumeration is reserved for the one-time migration, explicit audits and checkpoint transfer. Other parts of the present ledger can still grow. [Current proposal scan](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/block_replay_wallet.rs#L2894-L2923), [sidecar publication](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/storage_commit.rs#L2824-L2834)

### R7. Governance switches the present chain at one height H (not built)

| Stage | Rule |
|---|---|
| Prepare | Ship a release that recognizes the schedule and can stop before it signs an unsupported format. A binary predating the amendment may reject the schedule itself. Retire those signers before ratification. [Unknown amendment handling](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/execution_actions.rs#L2554-L2563) |
| Rehearse and ratify | Rehearse the migration on a signed archive and all supported checkpoint paths. Measure peak disk, RAM, time to stage, final catch-up and restart on validator-class hardware. Set the catch-up budget against the chain’s signing deadline before the trial. Schedule one strictly future H only if the trial fits and independent rebuilds agree. No budget or H has been selected. |
| Through H−1 | Historical storage, wire and root encoders stay in effect. A validator may build a shadow generation from a verified parent and follow its certified descendants. Bind staged progress to height, block hash, old root and format. Discard it on mismatch. The shadow cannot supply consensus reads or signatures. A pre-H checkpoint uses its historical decoder and embedded bodies. |
| Derive H | Logically transform exactly the certified H−1 parent. Walk fences in raw lock-ID order. Verify certificates and both digests, preserve reveals, reject duplicate locks or spent versions and derive the index rows. A verified shadow plus the final committed changes must equal a cold full conversion. Apply H’s pre-state effects and ordered transactions only after deriving that parent. Reconcile local pending payments separately. |
| Commit H | Publish the generation and H’s certified tip atomically. A restart opens either H−1 or the complete H generation. An older schedule-aware build retains H−1 and refuses to propose, sign or apply H. No legacy root fallback is valid from H onward. [Existing replay check](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/block_replay_wallet.rs#L2504-L2512) |

**If a validator is late or finds a bad body**, it withholds its vote and resumes from verified state. Without an upgraded quorum the chain waits at H−1. Local elapsed time never selects a root or authorizes an alternative H. After H is certified, a recovering validator must verify that certified transition. It cannot roll the chain back to the old format.

### R8. Start the new chain with keyed records (not built)

The new chain takes the same fence, certificate and spent-version keys directly into its state tree from genesis. It inherits the atomicity, recovery, commitment and cost rules above. It has no H−1 ledger to convert. Either proposed spending policy can use this layout. Early spending would also need a tested handoff when committee membership changes. [Current committee checks](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/node/src/consensus_artifacts.rs#L3550-L3623)

## Size and time

| Kind | Evidence and boundary |
|---|---|
| Measured on the archive | At height 2,259 the compact ledger was 47,262,406 bytes. Its fence array was 41,502,134 bytes (87.812%). All 777 payments were direct confirmations. In Python compact JSON, the 777 objects alone used 41,501,356 bytes, or 53,412 each on average. Their certificate values totalled 40,848,757 bytes. [Field measurements](https://github.com/postfiatorg/postfiatl1v2/tree/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204) |
| Measured in replay | Across two one-core runs, median whole-state work was 20.155 / 21.353 ms at heights 100–150 and 584.007 / 580.430 ms in the last 50. Each sample sums one root plus decode, encode and scratch durable write of four records. Those four writes sync separately. The reported 1–14 ms execution cohorts mix different transaction types. [Replay data](https://github.com/postfiatorg/postfiatl1v2/tree/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204) |
| Measured in a separate candidate | Five paired offline trials at block 2,259 gave voter medians of 6.753 s baseline and 2.779 s candidate. Proposer medians were 7.207 s and 2.811 s. The candidate still made one pass over 777 rows. The interval excludes network transport and signature generation. [PR #540 samples and method](https://github.com/postfiatorg/postfiatl1v2/tree/d809972f8090c64c795eaf6d64d0ccc0cb72442d/benchmarks/ledger-once) |
| Projected from the sample | Remove the certificate value and 15 field-framing bytes per object. The Python re-encoding starts 96 bytes above the Rust ledger measurement. Subtracting 40,848,757 + 777 × 15 from its 47,262,502 gives 6,402,090 bytes. The remaining 640,944 fence-object bytes divided by 777 give 824.90 bytes. Under 1 KB is a sample-average target. Input and successor lists grow with the payment. Certificate storage, indexes and historical evidence still take disk. This subtraction estimates neither total disk savings nor elapsed time. [Size calculation inputs](https://github.com/postfiatorg/postfiatl1v2/blob/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204/fence-certificate-sizes.txt) |
| Projected retention cost | At the sampled mean, 65,536 **confirmed** locks would hold about 3.45 GB of certificate values alone. Cancelled locks have no body. This is an extrapolation for the keyed store. The old ledger’s 256 MiB limits make it unsuitable as a migration-time forecast. Database overhead, historical blocks and checkpoint copies are extra. [Storage limit](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/storage/src/transactional.rs#L68), [file-size check](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/storage/src/lib.rs#L129-L136) |
| Measured in a prototype | At 21M entries, 30 synthetic blocks of 1,000 changes took 96.73 ms median, 126.63 ms p95 and 135.35 ms max with cold value pages. The target was 250 ms for storage alone. Synthetic fences were 840 bytes. Actual certificate JSON in the archive reached 76,363 bytes. Test the full size distribution, including the largest valid envelope. The clock covers authenticated reads through fsync. A production FastPay block still needs measurement. [Raw state-speed results](https://github.com/postfiatorg/postfiatl1v2/tree/dba18ff95da2ca30bcb2b9c2323330e57c0074a8/benchmarks/state-speed/results) |

## Acceptance tests (not built)

Run these on the candidate before ratification. The owner-replay test at `crates/execution/src/fastpay_recovery_v2_tests.rs:652` and the storage tests at `crates/storage/src/transactional.rs:5317,5945` provide starting fixtures.

1. **Decision and readers (R1–R3).** Compare direct and ordered transfer and unwrap, v1 and v2, against the baseline. Check effect, balances, successor versions, receipts, both certificate selectors, full status and signed digests. Retry in the same block and after the output has moved. A second signer cannot replay another owner’s confirmed decision under v2. On cancellation, only the current successor owner qualifies.
2. **Atomicity (R2–R3).** Interrupt each write, reopen and retry. A stale writer, competing proposal or alternate quorum subset must never replace a decided body. Remove a certified body while leaving a valid journal copy. The read must fail. Test a certified block omitting a speculative effect and check rollback.
3. **Fresh restore (R3–R5).** Put a direct confirmation and both ordered recovery versions before the checkpoint. Remove the source database and prefix blocks. Import on an empty validator and compare bodies, signed status, fees, late-owner decisions and root with full replay. Repeat from a pre-H checkpoint across H. Missing, duplicate, extra, substituted or damaged records must leave the old generation usable.
4. **Root agreement (R5, R8).** Compare two encoders and an independent full-tree rebuild from empty state through a cancellation, transfer, unwrap and shared path prefix. Shuffle votes, then change a signature, signer set, lock or decision. Only the shuffle can preserve both validation and the original root. A body changed on disk must fail its original path proof.
5. **History and cutover (R7).** Run baseline and candidate release binaries on separate copies of the signed archive with `scripts/release-replay-check`. Compare every height’s canonical ledger and root preimages, roots, block and witness bytes, receipt bytes and IDs. Use identical schedule-aware governance inputs for the extension through H−1. Include legacy root handling at heights 66–68 and receipt-ID handling at 377. Exercise H−1, H and H+1, an empty activation block, mixed builds, interruption and both snapshot import modes. Compare cold conversion with a shadow caught up from an earlier parent. A stale shadow must never win. Require the same new root on upgraded nodes and no signature or state advance on the old build. Save the exit codes, verified heights, tip hashes and per-height comparisons. [Earlier archive comparison for PR #540](https://github.com/postfiatorg/postfiatl1v2/blob/d809972f8090c64c795eaf6d64d0ccc0cb72442d/benchmarks/ledger-once/README.md)

### Growth test (R6, R8)

Seed **1,000, 10,000 and 100,000** unrelated fences with realistic certificate bodies. At each size, exercise the same signed proposer and voter paths, cold and warm, through durable commit and status. Count logical reads and writes, bytes copied, decoded, hashed and serialized, path nodes, and full scans. Check the resulting root by full rebuild outside the timer. Logical payload work must be invariant for a fixed payment. Tree shape and elapsed time can vary within the path bound.

| Workload at each size | Pass condition |
|---|---|
| Block with no FastPay work | Zero fence or certificate row reads and writes. Zero historical scans. |
| One new one-input confirmation | Identical logical fence/body counts and payload bytes at all sizes. Exactly one new fence and one new certificate per accepted commit. Zero unrelated fence/body accesses. At most 384 path levels per touched key. |
| Late owner replay | Point lookup of the decided lock and original body. Same answer and logical row budget at all sizes, with no new fence or body. |

At **65,536** terminal locks the present chain refuses another new fence. Compaction and checkpoint pruning do not reset this lifetime count. Use the production path at admitted sizes and the same keyed execution/storage path in a synthetic high-capacity fixture at 100,000. Test the real cap separately. The larger fixture cannot qualify a change to admission policy. [Capacity check](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/execution/src/owned_transfer_recovery.rs#L719-L724), [limit](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/types/src/fastpay_recovery_types.rs#L51)

**Before activation**, publish actual fence sizes (median, p95 and maximum) for one-input and maximum-input payments. Report total ledger, certificate, index and snapshot bytes. Measure migration time, peak RAM and disk, restart and fresh restore. Report repetitions and cold/warm proposer and voter times (median, p95 and maximum) on matched hardware and workloads. Keep network finality separate. No production speedup for this layout has been measured.

## Commitment format

**Proposed bytes for R5 (not built).**

The following layout concerns finalized state. A signed block always carries its original witness bytes.

| Logical key | Consensus value |
|---|---|
| `fastpay_fence/` + lock ID | Historical V1 field encoding in `crates/types/src/fastpay_recovery_types.rs:1582–1619`, including its domain tag. Use the R1 validator before encoding. |
| `fastpay_certificate/` + lock ID | Complete canonical envelope from `crates/types/src/fastpay_recovery_types.rs:1322–1362` after sorting votes. Validate fixed schema fields before encoding (`crates/types/src/fastpay_recovery_types.rs:928–935`). The decision digest uses the existing payment digest function. The Merkle value hash below uses the envelope. |
| `fastpay_reveal/` + lock ID + certificate digest | Existing V1 reveal metadata bytes (`crates/types/src/fastpay_recovery_types.rs:1461–1474`). Before confirmation, append byte 1 and the canonical envelope. When that digest is selected for confirmation, atomically rewrite the value to the same metadata followed by byte 0; the body then resolves only through `fastpay_certificate/` for that lock. Unselected reveals retain tag 1 under the existing recovery semantics. Cancellation creates no certified body and does not permit a tag-0 reveal. This gives incremental execution and full rebuild one encoding while preserving distinct v1 reveals (`crates/execution/src/owned_transfer_recovery.rs:867–885`). |
| `fastpay_spent/` + framed input ID + prior version | Lock ID that decided the input. Reinsertion for another lock fails. The used version stays in this index after subsequent payments. |
| `fastpay_digest/` + certificate digest | Confirmed lock ID, checked against its fence on retrieval. |
| `fastpay_count` | Number of terminal fences as u64. Omit this leaf when zero. |

Prefixes are literal ASCII. Lock IDs and digests in keys or index values are 48 raw bytes decoded from lowercase hex. Every integer and byte-string length outside a cited historical encoder is exactly eight bytes of canonical unsigned big-endian (`u64be`); values outside 0 through 2^64−1 are invalid. A framed input ID is `u64be(len(utf8)) || utf8`, with the length counted in bytes and no alternate representation. Local tree caches, storage integrity tags and checkpoint-derived anchor-height bounds do not enter the tree. Anchor bounds must come from certified block or checkpoint evidence.

Write `H(x)` for SHA3-384 of the exact byte string, producing 48 bytes. Each domain tag below is exactly one byte; concatenation adds no implicit length or framing. For a key K and value V, compute `path = H(0x03 || K)`, `value_hash = H(0x02 || V)` and `leaf = H(0x00 || path || value_hash)`. Partition the leaves by successive path bits, most significant first, with 0 on the left. An empty partition returns 48 zero bytes. A partition with one leaf returns its leaf hash immediately. With two or more leaves, return `H(0x01 || left_root || right_root)`, even when one side is empty. Distinct keys on the same 384-bit path invalidate the update. Check any cached sibling hash against the parent commitment. [Binary reference fold](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95da2ca30bcb2b9c2323330e57c0074a8/benchmarks/state-speed/src/bin/tree.rs#L103-L178)

As an encoding check, take a cancelled ordered transfer with the V1 schema, epoch 1, registry root consisting of 48 bytes of 0x22, and lock ID consisting of 48 bytes of 0x11. It advances the single input `coin` from 7 to 8 at height 100. The fence value occupies 364 bytes. Its **individual leaf** is `0388e36afbef8d09f8c7be64b40ff7fae4df7d1c114a1f3d65d078ac05c459cd8d2e1bfe9271c28c8fb9e7733771151c`. A populated state also includes the spent guard and count. This fixture checks encoding only.

To reproduce that leaf with Python’s standard library:

```python
from hashlib import sha3_384

def u64(n):
    return n.to_bytes(8, "big")

def text(s):
    raw = s.encode("utf-8")
    return u64(len(raw)) + raw

def tagged(tag, data):
    return sha3_384(bytes([tag]) + data).digest()

key = b"fastpay_fence/" + bytes.fromhex("11" * 48)
value = (b"postfiat.fastpay.version-fence.state.v1\0"
         + text("postfiat-fastpay-version-fence-v1")
         + bytes([1, 2]) + u64(1) + text("22" * 48) + text("11" * 48)
         + u64(1) + text("coin") + u64(7) + bytes([2]) + u64(100)
         + u64(1) + text("coin") + u64(8))
print(len(value), tagged(0, tagged(3, key) + tagged(2, value)).hex())
```

On the present chain, use the existing replicated-state-v2 outer frame (`crates/node/src/state_commitment.rs:68–106`). From H, emit the FastPay presence flag even for an empty subtree, followed by the original policy and committee encodings. In place of the old sorted reveal and fence lists, call the existing string encoder (line 5129) with label `ledger.fastpay_storage_root.v1` and the 96 lowercase hex digits of the subtree root. Resume with the next original ledger field. Activation requires the existing v2 and FastLane commitment frames to be active. New-chain genesis commits these keys directly in its global state tree.

## Reader inventory

| Current reader on public/main at cd480946c | Required source or behavior after activation |
|---|---|
| Late decision. `crates/execution/src/owned_transfer_recovery.rs:904–909,1132–1162,1404–1429` | V1 returns the existing decision. V2 checks the request signature and compares the signer to the original transfer or unwrap owner from the certified body. There is no upper replay height here. For cancellation, check ownership of every current successor version. |
| Fence shape, root and committee install. `crates/types/src/fastpay_recovery_types.rs:1543–1581,1603–1625,1634–1659`, `crates/node/src/state_commitment.rs:1800–1842`, `crates/execution/src/owned_transfer_recovery.rs:1752–1764` | Split compact shape from witness validation. Use R5 at commit. Maintain the validated invariants on insertion so a later committee install can check a committed summary without reading past bodies. |
| Certificate and recovery-status RPCs. `crates/node/src/fastpay_recovery_node.rs:3085–3127,3130–3153`, `crates/rpc_sdk/src/response_validation.rs:6603–6612` | Answer both certificate selectors. Rejoin the full fence for existing status clients. The status view may include pending work. Reveal and journal lookups still serve pending evidence. They cannot repair a broken certified lookup. |
| Signed status, apply acknowledgement and retry. `crates/node/src/fastpay_recovery_node.rs:2054–2086,2518–2554,2570–2585,3208–3260,3355–3369`, `crates/rpc_sdk/src/main.rs:1997–2025,2057–2095` | Preserve the V1 terminal digest and original signing bytes. For certified status, use ordered decision height or certified direct-anchor evidence, including the checkpoint upper bound. A local pending certificate alone cannot establish either. |
| Proposal, dependency replay and reconciliation. `crates/node/src/block_replay_wallet.rs:2707–2729,2768–2809,2876–2923,2936–2988,3014–3063,3074–3108` | Verify the supplied full witness and recomputed effect. Compare compact fields and canonical body identity to the local record. Build new proposals from bounded pending effects. Apply the same rules to both transactional and legacy-file source data. |
| Local apply, cache and inverse journal. `crates/node/src/fastpay_recovery_node.rs:251–298,335–345,531–540,1332–1345,1690–1734,1791–1832,1881–1918,2617–2629,2749–2793,2936,3050` | Use keyed certified status for membership, sequence and cleanup. The journal supplies its own body for recovery windows and rollback. Publish a tip-bound sidecar reference. Reopening the cache must not materialize certified history. |
| Block fees, history, signatures and transport. `crates/node/src/block_finality.rs:978,1041`, `crates/node/src/consensus_artifacts.rs:324,479,630`, `crates/node/src/transport_protocol.rs:1917` | These read full **block** effects. Keep that evidence in the signed format. Preserve the original wire bytes even when historical votes arrived out of order. |
| Checkpoint writer and anchor writer. `crates/node/src/history.rs:929,1552,1861–1898,1911–1940`, `crates/storage/src/transactional/fastpay_index.rs:91–134,169–213` | Open the certified view at the checkpoint height. Export its compact fences and all confirmed bodies. Derive direct anchor references from that same view. |
| Snapshot export/import and retained-base initialization. `crates/node/src/lifecycle_queries.rs:128–149`, `crates/node/src/batch_snapshot.rs:3630–3634,4017–4026,4051–4071,4105`, `crates/node/src/storage_migration.rs:324–337`, `crates/storage/src/transactional.rs:902–937` | Add the R4 records to the signed snapshot inventory. Both full-history and checkpoint imports populate the store. Preserve lock and speculative safety files. |
| Pruning, authenticated lookup, integrity and commit retry. `crates/storage/src/transactional.rs:1120–1151,2086–2137,2342–2365,2534–2608,3552–3565,3726–3744,3894–3914` | Prune rebuilds derived anchor and order indexes from the checkpoint and suffix. Keep the authoritative certificate table outside the indexes cleared by prune. Validate matching lock, digest, height and body when checking integrity or replaying a committed write. |
