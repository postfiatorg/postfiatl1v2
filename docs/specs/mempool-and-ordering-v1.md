# Mempool and Ordering Specification v1

**Source revision** `13a1affac19915333bf46854d352a5d45d9dff2f`. Consensus v2 orders one block at a time. The protocol rules in §§3–5 use MUST and MUST NOT. The node procedures explain how this revision implements them. Local admission, scheduling and timeout defaults are separate from block validity. Section 7 explains how to select rules by height. Appendix A lists tests and Appendix B identifies the literature.

## 1. Problem, terms, and non-negotiable safety rules

The node decides which pending transactions to propose. Validators must agree on the resulting block even when their queues differ.

- **`crates/mempool_dag`** validates a batch and commits its contents to a `BatchReference` consisting of `batch_id`, `payload_hash` and `transaction_count`. The node owns the pending file and peer exchange.
- **`crates/ordering_fast`** orders references, selects the proposer and checks Consensus v2 evidence. The node supplies execution, durable signing and timers (`crates/ordering_fast/src/lib.rs`, `crates/ordering_fast/src/consensus_v2.rs`, Sections 3–5).

### Key terms

A **round** is a height `h ≥ 1` and a view `v ≥ 0`. A new height starts in view zero. A **QC** certifies a common domain, round, phase and optional block with a quorum of distinct committee votes. A **TC** certifies a timeout. Only a Precommit-phase TC can justify the next view's proposal.

A validator's **`high_qc`** tracks its highest recorded Prepare QC. Its **`locked_qc`** records the Prepare QC on which it authorized Precommit. A TC's **`high_qc`** is selected from the reports it contains. These can differ when messages arrive late.

A **batch** is an ordered collection of transaction families. A **reference** commits to its contents but carries no payload. A **heartbeat** is a height-bound empty batch. **Admission** means a node accepted a pending entry. **Deferral** leaves it for later selection. A **key edit** changes account authority or guard settings. **FastLane primary** groups the fast payment and exchange operations carried in the batch.

A **domain** identifies one chain and committee. **Prepare** votes endorse a proposed block. **Precommit** votes follow a Prepare quorum certificate (QC). A **timeout certificate** (TC) carries quorum evidence for leaving a view. A **mark** is a durable highest authorized round. **Nil** means no block. **Reproposal** preserves the elected block while changing the proposal round.

A **root account** keeps a stable identity while rotating its everyday key. **Root business** uses root authorization for transactions other than authority edits. A **ticket-funded edit** uses a prepaid entitlement with zero transaction fee. A **registered profile** resolves validator keys through the effective roster. **FastPay** confirms payments through committee evidence before block inclusion. A **sidecar** is a local file caching a tip hint.

### Non-negotiable safety rules

1. **Unique commit per height.** Within a fixed committee domain and the fault bound in Section 2, two verified commits at one height MUST name the same block. Section 4.4 gives the argument.
2. **Persist before signing.** Hold the height guard through authorization, durable safety-state replacement and signature construction. Persist the verified Prepare QC before writing a lock that references it.
3. **Commit only on non-nil Precommit.** A nil QC cannot authorize a lock or commit. After activation the node requires the complete verified v2 commit, including the matching Prepare QC.
4. **Verify at the signed height.** Resolve the appropriate registry, vote encoding and timeout rule even for delayed evidence. Using today's keys or switching a historical encoding can invalidate replay (`crates/node/src/consensus_artifacts_compact.rs`, `crates/node/src/consensus_v2_store.rs`, Section 7).

## 2. Fault model and trust assumptions

For a nonempty committee of `n` equally counted validators, the fault allowance and quorum are

```text
f = floor((n - 1) / 3)
q = floor(2n / 3) + 1 = n - f
```

For `n = 4`, `f = 1` and `q = 3`. For `n = 6`, `f = 1` and `q = 5`. Any two quorums intersect in at least `2q - n > f` members, including an honest signer.

Safety assumes at most `f` Byzantine members, authentic committee keys, unforgeable signatures, collision-resistant commitments and durable, non-rollback signing state. Honest validators must check transaction validity, parent linkage and deterministic execution. The ordering verifier sees hashes. Its single-domain argument assumes correct governance and registry transitions across epochs.

## 3. Canonical batch commitment

**Normative core.** A verifier MUST check the domain, family constraints, count and encoded payload bounds. It MUST recompute the complete reference using the applicable family domain. It MUST NOT accept local admission, fee priority or a matching ID alone as proof of payload validity.

### How the limits compose

Every applicable row must pass independently. KiB and MiB are binary units. The count and byte limits on a committed batch apply even when a local selection budget permits a first oversized entry.

Batch bounds apply across families. Profile and evidence rows apply only when that profile or format is selected. Local rows describe this node’s policy and defaults.

| Scope | Object | Limit | Measurement | Enforcer |
| --- | --- | --- | --- | --- |
| Batch | Batch transaction count | 1,024 | Transactions across all batch families | Batch pre-execution and builder |
| Batch | Early witness check | 1,048,576 bytes | Public-key and signature text, including both swap legs. FastLane has separate checks. | Pre-execution |
| Batch | Batch payload | 1,048,576 bytes | Serialized payload tuple | Batch builder and payload verifier |
| Profile | Verification work | 4,096 units by default | Include external work and reserve 512 units per missing protected edit. | Account budget |
| Profile | Protected edit | 128 KiB | Serialized eligible edit. Protect first paid and sole ticket-funded edit. | Account budget |
| Profile | Root controls per batch | 4 | Selected root-authority operations | Batch builder |
| Profile | Ticket-funded edits per batch | 1 | Zero-fee ticket-funded key edits | Batch builder |
| Profile | Other bytes | 786,432 bytes | Full serialized batch less actual protected edit sizes. Reserve both slots even if empty. | Batch builder |
| Evidence | Compact v1 committee size | 1,024 | Committee size encoded in one compact vote set | Compact decoder |
| Evidence | Compact vote count | `1..=n` | Distinct vote records in the set | Compact decoder |
| Evidence | Compact proposal vote count | 1 | Signer records in a compact proposal slot | Compact decoder |
| Evidence | Historical prior QCs | At most `n` | Distinct prior QCs required by historical TC ancestry | TC ancestry verifier |
| Evidence | Bounded TC ancestry | 0 or 1 | Full elected Prepare QC if present | TC ancestry verifier |
| Evidence | Compact v2 committee | 35 root or 64 legacy | Committee size when v2 codec selected | Decode policy |
| Profile | Active root-key committee and FastPay inputs | 7 validators and 16 inputs initially, then 25 and 64 after the independent recovery gate | Height-selected profile limits | Activation logic in §7 |
| Local | Signed transfer, payment v2, escrow, NFT or offer input | 128 KiB | Input JSON bytes | Local admission |
| Local | Eligible asset input | 128 KiB, or 4 MiB with the accounts feature and registered profile | Asset JSON bytes | Local admission |
| Local | Root-authorized swap allowance | 128 KiB plus twice the root signature length for each root-authorized leg | Parsed swap admission representation | Local admission |
| Local | FastLane primary admission | 128 KiB | Canonical FastLane bytes | Local admission |
| Local | Ordinary pending entries | 1,024 | Admitted entries excluding the separate key-edit queue | Pending-file manager |
| Local | Pending entries per sender | 64 | Ordinary entries for one sender | Pending-file manager |
| Local | Root-business pending entries | 64 | Root business, also counted against the ordinary pending limit | Pending-file manager |
| Local | Key-edit queue | 64, with one per account | Pending key edits | Key-edit queue |
| Local | Selection count | 1,024 | Selected entries before reduction | Validator loop |
| Local | Selection estimate | 2,000,000 bytes including 1,024 for envelope | Escaped JSON estimate before final batch reduction | Validator loop |
| Local | Legacy state file | 256 MiB maximum, restricted above 224 MiB | Local state-file size and growth | Legacy state path |
| Local | Fresh Prepare JSON | 3,000,000 bytes | Exempts verified Precommits and required reproposals | Proposal transport path |
| Local | Peer-share message | 256 entries | Entries in one peer-share message | Peer sharing |
| Local | Peer-share body estimate | 2,000,000 bytes, with a single-entry exception | Estimated message body | Peer sharing |
| Local | Outbound jobs | 64 per peer per topic | Queued share or timeout jobs | Peer workers |
| Local | Per-peer receive queues | 16 shares, 64 timeout votes and 4 certificates | Queued inbound messages | Peer receiver |
| Local | Received-ID tracking | 16,384 | Recently observed entry IDs | Peer receiver |
| Local | View synchronization | 64 views ahead and 64 view buckets | Accepted future votes and retained buckets | Validator loop |
| Local | Retained batch and reply | One frame for batch | Reply allows two frames plus 128 KiB. | Recovery |
| Local | Recent recovery search | 512 requests | Vote requests examined for retained data | Reproposal recovery |
| Local | Catch-up | 64 blocks per window and 1,024 passes per trigger | Missing-block recovery work | Catch-up worker |
| Local | Plaintext frame | 4 MiB ordinary or 128 MiB registered | One transport frame | Transport |
| Local | Profile block | 64 MiB | Profile block payload | Profile transport |
| Local | Signer message allowance | Profile block size plus 64 KiB | Isolated-signer message | Validator signer |
| Local | Hex-bearing signer request | 134,414,336 bytes | Request body | Validator signer |
| Local | Service capacity | 256 connections, 16 handlers and 4,096 requests per connection | Concurrent service use | Validator transport |
| Local | Proposal staging | 1,024 directories | Guarded staging directories | Transport staging |

For example, an asset request that fits the registered 4 MiB allowance still fails if its encoded batch tuple is 1,048,577 bytes. Raising the transport cap cannot admit that batch.

### 3.1 Admission and fee selection

**Local state.** Admission starts with the committed ledger plus confirmed FastPay effects awaiting a block. The node reuses pending execution checkpoints for the relevant family prefix and file version. Transfer and asset quotes use the same snapshot mechanism. Appending takes the mutation lock and rechecks the file version. A conflict requires a fresh dry run.

**Ordinary entries.** The pending limit is 1,024 excluding key edits, with 64 per sender. A transfer must pass structural, destination and chain checks. The node refuses duplicate IDs and occupied sender sequences, checks the account, sequence, minimum fee and funds before signature work, then executes the candidate and checks affected later families. Atomic swaps require both owners free of pending transactions and block further ordinary submissions by either owner. Deposits check the appropriate root or ordinary sequence.

**Fee floor and priority.** For transfers and payments v2 the minimum starts at one unit per started 512 weighted bytes, with a floor of one, plus any successor verification charge and ten units for a new, distinct destination account. The debit must cover amount plus fee without overflow. Transfer weight includes signing bytes, algorithm ID, public key hex and signature hex. Payment v2 uses the transaction ID preimage length. Paying more neither replaces an occupied sequence nor buys an earlier slot in the ordinary batch scan.

**Root authority.** The separate key-edit queue admits one per account, up to 64. Root business also has a 64-entry bound and counts toward the ordinary limit. Rank each edit by the first height at or after admission that matches the first address byte modulo 64. This rank gives priority, without requiring the batch builder to wait for that height. At capacity, eviction skips the first four edits and selects the largest strictly later `(service height, index)` among eligible entries, only when all 64 edits are active. Otherwise the node refuses the incoming edit. It replays deferred business after edits.

### 3.2 Batching, deferral and eviction

1. **Restore sequence order.** Stable-sort each sender's entries within its existing positions in each family. Swaps use dependencies from both owners, taking the earliest ready index and appending unresolved entries in input order for execution checks.
2. **Select on a working ledger.** Consider root-authority assets first, ordered by service height with stable precedence for prepaid-eligible operations. Select at most four, including at most one zero-fee ticket. Then scan transfers, payments v2, ordinary assets, atomic swaps, FastLane primary, escrows, NFTs and offers. Defer dependent senders where controls or exports exceed capacity. A deferred swap leg propagates deferral to both owners.
3. **Respect distinct byte budgets.** The loop defaults to 1,024 transactions and an estimated 2,000,000 escaped JSON bytes, including a 1,024-byte envelope allowance. After the first selection, check both the escaped estimate and projected compact payload. Ordinary overflow defers the remainder. The first-entry exception allows progress as budgets shrink. The batch builder still enforces 1 MiB. Fresh Prepare requests separately cap embedded JSON at 3,000,000 bytes, exempting verified Precommits and required reproposals.
4. **Bound execution work.** Root accounts default to 4,096 verification units including external work. Reserve capacity for one paid and one ticket-funded eligible edit, each up to 128 KiB and four root verification charges. On the legacy state-file path, growth above the 224 MiB headroom threshold is restricted and the file limit is 256 MiB. Over-budget multi-entry selections retry at half the selected count. A lone state-growing offender is dropped, while a lone account-budget failure returns an error.
5. **Keep in-flight entries.** The validator loop retains selected IDs while proposing. The removing builder consumes them. Both remove by ID under the lock so concurrent arrivals survive. Height entry and successful local finalization trigger pruning of committed or unexecutable entries.

### 3.3 Backward-compatible hash domains

The batch domain requires a nonblank chain ID, a 96-character lowercase hex genesis hash and a positive protocol version. The count cap spans all families. The 1,048,576-byte cap applies to the serialized payload tuple. Hashing uses domain-separated SHA3-384.

Use the newest nonempty family below, preserving earlier domains when newer vectors are empty. Both suffixes follow `postfiat.mempool.`. A heartbeat must be empty and binds its positive height. Recompute the ID and require equality of the complete reference.

| Family added | Payload / reference suffix |
| --- | --- |
| Transfers | `payload.v2` / `batch_reference.v1` |
| Payments v2 | `payload.v3` / `batch_reference.v2` |
| Assets | `payload.v4` / `batch_reference.v3` |
| Escrows | `payload.v5` / `batch_reference.v4` |
| NFTs | `payload.v6` / `batch_reference.v5` |
| Offers | `payload.v7` / `batch_reference.v6` |
| Atomic swaps | `payload.v8` / `batch_reference.v7` |
| FastLane primary | `payload.fastlane.v1` / `batch_reference.fastlane.v1` |
| Heartbeat | `heartbeat.payload.v1` / `heartbeat.batch.v1` |

**Payload bytes.** Use compact `serde_json::to_vec` on the ordered tuple. Start with chain ID, genesis hash and protocol version. Append vectors in this sequence, retaining empty vectors within the selected layout.

- Transfers through offers use the prefix ending at the selected family of `transactions, payments_v2, asset_transactions, escrow_transactions, nft_transactions, offer_transactions`.
- Swaps insert `atomic_swap_transactions` immediately after assets in the full layout. FastLane inserts `fastlane_primary_transactions` immediately after swaps.
- A heartbeat replaces all vectors with the string `"heartbeat"` and the height.

**Reference bytes.** Each digest is lowercase hex of SHA3-384 over the full domain, one zero byte and the input. Hash the payload first. For the batch ID hash LF-terminated `key=value` lines ordered `chain_id, genesis_hash, protocol_version, payload_hash, transaction_count`. Use decimal integers. Apply these suffix rules before hashing.

| Layout | Additional lines or replacement |
| --- | --- |
| Transfers | None |
| Payments through offers | Append `legacy_transfer_count, payment_v2_count, asset_transaction_count, escrow_transaction_count, nft_transaction_count, offer_transaction_count` through the selected family. |
| Swaps | Use all six counts and insert `atomic_swap_transaction_count` after the asset count. |
| FastLane | Append only `fastlane_primary_count`. |
| Heartbeat | Replace the entire line sequence with ASCII `<payload_hash>:0` without LF. |

FastLane checks canonical bytes and the chain domain of deposits, owned deposits, redemptions, checkpoints, controls, issuer controls and recovery reveals or decisions. Compact recovery filings expand for domain checks. The tuple commits the submitted form. Admission checks the filing height. Fresh proposals additionally check filing form and owned-deposit fence capacity, with a required-reproposal exception.

### 3.4 Link from batch to block reference

`order_references` sorts by `(batch_id, payload_hash, transaction_count)`, removes exact duplicates and numbers from one. Different payload evidence under one ID survives. The node calls `next_reference(vec![reference])` on a single verified batch, takes the real height and parent from the tip, and executes the batch. This sort cannot arbitrate between validators' pending queues.

### Section 3 sources · `13a1affac`

| Check | Source and entry points |
| --- | --- |
| Count, bytes and work | `crates/mempool_dag/src/lib.rs` · `check_pre_execution_budget`, `check_account_budget_with_external_work`, `MAX_BATCH_PAYLOAD_BYTES`, `MAX_BATCH_TRANSACTIONS` |
| Digest selection | `crates/mempool_dag/src/lib.rs` · `reference_for_batch`, `reference_for_heartbeat`, `reference_for_batch_with_fastlane_primary`, `verify_batch_payload` |
| Reference order | `crates/ordering_fast/src/lib.rs` · `order_references`, `next_reference` |
| Scheduling | `crates/node/src/validator_loop.rs` · `effective_batch_limits`, `DEFAULT_MAX_BLOCK_BYTES` |

## 4. Consensus v2 protocol

**Normative core.** A voter MUST authenticate the committee, domain, round and proposal evidence at the signed height. Fresh votes MUST satisfy the phase marks and lock rules in §4.3. A verifier MUST NOT finalize on a timeout or Prepare QC alone. It MUST require matching authenticated proposal, Prepare and non-nil Precommit evidence with the required ancestry.

### 4.1 End-to-end walkthrough of one height

```text
  TransactionBatch ──> BatchReference ──> execute and bind parent, payload and roots

  Height h, view 0     Proposer ──Proposal(valid_qc=None, tc=None)──> Validators
                       Validators ──Prepare votes──> Prepare QC
                       Validators ──lock, then Precommit votes──> Precommit QC ──> COMMIT

  Timeout at view v    Validators ──Timeout(h, v, Precommit, high_qc)──> TC(h, v)
                       Next leader ──Proposal(v+1, valid_qc=TC.high_qc, tc=TC)──> Validators
```

A fresh height starts with no phase marks, lock, high QC or signing digests. Restart loads the existing domain-and-height record, checking the embedded domain even on the legacy file path. Reentering view zero cannot erase an existing signing floor.

### 4.2 Domains, block references, and canonical signing bytes

- **Committee and leader.** Reject empty sets and duplicate IDs. The ordinary set uses ML-DSA-65 and hashes the sorted IDs, keys and quorum. The registered profile uses the effective roster digest and suite, normally ML-DSA-87 with SLH-DSA-SHA2-256s as the emergency suite. The proposer is `sorted_ids[((h % n) + (v % n)) % n]`.
- **Block.** The domain binds chain ID, genesis hash, protocol version, committee epoch and root. The block ID covers height, parent, payload and state root. Versioned domains preserve earlier IDs as bridge exit, Uniswap receipt, external lane export and block clock roots appear. The clock root binds time and late votes. With root accounts the signed payload commitment also covers ordered receipt IDs and FastPay pre-state effects.
- **Signatures.** Proposal, vote and timeout have distinct contexts. Strings use `key=len:value\n` and integers `key=value\n`. The proposal signs its block, valid QC reference, TC ID and proposer along with schema, domain and round. Phase votes bind their block and signer. Timeout votes bind the reported high QC instead of a block. Non-ML-DSA-65 suites append the scheme tag. Verification checks signer, key and suite against the committee.

**Signing layout.** Concatenate the rows below in the specified order. Lengths count UTF-8 bytes. End every field with LF. Write unsigned integers in decimal. A question mark on a group means first write its `name.present` integer (0 or 1), then include its contents only for 1. Use names `qc`, `block` and `timeout_certificate_id` for these markers.

| Group or message | Field order |
| --- | --- |
| D | `domain.schema, domain.chain_id, domain.genesis_hash, domain.protocol_version` (u32), `domain.committee_epoch` (u64), `domain.committee_root` |
| R | `round.height, round.view` (both u64) |
| B | `block.height` (u64), `block.block_id, block.parent_block_id, block.payload_hash, block.state_root`, then present roots below |
| Q | `qc.certificate_id`, R, `phase`, B |
| Proposal | `schema`, D, R, B, Q?, `timeout_certificate_id`?, `proposer` |
| Vote | `schema`, D, R, `phase`, B?, `validator` |
| Timeout | `schema`, D, R, `phase`, Q?, `validator` |

All remaining fields are strings. Phase is `prepare` or `precommit`. B appends `block.bridge_exit_root`, `block.pftl_uniswap_receipt_root`, `block.external_lane_export_root` and `block.time_and_late_votes_root` in that order, omitting absent roots without presence markers. The signature itself is excluded.

### 4.3 State transitions and shared round floor

**Proposal.** Verify the domain, recomputed block ID, leader and signature. View zero forbids a TC, TC ID or valid QC. At later views require a verified same-height Precommit TC with matching ID and `tc.view.checked_add(1) == Some(view)`. Require `valid_qc == tc.high_qc`. Any such reference must resolve to a strictly earlier Prepare QC for the proposed block. Compact proposers check evidence before signing.

**Atomic view abort.** For fresh authorizations the round must exceed every mark shown as `>` and may equal a mark shown as `≥`. An absent mark imposes no constraint.

| Requested phase | Last Prepare | Last Precommit | Last timeout |
| --- | --- | --- | --- |
| Prepare | `>` | `>` | `>` |
| Precommit | `≥` | `>` | `>` |
| Timeout | `≥` | `≥` | `>` |

A timeout closes that view to fresh Prepare and Precommit votes, including delayed Prepare QCs. A validator that missed Prepare may still precommit a verified QC before timeout. The isolated signer enforces forward phase order across restarts, rejects a second timeout in another phase and permits exact retries of an authorized slot.

For each domain and height store `P, C, T` (highest Prepare, Precommit and timeout rounds), `L` (locked QC), `H` (high QC), the last vote digest and the last timeout digest. All start absent. Compare rounds lexicographically. The following is authorization pseudocode. All inputs first pass the corresponding cryptographic and evidence checks. A failed requirement leaves the record unchanged.

```text
authorize(kind, r, evidence):
    require current domain and height and the mark comparisons above
    next = copy(state)
    if kind == Prepare:
        b, valid, tc = verified proposal block, valid_qc, timeout certificate
        if L exists and b != L.block:
            newer = valid exists and valid.round > L.round and valid.block == b
            excluded = tc exists at this height and tc.round >= L.round
                       and (tc.high_qc absent or tc.high_qc.round < L.round)
            require newer or excluded
        next.P = r
        raise next.H only for a higher valid QC
        next.vote_digest = digest(r, Prepare, b.id)
    if kind == Precommit:
        q = verified non-nil Prepare QC at r
        require L absent or r > L.round or (r == L.round and q.block == L.block)
        next.C = r
        next.L = reference(q)
        raise next.H only for a higher q
        next.vote_digest = digest(r, Precommit, q.block.id)
    if kind == Timeout:
        report = guarded high QC, possibly absent
        require report covers H, L and any prior Precommit round
        next.T = r
        raise next.H only for a higher report
        next.timeout_digest = timeout_digest(r, report)
    persist required QC evidence and next before signing
```

A report covers a known QC if it has a later round or the same round and block. It must also be at least as recent as the Precommit mark. Resolve a present report to a Prepare QC at this height no later than the timeout view. A saved timeout vote may be verified and returned on retry.

The conflicting Prepare exception applies only to the TC-bound proposal. It preserves the old lock. For example, with a lock at view 2, a verified TC for view 2 carrying no high QC can justify preparing a different block in view 3. A local timer alone cannot. See [consensus v2](consensus-v2.md).

**Commit.** Verify ancestry, proposal, any required TC and both phase QCs. Both QCs must match the exact proposal round and block. Final extraction checks the Precommit QC again and rejects nil.

### 4.4 Safety argument and cross-height linkage

**Same view.** Two conflicting Prepare QCs would share an honest validator, contradicting its single Prepare authorization. The same argument applies to Precommit.

**Across views.** A Precommit quorum intersects every subsequent timeout quorum in an honest voter. Durable monotonicity prevents Precommit after timeout. An intersecting Precommit signer must report a QC at least as high as the committed round. Thus a TC strictly below that round cannot release a committed lock. Consider the earliest subsequent conflicting Prepare QC. Its honest intersection with the committing quorum would need an earlier conflicting justification, contradicting minimality. See `signed_timeout_cannot_hide_a_precommit_or_manufacture_an_unlock`.

**Across heights.** The node takes the parent from the chain tip. For height one it maps the `genesis` sentinel to a domain-specific parent ID. Later references carry the parent hash. The node checks proposal equality against the block independently of QC verification.

### 4.5 Timeout-QC selection rule (`ConsensusV2TimeoutQcRule`)

Rank reports by `(height, view, phase)`. In a valid TC all candidates are same-height Prepare QCs. With no reports the high QC is absent.

- **`Strict`** scans canonical signer order. A different reference tied with the running maximum fails immediately, even if only the signer subset and certificate ID differ and even if a later report would outrank both. A faulty proposer can distribute two valid QCs for one block and withhold its timeout, leaving no acceptable honest quorum (the subset-QC stall). See `crates/ordering_fast/src/consensus_v2.rs` and `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs`.
- **`MergeSameBlock`** finds the maximum first. At that rank reject different blocks, otherwise choose the lexicographically smallest certificate ID. This selects an existing QC without combining signatures. It preserves every successful Strict selection.

### 4.6 Enforcement boundary with the node

| Boundary | Required check |
| --- | --- |
| Proposal signing | Check for a spent view and required reproposal before signing. Reserve the proposal-hash lock before emitting the block signature. |
| Durable votes | Lock by height, write a synced temporary file, rename and sync its parent directory. Apply the authorization order in Section 1. |
| Timeout files | The wrapper still constructs legacy timeout evidence through `verify_hotstuff_timeout_certificate`. When v2 is active, separately certify the typed votes, carry the referenced QCs and check the v2 extension. Profile files use `from_profile_timeout`. |
| Application | Validate the certified clock and require the height-appropriate commit. For a registered profile the outer certificate indexes the signed Precommit by exact ID and signer positions, avoiding a second copy of the signatures. |

The library's legacy proposal and two-chain helpers are separate from the node's v2 finalization path.

### 4.7 CompactVoteSet and verification cost

**Encoding scope.** Consensus v2 names the voting protocol. Compact vote set v1 and v2 name binary codecs. TC v2 and v3 separately identify timeout ancestry schemas. None of these version numbers selects either of the others.

The table below sizes compact v1. The v2 codec adds one profile byte. With v2 selected, `CompactVoteDecodePolicy::for_profile` caps a root committee at 35 and a legacy committee at 64. With v2 off it selects v1 legacy bounds. The ordering builder uses `from_signatures`. The presence of the v2 codec does not establish its selection for ordered blocks.

**Wire format.** The height gate selects exactly one encoding. Legacy proposal signatures and vote lists are accepted before activation. From activation, proposal signature, Prepare, Precommit, timeout and standalone block-certificate slots use their designated compact kinds, subject to the profile reference rule above. Compact QC and TC IDs hash length-framed raw bytes under separate domains. A TC also binds an aligned optional high-QC reference per vote.

**Binary layout.** Prefix v1 with hex `01`, v2 with `02 01`. Follow with kind (u8), root (48 raw bytes), committee size and record count (both u16). Each record is signer position (u16), scheme (u8), signature length (u16) and that many raw signature bytes. Kind codes 1–5 denote block certificate, Prepare, Precommit, timeout certificate and proposal signature respectively. Scheme codes 1–4 denote ML-DSA-65, ML-DSA-87, SLH-DSA-SHA2-256s and SLH-DSA-SHAKE-256s respectively. Decoding a scheme tag grants no signing authority.

**Bytes per set.** Version 1 uses a 54-byte header (version, kind, 48-byte root, committee size and count) and five bytes per record before its signature (position, scheme and length). Integers are big-endian. For `m` uniform signatures of length `s`, raw length is `54 + m × (5 + s)`. Standard padded base64 takes `4 × ceil(raw / 3)` characters.

| Suite | Signature bytes | 5 votes | 17 votes | 24 votes | Codec maximum, 1,024 votes |
| --- | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 3,309 | 16,624 | 56,392 | 79,590 | 3,393,590 |
| ML-DSA-87 | 4,627 | 23,214 | 78,798 | 111,222 | 4,743,222 |
| SLH-DSA-SHA2-256s | 29,792 | 149,039 | 506,603 | 715,182 | 30,512,182 |

These are derived raw sizes for one set, excluding references, outer JSON and transport. The 5, 17 and 24 columns illustrate quorums for 6, 25 and 35 members. At 25 votes the codec tests check 82,904 bytes for ML-DSA-65 and 115,854 for ML-DSA-87. Section 7 gives the active profile limits. The 1,024-vote column bounds valid encodings. Base64 decoding precedes the count check.

**Version 1 checks before signature verification.** Reject malformed base64, unknown version, kind or scheme, truncation, trailing bytes, invalid signature lengths, counts outside `1..=n`, committee sizes outside `1..=1024`, duplicate, descending or out-of-range positions, and proposals with anything other than one signer. Check the expected kind, root, sorted roster, size, quorum for non-proposals and permitted scheme. Reconstruct signed targets using committee keys, check the timeout reference count and verify individual signatures. Earlier objects in a commit may already have been verified.

**Ancestry.** Compact aggregation verifies each incoming QC, ranks reports and uses `postfiat-consensus-tc-v3` if any nonempty report differs from the elected reference. Each of at most n signed timeout slots carries one optional reference. The finality path requires exactly the elected full Prepare QC. `ConsensusV2TimeoutCertificate::permits_ancestry` rejects missing, extra or wrong IDs before the commit verifier checks signatures. The schema participates in the TC ID. With zero or one distinct dependency the builder preserves v2 bytes.

New compact commits therefore need O(n) signature bytes per recipient and O(n²) in full fanout for fixed-size references. Historical v2 still resolves every distinct reference and caps prior QCs at n. An old artifact can cost O(n²) per recipient. Initial collection can also see n different QCs. See Appendix A for the bounded ancestry test and Appendix B, reference 2 for the HotStuff comparison.

### Section 4 sources · `13a1affac`

| Check | Source and entry points |
| --- | --- |
| Leader and quorum | `crates/ordering_fast/src/lib.rs` · `leader_for_view`, `bft_quorum_threshold` |
| Signing | `crates/ordering_fast/src/consensus_v2.rs` · `canonical_consensus_v2_proposal`, `canonical_consensus_v2_vote`, `canonical_consensus_v2_timeout_vote` |
| Authorization | `crates/ordering_fast/src/consensus_v2.rs` · `verify_consensus_v2_proposal_evidence`, `require_consensus_v2_monotone_round`, `apply_consensus_v2_prepare_vote_to_safety`, `apply_consensus_v2_precommit_vote_to_safety`, `authorize_consensus_v2_timeout_vote` |
| Election and commit | Same module · `highest_timeout_qc_strict`, `highest_timeout_qc_merge_same_block`, `verify_consensus_v2_commit` |
| Compact encoding | `crates/types/src/compact_vote.rs` · `compact_vote_set_v2_len`, `CompactVoteDecodePolicy` and `crates/ordering_fast/src/consensus_v2/compact.rs` · `from_signatures` |
| State and ancestry | `crates/types/src/consensus_v2_types.rs` · `ConsensusV2SafetyState`, `ConsensusV2TimeoutCertificate::permits_ancestry` |

## 5. Failure, recovery, and liveness behaviour

**Normative core.** A validator MUST NOT advance a view on timer expiry alone. A successor proposal MUST carry the verified preceding TC and preserve its elected block when present. Before voting on a recovered batch a validator MUST recheck the payload and proposal commitments. Restart MUST preserve the signing floor. Missing evidence blocks the affected action.

### 5.1 Getting a transaction to the proposer

**Submit routing.** For eligible finality and mempool submits, excluding timeout votes, the wallet proxy prefers a healthy view-zero proposer. It sorts unique configured validator IDs by UTF-8 bytes and indexes by `(observed_tip + 1) % fleet_size`. The default tip lifetime is 15 seconds. A replica must advance the high-water mark to refresh it. With no usable preference the proxy uses normal fleet routing. TCP failover requires failure before any request bytes were written. A stale fleet or a later view can make the prediction wrong.

**Admission versus finality.** With the validator loop active, the RPC path refuses proxy round overrides, checks existing finality and admits locally. A stale pending view triggers pruning. Version conflicts and unsuccessful pruning can retry with a 100 ms pause, up to 20 attempts. The default 120-second finality wait polls the tip sidecar at 50 ms intervals with a five-second fallback probe. An RPC timeout leaves the transaction pending.

**Peer sharing.** Check topology, topic, recipient, sending peer, payload binding and envelope authentication before queueing. Push fresh local entries to all configured active targets. Suppress immediate echoes using received IDs. On a height change refresh carryover to the new view-zero leader. Nonleaders resend pending entries to the leader once at half timeout. Timeout sends trigger another push to all peers. Locally forming a TC also prompts a push to the new proposer.

A sender splits messages at 256 entries or an estimated 2,000,000 body bytes, allowing a single large entry. Each peer has independent 64-job outbound workers for shares and timeout traffic. Saturating one FIFO cannot evict the other topic. Each can still drop its own excess jobs. The receiver limits each peer to 16 queued share messages, 64 timeout votes and four certificates. It rejects shares above 256 entries and timeout messages with more votes than topology peers. It tracks up to 16,384 received IDs and drains shared entries round-robin across peers for local readmission. A queue acknowledgment proves neither execution nor inclusion.

### 5.2 Pacemaker and timeout schedule

The loop polls every 100 ms by default. A height change resets view and failure count, prunes pending entries and checks saved TCs. A timer runs only while a block is expected because work is pending, a high QC requires reproposal, or an activated heartbeat is due. Idle ticks clear the expectation. The leader attempts its proposal before the timer branch. Only active v2 advances views.

For base b and view v use b × 2^v with u64 saturation. The optional operator maximum also bounds each budget at no less than its base. Default seconds follow. All three continue doubling beyond v5. See `scaled_round_deadlines_ms` and `wc1_view_growth_and_isolated_timeout_queue`.

| Budget | v0 | v1 | v2 | v3 | v4 | v5 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| View timeout | 30 | 60 | 120 | 240 | 480 | 960 |
| Round transport timeout | 15 | 30 | 60 | 120 | 240 | 480 |
| Each early-quorum vote phase | 20 | 40 | 80 | 160 | 320 | 640 |

- **Voting.** Early quorum with full propagation is the default. Prepare and Precommit start separate deadlines. Transient phase refusals retry with a minimum 50 ms pause, connection refusals with 1 second. A recorded conflicting vote is terminal. Budgeted retries default to two with 50 ms backoff. All-votes mode has no phase deadline.
- **Expiry.** A durable Prepare in this exact round allows one extra full view timeout before the first timeout vote. Thereafter resend at most once per timeout. Expiry alone never advances the view. The default heartbeat interval is 300 seconds. The local fresh-heartbeat Prepare minimum is `interval - min(interval / 10, 5 s)`, or 295 seconds by default.
- **Proposal size.** Divide both fresh batch limits by `2^min(max(view, consecutive_failures),16)`, flooring each result at one. Failed transport rounds increment the counter. A finalized successful round clears it. Required reproposals bypass resizing.

### 5.3 View synchronization and reproposal

1. **Collect.** For individual votes accept only the current height and views from the local view through 64 ahead. Verify and deduplicate by validator. The bounded insertion path keeps up to 64 view buckets, preferring nearer views. Try quorums highest view first. A failed aggregation is skipped for the same height, view and vote count.
2. **Resolve evidence.** Load only named QC files. Carried QCs can fill missing references if verified, named, same-height Prepare evidence no later than the timeout. Persist accepted additions after verifying the enclosing evidence. An unresolved required reference fails verification.
3. **Advance.** A verified same-height TC at or ahead of the local view can skip intervening views. Verify received certificates before writing them. On restart try locally formed and received files highest first. Adoption rebroadcasts the TC, discards older vote buckets and restarts the timer at the successor view. The loop uses saturating addition, but proposal verification rejects an exhausted `u64::MAX` predecessor.
4. **Recover the block.** Search local rounds and up to 512 recent vote requests. Before returning a transport Prepare signature the voter atomically retains the typed proposal and batch by height and commitment. On a miss, check that store and then query only voters of the verified elected Prepare QC. `crates/node/src/validator_loop/batch_pull.rs` signs a height and digest request, binds the response to its request ID and content digest, authenticates the expected peer and recomputes the typed canonical archive hash and profile payload commitment. The existing proposal execution and QC checks still apply. Never substitute fresh transactions.
5. **Bound the pull.** The request uses a fixed hexadecimal digest and a single file lookup. Retained data is at most one transport frame. Allow twice that size plus 128 KiB for escaped reply JSON and authentication. Allocate half the timed-out view budget, at most 60 seconds, across remaining peers with a 3 second per-attempt ceiling. On exhaustion emit `reproposal_batch_missing` and let the next TC retry. Keep the outstanding height through view changes. A reachable honest signer with the bytes remains necessary (Appendix B, reference 1).

The loop prunes timeout and round directories below `current_height - 16` using saturating subtraction. Missing block-clock fields have a separate recovery path. Query peers in parallel and accept the first response matching the required clock root.

#### Recovery cases a batch digest cannot resolve

| State at the new leader | Result | Evidence |
| --- | --- | --- |
| Two distinct signer subsets certified the same highest block | The activated merge rule can select evidence for that block. Strict can stall. | `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` · `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| Elected batch absent locally | Authenticate a pull from a Prepare voter and recompute commitments. | `wc1_signed_pull_survives_endpoint_change_and_rejects_tampering` |
| The timeout mark survived but the signed vote did not | The authorization and vote file are separate writes. A saved vote can be verified and reused. A mark alone is insufficient. | `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_vote_once`, `timeout_then_same_view_precommit_refusal_preserves_persisted_state` |

`crates/node/tests/validator_loop_crash_restart_recovery.rs` exercises recovery with
`c3_locked_pre_reproposal_and_c4_timeout_qc_recovery`. It does not prove that every
missing batch can be retrieved. A partition, retention failure or withholding
by all reachable voters still blocks reproposal. Timeout isolation does not
guarantee fair inclusion or reinjection after eviction.

### 5.4 Height catch-up and crash recovery

**Tip reconciliation.** Keyed commits update the `chain_tip_generation.v1` sidecar on a best-effort basis. The loop normally reads this hint. It reconciles at startup, reads the authoritative tip after a proposal round, and forces reconciliation on a timeout refusal containing `storage_vote_blocked_ambiguous_local_state`. The next tick can then enter the correct height.

**Pull missing blocks.** A startup request can schedule an immediate pull. Observing a height beyond `tip + 1` schedules one after 1.5 seconds. The worker rotates through distinct peers in windows of up to 64 blocks, with at most 1,024 passes per trigger while making progress and a 60-second read ceiling. At zero-wait startup, failed passes with no answers or a busy local status read retry up to 30 times, two seconds apart. A new request resets the retry count.

Sort reports from distinct active validators in descending order. Take rank `f + 1`, using the local tip as both fallback and floor. Mark missing history only on zero progress, with at least `f+1` active peers ahead reporting pruning, a supported higher tip and at most `f` other active-peer errors. Reaching the missing height clears the stale flag. A single unverified height hint does not authorize a jump.

### 5.5 Validator transport and round execution

**Transport limits.** The service separates connection, frame-read and handler permits. Limits are 256 open connections, 16 concurrent handlers and 4,096 requests per connection. Configured validator addresses share 240 connections and 14 slots, other addresses share 16 and two, with further per-address caps. Each other address gets four connections and one slot. Validator addresses receive proportional shares capped at 32 connections and two slots per member, or four slots per member if one address serves the entire set. Inbound frame reads cap at ten seconds. Plaintext frames allow 4 MiB ordinarily or 128 MiB on the registered profile. Proposal staging uses guarded per-request directories. At 1,024 directories it sweeps leftovers at least ten minutes old and refuses the request if still full.

The profile block limit is 64 MiB. The isolated signer allows another 64 KiB for the signing message and caps the hex-bearing request body at 134,414,336 bytes. Transport dispatch reads the envelope schema without constructing a JSON tree. Vote response timing reuses the serialized response.

**Persistent profile sessions.** Signed hellos authenticate ephemeral ML-KEM-1024. The default v1 uses the registered SLH link key. V2 uses the epoch vote key. Both modes accept either version unless configured `v2-only`. Prepare and Precommit share the connection. Only a successfully opened first sealed request enables the two-hour idle limit. Before that, the ordinary limit is the lesser of 60 seconds and the request timeout. The dialer retires sessions at one hour or the request cap. Optional session attendance relay requires v2 or v2-only.

#### Local performance optimizations

**Deployment cache.** Reuse verified deployment identity while file metadata and validity windows match, stream SHA-256 on refresh and cache `Arc<Genesis>`. The optional required-parent check compares height, hash and state root under a store lease after journal recovery. Validator metadata RPC reads run in process with height and file dependencies. A slow status refresh cannot replace a newer one.

**Execution and propagation.** Three optimizations preserve the verification boundary.

- Profile Precommit can reuse execution when the durable proposal hash and Prepare mark match this validator, domain and round. It checks the QC target, proposal, timeout, activation, committee and storage conditions. A miss falls back to full target validation. Authorization still verifies the QC.
- Reuse already verified QCs for storage and recheck the outer certificate's profile reference or compact slot, scheme and ID. A 64-entry commit cache accepts only view zero without a valid QC, TC or prior QCs. Its key includes domain, validators, suite, gates and commit. Block matching precedes lookup.
- Share one batch and certificate read across peers. Stage and sync jobs in parallel, rename atomically and sync the outbox before local apply. Per-peer enqueue failures leave pull recovery available. If local apply fails, attempt delivery before returning the error. Outbox compaction stays synchronous. A background writer records late vote outcomes against the original deadline.

### Section 5 sources · `13a1affac`

| Check | Source and entry points |
| --- | --- |
| Timer and recovery | `crates/node/src/validator_loop.rs` · `validator_loop_view_timeout_ms`, `insert_verified_timeout_vote_bounded`, `try_form_timeout_certificate`, `find_reproposal_batch` |
| Authenticated pull | `crates/node/src/validator_loop/batch_pull.rs` · `retain`, `serve`, `receive`, `fetch`, `recover` |
| Restart | `crates/node/src/consensus_v2_store.rs` · `with_safety_guard`, `write_consensus_v2_safety_state`, `consensus_v2_timeout_vote_once` |
| Signer budgets | `crates/node/src/validator_signer.rs` · `VALIDATOR_SIGNER_MAX_MESSAGE_BYTES`, `VALIDATOR_SIGNER_MAX_REQUEST_BYTES` |

## 6. How it is tested today

### Lean 4 proof coverage

The model reasons about authenticated votes and valid executions. Its results distinguish agreement, the ability to construct a TC given suitable evidence, and the historical counterexamples. Appendix A maps these to Rust regressions.

| Question | Result and scope | Lean source |
| --- | --- | --- |
| Can two commits disagree? | Honest quorum intersection, atomic abort and durable timeout reports imply `bft_verifyCommit_agreement` at one height. | `formal/lean/consensus-v2/ConsensusV2/Quorum.lean`, `formal/lean/consensus-v2/ConsensusV2/Safety.lean` |
| Does merging repair the subset-QC stall? | In the four-voter example Strict fails all five quorums. `bug1_fixed_succeeds_every_quorum` selects ID 101 for block 42 in each. The general rule is permutation invariant and extends Strict. | `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean`, `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean` |
| Will a TC verify? | `verifyTimeoutCertificate_ok_of_authentic_votes` assumes a canonical matching quorum and authentic evidence. Delivery and timer convergence remain assumptions. | `formal/lean/consensus-v2/ConsensusV2/ViewChangeLiveness.lean` |
| Can a late QC create a lock after timeout? | `timeout_blocks_signing` rejects fresh signing at or below the timeout mark. `bug2_timeout_blocks_precommit_and_allows_next_view` checks the delayed QC. `restored_lone_lock_accepts_verified_timeout` covers the distinct TC exception in §4.3. | `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean`, `formal/lean/consensus-v2/ConsensusV2/StateMachine.lean` |
| Can encoding change agreement? | Codec round trips, committee checks and `compact_activation_equivalence` connect the encodings. `bft_commit_agreement_compact` needs matching committees and authentic Precommits at the same height. | `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean` |

**Source correspondence.** Run `scripts/check-lean-formal-proofs --check-sources --strict-sources` against the current manifests. Hash agreement does not prove runtime liveness or transport availability.

## 7. Deployment status and activation

Determine the rule for a specific chain from its genesis, governance state and signed height. This revision alone establishes neither the running fleet version nor a live activation height.

| Rule | Selection |
| --- | --- |
| Consensus v2 and compact votes | A configured `compact_vote_activation_height` must be positive and no earlier than Consensus v2 activation. The root-key validator profile requires both at block one. |
| Timeout-QC selection | Use genesis `consensus_v2_timeout_qc_merge_activation_height` if present, else the lowest positive unpaused amendment. Ratification requires a future height. Both certification and verification use Strict below the gate or absent a gate, then MergeSameBlock from that height inclusive. |
| Committee size | The profile descriptor allows 1–35 entries. The root-key active cap starts at seven validators and 16 FastPay inputs per order. The independent `fastpay_compact_recovery_activation_height` raises these to 25 and 64. |

The keyed testnet example sets compact votes and merging at height one. The SP1 finality verifier takes compact activation from authenticated genesis and accepts merging from genesis with an empty starting QC graph. It therefore needs the referenced QCs carried in the proof input. These code paths supply no evidence of guest registration or validator rollout.

## 8. Academic Conformance & Intentional Design Divergences

The engineering priority for a genesis post-quantum institutional L1 is an auditable decision for shared state with a separate path for independent payments. Cost estimates count individual signatures and serial exchanges, without assuming measured throughput.

### 8.1 Narwhal & Tusk

**Availability and throughput during faults.** [Danezis et al., EuroSys ’22, arXiv:2105.11827](https://arxiv.org/pdf/2105.11827) certify primary blocks referencing worker batches, allowing dissemination to continue while ordering stalls. Here the proposer supplies a batch and validators execute it. Pending shares can continue during a view change, but ordered throughput can fall to zero and a high QC alone cannot reconstruct a missing batch (Sections 3.4, 5.1 and 5.3).

The choice to keep certificates on the block path limits repeated post-quantum verification. In an all-to-all design with `n` producers each certifying once per round, a recipient checking all certificates would process at least `n × q` signatures, quadratic in committee size. Independent certificates per worker would multiply that cost by worker count. This estimate assumes full delivery and fresh verification at each recipient. The vote codec carries each ML-DSA-65 or ML-DSA-87 signature in full, at 3,309 or 4,627 bytes respectively. BLS aggregation does not apply to these signatures. A view-zero v2 commit contains one proposal signature and two sets of at most `n` signatures. Sending that commit to everyone still costs bandwidth proportional to the number of recipients (Section 4.7, `crates/node/src/transport_runtime.rs`).

**Independent payments.** FastPay’s consensusless path exploits single ownership (`k = 1` counts owners, regardless of input count). Validators lock input versions and certify the order by committee quorum. Direct v3 apply bypasses block ordering. Unanchored effects are bounded and speculative until anchored, and ordered recovery requires a certified block. This reduces contention for block space without promising sustained payment throughput during a halt.

FastSwap also avoids global ordering on its direct path but runs agreement per swap, with new-round votes, a Precommit lock and a Commit decision certificate.

**Chain quality.** On a fixed roster, consecutive views at one height or consecutive view-zero heights step through distinct proposers until wraparound. At most `f` consecutive scheduled slots can be Byzantine. **At least one** honest proposer appears within `f + 1` slots and **every** member within `n`. Skipped views and simultaneous changes of height and view need not follow that sequence. Rotation bounds scheduled opportunity only. Proposer-aware routing and the retries in Section 5.1 improve delivery, but cannot guarantee Narwhal’s causal-history quality or a deadline for inclusion. Even a reachable honest leader can lack the transaction or be obliged to repropose another batch (`crates/ordering_fast/src/lib.rs`, Sections 4.3 and 5.1).

### 8.2 Bullshark

**Synchronization and critical path.** [Spiegelman et al., CCS ’22, arXiv:2201.05677](https://arxiv.org/pdf/2201.05677) derive ordering decisions from DAG links and designated leaders. Explicit TCs make the view transition independently checkable here. A reviewer can inspect the selected QC, the durable timeout that closes a view and the evidence for a jump. Sections 4.3, 4.5 and 6 expose those rules to separate tests and proofs. The price is dependence on timely quorum delivery and proposer execution. The caches and parallel staging in §5.5 reduce repeated reads, execution and verification on that path while retaining the single proposer (Sections 5.2–5.5).

**Predictability and fairness.** Public rotation lets peers and the wallet proxy route directly without a secret election or VRF. Registered authority keys, separate connection budgets and authenticated persistent sessions limit interference from unrelated clients and amortize handshakes. They provide logical isolation only. A targeted DDoS can still saturate the predictable leader’s link (Sections 4.2, 5.1 and 5.5). Receipt aggregation and omission evidence exist as library functions, including registered-suite verification. The node's block checks impose no corresponding inclusion obligation.

### 8.3 HotStuff

**Latency and locks.** Against the three voting phases of Basic [HotStuff, Yin et al., PODC ’19, arXiv:1803.05069](https://arxiv.org/pdf/1803.05069), Prepare and Precommit save one serial quorum exchange, ideally one WAN round trip and one post-quantum verification phase. This comparison concerns decision depth for the 6–35 member sizing examples, without claiming a throughput advantage over pipelined Chained HotStuff (Sections 4.7 and 7, `crates/node/src/transport_runtime.rs`).

The proposer proceeds on a verified TC. The exception in §4.3 resolves a private lock omitted by the reporting quorum. MergeSameBlock handles the separate same-block tie. Default timers grow without a configured ceiling. An operator cap can still be too short for eventual network delays.

**Certificate cost.** Section 4 distinguishes new compact relay and commit artifacts from historical ancestry and initial vote collection. A 25-member compact TC needs at most one full prior set, up to 115,854 raw bytes for 25 ML-DSA-87 signatures, plus timeout votes and references.

### 8.4 Tendermint

**Lock evidence.** [Buchman, Kwon and Milosevic, arXiv:1807.04938, Algorithm 1](https://arxiv.org/pdf/1807.04938) decide on a valid proposal and matching Precommit quorum. Here a verifier also checks the Prepare QC and, after view zero, the preceding TC and its referenced QCs. This lets a replaying verifier audit the reason for reproposal. Missing ancestry can prevent verification even with enough Precommits. MergeSameBlock resolves the subset-QC stall by choosing a witness for the same block while preserving the conflicting-block refusal (Sections 4.5–4.7 and 6, `crates/ordering_fast/src/consensus_v2.rs`).

**Round catch-up.** Tendermint uses step timers and can move on `f + 1` higher-round messages. Here view expiry produces a timeout vote. A quorum TC enables the jump and fixes the next proposal's justification. The separate `f + 1` height statistic guides block recovery only. This costs an evidence collection step and keeps the same transition check on restart (Sections 5.2–5.4, `crates/node/src/validator_loop.rs`, `crates/node/src/validator_catch_up.rs`).

## 9. Open Gaps and Risk Triage

| Priority | Remaining exposure at this revision |
| --- | --- |
| High, conditional on Strict | A split quorum can stall a height. A halted chain cannot include a new future-height ratification. Confirm the effective gate and verifier compatibility per chain before relying on the repair (Sections 4.5 and 7). |
| High, progress | A missing quorum or loss of every retained copy can still stall. Sender queues and listener slots isolate timeout work but cannot guarantee bandwidth or fairness. |
| Recovery | The timeout mark is durable before the signed vote file. An interruption between writes can leave no vote to resend and the same round closed to fresh authorization. A regression covering this exact gap must distinguish a durable mark from a durable vote. |
| Capacity | Size both transport and verification for TC ancestry, including the emergency suite. The codec maximum is per set. It cannot ensure that a full commit fits a given frame (Sections 4.7 and 5.5). |
| Assurance | Test adversarial delivery and large committee costs independently of proof-source correspondence. |
| Regression coverage | Extend the transfer golden vector across family domains and isolate the excess-`prior_qcs` boundary and the export and clock roots in ordering tests. |

## Appendix A. Test catalog

Run the focused library checks from the repository root.

```sh
cargo test --locked -p postfiat-mempool-dag -p postfiat-ordering-fast --lib
cargo test --locked -p postfiat-mempool-dag -p postfiat-ordering-fast --lib --features postfiat-ordering-fast/new-devnet-accounts
cargo test --locked -p postfiat-types --lib compact_vote
```

| Boundary | Selected regression entry points |
| --- | --- |
| Batches | `builds_deterministic_references`, `pre_execution_counts_invalid_attempts_before_authentication`, `paid_and_ticket_edits_have_separate_capacity` |
| Quorum and restart | `exhaustive_quorum_model_covers_n4_and_n6`, `failed_proposer_advances_and_commits_for_n4_and_n6_with_restart_safe_locks` |
| Timeout election | `strict_rule_equals_release_and_merge_rule_extends_it_on_random_vote_sets`, `signed_timeout_cannot_hide_a_precommit_or_manufacture_an_unlock` |
| Encoding and ancestry | `golden_vote_set_bytes`, `compact_view_change_preserves_the_signed_high_qc`, `bounded_tc_replays_with_one_qc_and_preserves_historical_resolution` |

Additional suites cover validator behavior and proxy routing separately.

- **Node.** Timers, dead leader, resizing, sidecar, retention and snapshot activation.
- **Transport.** Block and relay refusals, cold start, busy apply and Precommit fallback.
- **Wallet proxy.** Routing, stale fallback and WebSocket finality.
- **Archive.** The ignored byte-for-byte re-encoding of 2,259 legacy block records requires `POSTFIAT_ARCHIVED_BLOCK_LOG`.

## Appendix: Academic Literature & Standards

**Appendix B.** References 1–4 correspond to the comparisons in §8.

1. [Narwhal and Tusk: A DAG-based Mempool and Efficient BFT Consensus](https://arxiv.org/pdf/2105.11827) — George Danezis, Lefteris Kokoris-Kogias, Alberto Sonnino, Alexander Spiegelman (2022).
2. [HotStuff: BFT Consensus with Linearity and Responsiveness](https://arxiv.org/pdf/1803.05069) — Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, Ittai Abraham (2019).
3. [The latest gossip on BFT consensus (Tendermint)](https://arxiv.org/pdf/1807.04938) — Ethan Buchman, Jae Kwon, Zarko Milosevic (2018).
4. [Bullshark: DAG BFT Protocols Made Practical](https://arxiv.org/pdf/2201.05677) — Alexander Spiegelman, Neil Giridharan, Alberto Sonnino, Lefteris Kokoris-Kogias (2022).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Availability and ordering | Prepare voters retain batches and serve authenticated pulls. | `validator_loop/batch_pull.rs` | No worker DAG or permanent storage guarantee. |
| 2. Safe view change | Bounded compact TCs relay exactly one elected QC. | `ConsensusV2TimeoutCertificate::required_qcs` | Historical v2 may still require n full QCs. |
| 3. Round progress | Timeout closes Precommit. Default timers double and quorum evidence permits lone-lock recovery. | `validator_loop_view_timeout_ms` | Requires eventual quorum delivery and adequate budgets. |
| 4. DAG reachability orders available ancestors and supports inclusion. | A designated proposer selects a single batch subject to byte and count limits. | `crates/mempool_dag/src/lib.rs` · `MAX_BATCH_PAYLOAD_BYTES`, `rejects_batches_above_payload_limit` | No weak-edge inclusion rule, censorship bound or leader-independent drain of pending transactions. |
