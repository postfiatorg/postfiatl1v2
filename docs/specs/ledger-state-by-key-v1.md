# Ledger state by key v1 (new chain)

1. Today every block reads, hashes, and rewrites the whole ledger, so block time grows with ledger size; in pull request #506's 2,259-block archive, four-record whole-state work rose from 20.155 ms to 584.007 ms and fences reached 87.8% of the 47.26 MB ledger.
2. On the new chain, ledger state is stored as individual key-value entries committed under one SHA3-384 binary sparse Merkle tree, targeting a proposed 250 ms median block time (4 blocks/s) on a 4-vCPU, 8 GB RAM, 200 GB local-NVMe validator.
3. Each block reads, authenticates, and updates only the entries it touches and their tree paths, so per-block disk I/O and hashing stop growing linearly with ledger size.
4. A validator keeps keys, value digests, file offsets, and the upper tree in RAM, reads touched old values in parallel, and appends one checksummed commit record with one foreground `fsync` per block.
5. Resident index RAM still grows at about 110 bytes per live entry (~2.31 GB at 21 million entries; ~2.21 GiB RSS); v1 caps live state at 35 million entries (bounding the index to ~3.85 GB, while full validator RAM remains unmeasured), caps ordinary creation at 64 net-new rows/block (~1,700 existing-account transfers/s, up to 64 fast payments/s, up to 256 new accounts/s), and lasts ~38 hours at sustained max creation, ~13.5 days at 10 fast payments/s, or ~11.5 months at 100,000 new permanent rows/day before needing a RAM upgrade or state retirement.
6. Against a proposed 60 GB state disk allowance (inside 200 GB SSD), the 21-million-entry value checkpoint takes 20.88 GB and a 1,000-change state journal adds ~1.54 MB/block (~534 GB/day at 4 blocks/s, or ~3 MB/block with embedded block bundles and receipts); background checkpoint compaction triggers every 6 GiB of journal at 250 MB/s so disk stays bounded.
7. A standalone storage prototype on a shared host committed 30 cold 1,000-change blocks at 21 million entries in 96.73 ms median (126.63 ms p95, 135.35 ms max; 77.60 ms warm), matching an independent full-tree SHA3-384 root over 21,007,500 entries; the earlier `redb` prototype missed 250 ms at 1.86–6.96 s because of serial reads and copy-on-write commits.
8. That 96.73 ms result is a storage prototype on a shared machine, not a validator; across the wider comparison, two individual blocks exceeded 250 ms during reads (907.37 ms and 689.94 ms), and dedicated NVMe, validator execution, consensus, deletions, live compaction, crash-kill recovery, and sustained 4-blocks/s operation remain unmeasured and unbuilt.
9. This specification defines only the smallest correct first version on a clean new genesis (`G = 0`), deferring old-version pruning, snapshots, wallet proofs, and zero-knowledge state-proof guests without changing the block-1 state root.
10. Seven founder choices are open and marked on every rule that depends on them; nothing in this specification is built in the validator node yet.

**Terms used in this document.** A **fence** is a permanent record of a fast payment's final outcome that blocks spending its inputs twice. A **lane** is a settlement subsystem (such as FastPay, a bridge, or a private pool). **NAV** is the net asset value of a backed token. **Orchard** is the shielded private-payment pool. **SP1** is the zero-knowledge prover used to prove verifier execution. A **quorum certificate (QC)** is a set of validator signatures proving agreement on a block.

**Scope note.** Replacing whole-ledger files with keyed entries requires removing every consensus rule that scans whole collections or reads historical block files. This specification therefore covers the keyed store plus the four consensus boundaries that today depend on whole-state or historical-block reads: running supply totals (R9), historical validator rosters (R15), the 64-block clock window (R16), and batch replay identity (R18).

**Status:** Proposed specification for the new chain (`G = 0`). Supersedes the draft in pull request #520. Nothing is built in the validator node. Standalone storage prototypes exist on `state-speed` (`dba18ff95`) and in draft pull request #520 (`50bfc614e`).
**Code baseline:** [`public/main` at `cd480946c`](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). Prototypes: [`state-speed` at `dba18ff95`](https://github.com/postfiatorg/postfiatl1v2/tree/dba18ff95da2ca30bcb2b9c2323330e57c0074a8/benchmarks/state-speed) and [`crates/state_tree_prototype` at `50bfc614e`](https://github.com/postfiatorg/postfiatl1v2/tree/50bfc614eaca37428fdfd0953ecff6fb50816eac/crates/state_tree_prototype).
**Related specifications:** [FastPay storage performance v1](fastpay-storage-performance-v1.md) (keyed FastPay fences, certificates, reveals, and derived indexes — cited here and not restated); [Multi-Scheme Signatures v1](signatures-multischeme-v1.md) (new-chain address width and signature schemes).

---

## 1. Choices for the founder

**None of the seven choices below is decided.** Section 2 writes the rules for the recommended option (**A** in each row). Every rule that changes under **B** carries a `[Choice N]` tag.

| # | Choice | Option A (recommended) | Option B | Cost and user impact | Rules changed under B |
|---|---|---|---|---|---|
| **Choice 1** | Fast payments before a block commits | Settle fast payments inside each block (~250–500 ms) in v1; add pre-block spending in v2 if needed. | Launch v1 with pre-block spending, capacity reservations, and a 1-block pause on validator changes. | **A:** recipients wait ~250–500 ms to re-spend. **B:** halves per-validator admission budget, merges consensus/payment signing locks, and adds proof forwarding and rotation pauses. Matches [FastPay storage performance v1](fastpay-storage-performance-v1.md#choices-for-the-founder). | R3, R7, R19, **Appendix A** |
| **Choice 2** | Clean genesis vs. carrying old-chain records | Clean new genesis (`G = 0`), or plain balances only after holders drain old lanes. | Carry live fast-payment records, private pools, and in-flight bridges into genesis. | **A:** users drain old lanes before moving. **B:** adds five migration and audit rules, retired-validator proofs, deadline translation, and per-lane handoffs. | R1, R6, R16, R17 |
| **Choice 3** | Dedicated-NVMe test before node work | Run a 1-week dedicated-NVMe qualification of the resident-index, append-only log, and compaction engine before editing node code. | Integrate the resident-index and append-only log engine into the node in parallel with hardware testing. | **A:** 1 week upfront; avoids node rework if NVMe tails or compaction force a layout change. **B:** faster calendar start if layout passes first try, risking rework if it misses. (`redb` is already ruled out by 1.86–6.96 s timings.) | R12, R13 |
| **Choice 4** | How validator changes work | Signed validator-registry updates only, active on the block after activation height (including key rotation); reject the legacy numbered-set shortcut. | Keep both registry updates and the legacy numbered-set governance shortcut. | **A:** legacy numbered-set tests are updated or retired. **B:** requires dual historical roster derivation and separate attendance tracking to avoid checkpoint and late-vote splits. | R15, R16 |
| **Choice 5** | Permanent batch-ID table | Bind each block's batch ID to its height and parent hash and drop the permanent batch-ID table; keep only the 1-row history accumulator. | Store every past batch ID forever in state. | **A:** proposers stamp batch IDs for the target height instead of reusing pre-hashed batch files. **B:** adds ~126M permanent rows/year at 4 blocks/s, exhausting RAM and disk ceilings in months. | R1, R18 |
| **Choice 6** | Per-block, per-payment, and live-entry caps | Tight v1 caps: 64 inputs/payment, 64 KiB ordinary row, 1,000 changed and 64 net-new ordinary rows/block, 35M live entries (~3.85 GB index), 2 MiB proposal in 4 MiB frame, 35 validators. | Keep existing caps (2,048 inputs, larger rows, 64 pre-state effects, 128 validators, no live-entry cap). | **A:** up to ~1,700 existing-account transfers/s, 64 fast payments/s, and 256 new accounts/s; >64-coin consolidations split across ~250 ms blocks; reaches 35M permanent rows in ~38 h at max creation, ~13.5 days at 10 fast payments/s, or ~11.5 months at 100k rows/day (exits stay open). **B:** one 2,048-input payment writes 4,105 rows, blows 250 ms, and can exhaust 8 GB RAM in hours. Matches [FastPay storage performance v1](fastpay-storage-performance-v1.md#choices-for-the-founder). | R2, R3, R11, R15, R17 |
| **Choice 7** | Minimal v1 scope and hash choice | Ship v1 live-tip-only (no pruning), replay-only sync (no snapshots), and no wallet proof API or SP1 guest yet; keep SHA3-384 pending one 1-day depth-384 SP1 check against SHA-384 before block 1. | Build pruning, snapshots, wallet proofs, and SP1 guests in v1, or change the tree shape or hash family now. | **A:** late joiners replay from archival/seed nodes until v2 snapshots land; if SHA-384 wins the 1-day check, only `H` in R4/R5/Section 3.3 changes (same 48-byte width). **B:** more than doubles v1 scope with no block-1 root benefit. | R4, R5, R13, R17 |

---

## 2. Smallest correct first version (numbered rules)

Every rule applies from genesis (`G = 0`). Exact byte formats live in [Section 3](#3-exact-byte-encodings-normative).

### 2.1 Key space, value encoding, and FastPay alignment

#### R1. Key space and namespace isolation `[Choice 2, Choice 5]`
- **Status:** Not built in node. Prototype prefix keying: [`tree.rs:35-45`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L35-L45).
- **Rule:**
  1. Committed state maps raw byte keys `K` to canonical byte values `V` within the genesis namespace registry of [Section 3.1](#31-key-space-and-namespace-registry).
  2. Collection prefixes end with `/`; singletons contain no `/`. No collection prefix may prefix another, and no non-FastPay namespace may start with `fastpay_`.
  3. Fixed-width IDs store raw bytes decoded from lowercase hex at the boundary. Variable-width components prefix with `u32be(len)`, except `fastpay_*` keys which use [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format). Adding a namespace requires a governed protocol upgrade.
  4. Present zero values differ from absence: zero-balance `account/` rows keep `sequence` and key binding, and zero-balance `trustline/` rows keep authorization and limits. `ordered_batch/` does not exist (R18).
- **Proving test:** Colliding tuples `("ab", "c")` vs. `("a", "bc")` encode distinctly; uppercase hex and undeclared prefixes fail; zero-balance accounts reject repeated sequences and zero-balance trustlines retain limits after restart.

#### R2. Canonical binary value encoding and row size caps `[Choice 6]`
- **Status:** Not built.
- **Rule:**
  1. Every non-FastPay value begins with version byte `0x01` followed by big-endian primitives (`u8`..`u128be`, `u32be`-prefixed bytes and lists, `0x00`/`0x01` options, `u8` enums), with no unused alignment bytes between fields and no trailing bytes after the final field.
  2. Accept a value only when canonical decode followed by re-encode reproduces the exact bytes. JSON is never committed state.
  3. Every ordinary state row is capped at **65,536 bytes (64 KiB)**. Multi-member structures (rosters, committees, route nonces) partition into per-member or per-item rows.
  4. `fastpay_certificate/` and tag-`0x01` `fastpay_reveal/` values use envelope `E` from [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format), bounded by committee size, Choice 6's 64-input cap, and R11's proposal-wire cap.
- **Proving test:** Reject wrong version bytes, overlong integers, option tags `> 1`, unknown enums, trailing bytes, and a 65,537-byte ordinary row while accepting 65,536 bytes. Reconstruct a 35-member v1 roster (and in codec unit tests, 128 members and 8,192 route nonces) from rows all under 64 KiB.

#### R3. FastPay integration on the new chain `[Choice 1, Choice 6]`
- **Status:** Not built. Reference baseline at `cd480946c`: `crates/execution/src/owned_transfer_recovery.rs:1296-1378`, `crates/execution/src/owned_transfer.rs:156,806-816`.
- **Rule:** All `fastpay_*` rows follow [FastPay storage performance v1](fastpay-storage-performance-v1.md) (R1–R6, R8, `#commitment-format`) and fold directly into the global tree with no extra prefix:
  1. Recovery runs **V2-only** from genesis; legacy V1 recovery is disabled.
  2. Under Choice 1 Option A, `owned_apply_v3` returns `Unsupported("pre_anchor_disabled")` and certificates settle inside ordered blocks (~250–500 ms) with no unanchored overlay. Option B activates [Appendix A](#appendix-a-conditional-pre-block-fastpay-choice-1-option-b-only).
  3. Owned output IDs use `first 32 bytes of H("postfiat.owned-output.v2" || 0x00 || lock_id || u32be(output_index))`, preventing cross-order output collisions. The per-account soft cap applies only to sender-owned change or wrap outputs, never incoming transfers.
  4. FastPay committee rows omit `genesis_hash` and derive active signers directly from R15's `signing_roster`.
- **Proving test:** Verify Vector B ([Section 3.5](#35-reproducible-test-vectors)) folding `fastpay_fence/` beside `account/`; assert `owned_apply_v3` returns `pre_anchor_disabled`; settle an ordered transfer and a V2 reveal under two signer subsets for one order; confirm distinct output IDs across distinct `lock_id`s and acceptance of incoming transfers at recipient soft cap.

### 2.2 State root and genesis

#### R4. Binary sparse Merkle tree root `[Choice 7]`
- **Status:** Prototype only: [`tree.rs:68-179,589-605`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L68-L179) (`dba18ff95`) and [`crates/state_tree_prototype/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/50bfc614e/crates/state_tree_prototype/src/lib.rs) (`50bfc614e`).
- **Rule:** Using raw SHA3-384 (`H`, 48 bytes; locked after a 1-day depth-384 SP1 cycle check against SHA-384 before genesis), compute `key_hash`, `value_hash`, and `leaf` per [Section 3.3](#33-hash-preimages-and-domain-tags). Partition by MSB-first bits of `key_hash` (`0` left, `1` right): `T(empty, d) = 0^384`, `T({e}, d) = leaf(e)`, and for `|S| > 1`, `T(S, d) = H(0x01 || T(S0, d+1) || T(S1, d+1))`. The bare root is `tree_root = T(all live entries, 0)`. Only a lone leaf lifts; a multi-leaf subtree beside empty still hashes. Distinct keys colliding on `key_hash` invalidate the update. Absent deletes are no-ops; deleting the final entry yields 48 zero bytes. Physical layout, bucket partitioning, insertion order, and block batching never enter commitment preimages.
- **Proving test:** Top-down recursive reference and incremental resident-bucket engine match on empty, singleton, 383-bit shared-prefix, split, collapse, absent put-then-delete (zero net writes), reordered history, delete-to-empty, and Vectors A–B; using `crypto_provider::hash_bytes` fails the vectors.

#### R5. Domain-wrapped header root `[Choice 7]`
- **Status:** Prototype only for wrapper math ([`crates/state_tree_prototype/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/50bfc614e/crates/state_tree_prototype/src/lib.rs)); node header wiring not built. Baseline `block_id`: `crates/ordering_fast/src/consensus_v2.rs:276-360` at `cd480946c`.
- **Rule:** Compute `state_root` using tag `0x04` ([Section 3.3](#33-hash-preimages-and-domain-tags)) over `(chain_id, genesis_hash, protocol_version, tree_root)` and commit it in the signed header (raw 48 bytes in binary; 96 lowercase hex in JSON APIs), feeding `block_id`. The 48-byte width keeps existing finality and receipt verifiers unchanged.
- **Proving test:** Reproduce wrapped Vectors A–B; flipping 1 bit of `tree_root`, `chain_id`, `genesis_hash`, or `protocol_version` changes `state_root` and `block_id` and invalidates header signatures.

#### R6. Nonrecursive clean genesis `[Choice 2]`
- **Status:** Not built.
- **Rule:** Build genesis (`G = 0`) from closed parameters and initial entries (`account/` allocations, `supply_native`, `count_live_entries`, governance parameters, and genesis `validator_roster_meta/` + `validator_roster_member/` with `first_active_height = 1`). Compute `genesis_tree_root = T(genesis_entries, 0)` first, then derive `genesis_hash` using tag `0x07` ([Section 3.3](#33-hash-preimages-and-domain-tags)). No committed entry schema may embed `genesis_hash`, `chain_id`, or `protocol_version`. `history_ordered` is absent at height 0 and seeded on block 1.
- **Proving test:** Independently reproduce Vector E ([Section 3.5](#35-reproducible-test-vectors)) with no circular references; reject any genesis entry embedding `genesis_hash` or pre-populating `history_ordered`.

### 2.3 What a block reads and writes

#### R7. Single-writer daemon and canonical intra-block phase order `[Choice 1]`
- **Status:** Not built. Replaces multi-process store leasing at `crates/node/src/validator_catch_up.rs:18-20,53-58` and `crates/storage/src/transactional/generation.rs:6-29` (`cd480946c`).
- **Rule:** One validator daemon holds exclusive write ownership and serves concurrent RPC reads from pinned immutable views. Every block `h >= 1` executes eight phases in exact order:
  1. Authenticate parent linkage (R16 step 1).
  2. Derive pre-execution `signing_roster(h)` and write roster rows if new (R15).
  3. Stage and validate `(block_time_ms, late_votes)`, fill `recent_block[h - 1].block_id`, record `late_vote_seen/`, evict `h - 64`, and write `recent_block[h]` with `block_id = None` (R16 steps 3–7).
  4. Execute ordered FastPay effects (and pre-state effects only if Option B is active) followed by batch transactions sequentially through keyed `StateView`.
  5. Enforce supply and NAV conservation (R9) and update counters including `count_live_entries` (R10).
  6. Validate parent-bound `batch_id` and step `history_ordered` (R18).
  7. Canonicalize the final write set and check R11 caps.
  8. Compute `tree_root(h)`, `state_root(h)`, then `block_id(h)`.
  Rejected blocks publish zero changes.
- **Proving test:** Concurrent RPC readers observe complete `h - 1` or `h` with no cache wipe across commits; two implementations executing a mixed block (roster activation, `h - 64` late vote, transfer, fee-bearing failed tx) emit identical receipts, `tree_root(h)`, and `block_id(h)`.

#### R8. Authenticated reads and removal of whole-state paths
- **Status:** Prototype only for authenticated reads ([`tree.rs:244-267,479-525`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L244-L267) at `dba18ff95`); node removal not built. Whole-state sites to remove at `cd480946c`: `read_ledger()`, `read_fastpay_ledger()`, `crates/node/src/storage_vote_guard.rs:110-118`, `crates/node/src/storage_commit.rs:2788-2833`.
- **Rule:** Every execution and RPC read pins `(height, tree_root, state_root)` in one view. Reading a present key fetches its sealed value by offset, checks the 49-byte local HMAC-SHA3-384 tag, checks `H(0x02 || V) == leaf.value_hash`, and authenticates the touched bucket and ancestor path up to `tree_root`. Absence reads authenticate the touched bucket and ancestors up to `tree_root`. Delete all whole-ledger reads, post-commit sidecar copies, and whole-history scans in active lanes from the new-chain node crate.
- **Proving test:** Flip 1 value byte, swap an older valid-MAC row for the same key, delete a value on disk, or tamper with a resident leaf/ancestor hash (`modified_resident_leaf_is_rejected_before_publication`, `tree.rs:757-777`); every case fails before execution or commit. Build check confirms zero `read_ledger()` or `read_fastpay_ledger()` references remain.

#### R9. Atomic supply and NAV conservation
- **Status:** Not built. Replaces whole-collection sums at `crates/node/src/block_replay_wallet.rs:3357-3381` and `crates/node/src/state_commitment.rs:594-644` (`cd480946c`).
- **Rule:** Maintain running `u128` totals in `supply_native`, `supply_asset/`, and `supply_asset_family/` with checked arithmetic:
  1. Sum each custody delta once across active v1 custody namespaces (`account/`, `trustline/`, `escrow/`, `owned_object/`, `shielded_reserve/`, `private_fees_collected`; future lane upgrades add their custody namespaces on activation). Reject unknown assets, duplicates, and overflow.
  2. Enforce `supply_native_after == supply_native_before - pre_state_fee_burns - tx_receipt_fee_burns` (including fees on failed receipts) and `<= genesis_native_supply`.
  3. Enforce `supply_asset <= asset.max_supply`, `supply_asset_family <= family_root.max_supply`, and (when NAV assets are active) `global_supply <= nav_asset.circulating_supply` for `finalized_epoch > 0` on any balance, mint/burn, cap, or NAV update.
- **Proving test:** From `100`, apply a 2-atom FastPay burn and 1-atom failed-tx fee -> accept `97`, reject `98` even when balances sum to `98`; reject family child-series mint over family cap, NAV `circulating_supply` drop below live supply, duplicate custody, and unknown assets.

#### R10. Atomic counters, live-entry tracking, and reusable staged roots
- **Status:** Not built.
- **Rule:** Maintain committed singleton `count_live_entries` (exact live key count in the global tree) and `u64` counters under `count/` for every protocol length or per-owner cap (deleted at 0), updated atomically with their rows. Cache staged block roots in memory under `(chain_id, genesis_hash, protocol_version, parent_block_id, parent_tree_root, height, block_time_ms, late_votes_digest, payload_hash, fastpay_effects_digest)`; reuse on exact parent match and deterministically recompute on miss or restart.
- **Proving test:** Fill a counted cap with constant semantic reads, reject cap + 1, delete one, accept next; confirm `count_live_entries` equals live keys across mixed puts/updates/deletes; send 5 proposals to a 4-slot stage cache, alter `block_time_ms`, and restart between vote and commit with identical roots.

#### R11. Deterministic work meter, live-entry ceiling, and block caps `[Choice 6]`
- **Status:** Not built.
- **Rule:** Canonicalize writes by last-write-wins, removing unchanged puts and absent deletes. From parent state, the canonical write set, and the **pre-vote proposal** (all known before voting; excludes the block's own `ConsensusV2Commit`), meter five deterministic dimensions:
  1. `changed_entries`: canonical write count.
  2. `net_new_entries`: canonical inserts minus deletes (`i64`).
  3. `unioned_nibble_prefixes`: distinct 4-bit nibble prefixes (`depth 0..=96`, root through lifted terminal or first empty slot) in the union of all changed keys' pre- and post-state paths, counting shared prefixes once per block.
  4. `ordinary_state_bytes`: sum over ordinary-row changes of `1 + 4 + len(K) + 4 + len(V)` (put) or `1 + 4 + len(K)` (delete).
  5. `proposal_wire_bytes`: exact raw-binary byte length of the pre-vote `proposal_payload` ([Section 3.4](#34-certified-block-bundle-and-local-storage-formats)).

  **Budget nesting and v1 limits (`MAX_ACTIVE_VALIDATORS_V1 = 35`):**
  - **`B_ord + B_sys = B_total`** and **`B_fp ⊂ B_ord`** across every dimension (FastPay consumes ordinary capacity, never `B_sys`, and shares `MAX_NET_NEW_ENTRIES_ORD`):
    - `B_total`: `1,000` entries, `7,500` nibble prefixes, `512 KiB` ordinary state bytes, `2,048 KiB` (`2 MiB`) `proposal_wire_bytes`.
    - `B_sys` (compulsory protocol writes and user exits/cleanup): `150` entries, `1,200` prefixes, `160 KiB` ordinary state bytes, `512 KiB` `proposal_wire_bytes`.
    - `B_ord` (ordinary admission): `850` entries, `6,300` prefixes, `352 KiB` ordinary state bytes, `1,536 KiB` `proposal_wire_bytes`, and **`MAX_NET_NEW_ENTRIES_ORD = 64`** net-new entries/block.
    - `B_fp` (FastPay sub-cap inside `B_ord`): `64` inputs and `8` outputs per order (`<= 139` standalone writes), and per-block `16` effects, `500` entries, `3,500` prefixes, `256 KiB` ordinary state bytes, `1,024 KiB` `proposal_wire_bytes`, `<= 64` net-new entries.
  - **Live-entry RAM ceiling and recovery:** `MAX_LIVE_ENTRIES_V1 = 35,000,000` (bounds the ~110 B/entry resident index to `<= ~3.85 GB` on an 8 GB validator). At `count_live_entries >= 35,000,000`, reject ordinary transactions with `net_new_entries > 0`; updates, deletions, transfers between existing accounts, and `B_sys` exits stay open. Deleting deletable rows (`owned_object/`, `escrow/`, `count/`) frees slots immediately. Because `account/` and `fastpay_fence/` rows are never deleted in v1, permanent saturation on a zero-fee devnet requires a devnet reset or a governed ceiling upgrade paired with more validator RAM; on public mainnet, the pre-mainnet fee schedule (Section 6 item 8) prevents cheap saturation.
  - **Worst-case path bound:** For `r` semantic reads and `k` changed entries, path work is at most `(r + k) * 96` nibble steps (384 bits); `unioned_nibble_prefixes <= 7,500` caps hashing even under crafted keys with long shared prefixes.

  **Worked budget checks:**
  - *1,000 uniform changes:* Expected `unioned_nibble_prefixes` is **3,824** at 1M entries, **4,671** at 11M, and **4,942** at 21M (~5,500 at 100M) — all inside `7,500` (`B_ord = 6,300` fits 850 ordinary changes at ~4,240), while 500 crafted 80-bit-prefix pairs (~9,650 prefixes) are rejected.
  - *Worst-case compulsory block (`n = 35`):* Roster activation (`1` meta + `35` ML-DSA-87 members ≈ `36` rows, `~92.1 KiB`), clock (`3` rows, `~0.2 KiB`), `h - 64` evictions (`<= 35` deletes, `~1.5 KiB`), and `history_ordered` + `supply_native` + `count_live_entries` (`3` rows, `~0.1 KiB`) total **77 rows, ~94 KiB, `<= 600` prefixes**. Adding up to 32 late votes (R16 step 5: `<= 32` rows, `~2 KiB` state, `<= 150 KiB` raw binary wire) gives **109 rows, ~96 KiB state, `<= 1,050` prefixes, `<= 160 KiB` proposal wire** — inside `B_sys` with exit headroom. Raising `MAX_ACTIVE_VALIDATORS_V1` above 35 requires raising `B_sys` and `B_total` atomically in the same activation.
  - *Commit reserve (`2,048 KiB` inside `4 MiB` `PFBLK1`):* In raw binary, one ML-DSA-87 vote is ~4.7 KiB; at `n = 35, q = 24`, one QC is ~113 KiB, and one full timeout certificate carrying 32 late votes (`150 KiB`) is **~263 KiB**. Thus 2 commit QCs (`226 KiB`) + 1 full timeout certificate (`263 KiB`) + up to **`12` `prior_qcs`** (`1,356 KiB`) + `~10 KiB` framing total **`1,855 KiB <= 2,048 KiB`**, leaving **`193 KiB`** of headroom (`~940 KiB` total at `n = 16`).
  - *Throughput and lifetime at 4 blocks/s:* `B_ord` supports up to **~1,700 existing-account transfers/s** (425 two-account updates/block, zero net-new entries), **up to 64 fast payments/s** (16 effects/block; 16 1-in/1-out confirmations create 48 permanent rows `<= 64`), and **up to 256 new accounts/s**. At permanent-row rates, 35M entries lasts **~38 hours** at sustained 256 rows/s, **~13.5 days** at 10 fast payments/s (30 permanent rows/s), or **~11.5 months** at 100,000 new permanent rows/day.

- **Proving test:** Absent put-then-delete `[(K, Some(v)), (K, None)]` yields `changed_entries == 0` and zero tree writes; two engines emit identical charges on 1,000 uniform changes at 21M (pass), 500 80-bit-prefix pairs (fail), 35-validator activation + 32 late votes + 35 evictions (pass in `B_sys`), 65 net-new ordinary rows (fail), 65-input FastPay order (fail), `B_fp` + ordinary exceeding `B_ord` (fail), and `+1` over every limit; at `count_live_entries == 35,000,000`, ordinary creation fails while existing-account transfer, deletion, and `B_sys` exit pass.

### 2.4 Commit record, sync, and crash recovery

#### R12. Single-record atomic commit and single foreground sync `[Choice 3]`
- **Status:** Prototype only for state-only WAL ([`tree.rs:539-578`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L539-L578) at `dba18ff95`); integrated commit not built.
- **Rule:** Keep the live resident index `(key_hash, value_hash, file_id, u64 offset, u32 len, u64 birth_height, u64 last_modified_height)` (~110 B/entry in compact representation) and cached upper binary tree (20-bit buckets + 20 levels above) in RAM. To commit certified block `h`:
  1. Fetch touched old sealed rows via parallel `pread` and authenticate rows and touched paths against `parent_tree_root` (R8).
  2. Seal put values with 49-byte HMAC-SHA3-384 tags, update resident buckets and ancestors, and compute `new_tree_root` and `state_root`.
  3. Append **one** `PFWAL1` record ([Section 3.4](#34-certified-block-bundle-and-local-storage-formats)) embedding the complete `PFBLK1` bundle, receipts, `u32be`-length put/delete ops (fixing prototype `tree.rs:552`'s `u16` limit so 65,536-byte rows and larger `fastpay_certificate/` rows fit), roots, and trailing SHA-256 checksum.
  4. Issue **one** foreground `fsync`, then atomically publish the new resident tip and read view.
  Vote-guard marks (`state.json`, R19) sync on the separate vote-signing path; background compaction and optional archiving (R13) sync once per compaction cycle, never on the foreground block path.
- **Proving test:** Syscall trace across 30 blocks shows exactly 1 foreground journal `fsync`/`fdatasync` per block; commit 65,536-byte ordinary and 90 KiB `fastpay_certificate/` rows cleanly; kill before `fsync` (recovers `h - 1`) and after `fsync` (recovers complete `h` with bundle, receipts, and state aligned).

#### R13. Crash recovery and background checkpoint compaction `[Choice 3, Choice 7]`
- **Status:** Prototype only for clean WAL replay ([`tree.rs:640-692`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L640-L692) at `dba18ff95`); compaction and torn-tail kill recovery not built.
- **Rule:** Live state persists strictly as an immutable checkpoint (`checkpoint-<H>.pack` + `.manifest`), sequential journal segments (`journal-<start>.wal`) from `H + 1`, and an atomically replaced `CURRENT` pointer — zero persisted tree-node pointers or `tree_stale_v0` lists (eliminating copy-on-write amplification and `child.version` ABA corruption).

  **Startup recovery:**
  1. Read `CURRENT`, verify manifest checksum and pack length, scan `checkpoint-<H>.pack` sequentially to rebuild the resident index/tree, and require `rebuilt_root == manifest.tree_root` and header match at `H`. (Cold startup scan of 20.88 GB at 21M entries is an unmeasured startup-only cost, projected ~10–40 s on local NVMe and measured in Section 5.2.)
  2. Replay journal records from `H + 1` verifying length, height sequence, `prev_tree_root`, row HMACs, recomputed `new_tree_root`, and trailing SHA-256 checksum.
  3. Truncate a partial or corrupt final trailing record strictly to the last complete valid record boundary and `fsync`; fail closed and fence voting (R19) on any non-trailing corruption or pin mismatch.
  4. Reconcile `state.json` against recovered `H_commit` (marks `<= H_commit` finalized; `H_commit + 1` locks retained; missing/regressed `state.json` fences permanently).

  **Background checkpoint compaction (consistent snapshot at `H'`, paced up to 35M entries):**
  1. *Trigger:* Start a compaction cycle whenever active journal segments reach **`MAX_JOURNAL_BYTES = 6 GiB`** (`6,442 MB`) and rotate foreground appends to `journal-(H'+1).wal`. At ~3.0 MB/block production bundles (`12 MB/s` at 4 blocks/s), 6 GiB fills in **~537 s (~9.0 min)**; even at theoretical worst-case saturation (~6.0 MB/block = `24 MB/s`), 6 GiB fills in **~268 s (~4.5 min)**.
  2. *Point-in-time snapshot consistency without doubling RAM:* Pin old file descriptors (`checkpoint-<H>.pack` and `<= H'` journals) and activate a temporary `compaction_prev_map`. While compaction runs, whenever a foreground commit at `h > H'` overwrites or deletes a key whose `last_modified_height <= H'`, it records that key's pinned `H'` `(file_id, offset, len)` in `compaction_prev_map` once before updating the live bucket. The compactor walks buckets in order, reading from `compaction_prev_map` when present, skipping keys with `birth_height > H'`, and reading live pointers otherwise — yielding a byte-exact snapshot of `tree_root(H')`. Peak extra RAM is a **16 MiB I/O buffer** plus `compaction_prev_map` (at most `139 s * 4,000 changes/s * 68 B ≈ 36.1 MiB` at 35M worst-case load -> **`<= 52.1 MiB` total**, never a second 2.31 GB index).
  3. *Throttled write and optional block archive:* Stream live sealed `(K, V)` rows in `key_hash` order into `checkpoint-<H'>.pack` at **`COMPACT_MAX_WRITE_MB_S = 250 MB/s`** (~10–25% of sequential NVMe bandwidth): **84 s** for 20.88 GB at 21M entries and **139 s** for ~34.8 GB at the 35M ceiling — well inside both the 537 s typical cycle and the 268 s saturation cycle. Before retiring journal segments `<= H'`, nodes serving replay sync copy the embedded `PFBLK1` bundles from those synced segments into append-only `blocks-<start>.pack` archive files and `fsync` the archive segment (preserving 1 foreground `fsync`/block with zero durability gap).
  4. *Atomic publish and in-place repoint:* Write `checkpoint-<H'>.manifest` (verifying its folded root equals `tree_root(H')`), `fsync` pack + manifest, atomically rename `CURRENT.tmp` -> `CURRENT`, and `fsync` the directory. Walk buckets in place to repoint every entry with `last_modified_height <= H'` to its new offset in `checkpoint-<H'>.pack`, then drop `compaction_prev_map`.
  5. *Reclamation:* Once repointing and `< H'` read views finish, unlink the superseded checkpoint and `<= H'` journal segments. Peak state disk is **`2 * checkpoint + 2 * 6 GiB`**: **~54.6 GB** at 21M entries (inside the 60 GB state allowance) and **~82.5 GB** at the 35M ceiling (inside 200 GB SSD).

- **Proving test:** Truncate the final journal record at 1 byte, mid-header, mid-value, and mid-checksum -> clean recovery to `h - 1` passing `verify-state`; corrupt 1 bit in a non-trailing record or checkpoint -> startup refuses and fences voting; run concurrent foreground overwrites, inserts, and deletes during compaction and verify `checkpoint-<H'>.pack` reproduces `tree_root(H')` bit-for-bit; kill compactor mid-pack, pre-rename, post-rename pre-repoint, and pre-unlink -> zero lost blocks or archived bundles.

#### R14. Offline state verification (`verify-state`)
- **Status:** Prototype only for full-tree rebuild ([`tree.rs:589-605`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L589-L605) at `dba18ff95`); CLI tool not built.
- **Rule:** Offline `verify-state` reads `CURRENT`, checkpoint, and active journal from disk without trusting any cached tree or read summary, checks every canonical value (R2), independently computes `T(all live entries, 0)` (R4) and wrapped `state_root` (R5), checks against the operator-trusted genesis or checkpoint pin, and recomputes `count_live_entries`, every `supply_*`, `count/`, `validator_roster_meta/`, and derived `fastpay_*` row.
- **Proving test:** Exits 0 on a clean store; independently injecting an extra row, deleted row, altered `count_live_entries` or `count/`, altered `supply_native`, altered `fastpay_spent/`, or malformed value exits non-zero naming the offending key.

### 2.5 Validator-set changes and block clock

#### R15. Validator-set changes and signing roster `[Choice 4, Choice 6]`
- **Status:** Not built. Current dual paths and `< h` vs. `<= h` split at `cd480946c`: `crates/node/src/block_replay_wallet.rs:1693,1899`, `crates/node/src/governance.rs:2830`, `crates/types/src/shielded_bridge_governance.rs:1604`, `crates/node/src/block_clock.rs:141-180`.
- **Rule:**
  1. Reject `GOVERNANCE_KIND_VALIDATOR_SET` by consensus; all changes (`ADMIT`, `REMOVE`, `ROTATE_KEY`) use `validator_registry_updates` (at most one pending; active count `<= MAX_ACTIVE_VALIDATORS_V1 = 35` unless raised atomically with `B_sys` and `B_total`).
  2. Every update — **including `ROTATE_KEY`** — activates strictly at `h = activation_height + 1` (`update.activation_height < h`); block `activation_height` uses the prior roster and keys.
  3. Sort active members by UTF-8 `validator_id`, compute `quorum = bft_quorum_threshold(member_count)` and domain-independent `roster_digest` (tag `0x05`, Section 3.3), and write permanent `validator_roster_meta/` + `validator_roster_member/` rows at `h = 0` (`first_active_height = 1`) and pre-execution at `h = activation_height + 1`; never delete roster rows.
  4. Use this exact `signing_roster(h)` for both `ConsensusV2Commit` and late attendance votes targeting `h`.
  5. Checkpoint verification recomputes `block_id` from signed header fields against the operator `(h, id)` pin before trusting `state_root`, then authenticates `recent_block[h]`, `validator_roster_*`, recomputed `roster_digest`, and `QC_h`.
- **Proving test:** `ADMIT`, 6-to-5 `REMOVE`, and `ROTATE_KEY` at `activation_height = 100` each verify block `100` only under prior roster/key and `101` only under new roster/key, write `validator_roster_meta[d_new]` at `101`, accept removed `v5`'s late vote for `100` inside `101`, reject `GOVERNANCE_KIND_VALIDATOR_SET`, and reject a mismatched pinned `block_id`.

#### R16. Block clock and one-block-lagged block identity `[Choice 2, Choice 4]`
- **Status:** Not built. Current clock/ID baseline at `cd480946c`: `crates/ordering_fast/src/consensus_v2.rs:341-360,448`, `crates/node/src/block_finality.rs:4515-4517`, `crates/types/src/block_clock_types.rs:31,101,128`, `crates/node/src/block_clock.rs:784-796`.
- **Rule:** Active from `h = 1` (`G = 0`). At every `h >= 1`, run steps 1–9 in exact order with zero historical block-file reads:
  1. Map `h == 1` `"genesis"` to `consensus_v2_genesis_parent_id(domain)`, else `committed_tip.block_id`, and require `header.parent_block_id == expected_parent`.
  2. Derive `signing_roster(h)` (R15).
  3. Stage `(block_time_ms, late_votes)` *before* execution; require `1 <= block_time_ms <= u64::MAX - 1`, strict increase for `h > 1`, and voter-only `<= local_now_ms.saturating_add(10_000)` (`BLOCK_TIME_MAX_FUTURE_DRIFT_MS`).
  4. For `h > 1`, require `recent_block[h - 1].block_id == None` and fill `Some(expected_parent)`.
  5. Validate `late_votes`: length `<= min(max_late_votes_per_block(n, q), 32)`, strict `(voted_height, validator_ordinal)` order, `1 <= v < h`, `h - v <= 64`, `late_vote_admissible` true, `block_id == recent_block[v].block_id`, membership in `voted_roster`, valid signature, and absent `late_vote_seen[(v, validator)]`; write `0x01`.
  6. If `h > 64`, evict `evict_h = h - 64` **inside block `h`** by deleting `recent_block[evict_h]` and every present `late_vote_seen[(evict_h, m)]` across `voted_roster(evict_h)` (including any written in step 5 for `h - 64`).
  7. Write `recent_block[h] = (block_time_ms, signing_roster(h).digest, block_id: None)`.
  8. Never delete `validator_roster_*` rows.
  9. Run R7 steps 4–8 to compute `tree_root(h)`, `state_root(h)`, then `block_id(h)`.
  Timeout reproposals carry `(block_time_ms, late_votes)` on wire rather than reading local disk.
- **Proving test:** At `h = 1` reject `0` and `u64::MAX`, accept `1` (`block_id = None`); at `h = 2` accept late vote for `1` and fill `recent_block[1].block_id`; at `h = 65` accept late vote for `1`, reject duplicate `(1, v0)`, and end with `recent_block[2..=65]` (64 rows) and zero `late_vote_seen[(1, *)]`; at `h = 66` reject `v = 1`; reject unsorted/`> 32`/wrong-roster votes identically on voter and replay; voter rejects `+10_001 ms` drift while replay ignores wall clock.

### 2.6 Sync by block replay and voting guard

#### R17. Self-contained certified block replay `[Choice 2, Choice 6, Choice 7]`
- **Status:** Not built. Current baseline at `cd480946c`: `crates/node/src/consensus_v2_finality.rs:389-410`, `crates/types/src/core_chain.rs:936-941`, `crates/node/src/lib.rs:317`.
- **Rule:** Sync in v1 replays certified raw-binary `PFBLK1` bundles ([Section 3.4](#34-certified-block-bundle-and-local-storage-formats)) sequentially from trusted genesis `G = 0` (`h = 1..=tip`), served by archival/seed nodes retaining `blocks-<start>.pack` (R13). Each bundle fits inside `4 MiB` (`MAX_NODE_TRANSPORT_FRAME_BYTES`): `<= 2 MiB` proposal payload (R11) plus `<= 2 MiB` `ConsensusV2Commit` (`prior_qcs.len() <= min(signing_roster(h).member_count, 12)` in v1 without compact votes, plus any full `timeout_certificate` carrying up to 32 late votes; exceeding 12 consecutive view-change QCs at `n = 35` requires activating compact votes or a governed frame increase). Verification MUST call `verify_consensus_v2_commit` with an **empty** `ConsensusV2QcGraph::default()`; local QC or history files may never alter validity. Recompute `payload_hash`, `batch_id` (R18), `state_root`, and `block_id` strictly from bundle and parent state.
- **Proving test:** Replay valid blocks, view changes with 12 `prior_qcs` + full timeout cert with 32 late votes, a missing required `prior_qc`, `prior_qcs.len() == 13`, a wrong-domain QC, and a tampered payload on warm and history-free nodes; both agree identically on acceptance, rejection, receipts, `tree_root`, and `block_id`.

#### R18. Parent-bound batch identity `[Choice 5]`
- **Status:** Not built. Replaces `ORDERED_BY_ID` (`crates/storage/src/transactional.rs:78,1011-1048`) and updates `OrderedHistoryCommitment` (`crates/storage/src/ordered_history.rs:18-75`) at `cd480946c`.
- **Rule:** Compute `batch_id` via tag `0x06` ([Section 3.3](#33-hash-preimages-and-domain-tags)) from `(height, parent_block_id, batch_kind, payload_hash)` (`consensus_v2_genesis_parent_id(domain)` at `h == 1`) and reject mismatches. Maintain only the 1-row `history_ordered` accumulator (tag `0x08`, seeded from genesis at `h = 1`, stepped each block); drop `ordered_batch/`.
- **Proving test:** Reproduce Vectors D and F ([Section 3.5](#35-reproducible-test-vectors)); identical payload at `h + 1` produces a new `batch_id`, reusing height `h`'s `batch_id` fails, and `history_ordered` stays 1 row after 10,000 blocks.

#### R19. Voting parent guard `[Choice 1]`
- **Status:** Not built. Current guards at `cd480946c`: `crates/node/src/storage_vote_guard.rs:15-124`, `crates/node/src/validator_signer_guard.rs:1-20`.
- **Rule:** Enable proposal/vote signing only when holding the exact committed parent tip and verifying `chain_id`, `genesis_hash`, `protocol_version`, activation schedule, full-verification marker, `parent_block_id`, finalized height, `history_ordered.height == height`, and reconciled persist-before-sign `state.json` via bounded keyed reads (R8). Any mismatch, missing marker, stale ordered tip, or lost/regressed `state.json` fences signing permanently until `ROTATE_KEY`.
- **Proving test:** Wrong parent at expected height, deleted verification marker, stale `history_ordered.height`, or wiped `state.json` each keep voting observably fenced with zero emitted votes.

---

## 3. Exact byte encodings (normative)

Integers are unsigned big-endian (`u8`, `u16be`, `u32be`, `u64be`, `u128be`). Concatenation (`||`) adds no framing. `bytes(x) = u32be(len(x)) || x`; `utf8(s) = bytes(s.as_bytes())`; `opt(None) = 0x00`; `opt(Some(x)) = 0x01 || x`. `ADDR` is fixed-width `L` raw address bytes (`L = 32` proposed in [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented)); `ID32` is 32 raw bytes; `H384` is 48 raw bytes. All `PFBLK1` wire records use raw binary bytes, never hex strings.

### 3.1 Key space and namespace registry

Only the **active v1 namespaces** listed below are enabled at genesis; every active namespace has its complete canonical binary value layout in Section 3.2 (or in [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format)). Secondary lane namespaces (`nft*`, `bridge_*`, `nav_asset/`, `route*`, `orchard_*`, `offer*`) are reserved prefixes disabled at genesis until a governed upgrade freezes their per-field binary schemas and test vectors.

| Active v1 namespace key pattern | Suffix bytes | Value cap | Deletion rule | Notes |
|---|---|---|---|---|
| `account/` `||` `ADDR` | `L` bytes | 64 KiB | Never deleted in v1 | Keeps `sequence` and key binding at balance 0 (R1) |
| `asset/` `||` `utf8(asset_id)` | `4 + len` | 64 KiB | Never deleted | Definition, issuer, `max_supply`, family link |
| `trustline/` `||` `ADDR` `||` `utf8(asset_id)` | `L + 4 + len` | 64 KiB | Explicit close only | Zero balance keeps authorization and limits (R1) |
| `owned_object/` `||` `ID32` | 32 bytes | 64 KiB | Deleted on spend/unwrap | At most one live row per `OwnedObject.id` |
| `escrow/` `||` `utf8(escrow_id)` | `4 + len` | 64 KiB | Deleted on finish/cancel | Conditional escrow |
| `shielded_reserve/` `||` `utf8(asset_id)`; `private_fees_collected` | `4 + len`; singleton | 64 KiB | Never deleted | Shielded reserve and private fee custody (R9) |
| `recent_block/` `||` `u64be(h)` | 8 bytes | 64 KiB | Evicted at `h + 64` (R16) | Active 64-block window |
| `late_vote_seen/` `||` `u64be(v)` `||` `utf8(validator_id)` | `8 + 4 + len` | 1 byte | Evicted at `v + 64` (R16) | Deleted with `recent_block[v]` |
| `validator_roster_meta/` `||` `H384` | 48 bytes | 64 KiB | Never deleted (R15) | `member_count`, `quorum`, `first_active_height` |
| `validator_roster_member/` `||` `H384` `||` `u32be(ordinal)` | 52 bytes | 64 KiB | Never deleted (R15) | One member per row (~2.6 KiB for ML-DSA-87) |
| `validator/` `||` `utf8(validator_id)` | `4 + len` | 64 KiB | Deleted on removal | Live validator registry record |
| `governance_param/` `||` `utf8(name)` | `4 + len` | 64 KiB | Never deleted | Governed parameter value (activation heights, caps) |
| `governance_pending_roster` | (singleton) | 64 KiB | Deleted on activation | At most one pending `validator_registry_update` (R15) |
| `supply_native`; `supply_asset/` `||` `utf8(asset_id)`; `supply_asset_family/` `||` `utf8(family_id)` | singleton / `4 + len` | 64 KiB | Never deleted while asset exists | `u128be` running supply totals (R9) |
| `count_live_entries`; `count/` `||` `utf8(metric)` `||` `opt(ADDR)` | singleton / `4 + len + 1 [+ L]` | 64 KiB | `count/` deleted at 0 | Live-entry ceiling (`MAX_LIVE_ENTRIES_V1`) and cap counters (R10, R11) |
| `history_ordered` | (singleton) | 64 KiB | Absent at `h = 0`; permanent from `h = 1` | `height`, `count`, 48-byte accumulator (R18) |
| `fastpay_*` (10 namespaces) | Defined in [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format) | Per FastPay spec (`fastpay_certificate/` and tag-`0x01` `fastpay_reveal/` bounded by R11 proposal-wire cap; all others <= 64 KiB) | Per FastPay spec | Folded directly into the global tree with no extra prefix (R3) |

### 3.2 Canonical v1 value layouts (complete for every active v1 namespace)

All non-FastPay values begin with schema version byte `0x01`:

- **`account/` `||` `ADDR`:** `0x01 || u64be(balance) || u64be(sequence) || u32be(flags) || opt(utf8(scheme_id) || bytes(pubkey_raw)) || opt(H384(fallback_pubkey_hash))` (23 bytes for an unspent funded account; matches `crates/types/src/account_owned_asset_types.rs:8-18` + [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented)).
- **`owned_object/` `||` `ID32`:** `0x01 || u64be(version) || utf8(scheme_id) || bytes(owner_pubkey_raw) || u64be(value) || utf8(asset_id)`.
- **`trustline/` `||` `ADDR` `||` `utf8(asset_id)`:** `0x01 || u64be(balance) || u64be(limit) || u32be(flags)`.
- **`asset/` `||` `utf8(asset_id)`:** `0x01 || ADDR(issuer) || u8(precision) || opt(u128be(max_supply)) || opt(utf8(asset_family_id)) || u32be(flags)`.
- **`escrow/` `||` `utf8(escrow_id)`:** `0x01 || ADDR(owner) || u64be(owner_sequence) || ADDR(recipient) || utf8(asset_id) || u64be(amount) || u64be(fee) || bytes(condition) || u64be(finish_after) || u64be(cancel_after)`.
- **`validator/` `||` `utf8(validator_id)`:** `0x01 || utf8(algorithm_id) || bytes(pubkey_raw) || u8(status_tag) || u64be(updated_height)`.
- **`governance_param/` `||` `utf8(name)`:** `0x01 || u8(value_kind: 1=u64, 2=bytes) || [u64be(v) | bytes(v)]`.
- **`governance_pending_roster`:** `0x01 || u8(op: 1=ADMIT, 2=REMOVE, 3=ROTATE_KEY) || u64be(activation_height) || utf8(validator_id) || opt(utf8(algorithm_id) || bytes(pubkey_raw))`.
- **`recent_block/` `||` `u64be(h)`:** `0x01 || u64be(block_time_ms) || H384(signing_roster_digest) || opt(H384(block_id))` (58 bytes when `None`; 106 bytes when `Some`).
- **`late_vote_seen/` `||` `u64be(v)` `||` `utf8(validator_id)`:** `0x01` (exact 1 byte).
- **`validator_roster_meta/` `||` `H384`:** `0x01 || u32be(member_count) || u32be(quorum) || u64be(first_active_height)` (17 bytes).
- **`validator_roster_member/` `||` `H384` `||` `u32be(ordinal)`:** `0x01 || utf8(validator_id) || utf8(algorithm_id) || bytes(pubkey_raw)`.
- **`supply_native` / `supply_asset/` / `supply_asset_family/` / `shielded_reserve/` / `private_fees_collected`:** `0x01 || u128be(atoms)` (17 bytes).
- **`count_live_entries` / `count/`:** `0x01 || u64be(count)` (9 bytes; `count/` requires `count >= 1`).
- **`history_ordered`:** `0x01 || u64be(height) || u64be(count) || H384(accumulator)` (65 bytes).

### 3.3 Hash preimages and domain tags

`H(x)` is raw SHA3-384 (48 bytes). Control bytes `0x00..=0x0a` are disjoint from `crates/crypto_provider/src/lib.rs:250-256` (`hash_bytes(domain, bytes)` hashes `domain || 0x00 || bytes` with printable ASCII domains `>= 0x20`).

```text
empty         = 48 zero bytes (0x00 * 48)
key_hash      = H(0x03 || K)                                                        # variable length
value_hash    = H(0x02 || V)                                                        # variable length
leaf          = H(0x00 || key_hash || value_hash)                                   # 97 bytes
inner         = H(0x01 || left || right)                                            # 97 bytes
state_root    = H(0x04 || "postfiat.state.sbk1" || u16be(len(chain_id)) || chain_id
                       || genesis_hash || u32be(protocol_version) || tree_root)
roster_digest = H(0x05 || "postfiat.roster.v1" || u32be(member_count) || u32be(quorum)
                       || for i in 0..member_count: utf8(id[i]) || utf8(algo[i]) || bytes(pubkey_raw[i]))
batch_id      = H(0x06 || "postfiat.batch-id.v1" || u64be(height) || parent_block_id
                       || utf8(batch_kind) || payload_hash)
genesis_hash  = H(0x07 || "postfiat.genesis.v1" || utf8(chain_id) || u32be(protocol_version)
                       || u128be(native_supply_atoms) || u64be(late_vote_window_ms)
                       || u32be(address_len_bytes) || bytes(allowed_schemes_canonical)
                       || H384(genesis_tree_root))
history_seed  = H(0x08 || "postfiat.history-seed.v1" || utf8(chain_id)
                       || H384(genesis_hash) || u32be(protocol_version))
history_step  = H(0x08 || "postfiat.history-step.v1" || u64be(height)
                       || H384(prev_accumulator) || H384(batch_id))
payload_hash  = H(0x09 || "postfiat.payload.v1" || canonical_batch_payload)
receipts_root = H(0x0a || "postfiat.receipts.v1" || u32be(receipt_count) || receipt_count * bytes(canonical_receipt))
```

- Literal ASCII tags carry no NUL terminator.
- `block_id` uses `consensus_v2_block_ref_with_time_and_late_votes_root` (`crates/ordering_fast/src/consensus_v2.rs:276-360` at `cd480946c`), hashing `(domain, height, parent_block_id, payload_hash, state_root, optional lane/clock roots)` under `"postfiat.consensus.block-id.v2"`.
- Bit `d` (`0 <= d < 384`) of `key_hash` is `(key_hash[d / 8] >> (7 - (d % 8))) & 1`.

### 3.4 Certified block bundle and local storage formats

- **Canonical wire records (raw binary, used inside `PFBLK1` and `PFWAL1`):**
  - `canonical_block_header`: `0x01 || u64be(height) || H384(parent_block_id) || H384(batch_id) || utf8(batch_kind) || H384(payload_hash) || H384(state_root) || opt(H384(bridge_exit_root)) || opt(H384(pftl_uniswap_receipt_root)) || opt(H384(external_lane_export_root)) || H384(time_and_late_votes_root) || H384(receipts_root)`.
  - `canonical_late_vote`: `0x01 || u64be(voted_height) || H384(block_id) || utf8(validator_id) || utf8(algorithm_id) || bytes(signature_raw)`.
  - `canonical_qc`: `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || H384(block_id) || u32be(vote_count) || vote_count * (utf8(validator_id) || utf8(algorithm_id) || bytes(signature_raw))` (votes sorted strictly ascending by UTF-8 `validator_id`; duplicates rejected).
  - `canonical_timeout_cert`: `0x01 || u64be(height) || u64be(view) || u64be(proposed_block_time_ms) || u32be(late_vote_count) || late_vote_count * bytes(canonical_late_vote) || opt(bytes(high_qc)) || u32be(vote_count) || vote_count * (utf8(validator_id) || utf8(algorithm_id) || bytes(signature_raw))` (sorted by `validator_id`; `late_vote_count <= 32`).
  - `canonical_consensus_v2_commit`: `0x01 || u64be(view) || bytes(prepare_qc) || bytes(precommit_qc) || opt(bytes(timeout_cert)) || u32be(prior_qc_count) || prior_qc_count * bytes(canonical_qc)` (`prior_qc_count <= min(n, 12)`).
  - `canonical_batch_payload`: `0x01 || u32be(tx_count) || tx_count * bytes(canonical_signed_tx)` (each signed tx uses exact scheme/key/signature lengths per [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented)).
  - `canonical_receipt`: `0x01 || H384(tx_id) || u8(status_tag) || utf8(error_code) || u64be(fee_burned_atoms) || bytes(effect_digest)`.
- **Certified block bundle (`PFBLK1`, consensus replay transport, R17, `<= 4 MiB`):**
  ```text
  u32be(total_bundle_bytes) || "PFBLK1\0\x01"
  || bytes(proposal_payload)                # <= 2 MiB (R11 proposal_wire_bytes):
       # canonical_block_header || u64be(block_time_ms)
       # || u32be(late_vote_count) || late_votes
       # || bytes(canonical_batch_payload)
       # || u32be(fastpay_effect_count) || fastpay_effects
  || bytes(canonical_consensus_v2_commit)   # <= 2 MiB reserve inside 4 MiB frame
  ```
- **Local sealed value envelope (`sealed_val`, validator-local, outside `tree_root`):** `0x01` + 48-byte HMAC-SHA3-384 (`VALUE_MAC_DOMAIN`, framing `"state_v0"`, `K`, length-prefixed `V`) + raw `V` (49-byte overhead, matching `crates/storage/src/transactional.rs:4304-4317` and `crates/storage/src/integrity.rs:115-124` at `cd480946c`).
- **Local journal commit record (`PFWAL1`, one append + one foreground `fsync` per block, R12):**
  Uses `u32be` value lengths (fixing prototype [`tree.rs:552`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L552)'s `u16` limit) and embeds `PFBLK1`:
  ```text
  u64be(total_record_bytes) || "PFWAL1\0\x01"
  || u64be(height) || H384(prev_tree_root) || H384(new_tree_root) || H384(state_root)
  || bytes(pfblk1_bundle) || u32be(receipt_count) || receipts
  || u32be(op_count)
  || op_count * (u8(op_kind: 1=Put, 2=Delete) || u32be(len(K)) || K || [if Put: u32be(len(sealed_val)) || sealed_val])
  || sha256(all preceding bytes of this record)
  ```
- **Local packed checkpoint (`checkpoint-<H>.pack` + `.manifest` + `CURRENT`, R13):** Live rows sorted by `key_hash`, framed as `u32be(len(K)) || K || u32be(len(sealed_val)) || sealed_val`. Manifest carries `"PFCHK1\0\x01"`, `height`, `tree_root`, `state_root`, `block_id`, `entry_count`, `pack_bytes`, `sha256(pack_file)`, `canonical_block_header`, `canonical_consensus_v2_commit`, and trailing `sha256`. `CURRENT` names the active manifest and its SHA-256 via atomic temp write + `fsync` + rename + dir `fsync`.

### 3.5 Reproducible test vectors

Six standard-library Python vectors cover a real 23-byte `account/` v1 row (**A**), global-tree folding of `account/` with the 364-byte `fastpay_fence/` fixture from [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format) (**B**, shared first nibble `[0, 0, 0, 1]`, diverging at bit `4`), `roster_digest` (**C**), `batch_id` (**D**), `genesis_hash` with `u128be` native supply (**E**), and `history_ordered` step 1 (**F**):

```text
Vector A bare    b464528a0695726b115594055ca6e0625e19206256cd98d4f6db1e8755dd3fc2b316d5abab51d73f35b18779d2108d34
Vector A wrapped 4cbe24cbbbe37960d5be5bdca9e8b6832cdd4caa58cc61ec3dc0d903249708b5f7ed62704f8cb8a4e4ea9f27a64332f2
Vector B bare    1b2b8afd9015af273d352a4aed56cbb64a09e482a74fde4b6ecde93443d17edcee6cda749100f2f34c76ac84c08b806f
Vector B wrapped 5a284b890c560cb57eccefbacfdbd7aa7587da144864ec5820f50c3209586a2991ff9763e10bab81ea8089c0cc548565
Vector C roster  d7c869180a17592b7701c26e0191d91ffed8910bc694e19370f3d60a3b2fb47144e19fe2f48fbfe7b6455d500da2bd0d
Vector D batch   ae94220c86dd4701c21b7466fa36de6644a2d6de03a2a9f7e352e18e7b512073e9995ca1ea57bd826100a573698ff4ea
Vector E genesis f8079b352107a1a7f988d8b804799912a583bbb1002e7ddf0c75157f263a3361103f4a19df67d42021668889624ee7d9
Vector F hist1   45f387d191ebe8c35179ca3a36db59bbaec940aea97aee99b04c962c625c93c0163cccbd329cb6c6cc54724d4c649fae
```

```python
from hashlib import sha3_384

EMPTY = b"\x00" * 48
def H(tag, data): return sha3_384(bytes([tag]) + data).digest()
def u32(n): return n.to_bytes(4, "big")
def u64(n): return n.to_bytes(8, "big")
def u128(n): return n.to_bytes(16, "big")
def b32(b): return u32(len(b)) + b
def b64(s): raw = s.encode("utf-8"); return u64(len(raw)) + raw
def bit(h, d): return (h[d // 8] >> (7 - (d % 8))) & 1

def tree_root(items, d=0):
    if not items: return EMPTY
    if len(items) == 1:
        k, v = items[0]
        return H(0x00, H(0x03, k) + H(0x02, v))
    s0 = [x for x in items if bit(H(0x03, x[0]), d) == 0]
    s1 = [x for x in items if bit(H(0x03, x[0]), d) == 1]
    return H(0x01, tree_root(s0, d + 1) + tree_root(s1, d + 1))

def wrap(cid, gen, ver, bare):
    c = cid.encode("utf-8")
    return H(0x04, b"postfiat.state.sbk1" + len(c).to_bytes(2, "big") + c + gen + u32(ver) + bare)

k_acc = b"account/" + b"\x05" * 32
v_acc = b"\x01" + u64(7) + u64(0) + u32(0) + b"\x00" + b"\x00"
k_fp = b"fastpay_fence/" + b"\x11" * 48
v_fp = (b"postfiat.fastpay.version-fence.state.v1\0" + b64("postfiat-fastpay-version-fence-v1")
        + bytes([1, 2]) + u64(1) + b64("22" * 48) + b64("11" * 48)
        + u64(1) + b64("coin") + u64(7) + bytes([2]) + u64(100) + u64(1) + b64("coin") + u64(8))

bare_a = tree_root([(k_acc, v_acc)])
bare_b = tree_root([(k_acc, v_acc), (k_fp, v_fp)])
roster = H(0x05, b"postfiat.roster.v1" + u32(4) + u32(3) + b"".join(
    b32(f"v{i}".encode()) + b32(b"ml-dsa-87") + b32(bytes([i + 1]) * 4) for i in range(4)))
batch = H(0x06, b"postfiat.batch-id.v1" + u64(1) + b"\xaa" * 48 + b32(b"transactions") + b"\xbb" * 48)
genesis = H(0x07, b"postfiat.genesis.v1" + b32(b"pftl-test-1") + u32(1)
            + u128(10**17) + u64(30_000) + u32(32) + b32(b"ml-dsa-87") + bare_a)
hist0 = H(0x08, b"postfiat.history-seed.v1" + b32(b"pftl-test-1") + genesis + u32(1))
hist1 = H(0x08, b"postfiat.history-step.v1" + u64(1) + hist0 + batch)
for name, val in [("A bare", bare_a), ("A wrap", wrap("pftl-test-1", EMPTY, 1, bare_a)),
                  ("B bare", bare_b), ("B wrap", wrap("pftl-test-1", EMPTY, 1, bare_b)),
                  ("C roster", roster), ("D batch", batch), ("E genesis", genesis), ("F hist1", hist1)]:
    print(name, val.hex())
```

---

## 4. Earlier finding -> what this spec says now

Each row maps a design or prototype defect from the earlier draft (pull request #520) and its three independent reviews to its **spec-level resolution** here. Nothing is built in the node yet; every row still requires code and passing proving tests.

| Earlier defect from draft #520 and its three reviews | What this spec says now (spec-level only; not yet built) |
|---|---|
| Block ID hashed `state_root` while state stored current `block_id`; `h - 64` eviction timing and clock/late-vote bounds were ambiguous (earlier R37) | **R16:** 9-step order stages clock before execution, bounds `block_time_ms` and late votes (`<= 32`), fills `recent_block[h - 1].block_id`, evicts `h - 64` inside block `h`, writes `block_id = None`, and carries timeout clock fields on wire. |
| Checkpoint signing roster could diverge from post-block roster; `< h` vs. `<= h` and key-rotation activation were ambiguous; roster rows lacked schema and lifecycle (earlier R30) | **R15 (`Choice 4`):** single `validator_registry_updates` path, strict `activation_height < h` for all ops including `ROTATE_KEY`, permanent `validator_roster_*` rows written at `h = 0` and `activation_height + 1`, unified signing/attendance roster, and pin-first `block_id` check. |
| Allowing FastPay deferral alongside certified-omission rollback could undo quorum-confirmed payments or fence honest validators on minority conflicts (earlier R29) | **R3 (`Choice 1 Option A`):** disables pre-anchor spending. **Appendix A1 (`Option B`):** height-bound Acks, mandatory veto sharing `cert(P)`, and minority-only rollback without fencing. |
| Unnumbered local admission caps allowed Byzantine overbooking deadlock; 2,048-input payments and composite writes broke 64 KiB and 4 MiB caps (earlier R31, R19) | **R11 (`Choice 6`):** 64-input FastPay cap, reconciled `B_fp ⊂ B_ord` and `B_ord + B_sys = B_total` with worked 1M/11M/21M prefix, 35-validator compulsory, and 12-`prior_qc` + timeout-cert wire budgets, pre-vote `proposal_wire_bytes <= 2 MiB`, `MAX_LIVE_ENTRIES_V1 = 35M`, `MAX_NET_NEW_ENTRIES_ORD = 64`. **Appendix A2:** pigeonhole `L_local[d]`. **R3:** `owned_output_id` v2 and sender-only soft cap. |
| Consensus marks (`state.json`) and FastPay WAL (`lanes.wal`) sat behind two separate locks; crashes or child-first submissions could drop or stall payments (earlier R38) | **R3 (`Option A`):** no pre-anchor overlay. **Appendix A3 (`Option B`):** unified guard lock + `fsync` barrier, Prepare-vote freeze, Ack persistence before reply, ancestor-first admission, ready-input execution. |
| Validator rotation required signed inventories from every departing signer (`n`-of-`n`), halting forever if one removed validator was offline (earlier R39) | **R3 (`Option A`):** no cross-epoch promise handoff. **Appendix A4 (`Option B`):** 1-block `RotationPause` drains all `A - 1` promises in block `A` with zero departing-signer inventories; FastPay-WAL-only loss fences height `h` only. |
| Certified replay still merged local QC files and omitted block payloads (earlier R27) | **R17 & Section 3.4:** inline raw-binary `PFBLK1` bundles (`<= 4 MiB`, `prior_qcs <= min(n, 12)`) verified against empty `ConsensusV2QcGraph::default()`. |
| Stripping certificates from fences/reveals broke V2 owner checks and `owned_fence_status`; V1/V2 recovery semantics conflicted (earlier R20) | **R3:** cites [FastPay storage performance v1](fastpay-storage-performance-v1.md); `fastpay_certificate/` stays in committed state as a separate key, `fastpay_fence/` stays compact, and new-chain recovery runs V2-only. |
| `history_ordered` and `fastpay_committee` embedded `genesis_hash` inside height-0 entries (earlier R25) | **R6, R15, Section 3.3:** zero committed entries embed `genesis_hash`/`chain_id`/`protocol_version`; nonrecursive `genesis_hash` (`0x07`); `history_ordered` absent at `h = 0` and seeded on block 1 (`0x08`). |
| Native supply allowed minting back up to genesis supply after fee burns and omitted asset-family and finalized NAV circulating-supply caps (earlier R11) | **R9:** exact checked `u128` native equality including failed-tx fees, `supply_asset_family/` caps, and finalized NAV `global_supply <= circulating_supply`. |
| Permanent `ordered_batch` table added ~126M rows/year at 4 blocks/s (earlier D7) | **R18 (`Choice 5`):** parent-bound `batch_id` (`0x06`) drops `ordered_batch/` and keeps 1-row `history_ordered`. |
| Old-chain genesis import omitted six custody collections, resurrected expired offers/escrows on height reset, broke retired-validator proofs, and omitted PQ pool pages and bridge cutoffs (earlier R7, R26, R40, R41) | **Choice 2 Option A & Section 6 item 6:** clean genesis (`G = 0`) drops all five migration rules; Option B requires restoring full audit, height translation, and per-lane handoffs before genesis. |
| Snapshot manifest fold trusted unauthenticated counts (allowing 1-chunk forgery), omitted roster proofs before chunk download, and excluded off-tree artifacts (earlier R24) | **Section 6 item 2:** snapshots deferred to v2 (with replay-only limits stated plainly); v1 already commits `recent_block/` and permanent `validator_roster_*` rows for pre-download v2 QC checks. |
| State-growth pricing was unsigned and crafted colliding key prefixes could multiply tree depth 3–4× (earlier R1, R22) | **R11 & Section 6 item 8:** `MAX_LIVE_ENTRIES_V1 = 35M` + `MAX_NET_NEW_ENTRIES_ORD = 64` cap RAM on devnet; `unioned_nibble_prefixes <= 7,500` caps crafted-prefix work; signed fee schedule is mandatory pre-mainnet. |
| Composite keys lacked framing, hex casing was ambiguous, blanket empty deletion broke zero-balance accounts/trustlines, and value layouts were missing (earlier R6, R8, R33) | **R1, R2, Section 3:** reserved ASCII `/` prefixes and `/`-free singletons compatible with `fastpay_*`, raw fixed IDs + `u32be` framing, explicit deletion rules, complete active v1 value layouts, and Vectors A–F. |
| Multi-process `redb` leasing wiped caches, `.len()` caps scanned whole lists, DEX scans lacked rational-price ordering, and `storage_vote_guard.rs` + sidecars still read whole collections (earlier R2, R3, R21, R32, R34, R44) | **R2, R7, R8, R10, R19, Section 6 item 7:** single-writer daemon, stage recomputation, atomic `count/` rows, 64 KiB row partitioning, removal of `read_ledger()`/`storage_vote_guard.rs` scans/sidecars; DEX offer book and secondary lanes deferred. |
| `redb` prototype missed 250 ms at 1.86–6.96 s, ran `read_paths` twice, omitted deletes, left `child.version` vulnerable to ABA swap, left `meta_v0`/`STALE` untagged, wrote nodes on absent put-then-delete, and lacked tests for 11 integrity guards (earlier R36, R42) | **R8, R11, R12, R13, Section 5:** resident index + parallel reads + single-record `PFWAL1` journal + point-in-time checkpoint compaction removes persisted tree pointers and `child.version` ABA corruption; R8 authenticates row MAC + `value_hash` + resident path against `tree_root`; R11 drops absent put-then-delete writes; Section 5 mandates real deletes, 20-min compaction soak, crash-kill tests, and 1M/11M/21M cold gates. |
| Open consensus questions leaked into rules and lacked intra-block order and crash-reconciliation rules (earlier D1–D12) | **Section 1, R7, R12–R13, R15, R19:** 8-phase execution order, explicit 3-path `fsync` & `state.json` restart reconciliation, uniform `activation_height < h`, and `[Choice N]` tags matching Section 1 on every dependent rule. |

---

## 5. Acceptance test and current prototype evidence

### 5.1 What is measured today and what is not

Two standalone storage prototypes have been measured on a shared 32-thread AMD EPYC host (pinned to 4 logical CPUs on 2 physical cores in `state-speed`, shared attached ext4 volume, 1-minute host load averages 8.67–20.61):

| Storage prototype & configuration (`state-speed` `dba18ff95` & PR #520 `50bfc614e`) | Entries | Workload (30 blocks) | Median ms | p95 ms | Max ms | Notes |
|---|---|---|---|---|---|---|
| Resident index + parallel reads + 1-record WAL, **SHA3-384 binary, cold value pages** | 21M | 1,000 changes (500 acct, 250 fence, 250 new) | **96.73** | **126.63** | **135.35** | 30/30 <= 250 ms; 4,202 KiB median physical read; ~1.54 MB state WAL/block; 2.31 GB index (~2.21 GiB RSS); 20.88 GB packed checkpoint |
| Same design, **SHA3-384 binary, warm value pages** | 21M | 1,000 changes | **77.60** | 104.43 | 108.17 | 30/30 <= 250 ms; 0 KiB physical read |
| Same design, **optional account-pinning (+3.91 GB RAM)** | 21M | 1,000 changes | 79.36 | 160.29 | **907.37** | **29/30 <= 250 ms** (1 block spent 826 ms in reads; 5.85 GiB starting RSS) |
| Alternative shape: **cold sorted-bucket SHA-256** | 21M | 1,000 changes | 93.33 | 115.59 | **689.94** | **29/30 <= 250 ms** (1 block spent 655 ms in reads) |
| Archived `redb` prototype (PR #520, retain-1024 warm / prune-in-block / retain-1024 cold) | 11M | 1,000 changes | 1,864.79 / 2,697.63 / 4,792.18 | 2,326.09 – 5,940.96 | 3,426.07 – 6,767.48 | 0/30 <= 250 ms; 2 `fdatasync` calls and CoW B-tree amplification |
| Cold `redb` rerun (`state-speed` exclusive clocks) | 11M | 1,000 changes | 6,960.36 | 9,649.29 | 11,070.61 | 2,966 ms path reads + 1,466 ms value reads + 1,898 ms `fdatasync` |
| On-disk path layouts on Fjall / SQLite WAL (`state-speed` projection) | 11M | 1,000 changes | 2,586.14 / 3,891.45 | 3,609.26 / 6,880.22 | 4,589.00 / 8,506.58 | Serial on-disk lookups alone took 2,414.84 ms (Fjall) and 3,531.69 ms (SQLite) |

**Plain limits of this evidence:**
- **The 96.73 ms result is a storage prototype on a shared machine, not a validator.** It omits transaction admission, signature verification, execution, counters/indexes, block/receipt/payload framing, consensus voting and network finality, real deletions, live checkpoint compaction, torn-write crash recovery, and an enforced validator RAM ceiling.
- **Two individual blocks in the wider comparison exceeded 250 ms during reads:** 907.37 ms (826 ms in reads) in the optional account-pinning run and 689.94 ms (655 ms in reads) in the cold sorted-bucket SHA-256 run.
- On quiet dedicated local NVMe, the `state-speed` model projects **85–120 ms for a typical cold block** (at 20,000–60,000 effective 4 KiB pages/s; break-even is ~5,762 pages/s), and cold startup scan time for 20.88 GB (~10–40 s) is an **unmeasured projection**. Neither dedicated hardware nor a sustained 4-blocks/s validator has been measured.

### 5.2 Acceptance test (cannot be passed by a cache)

Run this test on a **dedicated, quiet 4-vCPU / 8-GB RAM / 200-GB local-NVMe** host in two stages: **Stage 1 (storage engine)** before node integration (Choice 3 Option A), and **Stage 2 (integrated validator)** as the v1 release gate.

1. **Three database sizes:** Seed **1 million**, **11 million**, and **21 million** realistic entries (accounts, owned objects, compact `fastpay_fence/` rows, full-size `fastpay_certificate/` rows up to max admitted envelope, `fastpay_spent/` guards, counters, supplies, clock rows, and rosters). Mix updates, inserts (`<= 64` net-new/block in Stage 2 matching R11; plus a 250-insert Stage 1 parity run matching `state-speed`), **and real deletions**.
2. **Cold-start anti-cache protocol:**
   - Launch a **fresh OS process** with empty application caches and dropped OS page cache (`sync && drop_caches` or `POSIX_FADV_DONTNEED` on the entire checkpoint and journal before launch **and** before every measured block). No prewarmed helper, sidecar, or shared cache may serve values.
   - Run a **negative control** performing one linear scan over all entries during block execution or commit; the harness MUST fail the negative control at all three sizes.
   - Measure **30 consecutive cold blocks of 1,000 changes** per size (including compulsory clock/`h - 64` eviction/supply/counter/`history_ordered` writes and full `PFWAL1` framing with embedded `PFBLK1` + receipts) plus a 30-block **10-change** cohort at each size.
3. **Sustained compaction soak (20 minutes at 21M entries):**
   - Run **4,800 consecutive blocks at 4 blocks/s** (~14.4 GB of production bundle-inclusive journal, triggering **at least two complete background checkpoint compaction cycles** at production `MAX_JOURNAL_BYTES = 6 GiB` and `COMPACT_MAX_WRITE_MB_S = 250 MB/s`) while recording foreground block latency, RAM, and disk.
4. **Required pass criteria:**
   - **Per-block time does not grow linearly across 1M, 11M, and 21M entries:**
     - **Stage 1 (storage read-to-`fsync`, leaving >= 130 ms for execution and consensus):** cold median **<= 120 ms**, p95 **<= 200 ms** for 1,000 changes; cold median **<= 15 ms** for 10 changes.
     - **Stage 2 (integrated validator execution + commit, leaving >= 70 ms for consensus inside 250 ms):** cold median **<= 180 ms**, p95 **<= 250 ms** for 1,000 changes; cold median **<= 20 ms** for 10 changes; end-to-end 6-validator finality median **<= 250 ms** on dedicated local NVMe (16-validator finality measured and published separately).
     - During the 20-minute compaction soak, foreground p95 stays **<= 250 ms** and each compaction finishes before the journal reaches `2 * MAX_JOURNAL_BYTES` (`12 GiB`). Publish every block time; investigate any block `> 500 ms` before proceeding.
   - **Per-block bytes read and written do not grow linearly across 1M, 11M, and 21M entries:** Publish logical bytes and OS `/proc/self/io` counters (`read_bytes`, `write_bytes`, `syscr`, `syscw`, 4 KiB page equivalents). Across 1M -> 11M -> 21M entries, logical row reads/writes and appended `PFWAL1` bytes stay flat for identical change mixes, physical read bytes stay bounded by touched values, and foreground commit issues **exactly 1 `fsync`** per block (counted separately from vote-signing `state.json` syncs and periodic compactor syncs).
   - **Linear cost envelopes (RAM, startup scan, and disk):** Measure and report peak process-group RSS, actual cold-startup checkpoint scan time, and categorized disk use (checkpoint, journal, staging, block archive) at all three sizes. Peak RSS stays inside 8 GB RAM throughout compaction (~2.31 GB index at 21M; capped at ~3.85 GB at 35M live entries, plus `<= 52.1 MiB` compaction buffer), and steady-state compacted state + staging fits inside the 200 GB SSD (~54.6 GB peak at 21M, within the 60 GB state allowance).
   - **Correctness and crash safety:** Offline `verify-state` (R14) matches every final root, and torn-tail + compactor process-kill tests (R13) pass with zero lost blocks.

---

## 6. Not in the first version

Everything below is deliberately deferred from v1. None changes the block-1 `tree_root` or `state_root` format.

| Deferred feature | Reason deferred from v1 | What v1 keeps compatible |
|---|---|---|
| **1. Multi-version history & old-node pruning** (earlier R16, R35) | Live-tip-only storage removes `tree_stale_v0`, pruner contention, historical watermarks, and PR #520's `child.version` ABA bug. | `tree_root` depends only on live `(K, V)` entries (R4); versioned storage and `root_by_height` / `earliest_retained_height` add locally with zero root change. |
| **2. Snapshot sync** (earlier R24) | Cuts snapshot framing and staging out of initial bring-up. **Operational limit:** replay-only sync (R17) from archival/seed nodes is practical only for devnet / low cumulative history (~100k–500k blocks; at sustained 4 blocks/s full load, 345,600 blocks is one day and ~500 GB of bundles). Snapshots are required before long-lived high-throughput operation. | v1 commits `recent_block/` (R16) and permanent `validator_roster_*` (R15), so v2 manifests attach typed chunk summaries + Merkle proofs for the boundary roster and verify `QC_h` before downloading chunks. |
| **3. Wallet / light-client state proofs** (earlier R17, R18) | Cuts proof RPCs, strict wire decoding (`<= 384` siblings, `<= 18,531` bytes), and SDK verification from the critical path. | v1 commits the exact SHA3-384 binary Merkle root (R4) and wrapper (R5) from block 1, so proof APIs plug in with zero root change. |
| **4. Zero-knowledge state-proof guests (SP1)** | No bridge or light client consumes PFTL state-tree proofs on day one. | Run a 1-day depth-384 SP1 cycle check (SHA3-384 vs. SHA-384) before locking Choice 7 at genesis; `state_root` stays 48 bytes opaque to existing egress/lane/Uniswap proofs. |
| **5. Pre-anchor FastPay spendability** (`Choice 1 Option A`) | Waiting one 250 ms block settles in ~250–500 ms and avoids unanchored overlays, shared consensus/FastPay locks, and rotation pauses. | v1 uses exact `fastpay_*` namespaces ([FastPay storage performance v1](fastpay-storage-performance-v1.md)), V2-only recovery, `owned_output_id` v2, and sender-only soft caps (R3), so Appendix A activates cleanly if needed. |
| **6. Old-chain state import / migration** (`Choice 2 Option A`) | Clean genesis (`G = 0`) removes five migration rules, height translation, retired-validator proofs, and per-lane handoffs. | Old lanes drain to plain accounts first and enter clean genesis allocations (R6). |
| **7. DEX ordered offer book & secondary lanes** (NFTs, bridges, NAV routes, Orchard) | Minimal v1 genesis enables only namespaces with frozen Section 3.2 schemas; secondary lanes activate via governed upgrades once their binary codecs and vectors are published. | Prefix registry reserves `nft*`, `bridge_*`, `nav_asset/`, `route*`, `orchard_*`, and `offer*`; governed v1.1 upgrades add their custody sums to R9 (Orchard tree depth at `crates/privacy_orchard/src/verify.rs:55` stays unchanged) without changing block-1 roots. |
| **8. Final public-mainnet fee/reserve schedule** (earlier R22) | Devnet v1 bounds RAM via `MAX_LIVE_ENTRIES_V1 = 35M` and `MAX_NET_NEW_ENTRIES_ORD = 64` (R11). | Mandatory gate before public mainnet value launch: signed fee/reserve schedule setting minimum state-exhaustion cost while keeping `B_sys` exits open. |
| **9. Archived FastPay certificate retirement** ([FastPay storage performance v1](fastpay-storage-performance-v1.md#choices-for-the-founder)) | Keeping `fastpay_certificate/` rows in committed state lets validators serve late V2 recovery and status locally with no archive dependency. | Future retirement requires a separate governed availability and witness rule; age alone never authorizes deleting committed evidence. |

---

## Appendix A. Conditional pre-block FastPay `[Choice 1 — Option B only]`

**Inactive under recommended Choice 1 Option A** (R3 disables `owned_apply_v3`). Normative ONLY if Choice 1 Option B is chosen; all four rules activate together. Status: **Not built.**

- **A1. Height-bound Acks, omission veto with proof forwarding, and minority rollback (replaces earlier R29):** Bind every `FastPayApplyAck` to `(parent_height = h - 1, roster_digest = signing_roster(h))`; pre-anchor finality requires `q` matching Acks. Sign Ack only if `P` has a valid Phase-1 QC from `signing_roster(h)` for `h - 1`, signer has not voted Prepare or locked a Prepare QC for `h`, `h` is not a rotation pause (A4), all unanchored ancestors are applied at `h - 1`, and A2–A3 pass. While voting Prepare for `h`, veto any proposal omitting durable `acked_set(h - 1)` **and send `cert(P)` to the next leader and peers** so the next honest view includes `P` (A3 keeps acks frozen across view changes). Since `q` ackers and `q` voters intersect in `>= f + 1` validators (`>= 1` honest acker) and A2 bounds all Phase-1 QCs within `B_fp`, no certified block `h` omits a quorum-acked `P`; any omitted locally applied `M` rolls back with its descendants without fencing. *Test:* minority `P` to `V2` + conflicting `X` certified by `{V1, V3, V4}` -> `V2` rolls back `P`, does not fence, votes on `h + 1`; quorum `P` omitted by unaware leader `V1` -> `V2, V3` veto and forward `cert(P)`, view 1 commits `P`.
- **A2. Pigeonhole per-signer Phase-1 budget (replaces earlier R31-FastPay):** For `n >= 4`, `f = (n - 1) / 3`, `q = n - f`, cap each signer's distinct `h - 1` Phase-1 votes per dimension `d ∈ {effects, changed_entries, net_new_entries, unioned_nibble_prefixes, ordinary_state_bytes, proposal_wire_bytes}` at `L_local[d] = floor(B_fp[d] * (q - f) / (n - f))`, charging standalone worst-case cost once. Total honest budget `(n - f) * L_local[d]` yields Phase-1 QCs totaling at most `B_fp[d]`. *Test:* `n = 4, f = 1, q = 3`, `B_fp.effects = 2 -> L_local = 1` blocks 3 QCs; `B_fp.effects = 3 -> L_local = 2` caps at 3 across all six dimensions.
- **A3. Unified persist-before-sign guard and ancestor-first order (replaces earlier R38):** Serialize `state.json` and FastPay Phase-1/Ack state behind **one** lock and `fsync` barrier (replacing `crates/node/src/validator_signer_guard.rs:4-8`'s two locks). Reject `apply_parent_height != guard.committed_height`. Before returning a Prepare vote for `h`, durably set `fastpay_frozen_for_height = Some(h)` and refuse Phase-1/Ack signing for `h - 1` across view changes until block `h` commits. Persist `(h - 1, lock_id, cert_digest, full_cert)` before replying and rebuild `acked_set(h - 1)` on restart before voting. Reject child `C` unless every input is live at `h - 1` or output of an applied `h - 1` ancestor; sort wire order by `lock_id` and execute lowest ready `lock_id` first. *Test:* race `prepare_vote(h)` vs. `owned_apply_v3(P, h - 1)` (strictly one succeeds); kill after guard `fsync` before reply -> restart vetoes omission; reject `C` before `P`; execute `P` then `C` when `lock_id(C) < lock_id(P)`.
- **A4. 1-block rotation pause and lost-WAL recovery (replaces earlier R39):** At any `validator_registry_update` with `activation_height = A`, refuse Phase-1/Ack for `apply_parent_height == A` (`RotationPause`). Block `A` settles all `A - 1` promises under `signing_roster(A)`, leaving zero unanchored promises at `A + 1` with zero inventories from outgoing or offline signers. Resume at `parent_height = A + 1`. Loss of `state.json` fences until `ROTATE_KEY`; loss of ONLY the FastPay WAL at `h - 1` fences height `h` only and resumes at `h + 1` after certified replay of `h`. *Test:* `REMOVE(V5)` with `V5` offline at `A = 100` commits `100` (`5 >= 5`), returns `RotationPause` for `100`, commits `101` (`5 >= 4`) with zero signature from `V5`; wiping only FastPay WAL at `50` fences `51` and resumes at `52`.
