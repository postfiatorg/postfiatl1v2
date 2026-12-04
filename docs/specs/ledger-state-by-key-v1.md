# Ledger State By Key v1

> **Status:** design for review, 4 December 2026. Nothing here is built except slice 0, a prototype that is not wired into the node (`crates/state_tree_prototype`). Code references are to `main` at `bdf79d75d`. This is step 3 of the repair proposed in pull request [#506](https://github.com/postfiatorg/postfiatl1v2/pull/506) (`docs/architecture/ledger-growth-and-consensus-state.md` on that branch, by Domagoj); steps 1 and 2 are his and are not changed here. It applies to the **new chain** of [milestone 11](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-network-scaling-and-expanded-testing.md), from its first block. It is consensus-critical. A separate security reviewer reads it before any slice after slice 0 starts; section 8 lists what I assumed and what I am unsure of.
>
> **How to read it.** The design that would be built is sections 2.2 to 2.10 and the rules of 4.1. Section 3 is an inventory of today's code. Section 6.2 is evidence from a prototype that differs from the design in stated ways. Section 7 is for the founder. Section 8 is for the security reviewer.

## What this guarantees, and what it does not

**Guaranteed by the design (once built and its tests pass):**

- The **counted work** a validator does for one block (store reads, store writes, hash calls) is bounded by the entries that block reads and writes, times the logarithm of the ledger's size. It does not grow in step with the ledger. Slice 0 counts it and times it (section 6.2).
- A block's validity depends only on the block, the entries and the genesis file. It never depends on history a validator may have pruned (R27).
- Every validator derives the same state root from the same set of entries, whatever order the entries were written in and whatever was pruned.
- Any single entry, or its absence, can be proven against the state root with about 1.2 KB of hashes at 11 million entries (measured, 6.2).
- A crash leaves the store at one block or the block before it, never between.

**Not guaranteed, and not claimed:**

- **Wall-clock time is not bounded by this design alone.** It also depends on the disk and on how much of the store fits in memory. In slice 0, on a server with far more memory than a validator, a block of 1,000 writes took 2.57 times longer on a store a hundred times larger; the counted work grew 2.1 times. With the operating system's cache dropped before each block, the same block took 1.0 to 1.3 s at 11 million entries. The validator of decision 8 has 8 GB of memory and the store at 11 million entries is 30 GB, so the validator's own numbers have to be measured (slice 0b).
- It does not make the first sync, a snapshot, the import at genesis or an offline audit independent of the ledger's size. Those read every entry once. Only per-block work is bounded.
- It does not bound the ledger's size. It makes a large ledger cheap per block. What may create entries, and what that costs, is rule R22 and still has to be filled in per kind of entry.
- It does not give lightweight validators (step 4 of #506). It gives the proofs they need. Ordered scans, such as the best offer in a book, have no proof in this design (question Q9).
- The numbers in section 6.2 are from a prototype on a shared server with 122 GB of memory, not from a validator. They show the direction. They do not show that a validator meets a budget.
- It does not shrink history. Fast-payment certificates leave the state, not the disk (2.6).

## 1. The requirement

**Today.** The whole ledger is one JSON value in one table row. Every block decodes it, hashes all of it for the state root, encodes it and writes it back. #506 measured that work at a median of 20 ms per block early in the live chain and 584 ms at the tip, in a straight line with the ledger's size (47.3 MB, of which `fastpay_version_fences` is 87.8 %). On the validator's real path the same work is done several times per block: about 3.0 to 3.3 s for a voter. Two limits of 256 MiB stop the ledger from growing further.

**Required.** For a block whose transactions read `r` entries and write `k` entries, on a ledger of `N` entries:

- store reads, store writes and hash calls are each at most `c × (r + k) × (1 + log16 N)` for a fixed constant `c`;
- nothing in the block path reads, decodes, hashes, encodes or writes an entry the block did not name.

**Numbers to hit** at 1,000,000 accounts and 10,000,000 fast-payment entries (11 million entries), on the validator machine of milestone 11's decision 8 (4 processors, 8 GB of memory, 200 GB of local solid-state disk):

| # | Quantity | Target | Slice 0 measured (section 6.2; shared server, not a validator) |
|---|---|---:|---:|
| N1 | State work for a block that writes 1,000 entries: reads, value writes, tree update, root, durable commit. Median | 250 ms | **Missed as first built:** 391 ms with pruning inside the block, of which 259 ms is the commit. With pruning after the block: 187 ms for the block, then 218 ms for the pruning transaction. Cold: 1,006 to 1,278 ms |
| N2 | The same for a block that writes 10 entries. Median | 20 ms | 8.3 ms warm; 22 to 34 ms cold |
| N3 | Counted work for the block of N1 at 11 million entries against 110,000 entries (a hundred times fewer): hash calls, tree nodes written | at most 2.5 times | 2.08 times the hash calls, 1.50 times the nodes. Wall-clock time over the same step: 2.57 times; over the last ten-fold step: 1.26 times |
| N4 | State roots computed per block per validator | 1 | not measured: needs the node |
| N5 | Proof of one entry: bytes, mean | at most 2,000 | 1,236; largest of 400: 1,779 |
| N6 | Checking one proof, native code | at most 100 µs | 14 µs |
| N7 | Memory held for state, whatever N is | a fixed cache, 1 GiB in the measurement | 1 GiB cache set; the process peaked at 1.8 GB, during the bulk load |
| N8 | Time from process start to ready, without a whole-state read | 2 s | not measured: needs the node |
| N9 | Disk for current state and tree at 11 million entries | 60 GB | 30 GB |

For contrast, today's method (one hash pass over every entry) on the same store took 143.7 s at 11 million entries (11.1 GB), before any decode, encode or write.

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
| Consensus state | Entries, running supply totals, policy. No signatures, no certificates: a fast-payment fence keeps the digest of its certificate | 2.6 |
| Per block | Execute against keyed reads, collect a write set, compute the root once from the write set, commit everything in one durable transaction | 2.7 |
| Pruning | Local, and outside the block's transaction. Replaced tree nodes are listed when replaced and deleted after a retention window. Never changes a root | 2.7, 2.8 |
| Snapshots and sync | Entries in key-hash order in chunks, each chunk checked alone against a subtree hash, the whole against a certified header | 2.8, 2.10 |
| Engine | redb, as today, behind a small interface so it can be replaced | 2.9, Q2 |

### 2.2 Keys and values

An entry is a pair (key, value).

- **Key.** `namespace` (2 bytes, big-endian) followed by the entry's id bytes. The namespace list is fixed at genesis. A new namespace needs an activation height.
- **Value.** A version byte followed by the canonical binary encoding of the entry. These are the **committed bytes**: `value_hash` is taken over exactly them, and there is no second encoding. JSON is not used for stored or committed state.
- **The stored row** is the committed bytes inside the store's existing envelope: one envelope-version byte and a 48-byte integrity tag keyed by the validator's local integrity key (`authenticated_value`, `crates/storage/src/transactional.rs:4304`). The envelope is local. It is in no hash and no proof, and differs between validators. It costs 49 bytes a row.
- **Encoding rules** that every entry type follows (the per-type layouts are slice 2): integers are fixed-width and big-endian; a byte string is a 4-byte big-endian length and the bytes; a list is a 4-byte count and its items in an order the type defines; an optional field is one byte, 0 or 1, then the value; an enum is one tag byte; there is no padding and no trailing byte; an unknown version byte is refused.
- **Presence.** An entry is present or absent. A namespace never stores an "empty" value; where an empty record would be written, the entry is deleted.

Today's ledger is the 53 fields of `LedgerState` (`crates/types/src/market_nav_asset_types.rs:3766-3887`), most of them lists searched front to back (for example `account()` at `:4371`). Each field becomes one namespace, or a fixed single entry when it is one small record. The same is done for governance, the validator registry, the shielded state and the bridge state, which are also single values today (`crates/storage/src/transactional.rs:103-110`).

| Namespace | Key after the namespace | Today | Note |
|---|---|---|---|
| `account` | address | `accounts` list | Balance, sequence, public key, flags |
| `asset`, `trustline`, `escrow`, `offer` | the id each record already has | lists | |
| `nft`, `nft_serial_used`, `nft_collection_policy` | `nft_id`, `nft_id`, policy key | already keyed maps inside the one value (`:3872-3880`) | |
| `owned_object` | object id | `owned_objects` list | Current version is in the value |
| `fastpay_fence` | `lock_id` | `fastpay_version_fences` list | Without the certificate (2.6) |
| `fastpay_fenced_input` | object id, then version | none: found today by scanning every fence (`crates/execution/src/owned_transfer_recovery.rs:726-741`) | Value: the `lock_id` that fenced it |
| `fastpay_reveal` | the reveal's lock id | `fastpay_recovery_reveals` list | |
| `fastpay_policy`, `fastpay_committee` | none; committee epoch | one record; list of at most 64 | Small, read whole |
| `supply_native`, `supply_asset` | none; asset id | none: summed from whole collections on every root (`crates/node/src/state_commitment.rs:594-650`) and around replayed effects (`crates/node/src/block_replay_wallet.rs:3127`) | Running totals (R11) |
| `history_ordered` | none | the ordered-history accumulator in the root (`state_commitment.rs:88-102`) | One entry, changes every block |
| `ordered_batch` | batch id | none: looked up in the history table `ordered_by_id_v1` (`next_ordered_history_commitment`, `crates/storage/src/transactional.rs:1011-1040`) | One small entry per block. In the state because a block is invalid if its batch id was used before (R27) |
| NAV, vault bridge, PFTL-Uniswap, fast-lane, finality and route fields | the id each record already has | lists and maps | One namespace per field |
| `governance_*`, `validator` | per record | one 3.7 MB value; one 24 KB value | |
| `orchard_nullifier`, `orchard_anchor`, `orchard_output`, `orchard_root` | nullifier; anchor; position; index | lists inside one value; the nullifier check scans its list (`crates/types/src/shielded_bridge_governance.rs:356-358`, `:409-411`) | The Orchard note tree itself is unchanged (below) |
| `bridge_*` | per record | one small value | |

The chain id, genesis hash and protocol version, which today are hashed into the root first (`state_commitment.rs:69-75`), are not entries. They are bound in the header root (2.5). Keeping the genesis hash out of the tree is what lets the genesis file name the first tree root (section 5).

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
- **Inside SP1.** The guests in this repository already build with SP1's patched `sha3` and `sha2` crates (`programs/pfusdc-egress/Cargo.toml:22-25`). I did not measure the cycle cost of either hash at 48 bytes in a guest. For SHA-384 I do not know whether SP1 accelerates its 64-bit compression at all. This must be measured before the hash decision is locked (Q1).

### 2.5 The header root, and who verifies against it

**The header root.** `state_root = H(0x04 ‖ "postfiat.state.sbk1" ‖ len ‖ chain id ‖ genesis hash ‖ protocol version ‖ tree root)`. The domain string is its 19 ASCII bytes with no length and no terminator. `len` is the chain id's length in bytes as 2 bytes, big-endian; the chain id is its UTF-8 bytes. The genesis hash is 48 raw bytes. The protocol version is 4 bytes, big-endian. The tree root is 48 bytes. The result is 48 bytes, written as 96 lowercase hex characters. It goes where `state_root` goes today: into the block id (`consensus_v2_block_ref_internal`, `crates/ordering_fast/src/consensus_v2.rs:348`) and so into every vote (`:1459`); `validate_hash` (`:1659`) keeps accepting it. No vote format changes. The compact vote work is not touched.

**A proof** on the wire is: a 2-byte big-endian count of siblings; that many 48-byte sibling hashes from the root down; one byte for the end, 0 for an empty subtree or 1 for a leaf; and for a leaf its `key_hash` and `value_hash`. In words: the list of sibling hashes, and what the path ends in. The path ends in an empty subtree (the key is absent), in the leaf for this key (present, with this value hash), or in the leaf of another key (absent). `verify_proof(root, key_hash, proof)` returns "present with value hash v", "absent" or "invalid". It needs no storage and no allocation beyond the proof.

| Verifier | Today | With this design |
|---|---|---|
| Validators | Each voter rebuilds the proposal from its own state and refuses to vote unless it is equal, root included (`crates/node/src/block_finality.rs:4504`, `:4518`; the builder is `build_transparent_batch_proposal`, `crates/node/src/mempool_proposals.rs:4306`, `:4360`) | The same. Each computes the root from the block's write set and compares |
| SP1 egress, lane-export and Uniswap-receipt guests | Check finality, then copy `state_root` into their public values. The exit itself is proven against a separate per-block root: `bridge_exit_root`, `external_lane_export_root`, `pftl_uniswap_receipt_root` (`crates/pfusdc_proofs/src/lib.rs:363`, `:145`; `crates/pft_lane_proofs/src/lib.rs:154`; `crates/pftl_uniswap_proofs/src/lib.rs:343`) | No change needed. The root is still 48 opaque bytes to them. New: a guest can also prove one ledger entry with `verify_proof`, about 27 hash calls |
| Ethereum and Solana verifier contracts | Require the 48-byte field and do not interpret it (`crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol`, `solana/pfusdc-egress-verifier/src/values.rs:57`) | No change. A contract never checks a state proof itself: SHA3-384 and SHA-384 have no cheap form on the EVM. A state fact reaches a contract only as an SP1 guest's public value |
| NAVCoin reserve proofs | Bind a PFTL genesis and height, and prove against an EVM state root (`tools/nav-reserve-proof`) | No change |
| Light clients and wallets | None verifies `state_root`. Wallet code compares roots between servers and checks the format (`wallet-proxy/rpc-routing.js:1467`) | New: a client that checks a block's finality certificate can check a balance with one proof, without trusting the server |
| Orchard | Its own note tree and anchors | No change (2.2) |

**Three conditions on every verifier outside the validators:**

1. The root comes from a block whose finality certificate the verifier checked. A proof against an uncertified root proves nothing.
2. The verifier knows the chain id and genesis hash it expects, and recomputes the header root from the tree root with them. That stops a proof from another chain.
3. The verifier decides how old a root it accepts. A proof against an old root is a true statement about the past.

A new chain has a new chain id and validator set, so every deployed verifier is re-anchored at the reset in any case. That is outside this spec.

### 2.6 What is consensus state and what is validator-local

**Consensus state** is exactly the set of entries. Every validator holds the same set at the same height, and the root commits to all of it. Whether a block is valid, and what it does, depends on the block, these entries and the genesis file, and on nothing else (R27).

| In consensus state | Why |
|---|---|
| Accounts, assets, trustlines, offers, escrows, NFTs, owned objects | A block's result depends on them |
| A fast-payment fence without its certificate: operation, origin, committee epoch, registry root, inputs, decision, **certificate digest**, decided height, next versions | The fence is the guard against spending an input twice. About 840 bytes of the 53,412 it takes today |
| The fenced-input index | The guard as one keyed read |
| Recovery policy, committees, reveals | Small; recovery decisions read them |
| Supply totals per asset and for the native token | So no check sums a whole collection (R11) |
| Governance, the validator set | A block's validity depends on them |
| Orchard nullifiers, anchors, frontier, outputs | Shielded spends are checked against them |
| Bridge replay guards: every "this deposit or claim was already used" record | They stop a second mint |
| The id of every ordered batch | A block that repeats a batch id is invalid. Today that is a lookup in a history table (`crates/node/src/mempool_proposals.rs:4174-4186`). A validator synced from a snapshot has no such table, so the fact must be an entry |

| Validator-local, outside the root | Where it is today | Why it can be local |
|---|---|---|
| Fast-payment certificates and their validator signatures | In every fence in the ledger, and again in the keyed anchor index `history_indexes_v1` | Bound by the digest in the fence. Anyone can check a certificate against it. They are also in the block that anchored them |
| Blocks, receipts, the batch archive, the ordering tables | Keyed tables, by height or id | History. No block's validity reads them (R27). The two checks that read history today move into the state: the batch id as the `ordered_batch` entry, and "this fast-payment effect was anchored before" as the fence entry itself |
| Tree nodes and the stale-node list | new | Derived from the entries. A validator that lost them rebuilds them |
| Mempool, vote locks, the consensus safety snapshot, the speculative fast-payment journal, owned-lock log | Files and tables beside the store | Per validator by nature |
| The read summary of #491, the account-history index, read caches | Files beside the store | Derived, unsigned, not in any root (`crates/node/src/rpc_read_summary.rs:6-9`) |
| The Orchard frontier cache | Inside the shielded value, not committed | Derived |

**The rule behind the split (R20):** signature and certificate bytes are never in consensus state. They are evidence that a transition was allowed. The state keeps the result and a digest of the evidence.

This is step 2 of #506 carried to the new chain. One thing follows from it. Today, when a governance update installs a committee with commitment version 2, the code walks every reveal and every fence to check that each still encodes under that version (`crates/execution/src/owned_transfer_recovery.rs:1752-1765`). It does not rewrite them. That walk cannot exist in this form, because no transaction may walk a namespace (R2). It is also not needed: here a fence has one encoding for its whole life.

**The certificates still take disk, and nobody is required to keep them.** A fast-payment certificate is 52.6 KB on the live chain (five ML-DSA-65 signatures written in hex). Ten million payments are about 526 GB of certificates. This design moves them out of the state. It does not make them smaller: they are in the blocks that anchored them, and block history at that size does not fit the 200 GB disk of decision 8. That is the history-growth problem of milestone 11, item 7.5, and the compact vote format, not this spec, is what reduces it. Under this design a validator may prune them, because no rule reads a certificate after its fence is in the state. What is lost then is the evidence, not the result: the fence's digest still says which certificate it was, and an archive that kept it can show it. Whether some party must keep them is for the founder (Q3). N9 counts the state and its tree only.

**Whether a fence may ever be deleted is not decided here.** #506 explains why not today: a late recovery decision reads it, and an object id can come back at a spent version. This design makes ten million fences affordable, at about 8.4 GB of values. It does not make them free (Q3).

### 2.7 What a validator does for one block

1. **Read view.** Open a read transaction on the store at the parent block. The parent must be committed in this validator's store (R28): a validator that has not committed block `h` does not execute or vote on block `h + 1`; it catches up first. There is no execution on top of staged, uncommitted blocks in v1.

   A block's result uses the committed parent state and the effects the block itself carries, and nothing else. A validator's own fast-payment effects applied ahead of the chain are local. Today the apply path starts from a view that includes them (`read_fastpay_ledger`, `crates/node/src/fastpay_recovery_node.rs:1325`, called at `crates/node/src/batch_snapshot.rs:651`) and then reconciles that view to the effects the block's certificate lists (`reconcile_certified_fastpay_pre_state_effects`, `batch_snapshot.rs:722-729`). In this design the local effects are an overlay of entries used for read calls and for admission. For a block, the overlay is set aside and the block's listed effects are applied to the committed state. I did not trace every path of today's reconciliation; the owner of fast payments confirms this reading in slice 4.
2. **Execute.** Each transaction reads entries by key, first from the block's own write set and then from the committed state, and writes to the write set: key to new value, or key to "deleted". No transaction clones the ledger (today: `crates/execution/src/entrypoints.rs:1198`, `:1494`, `:1952`, `:2199`, `:2460`).
3. **Check totals.** For each asset the block touched, the change of its supply entry must equal the sum of the balance changes in the write set (R11).
4. **Stage the root.** Compute the new tree nodes and the root from the write set, against the read view, in memory. The nodes on the paths of all written keys are read together, one tree level at a time, not key by key: slice 0 read them one after another and took 557 ms for a block of 1,000 writes on a cold cache (6.2). Nothing is written yet. The result is kept under (parent block, write-set digest). At most 4 staged results are kept; the oldest is dropped, and a dropped one is computed again if its block does finalize. A staged result for a block that does not finalize is dropped when its height is committed.
5. **Propose or vote.** The proposer puts the root in the header. A voter runs steps 1 to 4 itself and votes only if its root equals the header's.
6. **Commit.** When the block is final, one durable transaction writes: the write set's values, the staged nodes, the stale-node list, the root record (height and root), the block, its receipts and the history indexes. The staged root is reused. It is not computed again (R3).
7. **Prune, outside the block.** After the commit, in its own transaction, delete the nodes whose replacement is older than the retention window, a bounded number at a time. Slice 0 measured 391 ms for a block of 1,000 writes with pruning inside its transaction, and 187 ms for the block plus 218 ms for a pruning transaction after it (6.2). A crash between the two transactions loses nothing: the stale list still names the nodes. Moving the pruning does not remove its work. redb has one writer, so the pruning transaction and the next block's commit take turns, and under back-to-back full blocks the sum of the two is what limits throughput (6.2). The pruner must keep pace: the stale list's length is exported as a metric, and a validator whose list keeps growing is misconfigured or too slow (T13).

A block that changes nothing but the fixed per-block entries (the ordered-history entry) writes one path of the tree: about six nodes.

### 2.8 Pruning and snapshots

**Pruning.** When a block replaces a node, the old node's key goes onto the stale list under that block's height. The pruner deletes the listed nodes once they are older than `retain` blocks. Its work is the number of nodes replaced, not the size of the tree. `retain` is a local setting and no consensus rule: a validator that prunes at once and one that never prunes have the same roots (R16). Proofs can be made for any height inside the window. A request for an older height gets a refusal, not a wrong proof.

Values have no history in the store: the state table holds the current value only. A proof for an older height inside the window can show the value hash, but the old value bytes come from the block history. A prover that needs old values keeps a larger window or an archive (Q8).

**Snapshot.** A snapshot at height `h` is:

- the entries in `key_hash` order, cut into chunks at fixed 12-bit path prefixes (4,096 chunks; a chunk is one subtree);
- a manifest: height, block id, the header and its finality certificate, the tree root, the 4,096 subtree hashes, entry and byte counts per chunk.

A receiver checks the manifest by folding the 4,096 subtree hashes into the tree root and the tree root into the certified header root. The fold follows the rule of 2.3 and so needs the counts: a range of chunks with no entry is the empty subtree, a range with exactly one entry is that entry's leaf hash, and any other range is the inner hash of its two halves. It then checks each chunk alone: it computes `T` over the chunk's entries and compares with that chunk's subtree hash. A wrong, missing or extra entry is found in the chunk it is in, without waiting for the rest. Chunks can come from different servers.

The state table is ordered by key, not by key hash. A snapshot is made by walking the tree in path order: each leaf node holds its key, and the value is read by that key. That is two random reads per entry and no second copy of the values. Ordered scans on the block path (R2) use the state table's own order.

Making or restoring a snapshot reads every entry once. That is allowed: it is not block work.

### 2.9 Crash safety

- **One transaction per block.** Step 6 is one redb write transaction with the settings the store uses today: immediate durability and two-phase commit (`crates/storage/src/transactional.rs:2908-2913`). After a crash the store holds all of block `h` or none of it (R13).
- **Start-up check.** On open, the root record's height and root must equal the stored finalized header at that height. If not, the node refuses to start and names both roots (R14). This is two reads. It does not read the state.
- **What the start-up check does not catch:** a value changed on disk without its tree node, in an entry no later block touched. Three things catch that. The store's per-row integrity tag is kept (`authenticated_value`, `transactional.rs:4304`), now over one small row and not 47 MB. A block that reads the bad value gives a different root from the other validators, so this validator's vote does not match and it stops. And `verify-state` recomputes the root from the entries alone and compares it with the root record (R15); it runs after an import, before a snapshot is published, in the release replay check, and on demand.
- **Restoring an old database file** takes a validator back in time. What stops a second vote then is outside the state store and is unchanged: the vote locks (`crates/node/src/vote_locks.rs`), and the check before any signature that the store is present, current and at the vote's parent (`require_unambiguous_storage_for_vote`, `crates/node/src/storage_vote_guard.rs`).
- **The engine.** redb is a copy-on-write B-tree: a changed row costs about one 4 KB page, wherever it is. Slice 0 shows that on a warm cache the durable commit, not the hashing, is the largest step, that it depends on the device, and that on a cold cache the reads are larger still (6.2). The tree code reaches storage through four calls (get node, put node, delete node, range over the stale list), so the engine can be changed without changing a hash (Q2).

### 2.10 How a new validator syncs

1. It starts from the genesis file, which fixes the chain id, the first validator set and the genesis tree root.
2. It gets a recent finalized header and certificate and checks the certificate against the validator set, following recorded set changes from genesis. This is today's follower path and is not changed here.
3. It downloads a snapshot manifest for that header, checks it against the header's root, downloads the chunks from any servers, and checks each against its subtree hash.
4. It builds its tree from the entries, and its root must equal the header's.
5. It replays the blocks after the snapshot to the tip, as a voter would, and then votes.

It never needs the history before the snapshot. That is true only because of R27: everything a block's validity reads is an entry. A server can withhold chunks, which delays the sync. It cannot make the validator accept a wrong entry.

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
| The business view with pending fast-payment effects | `fastpay_recovery_node.rs`: 1262, 1280, 1305, 1325-1332, 2152, 2196, 3087, 3132, 3321 | An overlay of entries (2.7 step 1) |
| Scan every confirmed fence against the anchor index, several times per block | `fastpay_pre_state_effects_for_next_block`, `block_replay_wallet.rs`: 2894-2925 | A keyed list of fences not yet anchored |
| Scan every fence for an input | `owned_transfer_recovery.rs`: 726-741; capacity check 719-724 | One read of `fastpay_fenced_input`. The cap of 65,536 fences goes |
| Full ledger copy to a file after every commit | `storage_commit.rs`: 2788-2833 calling `write_fastpay_ledger_snapshot_sidecar`, `fastpay_recovery_node.rs`: 268 | Removed. Its reader reads by key |
| `status`, account, lines, assets, owned objects, fence status and other read calls | `lifecycle_queries.rs`: 852, 1366, 1948, 2072, 2244, 2442, 2674, 2800, 2951, 3171, 3211, 3233, 3486, 3538, 3704, 3735, 3851, 3919, 3955, 4235, 4366, 4405, 4428, 4483, 4529, 4573, 4636, 4710, 4755, 4799, 4818, 4866, 5539; `fastpay_recovery_node.rs`: 3282; `rpc_cli.rs`: 1403; `b23_facility_queries.rs`: 215, 316; `yolo_target_queries.rs`: 21 | One or a few keyed reads in one read transaction (R23) |
| Replay and history | `block_replay_wallet.rs`: 147, 1880, 2194; `history.rs`: 441 | Keyed execution, block by block |
| Shielded and Orchard actions | `shielded_batch_actions.rs`: 323, 433, 1421; `orchard_policy_actions.rs`: 743, 974, 1610, 1778, 2647; `private_action_admission.rs`: 705; `private_pool_snapshot_points.rs`: 195; `asset_orchard_pricing_reads.rs`: 140 | Keyed reads of nullifiers, anchors, balances |
| Bridges, NAV, vault | `market_bridge.rs`: 5, 72, 208, 462, 502, 919, 1230, 1502, 1522, 1566; `vault_bridge_workflows.rs`: 1069, 1627, 3218; `vault_bridge_conservation.rs`: 484; `pfusdc_tier4.rs`: 43, 242; `ethereum_checkpoint_signing.rs`: 72, 499; `ethereum_receipt_proof_builder.rs`: 47; `external_lane_checkpoint_source.rs`: 206; `external_lane_export_proof.rs`: 61 | Keyed reads of the route, bucket, deposit or receipt named |
| FastSwap and committees | `fastswap_control_signing.rs`: 85; `fastswap_service.rs`: 86, 267; `fastswap_committee_migration.rs`: 155; `fastpay_committee_prepare.rs`: 100, 459; `pftl_swap_service.rs`: 417, 748; `atomic_swap_rpc.rs`: 157, 394 | Keyed reads |
| Governance, certificates, migration | `governance.rs`: 97, 2806; `consensus_artifacts.rs`: 5102, 5173, 5241, 5301; `storage_migration.rs`: 247, 545 | Keyed reads. The migration to the transactional store is not needed on the new chain |
| Writers of the whole ledger | `storage_commit.rs`: 2788, 3049, 3206; `storage_migration.rs`: 328, 343, 352, 403, 412; `fastpay_recovery_node.rs`: 2955, 3069; `consensus_artifacts.rs`: 5117, 5188; `history.rs`: 658; `lifecycle_queries.rs`: 831, 868; `mempool_proposals.rs`: 19 | Every writer goes through the one commit of 2.7 with a write set |
| Execution on the in-memory lists | `crates/execution/src/entrypoints.rs` and the 29 other non-test files of `crates/execution/src`; lookups by scan in `market_nav_asset_types.rs`: 4371-4546 | Reads and writes through a state-view interface (slice 4). This is the largest part of the work |

## 4. Rules and threats

### 4.1 Rules

Each rule is written so a test can fail it. "Slice" is where its test lands. Rules R1, R4, R5, R16 and R17, and parts of R13 and R15, already have a test in slice 0 (6.1), on the prototype and not on the node.

**Work per block**

- **R1.** For a block that reads `r` and writes `k` entries on a store of `N`, the counted store reads, store writes and hash calls are each at most `c × (r + k) × (1 + log16 N)`. Test: counters at two sizes 64 times apart differ by at most 3 times. (Slice 0, then slice 5 on the node.)
- **R2.** Code on the block path can read one entry, write one entry, delete one entry, and read a bounded ordered range with a stated limit. It has no way to walk a namespace. Test: the state-view interface has no unbounded iterator, and a build check finds no other access to the state tables from the execution and block-path modules. (Slice 4.)
- **R3.** A validator computes the state root of a block once. The commit uses the staged result. Test: a counter of root computations per committed block equals 1 on the proposer and on a voter. (Slice 5.)

**One root for one state**

- **R4.** The tree root is `T(all entries, 0)` of section 2.3. It is the same for the same set of entries whatever the order of writes, the number of blocks, earlier deleted entries, node heights and pruning. Test: random histories against `reference_root`. (Slice 0.)
- **R5.** Deleting an entry gives the root the state would have if the entry had never existed. Deleting every entry gives 48 zero bytes and leaves no node. (Slice 0.)
- **R6.** For every entry type there is one encoding. Decoding accepts only bytes that encoding produces: `encode(decode(b)) = b` for every accepted `b`. Committed bytes contain no JSON, no floating-point number and no map in unspecified order. Test: round-trip and rejection vectors per type; a fuzz target per decoder. (Slice 2.)
- **R7.** Within a namespace, different ids give different keys, and one logical record has one id. The namespace list is fixed at genesis. Test, on the public live snapshot: take the ledger with the certificate removed from every fence; convert it to entries and back; the result is the same ledger. The entries that have no source record (supply totals, fenced inputs, ordered batches) must equal their recomputation from the source records. (Slice 2.)
- **R8.** An entry is present or absent. Each namespace states when an entry is deleted. No code path stores an empty value. (Slice 2.)
- **R9.** Every hash input begins with its tag byte: `0x00` leaf, `0x01` inner, `0x02` value, `0x03` key, `0x04` header root. Leaf and inner inputs are exactly 97 bytes. Bits and 4-bit steps of a key hash are taken most significant first. The header root's input is the bytes of 2.5. Test: vectors for each hash, for a tree of a few entries whose lone leaves sit at depths that are not multiples of 4, and for the header root; a second, independent implementation of `T` and `verify_proof` agrees on them. (Slice 1.)
- **R10.** `state_root` in the header is 48 bytes as 96 lowercase hex characters and is the value of section 2.5. It is in the block id and the vote bytes at the same places as today. Test: the consensus v2 vector tests with a tree-derived root. (Slice 5.)

**Totals and uniqueness**

- **R11.** For each asset and for the native token there is one supply entry. A block is invalid unless both hold for every asset it touches. (a) The change of the supply entry equals the sum of the changes of the balance-holding entries of that asset in its write set. (b) After the block the supply entry is within the bound today's whole-collection check enforces: an issued asset's total is at most its cap, and the native total is at most the genesis supply. The balance-holding kinds are exactly the collections today's two sums walk (`global_issued_asset_supply`, `crates/node/src/state_commitment.rs:651`; `native_pft_live_total`, `crates/node/src/block_replay_wallet.rs:3127`); shielded value counts through the pools' public reserve totals, as `issued_shielded_reserves` does today (`state_commitment.rs:679`). R11 is bookkeeping. Who may mint or burn stays with each transaction's own rules, which this spec does not change. Test: per transaction type; a block with a hand-altered total and a block that passes a cap are each refused by a voter. (Slice 4.)
- **R12.** Every "used before" check is one keyed read of an entry: fenced input, anchored fast-payment effect, ordered batch id, bridge deposit, NFT serial, nullifier, fast-lane claim. Test: each check's read count is constant at two store sizes. (Slice 4.)

**Storage**

- **R13.** The values, tree nodes, stale list and root record of a block, and the block and its receipts, commit in one durable transaction. After a kill at any point the store is entirely at block `h` or entirely at `h − 1`. Test: the existing crash fixture (`crates/storage/src/bin/transactional_crash_fixture.rs`) extended to the new tables. Slice 0 covers the weaker case: a refused or dropped block changes nothing. (Slice 3.)
- **R14.** On open, the root record must equal the stored finalized header at its height, or the node refuses to start. A normal start reads no state entry. Test: a store with an altered root record does not start; start-up reads are counted. (Slice 3.)
- **R15.** `verify-state` recomputes the tree root from the entries alone, reading no tree node. It recomputes every supply total from the balances and every derived index, such as the fenced inputs, from its source entries. It compares all three with the store. Test: a store with one altered value, one missing entry, one extra entry, one wrong total or one missing index entry each fails. (Slice 0 has the root half as `recompute_root_from_entries`; slice 6.)
- **R16.** Pruning changes no root and no entry. After pruning through height `h`, the tree at every later height is complete. With `retain = 0`, the stored nodes are exactly the live tree. Test: node counts and roots before and after. (Slice 0.)

**Proofs**

- **R17.** `verify_proof` accepts a proof only if folding it gives the root. It returns "present" only for the leaf of the asked key. It returns "absent" only for an empty end, or for another key's leaf that agrees with the asked key on every bit of the path. It refuses more than 384 siblings. Test: presence, both kinds of absence, and altered value, sibling, end, key and root. (Slice 0.)
- **R18.** A proof is accepted outside a validator only against a root from a block with a checked finality certificate, with the expected chain id and genesis hash. Test: in each consumer. (Slice 1 for the library; per consumer after.)

**Bounds**

- **R19.** A block's write set has a maximum number of entries and bytes, fixed at genesis. A proposal over it is invalid. (Slice 5; the numbers are Q12.)
- **R20.** No entry contains a signature or a certificate. A fence holds its certificate's digest. Test: the entry types have no such field; the fence encoding is checked against a size bound. (Slice 2.)
- **R21.** Every namespace has a maximum value size, and no value is larger than 64 KiB. Test: a larger value is refused at execution, not at commit. (Slice 2.)
- **R22.** Every namespace states who may create an entry, what creating it costs, and when it is deleted. Today's costs are `ACCOUNT_RESERVE` and the state-expansion fees (`crates/execution/src/entrypoints.rs:140-148`). A namespace with neither a cost nor a cap is not merged. (Slice 2; several namespaces have no answer yet, see Q3.)

**Reads, sync, import**

- **R23.** A read call for one account, object or fence reads only that entry and the tip record, in one read transaction, so the answer belongs to one height. (Slice 5.)
- **R24.** A snapshot chunk is accepted only if `T` over its entries equals its subtree hash in a manifest that folds to a certified header root. (Slice 6.)
- **R25.** The genesis file holds the import manifest's digest and the genesis tree root. No entry and no field of the manifest contains the new chain's genesis hash. A node computes the tree root from the import set and refuses to start on any difference. (Slice 7.)
- **R26.** The import keeps every total. For each issued asset, the sum over the source state at the freeze block equals the sum over the carried entries. For the native token, the source sum plus the allocations the genesis parameters name equals the new chain's supply. Each carried balance equals its source balance. Test: on the dress rehearsal and on synthetic states. (Slice 7.)

**What validity may read**

- **R27.** Whether a block is valid, and its result, are a function of the block, the entries at its parent and the genesis file. No rule on the block path reads a block, receipt, certificate, index or file outside the entries. Test: two validators, one with full history and one restored from a snapshot with no history, replay the same blocks and give the same votes, on a chain that includes a repeated batch id, a repeated fast-payment effect and a recovery decision for an old fence. (Slice 5 and slice 6.)
- **R28.** A validator executes and votes on block `h + 1` only when block `h` is committed in its store. Test: a validator that is one block behind refuses to vote until it has caught up. (Slice 5.)

### 4.2 Threats

| # | What an attacker tries | Who | What stops it | Left open |
|---|---|---|---|---|
| T1 | **State bloat.** Create entries faster than they cost, until disks fill | Any sender | R22: a cost or cap per namespace. R21: size cap. R19: cap per block. Per-block work stays flat, so bloat costs disk, not block time | The costs were set for a 47 MB ledger and a 1,000 PFT supply. They are not re-derived here. Fast-payment fences are created by payments and never deleted (Q3) |
| T2 | **Deep paths.** Choose keys whose hashes share a long prefix with a victim's, to make its proofs and updates longer | Any sender who picks ids | Nothing prevents it; the harm is bounded. The path is over `H(namespace ‖ id)`, so each extra shared bit doubles the attacker's hashing. A natural path at 11 million entries is about 24 bits. 2^40 hashes, which is cheap, makes one victim's path 40 bits: 16 more siblings and 16 more hash calls for that key and no other. 2^64 makes it 64. R17 caps a proof at 384 siblings (18.4 KB) | A guest that checks proofs must budget for a long path, not the mean. An id the sender chooses freely is cheaper to grind than an address derived from a key |
| T3 | **Forge a proof of presence** | A server, a relayer | Collision resistance of the hash at 192 bits classical, about 128 quantum. The tags stop a leaf from being passed off as an inner node (R9) | A weakness in the chosen hash breaks every proof at once. There is no second hash |
| T4 | **Forge a proof of absence** for a present key | A server | The end of the path must be empty or another key's leaf on the same path (R17). An empty end where the real tree has a leaf folds to a different root | None known |
| T5 | **Replay a true proof**: from another chain, or from an old height | A relayer | R18 and the three conditions of 2.5. The header root binds the chain id and genesis hash | Freshness is the consumer's rule. Each consumer must state one |
| T6 | **Make validators disagree** by a transaction whose result depends on encoding, order or platform | Any sender | R4 (order), R6 (one encoding), R2 (no unordered walk). Every voter recomputes the root, so a difference stops votes and cannot finalize two states | A difference is a stall, not a fork. Finding the cause needs both validators' entries; `verify-state` and a diff of entries by key-hash range are the tools |
| T7 | **A proposer lies about the root** | A validator | Each voter computes the root itself (2.7 step 5). No voter trusts a root | Step 4 of #506 changes this: a lightweight validator trusts proofs, not its own state. Not in this spec |
| T8 | **A proposer builds a block that touches as many entries as possible** to slow the others | A validator | R19. The cost is linear in the cap, and the cap is known in advance | The cap is not chosen (Q12) |
| T9 | **Root mismatch on restart**: torn write, lost flush, damaged page | A crash, a bad disk | R13 (one transaction), R14 (start-up check), the engine's page checksums, the per-row tag | A device that reports a flush it did not do defeats R13. That is a hardware requirement on validators |
| T10 | **Silent change of a stored value** | Someone with the validator's disk | The per-row tag, if the key is not also stolen. A block that reads the value gives a root the others reject. R15 finds it without waiting for a read | Between two runs of `verify-state`, an untouched changed value is not noticed. It cannot spread: the validator can only fail to agree |
| T11 | **A false snapshot**: wrong, missing or extra entries | A snapshot server | R24, per chunk. The root comes from a certified header | Withholding chunks delays a sync. Use several servers |
| T12 | **A false import at genesis**: a changed balance, an added account | Whoever runs the import | R25 and R26, and anyone can rerun it (section 5.3). The genesis hash commits to the result | If nobody outside reruns it, the checks are ours alone |
| T13 | **The pruner falls behind** and the file grows | Nobody: local, under sustained full blocks | The stale list bounds what the pruner must delete to what blocks replaced. Its length is a metric (2.7) | The pruner shares the one writer with block commits, and slice 0 found pruning costs as much as the block's own commit. It timed one pruning transaction after each block, not sustained load (6.2) |
| T14 | **Validators that hold different history disagree** on a block: one synced from a snapshot, one with every block | A sender who repeats an old batch id or effect | R27: validity reads entries only, and the entries are in the root | Depends on the survey of slice 0b finding every rule that reads history today. I found two (2.6) and did not search for more |

## 5. The migration: import into a new genesis

A chain reset is planned. State is imported into the first block of the new chain. Nothing is converted in place. The [transition plan](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/03-validator-transition-plan.md) names this as its STEP 5, "Freeze and copy": the test chain stops at a named block, and every account, NAVCoin balance and lock is copied.

Today there is nothing to build on. A genesis has no account list: it makes one faucet account that holds the whole supply (`genesis_ledger_state`, `crates/node/src/lifecycle_queries.rs:952`; `Genesis`, `crates/types/src/core_chain.rs:350`).

### 5.1 The steps

- **STEP 1. Name the freeze block `F`** on the old chain, in advance.
- **STEP 2. Empty what cannot be carried in flight.** Before `F`, every confirmed fast-payment effect is anchored in a block, and every validator's speculative journal is empty. The export refuses a store where this is not so. Otherwise a payment a user saw confirmed would vanish.
- **STEP 3. Finalize `F` and stop.** The validators make no block after `F`. The source of truth is block `F` with its finality certificate.
- **STEP 4. Verify the source.** On a copy of the store, `verify-blocks` replays every block to `F`. Its root must equal the header of `F`. This is today's replay check.
- **STEP 5. Export.** A new command, `state-export`, reads the four state values at `F` and the genesis parameters, and writes the **import set**: every entry of the new chain's first state, in key-hash order. It also writes the **import manifest**: the old chain id and genesis hash, `F`, the block id and state root of `F` with its certificate, the git commit of the exporter, the entry count and total per namespace, the supply totals, the digest of the import set, and the new tree root.
- **STEP 6. Check** (5.3).
- **STEP 7. Make the genesis file.** It holds the manifest's digest and the **genesis tree root**, beside the new chain's parameters and first validator set. The genesis tree root is the tree root of 2.3 over the first state's entries. It is not a header root. The genesis hash is the hash of the genesis file, so it covers both. Every validator's identity of the chain therefore commits to the exact import.
- **STEP 8. Start.** Each validator loads the import set, builds its tree, and refuses to start unless its tree root equals the genesis file's (R25). The header root of the first state is then computed from the genesis hash and that tree root (2.5).

**The order has no circle.** The entries do not contain the new chain's genesis hash (2.2), and the manifest does not either. So the tree root is computed first, from entries alone; then the genesis file, which names it; then the genesis hash; then the header root, which takes both.

### 5.2 What is carried, exactly

`state-export` is a pure function of the old state at `F` and the genesis parameters. Run twice, it gives the same bytes. It has no clock, no network and no random input. For each namespace it does one of four things:

| Disposition | Meaning | Applies to (my recommendation; the list is the founder's to confirm, Q6) |
|---|---|---|
| **Carried** | One old record gives one entry with the same amounts and ids, re-encoded | Accounts (balance, sequence), asset definitions, trustlines, NFTs and used serials, owned objects, open escrows, open offers, NAV assets with their profiles and reserve records, vault and fast-lane balances, holds, every bridge replay guard, governance settings in force |
| **Carried, reduced** | Carried without bytes that are evidence only | Fast-payment fences and reveals, without certificates; the fenced-input index is derived from them. The certificates of carried fences stay in the old chain's public archive, bound by the digests; the new chain's blocks never held them |
| **Rebuilt** | Not copied; computed from carried entries or set by the genesis parameters | Supply totals (summed once, here); the validator set and fast-payment committees (new keys); the ordered-history entry and the ordered-batch ids (start empty: the new chain's batch domain is new) |
| **Not carried** | Finished records that guard nothing | To be listed per namespace by its owner. I name none here: dropping a record that guards a replay mints money |

Four points need a decision before the export can be written. Each is in section 7.

- **Account identity (Q5).** The Network P0s plan changes the signature scheme to ML-DSA-87 and proposes a new address length and hash. An address today is derived from an ML-DSA-65 key. If the address format changes, "the same account" has no meaning until holders name a new key.
- **The supply (Q7).** The test chain has 1,000 PFT. The new chain has 100 billion. The transition plan says "same balances".
- **Private balances (Q4).** They cannot be read. The transition plan leaves open whether holders unshield before the freeze or the shielded records are carried whole.
- **Deposits in flight.** A deposit made on Ethereum, Arbitrum or Solana before `F` and not yet claimed must be claimable on the new chain exactly once. That needs the replay guards carried, which this design does, and the new chain's bridge to accept the old deposit contracts' events, which is the bridge owners' decision and is outside this spec.

### 5.3 How the import is verified

Four checks. Each can be run by someone who is not us, from public data.

1. **The source is the chain.** Replay the public snapshot of the old chain to `F` and compare the root with the manifest's and with the certificate (STEP 4).
2. **The import set is the export of that source.** Run `state-export` at the manifest's commit on the replayed store. The digest of the import set and the tree root must equal the manifest's, byte for byte. We run it on two machines from two builds before the genesis file is made.
3. **Nothing was created or lost,** checked by a second program that shares no code with the export (`import-audit`, R26). For every issued asset, the old total equals the new total. For the native token, the old total plus the allocations the genesis parameters name equals the new supply. Every old balance-holding record has a carried entry with the same amount. Every carried entry traces to an old record or to a rebuilt entry the genesis parameters name. Entry counts per namespace match the manifest.
4. **Each holder can check their own entry.** `state-export` also writes a proof per account against the genesis tree root. A holder checks it with `verify_proof` and the genesis file alone.

The dress rehearsal of the transition plan (its STEP 4) runs all of this on a copy first: export twice, audit, start a practice chain from it, run `verify-state`, then throw it away.

## 6. Implementation plan

### 6.1 Slices

Each slice ends in a pull request with its own tests and can be reviewed alone. Slices 1 to 3 change no code the node runs today, but they define consensus bytes (the tree and the encoding), so they get the same review as consensus code. Slices 4 and 5 are in execution and consensus, which Domagoj owns; they are planned with him (Q11). No slice carries dates.

**What each slice waits on.** Slice 0b waits on nothing. Slice 1 can be built with the hash as a parameter; its final vectors wait on Q1. Slice 2 can do every namespace whose key and rules are known today; the account key waits on Q5, and R22's answers wait on each namespace's owner and on Q3. Slices 4 and later wait on slice 0b: if the survey finds an execution path that cannot be expressed as keyed reads and bounded scans, the design changes before more is built.

| Slice | What | Proves | Tested by |
|---|---|---|---|
| **0 (done here)** | Prototype crate `crates/state_tree_prototype` and its benchmark | The direction of the performance claim: counted work per block against the store's size; proof size. Not a validator's timings | 9 tests, listed below; the benchmark of 6.2 |
| **0b (next)** | The risk first. (i) A survey of every execution, governance, shielded and bridge apply path for reads that are ordered, that walk a whole collection, or that read history. (ii) A spike that ports two transaction families, the plain transfer and the fast payment with its recovery, to keyed reads on the prototype. (iii) The benchmark again on a machine of decision 8 (4 processors, 8 GB), cold, with sustained back-to-back blocks and the pruner running, and with the fenced-input entries included | Whether execution fits keyed reads at all; N1 to N3 and N7 on a validator's machine | The survey as a table with file and line; the spike's receipts equal today's on the live blocks of those two families; the benchmark's data |
| 1 | The production tree crate: storage interface, staged update, proofs; `verify_proof` as a separate crate with no storage and no standard library, for guests and the wallet | R4, R5, R9, R17 | Differential tests against `reference_root`; fuzzing of update and verify; hash vectors; a guest build that checks one proof and reports its cycle count for both hashes |
| 2 | The entry codec and the namespace table for every field of the ledger, governance, shielded and bridge state | R6, R7, R8, R20, R21, R22 | The round trip of R7 on the public live snapshot; rejection vectors; a fuzz target per decoder |
| 3 | The keyed tables in `crates/storage`: one transaction per block, start-up check | R13, R14 | The crash fixture on the new tables; an altered root record refuses to start |
| 4 | Execution on a state-view interface, one transaction family at a time. The interface has two implementations: today's `LedgerState` and the keyed store | R2, R11, R12 | Shadow run: all 2,259 blocks of the live chain through both implementations. Receipts must be equal block by block. The changed entries must be equal after the projection of R7, with two listed differences: certificate bytes and the derived entries. The live chain does not use every transaction type, so each family the 2,259 blocks do not cover gets generated cases |
| 5 | The node on the new chain's protocol version: staged root in proposal, vote and commit; reads by key; the whole-ledger reads of 3.4 removed | R1, R3, R10, R19, R23 | Counters per block at two ledger sizes; a local six-validator network; the consensus vector tests |
| 6 | Snapshot and sync in chunks; `verify-state` | R15, R24 | A sync from three servers with one lying; altered stores |
| 7 | `state-export`, `import-audit`, genesis with an import | R25, R26 | Synthetic states; the public live snapshot; the dress rehearsal |
| 8 | Qualification on validator machines at 6 and 16 validators with 1 million accounts and 10 million fast-payment entries | N1 to N9 | The numbers of section 1, on the machine of decision 8 |

**Slice 0's tests** (`crates/state_tree_prototype/src/tests.rs`), all passing under both hashes:

| Test | Rule |
|---|---|
| `incremental_root_equals_the_root_of_the_whole_set_after_every_block` | R4, R16 |
| `root_does_not_depend_on_order_batching_or_history` | R4 |
| `a_tree_kept_in_place_has_the_same_roots` | R4: the root does not depend on how nodes are stored |
| `deleting_everything_returns_the_empty_root` | R5 |
| `proofs_hold_and_tampered_proofs_fail` | R17 |
| `root_and_entries_survive_a_reopen` | R13 in part, R15 in part |
| `a_block_out_of_sequence_changes_nothing` | R13 in part |
| `pruning_removes_exactly_the_replaced_nodes` | R16, in the block and in a transaction of its own |
| `work_per_block_grows_with_the_logarithm_of_the_store_not_its_size` | R1 |

### 6.2 Slice 0 results

The program is `state-tree-bench` in `crates/state_tree_prototype`. The data, the machine and the commands are in `benchmarks/ledger-state-by-key-v1/`.

**What ran.** One redb store, grown through four sizes. Each size has one account (2,000 bytes) for ten fast-payment entries (840 bytes): the live sizes of an account and of a fence without its certificate. The largest size is the requirement's: 1 million accounts and 10 million fast-payment entries. At each size, 30 blocks for each of three block sizes. Half of a block's writes change an existing account, a quarter change an existing fast-payment entry, a quarter are new entries. Every block is committed durably. Hash: SHA3-384. Cache: 1 GiB.

**The machine.** A shared 32-thread AMD EPYC server with 122 GB of memory, busy with other work (load 9 to 13), not pinned to a core. Its local disk is a virtual solid-state disk. This is not a validator machine. One run per configuration.

**Time per block, median of 30 (milliseconds), local disk:**

| Entries in the store | Writes per block | Read the entries | Write values, hash keys and values | Update tree and root | Prune replaced nodes | Durable commit | Sum | Worst block | Hash calls | Tree nodes written |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11,000 | 10 | 0.03 | 0.21 | 0.60 | 0.34 | 4.41 | 5.6 | 7.0 | 347 | 40 |
| 110,000 | 10 | 0.03 | 0.11 | 0.37 | 0.23 | 2.75 | 3.5 | 5.1 | 471 | 49 |
| 1,100,000 | 10 | 0.09 | 0.15 | 0.60 | 0.42 | 7.62 | 8.9 | 10.0 | 601 | 57 |
| **11,000,000** | **10** | 0.18 | 0.19 | 1.09 | 0.66 | 6.06 | **8.3** | 20.9 | 709 | 64 |
| 11,000 | 100 | 0.16 | 2.01 | 3.94 | 1.77 | 19.59 | 27.6 | 32.2 | 2,166 | 311 |
| 110,000 | 100 | 0.21 | 0.99 | 2.83 | 1.54 | 16.28 | 22.0 | 27.2 | 3,458 | 402 |
| 1,100,000 | 100 | 0.72 | 1.70 | 6.02 | 3.36 | 40.89 | 52.3 | 59.5 | 4,660 | 480 |
| **11,000,000** | **100** | 2.34 | 1.87 | 9.91 | 5.02 | 41.59 | **60.2** | 102.8 | 5,864 | 558 |
| 11,000 | 1,000 | 1.29 | 18.02 | 9.58 | 4.74 | 61.42 | 95.9 | 118.3 | 11,245 | 2,243 |
| 110,000 | 1,000 | 1.88 | 10.60 | 18.64 | 9.99 | 112.12 | 152.0 | 182.5 | 22,096 | 3,161 |
| 1,100,000 | 1,000 | 5.36 | 18.60 | 44.16 | 25.42 | 217.68 | 311.4 | 343.9 | 34,102 | 3,956 |
| **11,000,000** | **1,000** | 17.40 | 14.26 | 58.02 | 28.76 | 259.19 | **390.8** | 451.2 | 45,947 | 4,754 |

**Proofs, size on disk, and today's method on the same store:**

| Entries | Database file | Tree nodes | Proof siblings, mean (largest of 400) | Proof bytes, mean (largest) | Check one proof | One hash pass over every entry |
|---:|---:|---:|---:|---:|---:|---:|
| 11,000 | 0.07 GB | 25,959 | 14.9 (25) | 801 (1,299) | 14.1 µs | 0.07 s over 19.5 MB |
| 110,000 | 0.27 GB | 164,773 | 17.4 (28) | 922 (1,443) | 13.8 µs | 0.47 s over 120 MB |
| 1,100,000 | 4.29 GB | 1,514,739 | 20.7 (27) | 1,077 (1,395) | 9.9 µs | 7.2 s over 1.12 GB |
| 11,000,000 | 30.06 GB | 14,721,863 | 24.0 (35) | 1,236 (1,779) | 14.4 µs | 143.7 s over 11.14 GB |

**More runs at 11,000,000 entries** (SHA3-384, local disk, median of 30 blocks, milliseconds). "Cold" means the operating system was told to drop its cached pages of the store before every block; the store's own 1 GiB cache stayed.

| Run | Writes per block | Read the entries | Update tree and root | Prune in the block | Durable commit | Block sum | Worst block | Pruning afterwards, in its own transaction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Main run, for reference: warm, pruning in the block | 1,000 | 17.40 | 58.02 | 28.76 | 259.19 | 390.8 | 451.2 | – |
| Warm, pruning after the block | 10 | 0.13 | 1.16 | – | 2.52 | 4.3 | 6.9 | 6.1 |
| | 100 | 0.80 | 6.33 | – | 11.40 | 19.7 | 42.7 | 28.1 |
| | 1,000 | 7.40 | 48.56 | – | 113.86 | 187.0 | 209.2 | 218.1 |
| Cold, pruning in the block | 10 | 5.43 | 18.30 | 2.93 | 6.59 | 34.2 | 48.1 | – |
| | 100 | 40.88 | 104.74 | 20.28 | 45.94 | 219.5 | 284.8 | – |
| | 1,000 | 274.22 | 556.88 | 130.24 | 299.93 | 1,278.3 | 1,698.6 | – |
| Cold, pruning after the block | 10 | 5.16 | 14.36 | – | 2.30 | 21.8 | 48.5 | 6.5 |
| | 100 | 38.57 | 103.90 | – | 15.14 | 156.9 | 230.7 | 48.0 |
| | 1,000 | 287.84 | 564.47 | – | 122.05 | 1,005.8 | 1,394.0 | 324.3 |
| Warm, one version of the tree kept in place (nothing to prune) | 10 | 0.15 | 1.57 | – | 7.97 | 10.0 | 23.3 | – |
| | 100 | 1.52 | 11.21 | – | 45.79 | 60.6 | 87.8 | – |
| | 1,000 | 11.78 | 83.24 | – | 272.93 | 378.1 | 433.0 | – |
| Cold, tree kept in place | 1,000 | 275.11 | 631.32 | – | 254.13 | 1,177.5 | 1,623.6 | – |

**Two runs at 1,100,000 entries, 1,000 writes per block, pruning in the block:**

| Run | Update tree and root | Durable commit | Block sum |
|---|---:|---:|---:|
| Main run, for reference: SHA3-384, local disk | 44.16 | 217.68 | 311.4 |
| SHA-384 in place of SHA3-384 | 24.15 | 199.19 | 255.0 |
| The server's network volume in place of its local disk | 29.53 | 1,177.21 | 1,254.8 |

**What the numbers say.**

- **The counted work follows the claim.** With a hundred times more entries (110,000 to 11 million), a block of 1,000 writes made 2.08 times the hash calls and wrote 1.50 times the tree nodes. Today's method does a hundred times the work: its hash pass alone went from 0.47 s to 143.7 s, part of which at 11 million is reading a file larger than the cache.
- **Warm wall-clock time follows it less closely.** Over the same step the block went from 152 to 391 ms: 2.57 times. Over the last ten-fold step, 1.1 to 11 million entries, it went from 311 to 391 ms: 1.26 times, and a block of 10 writes did not move (8.9 and 8.3 ms). The extra growth is disk pages. In a small store the 1,000 written entries share pages; past about a million entries each is on its own page, and after that only the tree's depth grows.
- **Cold, the prototype misses the budget by four to five times.** With the operating system's cache dropped before each block, a block of 1,000 writes took 1,278 ms: 274 ms to read the 1,000 entries, 557 ms in the tree step, which reads about 4,800 nodes one after another, and 300 ms to commit. A block of 10 writes took 34 ms. A validator with 8 GB of memory and a 30 GB store sits between the warm and the cold rows; where, I do not know. Two requirements on the build follow, neither measured: the entries and tree paths of a block are read together and not one after another (2.7 step 4), and a validator has memory for the tree's inner nodes.
- **The durable commit is the largest warm step,** not the hashing: 259 of 391 ms. redb writes about one 4 KB page per changed row.
- **Pruning moved is not pruning removed.** After the block, in its own transaction, pruning took 218 ms; the block then took 187 ms. The sum is 405 ms, the same work as the 391 ms with pruning inside. What moves is when a validator can vote, not how many full blocks per second the disk can take.
- **Keeping one version of the tree in place does not help.** It removes pruning, but its commit is as slow as the commit with pruning inside (273 against 259 ms), because an overwritten node is a random page just as a deleted one is. And it has nothing left to defer. The design therefore keeps a version per block and prunes after it (2.3, 2.7). Both layouts give the same roots (`a_tree_kept_in_place_has_the_same_roots`).
- **The engine sets the floor.** About 5,750 changed rows cost about 270 ms of commit on this disk, in either layout. That is the reason Q2 stays open.
- **The disk decides the rest.** The same block at 1.1 million entries took 311 ms on the local disk and 1,255 ms on the network volume, with a commit 5.4 times slower.
- **SHA-384 is faster in native code here:** 24 against 44 ms for the tree step. This says nothing about its cost in an SP1 guest (Q1).
- **Proofs are 1.2 KB** at 11 million entries and take about 14 µs to check.
- **The bulk load** of 9.9 million entries took 810 to 938 s in three runs, about 11,000 entries a second. That is the order of a new validator's snapshot import at this size, before any tuning.
- **Peak memory** of the process was 1.8 GB with the 1 GiB cache, reached during the bulk load. The operating system's cache held the rest of the file, which is why the warm rows are warm.

**Against the targets of section 1.** N1 is missed: 391 ms warm with pruning in the block, 187 ms for the block with pruning deferred, 1,006 to 1,278 ms cold. N2 is met warm (8.3 ms) and missed cold (22 to 34 ms). N3 is met (2.08 and 1.50 times). N5 and N6 are met. N9 is met (30 GB). N4 and N8 need the node. For N7, the process peaked at 1.8 GB while the store grew to 30 GB; memory was not recorded per size, and the warm rows also used the operating system's cache.

**How the prototype differs from the design.** It hashes the key bytes without a separate namespace field. It has no header root. It writes tree nodes directly inside the block's transaction; it does not stage them. It reads entries and nodes one after another, not together. It recomputes all 15 inner positions of every 16-way node it touches; keeping them would cut the hash calls, by how much was not measured. It has no fenced-input entries. A leaf node does not hold its key. Its values are random bytes. It has no execution, no signatures and no network, and its block's transaction holds no block, receipt or history index.

## 7. Open questions for the founder

| # | Question | Recommendation |
|---|---|---|
| Q1 | **Which 48-byte hash for the tree?** | The same one the chain uses for block roots: one decision, in the Network P0s plan. Do not lock it before slice 1 reports the SP1 cycle cost of one proof under SHA3-384 and under SHA-384. If SHA-384 is slow in a guest, that is a cost on every bridge proof and you should see the number first |
| Q2 | **Keep redb, or move the state tables to a log-structured engine?** (An engineering call; listed because it sets what a validator's disk must do) | Keep redb for now, and do not treat that as settled. Slice 0 found that redb's cost of about one page per changed row sets the floor of the commit, in either node layout. An engine that writes changes as a log would lower that floor and bring its own crash model and audit. Slice 0b's run on a validator machine decides. It is the engine the store's crash tests and audit cover. Decide again after slice 3 measures the commit on a validator's own disk. The tree is written so that the engine can change without changing a root |
| Q3 | **Do fast-payment fences live forever?** | Yes for the first block, without their certificates, at about 840 bytes each. Ask the owner of fast payments for a deletion rule before the chain carries real volume. Without one, the fence namespace is the bloat risk of T1. Separately: say whether anyone must keep the certificates once they leave the state (2.6). My recommendation is that validators may prune them and the foundation's archive keeps them |
| Q4 | **Private balances at the reset: unshield before the freeze, or carry the shielded records whole?** | Carry them whole. The records become keyed entries and the note tree does not change. Unshielding forces every holder to act and reveals amounts |
| Q5 | **Account identity across the reset,** if the signature scheme and address format change | Before the freeze, each holder signs on the old chain a statement naming their new key; the export writes the account under the new address. An account that did not do so is carried as a claim record that the old key can claim once on the new chain. This needs the signatures spec's owner to agree: the new chain must still verify one ML-DSA-65 signature per claim |
| Q6 | **Which records are carried and which are dropped** (5.2) | Carry everything unless its owner shows that it guards nothing. The table of 5.2 is the starting list |
| Q7 | **The native supply.** 1,000 PFT of placeholder becomes 100 billion | Carry every balance atom for atom. The rest of the supply goes to accounts named in the first-block parameters file. The audit of 5.3 then checks: carried balances plus named allocations equal the new supply |
| Q8 | **How many past heights can a validator prove against?** | 1,024 blocks by default, a local setting. A prover that needs older state runs with a larger window. No archive role in the first release |
| Q9 | **Ordered scans** such as the best offer in a book have no proof in a tree over hashed keys | Accept for the first block: full validators do the scan from their own table, with a stated limit (R2). Design the proof when lightweight validators are designed |
| Q10 | **The batch-id check costs one permanent entry per block** (`ordered_batch`, 2.6). It must be in the state as long as the rule exists (R27) | Keep the entry for the first block. Ask Domagoj whether the batch id can be bound to its parent block so that a repeat is impossible by construction; if so the namespace and the rule go together |
| Q11 | **Who builds slices 4 and 5?** They are the weeks of work #506 names, in execution and consensus | Domagoj owns the design of both; agents build under his review. Slices 1 to 3 can start without him |
| Q12 | **The budgets** N1 and N2, and the write-set cap of R19 | Set N1 and N2 with the other budgets of the Network P0s plan, after slice 3's numbers on a validator disk. Set the cap so that a full block meets N1 |

## 8. Assumptions, and what I am unsure of

**Assumed:**

- The reset happens and the new chain starts at a new genesis. If state had to be converted on the live chain, section 5 does not apply and a second root function would have to be kept for replay.
- Validators hold the full state. Lightweight validators come later and are not designed here.
- The header keeps one `state_root` field of 48 bytes.
- Validators have local solid-state disks that flush honestly.
- Step 2 of #506 (fences without certificates) is safe. This design depends on the same argument: the certificate is bound by its digest and kept in history.

**Unsure of, in order of how much it matters:**

1. **Execution moved to keyed reads is the risk, not the tree.** About 130 whole-ledger reads and every execution path change. The shadow run of slice 4 is the control. I have not tried to port one transaction type.
2. **Ordered reads.** I did not survey how many execution paths need "the next entry in order" as the offer book does. Each one needs a keyed index with a limit, and none has a proof (Q9).
3. **A validator's memory and disk.** Slice 0 ran on a server with 122 GB of memory, where the whole 30 GB store sat in the operating system's cache. A validator has 8 GB. With the operating system's cache dropped before each block, a block of 1,000 writes took 1.0 to 1.3 s where the warm run took 0.2 to 0.4 s. A validator will be somewhere between. On the server's network volume the commit was 5.4 times slower than on its local disk. I do not know the flush cost of the validators' disks. Until slice 0b runs on a validator machine, no target of section 1 is shown for a validator.
4. **SP1 cost** of a 48-byte SHA-384 or SHA3-384 proof. Not measured (Q1).
5. **Rules that read history.** R27 needs every one found. I know of two (batch id, anchored effect) because #506 names them. I did not search for others.
6. **The key of each namespace** beyond the main ones in 2.2. I did not check that every list has a unique id today.
7. **Governance, shielded and bridge batches** have their own apply paths. #506 did not trace them and neither did I.
8. **Per-row tag versus none.** I keep it because the store has it today. Its value against an attacker who can already write the disk is small.
9. **The claim-record idea of Q5** is mine. It is not in any plan and has not been reviewed by the signatures spec's author.

**Not done in this work:**

- No node code was changed. Nothing here ran in a validator.
- The benchmark was not run on a validator-class machine, not pinned to a core, and the server was busy with other work.
- The cold run drops the operating system's cache before each block. It is not a run on an 8 GB machine: the store's own 1 GiB cache stays warm, and the server's disk is not a validator's.
- No sustained-load run: blocks were timed one at a time, and the separate pruning transaction was timed after each block, not while racing the next one.
- The line references were collected by search at `bdf79d75d`. A second reader then checked about 115 of them in sections 2, 3.1 to 3.3, 4 and 5 against the source, and sampled 19 lines of 3.4; what it found wrong is corrected. The rest of 3.4's lines were not each opened.
