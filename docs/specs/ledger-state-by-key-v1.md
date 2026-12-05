# New-chain ledger state: commitment, validator cost and finality

**Proceed with commitment vectors. Hold the validator port and genesis.** The proposed unit of state is one canonical key/value entry. A wallet should be able to prove a balance against the root signed by validators. An ordered block should update only the entries it touches. Produce independent root, proof and snapshot vectors for each candidate hash, raw SHA3-384 and raw SHA-384. Select a primitive only after measuring maximum-depth verification in SP1, the system that proves execution of the verifier.

The isolated prototype demonstrates the tree. Its best median for 1,000 updates at 11 million entries was 1,864.79 ms from first read to durable commit. The proposed budget is 250 ms. Changing the live node to read and commit keyed state requires a passing storage candidate and an agreed rule for the cases below.

A payment receipt and a state proof answer different questions. The proof shows what an ordered block contains. FastPay is the path for owned-object payments. Its acknowledgement promises that the recipient can spend an output before a block records the payment. A chain that offers that promise must preserve it across a full block, a crash and a change of validators. A new genesis must also preserve authorization to spend the claims it imports. Neither a matching tree root nor a text review establishes those properties.

| Reader | Decision material |
|---|---|
| Storage owner and founder | [Measured cost and qualification machine](#storage-result-and-next-experiment) |
| Wallet, proof and state implementers | [Wire format](#commitment-and-state-model) and [bare and wrapped vectors](#two-reproducible-fixtures) |
| Validator and migration owners | [Three block-boundary cases](#three-block-boundary-cases) and [numbered acceptance cases](#numbered-rules-and-acceptance-cases) |
| Consensus owner | [Decisions, affected rules and current source lines](#for-the-consensus-owner-domagoj) |

## Storage result and next experiment

The existing node spends more time even on unchanged state as its ledger grows. In PR #506’s 2,259-block archive, the median sum of four-record decode, root, encode and write rose from 20.155 ms to 584.007 ms. Fences, records that prevent a decided payment’s input versions being used again, occupied 41,502,134 of 47,262,406 ledger JSON bytes (87.8%). A keyed tree replaces that whole-ledger work with updates along touched paths. Its separate problem is getting those writes durably onto disk. [Source measurements](https://github.com/postfiatorg/postfiatl1v2/tree/d5d400b3e9f41e45bb32b09b448c563d4a3a278c/benchmarks/ledger-growth-profile-20261204)

**The prototype misses both proposed latency budgets.** The founder’s starting targets are 250 ms for 1,000 updates (N1) and 20 ms for ten (N2). The table shows median milliseconds for 1,000 updates. “Block” sums the timed phases within each sample, as in the original experiment. The revised read-to-durable timer also includes the time between phases, from first read through commit return. For each sample in the last column, add the block time to its own separate prune time, then take the median of those sums. The first row has no separate prune.

| Configuration | Original block | Revised block | Revised read through durable commit | Block / 250 ms, original → revised | Paired block + prune, original → revised |
|---|---:|---:|---:|---:|---:|
| Prune in block | 2,775.70 | 2,696.68 | 2,697.63 | 11.10× → 10.79× | 2,775.70 → 2,696.68 |
| Retain 1,024, warm | 2,032.44 | 1,864.42 | 1,864.79 | 8.13× → 7.46× | 4,534.27 → 4,214.58 |
| Retain 1,024, OS eviction hint | 4,451.75 | 4,791.32 | 4,792.18 | 17.81× → 19.17× | 8,568.49 → 9,618.12 |

The revision removes tree-row integrity tags, authenticates child preimages and groups synchronous reads by depth in redb, the embedded transactional database. Values keep their integrity tags. The warm result improved; the cold-hint result worsened. In the in-block configuration durable commit alone took 1,580.97 ms, over six entire budgets. Eliminating the 98.55 ms tree construction phase would still leave it far outside the target. The revised ten-update read-to-durable medians were 65.15, 36.83 and 145.90 ms in table order: 3.26×, 1.84× and 7.29× the 20 ms target.

Both experiments used the shared 32-thread AMD EPYC host, attached ext4 disk, 1 GiB database cache, immediate two-phase commits and 30 samples per group. The 1,080 revised samples cover the same 36 groups as the original. The 11M file grew from 32.91 to 33.02 decimal GB. At 11M, 400 mixed proofs averaged 1,236 bytes; reconstructing a root from previously computed key/value and sibling hashes took a median 24.3 µs. Neither strict proof verification nor full validator execution ran. [All size groups and measurement boundaries](../../benchmarks/ledger-state-by-key-v1/README.md#measured-workload-and-results)

Next measure on **dedicated 4 vCPU, 8 GB RAM and 200 GB local NVMe**, at about 21M real entries. Count flushes, physical bytes per logical update and cache misses while the pruner competes with block, payload and receipt writes. Time admission through durable commit. Compare coalesced writes, bounded reclamation and, if necessary, a WAL/LSM engine one change at a time. Preserve roots and durability. Sign the service, tail, backlog and recovery limits before timing. If no candidate passes, qualify a new founder-approved cap or machine, or stop the port.

### Why use a keyed tree?

The flat commitment is simple to audit: enumerate and encode every entry. Its block cost grows even when the block leaves almost everything unchanged. A point store can avoid rewriting unchanged values, but needs a separate authenticated structure to prove what belongs to a particular signed root. The sparse tree supplies membership and absence proofs and limits updates to touched paths. It does not prove which live offer has the best price; a validator maintains the ordered index for that purpose (ordered offers, rule 2).

The tree commits to a logical set. Grouping four levels per database row and choosing between copy-on-write redb and a write-ahead-log or log-structured engine are physical choices. Only the stated tree configurations and flat scan have been timed. A candidate engine has to reproduce the same roots, crash boundary and pruning behavior.

### Which budget does the next run test?

The 250 ms allocation, 60 decimal GB state allowance and 4-vCPU, 8 GB, 200 GB validator are proposed service and affordability constraints. The founder and engineering owners must approve them before qualification. Repeat the nominal 11M case as a controlled comparison. The service test then uses the actual inventory: ten million fences with one fenced-input guard each, plus a million accounts, already produce about 21M entries. At the 11M file’s observed bytes per nominal entry, linear scaling gives roughly **63 GB** (33.02 × 21/11), above the 60 GB allowance. Record sizes, stale versions and freed pages can change that ratio. The 21M measurement decides whether state fits in 60 GB while leaving room for history, recovery and snapshots.

The [15 prototype tests](../../crates/state_tree_prototype/src/tests.rs) passed under both candidate hashes. They exercise membership, absence, stale values with valid tags, misplaced leaves, missing children and normal reopen. The test root is local; a node must independently authenticate the header and establish that the retirement list cannot delete live history. A normal reopen does not test process-kill recovery.

## Three block-boundary cases

### Computing the first ordinary block

The block id hashes the header’s state root. If the state of block h already contains id(h), the proposer needs the id before it can compute that root. The proposed one-block lag breaks the cycle. When computing block 1, commit its time and signing-roster reference with its id absent. Compute the root, wrap it, then derive id(1). When block 2 presents an authenticated parent link to block 1, fill id(1) in the new state. Never patch the already signed block. The owner may instead select bounded, authenticated historical-header witnesses. [Header id preimage](https://github.com/postfiatorg/postfiatl1v2/blob/bdf79d75d/crates/ordering_fast/src/consensus_v2.rs#L343)

### A full block after an acknowledgement

Suppose a quorum acknowledges payment P. Its recipient spends the output in child C. A proposed block omits P; another transaction X would conflict with C. Today an honest signer that acknowledged P refuses to vote for any block omitting P. The replay code relies on that veto when it discards speculative effects. With legal deferral the same signer can acknowledge P and then vote for a full block that omits it. Both signatures can be genuine. The block’s certificate cannot cancel P or C. [Existing omission veto and rollback](https://github.com/postfiatorg/postfiatl1v2/blob/bdf79d75d/crates/node/src/block_replay_wallet.rs#L3016)

| Candidate | What a signer does with the full block | What survives restart |
|---|---|---|
| Mandatory inclusion | Veto omission once P’s reserved slot is due. Before acknowledgement, prove the dependency-closed set fits with compulsory work and that earlier votes or prepare locks cannot certify a conflicting proposal. | Recover the same inclusion duty, dependency order and votes. A delayed certificate cannot erase them. |
| Bounded deferral | A certified queue assigns distinct, bounded service slots. Sign an intervening omission only while evidence, conflicts and capacity remain protected. Execute just the effects the certified block names. | Rebuild the spendable overlay for P and C, reject X, and retain their reserved slots. Only verified terminal evidence releases the duty. |

A reservation in an earlier certified block is one concrete construction. Bind (height, slot) to the operation, dependency closure and evidence digest. Atomically debit a common multidimensional capacity ledger and reserve all conflicting objects, including absent output ids. The extra ordered round may defeat the product’s latency promise. A separate admission certificate would need equivalent agreement, transport, availability and safety against votes already in flight. Until the consensus owner proves one choice, launch would require explicit approval for ordered-only payments or postponement.

### Restoring a checkpoint at a validator change

Suppose six validators form the signing roster at height h. They certify a governance block that leaves five validators active after execution. Verifying the certificate against those five can reject the valid checkpoint. Recompute the signed header id against the operator’s (height,id) pin and authenticate the exact ordered roster that signed h, including its keys and quorum inputs. Derive the next signing roster separately. If a certificate meets both rosters, it passes only because it satisfies the actual signing roster. The consensus owner must settle whether a late historical attendance vote uses that same roster. [Governance transition](https://github.com/postfiatorg/postfiatl1v2/blob/bdf79d75d/crates/node/src/governance.rs#L2823)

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

The database may group four binary levels into one physical row. A branch then contains up to sixteen typed children and represents at least two entries. Within the row, perform **four** pairwise folding rounds (16 → 8 → 4 → 2 → 1) using the same lifting behavior: two empty sides yield empty; one leaf and one empty side preserve the lone leaf; otherwise hash the pair. Physical grouping and version addresses do not change the bare root.

For example, put one leaf A in nibble slot 0 and leaf B in slot 8, with all other slots empty. The first three folding rounds lift A and B through empty siblings. The fourth produces `H(0x01 || A || B)`. Remove B and A lifts unchanged all the way to the root. A branch beside an empty sibling still hashes that ordered pair; only a singleton **leaf** lifts. [Prototype fold](../../crates/state_tree_prototype/src/lib.rs)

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

### Two reproducible fixtures

Fixture A has raw key `000101020304` (test namespace 1 and a four-byte id) and value `010000000000000007` (version 1 and the u64 value 7). Fixture B adds key `000101020321` and value `010000000000000008`. Wrap each root using UTF-8 chain id `x`, 48 zero bytes for the fixture genesis and protocol version 1.

A bitwise set recursion using Python hashlib and a separate PyCryptodome implementation that joined the first differing bits and folded the shared prefix produced identical outputs. The two-leaf case exercises the ordered inner hash as well as empty-sibling folds. Both hash families still require full-depth vectors and SP1 guest measurements.

```text
SHA3-384 · 1 entry
bare    37c37e7128fb86c4afecf8f8ec6a4639fe910f3c5e93bb9f1047b3f9cf3991b75172f463789f44f73fd72bc5083e2bbf
wrapped 64cf6f53e073ed4353a603226b4578885c0089eb69134e3813e2f1d3bb6acbd2343b435084fab7b13f43a97d0ccf6b17

SHA3-384 · 2 entries · first differing bit 1
bare    1ac10afc38777306d0eab387665c7723e1663a7a0ee2e2ac73e96d59b27ec9d7538f7e98ca5eb61a7264e372d70ff2b1
wrapped a3d8252c89c36dd0259143fafe67318f4c0a865d83a2d43ae7e10b1e043e3c67a22ef4673ac8523f9ac64f0c5dc1332f

SHA-384 · 1 entry
bare    29266a195a8c72707f71433159106492c335c7d1ffb9c3ccfb8ebaddc7aea06c6358401015fe874569cec06ad73c9a63
wrapped 23a5554e84bb5d7b56502fdc23550e86a74f330f536a7d08051e77fc2b03b425a87d6d0f301f53ce081a1b18b4bd9e24

SHA-384 · 2 entries · first differing bit 3
bare    cf92b976392a0c9703cb583c928f29e53cc3024ce3ddc7108948dcfcc7567694dd3af582ff8c68a62ff4402ebffd5f0f
wrapped ad1633149bde6ad994e83643664692545b0484f28b32f5d972604b1f8936c42543c5a29c6114d5db80223ba1e85870e5
```

## Numbered rules and acceptance cases

The vector suite implements **R4–R6, R8–R10, R17 and R33** under each hash independently. The other rules govern the proposed node, migration and qualification. Linked rule names open source fixtures for the more involved checks. The [node inventory](ledger-state-by-key-v1-sources.md) is pinned to `bdf79d75d`.

In the table, F is the old chain’s certified freeze height and G the height of the new genesis. A quorum certificate (QC) authenticates a message under a particular roster. A prepare lock restricts a signer’s subsequent votes even while an earlier QC is in flight. A reveal supplies signed FastPay recovery evidence. A detached proof is supplied after anchoring and binds the earlier receipt to the certified block. Each settlement subsystem, such as a bridge or private pool, is called a lane. Its fence records a decision and prevents reuse of input versions. NAV is net asset value. Orchard and the post-quantum (PQ) pool are separate private-payment systems.

### R1–R10 · State representation and execution

| Rule | Requirement | Observable check |
|---|---|---|
| R1. Bounded work | For r semantic reads (including scan candidates), k changed entries (including system writes), and maximum nibble depth D ≤ 96, logical path work is O((r+k+1)(D+1)). Count a shared prefix once per batch. | Instrument reads, authentication, construction and hashing for random keys and keys sharing 383 bits; observed logical positions remain within the stated bound. |
| [R2. Ordered offers](ledger-state-by-key-v1-sources.md#r2) | Order each directed asset pair by exact residual-price ratio using `u128` cross-products, then creation height, owner sequence and offer ID; cleanup removes only a bounded expired prefix. | Tie, repricing, exhaustion, repeated-cleanup and failed-taker fixtures preserve deterministic order, refund escrow once and never leave a crossed residual offer. |
| R3. Staged roots | Key staged execution by domain, version, exact parent ID/root, height and a digest covering state-affecting fields, clock, payload, evidence and rules; revalidate reused writes. | Five proposals against a four-entry cache, a clock change and restart between vote and commit cause every mismatched stage to be recomputed. |
| R4. Bare root | Compute the bare root solely as `T(all entries,0)`; physical versions, insertion order, block grouping and database layout never enter commitment preimages. | Independent recursive and incremental implementations match after empty, singleton, split, collapse, deletion and reordered-history fixtures. |
| R5. Absent deletes | Treat deletion of an absent key as a no-op; deleting a present key removes only that leaf and canonically collapses the path. | Insert-then-delete matches the never-inserted root; deleting the final key produces exactly 48 zero bytes. |
| R6. Value encoding | Accept a typed value only when canonical decoding followed by re-encoding reproduces the identical byte sequence. | Wrong versions, overlong integers, invalid optional or enum tags, padding and trailing bytes are rejected before commitment. |
| [R7. Lossless export](ledger-state-by-key-v1-sources.md#r7) | Make destination keys injective and audit source object-ID uniqueness across all creators; preserve ownership, balances, sequences, ordering, evidence digests and replay facts. | Framing collisions, duplicate creators, changed owners or lost versions stop migration unless an explicitly approved lossless transformation accounts for them. |
| R8. Zero values | Apply deletion only through each namespace’s explicit deletion rule; present zero values retain all nonbalance semantics. | A zero-balance account still rejects a repeated sequence, and a zero-balance trustline retains authorization and limits after restart and snapshot import. |
| R9. Hash framing | Hash only the specified tagged preimages with the selected raw 48-byte hash; leaf and inner preimages are exactly 97 bytes. | Two independent implementations publish matching preimages and digests; substituting a domain-adding crypto helper changes the fixture digest and fails verification. |
| R10. Signed header | Put the wrapped root in the signed header as 96 lowercase hexadecimal characters, and bind votes to the resulting header ID. | Changing only the tree root changes the header ID; signatures over the original header do not verify against the modified block. |

### R11–R18 · Accounting, storage and proofs

| Rule | Requirement | Observable check |
|---|---|---|
| [R11. Supply](ledger-state-by-key-v1-sources.md#r11) | Use checked wide arithmetic for separate native, asset and family totals; count each eligible custody delta once, reject unknown or duplicate assets, and enforce asset/family caps. Native supply cannot mint. Finalized NAV supply cannot exceed circulating supply. Deduct independent pre-state and receipt burns. | From supply 100, a two-atom pre-state burn and one-atom failed-transaction fee produce 97; duplicate custody, unknown assets, overflow or result 98 is rejected. |
| R12. Replay guards | Perform bounded keyed replay lookups for fences, reveals, anchored effects, ordered batches, late votes, deposits, NFT serials, nullifiers and lane claims. | Replaying the same fixture against two database sizes performs the same semantic lookup count; only authenticated path work varies with tree depth. |
| R13. Atomic commit | Durably publish values, tree nodes, stale index, root, block, receipts, tip and verification metadata as one recoverable transaction. | Process termination at every write phase exposes either complete height `h` or complete `h−1`; no mixed state/history tip opens. |
| R14. Startup | Read finalized height, header and bare root together; recompute wrapper and parent-linked ID against the trusted pin, using the operator-trusted genesis file initially. | Any modified root, wrapper, height or verification marker fences signing; subsequent queried rows must authenticate under R23. |
| R15. Offline audit | Independently rebuild the bare root, supplies, counters, replay indexes and offer ordering from canonical entries rather than stored tree nodes. | An added or omitted row, modified counter, replay entry or offer position is reported with the inconsistent entry or derived index. |
| R16. Pruning | Prune only unreachable nodes outside retained heights; zero retention keeps exactly the live tree. | Complete traversal of every retained root yields identical reachable hashes before and after full or partial pruning. |
| R17. Proof decoder | Decode proofs with at most 384 root-to-terminal siblings; validate tags, exact length and divergent-leaf prefix before accepting absence. | Truncation, trailing bytes, excessive count, invalid tag, altered sibling, wrong terminal or frame above 18,531 bytes fails verification. |
| [R18. Consumer trust](ledger-state-by-key-v1-sources.md#r18) | Consumers verify chain ID, genesis hash, protocol version, namespace, key, value or absence, bare root, wrapper, accepted height and certificate under the historical roster. | Wrong-domain, stale-height, modified-value, wrong-roster and cross-namespace proofs fail even when their internal tree paths are otherwise valid. |

### R19–R26 · Limits, evidence and genesis

| Rule | Requirement | Observable check |
|---|---|---|
| [R19. Work meter](ledger-state-by-key-v1-sources.md#r19) | Canonicalize last-write-wins changes, removing unchanged puts and absent deletes; charge each unioned pre/post nibble-prefix once plus exact keyed put/delete bytes, while separately metering reads, candidates, signatures, certificates and wire bytes. Delete bytes = 1+4+key length; put bytes also include 4+value length. | Independent engines emit identical per-boundary charges; shared prefixes charge once, `{root, slot 8}` matches the insertion fixture, and execution aborts exactly one unit above each signed limit. |
| [R20. Recovery versions](ledger-state-by-key-v1-sources.md#r20) | Dispatch recovery by active version. V1 preserves certificate identity; V2 deduplicates `(lock, order digest)`, retains the first certificate digest and records conflicts. Preserve overlap edges, owner, expiry, versions and recovery conditions through their last reader. | Signer-subset changes, repeats, conflicting orders, changed owners, closed reveals, imports and checked `version+1` reproduce version-specific outcomes; only detached proofs add eventual anchor ID and height. Recheck every repeated certificate. Closed reveal edges survive while the old ledger would consult them; a different terminal lock cannot clear their count. |
| [R21. Record size](ledger-state-by-key-v1-sources.md#r21) | Cap values at 64 KiB while distinguishing import from admission limits; partition larger legal structures by stable ordinals, members, signers or `(route,id)`, preserving parent digests and counts. | Fixtures reconstruct exactly: 80/160-KiB input versions, 128 committee keys totaling 324 KiB, fifteen signatures totaling 69,405 bytes and 8,192 route nonce ids totaling 256 KiB; oversized newly admitted rows fail. |
| [R22. State pricing](ledger-state-by-key-v1-sources.md#r22) | Before genesis, sign usable state capacity, growth horizon, minimum exhaustion cost and affordable workload; price value growth, indexes and compulsory writes while reserving capacity for exits and cleanup. Include compulsory rows, permanent indexes and value growth. Reserve room for exits and cleanup at saturation. | The cheapest legal state-growth mix cannot exhaust disk below the signed floor, and a legitimate exit completes when ordinary admission has reached the cap. |
| R23. Authenticated reads | Pin tip, bare root and wrapped root in one transaction; authenticate every execution and RPC value or absence against that root rather than trusting row MACs. | Reopening after omission, insertion or restoration of an older valid-MAC row detects the mismatch, including during concurrent commit and pruning. |
| [R24. Snapshots](ledger-state-by-key-v1-sources.md#r24) | Export all 4,096 snapshot prefixes from one immutable view; enforce byte, row, chunk, temporary-disk and concurrency limits, verify digest-addressed chunks, rebuild in staging and publish atomically. Cap compressed/expanded bytes, rows, per-row size, staging disk and concurrent downloads. | Concurrent blocks, interrupted imports, unavailable chunks and singleton-as-subtree manifests never expose partial state; only a fully verified folded root becomes visible. |
| [R25. Genesis preimages](ledger-state-by-key-v1-sources.md#r25) | Build genesis from a closed source manifest and bare entry root without recursively including the resulting genesis hash; bind roster digests to version, epoch, ordered keys, algorithms and threshold inputs. | Independent nested-preimage recomputation matches; cross-domain roster replay and any attempt to edit previously signed source bytes fail verification. |
| [R26. Import audit](ledger-state-by-key-v1-sources.md#r26) | Independently replay pinned old genesis through freeze `F` using original registry lineage and complete certified bodies; separately enumerate and sort destination state, indexes, supplies, backing, allocations, custody and replay constraints. Reject pruned history, substituted source registry and missing PQ pages or wallet bodies. Include all custody, challenge bonds, holds, external remainders and both private reserves. | Removing a PQ page, substituting a registry, redirecting escrow ownership or omitting an off-ledger freeze obligation independently blocks publication; two audit implementations produce identical entries and receipt roots. |

### R27–R36 · Voting, admission and local integrity

| Rule | Requirement | Observable check |
|---|---|---|
| [R27. Certified replay](ledger-state-by-key-v1-sources.md#r27) | Replay from the pinned parent using a bounded self-contained bundle of canonical block, header, QC, timeout/prepare evidence, referenced certificates, transactions, FastPay effects and witnesses. | History-free and warm nodes produce identical roots and receipts; missing, duplicate, oversized, out-of-scope or wrong-domain references fail without repair from local files. |
| [R28. Voting parent](ledger-state-by-key-v1-sources.md#r28) | Enable voting only when the signer has the exact committed parent and verifies domain, version, activation schedule, full-verification marker, parent hash, finalized height, ordered tip and reconciled obligation journal. | A same-height wrong parent, stale ordered tip, missing marker or incomplete restart reconciliation leaves the signer observably fenced. A wrong parent at the right height fences signing. |
| [R29. Payment promise](ledger-state-by-key-v1-sources.md#r29) | Before acknowledgement, durably preserve the payment’s full evidence, spendable result, conflicts and dependency closure across omission, certification, restart, recovery and roster change; outstanding conflicting votes, locks or signatures block admission. | `P` and child `C` remain spendable through omissions and restart, conflicting work receives no signature, and only D2’s terminal proof releases the obligation. |
| [R30. Signing roster](ledger-state-by-key-v1-sources.md#r30) | Derive height `h`’s immutable ordered signing roster after due pre-execution activations and before governance execution; store its keys and quorum inputs independently of the post-block roster. | Six-to-five transitions, key rotation, checkpoints and late attendance authenticate under the historical roster; a QC valid only under the post-block roster fails. |
| [R31. Admission capacity](ledger-state-by-key-v1-sources.md#r31) | Reserve every resource dimension for the complete dependency closure and compulsory work across every permitted parent: rows, bytes, supplies, counters, clock, transitions, evidence, signatures and transport. | A closure exactly at every signed limit fits; 4,105-write and 262,720-write fixtures are fully counted, while one excess write or byte beyond the 4-MiB envelope is rejected before signing. |
| R32. Counters | Update global and per-owner counters atomically with the rows they count and reconstruct all counters during audit. | The final permitted creation uses constant semantic reads; the next fails without scanning, and a deliberately altered counter is identified by offline reconstruction. |
| R33. Key framing | Encode keys as a two-byte namespace followed by fixed raw identifiers or four-byte-length-prefixed variable components; allocate namespaces, address prefixes and native-asset sentinel before activation. | Components that collide under concatenation encode differently, while noncanonical textual hex, undeclared namespaces and ambiguous sentinels are rejected. |
| R34. Single writer | Give one daemon exclusive write ownership and serve concurrent RPC reads from pinned transactions within that process. | A reader observes one complete snapshot while the writer commits a voted stage, and the engine cache persists across block boundaries without a second writer. |
| R35. Historical proofs | Pin historical-proof watermark, root and traversal in one snapshot; atomically advance the watermark with the first destructive prune. Serve old values only from archived bytes or verified replay. Retire roots and advance the watermark atomically with the first damaging partial-prune deletion. | A pinned reader survives overwrite, partial prune and writer crash; retained paths verify, while unavailable historical bytes return an explicit hash-only response rather than fabricated data. |
| [R36. Tree-row integrity](ledger-state-by-key-v1-sources.md#r36) | From an authenticated root, derive every child kind and hash from tagged preimages; verify lifted-leaf prefixes and slots; reject empty/singleton branches, missing rows, future versions, excessive depth and parent disagreement. | Kind, slot, stale-row, missing-row, promotion, reopen and prune corruptions all fail; equal historical hashes alone never authorize row retirement. |

### R37–R44 · Clock, handoff, migration and qualification

| Rule | Requirement | Observable check |
|---|---|---|
| [R37. Clock and block id](ledger-state-by-key-v1-sources.md#r37) | Authenticate parent linkage, stage time and late votes before execution, enforce `G<v<h` and `h−v≤64`, retain referenced rosters, and store `(h,time,rosters,id absent)` until the next authenticated link supplies `id(h)`. Stage the exact time before execution. Apply future drift only to voters; authenticate v=h−1 from the parent link and check h−64 before eviction. | First-two-block fixtures for `G=0` and `G=F` accept `h−1` and `h−64`, reject `h−65` and duplicates, and reproduce the same root after restart and snapshot replay. |
| [R38. Crash-safe admission](ledger-state-by-key-v1-sources.md#r38) | Authenticate proposal ancestry and claims, reserve ancestors before children, check the complete conflict set, and durably journal decisions with vote and prepare locks before emitting acknowledgements or signatures. | Child-first admission with one slot, delayed certificates, output collisions, locked reproposals and crashes on either side of the journal barrier never release an incompatible signature. |
| [R39. Signer handoff](ledger-state-by-key-v1-sources.md#r39) | Fence all still-capable old signers and verify their continuity-linked inventories, including locks, unsent signatures and dependencies. Before voting, successors must durably adopt the sealed union or prove complete drain. Freeze requires a matching terminal receipt per item. Release minority records only on positive proof that confirmation is impossible and dependencies have cleared. | Give a disjoint successor committee inventories from every old signer except one. Handoff stops and the successors remain unable to vote. |
| [R40. Imported claims](ledger-state-by-key-v1-sources.md#r40) | Preserve each claim’s old domain, epoch/roster, signed bytes, true anchor and replay guards. Current V2 requires 0 < anchor ≤ observation. Require a typed import proof or authorized old-domain settlement. Rebuild the private pool, check spent serials and reserves, and assign every in-flight bridge claim to exactly one settlement domain. | After all old validators retire, spend or exit a backed imported claim exactly once. Reject the same receipt on another chain, an already spent note, or a cutoff exit assigned to two domains. |
| [R41. Height migration](ledger-state-by-key-v1-sources.md#r41) | Classify every deadline, duration, zero sentinel, local or foreign height, activation and signed record. With G=F, resume at F+1. With G=0, translate a live local deadline D to G+(D−F) and explicitly mark an already eligible claim. Keep signed bytes unchanged: old-domain verification plus one-time authorization, authorized reissue or old-chain settlement is required. | Freeze at F=100 with a local deadline of 105. It remains 105 under continuation and becomes 5 after reset. Zero meaning “never,” a foreign height of 105, and the exact signed permit bytes are unchanged in both imports. |
| [R42. Engine qualification](ledger-state-by-key-v1-sources.md#r42) | Qualify only an integrated 21M-row run on the signed 4-vCPU, 8-GB, 200-GB local-NVMe profile; publish throughput, delay, tails, duration, pruning, recovery and disk reserves beforehand. Require the proposed N1 and N2 medians both at nominal 11M and the actual 21M workload. | Both 1,000-update `≤250 ms` and ten-update `≤20 ms` medians pass with durability, evidence, history, pruning, restart and six/sixteen-validator loads; any omitted field or missed gate rejects the profile. |
| R43. Benchmark control | Publish builds, settings, units, nominal and actual cardinalities, raw samples, retention, proof scope, cache state and timed paths; use identical seeds, 30 samples per group and named ratio denominators. | Reports regenerate from raw rows; missing samples, changed operations, mismatched denominators or substitution of prototype flat-scan timing invalidates the qualification result. |
| [R44. Source coverage](ledger-state-by-key-v1-sources.md#r44) | Inventory every read, write, signed preimage and retention horizon for execution, admission, signing, replay and challenge paths; replace history dependencies with bounded authenticated inputs or explicitly authorized lane retirement. | With whole-state tables, caches, local history and undeclared signatures removed, every path either succeeds solely from inventoried evidence or fails closed; only an approved recovery projection may discard certificates. |

## For the consensus owner (Domagoj)

Domagoj owns consensus, vote formats and transport. Resolve D1/D5/D6 before the validator compatibility port, D2/D3/D4 before any pre-anchor promise, and D7/D8 before freezing genesis inputs. The founder and lane owners must also sign the storage and pricing profile, identity mapping, allocations, cutoff and abort policy. [Owner register](ledger-state-by-key-v1-sources.md#founder-and-lane-decisions)

**D1. Clock and block identity** (R3, R27, R37, R41). Will the protocol use R37’s one-block-lagged historical id, or bounded authenticated historical-header witnesses? Define genesis-parent mapping, height-one behavior for `G=0` and `G=F`, timestamp initialization, future-drift voting checks, activation handling, and timeout reproposal facts.
Source: `crates/ordering_fast/src/consensus_v2.rs:343–360`; `crates/node/src/block_finality.rs:4504–4518`; `crates/node/src/block_clock.rs:141–177,409–447,789`; `crates/node/src/consensus_v2_finality.rs:533`.

**D2. FastPay service protocol** (R19, R29, R31, R38). Will pre-anchor spendability use **mandatory inclusion**, where every voter knows the dependency-closed admitted set and omission is invalid, or **bounded deferral**, where a certified ordered queue reserves non-overlapping service slots and carries `P`, `C`, their ancestors, locks, and spendable overlay across omissions? Define evidence distribution, maximum delay or synchrony assumption, minority release, backpressure, and terminal proof.
Source: `crates/node/src/block_replay_wallet.rs:2816–2843,3016–3024,3042–3063`; `crates/execution/src/owned_transfer.rs:591–598`.

**D3. Cross-epoch authority and journal completeness** (R28, R29, R38, R39). Which signers may acknowledge FastPay and vote on conflicting ordered work across every epoch pair? For identical unit-weight sets, require `q_apply + q_vote > n + f`; for different weighted sets, prove honest overlap or require R39 drain/handoff. Choose all-signer sealed journals or a threshold-backed replicated backlog with a completeness proof, and define cutoff, predecessor seals, minority handling, and lost-journal restoration.
Source: `crates/node/src/consensus_v2_finality.rs:115–125`; `crates/node/src/block_replay_wallet.rs:3016–3063`; `crates/execution/src/owned_transfer_recovery.rs:1397–1416`.

**D4. Recovery projection** (R20, R29, R40, R44). Will the chain preserve version-dispatched V1/V2 certificate behavior, or adopt V2 order-digest deduplication with explicit conflict records? Define pre-anchor and anchored digest preimages, reveal-edge lifetime including closed reveals, imported status, owner and expiry proof, and when original certificates may be removed.
Source: `crates/execution/src/fastpay_recovery_v2_tests.rs:555–589`; `crates/execution/src/owned_transfer_recovery.rs:934–939,1142–1180`; `crates/node/src/fastpay_recovery_node.rs:2537–2554`; `crates/rpc_sdk/src/main.rs:1950–1978`.

**D5. Signing and attendance rosters** (R18, R28, R30, R37). Will both governance transition paths remain enabled under one pre-execution signing-roster derivation, or will one path be prohibited? Decide whether late attendance uses the boundary QC’s signing roster or a distinct committed historical roster, including ordered keys and due activations.
Source: `crates/node/src/governance.rs:2823–2836`; `crates/types/src/shielded_bridge_governance.rs:1602–1607`; `crates/node/src/block_clock.rs:141–177`; `crates/node/src/tests/solana_exit.rs:1712–1727`.

**D6. Certified evidence transport** (R24, R27, R31). Must self-contained replay evidence be inline, or may a content-addressed bundle arrive separately but be complete before verification? Enumerate every QC, timeout, payload, witness, and signed preimage, and set the maximum frame including envelopes. Missing dependencies must stall assembly or catch-up, never change validity according to local files.
Source: `crates/node/src/consensus_v2_finality.rs:355–410,445–457`; `crates/ordering_fast/src/consensus_v2.rs:1086–1107`; `crates/types/src/core_chain.rs:936–941`; `crates/node/src/lib.rs:316`.

**D7. Ordered-batch replay identity** (R12, R25, R26). One distinct new batch per second would add about 31.5 million guard entries per year. Can every new-chain batch id bind parent id and height from the first block, with at most one admissible batch per slot, or must `ordered_batch` replay guards remain? Include genesis offsets and the old-history transition in the proof.
Source: `crates/storage/src/transactional.rs:1011–1040`; `crates/storage/src/ordered_history.rs:28–45`; `crates/node/src/consensus_v2_finality.rs:533`.

**D8. Imported authority and limits** (R18, R25, R26, R40, R41). Will imported FastPay and bridge status use a roster digest independent of the new genesis, explicit old/new domain pins, and a typed new-domain membership proof, or require authorized old-domain settlement? Approve version activation, evidence retention, and exact wire, input, and service limits before any admission is signed.
Source: `crates/types/src/fastpay_recovery_types.rs:223–256,1811–1820,1990–1999`; `crates/node/src/fastpay_recovery_node.rs:2105–2119,3321–3356`.
