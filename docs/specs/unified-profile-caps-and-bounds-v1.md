# Unified Validator Profile Caps, FastPay Quorum Trim & Bridge RPC Size Bounds v1

Status — Engineering proposal for implementation and boundary testing. Sections 3–7 specify admission, representation and replay. Section 9 defines acceptance evidence. This document neither schedules a live upgrade nor changes quorum, authorizes a larger active roster, adds signature schemes or guarantees inclusion under arbitrary local budgets.

Source anchors are informative at `postfiatl1v2@c845b0632`. Paths of the form `types/src/…` are relative to `crates/`. New fields, constants and APIs are proposals. Sizes count bytes, with MiB = 1,048,576 and MB = 1,000,000.

## 1. Executive summary

The baseline has separate limits for roster admission, consensus construction, wire decoding and auxiliary committees. The active root roster already stops at 7 or 25. The emergency sizing examples above that range stress the representation. They do not describe reachable governance states.

| Decision | Scope |
| --- | --- |
| D1 | Derive caps once per chain and height. Separate the active roster from the 35-member root consensus ceiling. Section 3.1 controls every enforcement site. |
| D2 | Bound candidate work, verify before deduplication and file exactly the required FastPay quorum. |
| D3 | Bound proof bytes, the signed transaction, batch and complete network frame separately. Use one 2 MiB bridge transaction JSON cap. |
| D4 | Freeze V1 and give Compact Vote V2 one fixed-width layout for the same four scheme tags. |
| D5 | Activate by height, preserve earlier bytes and IDs, and revalidate pending work on every transition. |

## 2. Baseline codebase audit

### 2.1 Cryptographic Primitive Sizes (`crates/crypto_provider/src/signature.rs`)

The sizing vectors use the widths in `crypto_provider/src/signature.rs:31-45` and `crypto_provider/src/signature/tests.rs:28-73`. Tags and validator roles follow `types/src/compact_vote.rs:61-78` and `types/src/validator_profile.rs:18-19`.

| Scheme (`SignatureScheme`) | Compact tag | Public Key (raw / hex) | Signature (raw / hex) | Private Key (raw) | Consensus role |
| :--- | :---: | ---: | ---: | ---: | :--- |
| `MlDsa65` (`"ML-DSA-65"`) | `0x01` | `1,952 B` / `3,904` | `3,309 B` / `6,618` | `4,032 B` | Legacy default |
| `MlDsa87` (`"ML-DSA-87"`) | `0x02` | `2,592 B` / `5,184` | `4,627 B` / `9,254` | `4,896 B` | `ACTIVE` validator & everyday suite |
| `SlhDsaSha2_256s` (`"SLH-DSA-SHA2-256s"`) | `0x03` | `64 B` / `128` | `29,792 B` / `59,584` | `128 B` | `EMERGENCY` validator suite |
| `SlhDsaShake256s` (`"SLH-DSA-SHAKE-256s"`) | `0x04` | `64 B` / `128` | `29,792 B` / `59,584` | `128 B` | Reserved (`experimental-slh`) |

### 2.2 Baseline paths and limits

| Path at the reference commit | What it checks |
| --- | --- |
| `types/src/validator_profile.rs:105-120,143-165,219-249` and `types/src/validator_profile/changes.rs:434-441` | Roster digest and council each stop at 35. Genesis checks the serving roster at height 1. Admission evaluates the change's first effective height. |
| `ordering_fast/src/consensus_v2.rs:76-134` and `node/src/consensus_artifacts_compact.rs:305-360` | The node selects different constructors for root and legacy. Both reject empty or duplicate sets through a common helper, which has no upper count check. |
| `types/src/compact_vote.rs:15-22,267-322,346-365` | V1 accepts committee sizes up to 1,024 and reserves vote storage before checking the remaining record bytes. |
| `types/src/fastpay_recovery_types.rs:54-67,100-131` and `types/src/fastpay_compact_filing.rs:38-55,650-659` | Root launch and compact limits differ. Compact count checks allow up to 25, even when 17 suffice. |
| `types/src/fastswap_types.rs:14-19,178-215,232-266` and `types/src/ethereum_bridge_types.rs:176-201` | FastSwap permits 4–64 members. Ethereum checks up to 64 ordered votes and a structural signature ceiling of 16,384 bytes before committee verification. |
| `types/src/core_chain.rs:603-625,751-767` | A valid root genesis has both `root_account_hash` and `validator_profile` set. The 64 MiB local block-file limit requires a configured compact recovery height. Otherwise the local limit is 8 MiB. |
| `mempool_dag/src/lib.rs:10,605-617,1235-1253` and `node/src/lib.rs:326-327` | Compact batch payload, reserved account capacity, escaped proposal bytes and transport frames have distinct budgets. Section 5 traces them. |

## 3. Decision D1 — Unified validator profile limits

### 3.1 Normative Enforcement-Site Table

Add `ValidatorProfileLimits` in `types/src/validator_profile.rs`. Resolve it once using validated genesis, the committed governance schedule and the subject height (§7). Pass it explicitly through the named functions, changing their signatures where needed. Retain these names. Context-free shape checks alone never authorize admission. No default to the tip or the largest cap is permitted.

Let F be the existing FastPay compact recovery height. On root chains A(h) is 7 before F or if F is absent, and 25 from F. U, B and C are the unified, bridge and compact vote V2 heights (§7). Each arrow means strictly before → at and after the named gate. An absent gate stays on the left. Other gates leave the row unchanged. An em dash means the path is unavailable. The historical V1 wire ceiling applies only when compact votes are enabled. Counts are inclusive maxima unless a range or equality is given.

| Check site at the reference commit | Gate | Root profile | Legacy |
| --- | --- | --- | --- |
| `roster_digest` and `ValidatorGenesis::descriptor_digest` | Always | 35 roster and 35 council independently | — |
| `ValidatorGenesis::validate` via `ValidatorGenesis::check_proofs` | F | A(1) serving validators | — |
| `ValidatorChange::check` → `ValidatorChange::check_with_nonce` → `ValidatorEpoch::apply` | F | A(first_effective) on resulting membership, including pending changes | — |
| `ValidatorGenesis::epoch_before_change` and `ValidatorGenesis::epoch_at` | U | Already admitted rows replay with structural maximum 25 → recheck each new effective row against A(first_effective), preserve earlier rows | — |
| `validator_set_for_height` | F, U | Effective registered roster, A(h) throughout | No added count limit → 64 at U |
| `ConsensusV2ValidatorSet::for_profile` → `ConsensusV2ValidatorSet::from_keys` | U | No constructor count ceiling → 35 for either vote suite | — |
| `ConsensusV2ValidatorSet::try_new` → `ConsensusV2ValidatorSet::from_keys` | U | — | No constructor count ceiling → 64 |
| `CompactVoteSet::from_base64`, `CompactVoteSet::decode`, `CompactVoteSet::encode` | C | V1 1,024 → V2 35 | V1 1,024 → V2 64 |
| `ConsensusV2ValidatorSet::pack`, `ConsensusV2ValidatorSet::check_compact`, `CompactVoteSet::check_slot` | U, C | Exact roster match, n ≤ A(h), within codec ceiling | Match actual roster within codec ceiling, additionally ≤64 from U |
| `block_votes_for_height`, `resolve_block_votes`, `precommit_reference`, `check_precommit_reference` | C | Reference the precommit at its slot limits, no extra vote set | Noncompact before compact start, then V1 1,024 → V2 64, exact roster match |
| `prepare_next_fastpay_committee`, `execute_fastpay_recovery_governance_update_with_profile_rules_v1` | F | A(install height), 16 → 64 inputs for orders under the corresponding rules | 128 FastPay members, 2,048 inputs throughout, subject to membership checks |
| `FastSwapCommitteeDomainV1::validate`, `FastSwapCommitteeV1::validate` | U | 4–64 → 4–25 | 4–64 throughout |
| `FastLaneCheckpointCertificateV1::validate_canonical_order`, `verify_fastlane_checkpoint_certificate` | U | 64 → 25 vote slots, verified count q(n)…n | 64 slots, verified count q(n)…n |
| `EthereumCheckpointCertificateV1::validate_canonical_order`, `verify_ethereum_checkpoint_certificate` | U, B | 64 → 25 slots at U, q(n)…n → exactly q(n) at B (≤17) | 64 slots, q(n)…n → exactly q(n) at B (≤43) |
| `FastLanePrimaryTransactionV1::check_fastpay_filing_form`, `encode_compact_fastpay_filing`, `decode_compact_fastpay_filing` | F, U | Tags 9/10 forbidden before F, ≤25 witnesses from F until U, ≤17 from U | Tags 9/10 forbidden throughout |
| `check_fastlane_primary_filing_form_at`, `admit_fastlane_primary_to_mempool`, `execute_fastlane_primary_transaction_with_compatibility` | F, U | When compact, q(n)…n → exactly q(n) at U for reveals and cancels. Tag 10 confirmed reveal permits zero (§4) | Tags 6/7 retain existing checks, no compact admission |
| `EthereumExternalEventProofV1::validate_bounds`, `EthereumReceiptProofV1::validate_bounds`, `validate_proof_bounds`, `verify_ethereum_receipt_log` | B | V1 only (receipt 1,048,576, 64 nodes of 65,536 each) → V2 only (receipt 524,288, 24 nodes totaling ≤589,824, §5.2) | Same |
| `read_http_request`, `handle_connection` | Software rollout | 4,194,304 body throughout | 65,536 default, 4,194,304 for V2 quotes on upgraded edges. Node requires B |
| `handle_rpc_serve_connection`, `read_rpc_line_bounded`, `validate_rpc_serve_request_line_bounded` | Always | 4,194,304 request bytes excluding LF | 8,388,608 request bytes excluding LF |
| `RpcRequest::validate_for_profiles`, `check_asset_json_size`, `asset_fee_quote`, `submit_signed_asset_transaction_json_to_mempool`, `admit_signed_asset_transaction_to_mempool` | B | 4,194,304 inner bytes → 2,097,152 for all assets | RPC quote 98,304, signed and node 131,072 → 2,097,152 for V2 carriers only |
| `verified_external_log`, `verify_external_lane_lock`, `reference_for_batch`, `verify_batch_payload` | B | V1, ordinary 1,048,576 payload → V2, signed ≤2,097,152 and singleton rule (§5.3) | Same |
| `reference_for_mixed_transactions_with_assets`, `check_account_budget_with_external_work` | B | 1,048,576 → 2,359,296 only for V2 singleton, reserve 262,144 throughout | Same payload budgets, no root reservation |
| `json_escaped_string_len` in `handle_transport_block_proposal_line` and `handle_transport_block_vote_line` | Always | Fresh embedded batch ≤3,000,000 | Same |
| `frame_message`, `verify_message_payload` | Always on upgraded nodes | Logical payload ≤134,217,727 plus complete frame check | Logical payload ≤4,194,303 plus complete frame check |
| `transport_frame_limit_for_profile`, `read_transport_line_from`, `write_transport_frame_io` | Always | 134,217,728 complete wire bytes | 4,194,304 complete wire bytes |

On root, the constructor ceiling is a structural guard before building the key map. A synthetic set of 26–35 may pass that guard. It cannot become the active roster. Check membership and registered keys at `validator_set_for_height` before construction. A suite retirement changes keys, never A(h). Reject use of the opposite chain's constructor.

Additional source anchors for the table are `types/src/validator_profile/changes.rs:62-70,109-178,291-324`, `ordering_fast/src/consensus_v2/compact.rs:19-50`, `types/src/compact_vote.rs:418-458`, `node/src/fastpay_committee_prepare.rs:163,240-253`, `execution/src/owned_transfer_recovery.rs:2276-2289`, `types/src/fastswap_types.rs:1172-1195,2257-2268`, and `execution/src/fastswap_checkpoint.rs:153-188`. Sections 4–5 identify the admission and transport callers.

### 3.2 Compile-time and genesis invariants

Define the following proposed constants once. Make `FASTPAY_LAUNCH_COMMITTEE_CAP`, `FASTPAY_COMPACT_COMMITTEE_CAP`, `FASTSWAP_MAX_VALIDATORS` and `MAX_FASTPAY_RECOVERY_VALIDATORS` aliases of their corresponding bounds. Use separate legacy limits for consensus and auxiliary committees even though both are 64. Retain `COMPACT_VOTE_SET_MAX_COMMITTEE` for the V1 codec.

```rust
pub const PROFILE_EMERGENCY_SLH_CEILING: usize = 35;
pub const PROFILE_GOVERNANCE_COUNCIL_CAP: usize = PROFILE_EMERGENCY_SLH_CEILING;
pub const PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH: usize = 7;
pub const PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT: usize = 25;
pub const LEGACY_CONSENSUS_CAP: usize = 64;
pub const LEGACY_FASTSWAP_COMMITTEE_CAP: usize = 64;
pub const LEGACY_FASTPAY_COMMITTEE_CAP: usize = 128;
```

Keep `MAX_PROFILE_BLOCK_BYTES` and `MAX_PROFILE_FRAME_BYTES` in `types/src/validator_profile.rs:13-16`, `MAX_NODE_TRANSPORT_FRAME_BYTES` and `MAX_VALIDATOR_LOOP_BLOCK_BYTES` in `node/src/lib.rs:326-327`, and `FASTSWAP_MAX_INTENT_BYTES` in `types/src/fastswap_types.rs:14`. Derive A and the input limit through `Genesis::fastpay_profile_rules_at`. Represent an absent historical constructor bound explicitly. Keep block-file selection in `Genesis::large_block_files`. Validate the schedule in §7 separately from these compile-time assertions.

1. Require `7 ≤ 25 ≤ 35`. For each codec the all-member SLH sizing subtotal at 35 plus the batch is 57,273,204 B, below `floor(0.90 × 67,108,864) = 60,397,977`. This leaves 3,124,773 B for remaining serialization within that target and 9,835,660 B to the file limit. Test the complete serialization separately.
2. Require the §4.4 compact reveal at q(25) to fit `floor(0.90 × 131,072) = 117,964`. It uses 116,078 B. A hypothetical q(35) = 24 would use 117,218 B for counted votes alone and 150,266 B total, exceeding the intent limit by 19,194 B. Raising A requires revisiting both the filing budget and committee coupling.

### 3.3 Byte-math proof A — View-change sizing

`verify_consensus_v2_commit` bounds prior prepare QCs by n (`ordering_fast/src/consensus_v2.rs:1264-1298`). Budget one timeout certificate, prepare QC, precommit QC and block certificate in addition, plus one proposal signature. For V1 use `L(v,s) = 54 + v × (5 + s)` and padded base64 `b(x) = 4 × ceil(x/3)` (`types/src/compact_vote.rs:82-84,346-348`). Each subtotal is `(n+4) × b(L(v,s)) + b(L(1,s))`. The proposal contributes 39,804 B for SLH or 6,248 B for ML-DSA-87. Add 3,000,000 B in the batch columns.

This conservative model budgets an independent block vote set. On root the block certificate actually references the precommit positions and ID (`node/src/consensus_artifacts_compact.rs:8-110`). Thus the model includes one extra set, worth 1,390,600 B in the all-35 SLH example. These exact component sums exclude JSON structure, reference metadata and other block fields. Measure the real root layout separately. V2 changes the header as shown in §6.4. All size columns are in bytes.

| n | q(n) | One SLH set at q | SLH subtotal at q | With batch |
| ---: | ---: | ---: | ---: | ---: |
| 7 | 5 | 198,720 | 2,225,724 | 5,225,724 |
| 25 | 17 | 675,472 | 19,628,492 | 22,628,492 |
| 35 | 24 | 953,576 | 37,229,268 | 40,229,268 |
| 38 | 26 | 1,033,036 | 43,427,316 | 46,427,316 |
| 39 | 27 | 1,072,764 | 46,168,656 | 49,168,656 |
| 40 | 27 | 1,072,764 | 47,241,420 | 50,241,420 |
| 46 | 31 | 1,231,684 | 61,624,004 | 64,624,004 |
| 47 | 32 | 1,271,412 | 64,881,816 | 67,881,816 |
| 48 | 33 | 1,311,140 | 68,219,084 | 71,219,084 |
| 64 | 43 | 1,708,436 | 116,213,452 | 119,213,452 |

| n | SLH subtotal at n | With batch | Margin to 67,108,864 | ML-DSA-87 subtotal at n |
| ---: | ---: | ---: | ---: | ---: |
| 7 | 3,099,784 | 6,099,784 | +61,009,080 | 482,592 |
| 25 | 28,845,736 | 31,845,736 | +35,263,128 | 4,485,936 |
| 35 | 54,273,204 | 57,273,204 | +9,835,660 | 8,439,296 |
| 38 | 63,450,900 | 66,450,900 | +657,964 | 9,866,168 |
| 39 | 66,668,992 | 69,668,992 | -2,560,128 | 10,366,496 |
| 40 | 69,966,716 | 72,966,716 | -5,857,852 | 10,879,176 |
| 46 | 91,421,004 | 94,421,004 | -27,312,140 | 14,214,648 |
| 47 | 95,274,756 | 98,274,756 | -31,165,892 | 14,813,792 |
| 48 | 99,207,964 | 102,207,964 | -35,099,100 | 15,425,288 |
| 64 | 172,946,940 | 175,946,940 | -108,838,076 | 26,889,096 |

In this V1 model with the batch, SLH first exceeds the file budget at 39 using all members and at 47 using quorum. Without it the corresponding counts are 40 and 48. A positive margin still has to cover all omitted fields. The 64-member all-vote example exceeds even the root frame budget.

## 4. Decision D2 — Deterministic FastPay quorum trim

### 4.1 Exact BFT quorum

For n ≥ 1 use `q(n) = floor(2n/3) + 1 = n − floor((n−1)/3)`. See `bft_quorum_threshold` (`ordering_fast/src/lib.rs:343-351`), `FastPayRecoveryCommitteeV1::expected_quorum` (`types/src/fastpay_recovery_types.rs:326-328`), `types/src/fastswap_types.rs:258-262` and `types/src/compact_vote.rs:442-448`. Rounding 2n/3 up misses one vote when n is divisible by three. For example, q(6) = 5 and q(24) = 17. The root launch and compact maxima need 5 and 17 votes respectively.

### 4.2 Deterministic quorum selection

Apply this algorithm to new reveals, cancellations and Ethereum checkpoint certificates before encoding, signing the wrapper or computing a transaction ID. Never rewrite an existing filing.

1. Resolve the trusted order committee for a reveal, the attesting committee for a cancellation or the governed checkpoint committee. Check membership bounds, strictly increasing UTF-8 IDs, root, suite, epoch, domain and expected quorum. Use the actual committee length even when the profile permits more members. Never derive n from relay input.
2. Set `MAX_TRIM_CANDIDATES = 2 × committee_len` using checked arithmetic. Count every supplied entry across sources, including duplicates, unknown signers and malformed entries. Check the complete count before sorting or verifying any candidate signature. Stream at most the limit plus one item under the input byte limits. Reject the entire oversized collection with `too_many_trim_candidates`, even if the prefix contains quorum. Never truncate. Maximum counts are 14 or 50 for root FastPay, 256 for legacy FastPay, and twice the applicable auxiliary cap for checkpoints. Also bound file counts before reading vote files.
3. Skip malformed fields, unknown IDs and signatures of the wrong width. Normalize newly collected hex signatures to lowercase ASCII. Sort ascending by validator ID bytes, then normalized signature bytes (raw bytes for Ethereum). All signed data must match the intended statement.
4. Skip an ID only if it already has a verified entry. Resolve its registered key, verify, and insert only on success. A smaller forged signature cannot displace a genuine response. For transfer and unwrap use `owned_transfer_v3_signing_bytes` or `owned_unwrap_v3_signing_bytes` with `OWNED_TRANSFER_CONTEXT_V3` or `OWNED_UNWRAP_CONTEXT_V3`. For cancellation check the attesting domain and epoch, order lock ID and inputs, shape and `verify_fastpay_cancel_attestation_v1`. For Ethereum use the exact checkpoint and vote context in §5.2.
5. Stop at q(n) distinct valid members. Fail without submitting on exhaustion. Identical candidate sets produce identical selected bytes. Different valid subsets can still produce different IDs.

### 4.3 Protocol, codec and client enforcement

Extend `select_quorum` and `build_fastpay_recovery_filing_in_form` (`rpc_sdk/src/fastpay_filing.rs:12-60,85-172`) to use the committee scheme, including legacy ML-DSA-65 in text form. The CLI, SDK, WASM, web wallet and extension must use the same selection. Route reveals and cancellations through `wallet_build_fastpay_recovery_filing` and confirmations through `wallet_build_fastpay_recovery_confirmation` in wallet callers. See `wallet_wasm/src/lib.rs:785-840`, `wallet-web/src/lib/tx-builder.js:516-632` and `wallet-extension/lib/reviewed-signing.js:201-202`. Only root at or after F selects compact form. `FastLanePrimaryTransactionV1::compacted` changes representation without selecting a quorum (`types/src/fastswap_types.rs:1219-1236`).

At U pass the count policy into the codec before per-item allocation. Retain historical `MAX_ITEMS` for older compact bytes. Enforce the actual committee quorum after resolution in admission, fresh proposals and execution (`node/src/mempool_proposals.rs:999-1047,5033-5055`, `execution/src/fastlane_primary.rs:105-148,340-437`). Reject a non-exact reveal or cancellation with `fastpay_filing_untrimmed_witnesses`. Zero attestations are allowed only for a Tag 10 confirmation backed by an already recorded reveal. Reject empty cancellations and empty reveals. Clients may trim before U without changing validation of previously filed transactions.

### 4.4 Byte-math proof B — FastPay compact filing

The sizing vector is an ML-DSA-87 transfer with 64 inputs, eight outputs, four memos, standard schemas, owner epoch present, computed lock ID, and expected-width packed lowercase hex. See `types/src/core_chain.rs:308-314` and `types/src/validator_profile.rs:6`. Use 64-byte chain and asset strings, 512 packed memo bytes and 255-byte IDs for the wide case. The typical case uses 32, 3, 256 and 12 respectively. These are explicit vector assumptions. In particular the 64-byte chain check at `types/src/core_chain.rs:811-817` is conditional. Continue enforcing the actual encoded size on all forms, including text fallbacks.

| Component (`types/src/fastpay_compact_filing.rs:143-313,331-408`) | Wide case | Bytes |
| --- | --- | ---: |
| Magic, tag, order kind | 17 + 1 + 1 | 19 |
| Domain | 1 + 4 + 64 + 49 + 4 + 49 | 171 |
| Recovery | 9 + 1 + 8 + 1 + 24 | 43 |
| Inputs | 2 + 64 × (1 + 48 + 8) | 3,650 |
| Outputs | 2 + 8 × (1 + 2,592 + 8 + 4 + 64) | 21,354 |
| Fee and nonce | 8 + 8 | 16 |
| Memos | 2 + 4 × 15 + 512 | 574 |
| Owner key and signature | 1 + 2,592 + 1 + 4,627 | 7,221 |
| Before the witness count | Sum | 33,048 |

Tag 9 adds `2 + V × (4,629 + id_bytes)` to 33,048 B wide or 32,272 B typical. For V > 0, Tag 10 adds another `8 + 2 + V` when domain and epoch match and every attestation uses the compact flag. A different shared domain or epoch adds its encoded fields. Zero attestations add only the submitted height beyond the empty counted vector.

| V | Tag 9 typical | Tag 9 wide | Tag 10 shared, wide | Tag 9 wide base64 | Wide Tag 9 margin to 131,072 |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 55,479 | 57,470 | 57,485 | 76,628 | +73,602 |
| 7 | 64,761 | 67,238 | 67,255 | 89,652 | +63,834 |
| 17 | 111,171 | 116,078 | 116,105 | 154,772 | +14,994 |
| 20 | 125,094 | 130,730 | 130,760 | 174,308 | +342 |
| 21 | 129,735 | 135,614 | 135,645 | 180,820 | -4,542 |
| 22 | 134,376 | 140,498 | 140,530 | 187,332 | -9,426 |
| 24 | 143,658 | 150,266 | 150,300 | 200,356 | -19,194 |
| 25 | 148,299 | 155,150 | 155,185 | 206,868 | -24,078 |

The 5- and 7-vote rows vary witness count on the same 64-input vector. Launch filings use tags 6/7 and at most 16 inputs. Counts above 17 are stress cases after U. At 17 the 154,772 B base64 value leaves 107,372 B for other JSON within `MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES`. Check the full request separately against `FASTPAY_RPC_JSON_FRAME_LIMIT` (528,384 B, `rpc_sdk/src/protocol_requests.rs:231-244`).

## 5. Decision D3 — Bridge proof and frame bounds

### 5.1 What the baseline limits measure

The four carriers are the three optional `external_event_proof` fields and the required external-lane `proof` in `types/src/transactions_mempool_receipts.rs:3716-3725,3769-3776,3812-3828,3959-3968`. An absent optional proof stays subject to the existing operation and route rules. This change never allows an absent proof where verification requires one.

The V1 receipt and node limits are duplicated in `types/src/ethereum_bridge_types.rs:4-6,176-249` and `bridge/src/ethereum_receipt.rs:4-6,684-715`. The original decimal-array stress calculation uses the following component sizes.

```text
1,048,576 + 64 × 65,536 + 64 × (255 + 16,384) + 512 = 6,308,288 B
4 × 6,308,288 = 25,233,152 B
```

This comparison uses 255-byte IDs and a 512-byte checkpoint allowance. For k > 0 a decimal byte array costs up to `4k + 1` bytes including brackets. IDs are strings, V1 allows up to 4,096 ID bytes, and punctuation costs extra. The comparison is neither an exact serialized transaction nor proof that such a transaction can be committed. In particular, V1 commitment uses `Encoder::fixed` with the 131,072 B FastSwap limit and the optional operation helper has a fallback hash (`types/src/ethereum_bridge_types.rs:251-279`, `types/src/fastswap_types.rs:2378-2416`, `types/src/transactions_mempool_receipts.rs:4014-4031`).

A profile asset string can pass a 4 MiB length check even when it cannot fit an ordinary 1 MiB batch or the 3,000,000 B fresh proposal budget. Other validation can still refuse it. Passing a length check alone does not prove acceptance.

### 5.2 V2 proof format and bounds

At B use proposed `EthereumExternalEventProofV2` for every present proof. Retain V1 field names, order and nesting, prepend numeric `"version":2` to the proof object, and replace only `receipt_rlp`, individual `proof_nodes_rlp` elements and vote `signature` values with canonical padded standard base64 strings. Use compact UTF-8 JSON with struct order and decimal integers as emitted by the reference serializer. Reject duplicate or unknown fields, alternate encodings and noncanonical round trips for V2. Preserve fixed checkpoint byte arrays as decimal arrays. For V1 preserve the original schema, validation, commitment and replay bytes.

Define these proposed constants in `types/src/ethereum_bridge_types.rs`. Import the V1 and V2 limits in `bridge/src/ethereum_receipt.rs`. Keep the existing V1 methods for earlier heights. Add `EthereumExternalEventProofV2::validate_bounds` for §5.2 and dispatch by policy before any V1-only validation. Never pass a V2 leaf back through the V1 65,536 B node check.

| V2 constant | Inclusive bound |
| --- | ---: |
| `ETHEREUM_RECEIPT_PROOF_MAX_RECEIPT_BYTES_V2` | 524,288 |
| `ETHEREUM_RECEIPT_PROOF_MAX_NODES_V2` | 24 |
| `ETHEREUM_RECEIPT_PROOF_MAX_INTERNAL_NODE_BYTES_V2` | 2,048 |
| `ETHEREUM_RECEIPT_PROOF_MAX_TOTAL_NODE_BYTES_V2` | 589,824 |
| `ETHEREUM_EXTERNAL_EVENT_PROOF_MAX_RAW_BYTES_V2` | 1,310,720 |
| `MAX_BRIDGE_PROOF_TX_JSON_BYTES` | 2,097,152 |

Require a nonempty receipt, node list and individual nodes. Only the last node may exceed the internal limit and it must terminate the verified path. Reject unused nodes. The aggregate allows 23 internal nodes of 2,048 B, a leaf carrying 524,288 B and 18,432 B for encoding. Maintain receipt, path and event verification (`bridge/src/ethereum_receipt.rs:146-160,717-821`). Before allocating decoded buffers bound encoded lengths by b(limit), account for padding, check decoded lengths against remaining budgets and require re-encoding equality. Use checked sums throughout.

Require 1–255 UTF-8 bytes per validator ID, and 1–256 each for checkpoint chain and route IDs. Count raw bytes as receipt + nodes + all ID and signature bytes + `EthereumFinalizedCheckpointV1::signing_bytes` length + 8 for transaction index + 4 for log index. The signing body is at most 891 B (379 fixed including lengths, plus two 256 B strings, `types/src/ethereum_bridge_types.rs:46-135`). At full quorum for the largest committees the resulting bounds are 1,198,009 B root and 1,268,267 B legacy.

Keep the governed epoch, committee root, chain, strict order and `ETHEREUM_CHECKPOINT_VOTE_CONTEXT_V1` binding in `verify_ethereum_checkpoint_certificate` (`bridge/src/ethereum_checkpoint.rs:22-57`). At B require `FastSwapCommitteeDomainV1::matches_validator_profile` and exactly q(n) valid votes, each exactly 4,627 B root or 3,309 B legacy per `FastSwapCommitteeDomainV1::signature_scheme`. Both `assemble_ethereum_checkpoint_certificate` and `assemble_external_lane_checkpoint_certificate` apply §4.2 (`node/src/ethereum_checkpoint_signing.rs:349-371`, `node/src/external_lane_checkpoint_source.rs:627-688`). FastSwap's own checkpoint retains its distinct quorum range.

For V2 commitment stream the V1 binary field sequence and length widths under `postfiat.ethereum.external-event-proof.v2` instead of `postfiat.ethereum.external-event-proof.v1`. Use a dedicated bounded writer, retaining the checkpoint digest and excluding JSON spelling. Its maximum preimage is `15 + 48 + 2 + 43 × (8 + 255 + 3,309) + 8 + 4 + 524,288 + 2 + 24 × 4 + 589,824 + 4 = 1,267,887 B` for legacy. Root has fewer vote bytes. Fail on any encoding error. Do not use the V1 fallback or enlarge the FastSwap encoder. Bind this commitment in all four operation signing paths, including `append_external_event_proof_commitment`.

### 5.3 Byte-math proof C — Proof, transaction and batch

#### Proof JSON

The calculated worst-case V2 proof JSON envelope for the root sizing vector is 1,662,360 B. This conservative bound leaves 434,792 B before the wrapper. The sole whole-transaction JSON size limit is `MAX_BRIDGE_PROOF_TX_JSON_BYTES = 2,097,152` (2 MiB). The earlier sizing convention is `b(524,288 + 589,824 + q × (255 + s) + 512) + 65,536`. The final term bounds the difference between aggregate base64 and field-by-field proof JSON. The independent count below proves this difference is at most 25,322 B root and 57,124 B legacy. The wrapper is entirely separate.

| Profile | n, q | Comparison input to b | b(input) | Proof envelope |
| --- | --- | ---: | ---: | ---: |
| Root ML-DSA-87 | 25, 17 | 1,197,618 | 1,596,824 | 1,662,360 |
| Legacy ML-DSA-65 | 64, 43 | 1,267,876 | 1,690,504 | 1,756,040 |

Each blob pads independently. Receipt contributes 699,052 B. For m ≤ 24 nodes totaling S bytes, `sum b(node_len) ≤ 4 × floor((S + 2m)/3) ≤ 786,496`. Each signature contributes 6,172 or 4,412 B. Each ID contributes at most `6 × 255 = 1,530` escaped content bytes.

To reproduce the structural count, serialize the V2 proof with empty blob and voter ID strings, 24 empty node strings, schema 1, maximum decimal widths for other integers, all fixed bytes 255, and two checkpoint strings of 256 six-byte escapes each. This sizing template need not validate. The checkpoint occupies 4,814 B. The rest including keys, delimiters and empty strings brings the template to `5,069 + 35q` B for q ≥ 1. Replacing those empty contents gives these upper bounds, increasing with count.

| Profile | All base64 content | ID content | Template | Sum | Envelope spare |
| --- | ---: | ---: | ---: | ---: | ---: |
| Root | 1,590,472 | 26,010 | 5,664 | 1,622,146 | 40,214 |
| Legacy | 1,675,264 | 65,790 | 6,574 | 1,747,628 | 8,412 |

#### Outer transaction wrapper

For every V2 carrier enforce the following limits on serialized string contents after escaping, excluding quotes. Keep all stricter field, scheme, authorization and operation checks. Numeric slots use at most 20 digits for u64 and 10 for u32. The proof appears exactly once. Measure wrapper bytes by subtracting that complete proof value from compact `SignedAssetTransaction` JSON. Fee quotes use the corresponding operation alone.

Source shapes are in `types/src/transactions_mempool_receipts.rs:4163-4166,4280-4289,5025-5031,5066-5085,5176-5182`, `types/src/root_accounts/address.rs:7-11,174-177`, `types/src/root_accounts.rs:10-12` and `types/src/transactions_validation_helpers.rs:514-519`.

| Common fields, including both optional objects for sizing | Bytes |
| --- | ---: |
| `chain_id`, `address_namespace`, `transaction_kind`, `source` at 512 each | 2,048 |
| `genesis_hash` 96, `signature_algorithm_id` and `algorithm_id` 64 each | 224 |
| `public_key_hex` 5,184, `signature_hex` and `root_business.everyday_approval` 59,584 each | 124,352 |
| `everyday_intent.chain_hash` 8, both epochs, fee, sequence and protocol version | 98 |
| Keys, quotes and delimiters including `unsigned`, before adding the flattened operation | 322 |
| Common subtotal | 127,044 |

The operation discriminator must equal the literal below. Each listed free text slot is ≤512 escaped bytes. Each increment includes the discriminator, all field contents, the leading comma, keys and syntax, excluding only the proof value. To reproduce the increment, insert the flattened operation with a four-byte `null` placeholder, subtract four and subtract the common subtotal.

| Operation | Free text slots | Other contents excluding discriminator | Increment |
| --- | --- | --- | ---: |
| `pftl_uniswap_destination_consume` | operator, route_id | packet_hash 96, ethereum_consume_tx_hash 64, consumed_height and finalized_height (u64) | 1,409 |
| `pftl_uniswap_refund_source` | operator, route_id | packet_hash and non_consumption_proof_hash 96 each | 1,358 |
| `pftl_uniswap_return_import` | operator, route_id, pftl_recipient | burn_event_hash and return_nonce 64 each, bridge_controller, wrapped_navcoin_token and ethereum_sender 42 each, native_nav_asset_id 96, ethereum_chain_id, amount_atoms, burn_height and finalized_height (u64) | 2,286 |
| `external_lane_release_v1` | submitter, lane_id, recipient | lock_contract_address 40, source_chain_id, lock_nonce and amount_atoms (u64) | 1,803 |

Thus the normative wrapper bound is `127,044 + 2,286 = 129,330 B`. Optional fields, mutually exclusive maxima and smaller operations cannot increase it. Reject any excess independently of the whole-transaction check.

| Profile | Proof envelope | Plus wrapper | Spare to 2,097,152 | Difference to 3,000,000 before batch framing |
| --- | ---: | ---: | ---: | ---: |
| Root | 1,662,360 | 1,791,690 | 305,462 | 1,208,310 |
| Legacy | 1,756,040 | 1,885,370 | 211,782 | 1,114,630 |

#### Admission and proposal order

1. Bound the HTTP body or RPC line before parsing. Legacy RPC uses the SDK `MAX_RPC_REQUEST_BYTES` (8,388,608 B). Profile RPC and the profile HTTP body use `MAX_PROFILE_COMMITTEE_FRAME_BYTES` (4,194,304 B). Permit that body budget on upgraded legacy edges for V2 fee quotes only, retaining the 65,536 B default for other methods. Use a bounded streaming reader for large requests. On a legacy edge above 65,536 B, require the fee quote method, an inner operation no larger than 2,097,152 B and a V2 proof carrier as identified in step 2 before forwarding. Reject duplicate keys and unrelated methods before building a JSON tree. Apply the same inner ceiling to V2 quotes on profile edges. The edge has no chain store. It checks V2 shape for sizing while the node decides activation. Preserve `edge_serves_method` and its allowlist. It serves `asset_fee_quote`, not signed asset submission. Submit through an authorized RPC endpoint.
2. From B apply the same 2,097,152 B pre-parse ceiling to **all** asset `operation_json` and `signed_asset_transaction_json` strings, including finality submission and direct node input. Count UTF-8 bytes after outer RPC unescaping, including inner whitespace. Stop at the first excess byte before inner deserialization. This avoids needing a bridge discriminator to reject oversized input. For bounded values match the exact `operation` tag at the operation root or under `unsigned` and the corresponding non-null proof field. Reject ambiguity, misplaced proof fields and version mismatches. Only recognized V2 carriers qualify for legacy size relief. Preserve tighter legacy limits otherwise. Recheck compact serialized bytes for typed submissions and in block validation. No external JSON whitespace rule changes earlier block validity.
3. Apply the singleton fit check below to all new asset admissions, including before B under historical batch limits. Measure the submitted inner length and the compact singleton separately. Reject non-bridge submissions in the 3,000,000…4,194,304 B range. Apply this local refusal even to padded JSON that would shrink on reserialization. Do not grant them the V2 exception. A fee quote does not reserve mempool space.
4. From B only, allow a batch containing exactly one V2 proof transaction and no other entry a compact payload budget of `MAX_BRIDGE_PROOF_TX_JSON_BYTES + 2 × MAX_ROOT_RPC_BYTES = 2,359,296` B. Apply the same budget in construction, reference recomputation and verification, retaining the root reservation of 262,144 B and all verification work limits. The singleton payload tuple adds at most 635 B (512 chain, 96 genesis, 10 protocol digits and 17 syntax bytes). The compact batch adds 153 B for a 96-byte batch ID, empty transfers and one asset entry. Hence at most 1,886,005 B payload and 1,885,523 B batch, both within the remaining 2,097,152 B. Keep the ordinary `MAX_BATCH_PAYLOAD_BYTES` (1,048,576 B) for every other batch. This exception requires height context throughout the DAG.
5. For that singleton emit compact batch JSON. Base64 content needs no further escaping. The escaped batch including string quotes is bounded by `1,675,264 + 2 × (65,790 + 6,574 + 129,330 + 153) + 2 = 2,078,960 B`. The same bound without batch syntax leaves room under 4 MiB for a compact RPC wrapper, which must also pass the actual body limit. At `exceeds_batch_byte_caps` replace the unconditional first-entry bypass with this singleton fit decision. Measure the actual escaped batch at admission and proposal against the smaller of the configured fresh proposal budget and 3,000,000 B. Reject an entry that cannot fit alone, including the first selected entry. Defer one that only fails because of other entries. Preserve verified reproposal, precommit and historical replay exceptions. A smaller local budget can prevent inclusion. These local checks do not redefine historical block validity.

Relevant callers are `read_http_request` and `handle_connection` (`node/src/rpc_http_edge.rs:114-120,198-201,289-296,371-379,470-530`), `handle_rpc_serve_connection` (`node/src/rpc_cli.rs:908-940,1024-1038,4234-4240`, `node/src/rpc_serve_runtime.rs:209-221`, `node/src/transport_protocol.rs:1359-1381`), `rpc_sdk/src/protocol_requests.rs:217-244,417-450,2808-2815`, `node/src/lifecycle_queries.rs:16,3322-3351` and `node/src/mempool_proposals.rs:154-165,511,3500-3536,3619-3649`. Apply the exception in `reference_for_mixed_transactions_with_assets` and `check_account_budget_with_external_work` (`mempool_dag/src/lib.rs:535-617,1212-1253`, `types/src/root_accounts.rs:60`). Check `json_escaped_string_len` in `node/src/transport_runtime.rs:3869-3880,4118-4153,4329,4408-4420`. Execution paths are `execution/src/pftl_uniswap_ethereum_verification.rs:340-378` and `execution/src/external_lane_release.rs:167-220`.

### 5.4 Complete network frame

`FramedMessage` is metadata. Its `payload_len` counts logical bytes hashed by `network_payload_hash` (`network/src/lib.rs:42-49,215-304`). The TCP wire format is one JSON envelope followed by LF. It has **zero length-prefix bytes**. The hash preimage prefix is local. See `transport_frame_limit_for_profile`, `read_transport_line_with_limit`, `read_transport_line_from` and `write_transport_frame_io` in `node/src/transport_protocol.rs:1152-1162,1282-1347,1434-1447` and the legacy alias in `node/src/transport_cli.rs:37`.

Let L be the §3.1 chain limit, P the actual serialized payload fields including quotes and escaping, and E every other serialized byte including schema/discriminator, authentication, all metadata, decimal lengths, field names, separators and braces. Count each byte once. The invariant is `prefix + E + P + LF = 0 + E + P + 1 ≤ L`. Consequently the complete JSON body is at most 134,217,727 B root or 4,194,303 B legacy. For a measured E the payload budget is exactly `L − 1 − E`. Reject arithmetic overflow or underflow. A payload of L bytes never fits.

- Pass the chain limit into `frame_message` and `verify_message_payload`. Reject zero or a limit above the selected chain maximum, empty or oversized IDs and topic (255 B each, recipient optional), chain IDs over 256 B and invalid domains. Require both declared and actual logical length ≤ L − 1 and equal on verification before hashing, copying or reserving payload-sized buffers.
- Before transmission count the exact envelope through a checked, bounded serializer, including nested escaping. Fixed-width digest placeholders may be used for the pre-hash count. Stop at L − 1 body bytes if another byte is requested. Check the final wire bytes again. An in-memory metadata object alone cannot authorize transmission.
- Receive incrementally with bounded storage, reject missing LF and excess bytes before envelope parsing or payload hashing. A one-byte overrun probe is never part of accepted storage. Any adapter with a p-byte length prefix must require `P ≤ L − p − E − 1` and reject oversized declared lengths before allocation. Do not add a prefix to existing TCP lines.

## 6. Decision D4 — Compact Vote V2

### 6.1 V1 freeze

Freeze `COMPACT_VOTE_SET_VERSION = 0x01` with its original 54-byte header, 5-byte record prefix and the four tag widths of §2.1. Keep V1 preimages, base64, IDs and allowed schemes at their historical heights. The existing compact activation still determines whether a compact set is used at all. Earlier noncompact slots stay noncompact.

### 6.2 One V2 layout

Introduce `COMPACT_VOTE_SET_VERSION_V2 = 0x02`. Ranges below are half-open, all multibyte integers big-endian. The profile byte is fixed at 0x01. Reject any other value.

| V2 bytes | Meaning |
| --- | --- |
| [0,1) | Version 0x02 |
| [1,2) | Profile 0x01, fixed u16 signature length |
| [2,3) | `CompactVoteSetKind::tag` from 0x01 through 0x05 |
| [3,51) | 48-byte committee root |
| [51,53) | Committee size, u16 |
| [53,55) | Vote count, u16 |
| From 55 | Each record is signer position u16, scheme tag u8, signature length u16, then exactly that many signature bytes |

Both versions use the immutable widths 0x01 → 3,309, 0x02 → 4,627, 0x03 and 0x04 → 29,792. Recognizing a tag does not authorize that scheme for a committee. A signature above 65,535 B requires another wire version. See `types/src/compact_vote.rs:26-84,193-235,248-332`.

### 6.3 Policy and allocation order

Pass the proposed `CompactVoteDecodePolicy` (expected version and maximum committee) to the existing codec entry points in §3.1. Carry the selected version through construction, serialization, deserialization and `CompactVoteSet::append_id_field` (`types/src/compact_vote.rs:346-379,452-458`). If the enclosing height has not yet been validated, retain a bounded byte slice until it is available. Do not infer policy from the first byte.

1. Before base64 decoding bound text by `b(header + max_committee × 29,797)`. Require canonical padded round trip. Check header presence, exact version, V2 profile and known kind.
2. Require `1 ≤ count ≤ committee_size ≤ policy.max_committee` and one vote for a proposal. Before reserving the vote vector, reject if remaining bytes are fewer than `count × 3,314` or more than `count × 29,797`, using checked arithmetic.
3. Check strictly increasing in-range positions, known scheme tags, exact widths and enough bytes before copying each signature. Require exact exhaustion. Check slot, root, committee size, scheme, quorum or proposer identity and signatures against the authenticated committee. Hash only the accepted version's canonical bytes.

### 6.4 Byte-math proof D — Codec delta

V2 adds one raw byte per set and zero per vote. Base64 grows by four bytes exactly when V1 raw length is divisible by three.

| Scheme and votes | V1 raw | V1 base64 | V2 raw | V2 base64 | Base64 delta |
| --- | ---: | ---: | ---: | ---: | ---: |
| ML-DSA-87, 17 of 25 | 78,798 | 105,064 | 78,799 | 105,068 | +4 |
| ML-DSA-87, 24 of 35 | 111,222 | 148,296 | 111,223 | 148,300 | +4 |
| SLH, 17 of 25 | 506,603 | 675,472 | 506,604 | 675,472 | 0 |
| SLH, 24 of 35 | 715,182 | 953,576 | 715,183 | 953,580 | +4 |
| SLH, 35 of 35 | 1,042,949 | 1,390,600 | 1,042,950 | 1,390,600 | 0 |

At 35 the 39 full SLH sets and the one-vote proposal add 40 raw bytes total. The proposal grows from 29,851 to 29,852 raw bytes and stays at 39,804 base64 bytes. The all-member base64 subtotal remains 54,273,204 B. The quorum subtotal grows by 156 B to 37,229,424 B.

## 7. Decision D5 — Activation, compatibility and replay

### 7.1 Schedule validation

Add three optional u64 fields to `Genesis`, each with `#[serde(default, skip_serializing_if = "Option::is_none")]`, following `types/src/core_chain.rs:422-428`. Omitted fields preserve existing genesis serialization and hashes. Configuring fields at genesis changes those bytes. Running chains schedule through governance without rewriting genesis. The proposed amendment kinds are `GOVERNANCE_KIND_UNIFIED_PROFILE_BOUNDS_V1_ACTIVATION_HEIGHT`, `GOVERNANCE_KIND_BRIDGE_PROOF_BOUNDS_V1_ACTIVATION_HEIGHT` and `GOVERNANCE_KIND_COMPACT_VOTE_V2_ACTIVATION_HEIGHT`.

| Symbol | Height field | Effect |
| --- | --- | --- |
| F | `fastpay_compact_recovery_activation_height` (existing) | Root compact filings and active roster change |
| U | `unified_profile_bounds_v1_activation_height` | Constructor, auxiliary and compact filing checks |
| B | `bridge_proof_bounds_v1_activation_height` | V2 proof, exact Ethereum quorum and bridge batch rule |
| C | `compact_vote_v2_activation_height` | V2 compact vote slots |

Apply these invariants in `Genesis::validate` and to the complete prospective effective schedule before accepting any amendment. Preserve existing checks in `types/src/core_chain.rs:797-799,840-863` and `types/src/validator_profile.rs:237-249`.

- Reject zero for any configured F, U, B or C. An absent effective height never fires. Root requires both profile fields and both existing consensus V2 and compact V1 start heights set to 1. Legacy requires both profile fields and F to be absent.
- Root U requires F present with F ≤ U. Legacy U has no F dependency. B requires U present and U ≤ B on both chains. C requires U present and U ≤ C on both chains. Reject a missing prerequisite even if a dependent gate starts at 1.
- C additionally requires both existing heights to be present and `0 < consensus_v2_activation_height ≤ compact_vote_activation_height ≤ C`. No order is required between B and C. Equality is permitted throughout. In particular, U = B = C = 1 requires F = 1 on root.
- For each new gate take the earliest specified genesis or committed governance height, following the minimum rule at `types/src/core_chain.rs:578-587`. A new governance height must be strictly after its inclusion height. Reject retroactive, postponing or disabling changes. A later duplicate cannot move an earlier gate. Resolve coordinated changes atomically, validate the result and freeze each activated rule on that history. Resolve policy for block h using the committed parent state and genesis, never amendments inside h.

### 7.2 H-1 / H / H+1 activation-gate interaction and compatibility matrix

Each row sets H to its own gate. Entries describe that gate's change only. Evaluate all rows at each actual height, including adjacent activations. For ties apply F, then U, then B and C independently, with no intermediate acceptance window. For H = 1 the H-1 fixture is the genesis state.

| Chain and H | H-1 | H | H+1 |
| --- | --- | --- | --- |
| Root U | Constructor uncapped, auxiliaries ≤64. Before F tags 6/7, otherwise compact with up to 25 witnesses | Constructor ≤35, active and auxiliaries ≤25. Tags 9/10 exact quorum or confirmed zero | Same U checks |
| Legacy U | Constructor uncapped, auxiliaries ≤64, tags 6/7 | Constructor ≤64, auxiliaries ≤64, tags 6/7 | Same U checks |
| Root B | V1 proof, q(n)…n votes, auxiliary cap 64 if U = B else 25 | V2 only, n ≤25, exactly q(n) votes (≤17), §5 singleton enabled | Same B checks |
| Legacy B | V1 proof, n ≤64, q(n)…n votes | V2 only, n ≤64, exactly q(n) votes (≤43), §5 singleton enabled | Same B checks |
| Root C | Compact V1 ≤1,024 | V2 only ≤35, actual active roster ≤25 | Same C checks |
| Legacy C | V1 ≤1,024 if compact active, otherwise existing noncompact form | V2 only ≤64 | Same C checks |

With U alone, earlier proof and vote versions remain in force. With U and B only, compact votes remain on the old schedule. With U and C only, the V1 proof path remains available under U's auxiliary limits. With all three active, require both V2 representations. The transport cap, local singleton fit check and client work limit apply immediately on software upgrade. Neither changes historical consensus validity.

### 7.3 Subject heights

- Consensus uses the authenticated `certificate_height` (round height for proposals, prepare and precommit QCs and timeout certificates, certified block height for block certificates). For a commit these must equal its `block_height`, including prior prepare QCs from earlier rounds of that height (`ordering_fast/src/consensus_v2.rs:656-677,1282-1316`). Reject mismatches. A separately referenced historical certificate in a later sync response retains its own height and historical roster. Never transcode its ID.
- For new FastSwap checkpoints, Ethereum certificates embedded in operations, receipt proofs and FastPay filings, use the admitting PFTL `block_height`. Here `proof_height` means that PFTL inclusion height. Neither Ethereum block number, observed head, log index, claimed submission height nor signature collection time selects the gate. Resolve the authorized epoch independently. Replaying an already committed proof uses its original inclusion height. A fresh submission of an older event must use the currently required representation.
- Resolve validator changes by `first_effective`, even when proposed earlier. Install FastPay committees under the install height rules. For mempool admission and fee estimates use the next candidate block height and its parent schedule. Proposal and execution recheck against the actual block.

### 7.4 State transition and rollout

1. Upgrade validators, RPC clients, wallets and relayers with U, B and C unset first. On a running chain target a height more than 1,000 blocks beyond the tip after readiness checks. This rollout lead time is distinct from consensus schedule validation.
2. No grandfathering for live oversized committees. Before scheduling U, complete governance rotation or retirement of every root auxiliary roster above 25, including route, lane and pending assignments. Drain obligations and finalize checkpoints that still require the old roster. Require any replacement committee and its root to be effective by U-1. For a genesis schedule check initial memberships directly. Reject a schedule if this is unsatisfied. Once scheduled, reject any intervening change that would leave an oversized roster at U-1 or later. Apply the same preflight to legacy consensus sets above 64. Apply the same schedule and intervening-change checks to B for checkpoint ID and domain widths. Never truncate a registered committee or change quorum in place. Keep superseded oversized epochs solely for historical verification.
3. Whenever the candidate height or parent changes, including restart, reorg and each gate, revalidate pending and persisted entries before selection or relay. At B evict V1 proofs even for earlier events (`ethereum_proof_v1_retired`). At U evict disallowed filings and stale committee references. At C discard pending consensus artifacts encoded for the wrong subject height. Evict all entries that no longer fit. Retain still-valid entries with unchanged bytes and IDs. Clients must rebuild and re-sign changed transactions. Nodes must not convert signed bytes.
4. On an allowed rollback or branch switch restore the parent schedule, committee journal and epoch state together. Invalidate branch-dependent caches and re-evaluate disconnected transactions at the new next height. Re-admit only valid original bytes. A return below B rejects V2 and can accept a resubmitted V1. A return below C selects the earlier slot format. Crossing forward again must reproduce the same decisions on the same history. Never roll back finalized state merely to disable a gate. A binary unable to validate the active rules must stop before processing them.

## 8. Failure modes and required responses

| Case | Required response |
| --- | --- |
| A1. Emergency view change | Reject oversized construction before key-map allocation. Test complete blocks with all prior QCs as well as the §3.3 subtotals. |
| A2. Excess FastPay responses | Select only q(n) before computing the filing ID. Enforce the actual intent byte limit independently. |
| A3. Forged earlier signature or duplicate flood | Reject oversized collections before any candidate verification. Within budget only a verified witness can occupy a signer slot. |
| A4. Committee size divisible by three | Require one more than two thirds. |
| A5. Large decimal proof or stranded pending entry | Bound input before decoding, require the correct proof version and test actual singleton fit. |
| A6. Small logical payload, oversized escaped frame | Count all envelope bytes and the terminator. Reject spoofed lengths before hashing. |
| A7. Wrong vote version or truncated records | Resolve subject height first. Refuse the wrong representation or impossible aggregate length before vector allocation. |
| A8. Stale auxiliary committee | Require rotation before scheduling U and recheck epoch and membership at use. |

## 9. Implementation manifest and verification acceptance

### 9.1 Integration boundaries

- `types` owns the constants, schedule checks, height policy, canonical codecs, transaction shapes and commitments. `ordering_fast` and the node's consensus artifact readers must carry that policy through every construction and certificate path.
- `execution` and `bridge` must use the same resolved limits for installation, filing, checkpoint and proof verification. `mempool_dag` and `node` must agree on the exact payload, reserved account capacity, fresh proposal and replay checks.
- `network` and node transport must count complete frames. `rpc_sdk`, the HTTP edge, RPC server, CLI, `wallet_wasm`, `wallet-web` and `wallet-extension` must share admission or construction rules where applicable. Section 3.1 names the enforcement sites.

### 9.2 Required tests

These are acceptance requirements for implementation. The numerical examples alone do not establish runtime behavior.

| ID | Evidence required |
| --- | --- |
| T1 | Test root launch 7/8 and compact 25/26 at genesis, admission, pending rotation and first effective height. Test digest and council 35/36 independently. Serialize synthetic full 35-member SLH view changes for both codecs including metadata and the batch. Require ≤60,397,977 B. Reproduce every §3.3 subtotal and both overflow crossings. |
| T2 | Isolate `for_profile` with valid synthetic keys at 25, 26, 35 and 36. After U the constructor accepts through 35 and rejects 36. Separately refuse activation of 26 through governance and registry resolution. Test legacy `try_new` at 64/65 before and from U. Reject cross-profile constructor use. |
| T3 | Round-trip all four tag widths in both versions, preserve V1 golden bytes and IDs, and reproduce §6.4. Reject unknown profile, wrong version, wrong slot, wrong width, surplus bytes, unsorted or duplicate positions and oversized base64. Header-only cases claiming 1,024 V1 or 35 V2 votes must fail before vote allocation. |
| T4 | For n = 1…128 verify both quorum formulas, especially 6, 12, 18 and 24. At exactly 2n candidates test duplicates, forged lexicographically earlier signatures and shuffled input. At 2n + 1 assert deterministic refusal and zero candidate signature calls, including checkpoint file lists and wallet inputs. |
| T5 | Reproduce §4.4 and check the actual encoded length, including nonmatching cancellation headers. On n = 25 test a small valid 18-vote pre-U filing, reject it from U, accept 17, accept a recorded confirmation with zero and reject a zero-witness cancellation. Reject 21 wide votes on size alone before U. |
| T6 | Exercise each §5.2 component at limit and limit + 1, malformed base64, unused nodes, wrong ID length, wrong scheme, wrong quorum and V1/V2 commitment vectors. Unit-test the raw accumulator independently when other bounds make its maximum unreachable. Serialize both proof templates and all four wrappers, including escaped strings and optional authorization. |
| T7 | Quote via the HTTP edge and submit via authorized RPC and direct admission on both profiles. Include valid V2 proofs larger than 1 MiB through singleton proposal, DAG verification, execution and replay. Reject mixed-batch use of the exception. Test the length guard alone at 2,097,152 and 2,097,153 B, keeping shape checks separate. Reject oversized ordinary assets, including a 3.5 MiB input. Test a smaller local proposal cap. |
| T8 | For both L values hold envelope width fixed and vary serialized content to make full frames L−1, L and L+1. Accept the first two, refuse the third on read and write. Include escaped payloads, auth, length digit changes, missing LF, any adapter prefix, spoofed lengths and a logical payload of L. Check early failures perform no payload-sized allocation or hashing. |
| T9 | Compare Rust CLI/SDK, JS, extension and WASM selection, normalized signatures, tags, bytes and IDs for the same inputs. Cover root before and after F, legacy text filings, transfer, unwrap, cancellation, confirmation and insufficient quorum. |
| T10 | Require immutable golden historical fixtures from the reference implementation for both chain types, including omitted-field genesis hashes, old filings, checkpoint commitments, vote IDs, blocks, receipts and state roots. Replay unchanged prefixes and restart from snapshots. Compare an independent implementation with Rust on serialized bytes, accepted and rejected cases, IDs and resulting state for every boundary in §7.2. |
| T11 | Cover all permitted schedules on both profiles. Test none, U alone, U then B only or C only, U=B, U=C, U=B=C, U<B=C, U=B<C, U=C<B, U<B<C and U<C<B. Include adjacent and separated heights, F=U and F<U on root, legacy compact start at C or earlier, genesis start, governance minima, H-1/H/H+1 and reverse then forward replay. Reject zero, absent prerequisites, B<U, C<U, root U<F and retroactive changes. Exercise mandatory shrink, stale assignments, mempool eviction and disconnected resubmission across each transition. |
