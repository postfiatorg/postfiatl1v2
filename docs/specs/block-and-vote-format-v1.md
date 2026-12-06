# Part B. Blocks, votes and replay

1. A block names its parent and the payments in their order.
2. Its header also commits to what those payments did.
3. Validators check the payments before voting for the block.
4. A first round of votes can lock the block; a second round can make it final.
5. A new leader must be able to retrieve a locked block after the old leader disappears.
6. A timeout carries each voter's own evidence about its lock.
7. A joining node starts at the trusted origin and checks one complete block at a time.
8. Registry updates say which keys can sign each height.
9. The first block and every subsequent block at launch carry a whole-state fingerprint.
10. The byte examples can be checked today. Signed new-chain replay fixtures still have to be built.

## Fixed at genesis

| Status | Contract |
|---|---|
| OPEN P1, P2 | Ratify the initial limits and whether governance may raise cadence. Both choices use the same header. See [Part R](ledger-rows-and-execution-v1.md#choices-for-the-founder). |
| OPEN R1–R5 | A valid signed executed block requires the complete genesis profile, transaction results and FastPay rules in [Part R](ledger-rows-and-execution-v1.md). |
| OPEN B1 | Which deployed public inputs can accept the new finality evidence? Version and repin each enabled guest/exporter, or disable its route at genesis. Recommend disabling unqualified routes. See consumer tests below. |
| Proposed v1 | The trusted profile selects the SBK1 binary domain, header, vote preimages and IDs below from height 1, compact inner sets, merged timeout rule, no legacy block certificate and explicit per-voter references. No decoder probes or fallback to older signatures. Historical rules remain available by height after upgrades. |
| Proposed v1 | Authenticated roster and activation, clock, nil and lock rules, receipt and change branches, proof envelope and disabled lane tags. The [genesis and port specification](https://github.com/postfiatorg/postfiatl1v2/pull/553) owns launch identity and enabled features. |
| Replaceable | Local signer backend, WAL, transport and archive packaging may evolve while preserving the signed evidence and its verification. |

For SBK1, only compact-vote §§4.1–4.5 define the inner vote-set bytes. The trusted launch profile activates that format at height 1. BV1–BV8 govern all enclosing artifacts, raw standalone votes, signing contexts, ID preimages and verification. Producers may retain the first quorum; verifiers accept every structurally valid subset q..n. Legacy BlockCertificate/kind 1 has no slot in a block or proof. A FastPay input ID is a separate object.

## Exact encodings — commitments and votes

Integers are unsigned big-endian. `bytes(X)` is u32 length followed by X, `utf8` frames UTF-8 bytes likewise, `opt` is 00 or 01 followed by the present value. H is SHA3-384 in this profile. Digest fields are raw 48 octets unless specified. Counts denote concatenation, no padding. Reject overflow, noncanonical encodings and trailing bytes.

### BV1. Versioned block header and `block_id` `[Choice 8]`
- **Status:** Not built. Replaces five-domain string `block_id` at `crates/ordering_fast/src/consensus_v2.rs:24-31, 276-365`.
- **Rule:**
  1. Every block `h >= 1` carries one `CanonicalBlockHeaderV1` (`header_version = 0x01`) containing:
     - `height` (`u64 >= 1`), `parent_block_id` (`H384`: `genesis_parent_id` at `h == 1`, else committed parent's `block_id`), `batch_kind` (`utf8`, in active v1 set), `batch_id` (`H384`, tag `0x06`, [Part R](ledger-rows-and-execution-v1.md)), and `payload_hash` (`H384`, tag `0x09`, BV2).
     - `receipt_count` (`u32`), `receipts_root` (`H384`, tag `0x0a`), `changed_entry_count` (`u32`), `state_changes_root` (`H384`, tag `0x0b`), and `effects_root` (`H384`, tag `0x0b`).
     - Whole-state checkpoint fields (BV8): `checkpoint_schedule_epoch` (`u64`), `checkpoint_cadence` (`u64 >= 1`), `prev_checkpoint_height` (`u64`), `prev_checkpoint_state_root` (`H384`), and `state_root` (`opt(H384)`).
     - Clock and optional lane roots: `time_and_late_votes_root` (`H384`, tag `0x0c`), `bridge_exit_root` (`opt(H384)`), `pftl_uniswap_receipt_root` (`opt(H384)`), and `external_lane_export_root` (`opt(H384)`). All three optional lane roots MUST be `None` at every disabled height; when activated later, `bridge_exit_root` and `external_lane_export_root` are per-block and `pftl_uniswap_receipt_root` is cumulative across active route receipts.
  2. Compute `block_id = H(0x0c || "postfiat.consensus.block-id.v3" || canonical_domain_bytes || canonical_block_header_bytes)`.
  3. `block_id` never enters its own preimage. Flipping any bit of `ConsensusV2Domain` or `CanonicalBlockHeaderV1` changes `block_id` and invalidates proposal and QC verification.
  4. Never place an effects hash or state-changes hash inside `state_root`. `state_root` holds strictly the tag-`0x04` domain-wrapped binary sparse Merkle root from [Ledger state by key v1](ledger-state-by-key-v1.md) when due, or `None` when not due.

### BV2. Ordered input, transaction, FastPay, receipt, and state-diff codecs
- **Status:** Not built. Replaces unbound JSON receipts (`crates/types/src/transactions_mempool_receipts.rs:6164-6193`) and transaction-only `payload_hash`.
- **Rule:**
  1. **Complete ordered input (`payload_hash`):** Bind `batch_kind`, ordered FastPay direct confirmations (`fastpay_effects`), and ordered transactions (`transactions`) in one digest:
     `payload_hash = H(0x09 || "postfiat.block-input.v1" || utf8(batch_kind) || u32be(fp_count) || fp_count * H384(fp_input_id) || u32be(tx_count) || tx_count * H384(tx_id))`.
     Empty lists encode with count `0` and zero digests (valid for empty heartbeat blocks with `batch_kind = "transparent"`).
  2. **Signed transaction codec (`CanonicalSignedTxV1`):**
     `0x01 || bytes(unsigned_tx_bytes) || utf8(algorithm_id) || bytes(pubkey_raw) || bytes(signature_raw) || opt(utf8(second_algorithm_id) || bytes(second_pubkey_raw) || bytes(second_signature_raw))`.
     - `unsigned_tx_bytes` begins with `0x01 || u8(tx_kind_tag) || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || utf8(signature_algorithm_id) || ADDR(sender) || u64be(sequence) || u64be(fee) || op_fields`, binding domain and scheme inside the signed text per [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented) (R5, R13).
     - `algorithm_id` MUST equal `signature_algorithm_id`, MUST be in the active `Account` role allowlist, and `pubkey_raw`/`signature_raw` MUST match the exact byte lengths of that scheme (`2,592`/`4,627` for `ML-DSA-87`; `64`/`29,792` for `SLH-DSA-*-256s`).
     - `second_auth` is `Some(...)` **only** for `account_rotate_key` (`tx_kind_tag = 5`, R20 of the signatures spec), signing the exact same `unsigned_tx_bytes` under the new key and scheme, and MUST be `None` for all other kinds. Tag 5 requires Some. Require second_algorithm_id to equal the signed new scheme and belong to the active Account allowlist. Require the submitted new public key to match the signed new key exactly, check both second key and signature lengths for that scheme, decode them and verify the second signature.
     - Signatures use pure-mode FIPS 204/205 with context `b"postfiat-l1-v2/tx/v2"`. `tx_id = H(0x09 || "postfiat.tx-id.v2" || canonical_signed_tx_bytes)`.
     - Tags specified for the transparent/governance projection below (reject undefined or disabled tags at admission, execution and replay). The permanent Base inbound release required for launch still needs its tag, codec and verifier under R1. This table alone cannot instantiate that launch profile. `1 = transparent_transfer`, `2 = payment_v2`, `3 = account_set`, `4 = account_register_fallback`, `5 = account_rotate_key`, `6 = asset_create`, `7 = trust_set`, `8 = issued_payment`, `9 = issued_payment_v2`, `10 = asset_burn`, `11 = asset_clawback`, `12 = escrow_create`, `13 = escrow_finish`, `14 = escrow_cancel`, `15 = owned_wrap`, `16 = owned_recovery_reveal`, `17 = owned_recovery_decide`, `18 = validator_registry_update` (`batch_kind = "governance"` only), `19 = governance_param_update` (`batch_kind = "governance"` only).
  3. **Ordered FastPay input codec (`CanonicalFastPayInputV1`):**
     `0x01 || u8(op_kind: 1=Transfer, 2=Unwrap) || H384(lock_id) || bytes(E)` where E is the canonical body selected by the authenticated historical FastPay profile under [Part R, OPEN R4](ledger-rows-and-execution-v1.md#fastpay-across-rotations). The same selection governs tag 16. Keep the lane disabled until its versioned body, role schemes and bounds are qualified.
     - `fastpay_effects` in `proposal_payload` MUST be sorted strictly ascending by raw 48-byte `lock_id` (duplicates rejected).
     - `fp_input_id = H(0x09 || "postfiat.fp-input.v1" || canonical_fastpay_input_bytes)`.
     - Verify `lock_id` matches the order's derived lock ID, `op_kind` matches `E`, and the historical FastPay domain, role allowlists, issue committee, windows, votes and owner authorization all verify. Use Part R’s validity-start check for direct proof, expiry check for ordered proof and carrier admission rules. A consensus roster interval alone omits the issuance policy.
  4. **Receipt codec and branch-capable `receipts_root`:**
     The following receipt layout is the candidate used by the byte vectors. OPEN R2 must select the complete receipt and fee table before launch. One `CanonicalReceiptV1` is emitted per executed FastPay input (in ascending `lock_id` order) followed by one per batch transaction (in batch order), so `receipt_count == fp_count + tx_count`:
     `0x01 || u8(source_kind: 1=OrderedFastPay, 2=Transaction) || H384(input_id) || u8(status: 0=Accepted, 1=FailedFeeClaimed) || utf8(code) || u64be(fee_charged) || u64be(fee_burned) || u64be(minimum_fee) || u64be(account_reserve) || u64be(state_expansion_fee) || H384(effect_digest)`.
     - Valid blocks contain only `Accepted` (`code = "ok"`) and `FailedFeeClaimed` (`code` must be the unique Part R result and `source_kind == 2`). Transactions failing authentication, schema, disabled-lane, sequence, minimum-fee, or fee-solvency checks invalidate the entire block.
     - The full-burn fixture uses `fee_burned == fee_charged`. Execution and replay use the fee/burn policy in the historical R2 profile.
     - `effect_digest` commits that input's net key mutations sorted strictly ascending by raw key `K`:
       `H(0x0a || "postfiat.tx-effects.v1" || u32be(m) || m * (u8(op: 1=Put, 2=Delete) || bytes(K) || opt(H384(old_value_hash)) || opt(H384(new_value_hash))))`.
       For a `FailedFeeClaimed` receipt, `effect_digest` binds strictly the sender's `account/` mutation (fee debit + sequence increment + initial binding when applicable) and includes `supply_native` exactly when its balance changes. A zero-fee failure in a profile that admits it has no supply mutation.
     - `receipts_root` is the RFC 6962 split-at-largest-power-of-two binary Merkle root (Section 3.4) over `[canonical_receipt[0], ..., canonical_receipt[n-1]]`, enabling `O(log n)` inclusion proofs for any single receipt without downloading the whole list.
  5. **Block state-changes tree (`state_changes_root`) and `effects_root`:**
     From parent state to post-block state (after Phase 7 canonicalization of all compulsory, FastPay, and transaction writes, excluding unchanged puts and absent deletes), list every mutated key `K` strictly ascending by raw bytes of `K`:
     `CanonicalStateChangeV1 = u8(kind: 1=Insert, 2=Update, 3=Delete) || bytes(K) || opt(H384(old_value_hash)) || opt(H384(new_value_hash))`
     (`Insert`: `old=None, new=Some`; `Update`: `old=Some, new=Some, old!=new`; `Delete`: `old=Some, new=None`).
     Compute `state_changes_root` with the same RFC 6962 binary Merkle tree (tag `0x0b`), and bind both trees plus total burned native fees into `effects_root`:
     `effects_root = H(0x0b || "postfiat.block-effects.v1" || u32be(receipt_count) || receipts_root || u32be(changed_entry_count) || state_changes_root || u128be(total_native_fee_burned))`.
### BV3. Unified `committee_root` and derived `ConsensusV2Domain`
- **Status:** Not built. Closes open item C6 of [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md#10-open-items) and R18 of [Multi-Scheme Signatures v1](signatures-multischeme-v1.md#22-part-b-rules-for-the-new-chain-proposed-not-implemented).
- **Rule:**
  1. For any active validator roster sorted strictly ascending by UTF-8 `validator_id` (unique IDs, `member_count = n >= 4`, `quorum = q = n - (n - 1) / 3`), compute the unified `committee_root` (identical to `roster_digest` in [Part R](ledger-rows-and-execution-v1.md)):
     `committee_root = H(0x05 || "postfiat.roster.v1" || u32be(n) || u32be(q) || for i in 0..n: utf8(validator_id[i]) || utf8(algorithm_id[i]) || bytes(pubkey_raw[i]))`.
  2. Every member's `algorithm_id` MUST be in the active `Validator` role allowlist (`ML-DSA-87` default; R18). Because `committee_root` hashes `algorithm_id`, a signer cannot substitute a different scheme under the same committee root.
  3. At height `h >= 1`, the verifier derives `ConsensusV2Domain` exclusively from trusted genesis and the authenticated parent state's active epoch for `h` (`roster_epoch[e_h]` after pre-execution activation as defined in Part R):
     `canonical_domain_bytes = 0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || H384(committee_root)`.
     The domain is **derived**, never trusted from untrusted wire text.

### BV4. Lossless binary codecs using `CompactVoteSet` `[Choice 6]`
- **Status:** `CompactVoteSet` encode/decode exists in `crates/types/src/compact_vote.rs`; consensus wiring and binary outer codecs not built.
- **Rule:** Every certificate and proposal on the new chain uses `CompactVoteSet` byte-for-byte per [Consensus Compact Vote Format v1](consensus-compact-vote-v1.md#4-the-vote-set-byte-by-byte) (version `0x01`, kind `0x01..=0x05`, 48-byte `committee_root`, `u16be(n)`, `u16be(k)`, strictly ascending `u16be(signer_position)`, `u8(scheme_tag)`, `u16be(sig_len)`, `signature_raw`):
  1. **`CanonicalQcRefV1`:** `H384(certificate_id) || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || CanonicalBlockHeaderV1(block)`. Carrying the full `CanonicalBlockHeaderV1` recovers the signed header. The body is fetched by block ID. `phase` is retained for structural parity with `ConsensusV2QcRef` (`consensus_v2_types.rs:65`), and consensus verification strictly requires `phase == Prepare (1)` on every `proposal.valid_qc`, `timeout_certificate.high_qc`, `vote_high_qcs[i]`, and `prior_qcs` entry (matching `consensus_v2.rs:567, 784, 1091`).
  2. **`CanonicalProposalV1`:** `0x01 || u64be(height) || u64be(view) || CanonicalBlockHeaderV1(block) || opt(CanonicalQcRefV1(valid_qc)) || opt(H384(timeout_certificate_id)) || u16be(proposer_position) || bytes(signature_set)`.
     - `signature_set` is a `CompactVoteSet` with `kind = 0x05`, `k = 1`, `signer_position == proposer_position`, `committee_root == domain.committee_root`, `committee_size == n` (rule B18 of `consensus-compact-vote-v1.md`).
     - At `view == 0`, `valid_qc` and `timeout_certificate_id` MUST both be `None`. At `view >= 1`, `timeout_certificate_id` MUST equal `Some(timeout_certificate.tc_id)` for a verified timeout certificate at `(height, view - 1, Precommit)`, and `proposal.valid_qc` MUST equal `timeout_certificate.high_qc` (matching `consensus_v2.rs:526-576`); when `valid_qc = Some(qc_ref)`, `proposal.block` MUST equal `qc_ref.block`.
     - Verifier checks `committee[proposer_position].validator_id == leader_for_view(committee_ids, height, view)` and `vote.scheme_tag == committee[proposer_position].scheme_tag` before checking the signature.
  3. **`CanonicalQuorumCertificateV1`:** `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || opt(CanonicalBlockHeaderV1(block)) || bytes(vote_set)`.
     - `vote_set` has `kind = 0x02` (Prepare) or `0x03` (Precommit) matching `phase` (rule B15), `q <= k <= n`, `committee_root == domain.committee_root`, `committee_size == n`.
     - `block = None` represents an explicit nil-vote quorum that can advance a round without locking or committing a block (matching `consensus_v2_types.rs:100-103`, `consensus_v2.rs:1065`). A committed block's `prepare_qc` and `precommit_qc`, and every `prior_qc`, MUST carry `block = Some(...)`.
     - `qc_id = H(0x0d || "postfiat.consensus.qc-id.v3" || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_block_header_bytes) || bytes(vote_set_raw))`.
  4. **`CanonicalTimeoutCertificateV1`:** `0x01 || u64be(height) || u64be(view) || u8(phase: 1=Prepare, 2=Precommit) || opt(CanonicalQcRefV1(high_qc)) || u16be(k) || k * opt(CanonicalQcRefV1(vote_high_qc[i])) || bytes(vote_set)`.
     - `vote_set` has `kind = 0x04`, `q <= k <= n`, and `vote_high_qcs.len() == k` (rule B17 of `consensus-compact-vote-v1.md`); entry `i` is the Prepare `high_qc` (`phase == 1`, `qc_ref.height == height`, `qc_ref.view <= view`) signed by vote record `i`, or `None`.
     - `phase` MUST equal `Precommit` (`2`) for advancing to `view + 1` (matching `consensus_v2.rs:552`).
     - From `h = 1`, `high_qc` MUST equal the output of `ConsensusV2TimeoutQcRule::MergeSameBlock` (`consensus_v2.rs:1558, 1596-1626`) over `vote_high_qcs`: pick the highest `(height, view, phase)` rank (equivalently highest `view`, since every valid `vote_high_qc` is `(height, <= view, Prepare)`); if multiple distinct QCs at that rank name the **same** block (`CanonicalBlockHeaderV1` + `block_id`), pick the smallest `certificate_id`; if two QCs at that rank name **different** blocks, reject.
     - *Aggregator `high_qc` availability check (Byzantine withholding defense):* Before admitting a standalone `PFTMOV1` timeout vote carrying `vote_high_qc = Some(qc_ref)` into a `CanonicalTimeoutCertificateV1`, the proposer/aggregator MUST already hold and have verified the full `CanonicalQuorumCertificateV1` for `qc_ref.certificate_id` (requesting it via `PFQCRQ1` if absent). A timeout vote citing an unverified or withheld `qc_ref` MUST be excluded from the aggregated TC rather than included blindly; because at least `q` honest validators cite only genuine Prepare QCs available from honest peers, an honest aggregator always forms a complete quorum TC without depending on Byzantine `high_qc` availability.
     - *Design note (why `prior_qcs` verifies every `vote_high_qc`):* Requiring `commit.prior_qcs` to resolve and verify every `Some(qc_ref)` in `vote_high_qcs` — not only the single winning `high_qc` — matches `consensus_v2.rs:826` (via proposal and timeout verification) and stops a Byzantine validator from signing a fabricated higher-view `vote_high_qc` to distort `MergeSameBlock` selection or inject a false same-rank block conflict.
     - `tc_id = H(0x0d || "postfiat.consensus.tc-id.v3" || canonical_domain_bytes || u64be(height) || u64be(view) || u8(phase) || opt(canonical_qc_ref_bytes(high_qc)) || u16be(k) || k * opt(canonical_qc_ref_bytes(vote_high_qc[i])) || bytes(vote_set_raw))`.
  5. **`CanonicalConsensusV2CommitV1`:** `0x01 || CanonicalProposalV1(proposal) || bytes(prepare_qc) || bytes(precommit_qc) || opt(bytes(timeout_certificate)) || u16be(prior_qc_count) || prior_qc_count * bytes(CanonicalQuorumCertificateV1)`.
     - `prior_qc_count <= k_tc` (`0` when `proposal.view == 0`, else `<= timeout_certificate.vote_set.k <= n`).
     - Every `prior_qc` MUST have `height == proposal.height`, `view < proposal.view`, `phase == Prepare`, `block = Some(...)`, and strictly ascending unique `qc_id`s; every `qc_ref` in `proposal.valid_qc` and `timeout_certificate.vote_high_qcs` MUST resolve to a verified `prior_qc` in this list. No surplus unreferenced `prior_qc`s are permitted.
  6. **`CanonicalLateVoteV1` (closing open item C4 of `consensus-compact-vote-v1.md`):**
     `0x01 || u64be(voted_height) || H384(voted_block_id) || u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw`.
     - `signer_position` indexes the verifier's authenticated committee list at `voted_height` (`roster_epoch[recent_block[voted_height].committee_epoch]`), and `scheme_tag` MUST equal that member's scheme record.
  7. **Strict canonical decoding:** Every codec enforces all structural, length, ordering, and range refusals of [Section 3.3](#33-length-bounds-and-canonical-decoding-refusals) and `CompactVoteSet` Section 4.3 **before** allocating variable buffers or running any cryptographic verification. No trailing bytes are permitted; canonical decode followed by re-encode must reproduce the exact input bytes.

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
  3. **Empty-graph verification invariant:** Every commit check (live commit, catch-up, replay, and local checkpoint verification) MUST instantiate a fresh empty `ConsensusV2QcGraph::default()`, verify and insert strictly `commit.prior_qcs` into it, and apply the v3 equivalent of `verify_consensus_v2_commit` against that graph alone. A history-free node and a warm node with populated local stores MUST return identical acceptance and identical rejection on every commit.
  4. **Standalone votes in flight (`PFVOTE1`, `PFTMOV1`):** Individual prepare/precommit and timeout votes sent between validators during a live round use the exact binary formats in BV7 item 3 and sign the exact preimages in item 2; the aggregator verifies each standalone vote and packs the raw signatures into `CompactVoteSet` without re-signing.

### BV6. Block clock root and locked reproposal wire rules
- **Status:** Not built. Replaces JSON `block_time_and_late_votes_root` (`crates/types/src/block_clock_types.rs:136-144`) and disk-read `remembered_block_clock_fields` (`crates/node/src/block_clock.rs:784-796`).
- **Rule:**
  1. Compute the canonical binary clock commitment:
     `time_and_late_votes_root = H(0x0c || "postfiat.clock.v3" || u64be(block_time_ms) || u32be(late_vote_count) || late_vote_count * bytes(canonical_late_vote))`.
     - `late_votes` MUST obey all ordering, span (`1 <= h - v <= 64`), admissibility, deduplication, and active-profile count cap rules in [Part R](ledger-rows-and-execution-v1.md).
     - Each `CanonicalLateVoteV1` is verified with the member's scheme and public key from `roster_epoch[recent_block[v].committee_epoch]`, never hardcoded to ML-DSA-65.
  2. **Reproposal wire availability:** `(block_time_ms, late_votes)` travel inside `proposal_payload` (BV7) on both view-0 proposals and view-change reproposals. They are **not** embedded inside `CanonicalTimeoutCertificateV1`; instead, when `proposal.valid_qc = Some(qc_ref)` fixes a locked block, the reproposal MUST carry the exact `(block_time_ms, late_votes, transactions, fastpay_effects)` of `qc_ref.block`, and every voter MUST verify `time_and_late_votes_root(block_time_ms, late_votes) == proposal.block.time_and_late_votes_root == qc_ref.block.time_and_late_votes_root` and `payload_hash == qc_ref.block.payload_hash` before voting.

**Authority and equality checks.** At each height derive the version and sorted roster from the certified parent and due activations in Part R. All committee members use the same allowed validator scheme and distinct valid keys. Verify each signature with the role applicable at its signing height, including governance and FastPay inside a block. Leader position is ((height mod n) + (view mod n)) mod n. Check outer epoch, actual sender and transport scheme; relaying another voter's signature does not make the relay the voter. Verify each reference's ID, height, view, phase and full header against the resolved QC. For each non-nil vote or QC the header height equals the round height. Both final QCs must be non-nil and match the exact proposal height, view and header, respectively Prepare and Precommit. Nil binds the same domain, height, view and phase with option None; it can neither lock nor finalize. A matching timeout quorum advances the view. Reject references into another epoch or version. All increments are checked.

**Signer persistence.** Provision a genuinely new key once, including at a later admission, using a protected marker outside rollbackable ledger storage. Its signing height is the proposed child height. Bind domain, key identity, verified parent ID/height, per-phase round floors, last signed digests, lock, high QC and retained body to that key. Serialize authorizations. Durably persist new state and required retrievable evidence before releasing each signature. A fresh guard is required at provisioning only. On restart at height one reopen existing marks. Reuse an identical persisted response or decline a duplicate. Reject stale requests and conflicting proposals without disabling a healthy signer. Fence for missing, rolled-back or irreconcilable protected history. Assume the guard cannot be restored to an earlier snapshot; otherwise require an independent monotonic counter/witness checked at every signing transition, even at equal height. Reconcile a lagging ledger through certified replay before voting. Advance to a new signing height only after certified parent verification, clearing height-specific marks and retaining retired-key history.

Before non-nil Prepare validate the complete proposal, timeout evidence and executed outputs; refuse a different block from the durable lock unless the proposal's verified prior Prepare QC for its block strictly exceeds the locked round. Before non-nil Precommit verify a current non-nil Prepare QC for that exact proposal, never regress the lock or accept another block at equal round. Record the Prepare QC as lock. Enforce strictly advancing per-phase floors and no regression below the greatest signed round across phases; timeout signs the actual highest verified Prepare reference or None. On stalled/invalid proposals solicit timeout votes, never manufacture a nil signature for a non-nil vote. Fan out votes and newly formed Prepare QCs to the committee. Pacemakers retry with increasing timeouts after synchrony. [Safety transition reference](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/ordering_fast/src/consensus_v2.rs#L881-L1048)

## Exact encodings — live transfer, committed sync and archive

### BV7. Bounded transport framing, live-round messages, and lock-preserving multi-frame evidence `[Choice 6]`
- **Status:** Not built. Replaces single-line JSON `TransportBatchEnvelope` (`crates/node/src/transport_runtime.rs:560-595`, `crates/node/src/lib.rs:317`).
- **Fault model and liveness premise:** `n >= 4` active validators, `f = floor((n - 1) / 3)`, quorum `q = n - f`, at most `f` Byzantine validators, authenticated point-to-point links, and partial synchrony (bounded message delivery after GST). Because `2q > n + f`, any two quorums intersect in at least one honest validator; after GST, an honest leader for view `v` receives a quorum of timeout votes and every Prepare `prior_qc` held by honest voters, and must be able to broadcast its locked reproposal and all referenced `prior_qcs` without hitting a transport frame ceiling.
- **Rule:**
  1. **Outer transport frames (`PFFRM1` authenticated validator frame and `PFSYNC1` non-validator catch-up frame):** Every peer-to-peer message travels inside one binary frame whose **total encoded length** MUST NOT exceed `MAX_SINGLE_FRAME_BYTES` from the active protocol profile (`4,194,304` bytes / 4 MiB in candidate profiles):
     - **Validator authenticated frame (`PFFRM1`, required for all live-round messages `msg_type ∈ {1, 2, 3, 9, 10}` and permitted for `4..=8`):**
       ```text
       u32be(total_frame_bytes) || "PFFRM1\0\x01"
       || u8(msg_type) || u64be(committee_epoch) || u16be(sender_position) || u64be(nonce)
       || bytes(msg_body)
       || u8(scheme_tag) || u16be(sig_len) || signature_raw
       ```
       The complete frame signing preimage in sender-to-receiver direction is `0x01 || sender_challenge:32 || receiver_challenge:32 || u16be(sender_position) || u16be(receiver_position) || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || u8(msg_type) || u64be(nonce) || H384(H(0x0d || "postfiat.transport.body.v1" || msg_body)) || u8(scheme_tag)` under context `b"postfiat-l1-v2/transport-frame/v2"`. Exact outer overhead is `PFFRM1_OVERHEAD(S) = 38 + S` bytes (`4,665` bytes for ML-DSA-87). The session binding and nonce rule below apply.
     - **Non-validator catch-up frame (`PFSYNC1`, for full nodes, archival peers, and indexers without a committee seat):**
       `u32be(total_frame_bytes) || "PFSYNC1\0\x01" || u8(msg_type) || bytes(msg_body)` (`18`-byte overhead). Accepted ONLY for self-authenticating post-commit catch-up messages (`msg_type ∈ {4=PFQC1, 5=PFQCRQ1, 6=PFBLK1_MSG, 7=PFBLK1_CORE, 8=PFBLKRQ1}`); any `PFSYNC1` carrying `msg_type ∈ {1, 2, 3}` is immediately rejected.
  2. **Proposal payload (`proposal_payload`, bounded at admission by `MAX_PROPOSAL_WIRE_BYTES` from active Choice 6 profile):**
     `CanonicalBlockHeaderV1 || u64be(block_time_ms) || u32be(late_vote_count) || late_vote_count * bytes(CanonicalLateVoteV1) || u32be(fp_count) || fp_count * bytes(CanonicalFastPayInputV1) || u32be(tx_count) || tx_count * bytes(CanonicalSignedTxV1)`.
  3. **Peer wire message bodies (types 9/10 below) and archive container (`PFBLK1`):**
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
       `u64be(height) || u16be(count) || count * H384(qc_id)` (`1 <= count <= n`).
     - **`msg_type = 6` — Single-frame committed block (`PFBLK1_MSG`, post-commit catch-up):**
       Carries a complete `PFBLK1` bundle (below) when outer frame size `<= MAX_SINGLE_FRAME_BYTES` (every view-0 block and small view changes).
     - **`msg_type = 7` — Multi-frame core committed block (`PFBLK1_CORE`, post-commit catch-up):**
       `bytes(proposal_payload) || bytes(CoreCommitV1)`, where `CoreCommitV1` equals `CanonicalConsensusV2CommitV1` with inline `prior_qcs` replaced by `u16be(prior_qc_count) || prior_qc_count * H384(prior_qc_id)`. Sent after `PFQC1` frames deliver every listed `prior_qc`.
     - **`msg_type = 8` — Certified block-range catch-up request (`PFBLKRQ1`, catch-up):**
       `u64be(start_height) || u16be(max_blocks)` (`1 <= max_blocks <= 64`). A responder serves consecutive committed heights from `start_height` using `PFBLK1_MSG` when the bundle fits in one frame, or `PFQC1` frames followed by `PFBLK1_CORE` otherwise.

**Archive PFBLK1.** `u32(total bytes including this field) || "PFBLK1\0\x01" || bytes(proposal_payload) || bytes(CanonicalConsensusV2CommitV1)`. The magic is eight octets. A live proposal, core or archive must carry the same header byte-for-byte in every occurrence referring to that proposal block. The exact sorted unique set of prior IDs must equal the set of all references in the proposal and TC. Reassemble to canonical inline order before verification.

**Locked body service.** Before emitting a non-nil Prepare persist the entire verified proposal_payload and referenced QC evidence keyed by (domain,height,block_id). Keep and serve across restarts until a verified commit at that height supersedes the live entry and the committed body is available from the archive. Before citing a high QC persist its full bytes. At least q−f honest Prepare voters retained the body of any certified Prepare. On a live authenticated connection, type 9 requests `u64(height)||block_id`, type 10 replies `u64(height)||block_id||bytes(proposal_payload)`. Types 4/5 also serve live authenticated QCs, including a current Prepare QC. Types 9/10 and all uncommitted evidence are forbidden on PFSYNC1. Recompute header ID, input list, clock, effects and due root before use. When switching views fetch in parallel from QC signers, retry other peers on delay or invalid data. Bound outstanding requests to one body per active view and at most n distinct referenced QCs per verified TC. Discard duplicates by verified ID, impose per-peer work and byte limits, prioritize the current valid round, and re-request missing evidence independently of frame arrival order. The new leader obtains the body *before constructing* its reproposal. Test loss of the original proposer and restart of a retaining voter. A QC by itself carries no transactions.

**Connection start.** On each ordered live connection exchange fresh unpredictable 32-byte challenges per endpoint. Each signs ASCII "PFHELLO1" || domain || u16(sender) || u16(receiver) || sender_challenge || receiver_challenge under context "postfiat-l1-v2/transport-hello/v1". Authenticate against the scheduled roster, reject equal peers or reused local challenges, and accept no live frames before mutual verification. Use these challenges and positions exactly once in the frame signing preimage in BV7.1. The receiver verifies against its own connection and direction. Start each direction's nonce at 1, require strictly increasing within this connection, re-handshake on reconnect, restart, epoch change or exhaustion. These preimage additions add no frame bytes. PFSYNC1 has no signer authority; bound all parsing and verify all post-commit evidence against the requested height.

**Size rule.** Use §3.5 with checked wide arithmetic at genesis and schedule admission, taking the maximum signature size across all applicable sending and signing rosters, including outstanding historical evidence. Fit every independently transmitted body, including type 10 and one QC; fit a full core and live proposal. A multi-frame catch-up receiver can receive the core first and fetch its missing QCs by ID. Allocate only for one parent-linked bounded candidate and reject advertised surplus, duplicates or unrelated QCs. Stream the full archive locally. Bound every nested bytes(), count, single frame and total archive in its own field width, **including PFBLK1 ≤ u32::MAX**, sealed journal ops and the full Part S record in u64. A large transport limit cannot legalize a nonrepresentable archive. Measure legal maxima and adversarial structural maxima separately.

## BV8. Schedule, replay and proof consumers

Launch with (epoch=0,N=1,last_height=0,last_root=wrapped_genesis). Every header signs the prior certified checkpoint pair and the active epoch/N. At height h require Some(wrapped result) exactly when h=last_height+N, otherwise None. Only after accepting that block advance the local checkpoint reference. Under permanent N=1 reject any cadence update. Under governed N, tag 19 names `checkpoint_cadence` as a u64 in an atomic parameter bundle, with first-effective height a. Require C=a−1 to be a future due checkpoint under the old schedule, 1≤new_N≤profile.max_cadence, and capacity for the entire suffix. At C certify the old schedule, at a delete the pending bundle, increment derived epoch once and install new_N. Next due is C+new_N. Preclude overlapping schedules, overflow and ordinary writes to the derived epoch. The state stores neither its own root nor its own block ID. The block at h+1 fills recent_block[h] with the ID of h.

**Replay.** Starting from verified parent state, first derive authority, verify the complete certificate in an empty temporary QC graph, re-execute all ordered inputs and compulsory work, and compare the complete header and every signed output. Stage privately. Commit with [Part S](ledger-state-by-key-v1.md) only after all comparisons succeed. The released legacy proposal and certificate votes also sign effects fields; their v2 block reference lacks the new generic receipts and ordered FastPay commitments. No legacy ID or certificate verifies this profile. [Released verifier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c/crates/ordering_fast/src/consensus_v2.rs#L486-L576)

**Public input v1.** Canonical statement is 01 || canonical_domain_bytes || u64(h) || block_id || canonical_header || u8(kind) || bytes(claim). Require exact verified block ID, header height and domain at h. Kinds 1/2 open receipt/change: claim = u32(index)||u32(count)||bytes(leaf_bytes); witness = u16(siblings)||48-byte siblings bottom-up. Check count equals signed count, index<count, derive exact branch directions and length from §3.4. At n=3,index=2 one sibling suffices. Kind 3 is a state query: claim = bytes(K)||opt(bytes(V)); witness is verified complete checkpoint rows plus complete certified PFBLK1 suffix through h, or complete certified replay from origin. Rebuild and check checkpoint root/authority and every intervening block before looking up K. All kinds require authenticated origin/authority and commit evidence in addition to the opening; use verified replay to establish authority. The launch contract needs no wallet proof server. Full-list verification against payload_hash is required for transaction membership; it has no transaction branch. A receipt/change proof finalizes in its own block. Unavailable checkpoint data can require more than N−1 blocks of replay.

**OPEN B1 — consumer qualification.** For each enabled finality consumer choose this statement verbatim or a versioned route-specific public input binding it. Recommend the second for routes with additional facts. Publish byte offsets, guest image and verification key hashes, deployment pins and negative cross-route/version cases before enabling that route. Day-one node, signer, archive/replay, RPC and SDK must check the selected format. Deferred pfUSDC egress, PFT lane export and Uniswap receipt guests and registry exporters cannot claim verification until individually ported and tested.

## 3. Exact binary wire layouts and hash preimages (normative)

Integers are unsigned big-endian (`u8`, `u16be`, `u32be`, `u64be`, `u128be`). Concatenation (`||`) adds no framing. `bytes(x) = u32be(len(x)) || x`; `utf8(s) = bytes(s.as_bytes())`; `opt(None) = 0x00`; `opt(Some(x)) = 0x01 || x`. `H(x)` is raw SHA3-384 (48 bytes). `H384` is 48 raw bytes; `ID32` is 32 raw bytes; `ADDR` is fixed-width `L` raw bytes (`L = 32` proposed in `signatures-multischeme-v1.md` O1).

### 3.1 Exact byte layouts of `CanonicalBlockHeaderV1` and `ConsensusV2Domain`

`canonical_block_header_bytes` concatenates all 20 fields below in exact order with zero implicit padding (`492` bytes for `batch_kind = "transparent"`, `state_root = Some(...)`, and disabled lane roots `None`; `<= 657` bytes maximum when `len(batch_kind) == 32` and all four optional roots are `Some`):

| # | Field | Wire encoding | Size (B) | Source / rule |
|---:|---|---|---:|---|
| 1 | `header_version` | `u8` (`0x01`) | 1 | Fixed v1 header version (BV1) |
| 2 | `height` | `u64be` (`>= 1`) | 8 | `parent.height + 1` |
| 3 | `parent_block_id` | `H384` | 48 | `genesis_parent_id` at `h == 1`, else parent `block_id` |
| 4 | `batch_kind` | `utf8` (`1..=32` ASCII) | `5..=36` | Active v1 set: `"transparent"` or `"governance"` |
| 5 | `batch_id` | `H384` | 48 | Tag `0x06` (parent-bound batch) |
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
| 18 | `bridge_exit_root` | `opt(H384)` | `1` or `49` | `None` at every disabled height (per-block when enabled) |
| 19 | `pftl_uniswap_receipt_root` | `opt(H384)` | `1` or `49` | `None` at every disabled height (cumulative when enabled) |
| 20 | `external_lane_export_root` | `opt(H384)` | `1` or `49` | `None` at every disabled height (per-block when enabled) |

`canonical_domain_bytes` (derived by the verifier, never copied from untrusted wire text) concatenates the version byte plus 5 domain fields:
`0x01 || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || u64be(committee_epoch) || H384(committee_root)`.

### 3.2 Hash tags and preimages owned or shared by this specification

Control-byte tags `0x00..=0x0e` are disjoint from registered printable-ASCII (`>= 0x20`) domains passed to `crypto_provider::hash_bytes` (`crates/crypto_provider/src/lib.rs:250-256`, which prepends `domain || 0x00` without itself enforcing printable ASCII). Tags 0 through 4 are defined in [Ledger state by key v1](ledger-state-by-key-v1.md); tags below are defined here and shared byte-for-byte:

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
| `chain_id`, `validator_id`, receipt `code` | `1..=64` UTF-8 bytes, no ASCII control bytes | New-chain text bound |
| `algorithm_id`, `batch_kind` | `1..=32` ASCII bytes | Closed allowlists only |
| `CanonicalBlockHeaderV1` | `<= 657` bytes | Exact maximum with 32-byte `batch_kind` and all optional roots present |
| `CanonicalQcRefV1` | `<= 722` bytes | `48 + 8 + 8 + 1 + 657` |
| `CompactVoteSet.committee_size` (`n`) | `1..=1,024` decode bound; `4 <= n <= profile.max_active_validators` in consensus | Matches `COMPACT_VOTE_SET_MAX_COMMITTEE` (`compact_vote.rs:23`) |
| `CompactVoteSet.vote_count` (`k`) | `1` for kind `0x05`; `q <= k <= n` for kinds `0x02..=0x04` (kind 1 unused) | Rejects `k == 0`, `k > n`, non-ascending positions |
| `scheme_tag` and `sig_len` | `0x01` (3,309 B), `0x02` (4,627 B), `0x03`/`0x04` (29,792 B, reserved); all others refused | Byte-for-byte with `compact_vote.rs:62-79` |
| `prior_qc_count` | `0` at `view == 0`; `<= timeout_certificate.vote_set.k` at `view >= 1` | Strictly ascending `qc_id`, all referenced |
| `late_vote_count` | `<= min(max_late_votes_per_block(n, q), profile.max_late_votes_per_block)` | Strictly ascending `(voted_height, signer_position)` |
| `proposal_payload` | `<= profile.max_proposal_wire_bytes` | Checked before decoding inner vectors |
| Single peer frame (`PFFRM1` / `PFSYNC1`) | `<= profile.max_single_frame_bytes` (`PFFRM1` overhead `38 + S` = `4,665` B for ML-DSA-87; `PFSYNC1` overhead `18` B) | Applies to `PFPROP1`, `PFVOTE1`, `PFTMOV1`, `PFQC1`, `PFQCRQ1`, `PFBLK1_MSG`, `PFBLK1_CORE`, and `PFBLKRQ1` |
| Archive/WAL bundle (`PFBLK1`) | `<= MAX_BLOCK_EVIDENCE_BYTES(profile)` | Unbound-by-4MiB archive cap preserving every legal lock |

**Active v1 transaction `op_fields` binary layouts (inside `CanonicalSignedTxV1.unsigned_tx_bytes`):**
Each of the following proposed tags appends exact big-endian fields after `0x01 || u8(tx_kind_tag) || utf8(chain_id) || H384(genesis_hash) || u32be(protocol_version) || utf8(signature_algorithm_id) || ADDR(sender) || u64be(sequence) || u64be(fee)`:

| `tx_kind_tag` | Kind | Exact `op_fields` binary layout |
|---:|---|---|
| `1` | `transparent_transfer` | `ADDR(to) \|\| u64be(amount > 0)` |
| `2` | `payment_v2` | `ADDR(to) \|\| u64be(amount > 0) \|\| u8(memo_count <= 4) \|\| memo_count * (bytes(memo_type: <= 64) \|\| bytes(memo_format: <= 64) \|\| bytes(memo_data: <= 256))` (total memo bytes across all entries `<= 512`, matching `core_chain.rs:301-305`) |
| `3` | `account_set` | `u32be(set_flags) \|\| u32be(clear_flags)` (disjoint allowed bits only) |
| `4` | `account_register_fallback` | `H384(fallback_pubkey_hash)` |
| `5` | `account_rotate_key` | `bytes(old_pubkey_raw) \|\| utf8(new_scheme_id) \|\| bytes(new_pubkey_raw)` (requires `second_auth = Some(...)`) |
| `6` | `asset_create` | `utf8(code: 1..=32) \|\| u32be(version >= 1) \|\| u8(precision: 0..=18) \|\| utf8(display_name: 0..=64) \|\| opt(u128be(max_supply > 0)) \|\| u32be(flags)` |
| `7` | `trust_set` | `ADDR(account) \|\| ADDR(issuer) \|\| H384(asset_id) \|\| u64be(limit) \|\| u64be(reserve_paid) \|\| u32be(flags)` (`limit == 0` closes iff balance and escrow are 0 and unfrozen) |
| `8` | `issued_payment` | `ADDR(to) \|\| H384(asset_id) \|\| u64be(amount > 0)` |
| `9` | `issued_payment_v2` | `ADDR(to) \|\| H384(asset_id) \|\| u64be(amount > 0) \|\| u8(memo_count <= 4) \|\| memo_count * (bytes(memo_type: <= 64) \|\| bytes(memo_format: <= 64) \|\| bytes(memo_data: <= 256))` (total memo bytes `<= 512`) |
| `10` | `asset_burn` | `H384(asset_id) \|\| u64be(amount > 0)` |
| `11` | `asset_clawback` | `ADDR(holder) \|\| H384(asset_id) \|\| u64be(amount > 0)` |
| `12` | `escrow_create` | `ADDR(recipient) \|\| u8(asset_kind: 0=NativePFT, 1=Issued) \|\| [if 1: H384(asset_id)] \|\| u64be(amount > 0) \|\| bytes(condition: 0..=128) \|\| u64be(finish_after) \|\| u64be(cancel_after)` |
| `13` | `escrow_finish` | `H384(escrow_id) \|\| ADDR(owner) \|\| ADDR(recipient) \|\| bytes(fulfillment: 0..=128)` |
| `14` | `escrow_cancel` | `H384(escrow_id) \|\| ADDR(owner)` |
| `15` | `owned_wrap` | `utf8(owner_scheme_id) \|\| bytes(owner_pubkey_raw) \|\| u64be(amount > 0)` (derive the wrap ID from the signed tx_id under Part R) |
| `16` | `owned_recovery_reveal` | `u8(op_kind: 1=Transfer, 2=Unwrap) \|\| H384(lock_id) \|\| bytes(E)` |
| `17` | `owned_recovery_decide` | `u64be(submitted_at_height) \|\| bytes(signed_order_canonical_bytes) \|\| u16be(att_count) \|\| att_count * bytes(cancel_attestation_canonical_bytes)` |
| `18` | `validator_registry_update` | `gov_payload \|\| gov_quorum_sigs`, where `gov_payload = registry_core \|\| opt(bytes(control_signature_raw))`, with `registry_core = u64be(governance_nonce) \|\| u8(op: 1=ADMIT, 2=REMOVE, 3=ROTATE_KEY) \|\| u64be(first_effective_height) \|\| utf8(validator_id) \|\| opt(utf8(algorithm_id) \|\| bytes(pubkey_raw))` (`batch_kind = "governance"` only) |
| `19` | `governance_param_update` | `gov_payload \|\| gov_quorum_sigs`, where `gov_payload = u64be(governance_nonce) \|\| u64be(first_effective_height) \|\| u8(entry_count: 1..=16) \|\| entry_count * (utf8(name) \|\| u8(value_kind: 1=u64, 2=bytes) \|\| [u64be(v) \| bytes(v)])` (`batch_kind = "governance"` only; entries sorted strictly ascending by `name`) |

- **Tag 18 key control.** ADMIT and ROTATE_KEY require both key and proof options present. The named new Validator key signs `0x01 || canonical_domain_bytes || u8(18) || registry_core` under pure-mode context `b"postfiat-l1-v2/registry-control/v1"`. Check its allowed scheme, key/signature lengths, decoding and signature. REMOVE requires both options absent. Governance signs the whole gov_payload including the proof. The pending row retains the verified registry change.
- **Governance quorum signatures (`gov_quorum_sigs`, kinds 18 and 19):** `u16be(k) || k * (u16be(signer_position) || u8(scheme_tag) || u16be(sig_len) || signature_raw)` with `q_g <= k <= n_g`, strictly increasing distinct `signer_position < n_g`. Resolve the ordered Governance members, threshold q_g, member IDs and authorized keys/suites from the authenticated Governance authority effective at execution height under R1. Require the indicated member’s Governance suite and exact signature length. G5/G11 must select and encode that authority and any fallback before enabling governance. Consensus ordinals and keys have no implicit Governance authority. Each governance signer signs `0x01 || canonical_domain_bytes || u8(tx_kind_tag) || gov_payload || utf8(governance_member_id) || u8(signer_scheme_tag)` under pure-mode context `b"postfiat-l1-v2/governance/v2"`. Keeping governance quorum signatures outside `CompactVoteSet` preserves `CompactVoteSet`'s strict kind set `0x01..=0x05` byte-for-byte (`crates/types/src/compact_vote.rs:42-59`).

### 3.4 RFC 6962 binary Merkle tree for `receipts_root` and `state_changes_root`

For an ordered list `L` of `n` canonical byte strings under `(tag, empty_label, leaf_label, node_label)`:
- If `n == 0`: return `H(tag || empty_label)`.
- If `n == 1` at original index `start`: return `H(tag || leaf_label || u32be(start) || L[start])`.
- If `n >= 2` spanning `[start, end)`: let `k = 1 << ((end - start - 1).bit_length() - 1)` (the largest power of two strictly less than `end - start`). Return `H(tag || node_label || merkle(start, start + k) || merkle(start + k, end))`.


For an opening recursively split the interval as above until the target singleton. Consume siblings walking back up, using the side of the target at each split. Require exactly that many 48-byte siblings.

### 3.5 Frame arithmetic

Let D=657 (structural header ceiling), R=65+D, S=largest permitted signature, k=n for validation bounds, P=max proposal_payload bytes, V(j)=54+j*(5+S). Smaller k in the examples describes a particular retained set. It never caps verifier acceptance below n.

```text
Q = 1+8+8+1+1+D+4+V(k)
T = 1+8+8+1+(1+R)+2+k*(1+R)+4+V(k)
A = 1+8+8+D+(1+R)+49+2+4+V(1)
live = 4+P+4+A+1+4+T+2+48*k
coreCommit = 1+A+2*(4+Q)+1+4+T+2+48*k
core = 4+P+4+coreCommit
archive = 20+P+coreCommit-48*k+k*(4+Q)
```

Add authenticated frame overhead 38+S to live, core, 14+Q and 8+48+4+P (body reply). Apply the maximum also to standalone votes, timeouts, fetch requests and bounded sync. Pack whole QCs in frame-size order until adding the next would exceed the negotiated cap. In the following structural examples P=2 MiB, the single-frame ceiling is 4 MiB and S=4627. The archive column includes all distinct prior QCs. A transparent due header with disabled lanes is 492 bytes; 657 is a decoder bound.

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

## Encoding vectors and signed conformance

The following executable Python checks synthetic bytes. Placeholder public keys, signatures, genesis and post-state constants exercise framing and digest dependencies only. An empty change-tree hash is a primitive fixture; an empty heartbeat still writes clock and history. Receipt tampering changes receipts_root, effects_root and block_id. A change-leaf mutation changes state_changes_root, effects_root and block_id. Changed signed inputs change their IDs, payload_hash, batch_id and block_id. Only re-execution checks whether their receipts and row changes are correct.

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
# Synthetic imported digests; no genesis or state-transition check in this example.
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

**Signed vectors — NOT BUILT.** Generate offline deterministic test keys independent of these byte patterns. Publish chain ID, genesis signed file and digest, complete profile/allocations, public keys and roles, roster/epoch, exact parent state and ID, raw ordered inputs, clock evidence, receipts/charges, net row bytes, due root, header, domains, all signing preimages, signatures, positions, QC/TC IDs, references, all frames/archive and expected verifier outcome. Verify with independent encoder and actual empty-graph and warm replay verifiers. No production key is needed.

1. Block 1 has funded account transfer, fee-claimed failure and a wrap. Confirm that committed output only at a later height. Include a nonempty receipt and change opening, a heartbeat and all three disabled roots absent.
2. Produce a real view change with distinct voter refs and two *equal-view* Prepare QCs for one block with different signer subsets. Check smallest ID wins. Test missing, surplus and unequal references, conflicting highest blocks, nil and incorrect-phase QCs, wrong leader/parent, stale signer, missing body and restart.
3. Test 6→5, rotate, then A→B→A and a parameter-only activation; old late vote uses old version and keys. Exercise a governed 1→4 switch, empty and dirty intervals with delete/recreate, a non-due forbidden root, missing due root and a stale intermediate-state claim. For permanent N=1 reject the amendment.
4. Run legal maximal proposals, multi-frame fetch and replay after proposer loss. Publish separate structural ceiling fixtures and overflow refusals. Alter each header field and signing context independently, including prior checkpoint, receipt and clock. Reject across all live and replay paths.
