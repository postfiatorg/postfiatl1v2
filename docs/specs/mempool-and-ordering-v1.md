# Mempool and Ordering Specification v1

**Baseline** · `postfiatl1v2` at `db159c4e1` · **Component** · `mempool-and-ordering`

**Status** · Consensus v2 orders one block at a time. Compact votes and timeout-QC merging have independent height gates. Section 7 distinguishes source support from network activation.

**Scope** · Rust line numbers refer to this revision. The Lean 4 results in Section 6 concern a hand-written model.

## 1. Problem, terms, and non-negotiable safety rules

The node decides which pending transactions to propose. Validators must agree on the resulting block even when their queues differ.

- **`crates/mempool_dag`** validates a batch and commits its contents to a `BatchReference` consisting of `batch_id`, `payload_hash` and `transaction_count`. The node owns the pending file and peer exchange (`crates/mempool_dag/src/lib.rs:619-698`, `crates/node/src/admission_snapshot.rs:247-277`, `crates/node/src/validator_loop.rs:1911-1956`).
- **`crates/ordering_fast`** orders references, selects the proposer and checks Consensus v2 evidence. The node supplies execution, durable signing and timers (`crates/ordering_fast/src/lib.rs:310-362`, `crates/ordering_fast/src/consensus_v2.rs:1264-1318`, Sections 3–5).

### Key terms

A **round** is a height `h ≥ 1` and a view `v ≥ 0`. A new height starts in view zero. A **QC** certifies a common domain, round, phase and optional block with a quorum of distinct committee votes. A **TC** certifies a timeout. Only a Precommit-phase TC can justify the next view's proposal (`crates/node/src/validator_loop.rs:1796-1830`, `crates/ordering_fast/src/consensus_v2.rs:765-839`, `crates/ordering_fast/src/consensus_v2.rs:646-683`).

A validator's **`high_qc`** tracks its highest recorded Prepare QC. Its **`locked_qc`** records the Prepare QC on which it authorized Precommit. A TC's **`high_qc`** is selected from the reports it contains. These can differ when messages arrive late (`crates/ordering_fast/src/consensus_v2.rs:1031-1044`, `crates/ordering_fast/src/consensus_v2.rs:1168-1178`, `crates/ordering_fast/src/consensus_v2.rs:1219-1244`).

### Non-negotiable safety rules

1. **Unique commit per height.** Within a fixed committee domain and the fault bound in Section 2, two verified commits at one height MUST name the same block. Section 4.4 gives the argument.
2. **Persist before signing.** Hold the height guard through authorization, durable safety-state replacement and signature construction. Persist the verified Prepare QC before writing a lock that references it (`crates/node/src/consensus_v2_store.rs:267-287`, `crates/node/src/consensus_v2_store.rs:318-336`, `crates/node/src/consensus_v2_store.rs:849-867`).
3. **Commit only on non-nil Precommit.** A nil QC cannot authorize a lock or commit. After activation the node requires the complete verified v2 commit, including the matching Prepare QC (`crates/ordering_fast/src/consensus_v2.rs:1197-1213`, `crates/ordering_fast/src/consensus_v2.rs:1247-1318`, `crates/node/src/consensus_v2_finality.rs:667-704`).
4. **Verify at the signed height.** Resolve the appropriate registry, vote encoding and timeout rule even for delayed evidence. Using today's keys or switching a historical encoding can invalidate replay (`crates/node/src/consensus_artifacts_compact.rs:182-215`, `crates/node/src/consensus_v2_store.rs:104-137`, Section 7).

## 2. Fault model and trust assumptions

For a nonempty committee of `n` equally counted validators, the fault allowance and quorum are

```text
f = floor((n - 1) / 3)
q = floor(2n / 3) + 1 = n - f
```

For `n = 4`, `f = 1` and `q = 3`. For `n = 6`, `f = 1` and `q = 5`. Any two quorums intersect in at least `2q - n > f` members, including an honest signer (`crates/ordering_fast/src/lib.rs:336-351`, `formal/lean/consensus-v2/ConsensusV2/Quorum.lean:24-48`).

Safety assumes at most `f` Byzantine members, authentic committee keys, unforgeable signatures, collision-resistant commitments and durable, non-rollback signing state. Honest validators must check transaction validity, parent linkage and deterministic execution. The ordering verifier sees hashes. Its single-domain argument assumes correct governance and registry transitions across epochs (`crates/ordering_fast/src/consensus_v2.rs:224-238`, `crates/ordering_fast/src/consensus_v2.rs:355-398`, `crates/node/src/consensus_v2_finality.rs:476-508`).

## 3. Canonical batch commitment (`crates/mempool_dag/src/lib.rs`)

### 3.1 Admission and fee selection

**Local state.** Admission starts with the committed ledger plus confirmed FastPay effects awaiting a block. The node reuses pending execution checkpoints for the relevant family prefix and file version. Transfer and asset quotes use the same snapshot mechanism (#522, #528). Appending takes the mutation lock and rechecks the file version. A conflict requires a fresh dry run (`crates/node/src/mempool_proposals.rs:2184-2207`, `crates/node/src/mempool_pending_view.rs:405-463`, `crates/node/src/admission_snapshot.rs:247-277`, `crates/node/src/admission_snapshot.rs:386-416`, `crates/node/src/lifecycle_queries.rs:3126-3130`, `crates/node/src/lifecycle_queries.rs:3341-3356`).

**Ordinary entries.** The pending limit is 1,024 excluding key edits, with 64 per sender. A transfer must pass structural, destination and chain checks. The node refuses duplicate IDs and occupied sender sequences, checks the account, sequence, minimum fee and funds before signature work, then executes the candidate and checks affected later families. Atomic swaps require both owners free of pending transactions and block further ordinary submissions by either owner. Deposits check the appropriate root or ordinary sequence (`crates/node/src/lifecycle_queries.rs:13-14`, `crates/node/src/mempool_proposals.rs:267-394`, `crates/node/src/mempool_proposals.rs:854-883`, `crates/node/src/mempool_proposals.rs:1071-1114`, `crates/node/src/mempool_proposals.rs:3209-3282`).

**Input sizes.** Signed transfer, payment v2, escrow, NFT and offer JSON is limited to 128 KiB. The node's asset size check allows 4 MiB with `new-devnet-accounts` and a registered profile, otherwise 128 KiB. Parsed swap admission adds twice the root signature length per root-authorized leg to 128 KiB. FastLane primary enforces 128 KiB on canonical bytes (`crates/node/src/lifecycle_queries.rs:16`, `crates/node/src/lifecycle_queries.rs:3319-3339`, `crates/rpc_sdk/src/protocol_requests.rs:239-240`, `crates/node/src/mempool_proposals.rs:128-207`, `crates/node/src/mempool_proposals.rs:800-823`, `crates/node/src/mempool_proposals.rs:1051-1062`, `crates/types/src/fastswap_types.rs:21`).

**Fee floor and priority.** For transfers and payments v2 the minimum starts at one unit per started 512 weighted bytes, with a floor of one, plus any successor verification charge and ten units for a new, distinct destination account. The debit must cover amount plus fee without overflow. Transfer weight includes signing bytes, algorithm ID, public key hex and signature hex. Payment v2 uses the transaction ID preimage length. Paying more neither replaces an occupied sequence nor buys an earlier slot in the ordinary batch scan (`crates/execution/src/entrypoints.rs:139-143`, `crates/execution/src/fees_offer_planning.rs:13-88`, `crates/node/src/mempool_proposals.rs:1555-1612`, `crates/node/src/mempool_proposals.rs:4365-4452`).

**Root authority.** The separate key-edit queue admits one per account, up to 64. Root business also has a 64-entry bound and counts toward the ordinary limit. Rank each edit by the first height at or after admission that matches the first address byte modulo 64. This rank gives priority, without requiring the batch builder to wait for that height. At capacity, eviction skips the first four edits and selects the largest strictly later `(service height, index)` among eligible entries, only when all 64 edits are active. Otherwise the node refuses the incoming edit. It replays deferred business after edits (`crates/types/src/root_accounts.rs:54-60`, `crates/node/src/mempool_proposals.rs:569-701`, `crates/node/src/mempool_proposals.rs:1635-1675`, `crates/node/src/mempool_proposals.rs:3248-3282`).

### 3.2 Batching, deferral and eviction

1. **Restore sequence order.** Stable-sort each sender's entries within its existing positions in each family. Swaps use dependencies from both owners, taking the earliest ready index and appending unresolved entries in input order for execution checks (`crates/node/src/mempool_proposals.rs:3685-3690`, `crates/node/src/mempool_proposals.rs:3760-3893`).
2. **Select on a working ledger.** Consider root-authority assets first, ordered by service height with stable precedence for prepaid-eligible operations. Select at most four, including at most one zero-fee ticket. Then scan transfers, payments v2, ordinary assets, atomic swaps, FastLane primary, escrows, NFTs and offers. Defer dependent senders where controls or exports exceed capacity. A deferred swap leg propagates deferral to both owners (`crates/node/src/mempool_proposals.rs:4276-4365`, `crates/node/src/mempool_proposals.rs:4409-4558`, `crates/node/src/mempool_proposals.rs:4559-4736`).
3. **Respect distinct byte budgets.** The loop defaults to 1,024 transactions and an estimated 2,000,000 escaped JSON bytes, including a 1,024-byte envelope allowance. After the first selection, check both the escaped estimate and projected compact payload. Ordinary overflow defers the remainder. The first-entry exception allows progress as budgets shrink. The batch builder still enforces 1 MiB. Fresh Prepare requests separately cap embedded JSON at 3,000,000 bytes, exempting verified Precommits and required reproposals (`crates/node/src/validator_loop.rs:95`, `crates/node/src/validator_loop.rs:3351-3357`, `crates/node/src/mempool_proposals.rs:3666-3683`, `crates/node/src/mempool_proposals.rs:4269-4274`, `crates/node/src/mempool_proposals.rs:4366-4390`, `crates/node/src/lib.rs:325`, `crates/node/src/transport_runtime.rs:4410-4445`).
4. **Bound execution work.** Root accounts default to 4,096 verification units including external work. Reserve capacity for one paid and one ticket-funded eligible edit, each up to 128 KiB and four root verification charges. On the legacy state-file path, growth above the 224 MiB headroom threshold is restricted and the file limit is 256 MiB. Over-budget multi-entry selections retry at half the selected count. A lone state-growing offender is dropped, while a lone account-budget failure returns an error (`crates/mempool_dag/src/lib.rs:535-616`, `crates/types/src/root_accounts.rs:54-60`, `crates/storage/src/lib.rs:90`, `crates/storage/src/lib.rs:149-167`, `crates/node/src/block_state_work.rs:310-372`, `crates/node/src/mempool_proposals.rs:4763-4832`).
5. **Keep in-flight entries (#434).** The validator loop retains selected IDs while proposing. The removing builder consumes them. Both remove by ID under the lock so concurrent arrivals survive. Height entry and successful local finalization trigger pruning of committed or unexecutable entries (`crates/node/src/mempool_proposals.rs:3953-3996`, `crates/node/src/mempool_proposals.rs:4171-4193`, `crates/node/src/mempool_proposals.rs:4853-4868`, `crates/node/src/mempool_proposals.rs:4921-4942`, `crates/node/src/validator_loop.rs:1822-1830`, `crates/node/src/validator_loop.rs:2590-2597`, `crates/node/src/validator_loop.rs:2661-2677`).

### 3.3 Backward-compatible hash domains

The batch domain requires a nonblank chain ID, a 96-character lowercase hex genesis hash and a positive protocol version. The count cap spans all families. The 1,048,576-byte cap applies to the serialized payload tuple. Hashing uses domain-separated SHA3-384 (`crates/mempool_dag/src/lib.rs:10-11`, `crates/mempool_dag/src/lib.rs:1378-1396`, `crates/mempool_dag/src/lib.rs:716-748`, `crates/mempool_dag/src/lib.rs:820-852`, `crates/crypto_provider/src/lib.rs:246-256`).

Use the newest nonempty family below, preserving earlier domains when newer vectors are empty. Both suffixes follow `postfiat.mempool.`. A heartbeat must be empty and binds its positive height. Recompute the ID and require equality of the complete reference (`crates/mempool_dag/src/lib.rs:619-698`, `crates/mempool_dag/src/lib.rs:963-976`).

| Family added | Payload / reference suffix | Source |
| --- | --- | --- |
| Transfers | `payload.v2` / `batch_reference.v1` | `crates/mempool_dag/src/lib.rs:1359-1362` |
| Payments v2 | `payload.v3` / `batch_reference.v2` | `crates/mempool_dag/src/lib.rs:1310-1313` |
| Assets | `payload.v4` / `batch_reference.v3` | `crates/mempool_dag/src/lib.rs:1255-1258` |
| Escrows | `payload.v5` / `batch_reference.v4` | `crates/mempool_dag/src/lib.rs:1027-1030` |
| NFTs | `payload.v6` / `batch_reference.v5` | `crates/mempool_dag/src/lib.rs:1104-1107` |
| Offers | `payload.v7` / `batch_reference.v6` | `crates/mempool_dag/src/lib.rs:1188-1191` |
| Atomic swaps | `payload.v8` / `batch_reference.v7` | `crates/mempool_dag/src/lib.rs:938-941` |
| FastLane primary | `payload.fastlane.v1` / `batch_reference.fastlane.v1` | `crates/mempool_dag/src/lib.rs:841-845` |
| Heartbeat | `heartbeat.payload.v1` / `heartbeat.batch.v1` | `crates/mempool_dag/src/lib.rs:313-340` |

FastLane checks canonical bytes and the chain domain of deposits, owned deposits, redemptions, checkpoints, controls, issuer controls and recovery reveals or decisions. Compact recovery filings expand for domain checks. The tuple commits the submitted form. Admission checks the filing height. Fresh proposals additionally check filing form and owned-deposit fence capacity, with a required-reproposal exception (`crates/mempool_dag/src/lib.rs:750-832`, `crates/node/src/mempool_proposals.rs:1018-1080`, `crates/node/src/mempool_proposals.rs:5066-5140`).

### 3.4 Link from batch to block reference

`order_references` sorts by `(batch_id, payload_hash, transaction_count)`, removes exact duplicates and numbers from one. Different payload evidence under one ID survives. The node calls `next_reference(vec![reference])` on a single verified batch, takes the real height and parent from the tip, and executes the batch. This sort cannot arbitrate between validators' pending queues (`crates/ordering_fast/src/lib.rs:310-334`, `crates/node/src/mempool_proposals.rs:5539-5598`, `crates/node/src/batch_snapshot.rs:723`).

## 4. Consensus v2 protocol (`crates/ordering_fast/src/consensus_v2.rs`)

### 4.1 End-to-end walkthrough of one height

```text
  TransactionBatch ──> BatchReference ──> execute and bind parent, payload and roots

  Height h, view 0     Proposer ──Proposal(valid_qc=None, tc=None)──> Validators
                       Validators ──Prepare votes──> Prepare QC
                       Validators ──lock, then Precommit votes──> Precommit QC ──> COMMIT

  Timeout at view v    Validators ──Timeout(h, v, Precommit, high_qc)──> TC(h, v)
                       Next leader ──Proposal(v+1, valid_qc=TC.high_qc, tc=TC)──> Validators
```

A fresh height starts with no phase marks, lock, high QC or signing digests. Restart loads the existing domain-and-height record, checking the embedded domain even on the legacy file path. Reentering view zero cannot erase an existing signing floor (`crates/ordering_fast/src/consensus_v2.rs:1047-1069`, `crates/node/src/consensus_v2_store.rs:183-228`, `crates/node/src/consensus_v2_store.rs:947-957`).

### 4.2 Domains, block references, and canonical signing bytes

- **Committee and leader.** Reject empty sets and duplicate IDs. The ordinary set uses ML-DSA-65 and hashes the sorted IDs, keys and quorum. The registered profile uses the effective roster digest and suite, normally ML-DSA-87 with SLH-DSA-SHA2-256s as the emergency suite. The proposer is `sorted_ids[((h % n) + (v % n)) % n]` (`crates/ordering_fast/src/consensus_v2.rs:75-143`, `crates/node/src/consensus_artifacts_compact.rs:323-359`, `crates/types/src/validator_profile.rs:224-225`, `crates/ordering_fast/src/lib.rs:353-362`, `crates/ordering_fast/src/lib.rs:1442-1456`).
- **Block.** The domain binds chain ID, genesis hash, protocol version, committee epoch and root. The block ID covers height, parent, payload and state root. Versioned domains preserve earlier IDs as bridge exit, Uniswap receipt, external lane export and block clock roots appear. The clock root binds time and late votes. With root accounts the signed payload commitment also covers ordered receipt IDs and FastPay pre-state effects (`crates/ordering_fast/src/consensus_v2.rs:224-238`, `crates/ordering_fast/src/consensus_v2.rs:355-428`, `crates/node/src/consensus_v2_finality.rs:770-837`).
- **Signatures.** Proposal, vote and timeout have distinct contexts. Strings use `key=len:value\n` and integers `key=value\n`. The proposal signs its block, valid QC reference, TC ID and proposer along with schema, domain and round. Phase votes bind their block and signer. Timeout votes bind the reported high QC instead of a block. Non-ML-DSA-65 suites append the scheme tag. Verification checks signer, key and suite against the committee (`crates/ordering_fast/src/lib.rs:2093-2115`, `crates/ordering_fast/src/consensus_v2.rs:27-29`, `crates/ordering_fast/src/consensus_v2.rs:511-544`, `crates/ordering_fast/src/consensus_v2.rs:1533-1538`, `crates/ordering_fast/src/consensus_v2.rs:1565-1601`, `crates/ordering_fast/src/consensus_v2.rs:1679-1724`).

### 4.3 State transitions and shared round floor

**Proposal.** Verify the domain, recomputed block ID, leader and signature. View zero forbids a TC, TC ID or valid QC. At later views require a verified same-height Precommit TC with matching ID and `tc.view.checked_add(1) == Some(view)`. Require `valid_qc == tc.high_qc`. Any such reference must resolve to a strictly earlier Prepare QC for the proposed block. Compact proposers check evidence before signing (`crates/ordering_fast/src/consensus_v2.rs:555-683`, `crates/node/src/consensus_v2_finality.rs:163-197`).

**Atomic view abort (#666).** For fresh authorizations the round must exceed every mark shown as `>` and may equal a mark shown as `≥`. An absent mark imposes no constraint (`crates/ordering_fast/src/consensus_v2.rs:1459-1505`).

| Requested phase | Last Prepare | Last Precommit | Last timeout |
| --- | --- | --- | --- |
| Prepare | `>` | `>` | `>` |
| Precommit | `≥` | `>` | `>` |
| Timeout | `≥` | `≥` | `>` |

A timeout closes that view to fresh Prepare and Precommit votes, including delayed Prepare QCs (Bug 2, #375). A validator that missed Prepare may still precommit a verified QC before timeout. The isolated signer enforces forward phase order across restarts, rejects a second timeout in another phase and permits exact retries of an authorized slot (`crates/ordering_fast/src/consensus_v2.rs:1187-1219`, `crates/node/src/validator_signer_guard.rs:940-1000`, `crates/node/src/validator_signer_guard/tests.rs:723-800`).

**Prepare.** A conflicting lock requires a verified Prepare QC for the proposed block strictly newer than the lock. Record the Prepare round, signing digest and any increase in high QC (`crates/ordering_fast/src/consensus_v2.rs:1120-1185`).

**Precommit.** Verify the non-nil Prepare QC. Reject a regressing lock or a different block at equal lock round. Record the lock, high QC, Precommit round and digest before signing (`crates/ordering_fast/src/consensus_v2.rs:1187-1245`, `crates/node/src/consensus_v2_store.rs:318-336`).

**Timeout.** The node reports the high QC from guarded state. Any reported reference must resolve to a Prepare QC at this height and no later view. A retry verifies and returns the saved signed timeout vote (`crates/ordering_fast/src/consensus_v2.rs:923-954`, `crates/node/src/consensus_v2_store.rs:798-867`).

**Commit.** Verify ancestry, proposal, any required TC and both phase QCs. The QCs must match the exact proposal round and block. The final extraction checks the Precommit QC again and rejects nil (`crates/ordering_fast/src/consensus_v2.rs:1247-1318`).

### 4.4 Safety argument and cross-height linkage

**Same view.** Two conflicting Prepare QCs would share an honest validator, contradicting its single Prepare authorization. The same argument applies to Precommit (`crates/ordering_fast/src/consensus_v2.rs:816-838`, `crates/ordering_fast/src/consensus_v2.rs:1459-1505`).

**Across views.** Suppose block B commits at view v. At least `q - f` honest Precommit signers locked B. Consider the earliest later Prepare QC for a different block. Its quorum intersects the committing quorum in an honest signer. The round floor requires that signer to have locked B first. Changing that lock or preparing the conflicting block would require an earlier conflicting Prepare QC above v, contradicting minimality. Thus no later conflicting commit can form (`crates/ordering_fast/src/consensus_v2.rs:1155-1167`, `crates/ordering_fast/src/consensus_v2.rs:1214-1238`, `formal/lean/consensus-v2/ConsensusV2/Safety.lean:250`).

**Across heights.** The node takes the parent from the chain tip. For height one it maps the `genesis` sentinel to a domain-specific parent ID. Later references carry the parent hash. The node checks proposal equality against the block independently of QC verification (`crates/node/src/mempool_proposals.rs:5571-5577`, `crates/node/src/consensus_v2_finality.rs:811-848`).

### 4.5 Timeout-QC selection rule (`ConsensusV2TimeoutQcRule`)

Rank reports by `(height, view, phase)`. In a valid TC all candidates are same-height Prepare QCs. With no reports the high QC is absent (`crates/ordering_fast/src/consensus_v2.rs:936-946`, `crates/ordering_fast/src/consensus_v2.rs:1810`, `crates/ordering_fast/src/consensus_v2.rs:1858-1903`).

- **`Strict`** scans canonical signer order. A different reference tied with the running maximum fails immediately, even if only the signer subset and certificate ID differ and even if a later report would outrank both. A faulty proposer can distribute two valid QCs for one block and withhold its timeout, leaving no acceptable honest quorum (Bug 1, #367). See `crates/ordering_fast/src/consensus_v2.rs:1870-1889` and `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:285-345`.
- **`MergeSameBlock`** finds the maximum first. At that rank reject different blocks, otherwise choose the lexicographically smallest certificate ID. This selects an existing QC without combining signatures. It preserves every successful Strict selection (`crates/ordering_fast/src/consensus_v2.rs:1894-1924`, `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean:662`).

### 4.6 Enforcement boundary with the node

| Boundary | Required check |
| --- | --- |
| Proposal signing | Check for a spent view and required reproposal before signing. Reserve the proposal-hash lock before emitting the block signature (`crates/node/src/transport_runtime.rs:7338-7368`, `crates/node/src/block_finality.rs:5670-5687`). |
| Durable votes | Lock by height, write a synced temporary file, rename and sync its parent directory. Apply the authorization order in Section 1 (`crates/node/src/consensus_v2_store.rs:916-925`, `crates/node/src/consensus_v2_store.rs:977-988`, `crates/storage/src/lib.rs:3090-3136`). |
| Timeout files | The wrapper still constructs legacy timeout evidence through `verify_hotstuff_timeout_certificate`. When v2 is active, separately certify the typed votes, carry the referenced QCs and check the v2 extension. Profile files use `from_profile_timeout` (`crates/node/src/consensus_artifacts.rs:2006-2036`, `crates/node/src/block_finality.rs:3893-4001`). |
| Application | Validate the certified clock and require the height-appropriate commit. For a registered profile the outer certificate indexes the signed Precommit by exact ID and signer positions, avoiding a second copy of the signatures (`crates/node/src/consensus_v2_finality.rs:667-704`, `crates/node/src/consensus_artifacts_compact.rs:39-85`). |

The library's legacy proposal and two-chain helpers are separate from the node's v2 finalization path (`crates/ordering_fast/src/lib.rs:364`, `crates/ordering_fast/src/lib.rs:633`, `crates/node/src/transport_runtime.rs:7910-7953`).

### 4.7 CompactVoteSet and verification cost (#547, #579)

**Wire format.** The height gate selects exactly one encoding. Legacy proposal signatures and vote lists are accepted before activation. From activation, proposal signature, Prepare, Precommit, timeout and standalone block-certificate slots use their designated compact kinds, subject to the profile reference rule above. Compact QC and TC IDs hash length-framed raw bytes under separate domains. A TC also binds an aligned optional high-QC reference per vote (`crates/ordering_fast/src/consensus_v2/compact.rs:8-37`, `crates/ordering_fast/src/consensus_v2.rs:587-611`, `crates/ordering_fast/src/consensus_v2.rs:1603-1676`, `crates/node/src/consensus_artifacts_compact.rs:372-456`).

**Bytes per set.** Version 1 uses a 54-byte header (version, kind, 48-byte root, committee size and count) and five bytes per record before its signature (position, scheme and length). Integers are big-endian. For `m` uniform signatures of length `s`, raw length is `54 + m × (5 + s)`. Standard padded base64 takes `4 × ceil(raw / 3)` characters (`crates/types/src/compact_vote.rs:15-133`, `crates/types/src/compact_vote.rs:170-174`, `crates/types/src/compact_vote.rs:352-400`, `crates/types/src/compact_vote.rs:507-541`).

| Suite | Signature bytes | 5 votes | 17 votes | 24 votes | Codec maximum, 1,024 votes |
| --- | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-65 | 3,309 | 16,624 | 56,392 | 79,590 | 3,393,590 |
| ML-DSA-87 | 4,627 | 23,214 | 78,798 | 111,222 | 4,743,222 |
| SLH-DSA-SHA2-256s | 29,792 | 149,039 | 506,603 | 715,182 | 30,512,182 |

These are derived raw sizes for one set, excluding references, outer JSON and transport. The 5, 17 and 24 columns illustrate quorums for 6, 25 and 35 members. At 25 votes the codec tests check 82,904 bytes for ML-DSA-65 and 115,854 for ML-DSA-87. Section 7 gives the active profile limits. The 1,024-vote column bounds valid encodings. Base64 decoding precedes the count check (`crates/crypto_provider/src/signature/tests.rs:30-54`, `crates/types/src/compact_vote.rs:297-339`, `crates/types/src/compact_vote.rs:513-541`, `crates/types/src/compact_vote/tests.rs:443-482`).

**Version 1 checks before signature verification.** Reject malformed base64, unknown version, kind or scheme, truncation, trailing bytes, invalid signature lengths, counts outside `1..=n`, committee sizes outside `1..=1024`, duplicate, descending or out-of-range positions, and proposals with anything other than one signer. Check the expected kind, root, sorted roster, size, quorum for non-proposals and permitted scheme. Reconstruct signed targets using committee keys, check the timeout reference count and verify individual signatures. Earlier objects in a commit may already have been verified (`crates/types/src/compact_vote.rs:405-541`, `crates/types/src/compact_vote.rs:599-630`, `crates/ordering_fast/src/consensus_v2/compact.rs:38-60`, `crates/ordering_fast/src/consensus_v2.rs:765-838`, `crates/ordering_fast/src/consensus_v2.rs:958-1044`).

**Ancestry.** The assembler sorts and deduplicates references from the valid QC and timeout voters. The core commit verifier rejects more than `n` supplied `prior_qcs` before its signature work. Each must be a distinct earlier Prepare QC at the same height. It verifies each insertion into a cloned graph. Resolutions check the typed reference, domain and encoding without repeating its signatures. The profile timeout file separately caps carried QCs at `n` and rejects repeats (`crates/node/src/consensus_v2_finality.rs:588-622`, `crates/ordering_fast/src/consensus_v2.rs:1271-1305`, `crates/ordering_fast/src/consensus_v2.rs:167-222`, `crates/node/src/block_finality.rs:4247-4270`).

For a valid commit with `p ≤ n` prior QCs, the prior sets alone can contain `p × n` signatures. The TC adds at most `n` votes and `n` references. Compact encoding removes repeated metadata but retains every signature. Worst-case ancestry bytes and verification work per recipient remain quadratic. The node may also verify stored QCs before entering the core verifier (`crates/node/src/consensus_v2_store.rs:580-615`, `crates/node/src/consensus_v2_finality.rs:643-655`).

## 5. Failure, recovery, and liveness behaviour

### 5.1 Getting a transaction to the proposer

**Submit routing (#683).** For eligible finality and mempool submits, excluding timeout votes, the wallet proxy prefers a healthy view-zero proposer. It sorts unique configured validator IDs by UTF-8 bytes and indexes by `(observed_tip + 1) % fleet_size`. The default tip lifetime is 15 seconds. A replica must advance the high-water mark to refresh it. With no usable preference the proxy uses normal fleet routing. TCP failover requires failure before any request bytes were written. A stale fleet or a later view can make the prediction wrong (`wallet-proxy/rpc-routing.js:1446-1471`, `wallet-proxy/rpc-routing.js:1549-1610`, `wallet-proxy/rpc-routing.js:1778-1802`, `wallet-proxy/rpc-routing.js:1954-1969`).

**Admission versus finality.** With the validator loop active, the RPC path refuses proxy round overrides, checks existing finality and admits locally. A stale pending view triggers pruning. Version conflicts and unsuccessful pruning can retry with a 100 ms pause, up to 20 attempts. The default 120-second finality wait polls the tip sidecar at 50 ms intervals with a five-second fallback probe. An RPC timeout leaves the transaction pending (`crates/node/src/validator_loop.rs:61-83`, `crates/node/src/validator_loop.rs:833-878`, `crates/node/src/validator_loop.rs:3027-3069`, `crates/node/src/validator_loop.rs:3090-3194`).

**Peer sharing.** Check topology, topic, recipient, sending peer, payload binding and envelope authentication before queueing (`crates/node/src/validator_loop.rs:529-571`). Push fresh local entries to all configured active targets. Suppress immediate echoes using received IDs. On a height change refresh carryover to the new view-zero leader. Nonleaders resend pending entries to the leader once at half timeout. Timeout sends trigger another push to all peers. Locally forming a TC also prompts a push to the new proposer (`crates/node/src/validator_loop.rs:1664-1670`, `crates/node/src/validator_loop.rs:1911-1956`, `crates/node/src/validator_loop.rs:2025-2041`, `crates/node/src/validator_loop.rs:2263-2277`).

A sender splits messages at 256 entries or an estimated 2,000,000 body bytes, allowing a single large entry. Each peer has a 64-job outbound queue shared with timeouts. A full queue drops the job. The receiver limits each peer to 16 queued share messages, 64 timeout votes and four certificates. It rejects shares above 256 entries and timeout messages with more votes than topology peers. It tracks up to 16,384 received IDs and drains shared entries round-robin across peers for local readmission. A queue acknowledgment proves neither execution nor inclusion (`crates/node/src/validator_loop.rs:85-111`, `crates/node/src/validator_loop.rs:580-639`, `crates/node/src/validator_loop.rs:769-827`, `crates/node/src/validator_loop.rs:891-923`, `crates/node/src/validator_loop.rs:1071-1128`, `crates/node/src/validator_loop.rs:1154-1210`).

### 5.2 Pacemaker and timeout schedule

The loop polls every 100 ms by default. A height change resets view and failure count, prunes pending entries and checks saved TCs. A timer runs only while a block is expected because work is pending, a high QC requires reproposal, or an activated heartbeat is due. Idle ticks clear the expectation. The leader attempts its proposal before the timer branch. Only active v2 advances views (`crates/node/src/validator_loop.rs:43-49`, `crates/node/src/validator_loop.rs:1420-1437`, `crates/node/src/validator_loop.rs:1767-1775`, `crates/node/src/validator_loop.rs:1796-1830`, `crates/node/src/validator_loop.rs:1962-2002`).

For base `b`, configured maximum `M` and view `v`, use saturating multiplication in `min(b × 2^min(v,16), max(M,b))`. The three budgets scale independently. These are CLI defaults in seconds (`crates/node/src/validator_loop.rs:140-199`, `crates/node/src/validator_loop.rs:2626-2657`, `crates/node/src/validator_loop.rs:3339-3367`, `crates/node/src/transport_runtime.rs:6249-6260`).

| Budget | v0 | v1 | v2 | v3 | v4 | v5 onward |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| View timeout | 30 | 60 | 120 | 240 | 300 | 300 |
| Round transport timeout | 15 | 30 | 60 | 120 | 240 | 300 |
| Each early-quorum vote phase | 20 | 40 | 80 | 160 | 300 | 300 |

- **Voting.** Early quorum with full propagation is the default. Prepare and Precommit start separate deadlines. Transient phase refusals retry with a minimum 50 ms pause, connection refusals with 1 second. A recorded conflicting vote is terminal. Budgeted retries default to two with 50 ms backoff. All-votes mode has no phase deadline (`crates/node/src/validator_loop.rs:3358-3366`, `crates/node/src/transport_runtime.rs:6176-6260`, `crates/node/src/transport_runtime.rs:6457-6458`, `crates/node/src/transport_runtime.rs:7548-7560`).
- **Expiry.** A durable Prepare in this exact round allows one extra full view timeout before the first timeout vote. Thereafter resend at most once per timeout. Expiry alone never advances the view. The default heartbeat interval is 300 seconds. The local fresh-heartbeat Prepare minimum is `interval - min(interval / 10, 5 s)`, or 295 seconds by default (`crates/node/src/validator_loop.rs:218-223`, `crates/node/src/validator_loop.rs:362-383`, `crates/node/src/validator_loop.rs:2001-2055`, `crates/node/src/validator_loop.rs:2361-2377`).
- **Proposal size.** Divide both fresh batch limits by `2^min(max(view, consecutive_failures),16)`, flooring each result at one. Failed transport rounds increment the counter. A finalized successful round clears it. Required reproposals bypass resizing (`crates/node/src/validator_loop.rs:202-216`, `crates/node/src/validator_loop.rs:2561-2597`, `crates/node/src/validator_loop.rs:2689-2724`).

### 5.3 View synchronization and reproposal

1. **Collect.** For individual votes accept only the current height and views from the local view through 64 ahead. Verify and deduplicate by validator. The bounded insertion path keeps up to 64 view buckets, preferring nearer views. Try quorums highest view first. A failed aggregation is skipped for the same height, view and vote count (`crates/node/src/validator_loop.rs:85-90`, `crates/node/src/validator_loop.rs:2076-2094`, `crates/node/src/validator_loop.rs:2158-2225`, `crates/node/src/validator_loop.rs:2279-2292`).
2. **Resolve evidence.** Load only named QC files. Carried QCs can fill missing references if verified, named, same-height Prepare evidence no later than the timeout. Persist accepted additions after verifying the enclosing evidence. An unresolved signed reference fails verification (`crates/node/src/consensus_v2_store.rs:521-589`, `crates/node/src/block_finality.rs:4270-4310`, `crates/ordering_fast/src/consensus_v2.rs:188-212`).
3. **Advance.** A verified same-height TC at or ahead of the local view can skip intervening views. Verify received certificates before writing them. On restart try locally formed and received files highest first. Adoption rebroadcasts the TC, discards older vote buckets and restarts the timer at the successor view. The loop uses saturating addition, but proposal verification rejects an exhausted `u64::MAX` predecessor (`crates/node/src/validator_loop.rs:1834-1899`, `crates/node/src/validator_loop.rs:2097-2141`, `crates/node/src/validator_loop.rs:2298-2350`, `crates/ordering_fast/src/consensus_v2.rs:656-664`).
4. **Recover the block.** With a high QC, search local round artifacts and up to 512 newest saved vote requests by height and payload commitment. Copy the matching batch. A miss records `reproposal_batch_missing` and spends the loop's attempt for that view. Substituting a fresh batch would violate Section 4.3 (`crates/node/src/validator_loop.rs:111`, `crates/node/src/validator_loop.rs:1986-1995`, `crates/node/src/validator_loop.rs:2451-2510`, `crates/node/src/validator_loop.rs:2561-2581`).

The loop prunes timeout and round directories below `current_height - 16` using saturating subtraction. Missing block-clock fields have a separate recovery path. Query peers in parallel and accept the first response matching the required clock root (`crates/node/src/validator_loop.rs:102`, `crates/node/src/validator_loop.rs:1442-1477`, `crates/node/src/transport_runtime.rs:3659-3698`).

### 5.4 Height catch-up and crash recovery

**Tip reconciliation (#595).** Keyed commits update the `chain_tip_generation.v1` sidecar on a best-effort basis. The loop normally reads this hint. It reconciles at startup, reads the authoritative tip after a proposal round, and forces reconciliation on a timeout refusal containing `storage_vote_blocked_ambiguous_local_state`. The next tick can then enter the correct height (`crates/node/src/storage_commit.rs:3057-3072`, `crates/node/src/storage_commit.rs:3142-3149`, `crates/node/src/validator_loop.rs:1393-1418`, `crates/node/src/validator_loop.rs:1653-1654`, `crates/node/src/validator_loop.rs:2389-2406`, `crates/node/src/validator_loop.rs:2661`).

**Pull missing blocks (#408, #463, #613).** A startup request can schedule an immediate pull. Observing a height beyond `tip + 1` schedules one after 1.5 seconds. The worker rotates through distinct peers in windows of up to 64 blocks, with at most 1,024 passes per trigger while making progress and a 60-second read ceiling. At zero-wait startup, failed passes with no answers or a busy local status read retry up to 30 times, two seconds apart. A new request resets the retry count (`crates/node/src/main_parts/cli_dispatch.rs:330`, `crates/node/src/validator_catch_up.rs:37-48`, `crates/node/src/validator_catch_up.rs:1030-1050`, `crates/node/src/validator_catch_up.rs:1143-1169`, `crates/node/src/validator_catch_up.rs:1200-1261`, `crates/node/src/validator_catch_up.rs:1298-1398`).

Sort reports from distinct active validators in descending order. Take rank `f + 1`, using the local tip as both fallback and floor. Mark missing history only on zero progress, with at least `f+1` active peers ahead reporting pruning, a supported higher tip and at most `f` other active-peer errors. Reaching the missing height clears the stale flag. A single unverified height hint does not authorize a jump (`crates/node/src/validator_catch_up.rs:1083-1102`, `crates/node/src/validator_catch_up.rs:1435-1521`).

### 5.5 Validator transport and round execution

**Transport limits (#492, #654).** The service separates connection, frame-read and handler permits. Limits are 256 open connections, 16 concurrent handlers and 4,096 requests per connection. Configured validator addresses share 240 connections and 14 slots, other addresses share 16 and two, with further per-address caps. Each other address gets four connections and one slot. Validator addresses receive proportional shares capped at 32 connections and two slots per member, or four slots per member if one address serves the entire set. Inbound frame reads cap at ten seconds. Plaintext frames allow 4 MiB ordinarily or 128 MiB on the registered profile. Proposal staging uses guarded per-request directories. At 1,024 directories it sweeps leftovers at least ten minutes old and refuses the request if still full (`crates/node/src/main_parts/cli_dispatch.rs:344-402`, `crates/node/src/transport_runtime.rs:1385-1403`, `crates/node/src/transport_runtime.rs:2085-2120`, `crates/node/src/transport_runtime.rs:2585-2661`, `crates/node/src/lib.rs:326`, `crates/types/src/validator_profile.rs:13-16`, `crates/node/src/transport_protocol.rs:1152-1162`, `crates/node/src/transport_cli.rs:37-38`, `crates/node/src/transport_runtime.rs:3975-3981`, `crates/node/src/transport_runtime.rs:4056-4108`).

The profile block limit is 64 MiB. The isolated signer allows another 64 KiB for the signing message and caps the hex-bearing request body at 134,414,336 bytes. Transport dispatch reads the envelope schema without constructing a JSON tree. Vote response timing reuses the serialized response (`crates/types/src/validator_profile.rs:13-16`, `crates/node/src/validator_signer.rs:58-97`, `crates/node/src/transport_protocol.rs:1549-1563`, `crates/node/src/transport_runtime.rs:4746-4780`).

**Persistent profile sessions (#630, #676, #677).** Signed hellos authenticate ephemeral ML-KEM-1024. The default v1 uses the registered SLH link key. V2 uses the epoch vote key. Both modes accept either version unless configured `v2-only`. Prepare and Precommit share the connection. Only a successfully opened first sealed request enables the two-hour idle limit. Before that, the ordinary limit is the lesser of 60 seconds and the request timeout. The dialer retires sessions at one hour or the request cap. Optional session attendance relay requires v2 or v2-only (`crates/node/src/transport_session.rs:1-14`, `crates/node/src/transport_session.rs:319-415`, `crates/node/src/transport_protocol.rs:393-415`, `crates/node/src/transport_runtime.rs:1830-1848`, `crates/node/src/transport_runtime.rs:2668-2678`, `crates/node/src/transport_runtime.rs:3355-3392`, `crates/node/src/transport_runtime.rs:5891-5910`, `crates/node/src/main_parts/cli_dispatch.rs:360-370`).

**Wave 4A (#667).** Reuse verified deployment identity while file metadata and validity windows match, stream SHA-256 on refresh and cache `Arc<Genesis>`. The optional required-parent check compares height, hash and state root under a store lease after journal recovery. Validator metadata RPC reads run in process with height and file dependencies. A slow status refresh cannot replace a newer one (`crates/node/src/lifecycle_queries.rs:2228-2351`, `crates/node/src/batch_snapshot.rs:2444-2512`, `crates/storage/src/lib.rs:485-548`, `crates/node/src/mempool_proposals.rs:5231-5243`, `crates/node/src/rpc_read_cache.rs:480-493`, `crates/node/src/rpc_read_cache.rs:1017-1056`, `crates/node/src/rpc_cli.rs:2360-2445`).

**Wave 4B (#672).** Three optimizations preserve the verification boundary.

- Profile Precommit can reuse execution when the durable proposal hash and Prepare mark match this validator, domain and round. It checks the QC target, proposal, timeout, activation, committee and storage conditions. A miss falls back to full target validation. Authorization still verifies the QC (`crates/node/src/consensus_v2_finality.rs:416-509`, `crates/node/src/transport_runtime.rs:4553-4600`, `crates/node/src/consensus_v2_store.rs:318-336`).
- Reuse already verified QCs for storage and recheck the outer certificate's profile reference or compact slot, scheme and ID. A 64-entry commit cache accepts only view zero without a valid QC, TC or prior QCs. Its key includes domain, validators, suite, gates and commit. Block matching precedes lookup (`crates/node/src/consensus_v2_finality.rs:561-575`, `crates/node/src/consensus_artifacts.rs:707-784`, `crates/node/src/consensus_v2_finality.rs:39-86`, `crates/node/src/consensus_v2_finality.rs:626-664`).
- Share one batch and certificate read across peers. Stage and sync jobs in parallel, rename atomically and sync the outbox before local apply. Per-peer enqueue failures leave pull recovery available. If local apply fails, attempt delivery before returning the error (#613). Outbox compaction stays synchronous. A background writer records late vote outcomes against the original deadline (`crates/node/src/transport_cli.rs:2043-2050`, `crates/node/src/transport_cli.rs:2373-2448`, `crates/node/src/transport_runtime.rs:8049-8082`, `crates/node/src/transport_runtime.rs:8106-8134`, `crates/node/src/transport_runtime.rs:8391-8417`).

## 6. How it is tested today

### Lean 4 proof coverage

The model reasons about authenticated votes and valid executions. Its results distinguish agreement, the ability to construct a TC given suitable evidence, and the historical counterexamples. Appendix A maps these to Rust regressions.

| Question | Result and scope | Lean source |
| --- | --- | --- |
| Can two commits disagree? | Honest quorum intersection and lock preservation imply `bft_verifyCommit_agreement` at one height. | `formal/lean/consensus-v2/ConsensusV2/Quorum.lean:259`, `formal/lean/consensus-v2/ConsensusV2/Safety.lean:250`, `formal/lean/consensus-v2/ConsensusV2/Safety.lean:579` |
| Does merging repair Bug 1? | In the four-voter example Strict fails all five quorums. `bug1_fixed_succeeds_every_quorum` selects ID 101 for block 42 in each. The general rule is permutation invariant and extends Strict. | `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean:86-121`, `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean:547`, `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean:662` |
| Will a TC verify? | `verifyTimeoutCertificate_ok_of_authentic_votes` assumes a canonical matching quorum and authentic evidence. Delivery and timer convergence remain assumptions. | `formal/lean/consensus-v2/ConsensusV2/ViewChangeLiveness.lean:428-440` |
| Can a late QC create a lock after timeout? | The base model reproduces Bug 2 and the next-view stall. `bug2_strict_timeout_blocks_post_timeout_precommit` proves refusal under the stronger rule implemented by #666. This restriction is independent of the TC selector. | `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean:185`, `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean:219-249`, `formal/lean/consensus-v2/ConsensusV2/StateMachine.lean:409-422` |
| Can encoding change agreement (#624)? | Codec round trips, committee checks and `compact_activation_equivalence` connect the encodings. `bft_commit_agreement_compact` needs matching committees and authentic Precommits at the same height. | `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean:505`, `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean:678`, `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean:965`, `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean:1672`, `formal/lean/consensus-v2/ConsensusV2/CompactVotes.lean:1917-1957` |

**Source drift.** The manifest pins 183 theorem types, 382 definitions and three Rust files. The SHA-256 pin for `crates/ordering_fast/src/consensus_v2.rs` still starts with `c51b8bc33ceb` at this revision. The file containing #666 hashes to `744454bfbf9c…`. The compact adapter pin matches. The `crates/types/src/compact_vote.rs` pin starts with `0168bb25efd8` and its current hash starts with `6401dfdbaf46`. Gate 12 warns by default and fails in strict mode. A successful Lean build alone cannot establish correspondence with Rust (`formal/lean/consensus-v2/lean-check.toml:8-13`, `formal/lean/consensus-v2/lean-check.toml:198`, `crates/ordering_fast/src/consensus_v2.rs:1459-1505`, `scripts/check-lean-formal-proofs:976-1004`).

## 7. Deployment status and activation

Determine the rule for a specific chain from its genesis, governance state and signed height. This revision alone establishes neither the running fleet version nor a live activation height.

| Rule | Selection |
| --- | --- |
| Consensus v2 and compact votes | A configured `compact_vote_activation_height` must be positive and no earlier than Consensus v2 activation. The root-key validator profile requires both at block one (`crates/node/src/consensus_v2_finality.rs:108-112`, `crates/types/src/core_chain.rs:901-911`, `crates/types/src/validator_profile.rs:443-459`). |
| Timeout-QC selection | Use genesis `consensus_v2_timeout_qc_merge_activation_height` if present, else the lowest positive unpaused amendment. Ratification requires a future height. Both certification and verification use Strict below the gate or absent a gate, then MergeSameBlock from that height inclusive (`crates/types/src/shielded_bridge_governance.rs:3836-3843`, `crates/types/src/shielded_bridge_governance.rs:2229-2239`, `crates/node/src/execution_actions.rs:3893-3902`, `crates/ordering_fast/src/consensus_v2.rs:890-905`, `crates/ordering_fast/src/consensus_v2.rs:1031-1044`, `crates/ordering_fast/src/consensus_v2.rs:1842-1856`). |
| Committee size | The profile descriptor allows 1–35 entries. The root-key active cap starts at seven validators and 16 FastPay inputs per order. The independent `fastpay_compact_recovery_activation_height` raises these to 25 and 64 (`crates/types/src/validator_profile.rs:321-326`, `crates/types/src/validator_profile.rs:443-449`, `crates/types/src/fastpay_recovery_types.rs:56-125`). |

The keyed testnet example sets compact votes and merging at height one. The SP1 finality verifier takes compact activation from authenticated genesis and accepts merging from genesis with an empty starting QC graph. It therefore needs the referenced QCs carried in the proof input. These code paths supply no evidence of guest registration or validator rollout (`crates/node/examples/validator_profile_network.rs:85-100`, `crates/pfusdc_proofs/src/lib.rs:253-266`, `crates/pfusdc_proofs/src/lib.rs:566-591`).

## 8. Academic Conformance & Intentional Design Divergences

The engineering priority for a genesis post-quantum institutional L1 is an auditable decision for shared state with a separate path for independent payments. DIV numbers identify the findings in the 9 December 2026 conformance review for each paper. Cost estimates count individual signatures and serial exchanges, without assuming measured throughput.

### 8.1 Narwhal & Tusk

**Availability and throughput during faults (DIV-1, DIV-3).** [Danezis et al., EuroSys ’22, arXiv:2105.11827](https://arxiv.org/pdf/2105.11827) certify primary blocks referencing worker batches, allowing dissemination to continue while ordering stalls. Here the proposer supplies a batch and validators execute it. Pending shares can continue during a view change, but ordered throughput can fall to zero and a high QC alone cannot reconstruct a missing batch (Sections 3.4, 5.1 and 5.3).

The choice to keep certificates on the block path limits repeated post-quantum verification. In an all-to-all design with `n` producers each certifying once per round, a recipient checking all certificates would process at least `n × q` signatures, quadratic in committee size. Independent certificates per worker would multiply that cost by worker count. This estimate assumes full delivery and fresh verification at each recipient. The vote codec carries each ML-DSA-65 or ML-DSA-87 signature in full, at 3,309 or 4,627 bytes respectively. BLS aggregation does not apply to these signatures. A view-zero v2 commit contains one proposal signature and two sets of at most `n` signatures. Sending that commit to everyone still costs bandwidth proportional to the number of recipients (Section 4.7, `crates/node/src/transport_runtime.rs:7910-7953`).

**Independent payments.** FastPay’s consensusless path exploits single ownership (`k = 1` counts owners, regardless of input count). Validators lock input versions and certify the order by committee quorum. Direct v3 apply bypasses block ordering. Unanchored effects are bounded and speculative until anchored, and ordered recovery requires a certified block. This reduces contention for block space without promising sustained payment throughput during a halt (`crates/types/src/account_owned_asset_types.rs:52-65`, `crates/node/src/validator_signer_guard/fastpay.rs:1-14`, `crates/node/src/fastpay_recovery_node.rs:2647-2737`, `crates/execution/src/owned_transfer_recovery.rs:400-442`, `crates/execution/src/owned_transfer_recovery.rs:791-851`, `crates/node/src/fastpay_recovery_node.rs:3472-3606`, `crates/node/src/fastpay_recovery_node.rs:3881-3886`).

FastSwap also avoids global ordering on its direct path but runs agreement per swap, with new-round votes, a Precommit lock and a Commit decision certificate (`crates/node/src/fastswap_service.rs:714-759`, `crates/node/src/fastswap_service.rs:839-932`).

**Chain quality (DIV-2).** On a fixed roster, consecutive views at one height or consecutive view-zero heights step through distinct proposers until wraparound. At most `f` consecutive scheduled slots can be Byzantine. **At least one** honest proposer appears within `f + 1` slots and **every** member within `n`. Skipped views and simultaneous changes of height and view need not follow that sequence. Rotation bounds scheduled opportunity only. Proposer-aware routing (#683) and the retries in Section 5.1 improve delivery, but cannot guarantee Narwhal’s causal-history quality or a deadline for inclusion. Even a reachable honest leader can lack the transaction or be obliged to repropose another batch (`crates/ordering_fast/src/lib.rs:353-362`, Sections 4.3 and 5.1).

### 8.2 Bullshark

**Synchronization and critical path (DIV-1, DIV-3).** [Spiegelman et al., CCS ’22, arXiv:2201.05677](https://arxiv.org/pdf/2201.05677) derive ordering decisions from DAG links and designated leaders. Explicit TCs make the view transition independently checkable here. A reviewer can inspect the selected QC, the durable timeout that closes a view and the evidence for a jump. Sections 4.3, 4.5 and 6 expose those rules to separate tests and proofs. The price is dependence on timely quorum delivery and proposer execution. Wave 4A and 4B reduce repeated reads, execution and verification on that path while retaining the single proposer (Sections 5.2–5.5).

**Predictability and fairness (DIV-2, DIV-4).** Public rotation lets peers and the wallet proxy route directly without a secret election or VRF. Registered authority keys, separate connection budgets and authenticated persistent sessions limit interference from unrelated clients and amortize handshakes. They provide logical isolation only. A targeted DDoS can still saturate the predictable leader’s link (Sections 4.2, 5.1 and 5.5). Receipt aggregation and omission evidence exist as library functions, including registered-suite verification. The node's block checks impose no corresponding inclusion obligation (`crates/ordering_fast/src/lib.rs:969`, `crates/ordering_fast/src/lib.rs:1079`, `crates/ordering_fast/src/lib.rs:1863-1886`, `crates/node/src/consensus_v2_finality.rs:667-704`).

### 8.3 HotStuff

**Latency and locks (DIV-1, DIV-2).** Against the three voting phases of Basic [HotStuff, Yin et al., PODC ’19, arXiv:1803.05069](https://arxiv.org/pdf/1803.05069), Prepare and Precommit save one serial quorum exchange, ideally one WAN round trip and one post-quantum verification phase. This comparison concerns decision depth for the 6–35 member sizing examples, without claiming a throughput advantage over pipelined Chained HotStuff (Sections 4.7 and 7, `crates/node/src/transport_runtime.rs:7910-7953`).

The proposer need not wait a fixed network delay (Δ) after a view change. Backoff gives delayed messages more time, up to the configured ceilings. A TC may still omit a lock held outside its reporting quorum. MergeSameBlock removes the equal-rank same-block stall when active. Neither change proves optimistic responsiveness or eventual progress under arbitrary delay (`crates/node/src/validator_loop.rs:1962-2033`, `crates/ordering_fast/src/consensus_v2.rs:1155-1167`, Sections 4.5 and 5.2).

**Certificate cost (DIV-3).** Retaining signer identities supports direct committee verification without a threshold key. The TC holds at most one high-QC reference per voter. Each reference can name a different quorum of signatures. At 25 validators, 25 distinct full ML-DSA-87 prior sets alone cost `25 × (54 + 25 × 4,632) = 2,896,350` raw bytes. This is a structural upper bound before metadata. Replicating such evidence to the entire committee can require `O(n³)` signature bytes across the network (Section 4.7, `crates/ordering_fast/src/consensus_v2.rs:1271-1305`).

### 8.4 Tendermint

**Lock evidence (DIV-1, DIV-2).** [Buchman, Kwon and Milosevic, arXiv:1807.04938, Algorithm 1](https://arxiv.org/pdf/1807.04938) decide on a valid proposal and matching Precommit quorum. Here a verifier also checks the Prepare QC and, after view zero, the preceding TC and its referenced QCs. This lets a replaying verifier audit the reason for reproposal. Missing ancestry can prevent verification even with enough Precommits. MergeSameBlock resolves Bug 1 by choosing a witness for the same block while preserving the conflicting-block refusal (Sections 4.5–4.7 and 6, `crates/ordering_fast/src/consensus_v2.rs:1277-1318`).

**Round catch-up (DIV-3).** Tendermint uses step timers and can move on `f + 1` higher-round messages. Here view expiry produces a timeout vote. A quorum TC enables the jump and fixes the next proposal's justification. The separate `f + 1` height statistic guides block recovery only. This costs an evidence collection step and keeps the same transition check on restart (Sections 5.2–5.4, `crates/node/src/validator_loop.rs:2097-2141`, `crates/node/src/validator_catch_up.rs:1435-1464`).

## 9. Open Gaps and Risk Triage

| Priority | Remaining exposure at this revision |
| --- | --- |
| High, conditional on Strict | The Bug 1 quorum can stall a height. A halted chain cannot include a new future-height ratification. Confirm the effective gate and verifier compatibility per chain before relying on the repair (Sections 4.5 and 7). |
| High, progress | Progress depends on timely quorum participation, evidence exchange and recovery of the required payload. Bounded queues, capped timers and local batch lookup leave no unconditional progress or inclusion bound (Sections 5.1–5.4). |
| Recovery | The timeout mark is durable before the signed vote file. An interruption between writes can leave no vote to resend and the same round closed to fresh authorization. A regression covering this exact gap must distinguish a durable mark from a durable vote (`crates/node/src/consensus_v2_store.rs:812-866`, `crates/ordering_fast/src/consensus_v2.rs:1083-1093`). |
| Capacity | Size both transport and verification for TC ancestry, including the emergency suite. The codec maximum is per set. It cannot ensure that a full commit fits a given frame (Sections 4.7 and 5.5). |
| Assurance | Reconcile the source pin in Section 6. The seeded monotonicity target exercises timeouts without a high QC. The ordering benchmark builds batches and sorts references. Neither measures verification of a full view change with distinct prior QCs (`crates/fuzz_harness/src/main.rs:3340-3414`, `crates/bench_harness/src/main.rs:241-270`). |
| Regression coverage | Extend the transfer golden vector across family domains and isolate the excess-`prior_qcs` boundary and the export and clock roots in ordering tests (`crates/mempool_dag/src/lib.rs:1957-1976`, `crates/ordering_fast/src/consensus_v2/tests.rs:352-409`, `crates/ordering_fast/src/consensus_v2.rs:1271-1284`). |

## Appendix A. Test catalog

Run the focused library checks from the repository root.

```sh
cargo test --locked -p postfiat-mempool-dag -p postfiat-ordering-fast --lib
cargo test --locked -p postfiat-mempool-dag -p postfiat-ordering-fast --lib --features postfiat-ordering-fast/new-devnet-accounts
cargo test --locked -p postfiat-types --lib compact_vote
```

| Coverage | Selected regression entry points |
| --- | --- |
| Batch hashes, limits, heartbeat and root work | `crates/mempool_dag/src/lib.rs:1697-1744`, `crates/mempool_dag/src/lib.rs:1957`, `crates/mempool_dag/src/lib.rs:2190-2257` |
| Reference order, duplicate handling and leader rotation | `crates/ordering_fast/src/lib.rs:2133-2165`, `crates/ordering_fast/src/lib.rs:2314` |
| Quorum model, restart, partition and delayed certificates at four and six validators | `crates/ordering_fast/src/consensus_v2/tests.rs:607`, `crates/ordering_fast/src/consensus_v2/tests.rs:622`, `crates/ordering_fast/src/consensus_v2/tests.rs:731`, `crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:357` |
| Merge activation, 200,000 randomized comparisons, subset-QC stalls and view-one commit after atomic abort | `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:163-202`, `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:296`, `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:345`, `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs:529-535`, `crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs:264` |
| Compact bytes, activation, IDs, TC references and pre-signature refusal counters (#579) | `crates/types/src/compact_vote/tests.rs:121`, `crates/ordering_fast/src/consensus_v2/tests.rs:893`, `crates/ordering_fast/src/consensus_v2/tests.rs:962`, `crates/ordering_fast/src/consensus_v2/tests.rs:1037`, `crates/ordering_fast/src/consensus_v2/tests.rs:1273-1298`, `crates/ordering_fast/src/consensus_v2/tests.rs:1312`, `crates/ordering_fast/src/consensus_v2/tests.rs:1352`, `crates/ordering_fast/src/consensus_v2/tests.rs:1437` |

Additional suites cover validator behavior and proxy routing separately.

- **Node.** Timers, dead leader, resizing, sidecar, retention and snapshot activation (`crates/node/src/validator_loop_tests.rs:598`, `crates/node/src/validator_loop_tests.rs:872`, `crates/node/src/validator_loop_tests.rs:1765`, `crates/node/src/validator_loop_tests.rs:3314`, `crates/node/src/validator_loop_tests.rs:4663`, `crates/node/src/validator_loop_tests.rs:5461`).
- **Transport.** Block and relay refusals, cold start, busy apply and Precommit fallback (`crates/node/src/consensus_artifacts_compact.rs:821`, `crates/node/src/consensus_artifacts_compact.rs:873`, `crates/node/tests/cold_start_same_dir.rs:411`, `crates/node/tests/cold_start_same_dir.rs:445`, `crates/node/tests/wave4b_consensus_round_hotpath.rs:142`).
- **Wallet proxy.** Routing, stale fallback and WebSocket finality (`wallet-proxy/test_proposer_routing.js:1048`, `wallet-proxy/test_proposer_routing.js:1446`).
- **Archive.** The ignored byte-for-byte re-encoding of 2,259 legacy block records requires `POSTFIAT_ARCHIVED_BLOCK_LOG` (`crates/types/src/compact_vote/tests.rs:595-613`).

## Recovery cases a batch digest cannot resolve

| State at the new leader | Result | Evidence |
| --- | --- | --- |
| Two distinct signer subsets certified the same highest block | The activated merge rule can select evidence for that block. Strict can stall. | `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` · `faulty_leader_with_two_subset_qcs_for_one_block_stalls_only_before_activation_n4` |
| A high QC selects a block whose batch is missing | `find_reproposal_batch` searches local artifacts. The loop records `reproposal_batch_missing` on a miss. Catching up finalized blocks cannot supply an uncommitted batch on demand. | `crates/node/src/validator_loop.rs` · `find_reproposal_batch` and `crates/node/src/consensus_v2_finality.rs` · `consensus_v2_required_reproposal` |
| The timeout mark survived but the signed vote did not | The authorization and vote file are separate writes. A saved vote can be verified and reused. A mark alone is insufficient. | `crates/node/src/consensus_v2_store.rs` · `consensus_v2_timeout_vote_once`, `timeout_then_same_view_precommit_refusal_preserves_persisted_state` |

`crates/node/tests/validator_loop_crash_restart_recovery.rs` exercises recovery with
`c3_locked_pre_reproposal_and_c4_timeout_qc_recovery`. It does not prove that every
missing batch can be retrieved. A signer-backed fetch protocol with a retention
horizon for outstanding locks is **SPEC ONLY / NOT YET IMPLEMENTED**.
Nor does changing the timeout force fair inclusion, reinjection after eviction or
a reserved queue for consensus traffic.

**Encoding scope.** Section 4 sizes v1. In `crates/types/src/compact_vote.rs`,
`compact_vote_set_v2_len` adds a profile byte and `CompactVoteDecodePolicy::for_profile`
limits v2 to 35 root or 64 legacy members. See `policies_and_ids` and `codec_size_delta`.
`crates/ordering_fast/src/consensus_v2/compact.rs` constructs sets with `from_signatures`.
The presence of a v2 codec is insufficient evidence that ordered blocks select it.
Versions do not reduce the number of distinct prior QCs a timeout can name.

## Appendix: Academic Literature & Standards

1. [Narwhal and Tusk: A DAG-based Mempool and Efficient BFT Consensus](https://arxiv.org/pdf/2105.11827) — George Danezis, Lefteris Kokoris-Kogias, Alberto Sonnino, Alexander Spiegelman (2022).
2. [HotStuff: BFT Consensus with Linearity and Responsiveness](https://arxiv.org/pdf/1803.05069) — Maofan Yin, Dahlia Malkhi, Michael K. Reiter, Guy Golan Gueta, Ittai Abraham (2019).
3. [The latest gossip on BFT consensus (Tendermint)](https://arxiv.org/pdf/1807.04938) — Ethan Buchman, Jae Kwon, Zarko Milosevic (2018).
4. [Bullshark: DAG BFT Protocols Made Practical](https://arxiv.org/pdf/2201.05677) — Alexander Spiegelman, Neil Giridharan, Alberto Sonnino, Lefteris Kokoris-Kogias (2022).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Availability certification separates dissemination from ordering. | The batch reference binds bytes and domain. The verifier needs the payload. | `crates/mempool_dag/src/lib.rs` · `reference_for_batch`, `verify_batch_payload`, `rejects_tampered_batch_id` | No certified worker DAG, signer pull guarantee or protection from shared queue contention. |
| 2. View change transmits enough evidence to preserve a safe proposal. | Timeout votes reference QCs which the receiver resolves and verifies. | `crates/node/src/consensus_v2_store.rs` · `a_timeout_certificate_carries_each_distinct_qc_its_votes_name` | Many distinct QCs can cost quadratic signature bytes per certificate and cubic bytes across recipients. |
| 3. Round progress needs compatible locking and adequate timer growth. | A timeout closes same-view Precommit. The default view timer grows from 30 to at most 300 seconds. | `crates/node/src/validator_loop.rs` · `validator_loop_view_timeout_ms`, `DEFAULT_MAX_VIEW_TIMEOUT_MS` | A finite cap cannot cover arbitrary eventual delays. A private lock can outlive the visible justification. |
| 4. DAG reachability orders available ancestors and supports inclusion. | A designated proposer selects a single batch subject to byte and count limits. | `crates/mempool_dag/src/lib.rs` · `MAX_BATCH_PAYLOAD_BYTES`, `rejects_batches_above_payload_limit` | No weak-edge inclusion rule, censorship bound or leader-independent drain of pending transactions. |
