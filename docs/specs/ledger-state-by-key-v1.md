# Ledger state by key v1 (new chain)

1. Today's block paths still perform whole-state work (`crates/node/src/state_commitment.rs:13-60, 517ff`, `storage_commit.rs:2788-2833`). Although the v2 ordered accumulator avoids scanning old batch IDs, pull request #506's 2,259-block archive replay decoded, hashed, re-encoded, and durably wrote four whole records separately, growing from 20.155 ms to 584.007 ms as fences reached 87.812% of the 47.26 MB ledger.
2. On the new chain, ledger state is stored as individual canonical key-value entries committed under one SHA3-384 binary sparse Merkle tree, while block headers, votes, certificates, and transport frames follow [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md); validator hardware and block limits are open under Choice 6.
3. Each block reads, authenticates, and updates only the entries it touches and commits complete ordered inputs, receipts, and canonical state changes every block, certifying the whole-state Merkle root at every height at launch (`N = 1`) or on a governed schedule (`N > 1`, open Choice 8).
4. A validator keeps keys, value digests, file offsets, and the upper tree in RAM, reads touched old values in parallel, and appends one checksummed `PFWAL1` record with one foreground `fsync` per block.
5. In the standalone prototype, the resident index occupied 2.32 GB serialized (2.19 GiB quiet cold process RSS) at 21 million synthetic entries; production index memory with file IDs and heights, certificate-heavy disk growth, and any live-entry or per-block growth cap remain unmeasured and open under Choice 6.
6. The 21-million-entry synthetic prototype checkpoint took 20.88 GB (implicit key order without real keys, lengths, or certificates) and a 1,000-change state journal added 1,544,046 bytes/block (~533.62 decimal GB/day at 4 blocks/s); operator-tunable background compaction at certified whole-state checkpoints bounds local disk, while full production bundle sizes and disk lifetime require real-node qualification under Choice 6.
7. On a quiet rented Ryzen machine with a consumer WD Black SN850X NVMe, the binary SHA3-384 storage step at 21 million entries took 37.90 ms median, 54.21 ms p95 and 91.54 ms worst over 30 cold-value blocks of 1,000 requested changes. From 1 million to 21 million entries the cold median grew 1.65×, from 22.95 ms, while median journal bytes stayed at 1,544,046 per block.
8. On that machine 30 cold blocks of 4,100 distinct changed entries took 208.72 ms median, 226.89 ms p95 and 235.045 ms worst. One cold block of 10,000 took 407.54 ms. The storage clock ran from key lookup through the journal fsync with the index resident. Validator execution, signatures, voting, finality, real deletes, live compaction, power-loss recovery and sustained whole-node throughput still need measurement.
9. This specification defines only the smallest correct first version on a clean new genesis (`G = 0`), certifying per-block inputs, receipts, and state changes at every height and a whole-state Merkle root on every due checkpoint (`N = 1` at launch), while deferring network snapshot import, historical state versions/pruning, wallet proof service, and SP1 state-proof guests.
10. On 5 December the founder chose in-block FastPay settlement, plain balances at a clean genesis after the old lanes drain, signed registry changes at a stated activation boundary, parent-and-height-bound batch IDs, and the minimal live-tip, replay-only first version. The rented-machine storage experiment is complete. Two choices remain open: the launch limits and validator profile (6), and the cadence of the whole-state commitment (8). The keyed validator is unbuilt.

**Terms used in this document.** A **fence** is a permanent record of a fast payment's final outcome that blocks spending its inputs twice. A **lane** is a settlement subsystem (such as FastPay, a bridge, or a private pool). **NAV** is the net asset value of a backed token. **Orchard** is the shielded private-payment pool. **SP1** is the zero-knowledge prover used to prove verifier execution. A **quorum certificate (QC)** is a set of validator signatures proving agreement on a block.

**Scope note.** Replacing whole-ledger records with keyed entries requires removing every consensus rule that scans whole collections or reads historical block files. This specification covers the keyed state format, genesis cutover gate, execution rules, local storage/compaction/recovery, and the four consensus-state boundaries that today read whole collections or historical blocks: running supply totals (R9), historical validator rosters and epochs (R15), the 64-block clock window (R16), and batch replay identity (R18). Consensus headers, vote sets, QCs, timeout certificates, transaction/receipt/FastPay wire codecs, and transport frames live in [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md).

**Status:** Proposed specification for the new chain (`G = 0`). Supersedes the draft in pull request #520. Nothing is built in the validator node. Standalone storage prototypes exist outside the node on `state-speed` (`dba18ff95`, quiet results `d9341af3c`) and draft pull request #520 (`50bfc614e`).
**Code baseline:** [`public/main` at `cd480946c`](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210). Prototypes: [`state-speed` at `dba18ff95`](https://github.com/postfiatorg/postfiatl1v2/tree/dba18ff95da2ca30bcb2b9c2323330e57c0074a8/benchmarks/state-speed), [quiet samples at `d9341af3c`](https://github.com/postfiatorg/postfiatl1v2/tree/d9341af3c4fb91922e5c0748f574b87dee754fa5/benchmarks/state-speed/results/quiet), and [`crates/state_tree_prototype` at `50bfc614e`](https://github.com/postfiatorg/postfiatl1v2/tree/50bfc614eaca37428fdfd0953ecff6fb50816eac/crates/state_tree_prototype).
**Related specifications:**
- [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md) — block header (`CanonicalBlockHeaderV1`), `block_id` v3, `CompactVoteSet` commits, signed tx/FastPay/receipt codecs, and `PFBLK1` / `PFBLK1_CORE` / `PFQC1` transport frames.
- [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md) — `CompactVoteSet` binary layout reused byte-for-byte in `block-and-vote-format-v1.md`.
- [FastPay storage performance v1](fastpay-storage-performance-v1.md) — keyed FastPay fences, certificates, reveals, and derived indexes (exact launch applicability stated in R3).
- [Multi-Scheme Signatures v1](signatures-multischeme-v1.md) — new-chain address width, allowed schemes (`ML-DSA-87`, `SLH-DSA`), key rotation, and fallback registration.
- [Validator Set Size v1](validator-set-size-v1.md) — validator-count scaling baselines referenced under Choice 6.

---

## 1. Founder decisions and open choices

On 5 December the founder chose in-block FastPay settlement, plain balances at a clean genesis after the old lanes drain, signed registry changes at a stated activation boundary, parent-and-height-bound batch IDs, and the minimal live-tip, replay-only first version. The rented-machine storage experiment is complete. Two choices remain open: the launch limits and validator profile (6), and the cadence of the whole-state commitment (8). The keyed validator is unbuilt.

### 1.1 Decisions recorded (5 December 2026)

| # | Decision | Outcome | Enforced in |
|---|---|---|---|
| **Choice 1** | Fast payments before a block commits | **Decided (Option A):** Settle certified fast payments inside ordered blocks in v1; disable pre-anchor apply/ack across all signing/RPC paths and clients. Any future early-spend proposal requires a separate protocol review. | R3, R7, R19 |
| **Choice 2** | Clean genesis vs. carrying old-chain records | **Decided (Option A):** Start at height `0` with plain account allocations after verified closure of old payment and private lanes; initialize only required new-chain protocol rows. Old signatures, live fences, private notes, escrow deadlines, and in-flight bridge claims cannot be silently translated. | R1, R6, R16, R17 |
| **Choice 3** | Quiet dedicated-NVMe storage run | **Complete:** Rented Ryzen + local WD Black SN850X NVMe run completed (`d9341af3c`, Section 6.1). Production engine, live compaction, crash/power-loss recovery, and integrated validator measurements remain outstanding evidence. | Section 6 |
| **Choice 4** | How validator changes work | **Decided (Option A):** Signed validator-registry updates only, active strictly on `activation_height + 1` (including `ROTATE_KEY`); reject the legacy numbered-count shortcut (`GOVERNANCE_KIND_VALIDATOR_SET`). | R15, R16 |
| **Choice 5** | Permanent batch-ID table | **Decided (Option A):** Bind each `batch_id` to `(height, parent_block_id, batch_kind, payload_hash)` and keep only the 1-row `history_ordered` accumulator; drop `ordered_batch/`. | R1, R18 |
| **Choice 7** | Minimal v1 scope and tree format | **Decided (Option A):** Launch with the final versioned keyed-tree format, live-tip state, local recovery checkpoints, and sync by block replay from trusted genesis. Defer network snapshot import, historical state versions/pruning, wallet proof service, and SP1 state-proof guests. | R4, R5, R13, R17, Section 7 |

### 1.2 Choices for the founder (open)

Two ledger-state choices remain open below (Choices 6 and 8). Four cross-spec items that are also fixed at genesis (hash function `H`, address/scheme parameters O1/O3/O10, legacy `BlockCertificate` C2, and the old-chain balance cutover bundle) are gathered alongside them in [Section 4](#4-fixed-at-genesis-both-specifications) so every risk of a second reset appears in one place. Every rule that depends on Choice 6 or Choice 8 carries a `[Choice 6]` or `[Choice 8]` tag. No unanswered policy limit is hard-coded as a voting rule.

#### Choice 6: Launch limits and validator profile (OPEN)

Every numeric cap (`B_ord`, `B_fp`, `B_exit`, `max_inputs_per_fastpay`, `max_active_validators`, `max_late_votes_per_block`, `max_ordinary_row_bytes`, `max_proposal_wire_bytes`, `max_single_frame_bytes`, `fastpay_max_fences`, `fastpay_max_reveals`, and any optional live-entry or state-byte ceiling) lives in the signed genesis or active protocol profile, not hard-coded into rules.

- **Option A — Qualify a smaller launch profile.** Use `1,000` total changed entries and up to `64` inputs/payment as candidates, and try the provisional 4-logical-CPU, 8 GB RAM, 200 GB local-SSD profile with enforced limits. On the quiet Ryzen + SN850X NVMe, the cold `1,000`-change storage step at 21M entries took **37.90 ms median and 91.54 ms worst**, leaving **158.46 ms** of a proposed 250 ms budget for execution, signatures, consensus, and network I/O. Measure actual row sizes, signatures, legal transaction mix, compulsory work, recovery, disk bytes, and sustainable permanent creation before setting any live-entry, byte, or growth limit.
- **Option B — Qualify a higher-capacity profile.** Test up to `4,100` total distinct changed entries per block and wider payments, including today's `2,048`-input limit, on a measured machine sized for that workload. On the quiet machine, the `4,100`-change storage step alone took **208.72 ms median and 235.045 ms worst**, leaving only **14.955 ms** (~6%) in the worst sample — almost no margin for validator execution, signatures, or network finality. One cold `10,000`-change block took **407.54 ms**. Wider payments require full signature, frame, row-fan-out, and mandatory-work tests. Sustained validator throughput, machine cost, and disk lifetime are unmeasured for both options.
- **Recommendation pending the real-node test:** Use **Option A** as the integration target and **Option B** as the stress comparison. **`4,100` is the largest tested distinct-change count with all 30 cold storage samples under 250 ms on the rented machine.** It is neither a measured end-to-end cap nor proof that `4,101` would fail. A `2,048`-input payment was represented only by a `4,100`-key synthetic storage workload; no real `2,048`-input payment was executed, and its old `4,105`-row subtotal (`2 * 2,048 + 8 + 1`) already exceeds `4,100` before certificate, lookup, counter, reveal, and compulsory rows.

**Origin of three earlier draft figures removed from normative rules:**
- *35 million live entries:* An earlier draft's RAM estimate (`35M * 110 B = 3.85 GB` for the prototype index only; highest measured population is 21M; production index layout and certificate-heavy disk limits are unmeasured).
- *64 net-new rows/block:* An earlier draft's growth quota — distinct from the `64` inputs/payment candidate above and from today's `64` FastPay pre-state effects/block (`crates/types/src/fastpay_recovery_types.rs:52`). No measured sustainability or fee price exists for 64 net-new rows/block.
- *4 vCPU, 8 GB RAM, 200 GB local disk:* Milestone 11's older provisional profile (`big_milestone/pillars/11-network-scaling-and-expanded-testing.md#L29`); no whole-validator run under 8 GB RAM or 200 GB disk has been supplied.

#### Choice 8: Whole-state commitment cadence (OPEN)

- **Option A — Certify the whole-state Merkle root at every height.** Every certified height can anchor a full state image, or a membership/absence proof if its tree data are retained. Section 6.1 gives the quiet per-block storage cost for the measured synthetic workloads.
- **Option B — Certify each block's transactions, receipts, and complete state changes; certify the whole-state Merkle root on a governed schedule, launched at `N = 1`.** Launching at `N = 1` gives the exact same per-height whole-state guarantee on day one. Raising `N` later via governance allows coalescing repeat writes across blocks without a chain reset. Validators still execute and verify every transaction, system change, supply rule, receipt, and block at every height. With the latest certified checkpoint available, a fresh verifier may need up to `N - 1` subsequent certified blocks to reconstruct an intermediate tip. No A/B benchmark has measured the saving or worst checkpoint stall.
- **Manager's recommendation:** **Option B** (choice remains **open**). To avoid a second reset if Option B is chosen, this specification and [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md) define the launch header (`BV1`, `BV8`), state-diff commitment (`BV2`), schedule and delta batching (`R4`, `R7`, `R12`–`R13`), local/future snapshot anchor rules (`R13`, `R14`, `R17`), and dual `N = 1` / `N > 1` acceptance fixtures (`Section 6.2`).

---

## 2. Smallest correct first version (numbered rules)

Every rule applies from genesis (`G = 0`). Rules tagged `[Choice 8]` specify the launch format for Option B (cadence `N = 1` at genesis, governable to `N > 1` without a reset); if Option A is chosen instead, `checkpoint_cadence` is permanently `1` and `state_root` is mandatory at every height. Exact state-row byte formats live in [Section 3](#3-exact-byte-encodings-normative); consensus headers, vote sets, signed transactions, FastPay inputs, receipts, and transport bundles live in [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md).

### 2.1 Key space, value encoding, active lanes, and FastPay alignment

#### R1. Key space, namespace isolation, and active v1 lanes
- **Status:** Not built in node. Prototype synthetic keying (`20`-byte account suffixes, `2,000`-byte accounts, `840`-byte fences) lives outside the node at [`tree.rs:35-51`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L35-L51).
- **Rule:**
  1. Committed state maps raw byte keys `K` to canonical byte values `V` strictly inside the active v1 namespace registry of [Section 3.1](#31-key-space-and-namespace-registry).
  2. Collection prefixes end with `/`; singletons contain no `/`. No collection prefix may prefix another, and no non-FastPay namespace may start with `fastpay_`. Adding a namespace requires a governed protocol upgrade.
  3. Fixed-width identifiers store raw bytes decoded from validated lowercase hex at external boundaries (`ADDR` = `L` bytes, `ID32` = `32` bytes, `H384` = `48` bytes). Variable-width components prefix with `u32be(len)`, except `fastpay_*` keys which follow [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format) byte-for-byte.
  4. Present zero values differ from absence: zero-balance `account/` rows keep `sequence`, `flags`, key binding, and fallback hash; zero-balance open `trustline/` rows keep `limit`, `reserve_paid`, `reserved_escrow_balance`, and `flags`. `ordered_batch/` does not exist (R18).
  5. **Closed active v1 lanes:** Genesis enables only the 19 transaction kinds (`1..=19`) and two batch kinds (`"transparent"`, `"governance"`) enumerated in [block-and-vote-format-v1.md (BV2)](block-and-vote-format-v1.md#bv2-complete-ordered-input-transaction-fastpay-receipt-and-state-diff-codecs). All disabled lanes (`nft_*`, `offer_*`, `atomic_swap`, `nav_*`, `market_ops_*`, `fx_fix_*`, `vault_bridge_*`, `bridge_hold_*`, `pftl_uniswap_*`, `external_lane_*`, `orchard_*`, `pq_private_*`, `batch_kind ∈ {"shielded", "bridge"}`, and any pending operations for them) MUST be rejected identically at admission, execution, and replay with `lane_disabled`.
- **Proving test:** Colliding tuples `("ab", "c")` vs. `("a", "bc")` encode distinctly; uppercase hex, undeclared prefixes, and every disabled transaction/batch kind fail identically at admission, execution, and replay; zero-balance accounts reject repeated sequences and zero-balance trustlines retain limits and reserves after restart.

#### R2. Canonical binary value encoding and row size caps `[Choice 6]`
- **Status:** Not built.
- **Rule:**
  1. Every non-FastPay value begins with schema version byte `0x01` followed by unsigned big-endian primitives (`u8`..`u128be`), `u32be`-prefixed bytes/UTF-8 strings, `0x00`/`0x01` options, and `u8` enums, with no alignment padding and no trailing bytes.
  2. Accept a value only when canonical decode followed by re-encode reproduces the exact bytes and every validity-bearing invariant of [Section 3.2](#32-canonical-v1-value-layouts-complete-for-every-active-v1-namespace) holds (unknown flag bits, zero `limit`, zero `max_supply`, invalid enum tags, and out-of-range lengths fail). JSON is never committed state.
  3. Every ordinary state row is capped at `profile.max_ordinary_row_bytes` from the signed genesis or active protocol profile (`65,536` bytes / 64 KiB candidate under Choice 6). Multi-member structures (rosters, epochs) partition into per-member rows.
  4. `fastpay_certificate/` and tag-`0x01` `fastpay_reveal/` values store envelope `E` (`FastPayCertificateV1::canonical_bytes()`, [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format)). Because `E` retains lowercase-hex strings inside its canonical bytes (`crates/types/src/fastpay_recovery_types.rs:1322-1362`) and tag-`0x01` reveals add a metadata prefix before `E`, those rows are bounded by the active profile's committee size, `max_inputs_per_fastpay`, and `max_proposal_wire_bytes` rather than `max_ordinary_row_bytes`.
- **Proving test:** Reject wrong version bytes, unknown flag bits, `limit == 0`, `max_supply == Some(0)`, option tags `> 1`, trailing bytes, and `max_ordinary_row_bytes + 1` while accepting exact `max_ordinary_row_bytes`; verify `TrustLine.reserve_paid` and `reserved_escrow_balance` round-trip and enforce equality on holder and issuer `trust_set` updates (`crates/execution/src/nft_escrow_asset_execution.rs:1574, 1639`).

#### R3. FastPay integration on the new chain (in-block settlement, V2-only) `[Choice 6]`
- **Status:** Not built. Baseline references at `cd480946c`: `crates/execution/src/owned_transfer_recovery.rs:1296-1378`, `crates/execution/src/owned_transfer.rs:130-165, 788-816`, `crates/types/src/fastpay_recovery_types.rs:48-55`.
- **Rule:**
  1. **In-block settlement only (decided Choice 1 Option A):** A fast payment becomes spendable **only** when its certified block commits. Execute certified FastPay direct confirmations carried by `proposal_payload.fastpay_effects` in strictly ascending raw 48-byte `lock_id` order before batch transactions (R7 Phase 4). Disable pre-anchor apply and acknowledgement (`owned_apply_v3` returns `Unsupported("pre_anchor_disabled")`) across **all** signing paths, RPC endpoints, and clients; no off-block acknowledgement may promise a spendable result. Reject any attempt to spend an uncommitted output. Any future pre-block spend proposal requires a separate protocol specification and review.
  2. **V2-only recovery and explicit changes from `main`:** Recovery runs V2-only from genesis (legacy V1 recovery is disabled). Two rules intentionally change from `main`:
     - *Owned output ID v2:* `owned_output_id = first 32 bytes of H(0x0e || "postfiat.owned-output.v2" || H384(lock_id_raw) || u32be(output_index))` (replacing `main`'s owner/nonce/LE-index/output hash at `owned_transfer.rs:806-816`), taking the exact raw 48-byte `lock_id`. Enforce global live `owned_object/` ID uniqueness across every creator (`owned_wrap` and FastPay outputs).
     - *Sender-only per-owner soft cap:* Enforce `count_owned_by_owner/<owned_owner_id> <= profile.max_owned_objects_per_owner` strictly on sender-owned change or wrap outputs, never blocking incoming transfers to another recipient (`main` checks recipient counts at `owned_transfer.rs:145-162`).
  3. **Exact applicability of [FastPay storage performance v1](fastpay-storage-performance-v1.md):** The 10 committed `fastpay_*` namespaces (`3` primary + `7` derived; there is no `fastpay_committee/` namespace) fold directly into the global tree with no extra prefix:
     - *Applies at v1 launch:* FastPay R1 (permanent fences and spent guards), FastPay R2 (atomic settlement, V2 duplicate verification, `(lock, order_digest)` deduplication preserving first reveal, and capacity check — **excluding** pre-block pending journal and rollback paragraphs under decided Choice 1 Option A), FastPay R3 (pinned-tip reads, extended by this spec's R15 step 5 for active-epoch status signing when old signers leave), FastPay R5 (root binds proof and sorted votes), FastPay R6 (keyed reads/updates during blocks, rotations, and ordinary reads — **noting** this spec's R13 cold startup checkpoint scan is an explicit startup-only exception on v1's resident-index engine), FastPay R8 (global tree from genesis), and `#commitment-format` (exact 10 keys, V1 fence bytes, envelope `E`, and tag `0x00`/`0x01` reveals).
     - *Excluded / deferred at v1 launch:* FastPay R4 (v8 network snapshot transfer/prune — deferred under decided Choice 7 Option A; local checkpoints follow this spec's R13) and FastPay R7 (present-chain height-`H` switch — present chain is frozen).
  4. **Historical committee authority and governed caps:** FastPay certificates verify against permanent `roster_epoch[committee_epoch]` and `validator_roster_member[roster_digest][*]` (R15); `OwnedCertificateDomain.registry_id` and `FastPayVersionFenceV1.registry_root` equal `roster_epoch[committee_epoch].roster_digest`. Today's hardcoded caps (`MAX_FASTPAY_VERSION_FENCES = 65,536`, `MAX_FASTPAY_RECOVERY_REVEALS = 4,096`, `MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK = 64`, `2,048` inputs) become explicit governed fields in the signed genesis / active protocol profile (`governance_param/` under Choice 6).
- **Proving test:** Verify Vector B (Section 3.5) folding `fastpay_fence/` beside `account/`; assert `owned_apply_v3` returns `pre_anchor_disabled` on all RPC/signer paths; settle direct confirmations in ascending `lock_id` order and reject unsorted, duplicate, or intra-block conflicting inputs; verify V2 reveal deduplication at reveal capacity and distinct `owned_output_id` v2 values across distinct `lock_id`s; confirm incoming transfers succeed when recipient is at `max_owned_objects_per_owner`.

### 2.2 State root, checkpoint cadence, and clean genesis

#### R4. Binary sparse Merkle tree root and periodic checkpoint batching `[Choice 8]`
- **Status:** Prototype only for bare fold: [`tree.rs:68-179`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L68-L179) (`dba18ff95`) and [`crates/state_tree_prototype/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/50bfc614e/crates/state_tree_prototype/src/lib.rs) (`50bfc614e`, tags `0x00`–`0x03` bare root only). Integrated node tree and `N > 1` batching not built.
- **Rule:**
  1. Using raw SHA3-384 (`H`, 48 bytes; see Section 4 for open item O2), compute `key_hash = H(0x03 || K)`, `value_hash = H(0x02 || V)`, and `leaf = H(0x00 || key_hash || value_hash)`. Partition live entries by MSB-first bits of `key_hash` (`0` left, `1` right): `T(empty, d) = 0^384`, `T({e}, d) = leaf(e)`, and for `|S| > 1`, `T(S, d) = H(0x01 || T(S0, d+1) || T(S1, d+1))`. The bare root is `tree_root = T(all live entries, 0)`. Only a lone leaf lifts; a multi-leaf subtree beside empty still hashes. Distinct keys colliding on `key_hash` invalidate the update. Absent deletes are no-ops; deleting the final entry yields 48 zero bytes. Physical layout, bucket size, insertion order, and batching never enter commitment preimages.
  2. **Schedule and between-checkpoint batching (Choice 8 Option B, launched at `N = 1`):**
     - Genesis sets `governance_param/checkpoint_cadence = 1`, `governance_param/checkpoint_schedule_epoch = 0`, and `last_checkpoint_height = 0`.
     - Height `h >= 1` is a due whole-state checkpoint iff `h == prev_checkpoint_height + active_cadence` ([block-and-vote-format-v1.md BV8](block-and-vote-format-v1.md#bv8-whole-state-checkpoint-cadence-in-the-launch-header-choice-8)). A proposer can never skip a due root or attach a root on a non-due height.
     - While `N == 1`, every height is due and updates `tree_root(h)` directly. When governance raises `N > 1` (activating pre-execution at `C + 1` after due checkpoint `C` under the old schedule), blocks `C + 1..=C + N - 1` persist their certified canonical state changes in `PFWAL1` and serve reads from authenticated base `C` plus a verified ordered per-height delta overlay (seeing deletes and prior writes). Before voting on due height `C + N`, validators merge all intervening deltas `(C + 1)..=(C + N)` in height order (coalescing repeated writes to the same key strictly for folding `tree_root(C + N)` while keeping each block's original signed effects intact), and verify `tree_root(C + N)` matches the actual live state map.
     - On crash or failed checkpoint build, reconstruct from authenticated base `C` plus the complete certified suffix `(C + 1)..=tip`. Before raising `N > 1` on any live network, bound and measure dirty keys across `N` blocks, suffix storage, peak RAM, and worst checkpoint latency.
- **Proving test:** Recursive reference and incremental engine match on empty, singleton, 383-bit shared prefix, split, collapse, absent put-then-delete (zero physical tree work), reordered history, delete-to-empty, and Vectors A–B; under `N = 4` with repeated updates, deletes, and recreates across heights `1..=4`, coalesced `tree_root(4)` matches independent per-block reference execution at height `4` bit-for-bit.

#### R5. Domain-wrapped header root `[Choice 8]`
- **Status:** Not built in node (the earlier `state_tree_prototype` library implemented bare tags `0x00`–`0x03` only, with no tag-`0x04` wrapper; this specification and its Python vectors define tag `0x04`).
- **Rule:** On every due checkpoint height `h` (every height when `N = 1`), compute `state_root(h) = H(0x04 || "postfiat.state.sbk1" || u16be(len(chain_id)) || chain_id || H384(genesis_hash) || u32be(protocol_version) || H384(tree_root(h)))` and place `Some(state_root(h))` in `CanonicalBlockHeaderV1.state_root` ([block-and-vote-format-v1.md BV1, BV8](block-and-vote-format-v1.md#bv1-versioned-block-header-and-block_id-choice-8)); on non-due heights (`N > 1`), `CanonicalBlockHeaderV1.state_root` MUST be `None`. Retaining a 48-byte width does **not** preserve compatibility with existing `public/main` v2 verifiers or SP1 guests (all consumers must port per `block-and-vote-format-v1.md` BV10).
- **Proving test:** Reproduce wrapped Vectors A, B, D, and E; flipping 1 bit of `tree_root`, `chain_id`, `genesis_hash`, or `protocol_version` changes `state_root` and `block_id` and fails header/QC verification.

#### R6. Nonrecursive clean genesis and old-chain balance cutover gate
- **Status:** Not built. Decided Choice 2 Option A.
- **Rule:**
  1. **Unique genesis parameters file and closed height-0 row set:** Build genesis (`G = 0`) from one canonical parameters file (`chain_id`, `protocol_version >= 1`, `native_supply_atoms > 0`, `late_vote_window_ms` in `1..=600_000`, `address_len_bytes = L`, canonical per-role `allowed_schemes`, genesis validator set `4 <= n <= profile.max_active_validators`, genesis protocol profile `governance_param/` map, and sorted unique plain-balance allocations) containing **strictly** these height-0 rows and no surplus rows:
     - `account/<ADDR>` for each unique allocation (`balance > 0`, `sequence = 0`, `flags = 0`, `pubkey = None`, `fallback = None`), with checked `u128` sum strictly equal to `native_supply_atoms`.
     - `supply_native` (`u128be(native_supply_atoms)`).
     - `validator/<validator_id>` (`status_tag = 1`, `updated_height = 0`, exact key length for scheme in `Validator` allowlist), `validator_roster_meta/<genesis_roster_digest>`, `validator_roster_member/<genesis_roster_digest>/<ordinal>`, `roster_epoch/1` (`valid_from_height = 1`, `last_active_height = None`), `active_roster_epoch = 1`, `governance_nonce = 0`, and `count_active_validators = n`.
     - Required `governance_param/` rows (initial Choice 6 profile caps, `checkpoint_cadence = 1`, `checkpoint_schedule_epoch = 0`, `late_vote_window_ms` matching genesis params, FastPay limits, and `allowed_schemes` matching genesis params).
     - `count_live_entries` equal to the exact total count of all height-0 rows **including `count_live_entries` itself**.
     - `history_ordered`, `recent_block/*`, `late_vote_seen/*`, `governance_pending_*`, and all `fastpay_*` namespaces MUST be **absent** at height 0.
  2. **Nonrecursive hashing and scoped identity-field rule:** Compute `genesis_tree_root = T(genesis_entries, 0)` first, then compute `genesis_hash` (tag `0x07`, Section 3.3), then `genesis_state_root` (tag `0x04`) and `genesis_parent_id` (tag `0x0c`). No **height-0 genesis entry** may depend on or embed `genesis_hash` (preventing circularity). Post-genesis (`h >= 1`), committed evidence rows such as `fastpay_certificate/` and tag-`0x01` `fastpay_reveal/` MUST preserve their domain-bound signed bytes (`E`, including `chain_id`, `genesis_hash`, and `protocol_version`).
  3. **Canonical `allowed_schemes_canonical` encoding:** Encode all six roles (`1=Account`, `2=Validator`, `3=Governance`, `4=FastPay`, `5=Release`, `6=UptimeObserver`) in strictly ascending role-tag order; within each role, sort nonempty canonical scheme IDs (`"ML-DSA-87"`, `"SLH-DSA-SHA2-256s"`, `"SLH-DSA-SHAKE-256s"`) strictly ascending by UTF-8 bytes without duplicates: `u32be(6) || 6 * (u8(role_tag) || u32be(m) || m * utf8(scheme_id))`.
  4. **Launch cutover precondition (distinct from per-block rules — mandatory if deriving genesis allocations from the frozen old chain):** Before signing or pinning a genesis derived from the old chain, publish an independently verifiable cutover bundle demonstrating all six conditions:
     1. A finalized, consensus-certified freeze cut block `H_cut` verified from old-chain genesis and registry.
     2. Verifiable closure of further block production, FastPay signing, bridge minting, and private-pool admission under the old authority after `H_cut`.
     3. Settlement of every open FastPay object/fence, escrow, DEX offer, Orchard/PQ private balance, and in-flight bridge claim into plain balances before `H_cut`, **or** explicit listing in a public exclusion/remediation register. A private local acknowledgement, an elapsed recovery window, or missing old-chain files NEVER prove discharge of a claim.
     4. An independently reconciled allocation table mapping settled balances into unique new-chain `L`-byte destination addresses (with a verifiable address-migration / claim rule, because old 20-byte ML-DSA-65 keys do not derive new ML-DSA-87 / SLH-DSA addresses), with zero duplicates and zero zero-value rows.
     5. Checked `u128` sum strictly equal to declared `native_supply_atoms` (replacing the frozen devnet's test supply `10^9` atoms with the target new-chain supply, e.g., `MAINNET_GENESIS_NATIVE_SUPPLY_ATOMS = 10^17` at `crates/types/src/core_chain.rs:10-12`, per the 5 December founder decision).
     6. Independently reproduced and operator-pinned `genesis_hash` and `allocations_sha3_384` verified before accepting block 1.
     If any of conditions 1–6 cannot be demonstrated, operators MUST NOT derive genesis allocations from the old chain.
- **Proving test:** Independently reproduce complete 30-entry genesis Vector D and funded Block 1 Vector E (Section 3.5); verify Block 1 survives vote, commit, restart, and fresh replay with independently counted `count_live_entries == 32`; reject duplicate allocations, supply mismatch, surplus height-0 rows, pre-populated `history_ordered`, unsorted `allowed_schemes`, or unverified old-chain cutover bundles.

### 2.3 What a block reads, executes, and writes

#### R7. Single-writer daemon, read-your-writes, rollback, and canonical 8-phase order `[Choice 8]`
- **Status:** Not built. Replaces multi-process store leasing at `crates/node/src/validator_catch_up.rs:18-20, 53-58` and `crates/storage/src/transactional/generation.rs:6-29`.
- **Rule:** One validator daemon holds exclusive write ownership and serves concurrent RPC reads from pinned immutable views. Within one staged block `h >= 1`, reads go through a layered `StagedView` (`tx_overlay -> block_overlay -> authenticated parent`) giving strict read-your-writes semantics. Execute eight phases in exact order:
  1. **Parent & schedule check:** Authenticate parent tip (`genesis_parent_id` at `h == 1`, else `committed_tip.block_id`), verify `header.parent_block_id`, and activate `governance_pending_param` if its `activation_height == h` (applying its `1..=16` key-value updates atomically, including a checkpoint cadence switch at `C + 1` per R4/BV8, and deleting `governance_pending_param`).
  2. **Pre-execution signing roster & epoch activation (R15):** Derive `signing_roster(h)`. If `governance_pending_roster` has `activation_height + 1 == h`, close `roster_epoch[old_epoch]`, open `roster_epoch[old_epoch + 1]`, advance `active_roster_epoch`, write `validator_roster_meta/` + `validator_roster_member/` if absent (verify equality if already present), update `validator/` and `count_active_validators`, and delete `governance_pending_roster`.
  3. **Block clock & late-vote window (R16):** Stage and validate `(block_time_ms, late_votes)`, fill `recent_block[h - 1].block_id = Some(expected_parent)` (for `h > 1`), write `late_vote_seen/`, evict `h - 64` (for `h > 64`), and write `recent_block[h]` with `block_id = None`.
  4. **Ordered FastPay effects, then batch transactions:**
     - Execute `proposal_payload.fastpay_effects` sequentially in strictly ascending raw 48-byte `lock_id` order (rejecting duplicates, already-decided locks, invalid proofs, or conflicting inputs against earlier effects in the same block), emitting one `OrderedFastPay` `CanonicalReceiptV1` per effect.
     - Execute `proposal_payload.transactions` sequentially in batch order, each inside a fresh `tx_overlay`. If schema, auth, disabled-lane, sequence, minimum-fee, or fee-solvency validation fails, **reject the entire block**. If an effect-level check fails (e.g., insufficient funds, frozen trustline, supply/limit/count cap exceeded, missing escrow), discard `tx_overlay` completely, apply strictly `sender.balance -= fee_charged`, `sender.sequence += 1`, `supply_native -= fee_burned`, and emit a `FailedFeeClaimed` (`tec_*`) `CanonicalReceiptV1`.
  5. **Block-end conservation & counter audit (R9, R10):** Enforce exact block-end native supply conservation across all emitted receipts (each burn counted once) and verify all touched `supply_asset/` and `supply_asset_family/` totals match active custody deltas.
  6. **Parent-bound `batch_id` & `history_ordered` (R18):** Recompute `payload_hash` and `batch_id`, require equality with header, and create (`h == 1`) or step (`h >= 2`) `history_ordered`.
  7. **Final canonicalization, `count_live_entries`, and work-meter gate (R10, R11):** Canonicalize all mutations from Phases 1–6 (last-write-wins, drop unchanged puts and absent deletes), compute exact `net_delta = inserts - deletes` (counting `history_ordered` creation at `h = 1`, `governance_pending_*` deletions, `recent_block/`/`late_vote_seen/` creates and evictions, and counter creates/deletes), update `count_live_entries` (already present from genesis, so updating it adds `0` keys), and verify all R11 meters and active-profile caps on the complete block.
  8. **Commitments & `block_id` (`block-and-vote-format-v1.md` BV1–BV2, BV8):** Compute `receipts_root`, `state_changes_root`, `effects_root`, and (iff `h` is due under the active checkpoint schedule) `tree_root(h)` and wrapped `state_root(h)`, then compute `block_id(h)`.
  Rejected blocks publish zero changes.
- **Proving test:** Concurrent RPC readers observe complete `h - 1` or `h` without cache wipes; two independent implementations executing a mixed block (roster activation, `h - 64` late vote, direct FastPay confirm, accepted transfer, `FailedFeeClaimed` over-cap mint, escrow close) emit identical receipts, `state_changes_root`, `effects_root`, `count_live_entries`, `tree_root`, and `block_id`.

#### R8. Authenticated reads and removal of whole-state paths `[Choice 8]`
- **Status:** Prototype only for single-view reads ([`tree.rs:244-267, 479-525`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L244-L267) at `dba18ff95`); node removal not built. Whole-state sites at `cd480946c` include `read_ledger()`, `read_fastpay_ledger()`, `crates/node/src/storage_vote_guard.rs:53, 110-118`, and `crates/node/src/storage_commit.rs:2788-2833`.
- **Rule:**
  1. Every execution and RPC read pins one immutable view `(height, prev_checkpoint_height, prev_checkpoint_state_root, parent_effects_root)` (plus `tree_root` when at a checkpoint).
  2. Reading a present key from disk fetches its sealed value by offset, verifies the 49-byte local HMAC-SHA3-384 envelope (`0x01 || tag || V` using `VALUE_MAC_DOMAIN = b"postfiat.transactional-store.value.v1"` over `u16be(len("state_v1")) || "state_v1" || u32be(len(K)) || K || u64be(len(V)) || V`, matching `crates/storage/src/transactional.rs:62, 4304-4370` and `integrity.rs:115-145`; `public/main` uses table `"current_state_v1"` while the prototype omitted production table/length framing), verifies `H(0x02 || V) == leaf.value_hash`, and authenticates the touched bucket and ancestor path up to `tree_root` (or verifies against the certified per-height delta overlay above base `C` when `N > 1`). Absence reads authenticate the touched bucket and ancestors up to `tree_root` (and absence in any post-`C` overlay).
  3. Remove all whole-ledger reads, post-commit full-ledger sidecars, and whole-history scans across every active new-chain code path (admission, proposal, vote guard, commit, replay, rotation, and active RPC endpoints). Proving removal requires a full activated-path inventory **and** passing Gate 3's negative controls (Section 6.2), not merely grepping for two function names.
- **Proving test:** Flip 1 value byte, swap an older valid-MAC row for the same key, delete a value on disk, or corrupt a resident leaf/ancestor hash (`modified_resident_leaf_is_rejected_before_publication`, `tree.rs:757-777`); every case fails before execution or commit. Gate 3 confirms zero whole-map walks across all active block paths.

#### R9. Atomic supply and NAV conservation
- **Status:** Not built. Replaces whole-collection sums at `crates/node/src/block_replay_wallet.rs:3357-3397` and `crates/node/src/state_commitment.rs:594-644`.
- **Rule:** Maintain running `u128` totals in `supply_native`, `supply_asset/<asset_id>` (created at `0` on `asset_create`), and `supply_asset_family/<family_id>` (created at `0` on root `asset_create`) using checked arithmetic:
  1. **Per-transaction enforcement (inside each `tx_overlay` in Phase 4):** Enforce immediately on every balance, mint, burn, escrow lock/release, cap, or (when active) NAV update: `supply_asset <= asset.max_supply` (when `Some`), `supply_asset_family <= family_root.max_supply` (when `Some`), trustline `balance + reserved_escrow_balance <= limit`, and (when NAV assets are activated later) `global_supply <= nav_asset.circulating_supply` for `finalized_epoch > 0`. An intermediate over-cap mint followed by a burn in a later transaction of the same block MUST fail (`tec_supply_cap_exceeded`) and roll back.
  2. **Block-end conservation audit (Phase 5):** Sum each custody delta strictly once across active v1 custody namespaces (`account/`, `trustline/`, `escrow/`, `owned_object/`; `shielded_reserve/` and `private_fees_collected` join only when shielded/private lanes activate). Reject unknown assets, duplicates, and overflow.
  3. **Exact native burn equality (zero double-counting):** Derive `total_native_fee_burned = sum(OrderedFastPay receipt.fee_burned) + sum(Transaction receipt.fee_burned)` (including `FailedFeeClaimed` receipts; each burn counted strictly once). Enforce `supply_native_after == supply_native_before - total_native_fee_burned` and `supply_native_after <= genesis_native_supply`.
- **Proving test:** From `100`, apply a 2-atom FastPay burn and 1-atom `FailedFeeClaimed` fee -> accept `97`, reject `98` even if balances sum to `98`; verify intermediate over-cap mint followed by burn in one block rejects the mint with `tec_supply_cap_exceeded` and keeps its fee burn; verify uncapped `max_supply = None`, exact hit at `max_supply`, `max_supply + 1` rejection, escrow custody conservation, and duplicate/unknown asset rejection.

#### R10. Atomic counters, closed metric registry, live-entry tracking, and stage cache `[Choice 8]`
- **Status:** Not built.
- **Rule:**
  1. Maintain committed singleton `count_live_entries` (updated in Phase 7 over the complete final write set) and the closed v1 counter singletons and collections below (satisfying R1's `/`-free singleton and non-overlapping collection-prefix rules; every keyed counter deletes at `0`, updated atomically inside the same `tx_overlay` / phase as its governed row):
     - `count_owned_objects_global` (singleton; absent at `0`): `+1` per created `owned_object/`, `-1` per consumed `owned_object/`; enforces `<= profile.max_owned_objects_global`.
     - `count_owned_by_owner/ || H384(owned_owner_id)` (collection; deleted at `0`): where `owned_owner_id = H(0x0e || "postfiat.owned-owner-id.v1" || utf8(scheme_id) || bytes(owner_pubkey_raw))` (keyed by owned-object public key, never by account address, so `account_rotate_key` never shifts owned-object counters and two validators always derive identical keys); `+1` on create, `-1` on consume; enforces sender-only soft cap `<= profile.max_owned_objects_per_owner`.
     - `count_escrows_open` (singleton; absent at `0`): `+1` on `escrow_create`, `-1` on `escrow_finish`/`escrow_cancel`; enforces `<= profile.max_open_escrows` (if set in profile).
     - `count_trustlines/ || ADDR` (collection; deleted at `0`): `+1` on new `trustline/`, `-1` on explicit close; enforces `<= profile.max_trustlines_per_account`.
     - `count_active_validators` (singleton; permanent from genesis): exact active validator count (`== validator_roster_meta[active].member_count`).
     No undeclared counter key may be written.
  2. **Stage cache key and output verification:** Cache staged block execution results in memory strictly under `(chain_id, genesis_hash, protocol_version, parent_block_id, prev_checkpoint_height, prev_checkpoint_state_root, parent_effects_root, height, batch_kind, block_time_ms, time_and_late_votes_root, payload_hash)`. Because `payload_hash` commits `batch_kind`, sorted FastPay inputs, and ordered transactions, the key covers every canonical state-affecting input. Even on a cache hit, the voter MUST verify every signed output field in `CanonicalBlockHeaderV1` (`receipts_root`, `state_changes_root`, `effects_root`, `prev_checkpoint_*`, due `state_root`, `batch_id`, `block_id`) against the cached outputs before voting. Recompute deterministically on miss or restart.
- **Proving test:** Rotate an account's key via `account_rotate_key` and confirm its existing `owned_object/` rows keep the exact same `count_owned_by_owner/<owned_owner_id>` key; test same `payload_hash` with altered `batch_kind` or altered `block_time_ms` (must miss cache); test tampered header `receipts_root` on a cache hit (must reject); verify `count_live_entries` equals independently enumerated live keys across genesis, block 1, counter creates/deletes, and activations.

#### R11. Deterministic work meter, compulsory-work guarantee, and active-profile caps `[Choice 6]`
- **Status:** Not built.
- **Rule:** Every numeric limit referenced below is read from the signed genesis or active protocol profile (`governance_param/`, Choice 6). To produce one unambiguous admission result independent of physical tree layout and guarantee every empty user block can advance:
  1. **Three strictly ordered, disjoint accounting classes:**
     - **`C_compulsory` (protocol-compulsory writes — EXEMPT from user admission budgets):** Covers strictly Phase 1–3 and Phase 6–7 system writes (`recent_block[h - 1]`, `recent_block[h]`, `h - 64` evictions, admitted `late_votes`, due `governance_pending_roster` or `governance_pending_param` activation, `history_ordered`, `supply_native`, `count_live_entries`, and header/framing bytes of `proposal_payload`).
       - *Exact provable worst-case compulsory row bound* for active profile `(n_max, L_late_max)` with at most one pending param bundle carrying up to `M_param_max = 16` atomic parameter updates (`governance_pending_param` singleton): `1 (recent[h-1]) + 1 (recent[h]) + 1 (evict recent[h-64]) + n_max (evict late_vote_seen) + L_late_max (new late_votes) + (1 + n_max + 2 + 1 + 1 + 1 + 1) (worst roster activation: meta + n_max members + 2 epoch rows + active_epoch + validator + pending delete + active_validators counter) + (1 + M_param_max) (delete governance_pending_param + up to 16 atomic governance_param updates) + 3 (history_ordered + supply_native + count_live_entries)` = **`2 * n_max + L_late_max + M_param_max + 14` rows** (i.e., `2 * n_max + L_late_max + 30`, giving `132` rows at candidate `n_max = 35, L_late_max = 32`).
       - *Profile activation guarantee:* Before activating any profile `(n_max, L_late_max, id_max, pubkey_max, max_proposal_wire_bytes, max_single_frame_bytes)`, require that a worst-case compulsory empty-user block fits inside `max_proposal_wire_bytes` and satisfies `block-and-vote-format-v1.md` BV7's three frame inequalities. Thus every empty user block always fits and advances the chain regardless of key paths or active roster.
     - **`B_exit` (reserved user-exit / state-reduction budget — strictly disjoint from `B_ord`):** Reserved exclusively for state-reducing or exit transactions (`owned_recovery_decide`, `escrow_finish`, `escrow_cancel`, `trust_close`, `account_rotate_key`, `account_register_fallback` when `net_new_entries <= 0`), charged sequentially after `C_compulsory` so full ordinary blocks or ordinary growth ceilings can never block exits.
     - **`B_ord` (ordinary user + FastPay budget, with `B_fp ⊂ B_ord`):** Charged **sequentially per operation** in canonical Phase 4 execution order (FastPay direct confirmations first, then batch transactions) **including failing `FailedFeeClaimed` (`tec_*`) transactions and operations whose writes later cancel out**:
       1. `op_reads`: exact count of authenticated point reads (present or absent) plus authenticated FastPay prefix/count checks executed by the operation.
       2. `op_writes`: exact count of key puts and deletes emitted by the operation (before cross-tx coalescing; an absent put-then-delete inside a block still pays its sequential read/write/sig/wire charges while performing **zero physical tree mutations** after Phase 7 canonicalization).
       3. `op_write_bytes`: exact sum over the operation's puts/deletes of `1 + 4 + len(K) + 4 + len(V)` (put, including full `fastpay_certificate/` and `fastpay_reveal/` bodies) or `1 + 4 + len(K)` (delete).
       4. `op_sig_units`: exact sum of per-scheme verification weights from active profile (`ML-DSA-87 = 1`, `SLH-DSA-256s = profile.slh_verify_weight`) for every signature verified by the operation (owner, validator vote, dual rotation, recovery) before rollback.
       5. `op_wire_bytes`: exact encoded byte length of that operation inside `proposal_payload` (header and constant framing charged once to `C_compulsory`).
       6. `binary_path_nodes` (layout-independent binary tree work, checked at block end over the union of `B_ord` operations' pre- and post-state paths, excluding `C_compulsory` paths): exact cardinality of the union of distinct binary tree node prefixes `(depth, prefix_bits)` (`depth ∈ 0..=383`) visited from root `(0, empty)` to each touched key's lone-leaf terminal depth `d_term` or first empty branch depth `d_empty` (inclusive). Depends strictly on the live key set `S` and `key_hash`, never on physical bucket width (`20`-bit buckets in the prototype are a local storage choice whose sub-bucket folding cost is an engine implementation obligation, not a consensus meter).
  2. **Post-block ordinary growth ceiling (optional Choice 6 profile policy):** If the active profile configures `max_live_entries_ord` (or `max_state_bytes_ord`) and `max_net_new_entries_ord`, check the **post-block** `count_live_entries_after <= profile.max_live_entries_ord` (never a parent-only check that lets a block overshoot the ceiling). When `count_live_entries_after > max_live_entries_ord`, reject ordinary transactions with `net_new_entries > 0` while keeping `C_compulsory`, `B_exit`, updates, and deletes open. Separate ordinary-growth throttling explicitly from absolute physical disk/RAM guarantees: permanent compulsory rows (`roster_epoch/`, `validator_roster_*`) still append slowly and require reserved operator headroom above any ordinary cap, and a key-count cap alone does not bound value bytes, archive bytes, or reader RAM.
- **Proving test:** Two engines with different physical bucket widths (`16`-bit vs. `20`-bit) emit identical charges on every dimension; an absent put-then-delete charges sequential work yet writes zero tree mutations; a failing `FailedFeeClaimed` tx and a large `fastpay_certificate/` body charge full reads, bytes, and signature units; a worst-case compulsory block (`2 * n_max + L_late_max + 30` rows with roster activation, 16-param bundle activation, max late votes, and `h - 64` evictions) always fits with `B_exit` available; at `max_live_entries_ord - 1`, a 2-insert ordinary tx is rejected (no overshoot) while a 1-insert tx, existing-account transfer, deletion, compulsory rotation, and `B_exit` exit pass.

### 2.4 Commit record, sync, compaction, and certified recovery

#### R12. Single-record atomic commit and single foreground sync `[Choice 6, Choice 8]`
- **Status:** Prototype only for state-only WAL ([`tree.rs:539-578`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L539-L578) at `dba18ff95`); integrated commit not built.
- **Rule:**
  1. Keep the live resident index (`key_hash`, `value_hash`, `file_id`, `offset`, `len`, `birth_height`, `last_modified_height`) and cached upper binary tree in RAM. Note: the standalone prototype used a compact 104-byte leaf (`48 + 48 + packed u64` -> `~110` B/entry amortized, `2.32 GB` / `2.19 GiB` quiet cold RSS at 21M entries), whereas a literal unpacked tuple `(48 + 48 + 8 + 4 + 8 + 8)` is `124` bytes before `file_id`, buckets, and allocator overhead; the production representation (compact packed or unpacked) MUST be measured under Gate 4 (Section 6.2).
  2. To commit certified block `h`:
     - Fetch touched old sealed rows via parallel `pread` and authenticate rows and touched paths (or base `C` + overlay when `N > 1`) per R8.
     - Seal put values with the 49-byte local HMAC-SHA3-384 envelope (`table = "state_v1"`, Section 3.4) and update the resident index (and upper tree on due checkpoint heights, or per-height overlay between checkpoints when `N > 1`).
     - Append **one** `PFWAL1` record (Section 3.4) embedding the complete self-contained `PFBLK1` bundle (including all `prior_qcs` per `block-and-vote-format-v1.md` BV7), ordered `CanonicalReceiptV1` list, canonical `CanonicalStateChangeV1` list, `u32be`-length put/delete sealed ops (fixing prototype `tree.rs:552`'s `u16` cap), roots, and trailing SHA-256 checksum.
     - Issue **one** foreground `fsync` on the active journal segment, record `(h, block_id)` as the acknowledged durable tip, and atomically publish the new resident read view.
  3. Vote-guard marks (`state.json`, R19) sync on the separate vote-signing path; background compaction and optional block archiving (R13) sync once per compaction cycle, never on the foreground block path.
- **Proving test:** Syscall trace across 30 blocks shows exactly 1 foreground journal `fsync`/`fdatasync` per accepted block; commit `max_ordinary_row_bytes` ordinary rows and maximum-size `fastpay_certificate/` rows cleanly; test idempotent retry after a kill before `fsync` completes (if full valid certified record reached disk, accept `h`; if provably partial and unacknowledged, recover `h - 1`).

#### R13. Certified crash recovery, genesis-anchored local checkpoints, and atomic compaction `[Choice 6, Choice 8]`
- **Status:** Prototype only for clean WAL replay ([`tree.rs:640-692`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L640-L692) at `dba18ff95`); compaction, lineage anchoring, and crash recovery not built.
- **Rule:** Live state persists strictly as an immutable local checkpoint at a **certified whole-state checkpoint height `C`** (`checkpoint-<C>.pack` + `checkpoint-<C>.manifest` + `lineage.pack`), sequential journal segments (`journal-<start>.wal`) from `C + 1`, and an atomically replaced `CURRENT` pointer — zero persisted tree-node pointers or `tree_stale_v0` lists. Compaction trigger size, write rate throttle, and I/O buffer size are **operator-tunable local settings**, never consensus parameters.

  **1. Genesis-anchored local trust (no self-asserted manifest, no human pin per compaction cycle):**
  - `lineage.pack` is a tiny append-only certified chain anchored at operator-pinned `genesis_hash` (or an explicit external operator checkpoint pin): it stores, for every epoch transition `1 -> 2 -> ... -> e_C`, the transition block's `CanonicalConsensusV2CommitV1` (verified under the previous epoch's roster) plus the RFC 6962 Merkle openings against that block's certified `state_changes_root` authenticating the written `roster_epoch[e]`, `validator_roster_meta[d]`, and `validator_roster_member[d][*]` rows, followed by checkpoint `C`'s certified `CanonicalConsensusV2CommitV1` verified under `roster_epoch[e_C]`.
  - Because every compaction cut `C` MUST be a certified due whole-state checkpoint height (`N = 1`: every block; `N > 1`: every due `C`), `QC_C` directly authenticates `manifest.state_root == state_root(C)` from trusted `genesis_hash` without trusting a local manifest file's self-declared root or roster.

  **2. Startup recovery (fail-closed; zero silent rollback):**
  1. Read `CURRENT` and verify `lineage.pack` from pinned `genesis_hash` (or external pin) through `checkpoint-<C>.manifest` (`C = 0` uses verified genesis directly).
  2. Scan `checkpoint-<C>.pack` sequentially to rebuild the resident index/tree, verifying canonical sorted unique rows, entry count, pack length, SHA-256, and `wrap(rebuilt_root) == manifest.state_root` (anchored by `QC_C`). Cold startup scan time is a startup-only cost measured in Section 6.2.
  3. Replay `PFWAL1` records strictly in height order from `C + 1`: before allocating buffers, validate every length against active profile bounds; verify unique keys/ops, parent `block_id` chain, `ConsensusV2Domain`, empty-graph `CanonicalConsensusV2CommitV1`, re-executed receipts/state changes/`effects_root`, due `state_root` (when due), `block_id`, row HMACs, and trailing SHA-256.
  4. **Uncertain `fsync` vs. corruption rule:**
     - If a trailing record at `h_tail` is **complete and passes full consensus + execution verification**, accept it (idempotent recovery after kill during `fsync`).
     - Truncate a trailing tail **strictly and only** when `h_tail > highest_acknowledged_height` (provably never acknowledged) **and** the record framing is provably incomplete (short read before `total_record_bytes` or unwritten zero tail after EOF), then `fsync`.
     - On **any** corrupted complete-length record, bad checksum/MAC on a complete record, gap, missing acknowledged tip (`recovered_height < highest_acknowledged_height`), or lineage/verification failure: **fail closed**, refuse to truncate, refuse to vote, and require authenticated recovery from certified peer/archive replay.
  5. Reconcile `state.json` against recovered `H_commit` (R19).

  **3. Atomic background checkpoint compaction (zero omitted live-at-cut rows):**
  1. *Atomic cut freeze & pre-created next segment:* Select a certified due whole-state checkpoint height `C` when active journal bytes reach the operator-configured trigger (e.g., `6 GiB` local default). Under the single-writer commit lock right at height `C`, pre-create `journal-(C+1).wal`, `fsync` its parent directory, and rotate foreground appends to `journal-(C+1).wal` before acknowledging any commit `h > C`. All segments `<= C` become strictly immutable.
  2. *Pin generations & per-bucket `compaction_cut_map`:* Acquire generation leases in a reference-counted `PinTable` covering `checkpoint-<prev>.pack` and all `<= C` journals (RPC views hold separate leases on any generation they reference). Allocate per-bucket `compaction_cut_map[bucket_id]: BTreeMap<KeyHash, CutEntry>`. While compaction runs, whenever a foreground commit at `h > C` **overwrites OR deletes** a key whose pre-mutation `last_modified_height <= C`, insert its exact `C`-height `(K, key_hash, value_hash, file_id, offset, len, last_modified_height)` into `compaction_cut_map[bucket(K)]` **only if absent** (preserving the exact `C`-height record even across delete followed by recreate and second delete).
  3. *Exact sorted-union enumeration:* Walk buckets `0..(1 << b)` in ascending `key_hash` order. For each bucket `i`, read the **sorted union** (by `key_hash`) of:
     - every entry in `compaction_cut_map[i]` (**unconditional priority**, including keys deleted or recreated after `C`), AND
     - every live entry in `live_bucket[i]` with `birth_height <= C` not present in `compaction_cut_map[i]`.
     Keys with `birth_height > C` not in `compaction_cut_map[i]` are skipped. This enumerates the **exact** live key-value set at `C`.
  4. *Throttled streaming & idempotent archive publication:*
     - Stream sorted sealed `(K, V)` rows into `checkpoint-<C>.pack.tmp` (rate-limited by operator throttle, e.g., `250 MB/s` local default), folding and verifying `rebuilt_root == tree_root(C)` and `count == count_live_entries(C)`.
     - If serving replay sync, copy and verify every `PFBLK1` bundle from immutable `<= C` journals into `blocks-<start>-<C>.pack.tmp`, `fsync`, rename to `blocks-<start>-<C>.pack`, `fsync` dir.
     - Update `lineage.pack` through `C`, write `checkpoint-<C>.manifest.tmp`, `fsync` pack + manifest + lineage, atomically rename pack & manifest to final names, `fsync` dir.
     - Write `CURRENT.tmp`, `fsync`, atomically rename `CURRENT.tmp -> CURRENT`, `fsync` dir.
  5. *Synchronized repointing & safe reclamation:* Walk buckets in place; under brief per-bucket synchronization with the writer, repoint an entry to `checkpoint-<C>.pack` **only if** it is still live with `last_modified_height <= C` and still points to a pre-cut generation. Drop `compaction_cut_map`, release the compactor's `PinTable` lease, and unlink superseded files (and any stray `.tmp` files on restart) only after zero `PinTable` leases reference them.
- **Proving test:** Deterministic tests covering: (a) key live at `C`, deleted at `C + 1` before compactor reaches its bucket -> present at exact `C` value in `checkpoint-<C>.pack`; (b) key deleted at `C + 1` and recreated with new value at `C + 2` before bucket visit -> exact `C` value in `checkpoint-<C>.pack`, new value intact in live state; (c) concurrent overwrite + held RPC reader at `C - 1` and `C`; (d) crash at each of steps 4–5 (mid-pack, pre-archive-rename, pre-manifest-rename, pre-`CURRENT`-rename, post-`CURRENT` pre-repoint, pre-unlink) -> zero lost blocks, idempotent retry; (e) independent acknowledged-tip oracle tests for unacknowledged complete tail, unacknowledged partial tail, corrupted complete acknowledged record (must fail closed, NOT truncate), and missing acknowledged block.

#### R14. Offline state verification (`verify-state`) `[Choice 8]`
- **Status:** Prototype only for resident-digest fold ([`tree.rs:589-605`](https://github.com/postfiatorg/postfiatl1v2/blob/dba18ff95/benchmarks/state-speed/src/bin/tree.rs#L589-L605) at `dba18ff95`, which does not decode packs, execute blocks, or verify wrapped roots); CLI tool not built.
- **Rule:** Offline `verify-state` reads `CURRENT`, `lineage.pack`, `checkpoint-<C>.pack`, and `PFWAL1` segments from disk without trusting any cached tree or summary: verifies genesis-anchored lineage -> `QC_C`, decodes and validates every canonical row (R2) in sorted unique order, checks exact pack bytes and entry count, independently computes `tree_root(C)` and wrapped `state_root(C)` matching `QC_C`, replays every `PFWAL1` record `C + 1..=tip` checking full consensus commits and execution, and recomputes `count_live_entries`, every `supply_*`, `count/`, `roster_epoch/`, `validator_roster_*`, and exact bidirectional equality of all primary and derived `fastpay_*` rows, rejecting any surplus or missing entry.
- **Proving test:** Exits 0 on clean stores (both `N = 1` and `N = 4` fixtures); independently injecting a surplus row, deleting a row, altering `count_live_entries`, any counter key, `supply_native`, `fastpay_spent/`, `lineage.pack`, or any canonical value exits non-zero naming the offending key or block.

### 2.5 Validator-set epochs, historical authority, and block clock

#### R15. Validator-set changes, epochs, and signing roster `[Choice 6]`
- **Status:** Not built. Decided Choice 4 Option A. Current dual paths and `< h` vs. `<= h` split at `cd480946c`: `crates/node/src/block_replay_wallet.rs:1693, 1899`, `crates/node/src/governance.rs:2830`, `crates/types/src/shielded_bridge_governance.rs:1604`, `crates/node/src/block_clock.rs:141-180`, `crates/node/src/fastpay_recovery_node.rs:3321-3345`.
- **Rule:**
  1. **Signed updates only:** Reject `GOVERNANCE_KIND_VALIDATOR_SET` by consensus. All membership and key changes (`1=ADMIT`, `2=REMOVE`, `3=ROTATE_KEY`) use `validator_registry_update` authorized by a BFT quorum (`>= q`) of `signing_roster(h)` over a domain-bound message carrying strictly monotonic `governance_nonce` (incremented in singleton `governance_nonce`, preventing replay across heights and epochs). At most one `governance_pending_roster` may exist at a time; resulting active count MUST satisfy `4 <= count <= profile.max_active_validators` and every member's scheme MUST be in the active `Validator` allowlist.
  2. **Uniform strict activation boundary:** Every roster update — **including `ROTATE_KEY`** — requires `activation_height >= h_submitted + 1` and activates strictly pre-execution at `h = activation_height + 1` (`update.activation_height < h`); block `activation_height` executes and certifies under the prior epoch and keys. Governed parameter, profile, scheme, and checkpoint-schedule updates (`governance_param_update`, also BFT-quorum signed with `governance_nonce`) store in singleton `governance_pending_param` (at most one pending bundle at a time, `1..=16` atomic key-value updates, so coupled limits such as `max_active_validators` and `B_ord` update together) and activate strictly pre-execution at `h == activation_height` (or at `C + 1` for a checkpoint cadence change scheduled on due checkpoint `C` per R4/BV8). Note the intentional difference in naming: roster updates name the last block of the old roster (`activation_height`, taking effect on `activation_height + 1` to match `public/main`'s `block_clock.rs:135-155`), whereas parameter bundles name the first block `h` on which the new values take effect.
  3. **Immutable content-addressed members + separate ordered epoch mapping:**
     - Sort active members strictly ascending by UTF-8 `validator_id`, compute `quorum = n - (n - 1) / 3` and unified `roster_digest` (`committee_root`, tag `0x05`, covering `validator_id`, `algorithm_id`, and `pubkey_raw`, matching `block-and-vote-format-v1.md` BV3).
     - `validator_roster_meta/<roster_digest>` stores strictly `(member_count, quorum)` — **no `first_active_height`** — and `validator_roster_member/<roster_digest>/<ordinal>` stores `(validator_id, algorithm_id, pubkey_raw)`. Both are immutable and permanent: write if absent; if an earlier roster returns (e.g., `A -> B -> A`), verify equality with the existing rows and do not mutate them.
     - Activation history lives separately in permanent `roster_epoch/<u64be(epoch)> = (roster_digest, valid_from_height, opt(last_active_height))` and singleton `active_roster_epoch`. At `h = activation_height + 1`, set `roster_epoch[old_epoch].last_active_height = Some(activation_height)`, create `roster_epoch[old_epoch + 1] = (new_digest, valid_from_height = h, last_active_height = None)`, advance `active_roster_epoch = old_epoch + 1`, update live `validator/` rows and `count_active_validators`, and delete `governance_pending_roster`.
  4. **Unified signing and late-vote authority:** Use `roster_epoch[e_h]`'s `signing_roster(h)` for `CanonicalConsensusV2CommitV1`, late attendance votes targeting `h`, and governance authorizations in `h`.
  5. **Historical FastPay verification and post-retirement status evidence:**
     - Verify any FastPay direct certificate or ordered recovery reveal/confirmation for `committee_epoch = e` by looking up `roster_epoch[e]`, requiring `cert.valid_from_height >= valid_from_height_e` and `last_active_height_e.map_or(true, |last| cert.valid_from_height <= last)`, matching `roster_digest == cert.domain.registry_id`, checking `expires_at_height <= valid_from_height + fastpay_max_validity_blocks` and `recovery_closes_at_height <= expires_at_height + fastpay_max_recovery_blocks`, and verifying signatures against `validator_roster_member[roster_digest][*]`.
     - For `owned_fence_status` after an old epoch's signers have retired or gone offline (replacing `fastpay_recovery_node.rs:3323-3338`'s old-signer requirement): define `FastPayFenceStatusV3` signed by **currently active** validators under `active_roster_epoch` (`signing_committee_epoch`, `signing_roster_digest`, `observed_height`) while quoting the committed fence's original `(fence_committee_epoch, fence_roster_digest, fence_digest)` and optional certified body bytes — remaining verifiable even when 100% of old-epoch keys are offline.
- **Proving test:** Exercise `ADMIT`, 6-to-5 `REMOVE`, `ROTATE_KEY`, and roster return `A -> B -> A` (`epoch 1 -> 2 -> 3`): verify block `A` uses prior epoch and `A + 1` uses new epoch; verify `epoch 3` reuses immutable `validator_roster_*[digest_A]` without mutating `epoch 1`; verify removed `v5`'s late vote for block `A` is accepted in `A + 1`; verify late V2 FastPay recovery and `FastPayFenceStatusV3` succeed with 100% of epoch-1 keys offline; reject `GOVERNANCE_KIND_VALIDATOR_SET` and replayed `governance_nonce`.

#### R16. Block clock and one-block-lagged block identity `[Choice 6]`
- **Status:** Not built. Baseline at `cd480946c`: `crates/ordering_fast/src/consensus_v2.rs:341-360, 448`, `crates/node/src/block_finality.rs:4515-4517`, `crates/types/src/block_clock_types.rs:31-152`, `crates/node/src/block_clock.rs:279-456, 784-796`.
- **Rule:** Active from `h = 1` (`G = 0`). Execute steps 1–8 in exact order with zero historical block-file reads:
  1. Compute `expected_parent = genesis_parent_id` (tag `0x0c` domain hash, NOT the literal string `"genesis"`) when `h == 1`, else `committed_tip.block_id`, and require `header.parent_block_id == expected_parent`.
  2. Derive `signing_roster(h)` and `committee_epoch = e_h` (R15).
  3. Stage `(block_time_ms, late_votes)` before Phase 4 execution; require `1 <= block_time_ms <= u64::MAX - 1`, strict increase `block_time_ms > recent_block[h - 1].block_time_ms` for `h > 1`, and voter-only `block_time_ms <= local_now_ms.saturating_add(10_000)` (`BLOCK_TIME_MAX_FUTURE_DRIFT_MS`; replay ignores wall clock).
  4. For `h > 1`, require `recent_block[h - 1].block_id == None` and fill `Some(expected_parent)`.
  5. Validate `late_votes` (encoded as `CanonicalLateVoteV1` per [block-and-vote-format-v1.md BV4, BV6](block-and-vote-format-v1.md#bv6-block-clock-root-and-locked-reproposal-wire-rules)): count `<= min(max_late_votes_per_block(n, q), profile.max_late_votes_per_block)`, strict ascending `(voted_height, signer_position)` order, `1 <= v < h`, `h - v <= 64`, `late_vote_admissible` true (`h - v <= f_v + 1` or `block_time_ms - recent_block[v].block_time_ms <= late_vote_window_ms`), `voted_block_id == recent_block[v].block_id`, valid member and matching scheme in `roster_epoch[recent_block[v].committee_epoch]`, valid signature under `b"postfiat-l1-v2/block-attendance/v2"`, and absent `late_vote_seen[(v, validator_id)]`; write `0x01`.
  6. If `h > 64`, evict `evict_h = h - 64` **inside block `h`** by deleting `recent_block[evict_h]` and every present `late_vote_seen[(evict_h, m)]` across `voted_roster(evict_h)` (including any written in step 5 for `h - 64`).
  7. Write `recent_block[h] = (block_time_ms, committee_epoch, signing_roster(h).digest, block_id: None)`.
  8. Never delete `roster_epoch/` or `validator_roster_*` rows.
  Locked reproposals carry `(block_time_ms, late_votes)` on the wire (`block-and-vote-format-v1.md` BV6).
- **Proving test:** At `h = 1` reject `0` and `u64::MAX`, accept `1` (`block_id = None`); at `h = 2` fill `recent_block[1].block_id` and accept late vote for `1`; at `h = 65` accept late vote for `1`, reject duplicate `(1, v0)`, and end with `recent_block[2..=65]` (64 rows) and zero `late_vote_seen[(1, *)]`; at `h = 66` reject `v = 1`; verify voter rejects `+10_001 ms` drift while replay ignores wall clock.

### 2.6 Sync by block replay and voting guard

#### R17. Self-contained certified block replay `[Choice 6, Choice 8]`
- **Status:** Not built. Decided Choice 7 Option A (replay-only sync in v1).
- **Rule:** Sync in v1 replays certified raw-binary `PFBLK1` bundles sequentially from trusted genesis `G = 0` (`h = 1..=tip`), served by archival/seed nodes retaining `blocks-<start>-<C>.pack` (R13). Wire framing (`PFBLK1`, `PFBLK1_CORE` + `PFQC1` multi-frame prior-QC transfer, profile admissibility inequalities, empty `ConsensusV2QcGraph::default()` verification, and availability-before-signing) follows [New-Chain Block Header, Vote, and Transport Format v1 (BV4–BV7)](block-and-vote-format-v1.md#bv7-bounded-transport-framing-live-round-messages-and-lock-preserving-multi-frame-evidence-choice-6). No v1 endpoint may accept a peer's snapshot manifest as a chain trust anchor.
- **Proving test:** Replay valid blocks, view changes with up to `k_max` distinct `prior_qcs` over `PFQC1` + `PFBLK1_CORE`, missing `prior_qc`, wrong-domain QC, and tampered payload on warm and history-free nodes; both agree identically on acceptance, rejection, receipts, `effects_root`, `tree_root`, and `block_id`.

#### R18. Parent-bound batch identity
- **Status:** Not built. Decided Choice 5 Option A. Replaces `ORDERED_BY_ID` (`crates/storage/src/transactional.rs:78, 1011-1048`) and updates `OrderedHistoryCommitment` (`crates/storage/src/ordered_history.rs:18-75`).
- **Rule:**
  1. Compute `batch_id = H(0x06 || "postfiat.batch-id.v1" || u64be(height) || H384(parent_block_id) || utf8(batch_kind) || H384(payload_hash))` (using `genesis_parent_id` at `h == 1`) and reject any header mismatch.
  2. Maintain only the 1-row `history_ordered` singleton (`0x01 || u64be(height) || u64be(count) || H384(accumulator)`): absent at `h = 0`; created on `h = 1` with `height = 1, count = 1, accumulator = history_step(1, history_seed, batch_id_1)`; at every `h >= 2`, verify `prev.height == h - 1`, increment `height` and `count` via checked `u64` addition (rejecting overflow), and step `accumulator = history_step(h, prev.accumulator, batch_id_h)`. Empty heartbeat blocks (`batch_kind = "transparent"`, `fp_count = 0`, `tx_count = 0`) step `history_ordered` identically. Drop `ordered_batch/`.
- **Proving test:** Reproduce `batch_id` and `history_ordered` in Vector E (Section 3.5); verify empty heartbeat block steps `history_ordered` cleanly; verify identical payload at `h + 1` gives a new `batch_id`, reusing height `h`'s `batch_id` fails, `u64::MAX` count fails cleanly, and `history_ordered` stays 1 row after 10,000 blocks.

#### R19. Voting parent guard and signer anti-rollback boundary `[Choice 8]`
- **Status:** Not built. Baseline guards at `cd480946c`: `crates/node/src/storage_vote_guard.rs:15-124` (checks tip, activation, marker, ordered tip, and four whole values on transactional path; recomputes whole root on JSONL path), `crates/node/src/validator_signer_guard.rs:1-42`.
- **Rule:**
  1. **Parent verification before voting for height `h` (`h_parent = h - 1`) via bounded keyed reads (R8):**
     - Verify `chain_id`, `genesis_hash`, `protocol_version`, active schedule/profile, full-verification marker, committed tip height `== h_parent`, `expected_parent_block_id`, `prev_checkpoint`, and `signing_roster(h)`.
     - **Height 1 (`h_parent == 0`, trusted unsigned genesis):** Require verified genesis (`genesis_hash`, `genesis_state_root`), `history_ordered` **absent**, `expected_parent == genesis_parent_id`, `roster_epoch[1]` active, and fresh signer guard `state.json` initialized at `current_height = 0` with zero prior votes for this domain.
     - **Height `h >= 2` (`h_parent >= 1`):** Require `history_ordered` **present** with `history_ordered.height == h_parent` and `history_ordered.count == h_parent`, and exact committed `parent_block_id`.
  2. **Distinguish ordinary catch-up lag from lost/regressed signer state (never permanently disable a healthy lagging node):**
     - *Transient mismatch / lag (refuse THIS signing request only; keep key alive):* Node is behind tip (`committed_height < h_parent`), received a wrong-parent proposal request, or local block awaits full verification -> refuse that single vote, remain unfenced, and resume voting after certified catch-up.
     - *Signer safety violation (permanently fence validator key until `ROTATE_KEY`):* Missing `state.json` after key has signed (`committed_height > 0` or prior active mark), corrupt `state.json`, `state.json` round/height floor behind `highest_acknowledged_height` or external monotonic counter, or conflicting lock/phase violation -> emit zero votes permanently until operators rotate the validator key via `ROTATE_KEY`.
  3. **Signer-store anti-rollback trust boundary and lock reconciliation:**
     - `state.json` persists and `fsync`s every round floor (`highest_prepare_round`, `highest_precommit_round`, `highest_timeout_round`, `locked_qc`, `high_qc`, `highest_acknowledged_height`) before releasing a signature and NEVER lowers floors across restarts. On clean restart at `H_commit`, marks `<= H_commit` are finalized while `H_commit + 1` locks and round floors stay intact.
     - *Explicit trust assumption:* `state.json` lives in a signer-owned protected directory/host or HSM (`validator_signer_guard.rs:1-3`). Because a local process alone cannot detect an external filesystem snapshot rollback that restores an older valid same-height `state.json` before the next vote, **restoring a signer-guard backup while its key remains active is strictly forbidden** (operators MUST execute `ROTATE_KEY` on any uncertain signer disk restore; optional hardware monotonic counters or peer-quorum high-round checks provide defense-in-depth).
- **Proving test:** Vote cleanly on Block 1 from trusted genesis (`history_ordered` absent) and Block 2 (`history_ordered.height == 1`); test wrong-parent request and catch-up lag -> refuses single vote, stays unfenced, votes cleanly after catch-up; test wiped `state.json`, corrupt `state.json`, and stale same-height guard caught against an independent acknowledged-tip / counter oracle -> permanently fenced with zero votes emitted until `ROTATE_KEY`.

---

## 3. Exact byte encodings (normative)

Integers are unsigned big-endian (`u8`, `u16be`, `u32be`, `u64be`, `u128be`). Concatenation (`||`) adds no framing. `bytes(x) = u32be(len(x)) || x`; `utf8(s) = bytes(s.as_bytes())`; `opt(None) = 0x00`; `opt(Some(x)) = 0x01 || x`. `ADDR` is fixed-width `L` raw address bytes (`L = 32` proposed in `signatures-multischeme-v1.md` O1); `ID32` is 32 raw bytes; `H384` is 48 raw bytes.

### 3.1 Key space and namespace registry

Only the **active v1 namespaces** below are enabled at genesis; every active namespace has its complete canonical binary layout in Section 3.2 (or in [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format)). Secondary lane prefixes (`nft*`, `bridge_*`, `nav_asset/`, `route*`, `orchard_*`, `offer*`, `shielded_reserve/`, `private_fees_collected`) are reserved and inactive at v1 genesis until a governed upgrade freezes their binary schemas and test vectors.

| Active v1 namespace key pattern | Suffix bytes | Value cap | Deletion rule | Notes |
|---|---|---|---|---|
| `account/` `\|\|` `ADDR` | `L` bytes | `max_ordinary_row_bytes` | Never deleted in v1 | Keeps `sequence`, `flags`, key binding, fallback at balance 0 (R1) |
| `asset/` `\|\|` `H384` | `48` bytes | `max_ordinary_row_bytes` | Never deleted | Issued asset definition, issuer, precision, `max_supply`, flags |
| `trustline/` `\|\|` `ADDR` `\|\|` `H384` | `L + 48` | `max_ordinary_row_bytes` | Explicit close at 0 bal & 0 escrow & unfrozen | Keeps `limit`, `reserve_paid`, `reserved_escrow_balance`, `flags` at balance 0 (R1, R2) |
| `owned_object/` `\|\|` `ID32` | `32` bytes | `max_ordinary_row_bytes` | Deleted on spend/unwrap | Global live-ID uniqueness across every creator (R3) |
| `escrow/` `\|\|` `H384` | `48` bytes | `max_ordinary_row_bytes` | Deleted on finish/cancel | Open conditional escrow (R2) |
| `recent_block/` `\|\|` `u64be(h)` | `8` bytes | `max_ordinary_row_bytes` | Evicted at `h + 64` (R16) | Active 64-block clock & epoch window |
| `late_vote_seen/` `\|\|` `u64be(v)` `\|\|` `utf8(validator_id)` | `8 + 4 + len` | `1` byte | Evicted at `v + 64` (R16) | Deleted with `recent_block[v]` |
| `validator_roster_meta/` `\|\|` `H384` | `48` bytes | `max_ordinary_row_bytes` | Never deleted (R15) | Immutable `(member_count, quorum)` |
| `validator_roster_member/` `\|\|` `H384` `\|\|` `u32be(ordinal)` | `52` bytes | `max_ordinary_row_bytes` | Never deleted (R15) | Immutable per-ordinal `(validator_id, algorithm_id, pubkey_raw)` |
| `roster_epoch/` `\|\|` `u64be(epoch)` | `8` bytes | `max_ordinary_row_bytes` | Never deleted (R15) | `(roster_digest, valid_from_height, opt(last_active_height))` |
| `active_roster_epoch` | (singleton) | `max_ordinary_row_bytes` | Never deleted (R15) | Current active `u64be(epoch)` (`1` at genesis) |
| `validator/` `\|\|` `utf8(validator_id)` | `4 + len` | `max_ordinary_row_bytes` | Deleted on removal | Live validator registry record |
| `governance_param/` `\|\|` `utf8(name)` | `4 + len` | `max_ordinary_row_bytes` | Never deleted | Active governed parameter / Choice 6 profile field |
| `governance_pending_roster` | (singleton) | `max_ordinary_row_bytes` | Deleted on activation | At most one pending `validator_registry_update` (R15) |
| `governance_pending_param` | (singleton) | `max_ordinary_row_bytes` | Deleted on activation | At most one pending atomic parameter bundle (`1..=16` updates, R15) |
| `governance_nonce` | (singleton) | `max_ordinary_row_bytes` | Never deleted | Strictly monotonic replay-protection nonce (`0` at genesis) |
| `supply_native`; `supply_asset/` `\|\|` `H384`; `supply_asset_family/` `\|\|` `H384` | singleton / `48` | `max_ordinary_row_bytes` | Never deleted while asset exists | `u128be` running supply totals (R9) |
| `count_live_entries`; `count_active_validators`; `count_owned_objects_global`; `count_escrows_open` | (singletons) | `max_ordinary_row_bytes` | `owned_objects_global` & `escrows_open` deleted at `0` | Exact live key count & global counters (R10) |
| `count_owned_by_owner/` `\|\|` `H384`; `count_trustlines/` `\|\|` `ADDR` | `48` / `L` bytes | `max_ordinary_row_bytes` | Deleted at `0` | Per-owner owned-object & per-account trustline counters (R10) |
| `history_ordered` | (singleton) | `max_ordinary_row_bytes` | Absent at `h = 0`; permanent from `h = 1` | `height`, `count`, 48-byte accumulator (R18) |
| `fastpay_*` (`3` primary + `7` derived namespaces) | Defined in [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format) | `fastpay_certificate/` & tag-`0x01` `fastpay_reveal/` bounded by active Choice 6 profile; others `<= max_ordinary_row_bytes` | Per FastPay spec | Folded directly into global tree with no extra prefix (R3) |

### 3.2 Canonical v1 value layouts (complete for every active v1 namespace)

All non-FastPay values begin with schema version byte `0x01`. Unknown flag bits MUST be `0`.

- **`account/` `||` `ADDR`:** `0x01 || u64be(balance) || u64be(sequence) || u32be(flags) || opt(utf8(scheme_id) || bytes(pubkey_raw)) || opt(H384(fallback_pubkey_hash))` (23 bytes for an unspent funded account; `flags` allowed bit: `0x0000_0001 = ACCOUNT_FLAG_REQUIRE_MEMO`, matching `crates/types/src/account_owned_asset_types.rs:4-18` and `signatures-multischeme-v1.md` R19–R20).
- **`asset/` `||` `H384(asset_id)`:** `0x01 || ADDR(issuer) || utf8(code: 1..=32) || u32be(version >= 1) || u8(precision: 0..=18) || utf8(display_name: 0..=64) || opt(u128be(max_supply > 0)) || opt(H384(asset_family_id) || H384(source_series_id) || H384(source_bucket_id)) || u32be(flags)` (`flags` allowed bits: `0x01 = REQUIRES_AUTHORIZATION`, `0x02 = FREEZE_ENABLED`, `0x04 = CLAWBACK_ENABLED`; matches `account_owned_asset_types.rs:454-565`). Native PFT is never stored in `asset/`; where an escrow or owned object names an asset, native PFT is tagged distinctly (`asset_kind = 0` or literal `"PFT"` in `owned_object/`).
- **`trustline/` `||` `ADDR` `||` `H384(asset_id)`:** `0x01 || u64be(balance) || u64be(limit > 0) || u64be(reserve_paid) || u64be(reserved_escrow_balance) || u32be(flags)` (`flags` allowed bits: `0x01 = AUTHORIZED`, `0x02 = FROZEN`; enforces `balance + reserved_escrow_balance <= limit` and preserves `reserve_paid` equality on holder/issuer updates per `account_owned_asset_types.rs:619-633`, `nft_escrow_asset_execution.rs:1574-1646`).
- **`owned_object/` `||` `ID32`:** `0x01 || u64be(version >= 1) || utf8(scheme_id) || bytes(owner_pubkey_raw) || u64be(value > 0) || utf8(asset_id)` (`asset_id == "PFT"` in v1, matching `owned_transfer.rs:24, 830`).
- **`escrow/` `||` `H384(escrow_id)`:** `0x01 || ADDR(owner) || u64be(owner_sequence >= 1) || ADDR(recipient) || u8(asset_kind: 0=NativePFT, 1=IssuedAsset) || [if 1: H384(asset_id)] || u64be(amount > 0) || u64be(fee) || bytes(condition: 0..=128) || u64be(finish_after) || u64be(cancel_after) || u64be(created_height)` (deleted on finish or cancel; at least one of `condition`, `finish_after`, or `cancel_after` must be nonempty/nonzero; matches `market_nav_asset_types.rs:1913-1990`).
- **`recent_block/` `||` `u64be(h)`:** `0x01 || u64be(block_time_ms) || u64be(committee_epoch) || H384(signing_roster_digest) || opt(H384(block_id))` (66 bytes when `None`; 114 bytes when `Some`).
- **`late_vote_seen/` `||` `u64be(v)` `||` `utf8(validator_id)`:** `0x01` (exact 1 byte).
- **`validator_roster_meta/` `||` `H384`:** `0x01 || u32be(member_count) || u32be(quorum)` (9 bytes; immutable, no activation height).
- **`validator_roster_member/` `||` `H384` `||` `u32be(ordinal)`:** `0x01 || utf8(validator_id) || utf8(algorithm_id) || bytes(pubkey_raw)` (immutable).
- **`roster_epoch/` `||` `u64be(epoch)`:** `0x01 || H384(roster_digest) || u64be(valid_from_height) || opt(u64be(last_active_height))` (58 bytes while active; 66 bytes once closed).
- **`active_roster_epoch` / `governance_nonce`:** `0x01 || u64be(v)` (9 bytes).
- **`validator/` `||` `utf8(validator_id)`:** `0x01 || utf8(algorithm_id) || bytes(pubkey_raw) || u8(status_tag: 1=Active) || u64be(updated_height)`.
- **`governance_param/` `||` `utf8(name)`:** `0x01 || u8(value_kind: 1=u64, 2=bytes) || [u64be(v) | bytes(v)]`.
- **`governance_pending_roster`:** `0x01 || u8(op: 1=ADMIT, 2=REMOVE, 3=ROTATE_KEY) || u64be(activation_height) || utf8(validator_id) || opt(utf8(algorithm_id) || bytes(pubkey_raw))`.
- **`governance_pending_param`:** `0x01 || u64be(activation_height) || u8(entry_count: 1..=16) || entry_count * (utf8(name) || u8(value_kind: 1=u64, 2=bytes) || [u64be(v) | bytes(v)])` (entries sorted strictly ascending by UTF-8 `name`, unique names).
- **`supply_native` / `supply_asset/` / `supply_asset_family/`:** `0x01 || u128be(atoms)` (17 bytes).
- **`count_live_entries` / `count_active_validators` / `count_owned_objects_global` / `count_escrows_open` / `count_owned_by_owner/` / `count_trustlines/`:** `0x01 || u64be(count)` (9 bytes; deletable counters require `count >= 1`).
- **`history_ordered`:** `0x01 || u64be(height) || u64be(count) || H384(accumulator)` (65 bytes).

### 3.3 Hash preimages and domain tags

`H(x)` is raw SHA3-384 (48 bytes; see Section 4 for open item O2). Control bytes `0x00..=0x0e` are disjoint from registered printable-ASCII (`>= 0x20`) domains passed to `crypto_provider::hash_bytes` (`crates/crypto_provider/src/lib.rs:250-256`, which prepends `domain || 0x00` without enforcing printable ASCII). Tags `0x05`, `0x06`, and `0x09..=0x0d` agree byte-for-byte with [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md#32-hash-tags-and-preimages-owned-or-shared-by-this-specification).

```text
empty           = 48 zero bytes (0x00 * 48)
key_hash        = H(0x03 || K)                                                        # variable length
value_hash      = H(0x02 || V)                                                        # variable length
leaf            = H(0x00 || key_hash || value_hash)                                   # 97 bytes
inner           = H(0x01 || left || right)                                            # 97 bytes
state_root      = H(0x04 || "postfiat.state.sbk1" || u16be(len(chain_id)) || chain_id
                         || H384(genesis_hash) || u32be(protocol_version) || H384(tree_root))
roster_digest   = H(0x05 || "postfiat.roster.v1" || u32be(member_count) || u32be(quorum)
                         || for i in 0..member_count: utf8(id[i]) || utf8(algo[i]) || bytes(pubkey_raw[i]))
batch_id        = H(0x06 || "postfiat.batch-id.v1" || u64be(height) || H384(parent_block_id)
                         || utf8(batch_kind) || H384(payload_hash))
genesis_hash    = H(0x07 || "postfiat.genesis.v1" || utf8(chain_id) || u32be(protocol_version)
                         || u128be(native_supply_atoms) || u64be(late_vote_window_ms)
                         || u32be(address_len_bytes) || bytes(allowed_schemes_canonical)
                         || H384(genesis_tree_root))
history_seed    = H(0x08 || "postfiat.history-seed.v1" || utf8(chain_id)
                         || H384(genesis_hash) || u32be(protocol_version))
history_step    = H(0x08 || "postfiat.history-step.v1" || u64be(height)
                         || H384(prev_accumulator) || H384(batch_id))
owned_owner_id  = H(0x0e || "postfiat.owned-owner-id.v1" || utf8(scheme_id) || bytes(owner_pubkey_raw))
owned_output_id = first 32 bytes of H(0x0e || "postfiat.owned-output.v2" || H384(lock_id_raw) || u32be(output_index))
```

- Literal ASCII tags carry no NUL terminator.
- Bit `d` (`0 <= d < 384`) of `key_hash` is `(key_hash[d / 8] >> (7 - (d % 8))) & 1`.
- `payload_hash` (`0x09`), `receipts_root` (`0x0a`), `state_changes_root` / `effects_root` (`0x0b`), `genesis_parent_id` / `time_and_late_votes_root` / `block_id` (`0x0c`), and `proposal_id` / `qc_id` / `tc_id` (`0x0d`) are defined in [block-and-vote-format-v1.md §3.2](block-and-vote-format-v1.md#32-hash-tags-and-preimages-owned-or-shared-by-this-specification).

### 3.4 Local storage formats (validator-local, outside `tree_root`)

Consensus wire containers (`PFBLK1`, `PFBLK1_CORE`, `PFQC1`) are specified in [block-and-vote-format-v1.md BV7](block-and-vote-format-v1.md#bv7-bounded-transport-framing-live-round-messages-and-lock-preserving-multi-frame-evidence-choice-6). Local persistence uses four formats:

- **Local sealed value envelope (`sealed_val`):** `0x01 || 48-byte HMAC-SHA3-384 || raw V` (49-byte overhead), computing RFC 2104 HMAC-SHA3-384 (`crates/storage/src/integrity.rs:115-145`) with `VALUE_MAC_DOMAIN = b"postfiat.transactional-store.value.v1"` over `u16be(len("state_v1")) || "state_v1" || u32be(len(K)) || K || u64be(len(V)) || V` (matching `crates/storage/src/transactional.rs:4304-4370`, using new table name `"state_v1"` instead of `main`'s `"current_state_v1"`).
- **Local journal commit record (`PFWAL1`, R12, one append + one foreground `fsync` per block):**
  ```text
  u64be(total_record_bytes) || "PFWAL1\0\x01"
  || u64be(height) || H384(parent_block_id) || H384(block_id)
  || u64be(prev_checkpoint_height) || H384(prev_checkpoint_state_root)
  || opt(H384(new_tree_root)) || opt(H384(new_state_root))
  || bytes(pfblk1_bundle)
  || u32be(receipt_count) || receipt_count * bytes(canonical_receipt)
  || u32be(change_count) || change_count * bytes(canonical_state_change)
  || u32be(op_count)
  || op_count * (u8(op_kind: 1=Put, 2=Delete) || u32be(len(K)) || K || [if Put: u32be(len(sealed_val)) || sealed_val])
  || sha256(all preceding bytes of this record)
  ```
- **Local packed checkpoint (`checkpoint-<C>.pack` + `checkpoint-<C>.manifest` + `lineage.pack` + `CURRENT`, R13):**
  - `checkpoint-<C>.pack`: live rows at certified checkpoint `C` sorted strictly ascending by `key_hash`, each framed as `u32be(len(K)) || K || u32be(len(sealed_val)) || sealed_val`.
  - `checkpoint-<C>.manifest`: `"PFCHK1\0\x01"`, `height = C`, `committee_epoch`, `tree_root`, `state_root`, `block_id`, `entry_count`, `pack_bytes`, `sha256(pack_file)`, `sha256(lineage_pack)`, `CanonicalBlockHeaderV1`, `CanonicalConsensusV2CommitV1`, and trailing `sha256`.
  - `lineage.pack`: genesis-anchored epoch-transition commits + `state_changes_root` Merkle openings for `roster_epoch/` and `validator_roster_*` from `genesis_hash` through `e_C` (R13).
  - `CURRENT`: names the active manifest and its SHA-256 via atomic temp write + `fsync` + rename + directory `fsync`.

### 3.5 Reproducible test vectors

Vectors A–E below are reproduced identically with Python's standard library and cross-checked byte-for-byte against [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format) (364-byte fence leaf) and [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md#41-deterministic-python-verified-encoding-and-digest-vectors):
- **A & B:** Byte-level tree fold of a 23-byte `account/` row alone (**A**) and folded beside the 364-byte `fastpay_fence/` fixture (**B**, shared first nibble `[0, 0, 0, 1]`, diverging at bit `4`; encoding examples only — populated FastPay states also carry `fastpay_spent/` and `fastpay_count`).
- **C:** Canonical `roster_digest` (`committee_root`) for 4 `ML-DSA-87` validators (`v0..v3`, `q = 3`, canonical uppercase `"ML-DSA-87"` and exact `2,592`-byte public keys).
- **D:** **Complete, valid 30-entry genesis (`h = 0`)** for `pftl-test-1` (`native_supply = 1,000,000`, two accounts derived via [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented) rule R14 with balances `700,000 + 300,000 = 1,000,000`, 4 `validator/` rows, `validator_roster_meta/` + 4 `validator_roster_member/`, `roster_epoch/1`, `active_roster_epoch = 1`, `governance_nonce = 0`, `count_active_validators = 4`, 13 `governance_param/` rows, and `count_live_entries = 30`; `history_ordered` absent).
- **E:** **Complete, valid funded Block 1 on top of Vector D** executing 1 accepted `transparent_transfer` (`1,000` + `30` fee) and 1 `FailedFeeClaimed` (`tec_insufficient_funds`, `30` fee) with `block_time_ms = 1,796,482,800,000` (2026-12-05T15:00:00Z), creating `recent_block[1]` and `history_ordered`, updating `count_live_entries = 32` (`6` net changed entries), and yielding both the launch `N = 1` `block_id` (`state_root = Some`) and the `N = 4` codec-compatibility test fixture `block_id` (`state_root = None`). Real FIPS 204 ML-DSA-87 signature vectors are **not built** and specified in [block-and-vote-format-v1.md §4.2](block-and-vote-format-v1.md#42-signed-ml-dsa-87-vectors-not-built).

```text
Vector A bare    b464528a0695726b115594055ca6e0625e19206256cd98d4f6db1e8755dd3fc2b316d5abab51d73f35b18779d2108d34
Vector A wrapped 4cbe24cbbbe37960d5be5bdca9e8b6832cdd4caa58cc61ec3dc0d903249708b5f7ed62704f8cb8a4e4ea9f27a64332f2
Vector B bare    1b2b8afd9015af273d352a4aed56cbb64a09e482a74fde4b6ecde93443d17edcee6cda749100f2f34c76ac84c08b806f
Vector B wrapped 5a284b890c560cb57eccefbacfdbd7aa7587da144864ec5820f50c3209586a2991ff9763e10bab81ea8089c0cc548565
Vector C roster  c2af9eff074aba8e4488b3e431a38fd58529fa5c91f851fb98b79fedda2ca297c89388c884736a06a6ff6adf4c59ff22
Vector D tree    480360db91d0a4e762e8ee4ae54ee6b2a4c96c833dae73ccc63d82695a2d9abb9b778110bb8631e03634abb91b419eee
Vector D genesis 4be048c66157e91190596517bc2900d4b20a3edbaab090ec65b17de5265929c479e67712e24c0bcfa16fdf6ec5b76d58
Vector D state   3c1b3e434970ea4121153ca4a13e2aacdc1761e34d1f0951940bebad128840d4e47c0d27dfb5227a7fe5fcf8ad1d89a1
Vector E batch1  d4b5048c7319766d5963b0cc97310862ca07739fa82407755243ce5d3853f4e4c35796484cadd8ee1b05068b58818e5e
Vector E hist1   7119487deecf886414f56d6ead81d60e7154fcf6b4a7d38cc7f2306f209ba82c2efb294d320d8c5a0f554a131a7a6b69
Vector E tree1   c999358cc14e154b0285a7e0da96a833a4ef77a03ff90636cf61ee3f00eba9c5edbde8b963162404d21388de06f65780
Vector E state1  5bd4a481f917156e1b3126c233128277cdefbeacc5c9c127f1b5fe97658e58163ad52c05b0ce64424bf796ba5acecf1f
Vector E blkid1  8b03ee6a8a2f3d171dbf8d79d355952b837692ab06d80788acd319d729ed952feb9a7b28eb8008e9990c3bd6a2d55fac
Vector E blkidN4 3549212ddeb3b8f91934ca37df7d3c713b01fa4ac0d11fa114e1897bccf05c0dea1a0c50d22aff299238ee85ce642175
```

```python
from hashlib import sha3_384

EMPTY = b"\x00" * 48
def H(tag, data): return sha3_384(bytes([tag]) + data).digest()
def u8(n): return n.to_bytes(1, "big")
def u16(n): return n.to_bytes(2, "big")
def u32(n): return n.to_bytes(4, "big")
def u64(n): return n.to_bytes(8, "big")
def u128(n): return n.to_bytes(16, "big")
def b32(b): return u32(len(b)) + b
def utf8(s): return b32(s.encode("utf-8"))
def b64(s): raw = s.encode("utf-8"); return u64(len(raw)) + raw
def opt(x): return b"\x00" if x is None else b"\x01" + x
def bit(h, d): return (h[d // 8] >> (7 - (d % 8))) & 1
def vh(v): return H(0x02, v)

def tree_root(items, d=0):
    if not items: return EMPTY
    if len(items) == 1:
        k, v = items[0]
        return H(0x00, H(0x03, k) + vh(v))
    s0 = [x for x in items if bit(H(0x03, x[0]), d) == 0]
    s1 = [x for x in items if bit(H(0x03, x[0]), d) == 1]
    return H(0x01, tree_root(s0, d + 1) + tree_root(s1, d + 1))

def merkle(tag, empty_lbl, leaf_lbl, node_lbl, items):
    if not items: return H(tag, empty_lbl)
    def rec(a, b):
        if b - a == 1: return H(tag, leaf_lbl + u32(a) + items[a])
        k = 1 << ((b - a - 1).bit_length() - 1)
        return H(tag, node_lbl + rec(a, a + k) + rec(a + k, b))
    return rec(0, len(items))

def wrap(cid, gen, ver, bare):
    c = cid.encode("utf-8")
    return H(0x04, b"postfiat.state.sbk1" + u16(len(c)) + c + gen + u32(ver) + bare)

def acct(bal, seq, flags=0, pk=None, fb=None):
    return b"\x01" + u64(bal) + u64(seq) + u32(flags) + opt(None if pk is None else utf8(pk[0]) + b32(pk[1])) + opt(fb)

k_acc, v_acc = b"account/" + b"\x05" * 32, acct(7, 0)
k_fp = b"fastpay_fence/" + b"\x11" * 48
v_fp = (b"postfiat.fastpay.version-fence.state.v1\0" + b64("postfiat-fastpay-version-fence-v1")
        + bytes([1, 2]) + u64(1) + b64("22" * 48) + b64("11" * 48)
        + u64(1) + b64("coin") + u64(7) + bytes([2]) + u64(100) + u64(1) + b64("coin") + u64(8))
bare_a, bare_b = tree_root([(k_acc, v_acc)]), tree_root([(k_acc, v_acc), (k_fp, v_fp)])

vals = [(f"v{i}", "ML-DSA-87", bytes([(i + 1 + j) % 256 for j in range(2592)])) for i in range(4)]
roster = H(0x05, b"postfiat.roster.v1" + u32(4) + u32(3) + b"".join(utf8(v) + utf8(a) + b32(p) for v, a, p in vals))

tx0_pk, pk_b = bytes([0xA1] * 2592), bytes([0xA2] * 2592)
addr_a = sha3_384(b"postfiat.address.v2\x00ML-DSA-87\x00" + tx0_pk).digest()[:32]
addr_b = sha3_384(b"postfiat.address.v2\x00ML-DSA-87\x00" + pk_b).digest()[:32]
roles = [(1, ["ML-DSA-87", "SLH-DSA-SHA2-256s"])] + [(r, ["ML-DSA-87"]) for r in range(2, 7)]
schemes = u32(6) + b"".join(u8(r) + u32(len(s)) + b"".join(utf8(x) for x in s) for r, s in roles)

g = {
    b"account/" + addr_a: acct(700_000, 0), b"account/" + addr_b: acct(300_000, 0),
    b"supply_native": b"\x01" + u128(1_000_000),
    b"validator_roster_meta/" + roster: b"\x01" + u32(4) + u32(3),
    b"roster_epoch/" + u64(1): b"\x01" + roster + u64(1) + opt(None),
    b"active_roster_epoch": b"\x01" + u64(1), b"governance_nonce": b"\x01" + u64(0),
    b"count_active_validators": b"\x01" + u64(4),
    b"governance_param/" + utf8("allowed_schemes"): b"\x01" + u8(2) + b32(schemes),
}
for idx, (v, a, p) in enumerate(vals):
    g[b"validator/" + utf8(v)] = b"\x01" + utf8(a) + b32(p) + u8(1) + u64(0)
    g[b"validator_roster_member/" + roster + u32(idx)] = b"\x01" + utf8(v) + utf8(a) + b32(p)
for k, v in [("checkpoint_cadence", 1), ("checkpoint_schedule_epoch", 0), ("late_vote_window_ms", 30_000),
             ("fastpay_max_validity_blocks", 10_000), ("fastpay_max_recovery_blocks", 10_000),
             ("fastpay_max_fences", 65_536), ("fastpay_max_reveals", 4_096), ("max_active_validators", 35),
             ("max_late_votes_per_block", 32), ("max_ordinary_row_bytes", 65_536),
             ("max_proposal_wire_bytes", 2_097_152), ("max_single_frame_bytes", 4_194_304)]:
    g[b"governance_param/" + utf8(k)] = b"\x01" + u8(1) + u64(v)
g[b"count_live_entries"] = b"\x01" + u64(len(g) + 1)

g_tree = tree_root(sorted(g.items()))
gen = H(0x07, b"postfiat.genesis.v1" + utf8("pftl-test-1") + u32(1) + u128(1_000_000) + u64(30_000) + u32(32) + b32(schemes) + g_tree)
g_state = wrap("pftl-test-1", gen, 1, g_tree)
parent0 = H(0x0c, b"postfiat.consensus.genesis-parent-id.v3" + utf8("pftl-test-1") + gen + u32(1))

def mk_tx(seq, amt, sig_b):
    uns = b"\x01" + u8(1) + utf8("pftl-test-1") + gen + u32(1) + utf8("ML-DSA-87") + addr_a + u64(seq) + u64(30) + addr_b + u64(amt)
    return H(0x09, b"postfiat.tx-id.v2" + b"\x01" + b32(uns) + utf8("ML-DSA-87") + b32(tx0_pk) + b32(bytes([sig_b] * 4627)) + opt(None))

tx0_id, tx1_id = mk_tx(1, 1_000, 0xB1), mk_tx(2, 999_999, 0xB2)
payload = H(0x09, b"postfiat.block-input.v1" + utf8("transparent") + u32(0) + u32(2) + tx0_id + tx1_id)
batch1 = H(0x06, b"postfiat.batch-id.v1" + u64(1) + parent0 + utf8("transparent") + payload)
hist0 = H(0x08, b"postfiat.history-seed.v1" + utf8("pftl-test-1") + gen + u32(1))
hist1 = H(0x08, b"postfiat.history-step.v1" + u64(1) + hist0 + batch1)

s1 = dict(g)
t1 = 1_796_482_800_000
time_root = H(0x0c, b"postfiat.clock.v3" + u64(t1) + u32(0))
s1[b"recent_block/" + u64(1)] = b"\x01" + u64(t1) + u64(1) + roster + opt(None)
a1, b1, sup1 = acct(698_970, 1, 0, ("ML-DSA-87", tx0_pk)), acct(301_000, 0), b"\x01" + u128(999_970)
eff0 = H(0x0a, b"postfiat.tx-effects.v1" + u32(3) + b"".join(
    u8(1) + b32(k) + opt(o) + opt(n) for k, o, n in sorted([
        (b"account/" + addr_a, vh(g[b"account/" + addr_a]), vh(a1)),
        (b"account/" + addr_b, vh(g[b"account/" + addr_b]), vh(b1)),
        (b"supply_native", vh(g[b"supply_native"]), vh(sup1))])))
rcpt0 = b"\x01" + u8(2) + tx0_id + u8(0) + utf8("ok") + u64(30) + u64(30) + u64(30) + u64(0) + u64(0) + eff0
a2, sup2 = acct(698_940, 2, 0, ("ML-DSA-87", tx0_pk)), b"\x01" + u128(999_940)
eff1 = H(0x0a, b"postfiat.tx-effects.v1" + u32(2) + b"".join(
    u8(1) + b32(k) + opt(o) + opt(n) for k, o, n in sorted([
        (b"account/" + addr_a, vh(a1), vh(a2)), (b"supply_native", vh(sup1), vh(sup2))])))
rcpt1 = b"\x01" + u8(2) + tx1_id + u8(1) + utf8("tec_insufficient_funds") + u64(30) + u64(30) + u64(30) + u64(0) + u64(0) + eff1
s1[b"account/" + addr_a], s1[b"account/" + addr_b], s1[b"supply_native"] = a2, b1, sup2
s1[b"history_ordered"] = b"\x01" + u64(1) + u64(1) + hist1
s1[b"count_live_entries"] = b"\x01" + u64(len(s1))

chgs = []
for k in sorted(set(g) | set(s1)):
    ov, nv = g.get(k), s1.get(k)
    if ov == nv: continue
    chgs.append(u8(1 if ov is None else 2 if nv is not None else 3) + b32(k) + opt(None if ov is None else vh(ov)) + opt(None if nv is None else vh(nv)))
rroot = merkle(0x0a, b"postfiat.receipt-empty.v1", b"postfiat.receipt-leaf.v1", b"postfiat.receipt-node.v1", [rcpt0, rcpt1])
croot = merkle(0x0b, b"postfiat.change-empty.v1", b"postfiat.change-leaf.v1", b"postfiat.change-node.v1", chgs)
eroot = H(0x0b, b"postfiat.block-effects.v1" + u32(2) + rroot + u32(len(chgs)) + croot + u128(60))
troot1 = tree_root(sorted(s1.items()))
sroot1 = wrap("pftl-test-1", gen, 1, troot1)
dom1 = b"\x01" + utf8("pftl-test-1") + gen + u32(1) + u64(1) + roster
def hdr(cad, sr):
    return (b"\x01" + u64(1) + parent0 + utf8("transparent") + batch1 + payload + u32(2) + rroot
            + u32(len(chgs)) + croot + eroot + u64(0) + u64(cad) + u64(0) + g_state + opt(sr) + time_root + b"\x00\x00\x00")
blkid1 = H(0x0c, b"postfiat.consensus.block-id.v3" + dom1 + hdr(1, sroot1))
blkid_n4 = H(0x0c, b"postfiat.consensus.block-id.v3" + dom1 + hdr(4, None))
for name, val in [("A bare", bare_a), ("A wrapped", wrap("pftl-test-1", EMPTY, 1, bare_a)),
                  ("B bare", bare_b), ("B wrapped", wrap("pftl-test-1", EMPTY, 1, bare_b)),
                  ("C roster", roster), ("D tree", g_tree), ("D genesis", gen), ("D state", g_state),
                  ("E batch1", batch1), ("E hist1", hist1), ("E tree1", troot1), ("E state1", sroot1),
                  ("E blkid1", blkid1), ("E blkidN4", blkid_n4)]:
    print(f"Vector {name:9s} {val.hex()}")
```

---

## 4. Fixed at genesis (both specifications)

Every rule below across this specification and [New-Chain Block Header, Vote, and Transport Format v1](block-and-vote-format-v1.md) cannot be changed after block 1 without a second chain reset. **Open items appear first because leaving any of them unclosed at genesis risks a second reset.**

| Status | Rule / parameter | Spec | Why fixed at genesis (and reset risk if open) |
|---|---|---|---|
| **OPEN (reset risk)** | **Choice 8: whole-state commitment cadence header format** (`opt(state_root)` + schedule fields launched at `N = 1` vs. mandatory `state_root` every block) | Both (R4, R5, BV1, BV8) | Launching with Option A's header makes switching to periodic checkpoints impossible without a header/block-ID break or reset; locking Option B's header at `N = 1` removes that risk. |
| **OPEN (reset risk)** | **Hash function `H`** (`SHA3-384` proposed vs. `SHA-384`, `signatures-multischeme-v1.md` O2) | Both (§3.3, BV1) | Enters every tree root, `state_root`, `genesis_hash`, `block_id`, `tx_id`, `qc_id`, and `committee_root`. Changing `H` after block 1 forces a second reset. |
| **OPEN (reset risk)** | **Address width `L`, SLH-DSA variant, and role allowlists** (`signatures-multischeme-v1.md` O1, O3, O10) | Both (R1, R6, BV2) | Fixed inside `account/<ADDR>`, `CanonicalSignedTxV1`, and `genesis_hash` (`allowed_schemes_canonical`). Changing `L` or genesis roles after block 1 forces a second reset. |
| **OPEN (reset risk)** | **Certificate cardinality & legacy `BlockCertificate`** (`consensus-compact-vote-v1.md` C2, plus C1 producer policy) | Block Format (BV9) | Dropping vs. retaining legacy `BlockCertificate` changes block wire bytes and verification from height 1; must be closed before genesis. |
| **OPEN (reset risk)** | **Choice 6: initial genesis profile limits & binary wire field widths** | Both (R11, BV4, BV7) | Limits are governable after genesis via `governance_param_update`, but initial genesis values enter `genesis_hash` and wire widths (`u16` `n <= 1,024`, `u32` lengths) are fixed in decoders from block 1. |
| **OPEN (reset risk)** | **Old-chain balance cutover bundle (`H_cut`, drainage/exclusion proof, address mapping, corrected supply)** | Ledger State (R6 §4) | Fixes the genesis allocation rows and `native_supply_atoms` hashed into `genesis_hash`; errors in supply or migration cannot be repaired without a second reset. |
| **Decided** | **Binary sparse Merkle tree shape (`T(S, 0)`) and domain tags `0x00..=0x0e`** | Both (R4, R5, §3.3) | Decided Choice 7 Option A; fixes tree folding and tag `0x04` state-root wrapper from block 1. |
| **Decided** | **Namespace registry, `/`-terminated prefix isolation, and `0x01` binary row codecs** | Ledger State (R1, R2, §3.1–3.2) | Fixes key encoding, zero-balance account/trustline retention, `TrustLine.reserve_paid`, escrow deletion, and `fastpay_*` alignment from block 1. |
| **Decided** | **Nonrecursive clean genesis (`G = 0`, plain balances + protocol rows only)** | Ledger State (R6) | Decided Choice 2 Option A; no old objects, fences, notes, or `history_ordered` at height 0. |
| **Decided** | **In-block FastPay settlement, V2-only recovery, `owned_output_id` v2, and `owned_owner_id` counter key** | Ledger State (R3, R10) | Decided Choice 1 Option A; no pre-anchor spending at launch; key-rotation-safe owned-object counters. |
| **Decided** | **Signed validator registry updates, `activation_height + 1` epoch model, and unified `committee_root` (`0x05`)** | Both (R15, BV3) | Decided Choice 4 Option A; immutable content-addressed members, separate `roster_epoch/`, and scheme-bound `committee_root` (closes C6 & R18). |
| **Decided** | **Parent-bound `batch_id` (`0x06`) and 1-row `history_ordered` (`0x08`)** | Both (R18, BV1) | Decided Choice 5 Option A; eliminates permanent `ordered_batch/`. |
| **Decided** | **Default `ML-DSA-87` & account `SLH-DSA`, `CompactVoteSet` (§4), and lossless `v3` header, `block_id`, QC/TC, and binary clock wire** | Block Format (BV1–BV6) | Founder 2026-12-02 + merged `CompactVoteSet` §4 + lossless empty-graph verification, `MergeSameBlock` from `h = 1`, binary clock/late votes, and pure-mode `v3` signing preimages (note: peer transport wrappers `PFFRM1`/`PFSYNC1` in BV7 are not consensus-hashed and upgrade via version byte without a reset). |
| **Decided** | **8-phase block order, per-tx rollback with `FailedFeeClaimed`, and block-end native supply audit** | Ledger State (R7, R9) | Fixes deterministic execution semantics and fee-burn accounting from block 1. |

---

## 5. Earlier finding -> what this spec says now

Each row maps a design or prototype defect from the earlier draft (pull request #520) and its three independent reviews to its **spec-level resolution** here. Nothing is built in the node yet; every row still requires code and passing proving tests.

| Earlier defect from draft #520 and its three reviews | What this spec (and `block-and-vote-format-v1.md`) says now (spec-level only; not built) |
|---|---|
| Block ID self-referenced `state_root`; `h - 64` eviction and clock/late-vote bounds were ambiguous (earlier R37) | **R16 & BV6:** 8-step clock order before execution, binary `time_and_late_votes_root`, compact `CanonicalLateVoteV1`, `recent_block[h - 1].block_id` backfill, in-block `h - 64` eviction, `block_id = None` on `recent_block[h]`, and wire reproposal clock fields. |
| Checkpoint roster could diverge; `< h` vs. `<= h` and key rotation were ambiguous; roster rows lacked schema/lifecycle (earlier R30) | **R15 & BV3 (decided Choice 4 A):** signed `validator_registry_update` only with `governance_nonce`, uniform `activation_height + 1` including `ROTATE_KEY`, immutable content-addressed `validator_roster_*` + separate `roster_epoch/` (safe under `A -> B -> A`), scheme-bound `committee_root`, and active-epoch `FastPayFenceStatusV3` when old signers leave. |
| Pre-anchor deferral + rollback broke safety; dual signer/FastPay locks; departing-signer handoff deadlock (earlier R29, R38, R39) | **R3 (decided Choice 1 A):** pre-anchor spending disabled across all signing/RPC paths and clients; the earlier pre-block FastPay appendix is removed from launch rules. Any future early-spend design requires a separate protocol review. |
| Unnumbered admission caps, 2,048-input writes, and frame stranding (earlier R31, R19) | **R11 & BV7 (`Choice 6`):** layout-independent sequential charging (`C_compulsory` exempt with provable bound + disjoint `B_exit` + `B_ord`/`B_fp` metering reads, writes, bytes, sig units, wire, and binary path nodes), post-block capacity checks, and lock-preserving `PFQC1` + `PFBLK1_CORE` multi-frame evidence; numeric caps moved to Choice 6 profile. |
| Certified replay merged local QC files and omitted block payloads/proposal fields (earlier R27) | **R17 & BV4–BV7:** Lossless binary `PFBLK1` / `PFBLK1_CORE` + `PFQC1` codecs embedding full proposal, `CompactVoteSet` QCs, per-vote `vote_high_qcs`, and `prior_qcs`, verified strictly from empty `ConsensusV2QcGraph::default()`. |
| Stripping certificates broke V2 recovery; V1/V2 conflicted (earlier R20) | **R3:** exact applicability table for `fastpay-storage-performance-v1.md`; `fastpay_certificate/` and tag-`0x01` `fastpay_reveal/` remain committed; V2-only recovery from genesis. |
| Height-0 entries embedded `genesis_hash` (earlier R25) | **R6:** nonrecursive `genesis_hash` (`0x07`) computed after `genesis_tree_root`; no-identity-field rule scoped strictly to height-0 entries so post-genesis `E` retains domain bytes; `history_ordered` absent at 0. |
| Native supply allowed re-minting burned fees and omitted family/NAV caps (earlier R11) | **R9:** per-tx enforcement of issued/family/NAV caps + block-end checked `u128` native burn equality across all receipts (including `FailedFeeClaimed`), counting each burn strictly once. |
| Permanent `ordered_batch` table grew linearly (earlier D7) | **R18 (decided Choice 5 A):** parent-bound `batch_id` (`0x06`) and 1-row `history_ordered` (`0x08`); `ordered_batch/` dropped. |
| Old-chain import omitted custody lanes and height/proof translation (earlier R7, R26, R40, R41) | **R6 (decided Choice 2 A):** clean genesis (`G = 0`) + mandatory 6-part old-chain balance cutover gate (`H_cut`, closure, settlement/exclusion register, address migration, supply check, pinned digest). |
| Snapshot manifest trusted unauthenticated counts and lacked roster proofs (earlier R24) | **R13, R14, Section 7 (decided Choice 7 A):** network snapshots deferred; local compaction cuts occur strictly at certified checkpoint heights `C` authenticated from `genesis_hash` via `lineage.pack` epoch-transition Merkle openings and `QC_C`. |
| Unpriced growth and crafted long prefixes (earlier R1, R22) | **R11 & Section 7 item 8:** layout-independent `binary_path_nodes` meter caps crafted-prefix work; pre-mainnet signed fee/reserve schedule mandatory before public mainnet value launch. |
| Composite keys, zero retention, missing fields (`TrustLine.reserve_paid`), and counter mapping (earlier R6, R8, R33) | **R1, R2, R10, Section 3:** exact active v1 schemas (including `TrustLine.reserve_paid` and `reserved_escrow_balance`, complete `AssetDefinition` and `Escrow`, non-overlapping counter singletons/collections, `owned_owner_id` key-rotation-safe counters), and complete funded genesis + Block 1 Vectors D–E. |
| Multi-process `redb` leasing, `.len()` scans, whole-state vote guard/sidecars (earlier R2, R3, R21, R32, R34, R44) | **R7, R8, R10, R19, Section 6.2:** single-writer daemon, closed counter singletons/collections, full activated-path whole-state removal + negative-control growth gate, and transient-lag vs. lost-guard R19 distinction. |
| `redb` missed 250 ms, `child.version` ABA bug, compaction omission, and silent rollback (earlier R36, R42) | **R8, R12, R13, R14, Section 6:** resident index + parallel reads + 1-record `PFWAL1`, per-bucket sorted-union `compaction_cut_map`, `PinTable` leases, fail-closed recovery against `highest_acknowledged_height`, quiet NVMe baseline, and 5-gate acceptance test. |

---

## 6. Acceptance test and current prototype evidence

### 6.1 Quiet dedicated-machine measurements and historical comparison

**Quiet dedicated-machine storage baseline (`d9341af3c`).** Measured on a quiet rented AMD Ryzen 5950X (16 physical cores / 32 threads, 125.68 GiB RAM, 120.65 GiB cgroup limit) with one local 4 TB WD Black SN850X consumer NVMe (XFS beneath Docker overlay). Timed runs pinned 4 logical CPUs on 2 physical cores, 4 compute workers, and 16 blocking readers. The timer ran from key lookup through journal `fsync` with the index resident. Cold runs issued `POSIX_FADV_DONTNEED` on the clean packed checkpoint before each block and confirmed physical OS reads (`0` OS read bytes on warm controls).

| Initial entries | Requested changes | Cold blocks | Median / p95 / worst, ms | Median OS read bytes | Median state journal bytes |
|---:|---:|---:|---|---:|---:|
| 1,000,000 | 1,000 | 30 | 22.95 / 27.76 / 31.86 | 4,048,896 | 1,544,046 |
| 11,000,000 | 1,000 | 30 | 31.03 / 38.76 / 99.44 | 4,319,232 | 1,544,046 |
| 21,000,000 | 1,000 | 30 | 37.90 / 54.21 / 91.54 | 4,302,848 | 1,544,046 |
| 21,000,000 | 4,100 distinct | 30 | 208.72 / 226.89 / 235.045 | 17,496,064 | 6,328,666 |
| 21,000,000 | 10,000 distinct | 1 | 407.54 observed | 42,758,144 | 15,436,876 |

- All 180 SHA3-384 `1,000`-change samples across 1M/11M/21M and both cache conditions finished under 250 ms; `99.44 ms` was the worst. At 21M the warm median was `45.22 ms` and cold median process RSS was `2.19 GiB` (`2.24 GiB` warm; `0.24 GiB` at 1M, `1.21 GiB` at 11M).
- The single cold `4,100`-distinct pilot took `206.52 ms` (`139.88 ms` warm); the table reports the separate 30-block cold confirmation (`208.72 / 226.89 / 235.045 ms`, leaving `14.955 ms` in the worst block). All 360 synchronous append probes coincided with device NVMe flushes (`16 KiB` append + `fsync`: `0.477 ms` median; `1.5 MB`: `1.352 ms`; `7.0 MB`: `4.370 ms`).
- **Plain limits of the quiet baseline:** The synthetic base used 2,000-byte accounts and 840-byte fences (not real signed transactions, certificates, deletes, or full `PFBLK1` bundles). The consumer WD Black SN850X product sheet gives no datacentre full power-loss protection guarantee; normal reopen and flush counters do not prove power-cut durability. Validator execution, signatures, voting, network finality, live compaction, constrained whole-node RAM, and sustained throughput remain unmeasured. The prototype's earlier `21,007,500`-entry reference check folded resident digests in memory (`tree.rs:589-605`); it did not decode packs, execute blocks, or verify wrapped certified roots.

**Historical shared-host comparison (`dba18ff95` and `50bfc614e`, superseded for quiet hardware timing).** Earlier runs on a shared 32-thread AMD EPYC host (4 logical CPUs pinned, shared ext4, 1-minute host load 8.67–20.61):

| Historical shared-host prototype configuration | Entries | Workload (30 blocks) | Median ms | p95 ms | Max ms | Notes |
|---|---:|---|---:|---:|---:|---|
| Resident index + parallel reads + 1-record WAL, **SHA3-384 binary, cold** | 21M | 1,000 changes (500 acct, 250 fence, 250 insert) | 96.73 | 126.63 | 135.35 | 30/30 `<= 250 ms`; 4,202 KiB median cold reads; 2.32 GB index / 2.21 GiB starting RSS; 20.88 GB synthetic pack |
| Same design, **SHA3-384 binary, warm** | 21M | 1,000 changes | 77.60 | 104.43 | 108.17 | 30/30 `<= 250 ms`; 0 KiB OS read |
| Optional account-pinning (+3.91 GB pinned, 5.85 GiB RSS) | 21M | 1,000 changes | 79.36 | 160.29 | 907.37 | 29/30 `<= 250 ms` (1 read outlier) |
| Cold sorted-bucket SHA-256 (comparison shape) | 21M | 1,000 changes | 93.33 | 115.59 | 689.94 | 29/30 `<= 250 ms` (1 read outlier) |
| Archived `redb` prototype (`50bfc614e`: warm / prune / cold) | 11M | 1,000 changes | 1,864.79 / 2,697.63 / 4,792.18 | 2,326.09–5,940.96 | 3,426.07–6,767.48 | 30/30 misses per 1,000-update group (`read_to_durable_ms` medians) |
| Cold `redb` rerun (`dba18ff95`) | 11M | 1,000 changes | 6,960.36 | 9,649.29 | 11,070.61 | Separate component medians: 2,966 ms path reads, 1,466 ms value reads, 1,898 ms `fdatasync` |
| Fjall / SQLite WAL projections (`dba18ff95`) | 11M | 1,000 changes | 2,586.14 / 3,891.45 | 3,609.26 / 6,880.22 | 4,589.00 / 8,506.58 | Projections from matched samples; lookup means 2,414.84 ms (Fjall) and 3,531.69 ms (SQLite) |

### 6.2 Five-gate acceptance test (cannot be passed by a cache) `[Choice 6, Choice 8]`

The baselines in Section 6.1 are measured storage references. Numerical pass tolerances for a future release are proposed under Choice 6 and MUST be fixed before running qualification. Every gate below must pass before launch:

1. **Storage comparison (engine cohort).** Repeat the 1M / 11M / 21M series with the same deterministic input and value-size distribution. Publish 30 cold and 30 warm 1,000-change blocks at each size, a 30-block 10-change small-block cohort, and distinct 4,100- and 10,000-change probes at 21M. Record requested, distinct, and actually changed keys, operations, exact bytes, per-block times, median, nearest-rank p95, and worst. (The original 500 account / 250 fence / 250 insert stream sampled existing keys with replacement: 994–1,000 distinct at 1M; the two cap probes used distinct keys.) Maintain a second, disjoint-key cohort for exact `k` changes including **real deletes, absent reads, and full-size certificates**. Label engine results strictly "storage through fsync on measured hardware"; no chain-validity limit or full-node pass follows from Gate 1 alone.
2. **Prove which values were cold.** Seed and reopen in a fresh OS process, rebuild and account for the resident index **first**, then evict the clean value files **after** that startup scan and **before** each timed cold block. Choose requested keys after setup from disjoint cold pages, include present keys, and prohibit serving old values from any helper or application cache. Independently calculate the minimum distinct cold pages required by the trace. Require actual reads of those values, verified against their committed old digests, matching OS/cgroup physical I/O counters on the test platform. Inconclusive eviction, missing counters, or **zero physical reads on a cold present-value cohort FAILS the run**. Preload the same values for a warm control and verify cold and warm roots, receipts (where applicable), and accepted/rejected inputs match identically.
3. **Test growth, not just a deadline.** Record logical row reads/bytes, keys visited, bucket entries scanned, hashes, and `PFWAL1` bytes alongside process/cgroup and device I/O, queued work, and foreground sync count. Require zero whole-map walks in the block path. For identical distinct logical operations and encodings, demand the expected logical byte counts and record lengths at every size (explicitly accounting for legitimate variable lengths). Predeclare numerical time and physical-read growth limits (an example qualification proposal for the matched cold engine cohort is `<= 2.0×` median time and `<= 1.25×` physical read bytes from 1M to 21M, versus the rental's `1.652×` and `1.063×`) and publish both intermediate comparisons (1M->11M and 11M->21M). Inject **two negative controls** into the actual block path — (a) one whole-value scan and (b) one whole-resident-index scan — and require the gate to **fail both controls**, including at 1M via work counts. Measure startup checkpoint scan time separately.
4. **Qualify the validator (legal protocol blocks and independent oracle).** Run on the selected Choice 6 CPU, enforced memory limit (including caches), disk allowance, roster, signature schemes, and transport profile; publish actual total/peak RSS, storage hardware, filesystem, flush behavior, CPU, and competing load. Use **only legal protocol blocks** of admitted operations (an engine-only 250-insert stream or fabricated 1,000-key ordinary block cannot pass Gate 4), reporting total, compulsory (`C_compulsory`), exit (`B_exit`), ordinary (`B_ord`), and FastPay (`B_fp`) writes, bytes, and signature counts separately, including at maximum admission. Exercise worst-case receipts, `FailedFeeClaimed` (`tec_*`) failures, roster rotations (`A -> B -> A`), late votes, input fan-out, view changes over `PFQC1` + `PFBLK1_CORE`, and **both `N = 1` and `N > 1` (e.g., `N = 4`) Choice 8 schedule transitions** through the identical launch decoder/verifier. Compare from equivalent genesis against an **independent reference execution oracle** at every height, requiring exact canonical sorted unique row-by-row equality, exact entry count, pack bytes, primary/derived index equality, rejection of surplus entries, and passing offline `verify-state` (R14) after reopen. Measure proposal/admission to observed durable certification (including network and writer queueing) on 6 validators, then repeat and publish at 16 validators and at the supported launch roster.
5. **Sustain and recover.** Publish offered vs. completed certified blocks, useful accepted workload, wall time, median/p95/p99/worst latency, misses, backlog, actual completed checkpoints, retained files, archive bytes, and disk high-water. If 4 blocks/s and a 20-minute soak are the selected target, actually finalize 4,800 consecutive blocks inside that interval and observe **at least two complete background compactions** at the production trigger (extending duration if needed to observe both cycles, and reporting separately whether the fixed-duration throughput target passed). Run with the production `PFWAL1` (including `PFBLK1` bundles and receipts), held RPC readers, and the selected maximum profile; verify exactly **1 foreground journal `fsync`** per accepted block counted separately from vote-guard, rotation, and compaction syncs. Exercise all R13 and R19 failure injections (delete/reinsert during compaction, concurrent overwrite, held readers, crash at every compaction publication boundary, unacknowledged complete vs. partial tail, corrupted complete acknowledged record, missing acknowledged tip, stale same-height guard, and healthy catch-up lag) against an independent acknowledged-tip and allocation oracle. Report power-cut durability evidence separately on actual target storage hardware.

---

## 7. Not in the first version

Everything below is deliberately deferred from v1 under decided Choices 1, 2, 4, 5, and 7. None requires changing the block-1 `tree_root` or `state_root` format; under Choice 8 Option B (`N = 1` at launch), per-block `payload_hash`, `receipts_root`, `state_changes_root`, and `effects_root` are committed at every height while `state_root` is committed at every due checkpoint (`N = 1` every block at launch, upgradable to `N > 1` without a reset).

| Deferred feature | Reason deferred from v1 | What v1 keeps compatible |
|---|---|---|
| **1. Multi-version history & old-node pruning** | Live-tip-only storage removes persisted tree pointers, `tree_stale_v0`, pruner contention, and `child.version` ABA corruption (decided Choice 7 A). | `tree_root` depends solely on live `(K, V)` entries (R4); versioned retention adds locally without changing commitments. |
| **2. Network snapshot sync** | Cuts peer snapshot framing and staged chunk import out of initial bring-up (decided Choice 7 A). **Operational limit:** replay-only sync (R17) from archival `blocks-*.pack` is practical only for low cumulative history; at sustained 4 blocks/s, one day is 345,600 blocks (`~533.62` decimal GB/day at 1,544,046 B/block state WAL alone, larger with full bundles). Network snapshots are required before long-lived high-throughput operation. | v1 commits `recent_block/`, permanent `roster_epoch/`, immutable `validator_roster_*`, and certified checkpoints `C`, so future v2 snapshots anchor strictly at a due checkpoint `C`, verify lineage/`QC_C`, independently rebuild `tree_root(C)`, and replay any certified suffix `C + 1..=tip` (never accepting an unverified manifest or an intermediate non-checkpoint image). |
| **3. Wallet / light-client state proof service** | Cuts proof RPCs, strict proof-envelope decoders, and SDK verification from launch (decided Choice 7 A). | v1 commits the final SHA3-384 binary sparse Merkle root (R4, R5) at due checkpoints and branch-capable `receipts_root` / `state_changes_root` at every height; note that under Choice 8 `N > 1`, an untouched-balance proof at intermediate height `h` requires a checkpoint opening at `C` plus certified intervening block evidence through `h` (never selling `C`'s opening alone as a tip proof). |
| **4. Zero-knowledge state-proof guests (SP1)** | No bridge or light client opens PFTL key-value state paths on day one (decided Choice 7 A). | Note that existing SP1 finality guests (`pfusdc-egress`, `pft-lane-export`, `pftl-uniswap-receipt`) still verify headers/QCs and emit 48-byte digests; they must be ported and repinned to `CanonicalBlockHeaderV1` and `CompactVoteSet` when bridge/NAV lanes activate (`block-and-vote-format-v1.md` BV10). Any change to `H` (`SHA3-384` vs. `SHA-384`) is fixed at genesis and cannot happen silently after block 1. |
| **5. Pre-anchor FastPay spendability** | Decided Choice 1 Option A: in-block FastPay settlement only in v1; avoids unanchored overlays, merged signer/FastPay locks, and rotation pauses. | v1 commits exact `fastpay_*` namespaces, V2-only recovery, `owned_output_id` v2, and `owned_owner_id` counters (R3, R10). Any future early-spend design requires a separate protocol specification and review. |
| **6. Old-chain object/lane migration** | Decided Choice 2 Option A: clean genesis (`G = 0`) imports plain account balances only after passing R6's 6-part cutover gate. | Eliminates old-height translation, retired-key imported proofs, and six omitted custody imports. |
| **7. DEX offer book & secondary lanes** (NFTs, bridges, NAV routes, Orchard, PQ private) | Minimal v1 genesis enables only namespaces with frozen Section 3.2 binary codecs; disabled lanes reject identically with `lane_disabled` (R1). | Prefix registry reserves `nft*`, `bridge_*`, `nav_asset/`, `route*`, `orchard_*`, `offer*`, `shielded_reserve/`, and `private_fees_collected`; governed upgrades add their custody sums to R9 and enable optional header lane roots (`BV1`). The Orchard note-tree depth (`crates/privacy_orchard/src/verify.rs:55`) is independent of the global state tree and stays unchanged. |
| **8. Final public-mainnet fee/reserve schedule** | Launch limits and state-growth pricing remain under Choice 6 and real-node qualification. | Mandatory gate before public mainnet value launch: signed fee and reserve schedule establishing measured minimum state-exhaustion cost while keeping `C_compulsory` and `B_exit` open. |
| **9. Archived FastPay certificate retirement** | Retaining `fastpay_certificate/` in committed state lets validators serve late V2 recovery and `FastPayFenceStatusV3` locally without archive outages. | Future retirement requires a separate governed availability and deterministic witness rule; age alone never authorizes deleting committed evidence. |
