# New-Chain Block Header, Vote, and Transport Format v1

1. On the new chain, validators sign one versioned binary block header (`CanonicalBlockHeaderV1`) and compute one `block_id` (`postfiat.consensus.block-id.v3`) over every committed root. This closes today's split where receipts and ordered FastPay inputs sit outside the Consensus v2 block ID.
2. Every block binds its complete ordered input (`batch_kind`, ordered FastPay inputs, and ordered transactions), branch-capable binary Merkle trees for receipts (`receipts_root`) and state diffs (`state_changes_root`), a summary `effects_root`, the binary clock root, and active lane roots.
3. The header supports both per-block whole-state roots (`N = 1` at launch) and governed periodic checkpoints (`N > 1` later, open Choice 8) via schedule fields, a previous checkpoint reference, and an optional `state_root` required strictly on due heights and forbidden otherwise.
4. Proposals and certificates reuse the exact `CompactVoteSet` binary layout from [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md) (54-byte header plus `5 + S` bytes per vote, no repeated public keys, strictly ascending committee positions, scheme tags `0x01`–`0x04`).
5. One unified `committee_root` (`roster_digest`, tag `0x05`) hashes member count, quorum, and every sorted validator's ID, scheme identifier, and raw public key. This closes open item C6 of the compact-vote spec and rule R18 of the multi-scheme signatures spec.
6. Every consensus message — pre-commit proposals (`PFPROP1`), standalone votes (`PFVOTE1`, `PFTMOV1`), prior-QC frames (`PFQC1`), and committed bundles (`PFBLK1`, `PFBLK1_CORE`) — has a lossless, length-bounded binary codec inside one authenticated `PFFRM1` transport frame. A history-free node verifies view-0 and view-change commits from an empty `ConsensusV2QcGraph::default()` identically to a warm node.
7. Locked reproposals carry `(block_time_ms, late_votes)` and block inputs on the wire and check them against `valid_qc.block.time_and_late_votes_root` instead of reading local validator disk.
8. Under the standard BFT fault model (`n >= 4`, `f = floor((n - 1) / 3)`, `q = n - f`, at most `f` Byzantine validators, partial synchrony after GST), bounded `PFQC1` frames deliver every referenced Prepare `prior_qc` with availability verified before signing so no legal lock can strand at the single-frame cap; all numeric caps come from the active Choice 6 profile.
9. Changing `block_id`, signing preimages, and header layouts breaks compatibility with existing Consensus v2 verifiers, SP1 finality guests, and Solidity/Solana bridge contracts; keeping a 48-byte digest width does not preserve compatibility, and every consumer must be versioned and repinned for the new chain.
10. Nothing in this specification is built in the validator node yet (`CompactVoteSet` encode/decode types exist in `crates/types/src/compact_vote.rs` only). Section 4 verifies deterministic byte-level encodings, Merkle roots, and IDs in Python; FIPS 204 ML-DSA-87 signed vectors are marked not built with their exact required fields.

**Status:** Proposed consensus wire and block-format specification for the new chain (`G = 0`). Nothing is built in the validator node (`CompactVoteSet` encode/decode types exist in `crates/types/src/compact_vote.rs` only, uncalled by the node).
**Code baseline:** [`public/main` at `cd480946c`](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210).
**Component:** `consensus` (`superstructure/consensus/component.toml`, `[[docs]]` entry).
**Related specifications:**
- [Ledger state by key v1](ledger-state-by-key-v1.md) — committed key-value namespaces, binary sparse Merkle tree, execution phases, epoch/roster storage, and local `PFWAL1` / checkpoint formats; depends on this specification by exact field reference.
- [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md) — `CompactVoteSet` byte layout (Section 4), reused byte-for-byte here.
- [Multi-Scheme Signatures v1](signatures-multischeme-v1.md) — canonical scheme IDs (`ML-DSA-87`, `SLH-DSA-*`), key/signature lengths, pure-mode contexts, and R10–R21.
- [FastPay storage performance v1](fastpay-storage-performance-v1.md) — canonical FastPay certificate envelope `E` and 10 committed `fastpay_*` namespaces.
- [Validator Set Size v1](validator-set-size-v1.md) — measured validator-count scaling profiles (referenced as Choice 6 candidates, not hard-coded here).

---

## 1. Scope, baseline gaps, and limits stated first

### 1.1 Limits stated first

- **Design only; not built.** No validator writes, signs, sends, or verifies `CanonicalBlockHeaderV1`, `PFBLK1`, `PFBLK1_CORE`, or `PFQC1` yet.
- **No backward compatibility with the frozen chain.** On 5 December 2026 the founder decided to freeze the present chain and replace it from a clean genesis ("the goal is not resetting it twice"). Keeping 48-byte digests does **not** retain compatibility with existing `postfiat.consensus.block-id.*` verifiers, SP1 guests (`programs/pfusdc-egress`, `programs/pft-lane-export`, `programs/pftl-uniswap-receipt`), or Solidity/Solana contracts; every consumer in Section 2.10 must be versioned and repinned at launch.
- **Signed ML-DSA-87 vectors and full binary frame fixtures are not built.** Section 4 verifies `CompactVoteSet` §4.5, `committee_root`, `tx_id`, `payload_hash`, `batch_id`, `time_and_late_votes_root`, `receipts_root`, `effects_root`, `block_id`, `proposal_id`, `qc_id`, `tc_id`, and 1-bit tamper checks with standard-library Python. Real FIPS 204 ML-DSA-87 signatures and full `PFBLK1` / `PFBLK1_CORE` / `PFQC1` / `PFFRM1` round-trip fixtures require the wired Rust signer/verifier and are listed in Section 4.2 as `not built` with their exact required fields.
- **Profile limits remain open under Choice 6.** Validator count `n_max`, kept-vote cap `k_max`, `MAX_PROPOSAL_WIRE_BYTES`, `MAX_SINGLE_FRAME_BYTES`, and `MAX_LATE_VOTES_PER_BLOCK` are read from the signed genesis or active protocol profile ([Ledger state by key v1](ledger-state-by-key-v1.md#12-choices-for-the-founder-open), Choice 6). Numbers in Section 3.5 are computed worst-case sizes for candidate profiles, not hard-coded rules.
- **Whole-state cadence remains open under Choice 8.** This specification defines the launch header format so `N = 1` at genesis can later be raised to `N > 1` by governance without a second reset. Whether the chain commits to Option B (governed cadence starting at `N = 1`, manager's recommendation) or Option A (permanent per-block root) is Choice 8 in [Ledger state by key v1](ledger-state-by-key-v1.md#12-choices-for-the-founder-open).

### 1.2 What `public/main` (`cd480946c`) does today vs. this specification

| Area | `public/main` (`cd480946c`) | New-chain v1 (this specification) |
|---|---|---|
| Block ID domain and fields | `ordering_fast/src/consensus_v2.rs:24-31, 276-365`: selects among five domains (`block-id.v2` through `block-id.block-clock.v1`), hashes canonical string fields, omits receipts and FastPay inputs, requires `state_root` every block. | **BV1–BV2:** One binary versioned header (`header_version = 0x01`) and one domain (`postfiat.consensus.block-id.v3`) covering `payload_hash` (with FastPay inputs + txs), `receipts_root`, `state_changes_root`, `effects_root`, checkpoint schedule/anchor, `opt(state_root)`, binary `time_and_late_votes_root`, and lane roots. |
| Receipts and FastPay input binding | `types/src/core_chain.rs:936-941`, `node/src/consensus_artifacts.rs:1415-1450`: `receipt_ids` and `fastpay_pre_state_effects` are signed only by the separate legacy `BlockCertificate`, never by `ConsensusV2Commit`. | **BV2:** `payload_hash` binds `batch_kind`, sorted FastPay inputs, and ordered transactions; `receipts_root` and `effects_root` bind every receipt inside `block_id`, directly certified by `prepare_qc` and `precommit_qc`. |
| Committee root & scheme | `ordering_fast/src/consensus_v2.rs:64-95, 1283-1323`: `ConsensusV2ValidatorSet` hashes names and keys only (no scheme, open item C6) and dispatches ML-DSA-65 only. | **BV3:** Unified `committee_root` (`roster_digest`, tag `0x05`) covers `member_count`, `quorum`, and sorted `(validator_id, algorithm_id, pubkey_raw)` and dispatches via scheme-taking `verify` (`ML-DSA-87` default). |
| Votes, QCs, TCs, and replay graph | `types/src/consensus_v2_types.rs:37-166`, `node/src/consensus_v2_finality.rs:355-411`: JSON with hex keys/signatures; `verify_consensus_v2_commit_for_block` loads local QC graph files (`read_consensus_v2_qc_graph_for_proposal`). | **BV4–BV5:** Lossless raw-binary codecs embedding `CompactVoteSet` (Section 4 of `consensus-compact-vote-v1.md`) and per-vote `vote_high_qcs`; verification MUST use empty `ConsensusV2QcGraph::default()`. |
| Clock root & reproposal | `types/src/block_clock_types.rs:53-80, 136-144`, `node/src/block_clock.rs:316-333, 784-796`: hashes JSON, uses ML-DSA-65, and loads locked clock fields from local disk (`remembered_block_clock_fields`). | **BV6:** Canonical binary `time_and_late_votes_root` and compact binary `CanonicalLateVoteV1` (closing C4); locked reproposals carry `(block_time_ms, late_votes)` on the wire and check against `valid_qc.block.time_and_late_votes_root`. |
| Transport frame & `prior_qcs` | `node/src/lib.rs:317`: `MAX_NODE_TRANSPORT_FRAME_BYTES = 4 MiB`; `consensus_v2.rs:1081` allows up to `n` `prior_qcs` in one commit; JSON lines can exceed 4 MiB at large `n` or view changes. | **BV7:** Complete outer-frame accounting; single-frame `PFBLK1_CORE` + content-addressed multi-frame `PFQC1` prior-QC transfer with availability before signing so no legal lock can ever strand. |

---

## 2. Numbered consensus wire rules

Every rule applies from height `h = 1` on the new chain (`G = 0`). Exact byte encodings live in [Section 3](#3-exact-binary-wire-layouts-and-hash-preimages-normative).

### BV1. Versioned block header and `block_id` `[Choice 8]`
- **Status:** Not built. Replaces five-domain string `block_id` at `crates/ordering_fast/src/consensus_v2.rs:24-31, 276-365`.
- **Rule:**
  1. Every block `h >= 1` carries one `CanonicalBlockHeaderV1` (`header_version = 0x01`) containing:
     - `height` (`u64 >= 1`), `parent_block_id` (`H384`: `genesis_parent_id` at `h == 1`, else committed parent's `block_id`), `batch_kind` (`utf8`, in active v1 set), `batch_id` (`H384`, tag `0x06`, [Ledger state by key v1](ledger-state-by-key-v1.md#r18-parent-bound-batch-identity)), and `payload_hash` (`H384`, tag `0x09`, BV2).
     - `receipt_count` (`u32`), `receipts_root` (`H384`, tag `0x0a`), `changed_entry_count` (`u32`), `state_changes_root` (`H384`, tag `0x0b`), and `effects_root` (`H384`, tag `0x0b`).
     - Whole-state checkpoint fields (BV8): `checkpoint_schedule_epoch` (`u64`), `checkpoint_cadence` (`u64 >= 1`), `prev_checkpoint_height` (`u64`), `prev_checkpoint_state_root` (`H384`), and `state_root` (`opt(H384)`).
     - Clock and optional lane roots: `time_and_late_votes_root` (`H384`, tag `0x0c`), `bridge_exit_root` (`opt(H384)`), `pftl_uniswap_receipt_root` (`opt(H384)`), and `external_lane_export_root` (`opt(H384)`). All three optional lane roots MUST be `None` at v1 genesis while those lanes are disabled; when activated later, `bridge_exit_root` and `external_lane_export_root` are per-block and `pftl_uniswap_receipt_root` is cumulative across active route receipts.
  2. Compute `block_id = H(0x0c || "postfiat.consensus.block-id.v3" || canonical_domain_bytes || canonical_block_header_bytes)`.
  3. `block_id` never enters its own preimage. Flipping any bit of `ConsensusV2Domain` or `CanonicalBlockHeaderV1` changes `block_id` and invalidates proposal and QC verification.
  4. Never place an effects hash or state-changes hash inside `state_root`. `state_root` holds strictly the tag-`0x04` domain-wrapped binary sparse Merkle root from [Ledger state by key v1](ledger-state-by-key-v1.md#r5-domain-wrapped-header-root-choice-8) when due, or `None` when not due.
- **Proving test:** Reproduce Vector E (`block_id` at `N = 1` and the `N = 4` codec fixture) in Section 4.1; flip 1 bit in each of the 20 header fields and 5 domain fields (25 fields total, Section 3.1) and confirm every flip changes `block_id` and fails header/QC verification.

### BV2. Complete ordered input, transaction, FastPay, receipt, and state-diff codecs
- **Status:** Not built. Replaces unbound JSON receipts (`crates/types/src/transactions_mempool_receipts.rs:6164-6193`) and transaction-only `payload_hash`.
- **Rule:**
  1. **Complete ordered input (`payload_hash`):** Bind `batch_kind`, ordered FastPay direct confirmations (`fastpay_effects`), and ordered transactions (`transactions`) in one digest:
     `payload_hash = H(0x09 || "postfiat.block-input.v1" || utf8(batch_kind) || u32be(fp_count) || fp_count * H384(fp_input_id) || u32be(tx_count) || tx_count * H384(tx_id))`.
     Empty lists encode with count `0` and zero digests (valid for empty heartbeat blocks with `batch_kind = "transparent"`).
  2. **Signed transaction codec (`CanonicalSignedTxV1`):**
     `0x01 || bytes(unsigned_tx_bytes) || utf8(algorithm_id) || bytes(pubkey_raw) || bytes(signature_raw) || opt(utf8(second_algorithm_id) || bytes(second_pubkey_raw) || bytes(second_signature_raw))`.
     - `unsigned_tx_bytes` begins with `0x01 || u8(tx_kind_tag) || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || utf8(signature_algorithm_id) || ADDR(sender) || u64be(sequence) || u64be(fee) || op_fields`, binding domain and scheme inside the signed text per [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented) (R5, R13).
     - `algorithm_id` MUST equal `signature_algorithm_id`, MUST be in the active `Account` role allowlist, and `pubkey_raw`/`signature_raw` MUST match the exact byte lengths of that scheme (`2,592`/`4,627` for `ML-DSA-87`; `64`/`29,792` for `SLH-DSA-*-256s`).
     - `second_auth` is `Some(...)` **only** for `account_rotate_key` (`tx_kind_tag = 5`, R20 of the signatures spec), signing the exact same `unsigned_tx_bytes` under the new key and scheme, and MUST be `None` for all other kinds.
     - Signatures use pure-mode FIPS 204/205 with context `b"postfiat-l1-v2/tx/v2"`. `tx_id = H(0x09 || "postfiat.tx-id.v2" || canonical_signed_tx_bytes)`.
     - Closed v1 `tx_kind_tag` table (all other tags rejected identically at admission, execution, and replay with `lane_disabled` or `unknown_tx_kind`): `1 = transparent_transfer`, `2 = payment_v2`, `3 = account_set`, `4 = account_register_fallback`, `5 = account_rotate_key`, `6 = asset_create`, `7 = trust_set`, `8 = issued_payment`, `9 = issued_payment_v2`, `10 = asset_burn`, `11 = asset_clawback`, `12 = escrow_create`, `13 = escrow_finish`, `14 = escrow_cancel`, `15 = owned_wrap`, `16 = owned_recovery_reveal`, `17 = owned_recovery_decide`, `18 = validator_registry_update` (`batch_kind = "governance"` only), `19 = governance_param_update` (`batch_kind = "governance"` only).
  3. **Ordered FastPay input codec (`CanonicalFastPayInputV1`):**
     `0x01 || u8(op_kind: 1=Transfer, 2=Unwrap) || H384(lock_id) || bytes(E)` where `E` is the canonical sorted-vote `FastPayCertificateV1::canonical_bytes()` envelope from [FastPay storage performance v1](fastpay-storage-performance-v1.md#commitment-format).
     - `fastpay_effects` in `proposal_payload` MUST be sorted strictly ascending by raw 48-byte `lock_id` (duplicates rejected).
     - `fp_input_id = H(0x09 || "postfiat.fp-input.v1" || canonical_fastpay_input_bytes)`.
     - Verify `lock_id` matches the order's derived lock ID, `op_kind` matches `E`, and votes/owner signature verify against `roster_epoch[committee_epoch]` before applying.
  4. **Receipt codec and branch-capable `receipts_root`:**
     One `CanonicalReceiptV1` is emitted per executed FastPay input (in ascending `lock_id` order) followed by one per batch transaction (in batch order), so `receipt_count == fp_count + tx_count`:
     `0x01 || u8(source_kind: 1=OrderedFastPay, 2=Transaction) || H384(input_id) || u8(status: 0=Accepted, 1=FailedFeeClaimed) || utf8(code) || u64be(fee_charged) || u64be(fee_burned) || u64be(minimum_fee) || u64be(account_reserve) || u64be(state_expansion_fee) || H384(effect_digest)`.
     - Valid blocks contain only `Accepted` (`code = "ok"`) and `FailedFeeClaimed` (`code` starts with `"tec_"` and `source_kind == 2`). Transactions failing authentication, schema, disabled-lane, sequence, minimum-fee, or fee-solvency checks invalidate the entire block.
     - In v1, `fee_burned == fee_charged` on every receipt (`100%` fee burn).
     - `effect_digest` commits that input's net key mutations sorted strictly ascending by raw key `K`:
       `H(0x0a || "postfiat.tx-effects.v1" || u32be(m) || m * (u8(op: 1=Put, 2=Delete) || bytes(K) || opt(H384(old_value_hash)) || opt(H384(new_value_hash))))`.
       For a `FailedFeeClaimed` receipt, `effect_digest` binds strictly the sender's `account/` mutation (fee debit + sequence increment) and the `supply_native` burn.
     - `receipts_root` is the RFC 6962 split-at-largest-power-of-two binary Merkle root (Section 3.4) over `[canonical_receipt[0], ..., canonical_receipt[n-1]]`, enabling `O(log n)` inclusion proofs for any single receipt without downloading the whole list.
  5. **Block state-changes tree (`state_changes_root`) and `effects_root`:**
     From parent state to post-block state (after Phase 7 canonicalization of all compulsory, FastPay, and transaction writes, excluding unchanged puts and absent deletes), list every mutated key `K` strictly ascending by raw bytes of `K`:
     `CanonicalStateChangeV1 = u8(kind: 1=Insert, 2=Update, 3=Delete) || bytes(K) || opt(H384(old_value_hash)) || opt(H384(new_value_hash))`
     (`Insert`: `old=None, new=Some`; `Update`: `old=Some, new=Some, old!=new`; `Delete`: `old=Some, new=None`).
     Compute `state_changes_root` with the same RFC 6962 binary Merkle tree (tag `0x0b`), and bind both trees plus total burned native fees into `effects_root`:
     `effects_root = H(0x0b || "postfiat.block-effects.v1" || u32be(receipt_count) || receipts_root || u32be(changed_entry_count) || state_changes_root || u128be(total_native_fee_burned))`.
- **Proving test:** Reproduce Vector E (accepted transfer + `FailedFeeClaimed` `tec_insufficient_funds` transfer) and empty heartbeat roots in Section 4.1; verify 1-bit change in any FastPay envelope, tx signature, receipt fee/code, or state-change entry changes `payload_hash`, `receipts_root`, `state_changes_root`, `effects_root`, and `block_id`; verify a single receipt inclusion proof of length `ceil(log2(receipt_count))`.

### BV3. Unified `committee_root` and derived `ConsensusV2Domain`
- **Status:** Not built. Closes open item C6 of [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md#10-open-items) and R18 of [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented).
- **Rule:**
  1. For any active validator roster sorted strictly ascending by UTF-8 `validator_id` (unique IDs, `member_count = n >= 4`, `quorum = q = n - (n - 1) / 3`), compute the unified `committee_root` (identical to `roster_digest` in [Ledger state by key v1](ledger-state-by-key-v1.md#r15-validator-set-changes-epochs-and-signing-roster-choice-6)):
     `committee_root = H(0x05 || "postfiat.roster.v1" || u32be(n) || u32be(q) || for i in 0..n: utf8(validator_id[i]) || utf8(algorithm_id[i]) || bytes(pubkey_raw[i]))`.
  2. Every member's `algorithm_id` MUST be in the active `Validator` role allowlist (`ML-DSA-87` default; R18). Because `committee_root` hashes `algorithm_id`, a signer cannot substitute a different scheme under the same committee root.
  3. At height `h >= 1`, the verifier derives `ConsensusV2Domain` exclusively from trusted genesis and the authenticated parent state's active epoch for `h` (`roster_epoch[e_h]` after pre-execution activation per R15 of `ledger-state-by-key-v1.md`):
     `canonical_domain_bytes = 0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || H384(committee_root)`.
     The domain is **derived**, never trusted from untrusted wire text.
- **Proving test:** Reproduce Vector C in Section 4.1 (`n = 4, q = 3`, `ML-DSA-87`, 2,592-byte keys); flipping 1 bit of any member's `algorithm_id`, `validator_id`, or `pubkey_raw` changes `committee_root` and fails verification.

### BV4. Lossless binary codecs using `CompactVoteSet` `[Choice 6]`
- **Status:** `CompactVoteSet` encode/decode exists in `crates/types/src/compact_vote.rs`; consensus wiring and binary outer codecs not built.
- **Rule:** Every certificate and proposal on the new chain uses `CompactVoteSet` byte-for-byte per [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md#4-the-vote-set-byte-by-byte) (version `0x01`, kind `0x01..=0x05`, 48-byte `committee_root`, `u16be(n)`, `u16be(k)`, strictly ascending `u16be(signer_position)`, `u8(scheme_tag)`, `u16be(sig_len)`, `signature_raw`):
  1. **`CanonicalQcRefV1`:** `H384(certificate_id) || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || CanonicalBlockHeaderV1(block)`. Carrying the full `CanonicalBlockHeaderV1` makes earlier-view referenced blocks completely recoverable with zero external store. `phase` is retained for structural parity with `ConsensusV2QcRef` (`consensus_v2_types.rs:65`), and consensus verification strictly requires `phase == Prepare (1)` on every `proposal.valid_qc`, `timeout_certificate.high_qc`, `vote_high_qcs[i]`, and `prior_qcs` entry (matching `consensus_v2.rs:567, 784, 1091`).
  2. **`CanonicalProposalV1`:** `0x01 || u64be(height) || u64be(view) || CanonicalBlockHeaderV1(block) || opt(CanonicalQcRefV1(valid_qc)) || opt(H384(timeout_certificate_id)) || u16be(proposer_position) || bytes(signature_set)`.
     - `signature_set` is a `CompactVoteSet` with `kind = 0x05`, `k = 1`, `signer_position == proposer_position`, `committee_root == domain.committee_root`, `committee_size == n` (rule B18 of `consensus-compact-vote-v1.md`).
     - At `view == 0`, `valid_qc` and `timeout_certificate_id` MUST both be `None`. At `view >= 1`, `timeout_certificate_id` MUST equal `Some(timeout_certificate.tc_id)` for a verified timeout certificate at `(height, view - 1, Precommit)`, and `proposal.valid_qc` MUST equal `timeout_certificate.high_qc` (matching `consensus_v2.rs:526-576`); when `valid_qc = Some(qc_ref)`, `proposal.block` MUST equal `qc_ref.block`.
     - Verifier checks `committee[proposer_position].validator_id == leader_for_view(committee_ids, height, view)` and `vote.scheme_tag == committee[proposer_position].scheme_tag` before checking the signature.
  3. **`CanonicalQuorumCertificateV1`:** `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || opt(CanonicalBlockHeaderV1(block)) || bytes(vote_set)`.
     - `vote_set` has `kind = 0x02` (Prepare) or `0x03` (Precommit) matching `phase` (rule B15), `q <= k <= k_max <= n` (rule B16; `k_max` set by Choice 6 / C1 policy), `committee_root == domain.committee_root`, `committee_size == n`.
     - `block = None` represents an explicit nil-vote quorum that can advance a round without locking or committing a block (matching `consensus_v2_types.rs:100-103`, `consensus_v2.rs:1065`). A committed block's `prepare_qc` and `precommit_qc`, and every `prior_qc`, MUST carry `block = Some(...)`.
     - `qc_id = H(0x0d || "postfiat.consensus.qc-id.v3" || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_block_header_bytes) || bytes(vote_set_raw))`.
  4. **`CanonicalTimeoutCertificateV1`:** `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || opt(CanonicalQcRefV1(high_qc)) || u16be(k) || k * opt(CanonicalQcRefV1(vote_high_qc[i])) || bytes(vote_set)`.
     - `vote_set` has `kind = 0x04`, `q <= k <= k_max <= n`, and `vote_high_qcs.len() == k` (rule B17 of `consensus-compact-vote-v1.md`); entry `i` is the Prepare `high_qc` (`phase == 1`, `qc_ref.height == height`, `qc_ref.view <= view`) signed by vote record `i`, or `None`.
     - `phase` MUST equal `Precommit` (`2`) for advancing to `view + 1` (matching `consensus_v2.rs:552`).
     - From `h = 1`, `high_qc` MUST equal the output of `ConsensusV2TimeoutQcRule::MergeSameBlock` (`consensus_v2.rs:1558, 1596-1626`) over `vote_high_qcs`: pick the highest `(height, view, phase)` rank (equivalently highest `view`, since every valid `vote_high_qc` is `(height, <= view, Prepare)`); if multiple distinct QCs at that rank name the **same** block (`CanonicalBlockHeaderV1` + `block_id`), pick the smallest `certificate_id`; if two QCs at that rank name **different** blocks, reject.
     - *Aggregator `high_qc` availability check (Byzantine withholding defense):* Before admitting a standalone `PFTMOV1` timeout vote carrying `vote_high_qc = Some(qc_ref)` into a `CanonicalTimeoutCertificateV1`, the proposer/aggregator MUST already hold and have verified the full `CanonicalQuorumCertificateV1` for `qc_ref.certificate_id` (requesting it via `PFQCRQ1` if absent). A timeout vote citing an unverified or withheld `qc_ref` MUST be excluded from the aggregated TC rather than included blindly; because at least `q` honest validators cite only genuine Prepare QCs available from honest peers, an honest aggregator always forms a complete quorum TC without depending on Byzantine `high_qc` availability.
     - *Design note (why `prior_qcs` verifies every `vote_high_qc`):* Requiring `commit.prior_qcs` to resolve and verify every `Some(qc_ref)` in `vote_high_qcs` — not only the single winning `high_qc` — matches `consensus_v2.rs:826` (`verify_consensus_v2_commit_with_qc_graph`) and stops a Byzantine validator from signing a fabricated higher-view `vote_high_qc` to distort `MergeSameBlock` selection or inject a false same-rank block conflict.
     - `tc_id = H(0x0d || "postfiat.consensus.tc-id.v3" || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_qc_ref_bytes(high_qc)) || u16be(k) || k * opt(canonical_qc_ref_bytes(vote_high_qc[i])) || bytes(vote_set_raw))`.
  5. **`CanonicalConsensusV2CommitV1`:** `0x01 || CanonicalProposalV1(proposal) || bytes(prepare_qc) || bytes(precommit_qc) || opt(bytes(timeout_certificate)) || u16be(prior_qc_count) || prior_qc_count * bytes(CanonicalQuorumCertificateV1)`.
     - `prior_qc_count <= k_tc` (`0` when `proposal.view == 0`, else `<= timeout_certificate.vote_set.k <= k_max <= n`).
     - Every `prior_qc` MUST have `height == proposal.height`, `view < proposal.view`, `phase == Prepare`, `block = Some(...)`, and strictly ascending unique `qc_id`s; every `qc_ref` in `proposal.valid_qc` and `timeout_certificate.vote_high_qcs` MUST resolve to a verified `prior_qc` in this list. No surplus unreferenced `prior_qc`s are permitted.
  6. **`CanonicalLateVoteV1` (closing open item C4 of `consensus-compact-vote-v1.md`):**
     `0x01 || u64be(voted_height) || H384(voted_block_id) || u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw`.
     - `signer_position` indexes the verifier's authenticated committee list at `voted_height` (`roster_epoch[recent_block[voted_height].committee_epoch]`), and `scheme_tag` MUST equal that member's scheme record.
  7. **Strict canonical decoding:** Every codec enforces all structural, length, ordering, and range refusals of [Section 3.3](#33-length-bounds-and-canonical-decoding-refusals) and `CompactVoteSet` Section 4.3 **before** allocating variable buffers or running any cryptographic verification. No trailing bytes are permitted; canonical decode followed by re-encode must reproduce the exact input bytes.
- **Proving test:** Round-trip every type on view 0 and view 1 with differing `vote_high_qcs`; confirm `CompactVoteSet` reproduces `consensus-compact-vote-v1.md` §4.5 SHA-256 `33413232b7051de363f088cc13035948d2b6216413fa822578914d0d6327d1ef` byte-for-byte; confirm duplicate/unreferenced/out-of-order `prior_qcs`, mismatched `vote_high_qcs.len()`, and wrong `kind` or `scheme_tag` fail before signature verification.

### BV5. Signing preimages, derived vs. wire fields, and empty-graph verification
- **Status:** Not built. Replaces local-graph-dependent `verify_consensus_v2_commit_for_block` (`crates/node/src/consensus_v2_finality.rs:389-420`).
- **Rule:**
  1. **Wire-carried vs. verifier-derived fields:** A verifier reconstructs every signed message from the combination below — **never** reading unauthenticated local QC files or history sidecars:

| Artifact | Carried on wire | Derived by verifier from trusted genesis, verified parent, and `roster_epoch` |
|---|---|---|
| `ConsensusV2Domain` | None (not repeated) | `chain_id`, `genesis_hash`, `protocol_version`, `committee_epoch` (`e_h`), `committee_root` (`roster_epoch[e_h].roster_digest`) |
| `CanonicalProposalV1` | `height`, `view`, `block` header, `valid_qc`, `timeout_certificate_id`, `proposer_position`, `signature_set` | `domain`, recomputed `block_id`, `proposer = committee[proposer_position].validator_id`, `expected_leader`, `scheme_tag` + `pubkey_raw` from `validator_roster_member` |
| `CanonicalQuorumCertificateV1` | `height`, `view`, `phase`, `opt(block)` header, `vote_set` | `domain`, recomputed `block_id` (when `Some`), `committee` list & `quorum`, per-vote `validator_id` / `scheme_tag` / `pubkey_raw`, recomputed `qc_id` |
| `CanonicalTimeoutCertificateV1` | `height`, `view`, `phase`, `high_qc`, `vote_high_qcs[0..k]`, `vote_set` | `domain`, `committee` list & `quorum`, per-vote `validator_id` / `scheme_tag` / `pubkey_raw`, expected `MergeSameBlock` `high_qc`, recomputed `tc_id` |
| `CanonicalLateVoteV1` | `voted_height`, `voted_block_id`, `signer_position`, `scheme_tag`, `signature_raw` | `chain_id`, `genesis_hash`, `protocol_version`, voted-height `roster_epoch` & `validator_id` / `scheme_tag` / `pubkey_raw`, `recent_block[voted_height].block_id` |

  2. **Exact signing preimages and pure-mode FIPS 204/205 contexts** (every preimage includes `u8(signer_scheme_tag)`, closing C8 of `consensus-compact-vote-v1.md` and R15 of `signatures-multischeme-v1.md`):
     - **Proposal** (context `b"postfiat-l1-v2/consensus-proposal/v3"`):
       `0x01 || canonical_domain_bytes || u64be(height) || u64be(view) || canonical_block_header_bytes || H384(block_id) || opt(canonical_qc_ref_bytes(valid_qc)) || opt(H384(timeout_certificate_id)) || utf8(proposer) || u8(proposer_scheme_tag)`.
     - **Prepare / Precommit vote** (context `b"postfiat-l1-v2/consensus-vote/v3"`):
       `0x01 || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_block_header_bytes || H384(block_id)) || utf8(validator_id) || u8(signer_scheme_tag)`.
     - **Timeout vote** (context `b"postfiat-l1-v2/consensus-timeout-vote/v3"`):
       `0x01 || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_qc_ref_bytes(vote_high_qc[i])) || utf8(validator_id) || u8(signer_scheme_tag)`.
     - **Late attendance vote** (context `b"postfiat-l1-v2/block-attendance/v2"`):
       `0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(voted_height) || H384(voted_block_id) || utf8(validator_id) || u8(signer_scheme_tag)`.
  3. **Empty-graph verification invariant:** Every commit check (live commit, catch-up, replay, and local checkpoint verification) MUST instantiate a fresh empty `ConsensusV2QcGraph::default()`, verify and insert strictly `commit.prior_qcs` into it, and execute `verify_consensus_v2_commit` against that graph alone. A history-free node and a warm node with populated local stores MUST return identical acceptance and identical rejection on every commit.
  4. **Standalone votes in flight (`PFVOTE1`, `PFTMOV1`):** Individual prepare/precommit and timeout votes sent between validators during a live round use the exact binary formats in BV7 item 3 and sign the exact preimages in item 2; the aggregator verifies each standalone vote and packs the raw signatures into `CompactVoteSet` without re-signing.
- **Proving test:** Run view-0 commit and view-change commit (with 3 timeout voters holding `[Some(qc_v0), None, Some(qc_v0)]` and a second fixture holding two distinct `prior_qcs` from views 0 and 1) through the actual verifier from `ConsensusV2QcGraph::default()` on both a warm node and an empty-history node; assert identical acceptance on valid fixtures and identical rejection on missing `prior_qc`, swapped `vote_high_qcs`, altered proposer, or wrong domain.

### BV6. Block clock root and locked reproposal wire rules
- **Status:** Not built. Replaces JSON `block_time_and_late_votes_root` (`crates/types/src/block_clock_types.rs:136-144`) and disk-read `remembered_block_clock_fields` (`crates/node/src/block_clock.rs:784-796`).
- **Rule:**
  1. Compute the canonical binary clock commitment:
     `time_and_late_votes_root = H(0x0c || "postfiat.clock.v3" || u64be(block_time_ms) || u32be(late_vote_count) || late_vote_count * bytes(canonical_late_vote))`.
     - `late_votes` MUST obey all ordering, span (`1 <= h - v <= 64`), admissibility, deduplication, and active-profile count cap rules in [Ledger state by key v1](ledger-state-by-key-v1.md#r16-block-clock-and-one-block-lagged-block-identity-choice-6).
     - Each `CanonicalLateVoteV1` is verified with the member's scheme and public key from `roster_epoch[recent_block[v].committee_epoch]`, never hardcoded to ML-DSA-65.
  2. **Reproposal wire availability:** `(block_time_ms, late_votes)` travel inside `proposal_payload` (BV7) on both view-0 proposals and view-change reproposals. They are **not** embedded inside `CanonicalTimeoutCertificateV1`; instead, when `proposal.valid_qc = Some(qc_ref)` fixes a locked block, the reproposal MUST carry the exact `(block_time_ms, late_votes, transactions, fastpay_effects)` of `qc_ref.block`, and every voter MUST verify `time_and_late_votes_root(block_time_ms, late_votes) == proposal.block.time_and_late_votes_root == qc_ref.block.time_and_late_votes_root` and `payload_hash == qc_ref.block.payload_hash` before voting.
  3. A proposer or voter MUST never depend on local disk `remembered_block_clock_fields` to supply or validate a locked block's clock fields.
- **Proving test:** Reproduce `time_and_late_votes_root` in Vector E; trigger a view change where the new leader never saw the view-0 proposal locally until receiving the reproposal bundle; verify the reproposal carries `(block_time_ms, late_votes)` on the wire, matches `valid_qc.block.time_and_late_votes_root`, and rejects any mismatching `block_time_ms` or reordered `late_votes`.

### BV7. Bounded transport framing, live-round messages, and lock-preserving multi-frame evidence `[Choice 6]`
- **Status:** Not built. Replaces single-line JSON `TransportBatchEnvelope` (`crates/node/src/transport_runtime.rs:560-595`, `crates/node/src/lib.rs:317`).
- **Fault model and liveness premise:** `n >= 4` active validators, `f = floor((n - 1) / 3)`, quorum `q = n - f`, at most `f` Byzantine validators, authenticated point-to-point links, and partial synchrony (bounded message delivery after GST). Because `2q > n + f`, any two quorums intersect in at least one honest validator; after GST, an honest leader for view `v` receives a quorum of timeout votes and every Prepare `prior_qc` held by honest voters, and must be able to broadcast its locked reproposal and all referenced `prior_qcs` without hitting a transport frame ceiling.
- **Rule:**
  1. **Outer transport frames (`PFFRM1` authenticated validator frame and `PFSYNC1` non-validator catch-up frame):** Every peer-to-peer message travels inside one binary frame whose **total encoded length** MUST NOT exceed `MAX_SINGLE_FRAME_BYTES` from the active protocol profile (`4,194,304` bytes / 4 MiB in candidate profiles):
     - **Validator authenticated frame (`PFFRM1`, required for all live-round messages `msg_type ∈ {1, 2, 3}` and permitted for `4..=8`):**
       ```text
       u32be(total_frame_bytes) || "PFFRM1\0\x01"
       || u8(msg_type) || u64be(committee_epoch) || u16be(sender_position) || u64be(nonce)
       || bytes(msg_body)
       || u8(scheme_tag) || u16be(sig_len) || signature_raw
       ```
       The sender signs `0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || u8(msg_type) || u16be(sender_position) || u64be(nonce) || H384(H(0x0d || "postfiat.transport.body.v1" || msg_body)) || u8(scheme_tag)` under context `b"postfiat-l1-v2/transport-frame/v2"`. Exact outer overhead is `PFFRM1_OVERHEAD(S) = 38 + S` bytes (`4,665` bytes for ML-DSA-87). *Replay protection:* each receiver tracks `last_nonce[committee_epoch, sender_position]` per peer connection (initialized from a signed connection-start nonce and monotonically persisted across reconnects within an epoch) and MUST drop any frame with `nonce <= last_nonce[committee_epoch, sender_position]`.
     - **Non-validator catch-up frame (`PFSYNC1`, for full nodes, archival peers, and indexers without a committee seat):**
       `u32be(total_frame_bytes) || "PFSYNC1\0\x01" || u8(msg_type) || bytes(msg_body)` (`18`-byte overhead). Accepted ONLY for self-authenticating post-commit catch-up messages (`msg_type ∈ {4=PFQC1, 5=PFQCRQ1, 6=PFBLK1_MSG, 7=PFBLK1_CORE, 8=PFBLKRQ1}`); any `PFSYNC1` carrying `msg_type ∈ {1, 2, 3}` is immediately rejected.
  2. **Proposal payload (`proposal_payload`, bounded at admission by `MAX_PROPOSAL_WIRE_BYTES` from active Choice 6 profile):**
     `CanonicalBlockHeaderV1 || u64be(block_time_ms) || u32be(late_vote_count) || late_vote_count * bytes(CanonicalLateVoteV1) || u32be(fp_count) || fp_count * bytes(CanonicalFastPayInputV1) || u32be(tx_count) || tx_count * bytes(CanonicalSignedTxV1)`.
  3. **Complete set of peer wire message bodies (`msg_type = 1..=8`) and archive container (`PFBLK1`):**
     - **`msg_type = 1` — Live-round proposal (`PFPROP1`, pre-commit, `PFFRM1` only):**
       `bytes(proposal_payload) || bytes(CanonicalProposalV1) || opt(bytes(CanonicalTimeoutCertificateV1)) || u16be(prior_qc_count) || prior_qc_count * H384(prior_qc_id)`.
       Carries no `prepare_qc` or `precommit_qc` (which do not yet exist in the live round). At `view == 0`, `timeout_certificate = None` and `prior_qc_count = 0`; at `view >= 1`, `prior_qc_ids` lists the strictly ascending unique `qc_id`s of every Prepare QC referenced by `proposal.valid_qc` and `timeout_certificate.vote_high_qcs`.
     - **`msg_type = 2` — Standalone Prepare/Precommit vote (`PFVOTE1`, pre-commit, `PFFRM1` only):**
       `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || opt(CanonicalBlockHeaderV1) || u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw` (`<= 5,308` B body; `<= 9,973` B in `PFFRM1` for ML-DSA-87).
     - **`msg_type = 3` — Standalone Timeout vote (`PFTMOV1`, pre-commit, `PFFRM1` only):**
       `0x01 || u64be(height) || u64be(view) || u8(phase: 2=Precommit) || opt(CanonicalQcRefV1(high_qc)) || u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw` (`<= 5,373` B body; `<= 10,038` B in `PFFRM1` for ML-DSA-87).
     - **`msg_type = 4` — Prior-QC evidence frame (`PFQC1`, pre-commit & catch-up):**
       `u64be(height) || u16be(qc_count) || qc_count * bytes(CanonicalQuorumCertificateV1)`.
       Carries `1..=m` distinct Prepare QCs for `height`, packed so outer frame size `<= MAX_SINGLE_FRAME_BYTES`. Every QC is content-addressed by its recomputed `qc_id` and verified against `roster_epoch[e_h]` on receipt.
     - **`msg_type = 5` — Prior-QC fetch request (`PFQCRQ1`, pre-commit & catch-up):**
       `u64be(height) || u16be(count) || count * H384(qc_id)` (`1 <= count <= k_max`).
     - **`msg_type = 6` — Single-frame committed block (`PFBLK1_MSG`, post-commit catch-up):**
       Carries a complete `PFBLK1` bundle (below) when outer frame size `<= MAX_SINGLE_FRAME_BYTES` (every view-0 block and small view changes).
     - **`msg_type = 7` — Multi-frame core committed block (`PFBLK1_CORE`, post-commit catch-up):**
       `bytes(proposal_payload) || bytes(CoreCommitV1)`, where `CoreCommitV1` equals `CanonicalConsensusV2CommitV1` with inline `prior_qcs` replaced by `u16be(prior_qc_count) || prior_qc_count * H384(prior_qc_id)`. Sent after `PFQC1` frames deliver every listed `prior_qc`.
     - **`msg_type = 8` — Certified block-range catch-up request (`PFBLKRQ1`, catch-up):**
       `u64be(start_height) || u16be(max_blocks)` (`1 <= max_blocks <= 64`). A responder serves consecutive committed heights from `start_height` using `PFBLK1_MSG` when the bundle fits in one frame, or `PFQC1` frames followed by `PFBLK1_CORE` otherwise.
     - **Archive / WAL self-contained bundle (`PFBLK1`, stored in `PFWAL1` and `blocks-<start>-<C>.pack`):**
       `u32be(total_bundle_bytes) || "PFBLK1\0\x01" || bytes(proposal_payload) || bytes(CanonicalConsensusV2CommitV1)`.
       Bounded by `MAX_BLOCK_EVIDENCE_BYTES(profile) = 20 + MAX_PROPOSAL_WIRE_BYTES + CoreCommitMax(n_max, k_max, S_max) - k_max * 48 + k_max * (4 + QCMax(n_max, k_max, S_max))` (Section 3.5). Not capped at 4 MiB on disk so replay archives retain every legal view change intact.
  4. **Availability before signing and liveness proof:**
     - During a view change (`view >= 1`), the proposer pushes all referenced `prior_qcs` via `PFQC1` frames before or alongside `PFPROP1` (and peers answer `PFQCRQ1` requests for any missing `qc_id`).
     - A validator MUST NOT sign a `PFVOTE1` (Prepare or Precommit) for a nonzero-view `PFPROP1` — and MUST NOT accept a `PFBLK1_CORE` bundle on catch-up — until it holds and has verified every `prior_qc` named by `proposal.valid_qc` and `timeout_certificate.vote_high_qcs`, plus the full `proposal_payload`, and confirmed byte-for-byte equality `proposal_payload.header == proposal.block` (and on catch-up `== prepare_qc.block == precommit_qc.block`).
     - **Profile admissibility inequalities (checked at genesis and before any `governance_param_update` activating a profile):**
       1. *Pre-commit proposal fit:* `PFFRM1_OVERHEAD(S_max) + PropMsgMax(n_max, k_max, S_max, MAX_PROPOSAL_WIRE_BYTES) <= MAX_SINGLE_FRAME_BYTES`,
       2. *Post-commit core fit:* `PFFRM1_OVERHEAD(S_max) + CoreMsgMax(n_max, k_max, S_max, MAX_PROPOSAL_WIRE_BYTES) <= MAX_SINGLE_FRAME_BYTES` (note `CoreMsgMax > PropMsgMax`, so (2) implies (1)), AND
       3. *Single prior-QC fit:* `PFFRM1_OVERHEAD(S_max) + 14 + QCMax(n_max, k_max, S_max) <= MAX_SINGLE_FRAME_BYTES`.
     - *Liveness argument:* Under (1)–(3) together with the aggregator `high_qc` availability check (BV4 item 4), every pre-commit message (`PFPROP1`, `PFVOTE1`, `PFTMOV1`, `PFQC1`, `PFQCRQ1`) and every post-commit message (`PFBLK1_CORE`, `PFQC1`, `PFBLKRQ1`) fits inside `MAX_SINGLE_FRAME_BYTES`. Because at most `f` validators are Byzantine, after GST at least `q = n - f` honest validators send valid `PFTMOV1` votes whose cited Prepare `vote_high_qc`s are real QCs held and served by honest peers; the aggregator excludes any unverified or withheld Byzantine reference, retains at most `k_tc <= k_max <= n` verified distinct `prior_qcs`, and delivers them in `ceil(k_max / floor((MAX_SINGLE_FRAME_BYTES - PFFRM1_OVERHEAD - 10) / (4 + QCMax)))` bounded `PFQC1` frames (at most 2 frames for `n = 35, k = 35` ML-DSA-87). Therefore after GST an honest leader can always disseminate any legal locked reproposal and gather quorum votes without frame-cap stranding or Byzantine withholding stalls, and no local-files fallback or stalled-chain governance amendment is ever required.
- **Proving test:** Encode and verify actual maximum-size fixtures for candidate `n = 35, k = 35` (all 35 ML-DSA-87 votes kept) with a full 2 MiB locked reproposal and 35 distinct Prepare `prior_qcs`: verify `PFPROP1` (`2,297,876` B = `2.19 MiB`) and `PFBLK1_CORE` (`2,623,593` B = `2.50 MiB`) both fit inside `4,194,304` B (`4 MiB`), verify all 35 `prior_qcs` pack into 2 `PFQC1` frames (`<= 4 MiB` each), verify `PFVOTE1` (`9,973` B) and `PFTMOV1` (`10,038` B), verify a history-free validator refuses to vote until all 35 `PFQC1` QCs arrive and commits cleanly once they arrive, and verify a profile violating (1), (2), or (3) is rejected before activation.

### BV8. Whole-state checkpoint cadence in the launch header `[Choice 8]`
- **Status:** Not built. Choice 8 remains open (manager recommends Option B: governed cadence launched at `N = 1`).
- **Rule:** If Choice 8 Option B is adopted, the launch header format enforces these rules from height `h = 1` (even while `checkpoint_cadence == 1`):
  1. **Genesis initialization (`h = 0`):** `checkpoint_schedule_epoch = 0`, `checkpoint_cadence = 1`, `prev_checkpoint_height = 0`, `prev_checkpoint_state_root = genesis_state_root`.
  2. **Deterministic due-height predicate (computed from certified parent state, never proposer choice):**
     - Height `h` is a due whole-state checkpoint iff `h == parent_last_checkpoint_height + active_cadence`.
     - At `h`, `header.checkpoint_schedule_epoch`, `header.checkpoint_cadence`, `header.prev_checkpoint_height`, and `header.prev_checkpoint_state_root` MUST match the certified parent state (after any pre-execution schedule activation at `C + 1`).
     - If `h` is due, `header.state_root` MUST be `Some(wrapped_state_root(h))`; if `h` is **not** due, `header.state_root` MUST be `None`. A proposer can never skip a due root or attach an unscheduled root.
  3. **Governed cadence transition without a reset:**
     - `governance_param_update` may propose `SET_CHECKPOINT_CADENCE(new_N, activation_checkpoint_C)` where `new_N >= 1` (bounded by profile max cadence) and `activation_checkpoint_C` is a future due checkpoint under the **old** schedule (`activation_checkpoint_C > h` and `(activation_checkpoint_C - parent_last_checkpoint_height) % old_N == 0`).
     - Block `C` certifies `state_root = Some(state_root(C))` under the old schedule (`old_epoch, old_N`). Pre-execution of block `C + 1` increments `checkpoint_schedule_epoch` by `1` and sets `checkpoint_cadence = new_N`; the next due checkpoint is `C + new_N`, then `C + 2 * new_N`, and so on.
  4. **Same decoder and per-block finality:** The exact same header decoder, `block_id` function, vote signer, QC verifier, RPC/SDK schema, and future SP1 guest public-value envelope MUST accept both `state_root = Some(...)` and `state_root = None`. Payment receipts (`receipts_root`), bridge exits (`bridge_exit_root`), and lane exports (`external_lane_export_root`) finalize in their origin block with zero `N`-block delay.
  5. **User proof honesty:** Never advertise `prev_checkpoint_state_root` as an authentication of an intermediate tip `h > prev_checkpoint_height`. Proving an untouched account balance at `h` requires a Merkle opening at `prev_checkpoint_height` plus complete certified replay or authenticated absence/update evidence across every intervening block `(prev_checkpoint_height + 1)..=h`.
- **Proving test:** Run the exact same encoder, decoder, signer, QC verifier, and replay engine on (a) `N = 1` blocks, (b) an `N = 4` fixture, and (c) a governed `N = 1 -> N = 4` transition at checkpoint `C`; reject missing `state_root` on due height `C + 4`, reject `Some(state_root)` on non-due height `C + 1`, and reject stale `prev_checkpoint_height` or `prev_checkpoint_state_root`.

### BV9. Cross-specification contract and compact-vote alignment
- **Status:** Specification contract (not built).
- **Rule:**
  1. **Exact root interface with [Ledger state by key v1](ledger-state-by-key-v1.md):**

| Header / consensus field (this spec) | Producer in `ledger-state-by-key-v1.md` | Exact byte contract |
|---|---|---|
| `state_root` (`opt(H384)`) | R4, R5, §3.3 (tag `0x04`) | `Some(wrap(chain_id, genesis_hash, protocol_version, tree_root(h)))` iff due; `None` otherwise |
| `committee_root` (`H384`) | R15, §3.3 (tag `0x05`) | `roster_digest(signing_roster(h))`; identical in `ConsensusV2Domain`, `CompactVoteSet.committee_root`, `validator_roster_meta/`, and `roster_epoch/` |
| `committee_epoch` (`u64`) | R15 (`active_roster_epoch`, `roster_epoch/`) | Monotonic `u64 >= 1` from pre-execution epoch activation; `1` at genesis |
| `batch_id` (`H384`) | R18, §3.3 (tag `0x06`) | `H(0x06 \|\| "postfiat.batch-id.v1" \|\| u64be(h) \|\| parent_block_id \|\| utf8(batch_kind) \|\| payload_hash)` |
| `state_changes_root` (`H384`) | R7 Phase 7 canonical write set | RFC 6962 Merkle root (tag `0x0b`) over sorted canonical `(Insert/Update/Delete, K, opt(old_vh), opt(new_vh))` |
| `receipts_root`, `effects_root` (`H384`) | R7 Phase 4 & 8, R9 fee burns | RFC 6962 Merkle root (tag `0x0a`) over `CanonicalReceiptV1`; `effects_root` (tag `0x0b`) binds both roots + `total_native_fee_burned` |
| `time_and_late_votes_root` (`H384`) | R16 (`recent_block/`, `late_vote_seen/`) | Binary `H(0x0c \|\| "postfiat.clock.v3" \|\| u64be(block_time_ms) \|\| u32be(m) \|\| late_votes)` |
| `block_id` (`H384`) | Stored in `recent_block[h - 1].block_id` (R16), `PFWAL1` / `PFCHK1` (R12–R13) | `H(0x0c \|\| "postfiat.consensus.block-id.v3" \|\| canonical_domain_bytes \|\| canonical_block_header_bytes)` |

  2. **Alignment with [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md) open items (`C1`–`C9`):**
     - **`CompactVoteSet` bytes (Section 4):** Reused **byte-for-byte** (offset `0..54 + k*(5+S)`), raw binary in `PFBLK1`/`PFBLK1_CORE`/`PFQC1` and canonical padded RFC 4648 base64 in JSON RPC/API views (B8).
     - **C1 (quorum-only vs. all votes kept):** **Open** (owner policy / Choice 6 profile parameter `k_max ∈ {q, n}`). Both `k = q` and `k = n` pass BV4 and BV7; keeping `k = q` drops non-quorum signers into late attendance votes and affects Task Node participation readers noted in `consensus-compact-vote-v1.md` §8.1.
     - **C2 (drop legacy `BlockCertificate` vs. retain it):** **Open (recommend dropping `BlockCertificate` on the new chain)**. Because `CanonicalBlockHeaderV1` binds `receipts_root`, `effects_root`, and `payload_hash` (including FastPay effects) directly into `block_id` certified by `prepare_qc` and `precommit_qc`, `BlockCertificate` is redundant on the new chain. If retained, it uses `CompactVoteSet` kind `0x01` and must be added to `CoreCommitMax` in BV7's profile inequality; its presence or absence is fixed at genesis.
     - **C3 (`signature_set` and `vote_high_qcs`):** Closed, applied verbatim in BV4.
     - **C4 (compact binary late votes):** Closed on the new chain by `CanonicalLateVoteV1` (BV4 item 6).
     - **C5 (FastPay effect wire cap):** Closed on the new chain by `MAX_PROPOSAL_WIRE_BYTES` and Choice 6 `B_fp` sub-cap ([Ledger state by key v1](ledger-state-by-key-v1.md#r11-deterministic-work-meter-compulsory-work-guarantee-and-active-profile-caps-choice-6)).
     - **C6 (`committee_root` covers scheme):** Closed by BV3 (tag `0x05`).
     - **C7 (SP1 guest decoder & program IDs):** Tracked in BV10; SP1 guests must be rebuilt and repinned for `CanonicalBlockHeaderV1` + `CompactVoteSet`.
     - **C8 (scheme tag inside vote signing text, R15):** Closed on the new chain by binding `u8(signer_scheme_tag)` in BV5 signing preimages without altering `CompactVoteSet` bytes.
     - **C9 (FastPay effect ID vector):** Tracked in Section 4.2 as a required pre-launch vector.

### BV10. Full re-execution before voting/replay and consumer versioning
- **Status:** Not built.
- **Rule:**
  1. Before casting a Prepare vote, Precommit vote, or accepting a block on replay, a validator MUST decode `proposal_payload`, confirm `proposal_payload.header == proposal.block` (and on commit/replay `== prepare_qc.block == precommit_qc.block`), authenticate the parent state, verify `block_time_ms` (voter-only `+10,000 ms` future drift check; replay ignores wall clock) and `late_votes`, re-execute every ordered FastPay input and batch transaction per R7 of [Ledger state by key v1](ledger-state-by-key-v1.md#r7-single-writer-daemon-read-your-writes-rollback-and-canonical-8-phase-order-choice-8), and verify byte-for-byte equality of `payload_hash`, `batch_id`, `receipt_count`, `receipts_root`, `changed_entry_count`, `state_changes_root`, `effects_root`, `checkpoint_*`, due `state_root`, `time_and_late_votes_root`, lane roots, and `block_id`.
  2. A header-only light client verifying `precommit_qc` authenticates `receipts_root`, `state_changes_root`, `effects_root`, `prev_checkpoint_state_root`, and (when due) `state_root` directly via `block_id`, without trusting an unsigned sidecar.
  3. **Required consumer ports before launch:** Signer guard parser (`validator_signer_guard.rs`), transport runtime (`transport_protocol.rs`, `transport_runtime.rs`), RPC/SDK response schemas (`rpc_sdk`, `python/postfiat_rpc`, `wallet-proxy`), Task Node registry export (`tools/tasknode-validator-binding/registry.py`), and (when secondary bridge/NAV lanes activate) SP1 guests (`pfusdc-egress`, `pft-lane-export`, `pftl-uniswap-receipt`) plus Solidity/Solana verifiers must all port to `CanonicalBlockHeaderV1`, `block_id` v3, and `CompactVoteSet` with fresh pinned program/verifier keys.

---

## 3. Exact binary wire layouts and hash preimages (normative)

Integers are unsigned big-endian (`u8`, `u16be`, `u32be`, `u64be`, `u128be`). Concatenation (`||`) adds no framing. `bytes(x) = u32be(len(x)) || x`; `utf8(s) = bytes(s.as_bytes())`; `opt(None) = 0x00`; `opt(Some(x)) = 0x01 || x`. `H(x)` is raw SHA3-384 (48 bytes; see Section 5 for open item O2). `H384` is 48 raw bytes; `ID32` is 32 raw bytes; `ADDR` is fixed-width `L` raw bytes (`L = 32` proposed in `signatures-multischeme-v1.md` O1).

### 3.1 Exact byte layouts of `CanonicalBlockHeaderV1` and `ConsensusV2Domain`

`canonical_block_header_bytes` concatenates all 20 fields below in exact order with zero implicit padding (`492` bytes for `batch_kind = "transparent"`, `state_root = Some(...)`, and disabled lane roots `None`; `<= 657` bytes maximum when `len(batch_kind) == 32` and all four optional roots are `Some`):

| # | Field | Wire encoding | Size (B) | Source / rule |
|---:|---|---|---:|---|
| 1 | `header_version` | `u8` (`0x01`) | 1 | Fixed v1 header version (BV1) |
| 2 | `height` | `u64be` (`>= 1`) | 8 | `parent.height + 1` |
| 3 | `parent_block_id` | `H384` | 48 | `genesis_parent_id` at `h == 1`, else parent `block_id` |
| 4 | `batch_kind` | `utf8` (`1..=32` ASCII) | `5..=36` | Active v1 set: `"transparent"` or `"governance"` |
| 5 | `batch_id` | `H384` | 48 | Tag `0x06` (`ledger-state-by-key-v1.md` R18) |
| 6 | `payload_hash` | `H384` | 48 | Tag `0x09` over `batch_kind`, FastPay inputs, txs (BV2) |
| 7 | `receipt_count` | `u32be` | 4 | `fp_count + tx_count` (BV2) |
| 8 | `receipts_root` | `H384` | 48 | Tag `0x0a` RFC 6962 Merkle root (§3.4) |
| 9 | `changed_entry_count` | `u32be` | 4 | Count of canonical net state changes (BV2) |
| 10 | `state_changes_root` | `H384` | 48 | Tag `0x0b` RFC 6962 Merkle root (§3.4) |
| 11 | `effects_root` | `H384` | 48 | Tag `0x0b` binding receipts, diffs, and burned fees (BV2) |
| 12 | `checkpoint_schedule_epoch` | `u64be` | 8 | Active schedule epoch from parent state (BV8) |
| 13 | `checkpoint_cadence` | `u64be` (`>= 1`) | 8 | Active cadence `N` (`1` at genesis; BV8) |
| 14 | `prev_checkpoint_height` | `u64be` | 8 | Last certified whole-state checkpoint height (`0` at `h == 1`) |
| 15 | `prev_checkpoint_state_root` | `H384` | 48 | Wrapped `state_root` at `prev_checkpoint_height` |
| 16 | `state_root` | `opt(H384)` | `1` or `49` | `Some(tag-0x04 root)` iff `h` is due; `None` otherwise (BV8) |
| 17 | `time_and_late_votes_root` | `H384` | 48 | Tag `0x0c` binary clock root (BV6) |
| 18 | `bridge_exit_root` | `opt(H384)` | `1` or `49` | `None` at v1 genesis (per-block when enabled) |
| 19 | `pftl_uniswap_receipt_root` | `opt(H384)` | `1` or `49` | `None` at v1 genesis (cumulative when enabled) |
| 20 | `external_lane_export_root` | `opt(H384)` | `1` or `49` | `None` at v1 genesis (per-block when enabled) |

`canonical_domain_bytes` (derived by the verifier, never copied from untrusted wire text) concatenates the version byte plus 5 domain fields:
`0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || H384(committee_root)`.

### 3.2 Hash tags and preimages owned or shared by this specification

Control-byte tags `0x00..=0x0e` are disjoint from registered printable-ASCII (`>= 0x20`) domains passed to `crypto_provider::hash_bytes` (`crates/crypto_provider/src/lib.rs:250-256`, which prepends `domain || 0x00` without itself enforcing printable ASCII). Tags `0x00..=0x04`, `0x07`, `0x08`, and `0x0e` are defined in [Ledger state by key v1](ledger-state-by-key-v1.md#33-hash-preimages-and-domain-tags); tags below are defined here and shared byte-for-byte:

```text
committee_root (0x05) = H(0x05 || "postfiat.roster.v1" || u32be(n) || u32be(q)
                          || for i in 0..n: utf8(validator_id[i]) || utf8(algorithm_id[i]) || bytes(pubkey_raw[i]))
batch_id       (0x06) = H(0x06 || "postfiat.batch-id.v1" || u64be(height) || H384(parent_block_id)
                          || utf8(batch_kind) || H384(payload_hash))
tx_id          (0x09) = H(0x09 || "postfiat.tx-id.v2" || canonical_signed_tx_bytes)
fp_input_id    (0x09) = H(0x09 || "postfiat.fp-input.v1" || canonical_fastpay_input_bytes)
payload_hash   (0x09) = H(0x09 || "postfiat.block-input.v1" || utf8(batch_kind)
                          || u32be(fp_count) || fp_count * H384(fp_input_id)
                          || u32be(tx_count) || tx_count * H384(tx_id))
effect_digest  (0x0a) = H(0x0a || "postfiat.tx-effects.v1" || u32be(m)
                          || m * (u8(op) || bytes(K) || opt(H384(old_vh)) || opt(H384(new_vh))))
receipt_empty  (0x0a) = H(0x0a || "postfiat.receipt-empty.v1")
receipt_leaf   (0x0a) = H(0x0a || "postfiat.receipt-leaf.v1" || u32be(index) || canonical_receipt)
receipt_node   (0x0a) = H(0x0a || "postfiat.receipt-node.v1" || H384(left) || H384(right))
change_empty   (0x0b) = H(0x0b || "postfiat.change-empty.v1")
change_leaf    (0x0b) = H(0x0b || "postfiat.change-leaf.v1" || u32be(index) || canonical_state_change)
change_node    (0x0b) = H(0x0b || "postfiat.change-node.v1" || H384(left) || H384(right))
effects_root   (0x0b) = H(0x0b || "postfiat.block-effects.v1"
                          || u32be(receipt_count) || H384(receipts_root)
                          || u32be(changed_entry_count) || H384(state_changes_root)
                          || u128be(total_native_fee_burned))
genesis_parent (0x0c) = H(0x0c || "postfiat.consensus.genesis-parent-id.v3"
                          || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version))
clock_root     (0x0c) = H(0x0c || "postfiat.clock.v3" || u64be(block_time_ms)
                          || u32be(late_vote_count) || late_vote_count * bytes(canonical_late_vote))
block_id       (0x0c) = H(0x0c || "postfiat.consensus.block-id.v3"
                          || canonical_domain_bytes || canonical_block_header_bytes)
proposal_id    (0x0d) = H(0x0d || "postfiat.consensus.proposal-id.v3" || proposal_signing_bytes)
qc_id          (0x0d) = H(0x0d || "postfiat.consensus.qc-id.v3"
                          || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase)
                          || opt(canonical_block_header_bytes) || bytes(vote_set_raw))
tc_id          (0x0d) = H(0x0d || "postfiat.consensus.tc-id.v3"
                          || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase)
                          || opt(canonical_qc_ref_bytes(high_qc))
                          || u16be(k) || k * opt(canonical_qc_ref_bytes(vote_high_qc[i]))
                          || bytes(vote_set_raw))
```

Literal ASCII labels carry no NUL terminator.

### 3.3 Length bounds and canonical decoding refusals

Every decoder MUST enforce these hard structural caps **before** allocating collections or checking signatures:

| Field | Bound | Notes |
|---|---|---|
| `chain_id`, `validator_id`, receipt `code` | `1..=64` UTF-8 bytes, no ASCII control bytes | Matches bounded text validation |
| `algorithm_id`, `batch_kind` | `1..=32` ASCII bytes | Closed allowlists only |
| `CanonicalBlockHeaderV1` | `<= 657` bytes | Exact maximum with 32-byte `batch_kind` and all optional roots present |
| `CanonicalQcRefV1` | `<= 722` bytes | `48 + 8 + 8 + 1 + 657` |
| `CompactVoteSet.committee_size` (`n`) | `1..=1,024` decode bound; `4 <= n <= profile.max_active_validators` in consensus | Matches `COMPACT_VOTE_SET_MAX_COMMITTEE` (`compact_vote.rs:23`) |
| `CompactVoteSet.vote_count` (`k`) | `1` for kind `0x05`; `q <= k <= k_max <= n` for kinds `0x01..=0x04` | Rejects `k == 0`, `k > n`, non-ascending positions |
| `scheme_tag` and `sig_len` | `0x01` (3,309 B), `0x02` (4,627 B), `0x03`/`0x04` (29,792 B, reserved); all others refused | Byte-for-byte with `compact_vote.rs:62-79` |
| `prior_qc_count` | `0` at `view == 0`; `<= timeout_certificate.vote_set.k` at `view >= 1` | Strictly ascending `qc_id`, all referenced |
| `late_vote_count` | `<= min(max_late_votes_per_block(n, q), profile.max_late_votes_per_block)` | Strictly ascending `(voted_height, signer_position)` |
| `proposal_payload` | `<= profile.max_proposal_wire_bytes` | Checked before decoding inner vectors |
| Single peer frame (`PFFRM1` / `PFSYNC1`) | `<= profile.max_single_frame_bytes` (`PFFRM1` overhead `38 + S` = `4,665` B for ML-DSA-87; `PFSYNC1` overhead `18` B) | Applies to `PFPROP1`, `PFVOTE1`, `PFTMOV1`, `PFQC1`, `PFQCRQ1`, `PFBLK1_MSG`, `PFBLK1_CORE`, and `PFBLKRQ1` |
| Archive/WAL bundle (`PFBLK1`) | `<= MAX_BLOCK_EVIDENCE_BYTES(profile)` | Unbound-by-4MiB archive cap preserving every legal lock |

**Active v1 transaction `op_fields` binary layouts (inside `CanonicalSignedTxV1.unsigned_tx_bytes`):**
Every active `tx_kind_tag` (`1..=19`) appends exact big-endian fields after `0x01 || u8(tx_kind_tag) || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || utf8(signature_algorithm_id) || ADDR(sender) || u64be(sequence) || u64be(fee)`:

| `tx_kind_tag` | Kind | Exact `op_fields` binary layout |
|---:|---|---|
| `1` | `transparent_transfer` | `ADDR(to) \|\| u64be(amount > 0)` |
| `2` | `payment_v2` | `ADDR(to) \|\| u64be(amount > 0) \|\| u8(memo_count <= 4) \|\| memo_count * (bytes(memo_type: <= 64) \|\| bytes(memo_format: <= 64) \|\| bytes(memo_data: <= 256))` (total memo bytes across all entries `<= 512`, matching `core_chain.rs:301-305`) |
| `3` | `account_set` | `u32be(set_flags) \|\| u32be(clear_flags)` (disjoint allowed bits only) |
| `4` | `account_register_fallback` | `H384(fallback_pubkey_hash)` |
| `5` | `account_rotate_key` | `utf8(new_scheme_id) \|\| bytes(new_pubkey_raw)` (requires `second_auth = Some(...)`) |
| `6` | `asset_create` | `utf8(code: 1..=32) \|\| u32be(version >= 1) \|\| u8(precision: 0..=18) \|\| utf8(display_name: 0..=64) \|\| opt(u128be(max_supply > 0)) \|\| u32be(flags)` |
| `7` | `trust_set` | `ADDR(account) \|\| ADDR(issuer) \|\| H384(asset_id) \|\| u64be(limit) \|\| u64be(reserve_paid) \|\| u32be(flags)` (`limit == 0` closes iff balance and escrow are 0 and unfrozen) |
| `8` | `issued_payment` | `ADDR(to) \|\| H384(asset_id) \|\| u64be(amount > 0)` |
| `9` | `issued_payment_v2` | `ADDR(to) \|\| H384(asset_id) \|\| u64be(amount > 0) \|\| u8(memo_count <= 4) \|\| memo_count * (bytes(memo_type: <= 64) \|\| bytes(memo_format: <= 64) \|\| bytes(memo_data: <= 256))` (total memo bytes `<= 512`) |
| `10` | `asset_burn` | `H384(asset_id) \|\| u64be(amount > 0)` |
| `11` | `asset_clawback` | `ADDR(holder) \|\| H384(asset_id) \|\| u64be(amount > 0)` |
| `12` | `escrow_create` | `ADDR(recipient) \|\| u8(asset_kind: 0=NativePFT, 1=Issued) \|\| [if 1: H384(asset_id)] \|\| u64be(amount > 0) \|\| bytes(condition: 0..=128) \|\| u64be(finish_after) \|\| u64be(cancel_after)` |
| `13` | `escrow_finish` | `H384(escrow_id) \|\| ADDR(owner) \|\| ADDR(recipient) \|\| bytes(fulfillment: 0..=128)` |
| `14` | `escrow_cancel` | `H384(escrow_id) \|\| ADDR(owner)` |
| `15` | `owned_wrap` | `utf8(owner_scheme_id) \|\| bytes(owner_pubkey_raw) \|\| u64be(amount > 0) \|\| ID32(object_id)` |
| `16` | `owned_recovery_reveal` | `u8(op_kind: 1=Transfer, 2=Unwrap) \|\| H384(lock_id) \|\| bytes(E)` |
| `17` | `owned_recovery_decide` | `u64be(submitted_at_height) \|\| bytes(signed_order_canonical_bytes) \|\| u16be(att_count) \|\| att_count * bytes(cancel_attestation_canonical_bytes)` |
| `18` | `validator_registry_update` | `gov_payload \|\| gov_quorum_sigs`, where `gov_payload = u64be(governance_nonce) \|\| u8(op: 1=ADMIT, 2=REMOVE, 3=ROTATE_KEY) \|\| u64be(activation_height) \|\| utf8(validator_id) \|\| opt(utf8(algorithm_id) \|\| bytes(pubkey_raw))` (`batch_kind = "governance"` only) |
| `19` | `governance_param_update` | `gov_payload \|\| gov_quorum_sigs`, where `gov_payload = u64be(governance_nonce) \|\| u64be(activation_height) \|\| u8(entry_count: 1..=16) \|\| entry_count * (utf8(name) \|\| u8(value_kind: 1=u64, 2=bytes) \|\| [u64be(v) \| bytes(v)])` (`batch_kind = "governance"` only; entries sorted strictly ascending by `name`) |

- **Governance quorum signatures (`gov_quorum_sigs`, kinds 18 and 19):** `u16be(k) || k * (u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw)` with `q <= k <= n`, strictly ascending `signer_position < n`, and each `scheme_tag` matching `roster_epoch[e_h]`. Each governance signer signs `0x01 || canonical_domain_bytes || u8(tx_kind_tag) || gov_payload || utf8(validator_id) || u8(signer_scheme_tag)` under pure-mode context `b"postfiat-l1-v2/governance/v2"`. Keeping governance quorum signatures outside `CompactVoteSet` preserves `CompactVoteSet`'s strict kind set `0x01..=0x05` byte-for-byte (`crates/types/src/compact_vote.rs:42-59`).

### 3.4 RFC 6962 binary Merkle tree for `receipts_root` and `state_changes_root`

For an ordered list `L` of `n` canonical byte strings under `(tag, empty_label, leaf_label, node_label)`:
- If `n == 0`: return `H(tag || empty_label)`.
- If `n == 1` at original index `start`: return `H(tag || leaf_label || u32be(start) || L[start])`.
- If `n >= 2` spanning `[start, end)`: let `k = 1 << ((end - start - 1).bit_length() - 1)` (the largest power of two strictly less than `end - start`). Return `H(tag || node_label || merkle(start, start + k) || merkle(start + k, end))`.

### 3.5 Computed worst-case frame sizes by candidate profile (arithmetic, ML-DSA-87)

All values below are exact arithmetic from the layouts in Section 3 (`S = 4,627` B, `HDR_MAX = 657` B, `QCREF_MAX = 722` B, `PROP_MAX = 6,138` B, `PFFRM1_OVERHEAD = 4,665` B, `PFVOTE1 = 9,973` B framed, `PFTMOV1 = 10,038` B framed, candidate `MAX_PROPOSAL_WIRE_BYTES = 2 MiB = 2,097,152` B, candidate `MAX_SINGLE_FRAME_BYTES = 4 MiB = 4,194,304` B; `1 MiB = 1,048,576` B). These are **candidate profile checks under Choice 6**, not decided network limits:

| Candidate `(n, k)` | `QCMax` (B) | `TCMax` (B) | Framed `PFPROP1` max (B / MiB) | Framed `PFBLK1_CORE` max (B / MiB) | Headroom in 4 MiB (B) | `PFQC1` frames for `k` QCs | Archive `PFBLK1` max (B / MiB) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `n = 6, k = 5 (q)` | 23,894 | 27,576 | 2,135,786 (2.04) | 2,183,583 (2.08) | 2,010,721 | 1 | 2,298,180 (2.19) |
| `n = 6, k = 6 (n)` | 28,526 | 32,931 | 2,141,189 (2.04) | 2,198,250 (2.10) | 1,996,054 | 1 | 2,364,489 (2.25) |
| `n = 16, k = 11 (q)` | 51,686 | 59,706 | 2,168,204 (2.07) | 2,271,585 (2.17) | 1,922,719 | 1 | 2,834,994 (2.70) |
| `n = 16, k = 16 (n)` | 74,846 | 86,481 | 2,195,219 (2.09) | 2,344,920 (2.24) | 1,849,384 | 1 | 3,537,099 (3.37) |
| `n = 25, k = 17 (q)` | 79,478 | 91,836 | 2,200,622 (2.10) | 2,359,587 (2.25) | 1,834,717 | 1 | 3,705,312 (3.53) |
| `n = 25, k = 25 (n)` | 116,534 | 134,676 | 2,243,846 (2.14) | 2,476,923 (2.36) | 1,717,381 | 1 | 5,384,520 (5.14) |
| `n = 35, k = 24 (q)` | 111,902 | 129,321 | 2,238,443 (2.13) | 2,462,256 (2.35) | 1,732,048 | 1 | 5,142,195 (4.90) |
| `n = 35, k = 35 (n)` | 162,854 | 188,226 | 2,297,876 (2.19) | 2,623,593 (2.50) | 1,570,711 | 2 | 8,317,290 (7.93) |
| `n = 64, k = 43 (q)` | 199,910 | 231,066 | 2,341,100 (2.23) | 2,740,929 (2.61) | 1,453,375 | 3 | 11,330,514 (10.81) |
| `n = 64, k = 64 (n)` | 297,182 | 343,521 | 2,454,563 (2.34) | 3,048,936 (2.91) | 1,145,368 | 5 | 22,061,115 (21.04) |

Notice why the multi-frame `PFQC1` protocol (BV7) is essential: at `n = 35, k = 35` (or `n = 35, k = 24`), a worst-case timeout certificate with `k` distinct `prior_qcs` exceeds 4 MiB (`7.93 MiB` or `4.90 MiB`), yet `PFPROP1` stays `<= 2.19 MiB`, `PFBLK1_CORE` stays `<= 2.50 MiB` (`1.50 MiB` headroom), and every `prior_qc` fits in `<= 163 KiB` (`1`–`2` `PFQC1` frames), delivering every legal lock without stranding.

---

## 4. Reproducible byte vectors and required signed vectors

### 4.1 Deterministic Python-verified encoding and digest vectors

The outputs below come from the shared genesis + Block 1 fixture (Vectors C, D, E, F) verified identically against [Ledger state by key v1](ledger-state-by-key-v1.md#35-reproducible-test-vectors) and [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md#45-a-worked-vote-set):
- **CompactVoteSet §4.5 cross-check:** `9,996` bytes, SHA-256 `33413232b7051de363f088cc13035948d2b6216413fa822578914d0d6327d1ef` (exact match).
- **Vector C (`committee_root`, `n = 4, q = 3`, `ML-DSA-87`, 2,592-byte deterministic keys):**
  `c2af9eff074aba8e4488b3e431a38fd58529fa5c91f851fb98b79fedda2ca297c89388c884736a06a6ff6adf4c59ff22`
- **Vector D (valid 30-entry genesis from `ledger-state-by-key-v1.md` §3.5, `pftl-test-1`, `native_supply = 1,000,000`, `signatures-multischeme-v1.md` R14-derived `addr_a`, `addr_b`):**
  - `genesis_hash`: `4be048c66157e91190596517bc2900d4b20a3edbaab090ec65b17de5265929c479e67712e24c0bcfa16fdf6ec5b76d58`
  - `genesis_state_root`: `3c1b3e434970ea4121153ca4a13e2aacdc1761e34d1f0951940bebad128840d4e47c0d27dfb5227a7fe5fcf8ad1d89a1`
  - `genesis_parent_id`: `bf2bec77710834349f685400ce356839382badd296e9a87b3a61f6e0854142b32543878ee621090a8a135ff2b337e011`
- **Vector E (Block 1 on Vector D: 1 accepted transfer `1,000` + `30` fee, 1 `FailedFeeClaimed` `tec_insufficient_funds` + `30` fee, `block_time_ms = 1,796,482,800,000` = `2026-12-05T15:00:00Z`, `0` late votes, `6` changed entries, `492`-byte header; the `N = 4` line is a codec-compatibility test fixture with `checkpoint_cadence = 4` showing `state_root = None` on a non-due height, whereas mainnet launches at `N = 1`):**
  - `tx0_id`: `e232f5ab0a2a24606ecd7b7c8d0abfe0cd08df21490cb783b6217f50f3979cdfd7f24978f13b952aab2cd9d11afef665`
  - `tx1_id`: `9c181ee370ab2dbecbbe15d74cf55a209bb4ebe21c03b73a7a5e4698c1a5cbe105cb954868d0b9935e8abcc3933cfe1a`
  - `payload_hash`: `5d76ac403f86adbcd71d433d7c8cb924e17a6416a1a6a4025fc26bfac154369ddae9964ff1d1ad58cda035be7cfcc041`
  - `batch_id`: `d4b5048c7319766d5963b0cc97310862ca07739fa82407755243ce5d3853f4e4c35796484cadd8ee1b05068b58818e5e`
  - `time_and_late_votes_root`: `678df772b9dcd1a88c74909034c826b80ef6df9ec5dda9f578e84a08699f0c96e47d2678fdd05dc29baba8d86eba2d0c`
  - `receipts_root`: `12ce7e4e1fa96c4fa41291b51611536f16a0d8f9351aad5024a4580580d6a1ef2a8eb7e4ce10fe0c802b67d3ac81aa9f`
  - `state_changes_root`: `4911bd1e74e821c83b55f5620651297d8699a6aa340d29a4d75be31b71aa6cbdf8073e6abbf251d8f3bb02d26a0fb22c`
  - `effects_root`: `2223704eb7a63a3ad48a3393c014f56e849bc952cb9b1ec375f11cef3b06e12dd2430e65be54d4388e41bc6612107560`
  - `state_root` (`N = 1`, due): `5bd4a481f917156e1b3126c233128277cdefbeacc5c9c127f1b5fe97658e58163ad52c05b0ce64424bf796ba5acecf1f`
  - `block_id` (`N = 1`, `state_root = Some`): `8b03ee6a8a2f3d171dbf8d79d355952b837692ab06d80788acd319d729ed952feb9a7b28eb8008e9990c3bd6a2d55fac`
  - `block_id` (`N = 4` codec fixture, `state_root = None`): `3549212ddeb3b8f91934ca37df7d3c713b01fa4ac0d11fa114e1897bccf05c0dea1a0c50d22aff299238ee85ce642175`
- **Vector F (Consensus v2 proposal, Prepare QC, Timeout Certificate with differing `vote_high_qcs = [Some(qc_v0), None, Some(qc_v0)]`, and view-1 locked reproposal over Block 1, synthetic 4,627-byte placeholder signatures for codec testing):**
  - `proposal_id` (view 0, proposer `v1`): `a3ec6f779ced354c361c600bdc3bbe70765b4d7455876fe30dfb47faa2ffcde17424f99150bf05c7da7ace1461efc20d`
  - `prepare_qc_id` (view 0, voters `0, 1, 2`): `06a7c2f578303ebe22353ea44b1915adc23119f2336af30fb00f9bc420900ead021ee93e93dd4a0c97d28fe64769f862`
  - `timeout_cert_id` (view 0 `Precommit`, voters `0, 1, 3`): `47a9404518c45c762da3a400be26a302d5c9692ed9a1a13a70fa3fec85af492912f3ab806d9407ff44b6b58375cebce1`
  - `proposal_id` (view 1 locked reproposal, proposer `v2`): `736f0faa2472367077ad1a2349a4a43bf94ab54f2e0562c805e5fc94945f21bff3c600eb49f91cad9b5311608a589163`
- **Empty heartbeat block roots:**
  - `receipt_empty`: `0b5c28d4d1b8f14077d0ae6209424e7af7b2775b8aa0adf87a9429b2a8a358b62760ae99a8faeee3bfa1ffb21ff309d1`
  - `change_empty`: `aae74f51427ce1a781785723dccff1fdce0375178488d0df7aeaa39b16d088fd0ec74cd808e7f4d8c681849d0ef01751`

```python
from hashlib import sha256, sha3_384

def H(tag, data): return sha3_384(bytes([tag]) + data).digest()
def u8(n): return n.to_bytes(1, "big")
def u16(n): return n.to_bytes(2, "big")
def u32(n): return n.to_bytes(4, "big")
def u64(n): return n.to_bytes(8, "big")
def u128(n): return n.to_bytes(16, "big")
def b32(b): return u32(len(b)) + b
def utf8(s): return b32(s.encode("utf-8"))
def opt(x): return b"\x00" if x is None else b"\x01" + x
def vh(v): return H(0x02, v)

def merkle(tag, empty_lbl, leaf_lbl, node_lbl, items):
    if not items: return H(tag, empty_lbl)
    def rec(a, b):
        if b - a == 1: return H(tag, leaf_lbl + u32(a) + items[a])
        k = 1 << ((b - a - 1).bit_length() - 1)
        return H(tag, node_lbl + rec(a, a + k) + rec(a + k, b))
    return rec(0, len(items))

def compact_vote_set(kind, croot, n, recs):
    return b"\x01" + u8(kind) + croot + u16(n) + u16(len(recs)) + b"".join(
        u16(p) + u8(t) + u16(len(s)) + s for p, t, s in recs)

# 1. Cross-check consensus-compact-vote-v1.md §4.5 (9,996 B)
cv = compact_vote_set(0x02, bytes(range(48)), 4, [
    (p, 0x01, bytes((p + i) % 256 for i in range(3309))) for p in (0, 1, 3)])
assert len(cv) == 9996 and sha256(cv).hexdigest() == "33413232b7051de363f088cc13035948d2b6216413fa822578914d0d6327d1ef"

# 2. Recompute Vector C, tx0_id, tx1_id, payload_hash, receipts_root, effects_root, block_id, Vector F
vals = [(f"v{i}", "ML-DSA-87", bytes([(i + 1 + j) % 256 for j in range(2592)])) for i in range(4)]
roster = H(0x05, b"postfiat.roster.v1" + u32(4) + u32(3) + b"".join(utf8(v) + utf8(a) + b32(p) for v, a, p in vals))
# Genesis anchor and Block 1 state roots from ledger-state-by-key-v1.md Vectors D & E (recomputed end-to-end there)
gen = bytes.fromhex("4be048c66157e91190596517bc2900d4b20a3edbaab090ec65b17de5265929c479e67712e24c0bcfa16fdf6ec5b76d58")
g_state = bytes.fromhex("3c1b3e434970ea4121153ca4a13e2aacdc1761e34d1f0951940bebad128840d4e47c0d27dfb5227a7fe5fcf8ad1d89a1")
sroot1 = bytes.fromhex("5bd4a481f917156e1b3126c233128277cdefbeacc5c9c127f1b5fe97658e58163ad52c05b0ce64424bf796ba5acecf1f")
croot = bytes.fromhex("4911bd1e74e821c83b55f5620651297d8699a6aa340d29a4d75be31b71aa6cbdf8073e6abbf251d8f3bb02d26a0fb22c")

tx0_pk, pk_b = bytes([0xA1] * 2592), bytes([0xA2] * 2592)
addr_a = sha3_384(b"postfiat.address.v2\x00ML-DSA-87\x00" + tx0_pk).digest()[:32]
addr_b = sha3_384(b"postfiat.address.v2\x00ML-DSA-87\x00" + pk_b).digest()[:32]
def acct(bal, seq, pk=None):
    return b"\x01" + u64(bal) + u64(seq) + u32(0) + opt(None if pk is None else utf8("ML-DSA-87") + b32(pk)) + b"\x00"
def mk_tx_id(seq, amt, sig_b):
    uns = b"\x01" + u8(1) + utf8("pftl-test-1") + gen + u32(1) + utf8("ML-DSA-87") + addr_a + u64(seq) + u64(30) + addr_b + u64(amt)
    return H(0x09, b"postfiat.tx-id.v2" + b"\x01" + b32(uns) + utf8("ML-DSA-87") + b32(tx0_pk) + b32(bytes([sig_b] * 4627)) + opt(None))

tx0_id, tx1_id = mk_tx_id(1, 1_000, 0xB1), mk_tx_id(2, 999_999, 0xB2)
parent0 = H(0x0c, b"postfiat.consensus.genesis-parent-id.v3" + utf8("pftl-test-1") + gen + u32(1))
payload = H(0x09, b"postfiat.block-input.v1" + utf8("transparent") + u32(0) + u32(2) + tx0_id + tx1_id)
batch1 = H(0x06, b"postfiat.batch-id.v1" + u64(1) + parent0 + utf8("transparent") + payload)
troot = H(0x0c, b"postfiat.clock.v3" + u64(1_796_482_800_000) + u32(0))

a0, b0, s0 = acct(700_000, 0), acct(300_000, 0), b"\x01" + u128(1_000_000)
a1, b1, s1 = acct(698_970, 1, tx0_pk), acct(301_000, 0), b"\x01" + u128(999_970)
a2, s2 = acct(698_940, 2, tx0_pk), b"\x01" + u128(999_940)
eff0 = H(0x0a, b"postfiat.tx-effects.v1" + u32(3) + b"".join(u8(1) + b32(k) + opt(o) + opt(n) for k, o, n in sorted([
    (b"account/" + addr_a, vh(a0), vh(a1)), (b"account/" + addr_b, vh(b0), vh(b1)), (b"supply_native", vh(s0), vh(s1))])))
eff1 = H(0x0a, b"postfiat.tx-effects.v1" + u32(2) + b"".join(u8(1) + b32(k) + opt(o) + opt(n) for k, o, n in sorted([
    (b"account/" + addr_a, vh(a1), vh(a2)), (b"supply_native", vh(s1), vh(s2))])))
rcpt0 = b"\x01" + u8(2) + tx0_id + u8(0) + utf8("ok") + u64(30) + u64(30) + u64(30) + u64(0) + u64(0) + eff0
rcpt1 = b"\x01" + u8(2) + tx1_id + u8(1) + utf8("tec_insufficient_funds") + u64(30) + u64(30) + u64(30) + u64(0) + u64(0) + eff1
rroot = merkle(0x0a, b"postfiat.receipt-empty.v1", b"postfiat.receipt-leaf.v1", b"postfiat.receipt-node.v1", [rcpt0, rcpt1])
eroot = H(0x0b, b"postfiat.block-effects.v1" + u32(2) + rroot + u32(6) + croot + u128(60))

dom1 = b"\x01" + utf8("pftl-test-1") + gen + u32(1) + u64(1) + roster
def mk_hdr(cad, sr, rr=rroot, er=eroot):
    return (b"\x01" + u64(1) + parent0 + utf8("transparent") + batch1 + payload + u32(2) + rr
            + u32(6) + croot + er + u64(0) + u64(cad) + u64(0) + g_state + opt(sr) + troot + b"\x00\x00\x00")
hdr1, hdr_n4 = mk_hdr(1, sroot1), mk_hdr(4, None)
assert len(hdr1) == 492
blkid1 = H(0x0c, b"postfiat.consensus.block-id.v3" + dom1 + hdr1)
blkid_n4 = H(0x0c, b"postfiat.consensus.block-id.v3" + dom1 + hdr_n4)
# 1-bit receipt tamper MUST change receipts_root, effects_root, and block_id
bad_rr = merkle(0x0a, b"postfiat.receipt-empty.v1", b"postfiat.receipt-leaf.v1", b"postfiat.receipt-node.v1", [rcpt0[:-1] + bytes([rcpt0[-1] ^ 1]), rcpt1])
assert bad_rr != rroot and H(0x0c, b"postfiat.consensus.block-id.v3" + dom1 + mk_hdr(1, sroot1, bad_rr, H(0x0b, b"postfiat.block-effects.v1" + u32(2) + bad_rr + u32(6) + croot + u128(60)))) != blkid1

prop0 = H(0x0d, b"postfiat.consensus.proposal-id.v3" + b"\x01" + dom1 + u64(1) + u64(0) + hdr1 + blkid1 + opt(None) + opt(None) + utf8("v1") + u8(0x02))
pqc_vs = compact_vote_set(0x02, roster, 4, [(p, 0x02, bytes((p + i) % 256 for i in range(4627))) for p in (0, 1, 2)])
pqc0 = H(0x0d, b"postfiat.consensus.qc-id.v3" + dom1 + u64(1) + u64(0) + u8(1) + opt(hdr1) + b32(pqc_vs))
qcref0 = pqc0 + u64(1) + u64(0) + u8(1) + hdr1
tc_vs = compact_vote_set(0x04, roster, 4, [(p, 0x02, bytes((p + 7 + i) % 256 for i in range(4627))) for p in (0, 1, 3)])
tc0 = H(0x0d, b"postfiat.consensus.tc-id.v3" + dom1 + u64(1) + u64(0) + u8(2) + opt(qcref0) + u16(3) + opt(qcref0) + opt(None) + opt(qcref0) + b32(tc_vs))
prop1 = H(0x0d, b"postfiat.consensus.proposal-id.v3" + b"\x01" + dom1 + u64(1) + u64(1) + hdr1 + blkid1 + opt(qcref0) + opt(tc0) + utf8("v2") + u8(0x02))

expected = {
    "roster":   "c2af9eff074aba8e4488b3e431a38fd58529fa5c91f851fb98b79fedda2ca297c89388c884736a06a6ff6adf4c59ff22",
    "parent0":  "bf2bec77710834349f685400ce356839382badd296e9a87b3a61f6e0854142b32543878ee621090a8a135ff2b337e011",
    "tx0_id":   "e232f5ab0a2a24606ecd7b7c8d0abfe0cd08df21490cb783b6217f50f3979cdfd7f24978f13b952aab2cd9d11afef665",
    "tx1_id":   "9c181ee370ab2dbecbbe15d74cf55a209bb4ebe21c03b73a7a5e4698c1a5cbe105cb954868d0b9935e8abcc3933cfe1a",
    "payload":  "5d76ac403f86adbcd71d433d7c8cb924e17a6416a1a6a4025fc26bfac154369ddae9964ff1d1ad58cda035be7cfcc041",
    "batch1":   "d4b5048c7319766d5963b0cc97310862ca07739fa82407755243ce5d3853f4e4c35796484cadd8ee1b05068b58818e5e",
    "time1":    "678df772b9dcd1a88c74909034c826b80ef6df9ec5dda9f578e84a08699f0c96e47d2678fdd05dc29baba8d86eba2d0c",
    "rcpts1":   "12ce7e4e1fa96c4fa41291b51611536f16a0d8f9351aad5024a4580580d6a1ef2a8eb7e4ce10fe0c802b67d3ac81aa9f",
    "eroot":    "2223704eb7a63a3ad48a3393c014f56e849bc952cb9b1ec375f11cef3b06e12dd2430e65be54d4388e41bc6612107560",
    "blkid1":   "8b03ee6a8a2f3d171dbf8d79d355952b837692ab06d80788acd319d729ed952feb9a7b28eb8008e9990c3bd6a2d55fac",
    "blkidN4":  "3549212ddeb3b8f91934ca37df7d3c713b01fa4ac0d11fa114e1897bccf05c0dea1a0c50d22aff299238ee85ce642175",
    "prop0":    "a3ec6f779ced354c361c600bdc3bbe70765b4d7455876fe30dfb47faa2ffcde17424f99150bf05c7da7ace1461efc20d",
    "pqc0":     "06a7c2f578303ebe22353ea44b1915adc23119f2336af30fb00f9bc420900ead021ee93e93dd4a0c97d28fe64769f862",
    "tc0":      "47a9404518c45c762da3a400be26a302d5c9692ed9a1a13a70fa3fec85af492912f3ab806d9407ff44b6b58375cebce1",
    "prop1":    "736f0faa2472367077ad1a2349a4a43bf94ab54f2e0562c805e5fc94945f21bff3c600eb49f91cad9b5311608a589163",
    "empty_r":  "0b5c28d4d1b8f14077d0ae6209424e7af7b2775b8aa0adf87a9429b2a8a358b62760ae99a8faeee3bfa1ffb21ff309d1",
    "empty_c":  "aae74f51427ce1a781785723dccff1fdce0375178488d0df7aeaa39b16d088fd0ec74cd808e7f4d8c681849d0ef01751",
}
actual = {"roster": roster, "parent0": parent0, "tx0_id": tx0_id, "tx1_id": tx1_id, "payload": payload,
          "batch1": batch1, "time1": troot, "rcpts1": rroot, "eroot": eroot, "blkid1": blkid1, "blkidN4": blkid_n4,
          "prop0": prop0, "pqc0": pqc0, "tc0": tc0, "prop1": prop1,
          "empty_r": H(0x0a, b"postfiat.receipt-empty.v1"), "empty_c": H(0x0b, b"postfiat.change-empty.v1")}
for k, v in expected.items():
    assert actual[k].hex() == v, f"{k} mismatch"
print("all 17 digests + CompactVoteSet + tamper check verified")
```

### 4.2 Signed ML-DSA-87 vectors (not built)

Real FIPS 204 ML-DSA-87 signature vectors are **not built** because the new-chain binary signer and verifier are not yet implemented in Rust. Before locking the first implementation release, generate and check in deterministic Rust test vectors (using `third_party/fips204` ML-DSA-87) containing these exact fields:

1. **Signed Block 1 view-0 `PFBLK1` vector (`N = 1`):**
   - Exact inputs: Vector D genesis, 4 real ML-DSA-87 validator keypairs (`v0..v3`, 2,592-byte public keys), real ML-DSA-87 sender keypair deriving `addr_a` via `signatures-multischeme-v1.md` R14, one accepted `transparent_transfer` + one `FailedFeeClaimed` (`tec_insufficient_funds`) tx signed under `b"postfiat-l1-v2/tx/v2"`, one `CanonicalFastPayInputV1` (1-in/1-out confirmed transfer with sorted ML-DSA-87 votes), `CanonicalBlockHeaderV1` (`state_root = Some(...)`), `CanonicalProposalV1` (`signature_set` kind `0x05`, context `b"postfiat-l1-v2/consensus-proposal/v3"`), `prepare_qc` (kind `0x02`) and `precommit_qc` (kind `0x03`, context `b"postfiat-l1-v2/consensus-vote/v3"`).
   - Required negative checks: flip 1 bit in `receipts_root`, `state_changes_root`, `effects_root`, `state_root`, `time_and_late_votes_root`, `payload_hash`, `FastPay` envelope `E`, `tx` signature, or `vote_set` -> each MUST fail verification.
2. **Signed view-change locked reproposal + `PFQC1` multi-frame vector:**
   - Exact inputs: view-0 Prepare QC (`qc_v0`), view-1 Prepare QC (`qc_v1`) from a different validator subset on the same block (exercising `MergeSameBlock`) and a third fixture with differing blocks across views 0 and 1, view-1 `CanonicalTimeoutCertificateV1` (phase `Precommit`, `vote_high_qcs` containing differing `Option<CanonicalQcRefV1>` entries, context `b"postfiat-l1-v2/consensus-timeout-vote/v3"`), view-2 locked `CanonicalProposalV1` carrying `(block_time_ms, late_votes)` matching `valid_qc.block.time_and_late_votes_root`, `PFQC1` frames + `PFBLK1_CORE`, and signed `CanonicalLateVoteV1` (context `b"postfiat-l1-v2/block-attendance/v2"`).
   - Required negative checks: omit one referenced `prior_qc`, swap two `vote_high_qcs` entries, alter `block_time_ms` in reproposal payload, or supply wrong `scheme_tag` -> each MUST fail identically on empty-graph and warm nodes.
3. **Signed `N = 4` periodic-checkpoint vector (Choice 8 Option B compatibility):**
   - Exact inputs: heights `1..=4` with `checkpoint_cadence = 4` (`state_root = None` on `1..=3`, `Some(state_root(4))` on `4`) plus governed transition `N = 1 -> N = 4` at checkpoint `C`, verified through the exact same binary decoder and verifier.

---

## 5. Fixed at genesis (consensus wire format)

Every rule below cannot change after block 1 without a second chain reset. **Open items come first because leaving any of them unclosed at genesis risks a second reset.**

| Status | Rule / parameter | Why fixed at genesis (and reset risk if open) |
|---|---|---|
| **OPEN (reset risk)** | **Choice 8: launch header checkpoint fields** (`BV1`, `BV8`) — Option B (`opt(state_root)` + schedule fields, launched at `N = 1`) vs. Option A (mandatory `state_root` every block) | Launching with Option A's header makes adopting periodic checkpoints later impossible without a header/block-ID break or second reset; locking Option B's header at `N = 1` removes that risk. |
| **OPEN (reset risk)** | **Hash function `H`** (`SHA3-384` proposed vs. `SHA-384`, `signatures-multischeme-v1.md` O2) | Enters every `block_id`, `qc_id`, `tc_id`, `committee_root`, `receipts_root`, `state_changes_root`, and `tx_id`. Cannot change after block 1 without a reset. |
| **OPEN (reset risk)** | **Certificate cardinality & legacy `BlockCertificate`** (`consensus-compact-vote-v1.md` C2, plus C1 producer policy) | Whether a block schema omits or retains `BlockCertificate` (`CompactVoteSet` kind `0x01`) changes block wire bytes and verification rules from height 1. (C1 quorum-only vs. all votes is producer policy within `q <= k <= n` if `k_max` fits BV7.) |
| **OPEN (reset risk)** | **Address width `L`, SLH-DSA variant, and validator role allowlist** (`signatures-multischeme-v1.md` O1, O3, O10) | Enters `CanonicalSignedTxV1` fixed-width `ADDR`, `allowed_schemes`, and `genesis_hash`. Cannot change `L` or genesis role rules without a reset. |
| **OPEN (reset risk)** | **Choice 6: initial genesis profile limits & frame-cap ceiling** (`BV7`, `BV4`) | While limits are governable after genesis via `governance_param_update`, initial profile values enter `genesis_hash`, and wire field widths (`u16` `n <= 1,024`, `u32` lengths) are fixed in binary decoders from block 1. |
| **Decided (Founder 2026-12-02)** | **Default `ML-DSA-87` and second account scheme `SLH-DSA`** | Fixes `CompactVoteSet` tags `0x01..=0x04` and pure-mode FIPS 204/205 verification from genesis. |
| **Decided (merged spec)** | **`CompactVoteSet` binary format** (`BV4`, `consensus-compact-vote-v1.md` §4) | Exact 54-byte header + `5 + S` vote record format used across proposals, QCs, and TCs from height 1. |
| **Decided (v1 spec)** | **Unified `committee_root` (`0x05`) covering scheme** (`BV3`, closes C6 & R18) | Fixes committee/roster identity and binds validator schemes from genesis. |
| **Decided (v1 spec)** | **Base versioned header fields, `block_id` v3 (`0x0c`), and RFC 6962 receipt/change roots** (`BV1`, `BV2`) | Binds `payload_hash` (FastPay + txs), `receipts_root`, `state_changes_root`, `effects_root`, clock root, and lane roots into every quorum signature from height 1; the `opt(state_root)` and schedule fields depend on open Choice 8 above. |
| **Decided (v1 spec)** | **Lossless empty-graph verification & `MergeSameBlock` timeout rule** (`BV4`, `BV5`) | Every block commit verifies from `ConsensusV2QcGraph::default()` using `MergeSameBlock` from height 1. |
| **Decided (v1 spec)** | **Binary clock root (`0x0c`), compact `CanonicalLateVoteV1`, and wire reproposal clock** (`BV6`, closes C4) | Eliminates JSON clock hashing and local-disk reproposal dependencies from height 1. |
| **Decided (v1 spec)** | **Pure-mode `v3` vote/proposal and `v2` tx/governance signing preimages binding `scheme_tag`** (`BV2`, `BV5`, §3.3, closes C8 & R15) | Binds scheme, domain, round, phase, and block identity in every signature from height 1. |

*Note on status labels and transport framing:* `OPEN (reset risk)` marks unresolved policy or cross-spec choices that must be signed off before genesis; `Decided (v1 spec)` marks engineering wire formats proposed in this specification that become immutable on launch once merged. Outer peer transport framing (`PFFRM1` / `PFSYNC1`, BV7) is **not** reset-fixed because it is never hashed into `block_id` or `genesis_hash` and upgrades via its version byte without a chain reset.

---

## 6. Proving tests and acceptance checklist (not built)

All checks below must pass before launching the new chain:

1. **Empty-graph commit verification (`BV4`, `BV5`):** Round-trip view-0 and view-change commits (with differing `vote_high_qcs`, `MergeSameBlock` same-block subsets, and multi-view `prior_qcs`) through `verify_consensus_v2_commit` with `ConsensusV2QcGraph::default()` on both a history-free node and a warm node; require byte-identical acceptance and identical rejection on every invalid fixture.
2. **Header, input, receipt, and tamper binding (`BV1`, `BV2`, `BV10`):** Re-execute accepted, `FailedFeeClaimed`, FastPay, and empty heartbeat blocks; verify single-receipt and single-state-change RFC 6962 Merkle openings; flip 1 bit in every header/domain/receipt/FastPay/tx field and assert rejection.
3. **Maximum-size frame and locked-reproposal liveness (`BV7`):** Encode and verify actual maximum fixtures for the selected Choice 6 profile (including `n_max`, `k_max`, full `MAX_PROPOSAL_WIRE_BYTES`, `max_late_votes`, and `k_max` distinct `prior_qcs` transferred over `PFQC1` + `PFBLK1_CORE`); verify availability-before-signing refusal and recovery once all `PFQC1` frames arrive.
4. **Choice 8 schedule compatibility (`BV8`):** Exercise the identical launch binary codec, signer, QC verifier, and replay loop across `N = 1`, `N = 4`, and a governed `N = 1 -> N = 4` transition, including negative checks for omitted due root, forbidden non-due root, and stale `prev_checkpoint`.
5. **Cross-spec conformance (`BV3`, `BV4`, `BV9`):** Assert `CompactVoteSet` matches `crates/types/src/compact_vote/tests.rs` (`golden_vote_set_bytes`, `certificate_sizes_match_the_spec`, refusal suite), `committee_root` matches `ledger-state-by-key-v1.md` Vector C, and FastPay envelope `E` matches `fastpay-storage-performance-v1.md`.
