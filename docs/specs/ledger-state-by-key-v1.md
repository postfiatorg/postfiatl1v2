# Ledger State By Key v1

> **Status:** design for review, 4 December 2026. Nothing here is built except slice 0, a prototype that is not wired into the node (`crates/state_tree_prototype`). Code references are to `main` at `bdf79d75d`. This is step 3 of the repair proposed in pull request [#506](https://github.com/postfiatorg/postfiatl1v2/pull/506) (`docs/architecture/ledger-growth-and-consensus-state.md` on that branch, by Domagoj); steps 1 and 2 are his and are not changed here. It applies to the **new chain** of [milestone 11](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-network-scaling-and-expanded-testing.md), from its first block. It is consensus-critical. A separate security reviewer reads it before any slice after slice 0b starts; section 8 lists what is assumed, what the first review changed and what remains open.
>
> **Decision status.** What is settled here: the authenticated tree (`T(S, d)`), hash framing, proof format, consensus-versus-local state split, voting-versus-certified-block rules, count-free snapshot verification, and auditable genesis import. What is **open and gated on slice 0b**: the storage engine (`redb` versus a WAL/LSM engine, Q2), the latency and block-size budgets (N1/N2/R19, Q12), the validator hardware floor (Q16), the keyed-read execution port, the offer-book encoding (Q9), and the fee schedule (R22, Q13). If slice 0b replaces `redb`, sections 2.7 (step 9 pruning), 2.9 (crash model and transaction atomicity), and slice 3 reopen; the tree math, proofs, keys, values, rules R1–R12, R16–R33, and migration (section 5) do not change.
>
> **How to read it.** The design that would be built is sections 2.2 to 2.10 and the rules of 4.1. Section 3 is an inventory of today's code. Section 6.2 is evidence from a prototype that differs from the design in stated ways. Section 7 lists the founder decisions and the slice each blocks. Section 8 summarizes the review changes and open uncertainties.

## What this guarantees, and what it does not

**Guaranteed by the design (once built and its tests pass):**

- The **counted work** a validator does for one block (store reads, store writes, hash calls) is bounded by `c × (r + k) × D`, where `D` (at most 96 in 4-bit steps) is the longest tree path touched. For unground keys `D` grows with `log16 N`, not `N`; keys ground by a birthday search can make `D` three to four times deeper, which R19 caps by counting tree nodes rather than entries (R1, T2). Slice 0 counts it and times it (section 6.2).
- A certified block's validity and result depend only on the block, the entries and the genesis file. They never depend on history a validator may have pruned or never had (R27).
- A validator never votes for a proposal that conflicts with a fast payment it holds as final, or omits one that still fits in the block's fast-payment budget (R29).
- Every validator derives the same state root from the same set of entries, whatever order the entries were written in and whatever was pruned.
- Any single entry, or its absence, can be proven against the state root with about 1.2 KB of hashes at 11 million entries (measured, 6.2).
- A crash leaves the store at one block or the block before it, never between.

**Not guaranteed, and not claimed:**

- **Wall-clock time is not bounded by this design alone.** It also depends on the storage engine, the disk, integrity-tag overhead and available memory. In slice 0 on a contended shared server with an attached cloud volume (not a validator machine), the prototype missed the 250 ms target for 1,000 writes by about 11 times with pruning in the block and by more when cold or pruning 1,024-block-old nodes, even as counted work stayed logarithmic (section 6.2). The validator of decision 8 has 8 GB of memory and a local SSD while the 11 million-entry store is 33 GB before fenced-input entries, so validator timings and the engine/budget choice must be settled at slice 0b.
- It does not make the first sync, a snapshot, the import at genesis or an offline audit independent of the ledger's size. Those read every entry once. Only per-block work is bounded.
- It does not bound the ledger's size. It makes a large ledger cheap per block. At today's fees a permanent entry costs almost nothing on the new chain's supply, and about 1,500 PFT would fill every validator's disk (T1). A fee schedule for the new supply is a gate on genesis (R22, Q13); this spec does not contain it.
- It does not make sync trustless from genesis. A validator that syncs from a snapshot trusts a recent checkpoint its operator supplies (2.10).
- It does not bound a block's work by its number of entries alone. A sender can make its own keys' paths three to four times longer than normal, so the block cap counts tree nodes (R1, R19, T2).
- It does not give lightweight validators (step 4 of #506). It gives the proofs they need. Ordered scans, such as the best offer in a book, have no proof in this design (question Q9).
- The numbers in section 6.2 are from a prototype on a shared server with 122 GB of memory, not from a validator. They show the direction. They do not show that a validator meets a budget.
- It does not shrink history. Fast-payment certificates leave the state, not the disk (2.6).

## 1. The requirement

**Today.** The whole ledger is one JSON value in one table row. Every block decodes it, hashes all of it for the state root, encodes it and writes it back. #506 measured that work at a median of 20 ms per block early in the live chain and 584 ms at the tip, in a straight line with the ledger's size (47.3 MB, of which `fastpay_version_fences` is 87.8 %). On the validator's real path the same work is done several times per block: about 3.0 to 3.3 s for a voter. Two limits of 256 MiB stop the ledger from growing further.

**Required.** For a block whose transactions read `r` entries and write `k` entries, on a ledger of `N` entries:

- store reads, store writes and hash calls are each at most `c × (r + k) × D` for a fixed constant `c`, where `D` (at most 96 in 4-bit steps) is the longest path the block touches — expected `O((r + k) × (1 + log16 N))` for keys not chosen to collide, with R19 capping tree-node writes directly to absorb birthday-ground paths (T2);
- nothing in the block path reads, decodes, hashes, encodes or writes an entry the block did not name.

**Numbers to hit** at 1,000,000 accounts and 10,000,000 fast-payment entries (11 million entries), on the validator machine of milestone 11's decision 8 (4 processors, 8 GB of memory, 200 GB of local solid-state disk):

| # | Quantity | Target | Slice 0 status (details in section 6.2; attached cloud volume on a busy shared server, not a validator) |
|---|---|---:|---:|
| N1 | State work for a block that writes 1,000 entries: reads, value writes, tree update, root, durable commit. Median | 250 ms | **Missed (~11× to 18× for the block):** 2,776 ms pruning in block; 2,032 ms warm / 4,452 ms cold with deferred pruning (`retain = 1,024`), plus 2,374 / 4,070 ms for the pruning transaction |
| N2 | The same for a block that writes 10 entries. Median | 20 ms | **Missed:** 61.8 ms pruning in block; 29.2 ms warm / 146.3 ms cold with deferred pruning (plus pruning of older 1,000-write blocks) |
| N3 | Counted work for the block of N1 at 11 million entries against 110,000 entries (a hundred times fewer): hash calls, tree nodes written | at most 2.5 times | **Met:** 2.08× hash calls, 1.50× tree nodes written (wall-clock grew 2.75× over 100× entries, 1.97× over the last 10×) |
| N4 | State roots computed per block per validator | 1 | Not measured: needs the node |
| N5 | Proof of one entry: bytes, mean | at most 2,000 | **Met:** 1,236 B mean (1,779 B largest of 400) |
| N6 | Checking one proof, native code | at most 100 µs | **Met:** 17.0 µs at 11M (SHA3-384); at 1.1M, 9.7 µs (SHA3-384) and 10.1 µs (SHA-384) |
| N7 | Memory held for state, whatever N is | a fixed cache, 1 GiB in the measurement | 1 GiB cache set; process RSS peaked at 1.87 GB during bulk load (1.09–1.13 GB in retain-1024 runs) |
| N8 | Time from process start to ready, without a whole-state read | 2 s | Not measured: needs the node |
| N9 | Disk for current state and tree at 11 million entries | 60 GB | **At risk:** 32.91 GB (1 version) and 32.19 GB (`retain = 1,024`) in the prototype; adding `fastpay_fenced_input` entries and leaf keys puts a real 10M-FastPay store at an estimated 55–60+ GB before block history |

For contrast, today's method (one hash pass over every entry, checking each row's integrity tag) on the same store took 1,533.0 s (25.6 minutes) at 11 million entries (11.14 GB), before any decode, encode or write.

N1 and N2 are the budgets I propose. They are for the founder to set with the other budgets of the Network P0s plan (section 7, Q12).

**Entries are not transactions.** From the namespace table of 2.2, a plain transfer writes about 3 entries (two accounts and the ordered-history entry, shared by the block). A fast payment with one input and two outputs writes about 5: a fence, a fenced-input entry, the spent object and two new objects. So a block of 1,000 writes is roughly 200 to 300 payments. This is a count from the design, not a measurement. It also means 10 million fast payments are more than 10 million entries: each adds at least one fenced-input entry of about 100 bytes. The benchmark's 11 million entries understate that store by about half in entry count and by one level of tree depth.

## 2. The design

### 2.1 The decisions in one table

| Topic | Decision | Section |
|---|---|---|
| Storage | One table row per entry. Key: a namespace number and the entry's own id. Value: one canonical binary encoding | 2.2 |
| State root | A binary sparse Merkle tree over the hashed keys, with a lone leaf moved up to replace its empty subtree (the hashing rule of the Jellyfish tree). Stored as 16-way nodes named by block height and path | 2.3 |
| Hash | The chain's 48-byte hash: SHA3-384 today, SHA-384 if the open decision of the Network P0s plan goes that way. Never a 32-byte hash | 2.4 |
| Header | `state_root` stays 48 bytes, written as 96 lowercase hex characters, in the block id and in every vote, exactly where it is today | 2.5 |
| Proofs | Presence and absence of one entry. Checked by a small function with no storage, usable in an SP1 guest. Contracts never check state proofs themselves | 2.5 |
| Consensus state | Entries, running supply totals and counters, policy, the last 64 blocks' clock data. A fast-payment fence keeps its certificate's digest and the fields rules read from it, not the certificate | 2.6 |
| Per block | A voter refuses a proposal that omits a fast payment it holds; a certified block is applied from entries alone. Execute against keyed reads, collect a write set, compute the root once, commit everything in one durable transaction | 2.7 |
| Pruning | Local, and outside the block's transaction. Replaced tree nodes are listed when replaced and deleted after a retention window. Never changes a root | 2.7, 2.8 |
| Snapshots and sync | Entries in key-hash order in chunks, each chunk checked alone against a summary that uses no count, the whole against a header fixed by the operator's checkpoint | 2.8, 2.10 |
| Engine | redb, as today, behind a small interface so it can be replaced | 2.9, Q2 |

### 2.2 Keys and values

An entry is a pair (key, value).

- **Key.** `namespace` (2 bytes, big-endian) followed by the id. An id is one or more components. A component of fixed width is its raw bytes. A component of variable width is a 4-byte big-endian length and then its bytes. Ids that are hex text today (addresses, object ids, lock ids) are raw bytes in a key, never hex: one id has one spelling (R33). The namespace list is fixed at genesis. A new namespace needs an activation height.
- **Value.** A version byte followed by the canonical binary encoding of the entry. These are the **committed bytes**: `value_hash` is taken over exactly them, and there is no second encoding. JSON is not used for stored or committed state.
- **The stored row** for a state entry is the committed bytes inside the store's existing envelope: one envelope-version byte and a 48-byte integrity tag keyed by the validator's local integrity key (`authenticated_value`, `crates/storage/src/transactional.rs:4304`). The envelope is local, sits in no hash and no proof, differs between validators, and costs 49 bytes per state row. It is the only check on an ordinary state read: redb 4.2.0 verifies its page checksums during repair and integrity checks, not on normal `get()` calls (read in `redb-4.2.0/src/db.rs` and `tree_store/btree.rs` by the security review; not independently re-read here). Tree nodes do not need per-row HMAC envelopes: every tree node is already cryptographically authenticated on read against its parent's 48-byte `Child.hash` from the trusted root (2.9). (Slice 0's prototype tagged tree nodes as well; slice 0b measures removing tree-node HMACs.)
- **Encoding rules** that every entry type follows (the per-type layouts are slice 2): integers are fixed-width and big-endian; a byte string is a 4-byte big-endian length and the bytes; a list is a 4-byte count and its items in an order the type defines; an optional field is one byte, 0 or 1, then the value; an enum is one tag byte; there is no padding and no trailing byte; an unknown version byte is refused.
- **Presence.** An entry is present or absent, and zero is a value, not absence. An entry is deleted only by a rule that names it (R8). An account with a zero balance stays, because its sequence number is what stops an old transaction from being replayed. A trustline with a zero balance stays, because it holds the limit and the authorization. Slice 2 writes the table: for each namespace, what creates an entry and what, if anything, deletes it.
- **No chain identity in an entry.** No entry type has the chain id, the genesis hash or the protocol version as a field (R25). They are bound once, in the header root (2.5). A rule that needs them takes them from the genesis file.

Today's ledger is the 53 fields of `LedgerState` (`crates/types/src/market_nav_asset_types.rs:3766-3887`), most of them lists searched front to back (for example `account()` at `:4371`). Each field becomes one namespace, or a fixed single entry when it is one small record. The same is done for governance, the validator registry, the shielded state and the bridge state, which are also single values today (`crates/storage/src/transactional.rs:103-110`).

| Namespace | Key after the namespace | Today | Note |
|---|---|---|---|
| `account` | address | `accounts` list | Balance, sequence, public key, flags. Never deleted in v1 |
| `asset`, `trustline`, `escrow`, `offer` | the id each record already has | lists | |
| `offer_book` | pair, normalized price, sequence | none: the book is found by scanning and sorting offers (`crates/execution/src/fees_offer_planning.rs:888-968`) | The ordered index a match reads (R2). Its price encoding is slice 0b's to fix |
| `nft`, `nft_serial_used`, `nft_collection_policy` | `nft_id`, `nft_id`, policy key | already keyed maps inside the one value (`:3872-3880`) | |
| `owned_object` | object id | `owned_objects` list | Current version is in the value. Slice 2 confirms there is at most one live object per id: the root check is on (id, version) (`crates/node/src/state_commitment.rs:928`) |
| `fastpay_fence` | `lock_id` | `fastpay_version_fences` list | Without the certificate; with the fields rules read from it (2.6) |
| `fastpay_fenced_input` | object id, version | none: found today by scanning every fence (`crates/execution/src/owned_transfer_recovery.rs:726-741`) | Value: the `lock_id` that fenced it |
| `fastpay_reveal` | `lock_id` | `fastpay_recovery_reveals` list | Without the certificate; holds the verified fields and `conflicted_flag` (2.6). One row per lock avoids a range scan while preserving `(lock_id, order_digest)` deduplication and equivocation detection |
| `fastpay_revealed_input` | object id, version | none: found by scanning every reveal (`owned_transfer_recovery.rs:1168-1180`) | Value: the `lock_id` |
| `fastpay_policy`; `fastpay_committee`; `fastpay_committee_member` | none; committee epoch; epoch, validator id | one record; a list of at most 64 committees, each holding up to 128 members' keys | Each member row stores that epoch's `(algorithm_id, public_key)` (~2.6 KiB for ML-DSA-87, well under R21), so later validator key rotations do not break older epochs. A committee row holds no keys and no chain identity; `registry_root` excludes chain identity (5.1) |
| `supply_native`; `supply_asset`; `supply_asset_family` | none; asset id; family id | none: summed from whole collections on every root (`state_commitment.rs:594-650`) and around every block (`crates/node/src/block_replay_wallet.rs:3127`) | Running totals (R11) |
| `count` | namespace, and owner where the cap is per owner | none: `.len()` of a list, or a scan per owner (`crates/execution/src/owned_transfer.rs:102-165`) | One counter for every cap the code enforces by length today (R32) |
| `history_ordered` | none | the ordered-history accumulator in the root (`state_commitment.rs:88-102`) | Count and accumulator only. Absent in the genesis state; the first block seeds it from the genesis file |
| `ordered_batch` | batch id | none: looked up in the history table `ordered_by_id_v1` (`next_ordered_history_commitment`, `crates/storage/src/transactional.rs:1011-1040`) | Needed only while a batch id can repeat (Q10) |
| `recent_block` | height | none: read from block history (`recent_blocks_for`, `crates/node/src/block_clock.rs:462-478`) | Block id, block time and `committee_epoch` of each of the last 64 blocks. Deleted when older (2.6) |
| `validator_set_epoch` | epoch | reconstructed by scanning all `validator_registry_updates` (`committee_at`, `crates/node/src/block_clock.rs:141-177`) | Active validator ids and their keys for epochs referenced by the 64-block `recent_block` window (or per-member keyed rows under R21); retired once no `recent_block` names the epoch |
| `late_vote_seen` | voted height, validator | none: found by reading the late votes of up to 64 stored blocks | Deleted with its `recent_block` |
| NAV, vault bridge, PFTL-Uniswap, fast-lane, finality and route fields | the id each record already has | lists and maps | One namespace per field |
| `governance_*`, `validator` | per record | one 3.7 MB value; one 24 KB value | |
| `orchard_nullifier`, `orchard_anchor`, `orchard_output`, `orchard_root` | nullifier; anchor; position; index | lists inside one value; the nullifier check scans its list (`crates/types/src/shielded_bridge_governance.rs:356-358`, `:409-411`) | The Orchard note tree itself is unchanged (below) |
| `pq_pool_*` | per record of the post-quantum pool | `ShieldedState.pq_pool_v1` (`shielded_bridge_governance.rs:331`); its bodies are already a keyed table, `pq_payment_bodies_v1` | Namespaces fixed in slice 2 with the pool's owner |
| `bridge_*` | per record | one small value | |

Slice 2 fixes the exact key of every namespace and proves the conversion on the public snapshot of the live chain (R7).

**The Orchard note tree is not replaced.** Its hash (Sinsemilla) and depth are fixed by the circuit (`crates/privacy_orchard/src/verify.rs:55`). Its frontier becomes one entry. Nullifiers and anchors become keyed entries, so "was this nullifier used" is one read and not a scan.

### 2.3 The authenticated structure

**The options that are realistic for this codebase:**

| | Flat hash (today) | Merkle Patricia trie (Ethereum) | Sparse Merkle tree with lone-leaf shortcut, 16-way nodes on disk (Jellyfish-style) — chosen | Lattice hash of all entries (Solana) |
|---|---|---|---|---|
| Work to update the root for `k` changed entries | all `N` entries | `k × log16 N` nodes, each hash over up to 16 children (about 780 bytes) | `k × log2 N` hashes of 97 bytes | `k` |
| Proof of one entry at 11 million entries | none | about 6 nodes of up to 16 hashes: 3 to 5 KB | about 24 hashes: 1.2 KB measured (6.2) | none |
| Proof of absence | none | yes | yes | none |
| Node kinds and encodings a verifier must get right | 0 | 3 kinds, RLP, nibble-path prefixes | 2 kinds, fixed-length inputs | 0 |
| Root depends on write order or history | no | no | no (tested, 6.1) | no |
| Rests on | hash | hash | hash | a lattice problem, 2,048-byte state |
| Fit to this store | is the problem | needs node storage by hash: random reads and writes | node storage by (height, path): new nodes are written in key order | simple |

- **The flat hash** is what must go.
- **The lattice hash** updates fastest but proves nothing about one entry. Step 4 of #506, bridges and light clients all need single-entry proofs. Rejected.
- **The Merkle Patricia trie** works and is widely deployed. It is rejected for three reasons: its proofs are three to four times larger; its three node kinds and their encoding are a known source of consensus faults; and a verifier hashes about twice the bytes per proof (6 nodes of about 780 bytes against 24 inputs of 97), which is what a guest pays for.
- **Verkle trees** and other curve-based commitments are rejected without a table row: they are not post-quantum.
- **Chosen: the sparse Merkle tree with the lone-leaf shortcut.** A proof is a plain list of sibling hashes. The verifier is about 30 lines (`verify_proof`, `crates/state_tree_prototype/src/lib.rs`). The root is a function of the set of entries and nothing else.

**Build it in this repository, not on the `jmt` crate.** The public `jmt` crate implements the same tree, with digests fixed at 32 bytes (`KeyHash(pub [u8; 32])`, read on docs.rs on 4 December 2026). This chain needs 48 (2.4). The tree, its proofs and its store are under 900 lines in the prototype, small enough to review line by line, and it must run on redb.

**The tree, exactly.** `H` is the chain's 48-byte hash. Every input starts with one tag byte.

| Value | Definition |
|---|---|
| `key_hash` | `H(0x03 ‖ namespace ‖ id)`, 48 bytes |
| `value_hash` | `H(0x02 ‖ value bytes)` |
| leaf hash | `H(0x00 ‖ key_hash ‖ value_hash)` |
| inner hash | `H(0x01 ‖ left ‖ right)` |
| empty subtree | 48 zero bytes |

Take all `key_hash` values as 384-bit strings. Bit 0 is the most significant bit of byte 0; bit `i` is bit `7 − (i mod 8)` of byte `i / 8`. `T(S, d)` is the hash of the set `S` of entries whose first `d` bits agree:

- `S` empty: the empty subtree;
- `S` has one entry: its leaf hash, at whatever depth this happens;
- otherwise: `H(0x01 ‖ T(S0, d+1) ‖ T(S1, d+1))`, where `S0` and `S1` split `S` on bit `d`.

The tree root is `T(all entries, 0)`. This is `reference_root` in the prototype, 15 lines. The stored tree is an index for computing the same value from the changed entries only:

- A stored **inner node** covers 4 bits of the path, most significant first, and holds up to 16 children. For each child it holds: its hash, whether it is a leaf, and the height at which it was last written. An inner node exists at a path only when two or more entries lie under it.
- A stored **leaf node** holds `key_hash`, `value_hash` and the key itself. It sits one 4-bit step below the deepest inner node on its path.
- The 16 children of an inner node are the bottom of a 4-level binary tree. The hash of any half, quarter or pair of them follows `T`: no child gives the empty subtree; exactly one child that is a leaf gives that leaf's hash; anything else gives the inner hash of its two halves. So a lone leaf is lifted to the binary depth `T` puts it at, although it is stored at a 4-bit boundary.
- A node's storage key is (height it was written at, path from the root in 4-bit steps). A block writes new nodes under its own height and never overwrites an old one. The node heights are storage addresses only. They are in no hash. How nodes are stored is therefore local and not a consensus rule: slice 0 also ran with one version of the tree stored under the path alone, got the same roots, and found no gain (6.2).

**Update cost.** A changed entry rewrites the nodes on its path: `log16 N` stored nodes, 6 at 11 million. Entries of one block share the top of their paths.

**Why the shortcut matters.** Without it every proof has 384 siblings. With it a proof has about `log2 N` siblings: 24 at 11 million entries, measured.

### 2.4 The hash function

- **It must be the chain's 48-byte hash.** The block id, every vote, the SP1 guests' public values, two Ethereum verifier contracts and the Solana verifier all fix `state_root` at 48 bytes (section 3.3). A 32-byte root would change all of them.
- **Which 48-byte hash is an open chain-wide decision,** not this spec's. The chain uses SHA3-384 today (`hash_hex`, `crates/crypto_provider/src/lib.rs:234`). The Network P0s plan proposes SHA-384 at the reset because CNSA 2.0 lists it and does not list SHA3-384; that decision is waiting on the founder. The tree takes whichever is chosen. Slice 0 measured both (6.2).
- **Post-quantum.** The tree's safety rests on collision resistance, because an attacker chooses many of the keys and values. A 48-byte hash gives 192 bits against a classical collision search and about 128 bits against the best known quantum collision search. A 32-byte hash gives 128 and about 85. This is the reason not to shrink to 32 bytes to save a third of every proof.
- **Not Poseidon or another proof-friendly hash.** They are cheaper inside a proof system, but their analysis is younger and they tie the state root to one proof system's field.
- **Both candidates fit one compression call.** A leaf or inner hash input is 97 bytes. That is one block of SHA3-384 (104-byte rate) and one block of SHA-384 (128-byte block).
- **Inside SP1.** The guests in this repository already build with SP1's patched `sha3` and `sha2` crates (`programs/pfusdc-egress/Cargo.toml:22-25`). I did not measure the cycle cost of either hash at 48 bytes in a guest. The review of this spec reads those patches as accelerating SHA-256 and Keccak, which covers SHA3-384, and not the 64-bit rounds of SHA-384. If so, SHA-384 is the faster hash on a validator and the slower one in a guest. This must be measured before the hash decision is locked (Q1).

### 2.5 The header root, and who verifies against it

**The header root.** `state_root = H(0x04 ‖ "postfiat.state.sbk1" ‖ len ‖ chain id ‖ genesis hash ‖ protocol version ‖ tree root)`. The domain string is its 19 ASCII bytes with no length and no terminator. `len` is the chain id's length in bytes as 2 bytes, big-endian; the chain id is its UTF-8 bytes. The genesis hash is 48 raw bytes. The protocol version is 4 bytes, big-endian. The tree root is 48 bytes. The result is 48 bytes, written as 96 lowercase hex characters. It goes where `state_root` goes today: into the block id (`consensus_v2_block_ref_internal`, `crates/ordering_fast/src/consensus_v2.rs:348`) and so into every vote (`:1459`); `validate_hash` (`:1659`) keeps accepting it. No vote format changes. The compact vote work is not touched.

**A proof** on the wire is: a 2-byte big-endian count of siblings; that many 48-byte sibling hashes from the root down; one byte for the end, 0 for an empty subtree or 1 for a leaf; and for a leaf its `key_hash` and `value_hash`. In words: the list of sibling hashes, and what the path ends in. The path ends in an empty subtree (the key is absent), in the leaf for this key (present, with this value hash), or in the leaf of another key (absent). `verify_proof(root, key_hash, proof)` returns "present with value hash v", "absent" or "invalid". It needs no storage and no allocation beyond the proof. This is the only encoding. A decoder refuses a count above 384, an end byte other than 0 or 1, a short input and any trailing byte (R17). Consumers call a wrapper, `verify_entry_proof`, which takes the namespace, the id and the value and does the hashing itself, so that none can forget a step (R18).

| Verifier | Today | With this design |
|---|---|---|
| Validators | Each voter rebuilds the proposal from its own state and refuses to vote unless it is equal, root included (`crates/node/src/block_finality.rs:4504`, `:4518`; the builder is `build_transparent_batch_proposal`, `crates/node/src/mempool_proposals.rs:4306`, `:4360`) | The same. Each computes the root from the block's write set and compares |
| SP1 egress, lane-export and Uniswap-receipt guests | Check finality, then copy `state_root` into their public values. The exit itself is proven against a separate per-block root: `bridge_exit_root`, `external_lane_export_root`, `pftl_uniswap_receipt_root` (`crates/pfusdc_proofs/src/lib.rs:363`, `:145`; `crates/pft_lane_proofs/src/lib.rs:154`; `crates/pftl_uniswap_proofs/src/lib.rs:343`) | No change needed. The root is still 48 opaque bytes to them. New: a guest can also prove one ledger entry with `verify_entry_proof`, about 27 hash calls for uniform keys at 11 million entries (guests must budget for birthday-ground paths of at least 96 siblings, T2) |
| Ethereum and Solana verifier contracts | Require the 48-byte field and do not interpret it (`crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol`, `solana/pfusdc-egress-verifier/src/values.rs:57`) | No change. A contract never checks a state proof itself: SHA3-384 and SHA-384 have no cheap form on the EVM. A state fact reaches a contract only as an SP1 guest's public value |
| NAVCoin reserve proofs | Bind a PFTL genesis and height, and prove against an EVM state root (`tools/nav-reserve-proof`) | No change |
| Light clients and wallets | None verifies `state_root`. Wallet code compares roots between servers and checks the format (`wallet-proxy/rpc-routing.js:1467`) | New: a client that checks a block's finality certificate can check a balance with one proof, without trusting the server |
| Orchard | Its own note tree and anchors | No change (2.2) |

**Three conditions on every verifier outside the validators:**

1. The root comes from a block whose finality certificate the verifier checked. A proof against an uncertified root proves nothing.
2. The verifier knows the chain id, genesis hash and protocol version it expects, and recomputes the header root from the tree root with all three. That stops a proof from another chain or another version of the rules.
3. The verifier decides how old a root it accepts. A proof against an old root is a true statement about the past.

A new chain has a new chain id and validator set, so every deployed verifier is re-anchored at the reset in any case. That is outside this spec.

### 2.6 What is consensus state and what is validator-local

**Consensus state** is exactly the set of entries. Every validator holds the same set at the same height, and the root commits to all of it. Whether a certified block is valid, and what it does, depends on the block, these entries and the genesis file, and on nothing else (R27).

| In consensus state | Why |
|---|---|
| Accounts, assets, trustlines, offers and the offer-book index, escrows, NFTs, owned objects | A block's result depends on them |
| A fast-payment fence without its certificate (fields below) | The fence is the guard against spending an input twice |
| The fenced-input and revealed-input indexes | The guards as one keyed read each |
| Recovery policy, committees and their members, reveals without certificates (fields below) | Recovery decisions read them |
| Supply totals per asset, per asset family and for the native token | So no check sums a whole collection (R11) |
| A counter for every cap that is a length today | So no check counts a whole collection (R32) |
| Governance, the validator set | A block's validity depends on them |
| Orchard nullifiers, anchors, frontier, outputs; the post-quantum pool's records | Shielded spends are checked against them |
| Bridge replay guards: every "this deposit or claim was already used" record | They stop a second mint |
| The last 64 blocks' ids, times and committee epochs, their referenced validator sets, and which late votes were already carried | The block clock and late-vote rules read them (below) |
| The id of every ordered batch, while a batch id can repeat | A block that repeats one is invalid (`crates/node/src/mempool_proposals.rs:4174-4186`) |

**What a fence and a reveal keep when the certificate goes.** Three paths read the certificate today, and each breaks if the certificate is simply dropped:

| Today's reader of the certificate | Where | What the entry keeps in its place |
|---|---|---|
| A repeated recovery request is answered from the fence only if the requester is the certificate's owner | `fastpay_replay_owner_matches`, `crates/execution/src/owned_transfer_recovery.rs:1142-1152` | The fence holds `owner_pubkey_digest` |
| A recovery decision takes the operation, inputs and owner from the reveal's certificate, and executes the transfer from it | `owned_transfer_recovery.rs:934-939`, `:1449-1493` | `fastpay_reveal` is keyed by `lock_id` and holds the fields verified when accepted: `order_digest`, `certificate_digest`, `operation`, `inputs`, `owner_pubkey_digest`, `expires_at_height` and `conflicted_flag`. A repeat reveal with the same `order_digest` is idempotent; a verified reveal for the same `lock_id` with a different `order_digest` sets `conflicted_flag = true` in place (even at capacity); once `conflicted_flag` is set, further reveals for that `lock_id` are ignored and add no `fastpay_revealed_input` rows (a `lock_id` commits to its inputs). The decision checks `!conflicted_flag`, checks `request.signed_order` against `order_digest`, `operation`, `inputs` and `owner_pubkey_digest`, and executes the signed order |
| "Do these inputs overlap an open reveal" scans every reveal's certificate | `reveals_overlap_inputs`, `:1168-1180` | One read of `fastpay_revealed_input` |
| A validator's signed fence status reads its local anchor index for the height the effect was anchored at | `certified_fastpay_fence`, `crates/node/src/fastpay_recovery_node.rs:3223-3260` | The fence holds `anchored_at_height`. The status digest is taken over the fence's committed bytes, so a validator synced from a snapshot signs the same status as one with all history |

So a fence entry is: operation, origin, committee epoch, registry root, inputs, decision, certificate digest, `owner_pubkey_digest`, decided height, `anchored_at_height`. Next versions are omitted because `FastPayVersionFenceV1::validate_shape` (`crates/types/src/fastpay_recovery_types.rs:1529-1542`) and `next_fastpay_versions` (`owned_transfer_recovery.rs:743-758`) strictly require every next version to equal its input's version plus one. This is a change to how recovery executes, not only to what is stored, and it is in the fast-payment owner's area: slice 0b ports the recovery path first and Domagoj reviews it before slice 2 fixes the bytes.

**The block clock and late votes.** From the first block the node checks every proposal and every certified block against up to 64 earlier blocks (`LATE_VOTE_MAX_SPAN_BLOCKS`, `crates/types/src/block_clock_types.rs:42`): the parent's block time, the voted block's id and time, the committee in force at the voted height (`committees.at(voted_height)`, `crates/node/src/block_clock.rs:141-177`, `:300`, `:427`), and every late vote carried in between, to refuse a duplicate (`recent_blocks_for` and `read_blocks_window`, `block_clock.rs:462-478`, `:905`, `:1021`). A validator synced from a snapshot at height `S` has none of those blocks. It would refuse a valid block that carries a late vote for `S − 1` (`:292`, "which this validator does not hold"), or, if it skipped the check, accept a duplicate the others refuse. Nor may `committee_at` scan an unbounded history of `validator_registry_updates` under R2. So the 64-block window is state: `recent_block[h]` holds `(block_id, block_time_ms, committee_epoch)`, `validator_set_epoch` (stored per member under R21) holds the active committee for each epoch still named in that window, and `late_vote_seen[(voted_height, validator)]` holds each late vote already carried. Executing block `h` validates its clock and late votes against the existing window (`h − 64 ..= h − 1`, since `height − voted_height <= 64` is admissible at `:414`), writes `recent_block[h]` and block `h`'s new `late_vote_seen` entries, and then deletes `recent_block[h − 64]`, the `late_vote_seen` entries naming `h − 64` (bounded by that height's validator list, with no unbounded scan), and any `validator_set_epoch` no longer referenced by the remaining window (skipped when `h <= genesis_height + 64`). That is a fixed handful of writes per block.

| Validator-local, outside the root | Where it is today | Why it can be local |
|---|---|---|
| Fast-payment certificates and their validator signatures | In every fence in the ledger, and again in the keyed anchor index `history_indexes_v1` | Bound by the digest in the fence. No rule reads one after its fence or reveal is in the state |
| A validator's own fast-payment effects that no block has anchored yet (the speculative journal) | A durable file beside the store | Per validator by nature. **Not optional:** a validator must refuse to vote for a proposal that omits one (2.7, R29), and so must not lose it |
| Blocks, receipts, the batch archive, the ordering tables | Keyed tables, by height or id | History. No certified block's validity reads them (R27) |
| Tree nodes, the stale-node list, the root of each retained height | new | Derived from the entries. A validator that lost them rebuilds them |
| Mempool, vote locks, the consensus safety snapshot, owned-lock log | Files and tables beside the store | Per validator by nature |
| The read summary of #491, the account-history index, read caches | Files beside the store | Derived, unsigned, not in any root (`crates/node/src/rpc_read_summary.rs:6-9`) |
| The Orchard frontier cache | Inside the shielded value, not committed | Derived |

**The rule on evidence (R20), and its limit.** A fast-payment fence or reveal holds no certificate and no signature. Every fact a later rule reads from the certificate is stored as a verified field, and the certificate is bound by its digest. This rule is for fences and reveals only. Other records hold signatures in consensus state today: governance amendments with their votes and signed authorizations (the reason governance is 3.7 MB), NAV reserve packets and vault-bridge deposit records with their attestations, fast-lane holder permits and checkpoint certificates. This spec does not strip them, because some are still read while a challenge is open. However, packing 15 or more ML-DSA-87 signatures (4,627 bytes each) into one row exceeds R21's 64 KiB cap. Slice 0b therefore lists every signature-bearing record with what reads each signature and until when (Q18), and slice 2 either strips post-finality signatures into digests or stores individual votes and attestations as separate keyed rows (one row per `(record_id, signer_id)`) so every entry stays under R21 and passes R31.

**The walk at a commitment-version change goes.** Today, when a governance update installs a committee with commitment version 2, the code walks every reveal and every fence to check that each still encodes under that version (`owned_transfer_recovery.rs:1752-1765`). It does not rewrite them. No transaction may walk a namespace (R2), and the walk is not needed: here a fence has one encoding for its whole life.

**The certificates still take disk, and nobody is required to keep them.** A fast-payment certificate is 52.6 KB on the live chain (five ML-DSA-65 signatures written in hex). Ten million payments are about 526 GB of certificates. This design moves them out of the state. It does not make them smaller: they are in the blocks that anchored them, and block history at that size does not fit the 200 GB disk of decision 8. That is the history-growth problem of milestone 11, item 7.5, and the compact vote format, not this spec, is what reduces it. A validator may prune them, because no rule reads a certificate after its fence is in the state. What is lost then is the evidence, not the result. Whether some party must keep them is for the founder (Q3). N9 counts the state and its tree only.

**Whether a fence may ever be deleted is not decided here.** #506 explains why not today: a late recovery decision reads it, and an object id can come back at a spent version. This design makes ten million fences affordable per block. It does not make them free on disk, and at today's fees they cost almost nothing to create (T1, Q3, Q13).

### 2.7 What a validator does for one block

Two different things happen to a block, and they follow different rules.

**A. Voting on a proposal that is not yet final.**

1. **The parent is committed.** A validator that has not committed block `h` does not execute or vote on block `h + 1`; it catches up first (R28). There is no execution on top of staged, uncommitted blocks in v1.
2. **Nothing the validator holds may be left out or contradicted.** A fast payment is final for its user once a quorum of validators has applied it durably, before any block anchors it. Before voting, a validator compares the proposal's sorted `fastpay_pre_state_effects` list `S` against its own durable, unanchored effects. For each locally durable unanchored effect `e` not in `S`, the voter refuses to vote if (i) any effect or transaction in the proposal conflicts with `e` (touches an input of `e` or fences `e.lock_id`), or (ii) `e` still fits in the block's FastPay tree-node budget `B_fp` ahead of later lock ids (`sum(cost(x) for x in S with x.lock_id < e.lock_id) + cost(e) <= B_fp` and fewer than `MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK` effects precede `e`). This check uses only the proposal and the voter's own durable overlay (R29, R31). It extends today's omission check (`reconcile_fastpay_pre_state_effects`, `crates/node/src/block_replay_wallet.rs:3008-3024`, called at `crates/node/src/mempool_proposals.rs:4321-4326`) to work cleanly with the tree-node budget: a quorum of appliers and a quorum of voters share an honest validator that blocks any conflict and any illegal omission, while full blocks still make progress when pending effects exceed one block's budget. A voter also checks the proposal's block time against its local clock (`voter_now_ms`, `crates/node/src/block_clock.rs:372-378`).
3. **Execute.** The validator verifies the certificates carried by the proposal's listed `fastpay_pre_state_effects` against the committees in consensus state, applies those effects (writing the stripped `fastpay_fence` entries and `fastpay_fenced_input` indexes without certificates) and then executes the block's transactions. Each reads entries by key, first from the block's own write set and then from the committed parent state, and writes to the write set: key to new value, or key to "deleted". No transaction clones the ledger (today: `crates/execution/src/entrypoints.rs:1198`, `:1494`, `:1952`, `:2199`, `:2460`).
4. **Check totals and limits.** The supply rules of R11 and the counters of R32 are checked on the write set. The block's counted tree work must be within the cap of R19.
5. **Stage the root.** Compute the new tree nodes and the root from the write set, against the parent state, in memory. The nodes on the paths of all written keys are read together, one tree level at a time, not key by key. Nothing is written yet. The result is kept under (parent block, write-set digest). At most 4 staged results are kept; the oldest is dropped, and a dropped one is computed again if its block does finalize.
6. **Vote** only if the root equals the header's and steps 2 to 4 passed.

**B. Applying a block that carries a finality certificate** (the last step of a round, catch-up, replay after a snapshot).

7. **Only the block decides.** The result is a function of the block, the entries at its parent and the genesis file (R27). Neither the validator's own unanchored effects nor its local wall clock change it (`voter_now_ms` is `None` in `validate_certified_block_clock`, `crates/node/src/block_clock.rs:586`). The validator verifies the certificates carried in the block's `fastpay_pre_state_effects` and applies the block's listed effects and transactions against the committed parent state. If the certified block omits one of the validator's locally durable unanchored effects, that effect was applied by fewer than a quorum and was never final: the validator rolls it back from its local overlay and keeps its certificate for recovery, as today (`reconcile_certified_fastpay_pre_state_effects`, `block_replay_wallet.rs:3042-3063`).
8. **Commit.** One durable transaction writes: the write set's values, the staged nodes, the stale-node list, the root record (height and root), the root of this height in the local `root_by_height` table, the block, its receipts and the history indexes. The staged root is reused. It is not computed again (R3).
9. **Prune, outside the block.** After the commit, in its own transaction, delete the nodes whose replacement is older than the retention window, a bounded number at a time, and move the `earliest_retained_height` mark in the same transaction (2.8). A crash between the two transactions loses nothing: the stale list still names the nodes. Moving the pruning does not remove its work. redb has one writer, so the pruning transaction and the next block's commit take turns, and under back-to-back full blocks the sum of the two is what limits throughput (6.2). The stale list's length is exported as a metric (T13).

**A and B can disagree only one way.** A validator may refuse to vote for a proposal that, once certified, it must apply. That costs a vote, never a different state. What a validator may not do is vote for a proposal that omits its durable effect.

**The journal is safety-critical local state.** Rule R29 only works if a validator still has its durable effects. A validator that lost them (a new disk, a restore from a snapshot) could vote for an omission. I did not find what today's code requires of such a validator. This spec's rule is: it does not vote on blocks until every fast payment it could have applied before the loss is anchored or past its recovery window. The fast-payment owner confirms or replaces this rule (Q19).

**One process owns the store.** Staging a root in memory for the vote and reusing it at commit, keeping redb's cache warm, and pruning between blocks all need one long-lived process to hold the database open. Today several processes take turns on the file under an exclusive lease (`crates/storage/src/transactional/generation.rs`; catch-up rests the store for 600 ms at a time, `crates/node/src/validator_catch_up.rs:18-20`, `:53-58`), and each reopening starts with an empty cache. The design needs the validator daemon to hold the store and serve reads from redb read transactions in the same process (R34, Q17).

A block that changes nothing but the fixed per-block entries (ordered history, the recent-block window) writes a few paths of the tree.

### 2.8 Pruning, proofs for past heights, and snapshots

**Pruning.** When a block replaces a node, the old node's key goes onto the stale list under that block's height. The pruner deletes the listed nodes once they are older than `retain` blocks. Its work is the number of nodes replaced, not the size of the tree. `retain` is a local setting and no consensus rule: a validator that prunes at once and one that never prunes have the same roots (R16).

**Proofs for past heights.** Two local records make them safe (R35). `root_by_height` holds the tree root child of every retained height. `earliest_retained_height` is the oldest height whose tree is complete; the pruning transaction raises it and deletes older `root_by_height` rows in the same transaction that deletes stale nodes. A proof request for a height below the mark, or with no `root_by_height` row, is refused before any node is read. Without the mark a proof for an old height could fail halfway down the tree, or succeed for some keys and not others.

Values have no history in the store: the state table holds the current value only. A proof for an older height inside the window can show the value hash, but the old value bytes come from the block history. A prover that needs old values keeps a larger window or an archive (Q8).

**Snapshot.** A snapshot at height `h` is:

- the entries in `key_hash` order, cut into 4,096 chunks by the first 12 bits of `key_hash`;
- a manifest: height, block id, the header and its finality certificate, the tree root, and one summary per chunk.

A chunk summary is one of three things. It is not a count.

| Summary | Meaning | What the receiver computes for it |
|---|---|---|
| `Empty` | No entry has this prefix | the empty subtree |
| `SingleLeaf { key_hash, value_hash }` | Exactly one entry | Checks that the first 12 bits of `key_hash` are this chunk's number, then hashes `0x00 ‖ key_hash ‖ value_hash` itself |
| `Subtree { hash }` | Two or more entries; `hash` is `T(chunk's entries, 12)` | Takes `hash`; refuses the empty-subtree value |

**Checking the manifest.** The receiver folds the 4,096 summaries pairwise up to one hash. Two empty halves give empty. A lone leaf beside an empty half is lifted unchanged. Anything else gives the inner hash of the two halves. The result must equal the tree root, and the tree root with the chain's identity must give the certified header root. Entry and byte counts in a manifest are hints for progress bars. Nothing is accepted or refused on a count.

**Why counts cannot be used.** The tree root does not commit to how many entries are under a hash. An earlier text of this spec folded by counts, and the review showed the forgery: a manifest that calls the whole tree "one entry" in chunk 0 folds to the right root for any state. With the three summaries, a lone leaf is lifted only when the receiver itself hashed it with the leaf tag, and an inner hash cannot be a leaf hash (R9).

**Checking a chunk, alone.** The entries of chunk `i` are accepted only if: their key hashes are strictly ascending, so none repeats; every key hash has prefix `i`; each key and value decode canonically (R6, R33) and hash to the `key_hash` and `value_hash` used; and, for a `Subtree`, there are at least two entries and `T(entries, 12)` equals the summary's hash, or, for a `SingleLeaf`, the one entry is the summary's, or, for `Empty`, there are none. `T` starts at depth 12, not 0. Chunks can come from different servers. If a manifest mislabels a lone leaf whose immediate 12-bit sibling chunk is non-empty as `Subtree { hash: leaf_hash }`, no valid two-entry chunk can ever match `leaf_hash` (domain tag `0x01` versus `0x00`), so no forged state can be accepted; a receiver that cannot obtain a valid chunk for a summary discards the manifest and requests one from another peer. After all chunks, the receiver builds its tree and its root must equal the header's (2.10).

The prototype implements the fold and the chunk check with their forgeries as a test (`fold_manifest`, `verify_chunk`, 6.1).

The state table is ordered by key, not by key hash. A snapshot is made by walking the tree in path order: each leaf node holds its key, and the value is read by that key. Making or restoring a snapshot reads every entry once. That is allowed: it is not block work.

### 2.9 Crash safety

- **One transaction per block.** Step 8 of section 2.7 is one redb write transaction with the settings the store uses today: immediate durability, two-phase commit and quick repair (`crates/storage/src/transactional.rs:2908-2913`). After a crash the store holds all of block `h` or none of it (R13).
- **Start-up check.** On open, the root record's height and root must equal the stored finalized header at that height. If not, the node refuses to start and names both roots (R14). This is two reads. It does not read the state.
- **What the start-up check does not catch:** silent bit-rot or tampering in an untouched entry on disk. Three things catch it. State-entry rows carry the store's per-row integrity envelope (`authenticated_value`, `transactional.rs:4304`), now over one small row rather than 47 MB; tree nodes are checked on read against their parent's 48-byte `Child.hash` from the trusted root, so neither table relies on redb page checksums during normal reads (2.2). A block that reads a bad value produces a different root from other validators, so this validator's vote does not match and it stops. And `verify-state` recomputes the root from the entries alone and compares it with the root record (R15); it runs after an import, before a snapshot is published, in the release replay check, and on demand.
- **Restoring an old database file** takes a validator back in time. What stops a second vote then is outside the state store and is unchanged: the vote locks (`crates/node/src/vote_locks.rs`), and the check before any signature that the store is present, current and at the vote's parent (`require_unambiguous_storage_for_vote`, `crates/node/src/storage_vote_guard.rs`).
- **The engine.** redb is a copy-on-write B-tree: a changed row costs about one 4 KB page, wherever it is. Slice 0 shows that on a warm cache the durable commit, not the hashing, is the largest step, that it depends on the device, and that on a cold cache the reads are larger still (6.2). The tree code reaches storage through four calls (get node, put node, delete node, range over the stale list), so the engine can be changed without changing a hash (Q2).

### 2.10 How a new validator syncs, and what it trusts

**What exists today.** There is no path today that follows validator-set changes from genesis without replaying every block. Catch-up replays from height 1 (`crates/node/src/validator_catch_up.rs:10-16`). The snapshot import trusts a pinned publisher key (`import_signed_snapshot_from_finalized_checkpoint`, `crates/node/src/batch_snapshot.rs:2036-2070`), and its checkpoint check reads the validator set from the snapshot it is checking (`verify_finalized_checkpoint`, `:1505-1728`). An earlier text of this spec said a follower path existed. It does not.

**What a syncing validator trusts in v1: two things.**

1. The **genesis file**: chain id, genesis hash, protocol version.
2. A **checkpoint**: a height and block id of a recent finalized block, which the operator gets from a source they trust and gives to the node. The foundation publishes checkpoints; so can any validator; an operator should compare more than one. This is weak subjectivity, stated plainly: a node that was never online cannot tell the real chain from one signed by keys that were validators long ago, unless someone it trusts names a recent block.

Nothing else is trusted: not the snapshot server, not the manifest, not the validator set inside the snapshot.

**The steps.**

1. Get the header of the checkpoint height from any server. Its block id must equal the checkpoint's. The block id covers the header's `state_root` (`crates/ordering_fast/src/consensus_v2.rs:348`), so the state root is now trusted.
2. Get a snapshot manifest for that header. Check it and each chunk as in 2.8.
3. Build the tree. Its root, with the chain's identity, must equal the header's `state_root`.
4. Read the active validator set for the checkpoint height `h` and their keys from the verified `governance_*` and `validator` entries just imported, and check the header's finality certificate against that active set. (Registry updates activate before block `h` is executed and signed, so the active set that signed block `h` is the active set stored in state at `h`, `crates/node/src/block_replay_wallet.rs:2305-2313`; slice 0b confirms no transaction mutates the active set post-signing at `h`.) This catches a wrong checkpoint.
5. Replay the blocks after the snapshot to the tip. Each is checked against the validator set in the state at its parent, so set changes after the checkpoint are followed block by block from verified state.
6. Vote, subject to the journal rule of 2.7.

**Without a checkpoint** the only path is today's: replay every block from genesis, which needs the whole history.

**What is not built.** A chain of validator-set changes that a node could follow from genesis without replaying blocks (each change certified by the set before it) would remove the publisher from the picture but not the need for a recent checkpoint, because old keys can be compromised after they retire. Whether to build it is Q14.

A server can withhold chunks, which delays the sync. With a correct checkpoint it cannot make the validator accept a wrong entry (R24, R30).

## 3. Every reader and writer of today's state

All lines are at `bdf79d75d`. "Whole-ledger read" means: decode the one `ledger` value, 47 MB at the live tip.

### 3.1 The store

| What | Where | Change |
|---|---|---|
| The table and its fixed keys `ledger`, `governance`, `shielded`, `bridge`, `node_state` | `crates/storage/src/transactional.rs:81`, `:103-110` | State moves to keyed tables. `node_state` stays one local row |
| Read one whole value, check its tag, decode | `current_state_raw` `:1220-1237`, `ledger()` `:1245-1247`, `NodeStore::read_ledger` `crates/storage/src/lib.rs:478-486` | `get(namespace, id)` returning one entry. `read_ledger` does not exist on the new chain |
| Write whole values in the block's transaction | `write_current_state` `:3948-3965`, `insert_state_json` `:4029-4046`, `encode_json` `:4395` | Write the block's write set, staged nodes and root record in the same transaction |
| Size limits of 256 MiB | `MAX_CURRENT_STATE_BYTES` `:68`; `MAX_STATE_FILE_BYTES` `crates/storage/src/lib.rs:78`, checked by `validate_state_file_value_size` `:122-129` | Removed for state. Replaced by a size cap per entry (R21) and a cap on a block's write set (R19) |
| Integrity tag over each stored value | `authenticated_value` `:4304`, `decode_authenticated_value` `:4319` | Kept, per row |
| Whole-store integrity scan and checkpoint import | `verify_logical_integrity` `:2195`, `verify_and_mark_full_integrity` `:2800` | Gains the `verify-state` recomputation (R15) |

### 3.2 The state root

| What | Where | Change |
|---|---|---|
| The root: one SHA3-384 over one byte string built from everything, every list sorted on each call | `replicated_state_root_v2` `crates/node/src/state_commitment.rs:35-107`; `append_ledger_state` `:1284`; `append_shielded_state` `:2126`; `append_bridge_state` `:2219`; `append_governance_state` `:1122` | Replaced by the tree root of 2.3 and the header root of 2.5 |
| The fences inside the root, with certificates under commitment version 2 | `:1834-1841` | A fence is one entry without its certificate |
| Supply-cap check inside every root | `:44`, `verify_global_issued_asset_supply_caps` `:580-650`, `global_issued_asset_supply` `:651` | The running totals of R11; the whole-collection sum moves to `verify-state` |
| Native supply sum around replayed effects | `native_pft_live_total` `crates/node/src/block_replay_wallet.rs:3127`, used at `:2235`, `:2283`, `:2360` | The same |
| Legacy root variants kept for replaying the old chain | `state_commitment.rs:109-478`, `:1043`; chosen in `crates/node/src/storage_commit.rs:2033-2092` | Not carried. The new chain has one root function from block 1 |
| Root computed for the proposal, again for the commit, a third time by a voter | `crates/node/src/batch_snapshot.rs:52-61`; `storage_commit.rs:2114-2131`; the voter's rebuild at `crates/node/src/block_finality.rs:4504` | Once, staged, reused (R3) |
| In the block id and every vote | `crates/ordering_fast/src/consensus_v2.rs:348`, `:1459`; format `:1659`; legacy certificate `crates/node/src/consensus_artifacts.rs:1436` | Unchanged |

### 3.3 Readers outside the block path that depend on the root's form

| Reader | Where | What it needs | Change |
|---|---|---|---|
| Finality proof library and the egress guest | `crates/pfusdc_proofs/src/lib.rs:363`, `:436`, `:145`, `:208` | 48 bytes, equal to the committed block's | None |
| Lane-export proofs | `crates/pft_lane_proofs/src/lib.rs:82-110`, `:154`, `:204-206` | The same | None |
| Uniswap-receipt proofs | `crates/pftl_uniswap_proofs/src/lib.rs:343-346` | Exactly 48 bytes, hashed into a commitment | None |
| Public-value layouts | `crates/types/src/pfusdc_tier4_types.rs:1533`, `:1572`, `:1644`, `:1702` | A 96-hex field | None |
| Ethereum contracts | `crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol`, `ThresholdMintSettlementVerifier.sol`; `PFTLReceiptFinalityVerifierV1.sol` and `V2` | A 48-byte field in the first two; a non-zero 32-byte commitment to it in the receipt verifiers | None |
| Solana verifier | `solana/pfusdc-egress-verifier/src/values.rs:57` | A 48-byte field | None |
| Snapshot manifest, import and restore | `crates/types/src/core_chain.rs:873`; `crates/node/src/batch_snapshot.rs:1505-1549`, `:4059`, `:4105`; file list `crates/node/src/lifecycle_queries.rs:127-148` | Restored root equals the manifest's | New snapshot format (2.8) |
| Whole-chain replay | `verify_replayed_blocks_with_exports` `crates/node/src/block_replay_wallet.rs:2161`; `scripts/release-replay-check` | Each block's root | Re-executes with keyed state; ends with `verify-state` |
| Read summary of #491 | built `crates/node/src/rpc_read_summary.rs:133`, written from `crates/node/src/storage_commit.rs:2845`, read `:182` | Trusted only if its tip, root included, equals the tip record | Built from the entries `status` needs, read by key. It stays unsigned and outside the root |
| Wallet proxy, SDK, wallet | `wallet-proxy/rpc-routing.js:1467`; `crates/rpc_sdk/src/response_validation.rs:18-21` | A 96-hex string, compared between servers | None |

No reader outside the node proves a ledger entry against the PFTL state root today. Every exit is proven against a separate per-block root. So the new root breaks no deployed proof.

### 3.4 Whole-ledger reads and writes in the node

These are the call sites outside tests that a text search finds at `bdf79d75d`. A reader that reaches the ledger another way would not be in this list; the build check of R2 is what closes that gap. Inline test modules are left out. There are 89 lines that call `read_ledger()` in 32 files and 26 that name `read_fastpay_ledger(` in 9 files (the definition and import lines included). Each call decodes the whole ledger. Each becomes reads of the entries it uses.

| Group | Where (file: lines) | Becomes |
|---|---|---|
| Apply a finalized block | `batch_snapshot.rs`: 651, 1103 | The procedure of 2.7 |
| Build or rebuild a proposal; admit a transaction; prune the mempool | `mempool_proposals.rs`: 1309 (`admission_base_ledger`, called at 49, 224, 386, 563, 733, 810, 914, 1095, 1166, 3126), 1803, 3352, 3896, 4306, 4386, 4488, 4613 | Admission reads the sender's account and the entries the transaction names |
| The business view with pending fast-payment effects | `fastpay_recovery_node.rs`: 1262, 1280, 1305, 1325-1332, 2152, 2196, 3087, 3132, 3321 | A local overlay of entries for read calls and admission; the vote and certified-block paths of 2.7 |
| Scan every confirmed fence against the anchor index, several times per block | `fastpay_pre_state_effects_for_next_block`, `block_replay_wallet.rs`: 2894-2925 | A keyed list of fences not yet anchored |
| Scan every fence for an input | `owned_transfer_recovery.rs`: 726-741; capacity check 719-724 | One read of `fastpay_fenced_input`. The cap of 65,536 fences goes |
| Full ledger copy to a file after every commit | `storage_commit.rs`: 2788-2833 calling `write_fastpay_ledger_snapshot_sidecar`, `fastpay_recovery_node.rs`: 268 | Removed. Its reader reads by key |
| `status`, account, lines, assets, owned objects, fence status and other read calls | `lifecycle_queries.rs`: 852, 1366, 1948, 2072, 2244, 2442, 2674, 2800, 2951, 3171, 3211, 3233, 3486, 3538, 3704, 3735, 3851, 3919, 3955, 4235, 4366, 4405, 4428, 4483, 4529, 4573, 4636, 4710, 4755, 4799, 4818, 4866, 5539; `fastpay_recovery_node.rs`: 3282; `rpc_cli.rs`: 1403; `b23_facility_queries.rs`: 215, 316; `yolo_target_queries.rs`: 21 | One or a few keyed reads in one read transaction (R23) |
| Replay and history | `block_replay_wallet.rs`: 147, 1880, 2194; `history.rs`: 441 | Keyed execution, block by block |
| Shielded and Orchard actions | `shielded_batch_actions.rs`: 323, 433, 1421; `orchard_policy_actions.rs`: 743, 974, 1610, 1778, 2647; `private_action_admission.rs`: 705; `private_pool_snapshot_points.rs`: 195; `asset_orchard_pricing_reads.rs`: 140 | Keyed reads of nullifiers, anchors, balances |
| Bridges, NAV, vault | `market_bridge.rs`: 5, 72, 208, 462, 502, 919, 1230, 1502, 1522, 1566; `vault_bridge_workflows.rs`: 1069, 1627, 3218; `vault_bridge_conservation.rs`: 484; `pfusdc_tier4.rs`: 43, 242; `ethereum_checkpoint_signing.rs`: 72, 499; `ethereum_receipt_proof_builder.rs`: 47; `external_lane_checkpoint_source.rs`: 206; `external_lane_export_proof.rs`: 61 | Keyed reads of the route, bucket, deposit or receipt named |
| FastSwap and committees | `fastswap_control_signing.rs`: 85; `fastswap_service.rs`: 86, 267; `fastswap_committee_migration.rs`: 155; `fastpay_committee_prepare.rs`: 100, 459; `pftl_swap_service.rs`: 417, 748; `atomic_swap_rpc.rs`: 157, 394 | Keyed reads |
| The vote guard, before every vote | `storage_vote_guard.rs`: 110-118 read the ledger, governance, shielded, bridge and `validator_registry` values directly from the store, not through `read_ledger()` | A read of the root record and the tip. It only needs to know the state is present and current |
| Governance, certificates, migration | `governance.rs`: 97, 2806; `consensus_artifacts.rs`: 5102, 5173, 5241, 5301; `storage_migration.rs`: 247, 545 | Keyed reads. The migration to the transactional store is not needed on the new chain |
| Writers of the whole ledger | `storage_commit.rs`: 2788, 3049, 3206; `storage_migration.rs`: 328, 343, 352, 403, 412; `fastpay_recovery_node.rs`: 2955, 3069; `consensus_artifacts.rs`: 5117, 5188; `history.rs`: 658; `lifecycle_queries.rs`: 831, 868; `mempool_proposals.rs`: 19 | Every writer goes through the one commit of 2.7 with a write set |
| Execution on the in-memory lists | `crates/execution/src/entrypoints.rs` and the 29 other non-test files of `crates/execution/src`; lookups by scan in `market_nav_asset_types.rs`: 4371-4546 | Reads and writes through a state-view interface (slice 4). This is the largest part of the work |

## 4. Rules and threats

### 4.1 Rules

Each rule is written so a test can fail it. "Slice" is where its test lands. Rules R4, R5, R16 and the checks of R17 and R24, and parts of R1, R13 and R15, already have a test in slice 0 (6.1), on the prototype and not on the node. Rules R29 to R35, and the present text of R1, R8, R11, R14, R17 to R22 and R24 to R27, come from the security review of this spec.

**Work per block**

- **R1.** For a block that reads `r` and writes `k` entries on a store of `N`, the counted store reads, store writes and hash calls are each at most `c × (r + k) × D`, where `D` is the longest path the block touches, in 4-bit steps. `D` is at most 96. For keys nobody chose to collide, `D` is about `log16 N`: 6 at 11 million entries. A sender can make it longer for keys it creates (T2), which is why the block cap of R19 counts tree nodes and not entries. Test: counters at two sizes 64 times apart differ by at most 3 times for uniform keys; and a block of keys built to share 80 bits is charged by its real path length. (Slice 0 for the first half, then slice 5 on the node.)
- **R2.** Code on the block path can read one entry, write one entry, delete one entry, and read a bounded ordered range with a stated limit. It has no way to walk a namespace. Any bounded ordered scan over an index containing expirable records (such as `offer_book`) deletes expired records it encounters up to a fixed per-transaction bound and settles or refunds them deterministically, so expired entries cannot stall the scan (T16); index ordering and tie-breaking are canonical (R6, R33). Test: the state-view interface has no unbounded iterator; a build check finds no other access to the state tables from the execution and block-path modules; placing more than the scan limit of expired offers at the top of an offer book does not freeze matching, and repeated matching evicts them and reaches live offers. (Slice 4.)
- **R3.** A validator computes the state root of a block once. The commit uses the staged result. Test: a counter of root computations per committed block equals 1 on the proposer and on a voter. (Slice 5.)

**One root for one state**

- **R4.** The tree root is `T(all entries, 0)` of section 2.3. It is the same for the same set of entries whatever the order of writes, the number of blocks, earlier deleted entries, node heights and pruning. Test: random histories against `reference_root`. (Slice 0.)
- **R5.** Deleting an entry gives the root the state would have if the entry had never existed. Deleting an absent key changes no root and touches no tree node. Deleting every entry gives 48 zero bytes and leaves no node. Test: `deleting_everything_returns_the_empty_root` and `deleting_an_absent_key_touches_nothing`. (Slice 0.)
- **R6.** For every entry type there is one encoding. Decoding accepts only bytes that encoding produces: `encode(decode(b)) = b` for every accepted `b`. Committed bytes contain no JSON, no floating-point number and no map in unspecified order. Test: round-trip and rejection vectors per type; a fuzz target per decoder. (Slice 2.)
- **R7.** Within a namespace, different ids give different keys, and one logical record has one id. The namespace list is fixed at genesis. Test, on the public live snapshot: take the ledger with the certificate removed from every fence; convert it to entries and back; the result is the same ledger. The entries that have no source record (supply totals, fenced inputs, ordered batches) must equal their recomputation from the source records. (Slice 2.)
- **R8.** An entry is present or absent, and zero is a value. An entry is deleted only by a rule that names it. Each namespace states what creates an entry and what deletes it; an account and a trustline are not deleted for reaching zero. Test: per namespace; an account that reaches zero keeps its sequence and refuses a replayed transaction. (Slice 2.)
- **R9.** Every hash input begins with its tag byte: `0x00` leaf, `0x01` inner, `0x02` value, `0x03` key, `0x04` header root. Leaf and inner inputs are exactly 97 bytes. Bits and 4-bit steps of a key hash are taken most significant first. The header root's input is the bytes of 2.5. Test: vectors for each hash, for a tree of a few entries whose lone leaves sit at depths that are not multiples of 4, and for the header root; a second, independent implementation of `T` and `verify_proof` agrees on them. (Slice 1.)
- **R10.** `state_root` in the header is 48 bytes as 96 lowercase hex characters and is the value of section 2.5. It is in the block id and the vote bytes at the same places as today. Test: the consensus v2 vector tests with a tree-derived root. (Slice 5.)

**Totals and uniqueness**

- **R11.** Supply. For the native token, for each issued asset and for each asset family there is one supply entry. A block is invalid unless all of these hold for what it touches. (a) Each supply entry changes by exactly the sum of the changes of the balance-holding entries it covers in the write set. (b) **Native conservation is exact:** the native total after the block equals the native total before it minus the fees burned by the block's fast-payment pre-state effects (`crates/node/src/block_replay_wallet.rs:2767-2813`) and by the block's transaction receipts (`:3357-3381`), and is never above the genesis supply; nothing mints native tokens. (c) For a child series (non-empty `asset_family_id`), `supply_asset[id]` is at most its own `max_supply` and `supply_asset_family[family_id]` is at most the family root's `max_supply`; for a family root (empty `asset_family_id`), `supply_asset_family[id]` (the root plus all child series) is at most its `max_supply` (`crates/node/src/state_commitment.rs:601-628`). (d) Where an asset has a NAV record with `finalized_epoch > 0`, its supply (`supply_asset_family[id]` for a family root, `supply_asset[id]` for a child series) is at most that record's `circulating_supply` (`:631-641`); caps (c) and (d) are checked whenever a balance of the asset or family changes, or when the block changes `max_supply`, `circulating_supply` or `finalized_epoch`. The balance-holding kinds are exactly the collections today's sums walk (`native_pft_supply_breakdown`, `block_replay_wallet.rs:3131`; `global_issued_asset_supply`, `state_commitment.rs:651`; `issued_asset_supply`, `crates/execution/src/issued_asset_ledger_helpers.rs:1412-1630`; the custody inventory at `state_commitment.rs:760`), which include accounts, trustlines, escrows, offers (locked sell amounts and `reserve_paid`), owned objects, fast-lane reserves, asset bridge holds, NAV attestor bonds, NAV reserve-packet challenge bonds, vault-bridge deposit challenge bonds, external-lane native remainders, collected private fees, PFTL-Uniswap route and source custody, and both shielded pools' public reserves. Who may mint or burn an issued asset stays with each transaction's own rules. Test: per transaction type; a block that inflates a native balance and the native total together is refused; a block carrying a fee-bearing fast-payment pre-state effect reconciles exact native burn; a series mint past the family cap is refused; a NAV update that lowers circulating supply below the total (including on a family root) is refused. (Slice 4.)
- **R12.** Every "used before" check is one keyed read of an entry: fenced input, revealed input, anchored fast-payment effect, ordered batch id, late vote already carried, bridge deposit, NFT serial, nullifier, fast-lane claim. Test: each check's read count is constant at two store sizes. (Slice 4.)

**Storage**

- **R13.** The values, tree nodes, stale list and root record of a block, and the block and its receipts, commit in one durable transaction. After a kill at any point the store is entirely at block `h` or entirely at `h − 1`. Test: the existing crash fixture (`crates/storage/src/bin/transactional_crash_fixture.rs`) extended to the new tables. Slice 0 covers the weaker case: a refused or dropped block changes nothing. (Slice 3.)
- **R14.** On open, the root record must equal the stored finalized header at its height, or the node refuses to start. At the genesis height (`0`, or `F` if Q15 chooses continuing heights), before the first block, there is no finalized header: the root record must equal the header root computed from the genesis file's chain id, genesis hash, protocol version and genesis tree root. A normal start reads no state entry. Test: a store with an altered root record does not start, at the genesis height and later; start-up reads are counted. (Slice 3.)
- **R15.** `verify-state` recomputes the tree root from the entries alone, reading no tree node. It recomputes every supply total from the balances, every counter of R32 and every derived index, such as the fenced inputs and offer book, from its source entries. It compares all of them with the store. Test: a store with one altered value, one missing entry, one extra entry, one wrong total, one wrong counter or one missing index entry each fails. (Slice 0 has the root half as `recompute_root_from_entries`; slice 6.)
- **R16.** Pruning changes no root and no entry. After pruning through height `h`, the tree at every later height is complete. With `retain = 0`, the stored nodes are exactly the live tree. Test: node counts and roots before and after. (Slice 0.)

**Proofs**

- **R17.** `verify_proof` accepts a proof only if folding it gives the root. It returns "present" only for the leaf of the asked key. It returns "absent" only for an empty end, or for another key's leaf that agrees with the asked key on every bit of the path. There is one wire encoding (2.5), decoded strictly: more than 384 siblings, an end byte other than 0 or 1, a short input and any trailing byte are each refused. Test: presence, both kinds of absence, altered value, sibling, end, key and root, and each malformed encoding. (Slice 0 for the checks; slice 1 for the encoding.)
- **R18.** A proof is accepted outside a validator only against a root from a block with a checked finality certificate, with the expected chain id, genesis hash and protocol version. Consumers do not call `verify_proof` directly. They call `verify_entry_proof(header root, chain id, genesis hash, protocol version, namespace, id, value or absent, proof)`, which computes the key hash, the value hash and the header root itself. Test: in each consumer; a proof with any of the three identity values changed fails. (Slice 1 for the library; per consumer after.)

**Bounds**

- **R19.** A block has a maximum of counted tree-node writes and a maximum of value bytes written, both fixed at genesis. An entry counts as the length of its path, which is known when it is executed. A proposal over either maximum is invalid. Both maximums admit everything R29 can force into one block (R31). Test: a proposal over the tree-node cap (including one with fewer entries at 80-bit ground path depth) or over the value-bytes cap is refused. (Slice 5; the numbers are Q12.)
- **R20.** A fast-payment fence or reveal holds no certificate and no signature. It holds the certificate's digest and, as verified fields, every fact a later rule reads from the certificate (2.6). No rule on the block path reads a fast-payment certificate after its fence or reveal is written. Other signature-bearing records are outside this rule (Q18), though every entry must still obey R21. Test: the two entry types have no such field; a repeated recovery request, a recovery decision (including an equivocated lock with `conflicted_flag = true`) and a fence status each give today's answer on a validator that holds no certificate. (Slice 0b for the port, slice 2 for the bytes.)
- **R21.** Every namespace has a maximum value size, and no value is larger than 64 KiB. Multi-signature consensus records that stay in state (Q18) store per-signer votes or attestations as separate keyed rows rather than packing unbounded ML-DSA-87 signature arrays into one entry. Test: a larger value is refused at execution, not at commit. (Slice 2.)
- **R22.** Before the genesis file is made, every namespace states who may create an entry, what creating it costs, and what deletes it, and the costs are set for the new chain's supply. Today's costs are 10 to 20 atoms (`crates/execution/src/entrypoints.rs:137-148`), set for a chain of 1,000 PFT; on a chain of 100 billion PFT they price a permanent entry at nothing (T1). A fast payment pays for its fence and for each input even when it creates no net new object. The schedule is an input to genesis and the founder signs it (Q13). A namespace with neither a cost nor a cap is not merged, and the genesis file is not made without the schedule. Test: a build-time check verifies that every namespace in the registry names a creator rule and either a fee/reserve or a hard cap; genesis creation refuses a missing or unpriced fee schedule; a 1-in/1-out fast payment burns its per-fence and per-input fee. (Slice 2 for the table; the schedule gates slice 7.)

**Reads, sync, import**

- **R23.** A read call for one account, object or fence reads only that entry and the tip record, in one read transaction, so the answer belongs to one height. Test: a read counter for an account, object or fence RPC equals 2 reads (entry and tip) at two store sizes, and returns a consistent height and value under concurrent commits. (Slice 5.)
- **R24.** A snapshot manifest is accepted only if its chunk summaries fold, by the rule of 2.8, to the tree root of a header the receiver already trusts (R30). No count is used. A chunk is accepted only if its entries are strictly ascending by key hash, all under the chunk's 12-bit prefix, and match its summary with `T` taken at depth 12. Test: the forgeries of 2.8 (`snapshot_manifest_folds_to_the_root_and_forgeries_fail` in slice 0); a sync from three servers with one lying. (Slice 0 for the check; slice 6.)
- **R25.** The genesis file holds the import manifest's digest and the genesis tree root. No entry type has the chain id, the genesis hash or the protocol version as a field, and no entry of the genesis state is computed from the new chain's genesis hash; the import manifest does not contain it either. A node computes the tree root from the import set and refuses to start on any difference. Test: the entry types are checked for such fields at build time; the genesis tree root is unchanged when only the chain id in the genesis file changes. (Slice 2 and slice 7.)
- **R26.** The import creates and loses nothing, and changes no guard. For each issued asset and family, the sum over the source state at the freeze block equals the sum over the carried entries. For the native token, the source sum plus the allocations the genesis parameters name equals the new chain's supply; a balance waiting to be claimed is counted in it. Every record of the source state is accounted for: carried, rebuilt, or dropped by a rule that names its kind. `import-audit` derives the whole expected entry set itself, from the source state and the published rules, and compares it with the import set key by key. Test: on the dress rehearsal and on synthetic states; an import set with one dropped replay guard, nullifier, used serial or fenced input, one changed public key or sequence, one redirected balance, or an offer expired at `F` that stays open on the new chain's first block each fails the audit. (Slice 7.)

**What validity may read**

- **R27.** Whether a **certified** block is valid, and its result, are a function of the block, the entries at its parent and the genesis file. No rule on that path reads a block, receipt, certificate, index, local wall clock or file outside the entries. A validator may refuse to *vote* for a proposal on local grounds (R29, or local wall-clock drift); it may not apply a certified block differently. Test: two validators, one with full history and one restored from a snapshot with no history, replay the same certified blocks and reach the same roots, on a chain that includes a repeated batch id, a repeated fast-payment effect, a recovery decision for an old fence, a late vote for a block before the snapshot (including one across a recent validator-set change and one at the 64-block boundary), and a duplicate late vote. (Slice 5 and slice 6.)
- **R28.** A validator executes and votes on block `h + 1` only when block `h` is committed in its store. Test: a validator that is one block behind refuses to vote until it has caught up. (Slice 5.)

**Fast payments, limits, sync**

- **R29.** Given a proposal's sorted `fastpay_pre_state_effects` list `S` and a fixed per-block FastPay tree-node budget `B_fp`, a validator refuses to vote if any locally durable unanchored effect `e` it holds (not in `S`) either (a) conflicts with any effect or transaction in the proposal, or (b) satisfies `sum(cost(x) for x in S with x.lock_id < e.lock_id) + cost(e) <= B_fp` and fewer than `MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK` effects in `S` have `lock_id < e.lock_id` (where `cost(x)` is the deterministic tree-node count of applying `x`). Applying a certified block is not subject to this rule (R27). A validator that lost its speculative journal does not vote until its prior effects are anchored or past their recovery window (2.7, Q19). Test: with one validator holding a durable effect `e` that fits under `B_fp`, a proposal omitting `e` gets no vote; with a quorum holding `e`, no proposal omitting `e` (while space remains) or conflicting with `e` can certify; when two voters hold disjoint sets of effects whose union exceeds `B_fp`, a proposal packing earlier `lock_id`s up to `B_fp` without conflicting with later held effects receives votes and the remaining effects anchor in the next block; a certified block omitting a minority effect is applied and the effect rolled back. (Slice 5.)
- **R30.** A validator that syncs from a snapshot trusts the genesis file and one operator-supplied checkpoint (height and block id), and nothing else. A snapshot whose header's block id differs from the checkpoint is refused. The active validator set and their keys are read from the verified `governance_*` and `validator` entries, never from an unverified file. Test: a snapshot of a made-up chain, signed by made-up validators and internally consistent, is refused without the matching checkpoint; a checkpoint pointing to a header whose finality certificate does not verify against the imported active validator set is refused. (Slice 6.)
- **R31.** Limits agree. The largest value any admissible transaction or governance update can produce in any namespace (including multi-signature governance or bridge records, Q18) is within that namespace's cap (R21). The largest write set and worst-case tree-node writes of one admissible transaction, and of one admissible fast-payment effect at worst-case path depth, fit within the block cap (R19) and the FastPay budget `B_fp <= R19`, so R19 and R29 can never deadlock on ground-depth keys. Test: a build-time table of the constants, plus a test block carrying ground-depth fast-payment effects whose total exceeds `B_fp`. Today's constants fail this rule, and the genesis parameters must change them (2.2, Q12): 2,048 inputs per transfer (`crates/types/src/core_chain.rs:306`) make a fence of about 115 KiB even without next versions (164 KiB with them) and 4,105 writes for one transfer; 64 effects per block (`crates/types/src/fastpay_recovery_types.rs:52`) make 262,720 writes; a committee of up to 128 members (`:54`) with 2,592-byte ML-DSA-87 keys in one row is 324 KiB (332 KB). (Slice 2.)
- **R32.** Every cap that today's code enforces as the length of a collection, or as a count per owner, is a counter entry updated with the writes it counts. `verify-state` recomputes every counter. Test: each cap refuses at its limit with a constant number of reads. (Slice 0b lists them; slice 4.)
- **R33.** Different ids give different keys. A key component is fixed-width raw bytes or carries a 4-byte length. No key holds hex text. Test: two-component ids chosen to collide when joined without lengths give different keys; an upper-case hex id is refused at the boundary, not stored. (Slice 2.)
- **R34.** One process holds the state store open while the node runs. Read calls are served from read transactions in that process. Test: a staged root computed for a vote is the one committed; the store's cache is not emptied between blocks; concurrent RPC reads succeed from read transactions in the same process while blocks commit. (Slice 5.)
- **R35.** A proof for a past height is made only if that height is at or above `earliest_retained_height` and has a `root_by_height` row. The pruning transaction raises `earliest_retained_height` and deletes older `root_by_height` rows in the same transaction that deletes stale nodes. Test: after pruning through `h`, every key proves at `h + 1` and every request at `h` is refused before a node is read; a kill inside pruning leaves the mark, `root_by_height` and the nodes agreeing. (Slice 3.)

### 4.2 Threats

| # | What an attacker tries | Who | What stops it | Left open |
|---|---|---|---|---|
| T1 | **State bloat.** Create entries faster than they cost, until disks fill | Any sender | Nothing yet. R22 makes a fee schedule for the new supply a gate on genesis; R21 and R19 bound one value and one block | **Open, and it blocks genesis.** At today's constants on a 100 billion PFT chain, a permanent account of about 2.7 KB costs about 21 atoms, and a fast payment to oneself costs about 30 atoms and leaves a fence and a fenced input for ever. The review works that out to about 1,500 PFT to fill a 200 GB disk on every validator. Per-block work stays flat, so the attack costs disk, not block time. Fences are never deleted (Q3, Q13) |
| T2 | **Deep paths.** Choose keys whose hashes share a long prefix, to make their updates and proofs longer | Any sender who picks ids | Nothing prevents it; the harm is bounded and charged. Against a victim's key, `b` shared bits cost about `2^b` hash calls. Between two keys the same sender creates, `b` shared bits cost only about `2^(b/2)`, a birthday search: about 2^40 calls, cheap on graphics cards, give a pair sharing 80 bits, 20 steps deep where 6 is normal. A thousand such keys in one block are three to four times the tree work of a thousand ordinary ones. R19 counts tree nodes, so that block is three to four times smaller. R17 caps a proof at 384 siblings (18.4 KB) | A guest that checks proofs budgets for at least 96 siblings, not the mean of 24. The block cap is not chosen (Q12) |
| T3 | **Forge a proof of presence** | A server, a relayer | Collision resistance of the hash at 192 bits classical, about 128 quantum. The tags stop a leaf from being passed off as an inner node (R9) | A weakness in the chosen hash breaks every proof at once. There is no second hash |
| T4 | **Forge a proof of absence** for a present key | A server | The end of the path must be empty or another key's leaf on the same path (R17). An empty end where the real tree has a leaf folds to a different root | None known |
| T5 | **Replay a true proof**: from another chain, or from an old height | A relayer | R18 and the three conditions of 2.5. The header root binds the chain id, genesis hash and protocol version | Freshness is the consumer's rule. Each consumer must state one |
| T6 | **Make validators disagree** by a transaction whose result depends on encoding, order or platform | Any sender | R4 (order), R6 (one encoding), R2 (no unordered walk). Every voter recomputes the root, so a difference stops votes and cannot finalize two states | A difference is a stall, not a fork. Finding the cause needs both validators' entries; `verify-state` and a diff of entries by key-hash range are the tools |
| T7 | **A proposer lies about the root** | A validator | Each voter computes the root itself (2.7 steps 5 and 6). No voter trusts a root | Step 4 of #506 changes this: a lightweight validator trusts proofs, not its own state. Not in this spec |
| T8 | **A proposer builds a block that touches as many entries as possible** to slow the others | A validator | R19. The cost is linear in the cap, and the cap is known in advance | The cap is not chosen (Q12) |
| T9 | **Root mismatch on restart**: torn write, lost flush, damaged page | A crash, a bad disk | R13 (one transaction, two-phase commit), R14 (start-up check). On a read, the per-row tag: redb checks its page checksums in repair and integrity checks only | A device that reports a flush it did not do defeats R13. That is a hardware requirement on validators. A full repair of a 30 to 60 GB file takes minutes and misses N8; quick repair is set to avoid it after a clean crash |
| T10 | **Silent change of a stored value** | Someone with the validator's disk | The per-row tag, if the key is not also stolen. A block that reads the value gives a root the others reject. R15 finds it without waiting for a read | Between two runs of `verify-state`, an untouched changed value is not noticed. It cannot spread: the validator can only fail to agree |
| T11 | **A false snapshot**: wrong, missing or extra entries, a forged manifest, a made-up chain | A snapshot server | R24: the manifest fold uses no count, and each chunk is checked alone. R30: the header comes from the operator's checkpoint, not from the server | A wrong checkpoint is a wrong chain: the operator's source is trusted (2.10). Withholding chunks delays a sync |
| T12 | **A false import at genesis**: a changed balance, an added account, a dropped guard, a redirected claim | Whoever runs the import | R25 and R26. `import-audit` rebuilds the whole expected set from the public source, so a changed or missing record of any kind fails, not only a changed total. The genesis hash commits to the result | If nobody outside runs the audit, the checks are ours alone |
| T13 | **The pruner falls behind** and the file grows | Nobody: local, under sustained full blocks | The stale list bounds what the pruner must delete to what blocks replaced. Its length is a metric (2.7) | The pruner shares the one writer with block commits, and slice 0 found the separate pruning transaction took longer than the block's own commit (2,374 ms warm / 4,070 ms cold against 517–528 ms). It timed one pruning transaction after each block, not sustained load (6.2) |
| T14 | **Validators that hold different history disagree** on a certified block: one synced from a snapshot, one with every block | A sender who repeats an old batch id or effect, or carries a late vote for a block before the snapshot | R27: validity reads entries only. Four reads of history are known and moved into the state: batch id, anchored effect, the block-clock window, fast-payment certificates | The review found two of the four after I had looked. Slice 0b's survey must find every one; I do not claim the list is complete |
| T15 | **A proposer leaves out a fast payment that is already final for its user**, or includes a spend that conflicts with it | A validator | R29: every validator that applied the payment refuses to vote, and a quorum of appliers shares an honest validator with any quorum of voters | A validator that lost its journal cannot refuse (2.7, Q19) |
| T16 | **Expired offers placed at the top of a book** so that a bounded scan never reaches a live one | Any sender | A match deletes the expired offers it meets, up to a fixed number per transaction, so each attempt makes progress and the placer paid for each (Q9) | The offer-book index and its price encoding are not designed (slice 0b) |
| T17 | **Old orders come back to life at the reset**: an offer that expired at height 40,000 is open again on a chain that restarts at height 1 | Anyone who sees the stale price | The height rule of section 5.2: heights continue across the reset, or every height-bearing record is settled or rebased by a listed rule | The founder chooses which (Q15) |

## 5. The migration: import into a new genesis

A chain reset is planned. State is imported into the first state of the new chain. Nothing is converted in place. The [transition plan](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/03-validator-transition-plan.md) names this as its STEP 5, "Freeze and copy": the test chain stops at a named block, and every account, NAVCoin balance and lock is copied.

Today there is nothing to build on. A genesis has no account list: it makes one faucet account that holds the whole supply (`genesis_ledger_state`, `crates/node/src/lifecycle_queries.rs:952`; `Genesis`, `crates/types/src/core_chain.rs:350`).

### 5.1 The steps

- **STEP 1. Name the freeze block `F`** on the old chain, in advance.
- **STEP 2. Close fast payments by protocol, before `F`.** An export run on one copy of the store cannot see the other validators' journals, so "every journal is empty" cannot be checked from outside. It is made true by rule: the old chain's last committee accepts new fast-payment orders only up to a height `C`, with `C` plus the longest order validity plus the longest recovery window below `F`. By `F` every payment is anchored or past its recovery window so its decision can run before `F`. Because `fastpay_recovery_reveals` is append-only on the old chain, closed reveals (whose `lock_id` already has a terminal fence in `fastpay_version_fences`) are historical and not carried; the export refuses if any reveal has no matching terminal fence (an open reveal) or if any fence is undecided.
- **STEP 3. Finalize `F` and stop.** The validators make no block after `F`. The source of truth is block `F` with its finality certificate.
- **STEP 4. Verify the source.** On a copy of the store, `verify-blocks` replays every block to `F`. Its root must equal the header of `F`. This is today's replay check.
- **STEP 5. Export.** A new command, `state-export`, reads the four state values at `F` and the genesis parameters, and writes the **import set**: every entry of the new chain's first state, in key-hash order. It also writes the **import manifest**: the old chain id and genesis hash, `F`, the block id and state root of `F` with its certificate, the git commit of the exporter, the entry count and totals per namespace, the digest of the import set, and the new tree root.
- **STEP 6. Check** (5.3).
- **STEP 7. Make the genesis file.** It holds the manifest's digest and the **genesis tree root**, beside the new chain's parameters, the fee schedule (R22) and the first validator set. The genesis tree root is the tree root of 2.3 over the first state's entries. It is not a header root. The genesis hash is the hash of the genesis file, so it covers both.
- **STEP 8. Start.** Each validator loads the import set, builds its tree, and refuses to start unless its tree root equals the genesis file's (R25). The header root of the first state is then computed from the genesis hash and that tree root (2.5, R14).

**The order has no circle, and what keeps it so.** The tree root is computed first, from entries alone; then the genesis file, which names it; then the genesis hash; then the header root. That works only if nothing in the first state depends on the new genesis hash. Three things in today's types would break it, and each is changed (R25):

| Today | Where | In this design |
|---|---|---|
| The ordered-history commitment stores the genesis hash and hashes it into its first accumulator | `crates/storage/src/ordered_history.rs:18-47` | The `history_ordered` entry holds a count and an accumulator only. It is absent in the genesis state. The first block seeds the accumulator from the genesis file |
| A fast-payment committee stores chain identity and hashes `chain_id`, `genesis_hash` and `protocol_version` into `registry_root`; a FastSwap committee stores chain identity in its domain | `crates/types/src/fastpay_recovery_types.rs:137`, `:215`, `:223-257`; `crates/types/src/fastswap_types.rs:150` | Committee entries hold no chain identity, and new-chain `registry_root` is computed from epoch, window heights and member roster only (excluding chain identity, matching `FastSwapCommitteeV1::computed_root`). Verification binds chain identity from the genesis file |
| Governance and bridge records carry the old chain's genesis hash inside them | `crates/types/src/shielded_bridge_governance.rs:2362`, `:2388`, `:2432`, `:2505`, `:2542` | A carried record drops the field. Kept verbatim it would hold the old chain's hash and fail every check on the new one |

### 5.2 What is carried, exactly

`state-export` is a pure function of the old state at `F` and the genesis parameters. Run twice, it gives the same bytes. It has no clock, no network and no random input.

**It accounts for every field.** It takes each of the four state values apart field by field, in code that stops compiling when a field is added and not handled, as the root's own inventory does today (`crates/node/src/state_commitment.rs:766-830`). No collection can be left out by forgetting it. For each it does one of four things:

| Disposition | Meaning | Applies to (my recommendation; the list is the founder's to confirm, Q6) |
|---|---|---|
| **Carried** | One old record gives one entry with the same amounts and ids, re-encoded | Accounts (balance, sequence), asset definitions, trustlines, NFTs and used serials, owned objects, escrows, offers (including `reserve_paid`), NAV assets with their profiles and reserve records (including `nav_reserve_packets` challenge bonds), vault and fast-lane balances, holds, PFTL-Uniswap routes and custody, every bridge replay guard, governance settings in force. **And every collection that holds value**, including the six an earlier text left out: NAV attestor bonds, vault-bridge deposit challenge bonds, the external lanes' native remainders, collected private fees, PFTL-Uniswap source custody, and the post-quantum pool with its reserves |
| **Carried, reduced** | Carried without bytes that are evidence only, with the verified fields of 2.6 | Fast-payment fences. Closed historical reveals are dropped because their terminal fence is carried; no open reveal exists at `F` (STEP 2), so no `fastpay_reveal` is carried. The certificates stay in the old chain's public archive, bound by the digests |
| **Rebuilt** | Not copied; computed from carried entries or set by the genesis parameters | Supply totals and counters (computed once, here); the fenced-input index; the validator set and fast-payment committees (new keys, `registry_root` without chain identity); the recent-block window and ordered-batch ids (start empty). The ordered-history entry is absent |
| **Not carried** | Finished records that guard nothing | To be listed per namespace by its owner. I name none here: dropping a record that guards a replay mints money |

**Heights.** Many records name a block height: an offer's expiry, an escrow's finish-after and cancel-after, a reservation's expiry, NAV and vault-bridge challenge deadlines, governance activation and veto heights, committee windows, and carried fences' `decided_at_height` / `anchored_at_height`. An offer expires lazily: it stays marked open and is skipped once its expiry height has passed (`offer_is_expired`, `crates/execution/src/fees_offer_planning.rs:1190-1192`). If the new chain starts again at height 1 and such records are copied as they are, an offer that expired long ago is open again at its old price, an escrow that had matured is locked again, and `owned_fence_status_v3` refuses carried fences whose `anchored_at_height > tip.height` (`crates/node/src/fastpay_recovery_node.rs:3356`). There are two ways to prevent that, and the founder picks (Q15):

- **(a) Heights continue.** The genesis state is at height `F` and the new chain's first block is `F + 1`. Every height in every record keeps its meaning and nothing is rewritten. The node must accept a genesis height that is not zero (R14), which is a change in consensus code. This is the recommendation: no record can be missed.
- **(b) Heights restart at 1.** Then the export applies a rule to every height-bearing field, found by the same field-by-field code: an offer already expired at `F` is cancelled and its locked sell balance and `reserve_paid` refunded to its owner so supply stays exact; expired escrows and reservations are settled or refunded as the old chain would have; a future height `H` becomes `H − F`; an activation height already reached becomes 1; and carried fences record genesis-import height `0` with `owned_fence_status_v3` accepting `0` for genesis-carried fences. One missed field is a theft, a lock or a broken status check, so the audit of 5.3 checks each.

**Other decisions that gate the export.** Each is in section 7.

- **Account identity (Q5).** The Network P0s plan changes the signature scheme to ML-DSA-87 and proposes a new address length and hash. An address is not only on an account. Trustlines, escrows, offers, NFTs, bridge holds and attestor bonds name addresses, and an owned object names an ML-DSA-65 public key. Re-keying accounts alone orphans all of those. Any re-keying must therefore move every record that names an owner, in one export; must refuse two old owners that name the same new key; must count a balance waiting for a claim inside the native total, so that claiming mints nothing; and must bind a claim's signature to the new chain's id and genesis hash, so it cannot be replayed elsewhere. This needs its own spec with the signatures owner before the export is written.
- **The supply (Q7) and the fee schedule (Q13).** The test chain has 1,000 PFT. The new chain has 100 billion.
- **Private balances (Q4).** They cannot be read. Both pools are in scope: Orchard and the post-quantum pool.
- **Deposits in flight.** A deposit made on Ethereum, Arbitrum or Solana before `F` and not yet claimed must be claimable on the new chain exactly once. That needs the replay guards carried, which this design does, and the new chain's bridge to accept the old deposit contracts' events, which is the bridge owners' decision and is outside this spec.

### 5.3 How the import is verified

Four checks. Each can be run by someone who does not trust us, from public data.

1. **The source is the chain.** Replay the public snapshot of the old chain to `F` and compare the root with the manifest's and with the certificate (STEP 4).
2. **The import set is the export of that source.** Run `state-export` at the manifest's commit on the replayed store. The digest of the import set and the tree root must equal the manifest's, byte for byte. This shows the export can be repeated. It does not show the export is right: that is check 3.
3. **The import set is what the published rules say it must be.** A second program, `import-audit`, shares no code with the export. From the replayed source state and the rules of 5.2 it derives the whole expected entry set and compares it with the import set key by key (R26). That covers what a comparison of totals would miss: every replay guard, nullifier, used serial and fenced input is present; every public key and sequence is unchanged; every cap, governance setting and height is as the rules give it; every re-keyed owner matches a signed registration; no entry exists that the rules do not produce. It also checks the totals: each asset and family, and the native token with the named allocations.
4. **Each holder can check their own entries.** `state-export` writes, for each owner, a proof of every entry that names them, against the genesis tree root: account, trustlines, owned objects, escrows, offers, NFTs, holds, claims. A holder checks them with `verify_entry_proof` and the genesis file alone.

The dress rehearsal of the transition plan (its STEP 4) runs all of this on a copy first: export twice, audit, start a practice chain from it, run `verify-state`, then throw it away.

## 6. Implementation plan

### 6.1 Slices

Each slice ends in a pull request with its own tests and can be reviewed alone. Slices 1 to 3 change no code the node runs today, but they define consensus bytes (the tree and the encoding), so they get the same review as consensus code. Slices 4 and 5 are in execution and consensus, which Domagoj owns; they are planned with him (Q11). No slice carries dates.

**Nothing after slice 0b starts until slice 0b passes its exit criteria and is reviewed.** Slice 0b is the go/no-go gate for slices 1 to 7. On a dedicated 4-vCPU / 8 GB / local NVMe validator machine (decision 8) at 11 million entries plus `fastpay_fenced_input` entries (~21 million entries total), with tree nodes authenticated by `Child.hash` (no redundant tree-node HMAC) and batched level-by-level reads:

- **Keep `redb` at the chosen block cap `W`** only if sustained back-to-back `W`-write blocks (including concurrent deferred pruning at `retain = 1,024`, block/receipt writes, and no unbounded growth of the stale list) stay within the founder's approved N1 median latency and disk fits within decision 8's 200 GB budget (with history policy).
- **Replace `redb` with a WAL/LSM engine (Q2)** (or raise decision 8's RAM/disk floor, Q16) if `redb` cannot sustain the minimum viable block cap `W` within N1 without the stale list falling behind.
- **Stop and redesign** if the slice 0b survey or spike finds an execution path that cannot run within R2/R27 without a state-root change.

| Slice | What | Proves | Tested by |
|---|---|---|---|
| **0 (done here)** | Prototype crate `crates/state_tree_prototype` and its benchmark | The direction of the performance claim: counted work per block against the store's size; proof size; a snapshot manifest that cannot be forged. Not a validator's timings | 12 tests, listed below; the benchmark of 6.2 |
| **0b (next)** | The risk first. (i) A survey of every execution, governance, shielded and bridge apply path, and of the vote and certified-block checks, for: ordered reads; whole-collection walks and length caps; reads of history or of any file outside the state; signature-bearing records and what reads each signature. (ii) A spike that ports the plain transfer, the fast payment and both recovery paths to keyed reads on the prototype, without certificates in the fence or reveal. (iii) The offer-book index and its price encoding. (iv) The benchmark on a machine of decision 8 (4 processors, 8 GB, local NVMe SSD), cold, with sustained back-to-back blocks, the pruner running, the fenced-input entries, the block and receipt writes, keys built to share long prefixes, batched level-by-level reads, and tree nodes authenticated by `Child.hash` rather than redundant HMAC-SHA3-384 | Whether execution fits keyed reads at all; that R27's list is complete; R20's port; the engine and the budgets (Q2, Q12, Q16) | The survey as tables with file and line; the spike's receipts equal today's on the live blocks of those families, and the recovery tests pass on a store with no certificates; the benchmark's data |
| 1 | The production tree crate: storage interface, staged update with level-by-level reads, proofs, the manifest fold; `verify_entry_proof` as a separate crate with no storage and no standard library, for guests and the wallet. The hash is fixed at build time | R4, R5, R9, R17, R18, R24, R35 | Differential tests against `reference_root`; fuzzing of update, verify and the wire decoder; hash vectors; a guest build that checks one proof and reports its cycle count for both hashes |
| 2 | The entry codec, the key framing and the namespace table for every field of the ledger, governance, shielded and bridge state; the limits table | R6, R7, R8, R20, R21, R22 (table), R25, R31, R33 | The round trip of R7 on the public live snapshot; rejection vectors; a fuzz target per decoder; the build-time checks of R25 and R31 |
| 3 | The keyed tables in `crates/storage`: one transaction per block, start-up check, `root_by_height` and the retained-height mark | R13, R14, R35 | The crash fixture on the new tables; an altered root record refuses to start |
| 4 | Execution on a state-view interface, one transaction family at a time. The interface has two implementations: today's `LedgerState` and the keyed store | R2, R11, R12, R32 | Shadow run: all 2,259 blocks of the live chain through both implementations. Receipts must be equal block by block. The changed entries must be equal after the projection of R7, with the listed differences: certificate bytes, the derived entries and counters. The live chain does not use every transaction type, so each family the 2,259 blocks do not cover gets generated cases |
| 5 | The node on the new chain's protocol version: one process owning the store; the vote path and the certified-block path of 2.7; staged root; reads by key; the whole-ledger reads of 3.4 removed | R1, R3, R10, R19, R23, R27, R28, R29, R34 | Counters per block at two ledger sizes; a local six-validator network with a proposer that omits a held fast payment; the consensus vector tests |
| 6 | Snapshot and sync in chunks from a checkpoint; `verify-state` | R15, R24, R27, R30 | A sync from three servers with one lying; a made-up chain without the checkpoint; altered stores; a snapshot-synced validator against a full one |
| 7 | `state-export`, `import-audit`, genesis with an import. Gated on the fee schedule (Q13), the height rule (Q15) and the identity spec (Q5) | R22 (schedule), R25, R26 | Synthetic states; the public live snapshot; each tampering of R26; the dress rehearsal |
| 8 | Qualification on validator machines at 6 and 16 validators with 1 million accounts and 10 million fast payments | N1 to N9 | The numbers of section 1, on the machine of decision 8 |

**Slice 0's tests** (`crates/state_tree_prototype/src/tests.rs`), all passing with SHA3-384 and again when built with the `sha-384` feature:

| Test | Rule |
|---|---|
| `incremental_root_equals_the_root_of_the_whole_set_after_every_block` | R4, R16 |
| `root_does_not_depend_on_order_batching_or_history` | R4 |
| `a_tree_kept_in_place_has_the_same_roots` | R4: the root does not depend on how nodes are stored |
| `deleting_everything_returns_the_empty_root` | R5 |
| `deleting_an_absent_key_touches_nothing` | R5; found by the review as a fault of the first prototype |
| `proofs_hold_and_tampered_proofs_fail` | R17 |
| `snapshot_manifest_folds_to_the_root_and_forgeries_fail` | R24 |
| `a_row_changed_on_disk_fails_its_integrity_tag` | the per-row tag of 2.2 and 2.9 |
| `root_and_entries_survive_a_reopen` | R13 in part, R15 in part |
| `a_block_out_of_sequence_changes_nothing` | R13 in part |
| `pruning_removes_exactly_the_replaced_nodes` | R16, in the block and in a transaction of its own |
| `work_per_block_grows_with_the_logarithm_of_the_store_not_its_size` | R1 for uniform keys |

### 6.2 Slice 0 results

The program is `state-tree-bench` in `crates/state_tree_prototype`. The data, machine record and exact commands are in `benchmarks/ledger-state-by-key-v1/`.

**What ran.** One redb store, grown through four sizes. Each size has one account (2,000 bytes) for ten fast-payment entries (840 bytes): the live sizes of an account and of a fence without its certificate. The largest size is 1 million accounts and 10 million fast-payment entries. At each size, 30 blocks ran for each of three block sizes (10, 100, 1,000 writes; half change an existing account, a quarter change an existing fast-payment entry, a quarter add new entries). Following the security review, every durable commit uses the node's real settings (`Durability::Immediate`, `set_two_phase_commit(true)`, `set_quick_repair(true)`), every stored entry and tree node carries a 49-byte integrity envelope (version byte + HMAC-SHA3-384, checked on every read), the hash is fixed at build time, medians are true medians of 30 blocks, and deferred pruning is measured after 1,024 untimed warmup blocks of 1,000 writes (`--retain 1024`) so the pruner deletes 1,024-block-old nodes (4,414 to 4,424 nodes per pruning transaction, recorded in `blocks.tsv`). Cache: 1 GiB.

**The machine and disk.** A shared 32-thread AMD EPYC server with 122 GB of memory under heavy concurrent load (load average 12 to 66), not pinned to a core. All data directories were placed on the server's attached cloud volume (`ext4`) to keep 30+ GB stores off the root disk. An attached cloud volume commits and serves random cold reads slower than a local NVMe validator SSD. This is not a validator machine, and each configuration ran once.

**Time per block, median of 30 (milliseconds), attached cloud volume, pruning inside the block, one tree version kept:**

| Entries in the store | Writes per block | Read the entries | Write values, hash keys and values | Update tree and root | Prune replaced nodes | Durable commit (2PC) | Sum | Worst block | Hash calls | Tree nodes written |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11,000 | 10 | 0.12 | 0.27 | 0.84 | 0.22 | 18.49 | 20.5 | 39.9 | 346 | 40 |
| 110,000 | 10 | 0.14 | 0.31 | 1.27 | 0.41 | 31.45 | 33.9 | 497.7 | 470 | 49 |
| 1,100,000 | 10 | 0.72 | 0.31 | 1.56 | 0.57 | 34.78 | 39.1 | 188.9 | 600 | 56 |
| **11,000,000** | **10** | 6.81 | 0.28 | 4.84 | 0.70 | 49.87 | **61.8** | 78.9 | 708 | 64 |
| 11,000 | 100 | 1.06 | 5.50 | 9.14 | 1.25 | 85.12 | 106.1 | 162.6 | 2,166 | 311 |
| 110,000 | 100 | 1.14 | 4.53 | 12.05 | 2.39 | 116.67 | 151.2 | 545.3 | 3,452 | 402 |
| 1,100,000 | 100 | 2.08 | 6.53 | 14.76 | 3.89 | 182.92 | 214.6 | 282.9 | 4,658 | 480 |
| **11,000,000** | **100** | 52.72 | 2.62 | 40.49 | 6.10 | 227.31 | **328.0** | 1,092.1 | 5,862 | 558 |
| 11,000 | 1,000 | 19.53 | 36.25 | 40.02 | 8.57 | 387.12 | 496.8 | 645.0 | 11,219 | 2,242 |
| 110,000 | 1,000 | 12.01 | 29.36 | 60.45 | 15.40 | 858.83 | 1,011.0 | 1,717.3 | 22,092 | 3,158 |
| 1,100,000 | 1,000 | 16.72 | 30.37 | 82.63 | 22.85 | 1,261.55 | 1,410.7 | 2,086.0 | 34,101 | 3,955 |
| **11,000,000** | **1,000** | 563.78 | 34.52 | 454.43 | 67.97 | 1,706.06 | **2,775.7** | 3,475.6 | 45,946 | 4,751 |

**Proofs, size on disk, and today's method on the same store:**

| Entries at the start of the stage | Database file | Tree nodes | Proof siblings, mean (largest of 400) | Proof bytes, mean (largest) | Check one proof | One hash pass over every entry, with each row's tag checked |
|---:|---:|---:|---:|---:|---:|---:|
| 11,000 | 0.07 GB | 25,959 | 14.9 (25) | 801 (1,299) | 10.3 µs | 0.32 s over 19,310 entries, 19.5 MB |
| 110,000 | 0.54 GB | 164,773 | 17.4 (28) | 922 (1,443) | 12.3 µs | 5.6 s over 118,310 entries, 119.8 MB |
| 1,100,000 | 4.39 GB | 1,514,739 | 20.7 (27) | 1,077 (1,395) | 9.7 µs | 16.8 s over 1,108,310 entries, 1,122.0 MB |
| 11,000,000 | 32.91 GB | 14,721,863 | 24.0 (35) | 1,236 (1,779) | 17.0 µs | 1,533.0 s (25.6 min) over 11,008,310 entries, 11,144.4 MB |

**At 11,000,000 entries with 1,024 tree versions retained** (Q8, attached cloud volume, median of 30 blocks, milliseconds). Before timing, 1,024 untimed warmup blocks of 1,000 writes were applied without pruning (flushing durably every 64 blocks and on block 1,024), adding 4.65 million stale tree nodes (19,367,564 total nodes). Each timed block is followed by a separate durable 2PC pruning transaction that deletes the ~4,414 to 4,424 nodes replaced by a 1,000-write warmup block 1,024 blocks earlier (which is why even the 10-write and 100-write rows prune ~4,420 old nodes). "Cold" means the operating system was told (`posix_fadvise(POSIX_FADV_DONTNEED)`) to drop its cached pages of `state.redb` before every block and again before every pruning transaction; redb's own 1 GiB cache stayed.

| Run | Writes per block | Read the entries | Write values | Update tree and root | Durable commit (2PC) | Block sum | Worst block | Pruning transaction after the block (~4,420 old nodes) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Warm, `retain = 1,024` | 10 | 2.23 | 0.45 | 3.39 | 22.96 | 29.2 | 111.9 | 1,169.8 |
| | 100 | 72.32 | 3.56 | 96.47 | 67.24 | 251.5 | 1,119.4 | 2,267.5 |
| | 1,000 | 608.35 | 31.68 | 842.10 | 517.22 | **2,032.4** | 3,216.4 | **2,373.8** |
| Cold, `retain = 1,024` | 10 | 22.96 | 0.42 | 65.05 | 25.67 | 146.3 | 306.9 | 4,326.0 |
| | 100 | 213.29 | 4.11 | 363.88 | 60.48 | 665.1 | 1,287.8 | 3,399.1 |
| | 1,000 | 1,427.41 | 26.78 | 2,418.66 | 528.09 | **4,451.8** | 6,144.9 | **4,070.4** |

The database file with 1,024 versions retained measured 32.19 GB (19,367,564 tree nodes warm; 19,131,662 after the cold run) against 32.91 GB (14,721,863 nodes) immediately after bulk load, because free B-tree pages left by the bulk load absorbed the 4.65 million retained stale nodes.

**Comparisons at 1,100,000 entries, 1,000 writes per block, pruning inside the block, attached cloud volume:**

| Run | Read | Write values, hash and seal | Update tree and root | Prune | Durable commit (2PC) | Block sum | Worst block |
|---|---:|---:|---:|---:|---:|---:|---:|
| Main run: SHA3-384, versioned, prune in block | 16.72 | 30.37 | 82.63 | 22.85 | 1,261.55 | 1,410.7 | 2,086.0 |
| SHA-384 in place of SHA3-384 (`--features sha-384`) | 28.28 | 49.90 | 157.30 | 49.95 | 1,445.63 | 1,775.0 | 4,000.9 |
| One tree version kept in place (nothing to prune) | 15.69 | 31.12 | 95.08 | 0.00 | 1,169.77 | 1,340.3 | 2,082.2 |

**What the numbers say.**

- **Counted work follows the claim.** Over a hundred-fold growth in entries (110,000 to 11 million), a block of 1,000 writes made 2.08 times the hash calls (22,092 to 45,946) and wrote 1.50 times the tree nodes (3,158 to 4,751). Today's flat hash pass (checking per-row tags) went from 5.6 s to 1,533.0 s (25.6 minutes) over 11.14 GB.
- **The per-block time budgets (N1 = 250 ms, N2 = 20 ms) are missed by an order of magnitude.** At 11 million entries and 1,000 writes, median block time was 2,775.7 ms with pruning inside the block; with `retain = 1,024` and deferred pruning it was 2,032.4 ms plus 2,373.8 ms for pruning warm (4,406.2 ms combined), and 4,451.8 ms plus 4,070.4 ms cold (8,522.2 ms combined). Even 10 writes missed N2 (61.8 ms pruning in block; 29.2 ms warm / 146.3 ms cold with deferred pruning).
- **Four costs compound in these numbers, and the benchmark does not isolate them separately:**
  1. **Attached cloud volume and shared-host load.** Every run used an attached cloud volume under load averages of 12 to 66. That explains why even the SHA-384 run was slower than the main SHA3-384 run in every column, including columns (`read`, `prune`, `commit`) that do not use the tree hash. Local NVMe on an idle validator is expected to reduce commit and cold-read latency substantially, but slice 0 did not measure it.
  2. **Per-row HMAC-SHA3-384 on tree nodes.** The prototype applies HMAC-SHA3-384 to every tree-node read and write (roughly 9,500 node reads and writes per 1,000-write block) on top of the tree's own hashes. Because tree nodes are already authenticated by their parent's `Child.hash`, removing HMAC envelopes from `tree_nodes_v0` (keeping per-row HMAC on `state_v0` only) is a concrete hypothesis for slice 0b to measure; the saving was not isolated here.
  3. **redb's copy-on-write random-page commits and single-writer pruning.** Deferring pruning cut the block's own commit from 1,706 ms to 517 ms, because deleting ~4,420 stale nodes moved out of the block, but the separate pruning transaction took 2,374 ms warm and 4,070 ms cold. Because redb has one writer, sustained full blocks must absorb both transactions (2.7 step 9). Keeping one tree version in place (`in-place`: 1,340 ms against 1,411 ms at 1.1M) gave only a 5% difference while giving up deferred pruning and historical proofs.
  4. **Serial queue-depth-1 cold reads.** With the OS cache dropped on a 32.2 GB store, serial reads took 1,427 ms for 1,000 values and 2,419 ms for ~4,800 tree nodes. Batched level-by-level reads (2.7 step 5), caching inner hashes per 16-way node, and pinning upper tree levels in RAM are required on an 8 GB validator and must be measured in slice 0b.
- **What has to change to meet a per-block budget.** Slice 0b must test the cleaned prototype (no tree-node HMAC, batched reads, realistic ~21M entries with fenced inputs) on a real 4-vCPU / 8 GB / local NVMe validator under sustained load, and then choose one path: keep redb with a lower block write cap or higher N1 budget (Q12), or move state and tree to a WAL/LSM engine with a single sequential WAL fsync per block and async compaction (Q2), optionally with more validator memory (Q16).
- **Proofs remain small and fast.** At 11 million entries, a proof averages 24.0 siblings (1,236 bytes; largest of 400: 35 siblings, 1,779 bytes) and checks in 17.0 µs (SHA3-384). At 1.1 million entries (same store size for both hashes), proof verification took 9.7 µs for SHA3-384 and 10.1 µs for SHA-384.
- **Bulk load and peak memory.** Loading 9.9 million entries (1.1M to 11M) with per-row tags took 2,298.4 s (38.3 minutes, about 4,300 entries/s), and peak RSS was 1.87 GB (1,865,732 KiB) with the 1 GiB redb cache.

**Against the targets of section 1.** N1 and N2 are missed across every configuration. N3, N5 and N6 are met. N9 is at risk: the prototype file is 32.91 GB (32.19 GB with `retain = 1,024`), but adding `fastpay_fenced_input` entries and leaf keys is estimated at 55–60+ GB against the 60 GB limit before block history. N4 and N8 need the node. For N7, process RSS stayed between 1.09 and 1.87 GB with the 1 GiB cache set.

**How the prototype differs from the design.** It hashes key bytes without a separate namespace field. It has no header root. It writes tree nodes directly inside the block's transaction instead of staging them. It reads entries and nodes serially (queue depth 1), not level-by-level in parallel (2.7 step 5). It puts HMAC-SHA3-384 on tree nodes as well as entries, whereas the design authenticates tree nodes against `Child.hash` (2.2, 2.9). It recomputes all 15 inner positions of every 16-way node it touches. It has no `fastpay_fenced_input` entries (+10M entries for 10M fast payments). A leaf node does not hold its key. Its values are random bytes. It has no execution, no signatures and no network, and its block's transaction holds no block, receipt or history index.

## 7. Open questions for the founder

Q1 to Q12 are the questions of the first text (eight recommendations were revised after security review). Q13 to Q19 are new. Each row names the slice the decision gates so the founder can answer immediate architectural gates separately from late genesis gates.

| # | Blocks | Question | Recommendation |
|---|---|---|---|
| Q1 | Slice 1 (lock) | **Which 48-byte hash for the tree?** | The same one the chain uses for block roots: one decision, in the Network P0s plan. Do not lock it before slice 1 reports the SP1 cycle cost of one proof under each. The review reads SP1 6.x as accelerating SHA-256 and Keccak (covering SHA3-384), not the 64-bit rounds of SHA-384; measure before locking |
| Q2 | Slice 1 / 3 (decided at 0b) | **Keep redb, or move the state tables to a WAL/LSM engine?** | Decide from slice 0b's validator-machine numbers before building slice 3 tables or crash harnesses. Either adjust the block cap and N1 to what redb sustains (Q12, Q16), or move state and tree to a WAL/LSM engine with its own crash model and audit |
| Q3 | Slice 7 (genesis) | **Do fast-payment fences live forever, and who keeps the certificates?** | Before genesis: set per-fence and per-input fees (Q13), and either adopt a deletion rule from the fast-payment owner or decide explicitly that fences are permanent and priced as such. Validators may prune certificates; the foundation archive keeps them |
| Q4 | Slice 2 / 7 | **Private balances at the reset.** | Carry the post-quantum pool whole as keyed entries. For Orchard, decide first whether a non-post-quantum pool belongs on the new chain; if not, holders exit before the freeze and `state-export` refuses a non-empty Orchard pool |
| Q5 | Slice 7 (genesis) | **Account identity across the reset,** if the signature scheme and address format change | Write a separate spec with the signatures owner before the export is built, meeting the four conditions of 5.2 (move every owner-referencing namespace together; forbid duplicate destination addresses; count unclaimed balances in supply; bind claims to the new chain). If not ready, keep ML-DSA-65 keys and today's addresses valid for existing owners |
| Q6 | Slice 7 (genesis) | **Which records are carried and which are dropped.** | Follow the table of 5.2 enforced field by field by the compiler. Carry everything unless its owner proves it holds no value and guards no replay |
| Q7 | Slice 7 (genesis) | **The native supply** (1,000 PFT placeholder to 100 billion PFT) | Carry every balance atom for atom; put the remainder into accounts named in the genesis parameters. `import-audit` checks carried balances plus named allocations equal the new supply. Decide together with Q13 |
| Q8 | Slice 3 (default) | **How many past heights can a validator prove against?** | 1,024 blocks by default, a local setting. A prover needing older state runs with a larger window. No archive role in the first release |
| Q9 | Slice 0b / 2 | **Ordered scans** such as the best offer in a book have no proof in a tree over hashed keys | For v1: an `offer_book` index in state, a bounded scan, and deterministic eviction of expired offers met during scan (R2, T16). Decide before slice 2 whether lightweight validators will ever need provable order books, since changing the index later changes the state root |
| Q10 | Slice 2 / 5 | **The batch-id check.** | Bind the batch id to its parent block and height from the first block (Domagoj's area) so repeats are impossible and no `ordered_batch` namespace is needed (avoiding 31.5 million permanent entries/year on an empty chain). Otherwise keep `ordered_batch` so R27 holds |
| Q11 | Slice 4 / 5 | **Who builds slices 4 and 5?** | Domagoj owns the design of both; agents build under his review. Nothing after slice 0b starts until slice 0b passes its exit criteria and is reviewed |
| Q12 | Slice 2 / 5 (decided at 0b) | **The budgets** N1 and N2, the block cap of R19, and the fast-payment limits of R31 | Set them together from slice 0b's validator-machine numbers. Starting proposal: at most 64 inputs per fast payment instead of 2,048, committee members as separate rows, and R19/B_fp sized to what the chosen storage engine sustains within N1 (if keeping redb, lowering the block write cap or raising N1 rather than claiming 1,000 writes in 250 ms) |
| Q13 | Slice 7 (genesis) | **The fee and reserve schedule for a 100 billion PFT supply.** Who sets and signs R22? | The founder signs off a schedule pricing permanent state bytes so disk exhaustion costs a stated share of supply. Without it no genesis file is made |
| Q14 | Slice 6 | **What a syncing validator trusts.** | The genesis file plus an operator-supplied recent checkpoint published by the foundation and validators (2.10, R30). Do not build a genesis-to-tip epoch-transition light client now: it does not remove weak subjectivity |
| Q15 | Slice 2 / 5 / 7 | **Block heights across the reset:** continue from `F + 1`, or restart at 1 and rewrite height-bearing records | Continue from `F + 1` (5.2). Requires consensus code to accept a non-zero genesis height (R14), and avoids missing any height-bearing record |
| Q16 | Slice 0b | **The validator machine against throughput.** Decision 8 is 4 vCPU, 8 GB RAM, 200 GB SSD | Keep decision 8 provisional until slice 0b, then pick together with Q2 and Q12: lower block cap on decision 8 hardware, higher RAM/disk floor, or a WAL/LSM engine |
| Q17 | Slice 5 | **One process, or several taking turns on the store.** | One validator daemon holds the store open and serves RPC reads from concurrent read transactions (R34). Multi-process leasing breaks root staging, cache warmth and deferred pruning |
| Q18 | Slice 0b / 2 | **How far "no signatures in state" goes** beyond fences and reveals | For v1, R20 applies to fences and reveals only. Slice 0b audits governance amendments, NAV packets, vault deposits, and fast-lane permits/checkpoints; slice 2 either strips post-finality signatures into digests or stores per-signer votes/attestations as separate keyed rows under R21/R31 |
| Q19 | Slice 5 | **A validator that lost its fast-payment journal:** may it vote? | Not until every payment it could have applied before the loss is anchored or past its recovery window (2.7, R29). The fast-payment owner confirms or replaces this rule |

## 8. Assumptions, what changed after review, and what I am unsure of

**Assumed:**

- The reset happens and the new chain starts at a new genesis. If state had to be converted on the live chain, section 5 does not apply and a second root function would have to be kept for replay.
- Validators hold the full state. Lightweight validators come later and are not designed here.
- The header keeps one `state_root` field of 48 bytes.
- Validators have local solid-state disks that flush honestly.
- An operator can get a recent checkpoint from a source they trust (2.10).

**What the security review changed.** Each of its findings was checked against the code it cites. All ten blockers hold.

| Finding | What was wrong in the first text | Now |
|---|---|---|
| B1 | A voter set its own fast-payment effects aside, so a proposer could leave out a final payment | Voting and applying a certified block are separate paths (2.7, R27, R29) |
| B2 | The block clock and late votes read 64 blocks of history | The window is state (2.6, `recent_block`, `late_vote_seen`) |
| B3 | Dropping certificates broke recovery and the signed fence status | Fences and reveals keep verified fields; recovery executes from the request's signed order (2.6, R20) |
| B4 | A snapshot manifest folded by counts could be forged for any root | Three-state summaries, no counts; implemented and tested in slice 0 (2.8, R24) |
| B5 | Sync relied on a follower path that does not exist | A stated trust root: genesis file and an operator's checkpoint (2.10, R30) |
| B6 | The genesis hash was still inside three kinds of entry | No entry type holds chain identity (5.1, R25) |
| B7 | The supply rule allowed native minting up to burned fees and dropped two caps | Exact conservation, family totals, the NAV cap (R11) |
| B8 | The import left out six collections that hold value, revived expired offers, re-keyed accounts only, and audited totals only | Field-by-field export, a height rule, conditions on re-keying, a full audit (section 5, R26) |
| B9 | Size and write limits were below what today's fast-payment limits can produce | A coherence rule and changed limits (R31, Q12) |
| B10 | Fees price a permanent entry at nothing on the new supply; key grinding was understated | A fee schedule gates genesis; the work bound and the block cap count path length (R1, R19, R22, T1, T2) |
| S1 to S8 | Counters and the offer book; the reach of R20; key framing and deletion; the benchmark's settings; one process; past-height proofs; proof decoding; two inventory gaps | R32, T16, Q9; Q18; R33, R8; section 6.2; R34; R35, R14; R17, R18; 2.2 and 3.4 |
| Review notes 1–6 | redb's checksums; two prototype faults; benchmark notes; SP1 and domains; object uniqueness | 2.2 and T9; fixed in the prototype; fixed in the benchmark files; Q1 and item 5 below; 2.2 |

**Unsure of, in order of how much it matters:**

1. **Execution moved to keyed reads is the risk, not the tree.** Over 115 whole-ledger call sites (3.4) and every execution path change. No transaction type has been ported yet.
2. **The fast-payment changes are unreviewed by their owner.** The recovery path without certificates (2.6), the journal rule (2.7), `registry_root` excluding chain identity (5.1) and the limits of R31 are in Domagoj's area. Each is a design proposal until he has read it.
3. **Whether R27's list is complete.** Two history reads were found in the first text and two more in the review. Slice 0b's survey is the control, not a manual reading.
4. **A validator's memory and disk.** Slice 0 ran on a shared 122 GB server (with data on its attached cloud volume, not a local validator SSD). A validator has 8 GB and a local SSD. The cold rows of 6.2 drop the operating system's cache; they are not an 8 GB machine. No target of section 1 is shown for a validator.
5. **SP1 cost** of a 48-byte proof under either hash is not measured. The review reads SP1 6.x as accelerating Keccak and SHA-256 but not SHA-384 (Q1). The prototype uses `sha3` 0.11 where the guests patch 0.10.8. `hash_bytes` (`crates/crypto_provider/src/lib.rs:238-244`) should refuse an empty domain, so that no domain-tagged hash can start with one of the tree's tag bytes.
6. **Ordered reads and the offer book.** Not surveyed, not designed (Q9, T16).
7. **The key of each namespace** beyond the main ones in 2.2, and that every list has a unique id today.
8. **redb's checksum behaviour** is the review's reading of redb's source (`redb-4.2.0/src/db.rs` and `tree_store/btree.rs`), not independently re-read here. (The `1,500 PFT` bloat arithmetic of T1 and `next_versions == version + 1` in `fastpay_recovery_types.rs:1529-1542` were verified directly against the code.)

**Not done in this work:**

- No node code was changed. Nothing here ran in a validator.
- The benchmark was not run on a validator-class machine, not pinned to a core, and the server was busy with other work.
- No sustained-load run: blocks were timed one at a time, and the separate pruning transaction was timed after each block, not while racing the next one.
- The benchmark store has no fenced-input entries, no block, receipt or history writes in its transaction, and its leaf nodes do not hold their keys.
- The line references were collected by search at `bdf79d75d`. A second reader checked about 115 of them against the source before the review; the review checked more. The long line lists of 3.4 were sampled, not each opened.
