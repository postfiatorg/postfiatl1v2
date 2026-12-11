# Unified Validator Profile Caps, FastPay Quorum Trim & Bridge RPC Size Bounds v1

- **Status:** Normative engineering specification (zero open design decisions; ready for implementation).
- **Version scope:** `postfiatl1v2` at commit `c845b0632`. Every file path, line number, struct, function, and constant cited as baseline behavior was verified directly at `c845b0632`.
- **Components:** `crates/types`, `crates/crypto_provider`, `crates/ordering_fast`, `crates/bridge`, `crates/network`, `crates/rpc_sdk`, `crates/wallet_wasm`, `crates/node`, `wallet-web`, and `wallet-extension`.
- **Activation model:** Height-gated via optional `Genesis` activation fields (`#[serde(default, skip_serializing_if = "Option::is_none")]`) so legacy chains keep identical genesis hashes and byte-for-byte historical replay.

---

## 1. Executive Summary & Normative Engineering Decisions

At `postfiatl1v2@c845b0632`, committee caps, recovery witness trimming, bridge receipt proof bounds, network frame limits, and compact vote signature widths are defined independently across seven crates. The resulting mismatches create four concrete protocol failures:

1. **Fragmented committee caps (`7 / 25 / 35 / 64 / 128 / 1024 / unbounded`) and emergency SLH-DSA block overflow:** `validator_profile.rs` hardcodes `35` in `roster_digest` and governance validation, delegates active validator checks to FastPay's `25` (`FASTPAY_COMPACT_COMMITTEE_CAP`), leaves `ConsensusV2ValidatorSet::try_new` uncapped, caps FastSwap/Ethereum checkpoint committees at `64`, caps legacy FastPay at `128`, and allows `1024` in `CompactVoteSet`. Under emergency `SLH-DSA-SHA2-256s` (`29,792 B` signatures), a worst-case Consensus V2 view-change block overflows `MAX_PROFILE_BLOCK_BYTES` (`64 MiB`) at **39 validators** with all-$n$ vote sets (`69,668,992 B` with a 3 MB batch) and at **47 validators** even with quorum-trimmed vote sets (`67,881,816 B` with a 3 MB batch).
2. **FastPay 64-input reveal overflow above minimal quorum:** A root-profile `ML-DSA-87` compact reveal (Tag 9) with 64 inputs, 8 outputs, and 4 memos fits `FASTSWAP_MAX_INTENT_BYTES` (`131,072 B`) at exact BFT quorum $q(25) = 17$ (`111,171 B` typical, `116,078 B` worst-case), but overflows `131,072 B` starting at **21 votes** worst-case (`135,614 B`) and **22 votes** typical (`134,376 B`), reaching `148,299–155,150 B` at all 25 votes. Yet `fastpay_compact_filing.rs` sets `MAX_ITEMS = 25`, `FastLanePrimaryTransactionV1::compacted()` does not trim, and non-root JS/RPC callers bypass `select_quorum`.
3. **Bridge RPC & block-loop size inversion + unbounded network framing:** `EthereumExternalEventProofV1` permits `64` proof nodes × `64 KiB` (`4 MiB`) + `1 MiB` receipt + `64` votes × `16 KiB` signature cap = `6,308,288 B` raw, which expands via `serde_json` `Vec<u8>` decimal arrays (up to 4×) to **`25,233,152 B` (~24.06 MiB)**—exceeding `MAX_RPC_REQUEST_BYTES` (`8 MiB`), `MAX_PROFILE_COMMITTEE_FRAME_BYTES` (`4 MiB`), and `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3,000,000 B`). Separately, `crates/network/src/lib.rs` (`frame_message`, `verify_message_payload`) performs zero length checks against `MAX_PROFILE_FRAME_BYTES` (`128 MiB`) before allocating and hashing payloads.
4. **Height-blind, rigid `CompactVoteSet` v1 codec:** `compact_vote.rs` hardcodes `version = 0x01`, a `u16` signature length, a global compiled width table (`SignatureScheme::signature_len()`), and `COMPACT_VOTE_SET_MAX_COMMITTEE = 1024`, preventing safe signature-width evolution without risking historical replay breakage or pre-allocation DoS.

This specification establishes **five closed engineering decisions**:

| ID | Decision | Normative Outcome |
| :--- | :--- | :--- |
| **D1** | **Single source of truth for validator & committee caps** | Introduce `ValidatorProfileLimits` in `crates/types/src/validator_profile.rs` deriving all caps from genesis profile + height: `PROFILE_EMERGENCY_SLH_CEILING = 35` (hard consensus, governance, and emergency SLH-DSA ceiling), `PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH = 7` (pre-compact root profile), and `PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT = 25` (compact root profile active validator, FastPay, FastSwap, and Ethereum checkpoint cap). Legacy non-profile chains retain `64` (FastSwap/bridge) and `128` (legacy FastPay) strictly for historical replay. |
| **D2** | **Deterministic FastPay quorum-trim rule** | Lock minimal BFT quorum to $q(n) = \lfloor 2n/3 \rfloor + 1 = n - \lfloor (n-1)/3 \rfloor$ (never $\lceil 2n/3 \rceil$). Every client/SDK/WASM builder trims reveals and cancel decisions deterministically via verify-before-dedup sorted `(validator_id ASC, signature_hex ASC)` selection to exactly $q(n)$ witnesses. From activation, Tag 9/10 codecs and mempool admission enforce `witness_count == q(n)` (or `0` for witness-free confirmations). |
| **D3** | **Bounded Ethereum receipt proof + certificate envelope & network frame enforcement** | Introduce `EthereumExternalEventProofV2` with canonical base64 byte serialization, single-source bounds (`receipt <= 512 KiB`, `nodes <= 24`, `internal_node <= 2 KiB`, `total_nodes <= 576 KiB`, `total_raw <= 1,280 KiB`, exact scheme signature width, quorum-trimmed votes) guaranteeing the full `SignedAssetTransaction` JSON (`<= 1.78 MiB`) strictly nests inside `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3.0 MB`) `< MAX_PROFILE_COMMITTEE_FRAME_BYTES` (`4 MiB`) `< MAX_RPC_REQUEST_BYTES` (`8 MiB`). Enforce `MAX_PROFILE_FRAME_BYTES` / `MAX_LEGACY_TRANSPORT_FRAME_BYTES` pre-allocation in `crates/network/src/lib.rs`. |
| **D4** | **Versioned `CompactVoteSet` v2 codec with immutable width profiles** | Freeze `0x01` immutably for historical replay `< compact_vote_v2_activation_height`. Activate `0x02` adding a 1-byte `codec_profile_id` (`0x01 = STD_U16` with +1 B header / 0 B per-vote overhead; `0x02 = EXT_U32` supporting `u32be` lengths up to `256 KiB` and future tags `0x05..=0x7F` via immutable height-gated width tables), plus `CompactVoteDecodePolicy` enforcing height-exact version and pre-allocation length checks. |
| **D5** | **Height-gated activation & zero-regression replay** | Gate all breaking consensus/codec/envelope rules on three explicit optional `Genesis` fields (`unified_profile_bounds_v1_activation_height`, `bridge_proof_bounds_v1_activation_height`, `compact_vote_v2_activation_height`), preserving all existing genesis hashes and historical replay. |

---

## 2. Baseline Codebase Audit (`postfiatl1v2@c845b0632`)

### 2.1 Cryptographic Primitive Sizes (`crates/crypto_provider/src/signature.rs`)

All byte calculations in this specification use the exact FIPS 204 / FIPS 205 constants verified in `crates/crypto_provider/src/signature.rs:31-45` and `crates/crypto_provider/src/signature/tests.rs:28-73`:

| Scheme (`SignatureScheme`) | Compact Tag (`compact_vote.rs:61-68`) | Public Key (raw / hex) | Signature (raw / hex) | Private Key (raw) | Role in Root-Key Profile (`validator_profile.rs:18-19`) |
| :--- | :---: | ---: | ---: | ---: | :--- |
| `MlDsa65` (`"ML-DSA-65"`) | `0x01` | `1,952 B` / `3,904` | `3,309 B` / `6,618` | `4,032 B` | Legacy default chain only |
| `MlDsa87` (`"ML-DSA-87"`) | `0x02` | `2,592 B` / `5,184` | `4,627 B` / `9,254` | `4,896 B` | `ACTIVE` validator & everyday suite |
| `SlhDsaSha2_256s` (`"SLH-DSA-SHA2-256s"`) | `0x03` | `64 B` / `128` | `29,792 B` / `59,584` | `128 B` | `EMERGENCY` validator, link & governance suite |
| `SlhDsaShake256s` (`"SLH-DSA-SHAKE-256s"`) | `0x04` | `64 B` / `128` | `29,792 B` / `59,584` | `128 B` | Reserved (`experimental-slh`) |

### 2.2 Inventory of Conflicting Caps & Unbounded Paths at `c845b0632`

| Subsystem | File & Lines (`c845b0632`) | Current Value / Behavior | Defect Closed by This Spec |
| :--- | :--- | :--- | :--- |
| Profile block & frame limits | `crates/types/src/validator_profile.rs:13-16` | `MAX_PROFILE_BLOCK_BYTES = 67,108,864` (64 MiB); `MAX_PROFILE_FRAME_BYTES = 134,217,728` (128 MiB) | Comment assumes `<= 35` SLH members, but no shared constant binds consensus/auxiliary committees to `35` or `25`. |
| Profile roster & council cap | `crates/types/src/validator_profile.rs:115, 163` | Hardcoded magic literal `35` in `roster_digest` and `ValidatorGenesis::descriptor_digest` | Disconnected from `FASTPAY_COMPACT_COMMITTEE_CAP = 25` (`validator_profile.rs:240`) and `changes.rs:146, 175, 438`. |
| Consensus V2 validator set | `crates/ordering_fast/src/consensus_v2.rs:85-120` | `try_new` and `for_profile` have **no upper bound** on validator count | Allows constructing `n > 35` sets that overflow `MAX_PROFILE_BLOCK_BYTES` under emergency SLH-DSA view changes (`commit.prior_qcs.len() <= n`, `:1277`). |
| Compact vote wire codec | `crates/types/src/compact_vote.rs:15, 22, 225-232, 271, 293, 314-322` | `VERSION = 0x01`; `MAX_COMMITTEE = 1024`; `u16` sig len checked against global `scheme.signature_len()` | Height-blind; allocates `Vec::with_capacity(count)` up to 1,024 before verifying profile cap; cannot add >64 KiB schemes or evolve width tables safely. |
| FastPay launch & compact caps | `crates/types/src/fastpay_recovery_types.rs:54-67, 100-131` | `MAX_FASTPAY_RECOVERY_VALIDATORS = 128`; `FASTPAY_LAUNCH_COMMITTEE_CAP = 7`; `FASTPAY_COMPACT_COMMITTEE_CAP = 25`; `FASTPAY_COMPACT_INPUT_CAP = 64` | Four separate cap constants; compact codec (`fastpay_compact_filing.rs:38`) sets `MAX_ITEMS = 25` instead of trimming/enforcing quorum `q(25) = 17`. |
| FastPay client/SDK assembly | `crates/rpc_sdk/src/fastpay_filing.rs:12-48, 85-172`; `wallet-web/src/lib/tx-builder.js:516-615`; `crates/types/src/fastswap_types.rs:1219-1234` | `select_quorum` trims only inside `build_fastpay_recovery_filing_in_form`; `tx-builder.js:527` invokes it only when `rootProfile`; `compacted()` does not trim | Any caller submitting 21–25 collected votes on a 64-input order exceeds `FASTSWAP_MAX_INTENT_BYTES` (`131,072 B`) and fails admission. |
| FastSwap & bridge committees | `crates/types/src/fastswap_types.rs:18, 260`; `crates/types/src/ethereum_bridge_types.rs:178` | `FASTSWAP_MAX_VALIDATORS = 64`; `EthereumCheckpointCertificateV1` allows `<= 64` votes with `<= 16,384 B` sigs (`:194`) | Unreconciled with root profile cap (`25` active / `35` hard ceiling); allows arbitrary 16 KiB garbage signatures prior to scheme check. |
| Ethereum receipt proof bounds | `crates/types/src/ethereum_bridge_types.rs:4-6, 205-249`; `crates/bridge/src/ethereum_receipt.rs:4-6, 684-715` | Duplicated private constants: `64` nodes × `64 KiB` + `1 MiB` receipt; **no total node byte cap**; `Vec<u8>` JSON serialization | Worst-case proof + certificate = `6,308,288 B` raw → **`25,233,152 B` JSON**, breaking `MAX_RPC_REQUEST_BYTES` (`8 MiB`), `MAX_PROFILE_COMMITTEE_FRAME_BYTES` (`4 MiB`), and `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3 MB`). |
| RPC / HTTP edge / mempool limits | `crates/rpc_sdk/src/protocol_requests.rs:217, 235-241, 442-448`; `crates/node/src/rpc_http_edge.rs:119, 372-377`; `crates/node/src/rpc_cli.rs:1024-1036`; `crates/node/src/lifecycle_queries.rs:3322-3342`; `crates/node/src/lib.rs:326` | `8 MiB` RPC line; `4 MiB` profile HTTP edge & `check_asset_json_size`; `64 KiB` non-profile HTTP edge; `3,000,000 B` validator loop block cap | Non-monotonic limits allow 3.01–4.00 MiB asset transactions carrying bridge proofs to enter mempool yet never fit in a proposed block. |
| Network message framing | `crates/network/src/lib.rs:215-284` | `frame_message` and `verify_message_payload` perform **no payload size check** before `Vec::with_capacity` and hashing | Disconnected from `transport_protocol.rs:1156-1162` (`MAX_PROFILE_FRAME_BYTES = 128 MiB` / `MAX_TRANSPORT_FRAME_BYTES = 4 MiB`). |

---

## 3. Decision D1 — Unified `ValidatorProfileLimits` Single Source of Truth

### 3.1 Normative Constants & Derivation Model

Every committee-size and block-size bound MUST be derived from a single module in `crates/types/src/validator_profile.rs`. No crate may hardcode `35`, `25`, `64`, or `128` as an independent root-profile bound.

```rust
// crates/types/src/validator_profile.rs

/// Hard consensus, governance, and emergency SLH-DSA-SHA2-256s validator ceiling.
/// Derived directly from MAX_PROFILE_BLOCK_BYTES (64 MiB) for a worst-case
/// Consensus V2 view-change block carrying up to N prior prepare QCs plus TC,
/// prepare QC, precommit QC, block certificate, proposal signature, and a 3 MB batch.
pub const PROFILE_EMERGENCY_SLH_CEILING: usize = 35;

/// Root-key profile governance council ceiling (SLH-DSA-SHA2-256s approvals).
pub const PROFILE_GOVERNANCE_COUNCIL_CAP: usize = PROFILE_EMERGENCY_SLH_CEILING;

/// Active validator & FastPay committee cap on the root-key profile prior to
/// `fastpay_compact_recovery_activation_height`.
pub const PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH: usize = 7;

/// Active validator & unified committee cap on the root-key profile from
/// `fastpay_compact_recovery_activation_height` while FASTSWAP_MAX_INTENT_BYTES
/// remains 131,072 B and FastPay committee membership equals the active validator set.
pub const PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT: usize = 25;

/// Legacy non-root-profile bounds retained solely for historical replay compatibility.
pub const LEGACY_FASTSWAP_COMMITTEE_CAP: usize = 64;
pub const LEGACY_FASTPAY_COMMITTEE_CAP: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatorProfileLimits {
    pub root_profile: bool,
    pub active_validator_cap: usize,
    pub emergency_slh_ceiling: usize,
    pub governance_council_cap: usize,
    pub fastpay_committee_cap: usize,
    pub fastpay_input_cap: usize,
    pub auxiliary_committee_cap: usize, // FastSwap, Ethereum checkpoint, Uniswap proofs
    pub compact_vote_max_committee: u16,
    pub max_block_bytes: usize,
    pub max_frame_bytes: usize,
}
```

#### Resolution Rule (`Genesis::validator_profile_limits_at(height: u64)`)

1. **Root-key profile (`genesis.validator_profile.is_some()` or `genesis.root_account_hash.is_some()`):**
   - `emergency_slh_ceiling = PROFILE_EMERGENCY_SLH_CEILING` (`35`).
   - `governance_council_cap = PROFILE_GOVERNANCE_COUNCIL_CAP` (`35`).
   - `active_validator_cap = genesis.fastpay_profile_rules_at(height).committee_cap()` → **`7`** before `fastpay_compact_recovery_activation_height`, **`25`** at and after `fastpay_compact_recovery_activation_height`.
   - `fastpay_committee_cap = active_validator_cap` (`7` or `25`), matching the existing invariant `"committee members must be exactly the active validators"` (`crates/node/src/fastpay_committee_prepare.rs:250-252`).
   - `fastpay_input_cap = genesis.fastpay_profile_rules_at(height).input_cap()` (`16` or `64`).
   - `auxiliary_committee_cap`:
     - Before `unified_profile_bounds_v1_activation_height`: `LEGACY_FASTSWAP_COMMITTEE_CAP` (`64`) for historical replay.
     - At and after `unified_profile_bounds_v1_activation_height`: `active_validator_cap` (`7` or `25`, strictly `<= 35`).
   - `compact_vote_max_committee`:
     - Before `compact_vote_v2_activation_height`: `COMPACT_VOTE_SET_MAX_COMMITTEE` (`1024`) in wire decoder, `active_validator_cap` in `ConsensusV2ValidatorSet::for_profile`.
     - At and after `compact_vote_v2_activation_height`: `PROFILE_EMERGENCY_SLH_CEILING as u16` (`35`) in wire decoder and `active_validator_cap` in active roster admission.
   - `max_block_bytes = MAX_PROFILE_BLOCK_BYTES` (`67,108,864 B` = 64 MiB); `max_frame_bytes = MAX_PROFILE_FRAME_BYTES` (`134,217,728 B` = 128 MiB).
2. **Legacy non-root-profile (`genesis.validator_profile.is_none() && genesis.root_account_hash.is_none()`):**
   - Retains `fastpay_committee_cap = 128`, `auxiliary_committee_cap = 64`, `fastpay_input_cap = MAX_OWNED_INPUTS_PER_TRANSFER` (`2,048`), `max_block_bytes = 8 * 1024 * 1024` (local JSON limit), and `max_frame_bytes = MAX_NODE_TRANSPORT_FRAME_BYTES` (`4,194,304 B`).
   - From `unified_profile_bounds_v1_activation_height` (if ever set on a legacy chain), `ConsensusV2ValidatorSet::try_new` enforces `validators.len() <= LEGACY_FASTSWAP_COMMITTEE_CAP` (`64`), closing the unbounded `L11` gap in `crates/ordering_fast/src/consensus_v2.rs:102-120`.

### 3.2 Compile-Time & Genesis Safety Invariants

The following invariants MUST be enforced by `const` assertions in `crates/types/src/validator_profile.rs` and validated in `Genesis::validate()`:

1. `PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH <= PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT <= PROFILE_EMERGENCY_SLH_CEILING` (`7 <= 25 <= 35`).
2. `PROFILE_EMERGENCY_SLH_CEILING` satisfies the worst-case emergency SLH-DSA view-change block bound:
   $$\text{b64\_view\_change\_slh}(N, N) + \text{MAX\_VALIDATOR\_LOOP\_BLOCK\_BYTES} \le \lfloor 0.90 \times \text{MAX\_PROFILE\_BLOCK\_BYTES} \rfloor$$
   Verified at $N = 35$: $54,273,204 + 3,000,000 = 57,273,204\text{ B} \le 60,397,977\text{ B}$ (`85.3%` of 64 MiB; `9,835,660 B` absolute headroom).
3. `PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT` satisfies the worst-case 64-input FastPay compact filing bound with at least `10%` spare headroom:
   $$\text{fastpay\_compact\_reveal\_worst\_case}(q(N_{\text{active}}), 64, 8, 4) \le \lfloor 0.90 \times \text{FASTSWAP\_MAX\_INTENT\_BYTES} \rfloor$$
   Verified at $N_{\text{active}} = 25, q(25) = 17$: $116,078\text{ B} \le 117,964\text{ B}$ (`88.6%` of 128 KiB; `14,994 B` spare).
4. **Why `25` and `35` are BOTH required and non-contradictory:** Raising `PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT` from `25` to `35` while keeping `FASTSWAP_MAX_INTENT_BYTES = 131,072 B` is mathematically impossible: at $N = 35$, minimal quorum is $q(35) = 24$, and 24 `ML-DSA-87` votes alone consume `117,218 B` worst-case, pushing a 64-input compact reveal to **`150,266 B`** (`+19,194 B` over `131,072 B`). Therefore:
   - `25` is the active validator and unified committee ceiling for this protocol version.
   - `35` is the hard emergency SLH-DSA block-size and governance-council ceiling.
   - Any future governance or protocol upgrade raising the active validator cap above `25` (up to `35`) MUST simultaneously raise `FASTSWAP_MAX_INTENT_BYTES` (or decouple FastPay committee size from the consensus set) and pass the `const` invariant above.

### 3.3 Byte-Math Proof Table A — Emergency SLH-DSA & Active ML-DSA-87 View-Change Blocks

From `crates/types/src/compact_vote.rs:82-84` and `crates/ordering_fast/src/consensus_v2.rs:1277`, a worst-case Consensus V2 view-change block carries:
- Up to $n$ distinct prior `Prepare` QCs (`commit.prior_qcs.len() <= n`),
- `1` `TimeoutCertificate`, `1` `Prepare` QC, `1` `Precommit` QC, and `1` `BlockCertificate` → **$(n + 4)$ compact vote sets**,
- `1` `ProposalSignature` (`1` vote: `39,804 B` base64 for SLH-DSA; `6,248 B` base64 for ML-DSA-87),
- `1` transaction batch up to `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3,000,000 B`).

One compact vote set of $v$ votes occupies $L_{\text{raw}}(v, s) = 54 + v \cdot (5 + s)$ raw bytes and $L_{\text{b64}}(v, s) = 4 \cdot \lceil L_{\text{raw}}(v, s) / 3 \rceil$ bytes in `BlockHeader` JSON (`CompactVoteSet::to_base64`, `compact_vote.rs:346-348`).

| Validators $n$ | Quorum $q(n)$ | 1 SLH Set ($q$ votes, b64) | $(n+4)$ SLH Sets ($q$ votes, b64) + Prop | Quorum SLH + 3 MB Batch | vs 64 MiB (`67,108,864 B`) | $(n+4)$ SLH Sets (all-$n$, b64) + Prop | All-$n$ SLH + 3 MB Batch | vs 64 MiB (`67,108,864 B`) | $(n+4)$ ML-DSA-87 Sets (all-$n$, b64) |
| ---: | ---: | ---: | ---: | ---: | :---: | ---: | ---: | :---: | ---: |
| 7 | 5 | 198,720 B | 2,225,724 B | 5,225,724 B | **PASS** (+61.88 MB) | 3,099,784 B | 6,099,784 B | **PASS** (+61.01 MB) | 482,592 B |
| **25** | **17** | **675,472 B** | **19,628,492 B** | **22,628,492 B** | **PASS** (+44.48 MB) | **28,845,736 B** | **31,845,736 B** | **PASS** (+35.26 MB) | **4,485,936 B** |
| **35** | **24** | **953,576 B** | **37,229,268 B** | **40,229,268 B** | **PASS** (+26.88 MB) | **54,273,204 B** | **57,273,204 B** | **PASS** (+9.84 MB) | **8,439,296 B** |
| 38 | 26 | 1,033,036 B | 43,427,316 B | 46,427,316 B | PASS (+20.68 MB) | 63,450,900 B | 66,450,900 B | MARGINAL (+0.66 MB) | 9,854,264 B |
| **39** | **27** | 1,072,764 B | 46,168,656 B | 49,168,656 B | PASS (+17.94 MB) | 66,668,992 B | **69,668,992 B** | **OVERFLOW (-2.56 MB)** | 10,351,704 B |
| **40** | **27** | 1,072,764 B | 47,241,420 B | 50,241,420 B | PASS (+16.87 MB) | **69,966,716 B** | **72,966,716 B** | **OVERFLOW (-5.86 MB)** | 10,861,516 B |
| 46 | 31 | 1,231,684 B | 61,624,004 B | 64,624,004 B | MARGINAL (+2.48 MB) | 91,421,004 B | 94,421,004 B | OVERFLOW (-27.31 MB) | 14,193,656 B |
| **47** | **32** | **1,271,412 B** | **64,881,816 B** | **67,881,816 B** | **OVERFLOW (-0.77 MB)** | **95,274,756 B** | **98,274,756 B** | **OVERFLOW (-31.17 MB)** | **14,813,792 B** |
| **48** | **33** | 1,311,140 B | **68,219,084 B** | **71,219,084 B** | **OVERFLOW (-4.11 MB)** | 99,207,964 B | 102,207,964 B | OVERFLOW (-35.10 MB) | 15,446,304 B |
| 64 | 43 | 1,708,436 B | 116,213,452 B | 119,213,452 B | OVERFLOW (-52.10 MB) | 172,946,940 B | 175,946,940 B | OVERFLOW (-108.84 MB) | 26,889,096 B |

**Proof takeaways:**
- At **$n = 47$**, even quorum-trimmed SLH-DSA vote sets plus a single 3 MB batch (`67,881,816 B`) overflow `MAX_PROFILE_BLOCK_BYTES` (`67,108,864 B`); at **$n = 48$**, quorum-trimmed SLH-DSA vote sets alone (`68,219,084 B`) overflow an empty block; at **$n = 64$**, all-$n$ SLH-DSA vote sets (`172.95 MB`) exceed even `MAX_PROFILE_FRAME_BYTES` (`134.22 MB`).
- At **$n = 35$** (`PROFILE_EMERGENCY_SLH_CEILING`), both quorum-trimmed (`40.23 MB`, `40.1%` spare) and all-$n$ (`57.27 MB`, `14.7%` spare) view-change blocks fit strictly inside `64 MiB`, with two full blocks (`114.55 MB`) fitting inside `MAX_PROFILE_FRAME_BYTES` (`134.22 MB`) with `19.67 MB` spare.
- Replacing hardcoded `35` in `validator_profile.rs:115, 163`, enforcing `active_validator_cap` in `ConsensusV2ValidatorSet::for_profile` (`consensus_v2.rs:85-100`), and capping `FastSwapCommitteeDomainV1::validate` (`fastswap_types.rs:251-266`) and `EthereumCheckpointCertificateV1::validate_canonical_order` (`ethereum_bridge_types.rs:176-201`) to `limits.auxiliary_committee_cap` closes every committee-size bypass simultaneously.

---

## 4. Decision D2 — Deterministic FastPay Quorum Trim Rule

### 4.1 Exact BFT Quorum Formula (No `ceil(2n/3)` Off-By-One)

Across `crates/ordering_fast/src/lib.rs:345`, `crates/types/src/fastpay_recovery_types.rs:326-328`, `crates/types/src/fastswap_types.rs:259`, and `crates/types/src/compact_vote.rs:445`, Post Fiat defines minimal BFT quorum for $n \ge 1$ validators as strictly greater than $2n/3$:

$$q(n) = \left\lfloor \frac{2n}{3} \right\rfloor + 1 = n - \left\lfloor \frac{n - 1}{3} \right\rfloor$$

Implementations MUST NOT use $\lceil 2n/3 \rceil$: whenever $3 \mid n$ (e.g., $n = 6 \Rightarrow \lceil 12/3 \rceil = 4 \ne 5$; $n = 24 \Rightarrow \lceil 48/3 \rceil = 16 \ne 17$), $\lceil 2n/3 \rceil$ undercounts by 1 vote, causing valid certificates to be rejected as below quorum. For the active root-profile caps:
- $n = 7 \Rightarrow q(7) = 5$
- $n = 25 \Rightarrow q(25) = 17$
- $n = 35 \Rightarrow q(35) = 24$

### 4.2 Normative Deterministic Quorum-Trim Algorithm

Every FastPay recovery producer—`crates/rpc_sdk/src/fastpay_filing.rs`, `crates/rpc_sdk/src/bin/root_account.rs`, `crates/wallet_wasm/src/lib.rs`, `wallet-web/src/lib/tx-builder.js`, and `wallet-extension/lib/reviewed-signing.js`—MUST apply the following deterministic quorum-trim procedure before encoding or computing the filing transaction ID (`FastLanePrimaryTransactionV1::tx_id`):

1. **Validate committee & domain:** Verify `committee.validate()`, confirm `committee.validators` is strictly ascending by `validator_id` (UTF-8 byte order), and confirm `certificate.domain == committee.certificate_domain()` and `committee_epoch` matches.
2. **Normalize signature spelling:** Convert every candidate `signature_hex` to lowercase ASCII (`make_ascii_lowercase()`), matching `fastpay_filing.rs:53-55`, so valid uppercase hex responses from RPC peers participate cleanly and encode in `HEX_EXPECTED` compact form (`fastpay_compact_filing.rs:143-152`) instead of bloating into `HEX_TEXT`.
3. **Canonical total sort:** Sort all collected witness candidates `(validator_id, signature_hex)` ascending by `(validator_id.as_bytes(), signature_hex.as_bytes())` (`fastpay_filing.rs:20`).
4. **Verify-before-dedup selection (anti-poisoning invariant):** Iterate through the sorted candidates maintaining `selected: Vec<W>`:
   - If `selected.last().is_some_and(|prev| prev.validator_id == candidate.validator_id)`, skip (we already hold a **verified** witness for this validator).
   - Binary-search `committee.validators` for `candidate.validator_id`; if absent, skip.
   - Verify the full witness binding (for reveals: exact scheme signature over `owned_transfer_v3_signing_bytes` / `owned_unwrap_v3_signing_bytes` with `OWNED_TRANSFER_CONTEXT_V3` / `OWNED_UNWRAP_CONTEXT_V3`; for cancellations: `domain`, `committee_epoch`, `lock_id`, `inputs`, `validate_shape()`, and `verify_fastpay_cancel_attestation_v1`).
   - Only if verification succeeds, push `candidate` into `selected`.
   - Stop immediately when `selected.len() == committee.quorum` ($= q(n)$).
   - **Critical security property:** Deduplicating *before* signature verification is forbidden. Because `selected` records only verified witnesses, a Byzantine relay that injects a lexicographically smaller forged signature `"0000..."` for an honest validator cannot shadow that validator's real signature.
5. **Failure on under-quorum:** If the loop terminates with `selected.len() < committee.quorum`, return a deterministic error (`"only {found} valid distinct responses for quorum {quorum}"`) and do not submit.

### 4.3 Protocol, Codec & Client Enforcement Closure

At `c845b0632`, `select_quorum` is optional for callers that build `FastLanePrimaryTransactionV1` directly or call `compacted()` (`fastswap_types.rs:1219`), and `wallet-web/src/lib/tx-builder.js:527` only trims when `rootProfile` is true. This spec closes all three gaps:

1. **Client/SDK/WASM universality:**
   - Extend `build_fastpay_recovery_filing_in_form` (`crates/rpc_sdk/src/fastpay_filing.rs:85`) so it supports both `ACTIVE` (`ML-DSA-87`, root profile) and `ML-DSA-65` (legacy profile) committees, removing the `committee.scheme()? != ACTIVE` rejection on legacy chains when `compact = false`.
   - Update `wallet-web/src/lib/tx-builder.js:526-541` and `wallet-extension/lib/reviewed-signing.js` to route **all** FastPay recovery reveals and cancel decisions (root-profile and legacy) through `wallet_build_fastpay_recovery_filing` so no client ever emits an untrimmed witness vector.
   - Add a `build_fastpay_recovery_reveal_request` / `build_fastpay_recovery_decision_request` helper in `crates/rpc_sdk/src/protocol_requests.rs` that invokes `build_fastpay_recovery_filing_in_form` before JSON-RPC wrapping.
2. **Height-gated protocol & compact codec exact-quorum bound (from `unified_profile_bounds_v1_activation_height`):**
   - In `crates/types/src/fastpay_compact_filing.rs:38`, tighten `MAX_ITEMS` for Tag 9 reveals and Tag 10 cancel attestations from `FASTPAY_COMPACT_COMMITTEE_CAP` (`25`) to `FASTPAY_COMPACT_QUORUM_CAP = expected_quorum(FASTPAY_COMPACT_COMMITTEE_CAP)` (`17`) at the codec boundary (while preserving `25` when decoding historical blocks `< unified_profile_bounds_v1_activation_height`).
   - In `crates/execution/src/fastlane_primary.rs` and `crates/node/src/mempool_proposals.rs`, at heights $\ge$ `unified_profile_bounds_v1_activation_height`, reject any compact Tag 9 reveal whose `votes.len() != committee.quorum` and any compact Tag 10 cancel decision whose `cancel_attestations.len()` is neither `0` (witness-free confirmation of an already-revealed order) nor `committee.quorum`, with error code `fastpay_filing_untrimmed_witnesses`.
   - **Canonical ID determinism:** Because two different valid $q(n)$-subsets have different `tx_id` hashes (`fastpay_compact_filing.rs:6-7`), deterministic first-$q(n)$ sorted selection ensures honest concurrent submitters who observe the same set of validator responses produce byte-identical compact filings and identical `tx_id`s, preventing duplicate mempool churn.

### 4.4 Byte-Math Proof Table B — FastPay Compact Filing (Tag 9 & Tag 10) vs `131,072 B`

Exact byte accounting from `crates/types/src/fastpay_compact_filing.rs:115-315` for a ceiling-sized root-profile `ML-DSA-87` Transfer order (`K = 64` inputs, `O = 8` outputs, `M = 4` memos, `FASTSWAP_MAX_INTENT_BYTES = 131,072 B`):

- **Fixed & order body (worst-case max-width fields: `chain_id = 64 B` [`core_chain.rs:814`], `asset = 64 B`, `memos = 512 B` [`core_chain.rs:312`], `validator_id = 255 B` [`validator_profile.rs:6`], computed `lock_id` flag `0`):**
  - `MAGIC (17) + tag (1) + kind (1)` = `19 B`
  - `domain`: `1 + (4 + 64) + 49 + 4 + 49` = `171 B`
  - `recovery`: `9 + 1 + 8 + 1 + 24` = `43 B`
  - `inputs (64)`: `2 + 64 × (1 + 48 + 8)` = `3,650 B`
  - `outputs (8)`: `2 + 8 × (1 + 2,592 + 8 + 4 + 64)` = `21,354 B`
  - `fee (8) + nonce (8)` = `16 B`
  - `memos (4)`: `2 + 4 × 15 + 512` = `574 B`
  - `owner_pubkey (1 + 2,592) + owner_signature (1 + 4,627)` = `7,221 B`
  - **Order subtotal (worst-case):** **`33,048 B`** (typical with `chain_id = 32 B`, `asset = 3 B`, `memos = 256 B`: **`32,272 B`**).
- **Per-vote record (`fastpay_compact_filing.rs:268-278`):** `1 + id_len + 1 + 4,627 = 4,629 + id_len` (`4,884 B` worst-case at `id_len = 255`; `4,641 B` typical at `id_len = 12`).
- **Tag 10 Cancel Decision delta (`fastpay_compact_filing.rs:279-314, 400`):** adds `submitted_at_height (8) + shared_header_flags (2) + V × compact_flag (1)` = `10 + V` bytes over Tag 9.

| Witness Count $V$ | Scenario | Tag 9 Typical (`id=12`) | Tag 9 Worst-Case (`id=255`) | Tag 10 Worst-Case (`id=255`) | Base64 JSON (Tag 9 Worst) | Headroom vs `131,072 B` (Worst) | Verdict |
| ---: | :--- | ---: | ---: | ---: | ---: | ---: | :---: |
| 5 | Launch quorum $q(7)$ | 55,479 B | 57,470 B | 57,485 B | 76,628 B | +73,602 B (+56.2%) | **FITS** |
| 7 | Launch full $n=7$ | 64,761 B | 67,238 B | 67,255 B | 89,652 B | +63,834 B (+48.7%) | **FITS** |
| **17** | **Compact quorum $q(25)$ (Normative)** | **111,171 B** | **116,078 B** | **116,105 B** | **154,772 B** | **+14,994 B (+11.4%)** | **FITS (>10% margin)** |
| 20 | Untrimmed partial | 125,094 B | 130,730 B | 130,760 B | 174,308 B | +342 B (+0.3%) | MARGINAL |
| **21** | **Untrimmed partial** | 129,735 B | **135,614 B** | **135,645 B** | 180,820 B | **-4,542 B** | **OVERFLOW (worst)** |
| **22** | **Untrimmed partial** | **134,376 B** | **140,498 B** | **140,530 B** | 187,332 B | **-9,426 B** | **OVERFLOW (all)** |
| **24** | **Quorum of $n=35$ ($q(35)$)** | **143,658 B** | **150,266 B** | **150,300 B** | 200,356 B | **-19,194 B** | **OVERFLOW (all)** |
| **25** | **Untrimmed full $n=25$** | **148,299 B** | **155,150 B** | **155,185 B** | 206,868 B | **-24,078 B** | **OVERFLOW (all)** |

At $V = 17$, the base64-encoded JSON body (`154,772 B` + ~200 B wrapper = `~155 KiB`) also fits cleanly inside `MAX_RPC_FASTLANE_PRIMARY_JSON_BYTES` (`262,144 B`, `protocol_requests.rs:231`) with `107 KiB` (`40.9%`) spare and inside `FASTPAY_RPC_JSON_FRAME_LIMIT` (`528,384 B`, `protocol_requests.rs:244`) with `373 KiB` (`70.7%`) spare.

---

## 5. Decision D3 — Bounded Ethereum Bridge Proof Envelope & Network Frame Enforcement

### 5.1 Root Cause of the Bridge RPC & Block-Loop Size Inversion

At `c845b0632`, `EthereumExternalEventProofV1` (`crates/types/src/ethereum_bridge_types.rs:239-243`) is embedded inside `PftlUniswapDestinationConsumeOperation`, `PftlUniswapRefundSourceOperation`, `PftlUniswapReturnImportOperation` (`crates/types/src/transactions_mempool_receipts.rs:3724, 3775, 3827`), and `ExternalLaneReleaseOperationV1` (`:3967`), all submitted via `SignedAssetTransaction` JSON (`mempool_submit_signed_asset_transaction`, `asset_fee_quote`). Four separate flaws combine:

1. **Duplicated unbounded proof constants:** `ETHEREUM_RECEIPT_PROOF_MAX_NODES = 64`, `ETHEREUM_RECEIPT_PROOF_MAX_NODE_BYTES = 64 KiB`, and `ETHEREUM_RECEIPT_PROOF_MAX_RECEIPT_BYTES = 1 MiB` are duplicated as private constants in `crates/bridge/src/ethereum_receipt.rs:4-6`, with **no aggregate node-bytes cap**.
2. **Arbitrary `16 KiB` checkpoint signature bound & 64-vote cap:** `EthereumCheckpointCertificateV1::validate_canonical_order` (`ethereum_bridge_types.rs:178, 194`) allows up to `64` votes of `16,384 B` each (`1,064,896 B`), even though `ML-DSA-87` is `4,627 B` and `ML-DSA-65` is `3,309 B`.
3. **4× `Vec<u8>` JSON decimal-array expansion:** `receipt_rlp: Vec<u8>`, `proof_nodes_rlp: Vec<Vec<u8>>`, and `signature: Vec<u8>` serialize via default `serde_json` as `[0,255,...]`, expanding raw bytes by **3.57× average / 4.00× worst-case**. The legal raw worst-case (`6,308,288 B`) explodes to **`25,233,152 B` JSON**—3.01× `MAX_RPC_REQUEST_BYTES` (`8 MiB`), 6.02× `MAX_PROFILE_COMMITTEE_FRAME_BYTES` (`4 MiB`), and 8.41× `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3,000,000 B`).
4. **Mempool-vs-proposer cap inversion:** Even a smaller `3.5 MiB` JSON proof passes `rpc-serve` (`8 MiB`), `rpc-http-edge` (`4 MiB` on profile, `rpc_http_edge.rs:373`), and `check_asset_json_size` (`4 MiB` on profile, `lifecycle_queries.rs:3331`), entering mempool where it can **never be proposed** because `MAX_VALIDATOR_LOOP_BLOCK_BYTES` is `3,000,000 B` (`crates/node/src/lib.rs:326`).

### 5.2 Normative Monotonic Nesting Invariant & V2 Wire Envelope

Every layer of the bridge proof pipeline MUST satisfy the strict monotonic inequality:

$$\text{Raw Proof+Cert} \le 1{,}310{,}720\text{ B} < \text{V2 Base64 Tx JSON} \le 1{,}820{,}000\text{ B} < \text{MAX\_VALIDATOR\_LOOP\_BLOCK\_BYTES}\ (3{,}000{,}000\text{ B}) < \text{MAX\_PROFILE\_COMMITTEE\_FRAME\_BYTES}\ (4{,}194{,}304\text{ B}) < \text{MAX\_RPC\_REQUEST\_BYTES}\ (8{,}388{,}608\text{ B})$$

#### Normative V2 Bounds (`crates/types/src/ethereum_bridge_types.rs`, single source of truth imported by `crates/bridge/src/ethereum_receipt.rs`)

1. **Remove private duplicate constants** `MAX_PROOF_NODES`, `MAX_NODE_BYTES`, and `MAX_RECEIPT_BYTES` from `crates/bridge/src/ethereum_receipt.rs:4-6`; import all bounds exclusively from `postfiat_types`.
2. **Tighten MPT & receipt bounds (height-gated at `bridge_proof_bounds_v1_activation_height`):**
   - `ETHEREUM_RECEIPT_PROOF_MAX_RECEIPT_BYTES_V2: usize = 512 * 1024` (`524,288 B` = 512 KiB). Ethereum bridge Lock/Consume/ReturnBurn receipts are 1–8 KiB; 512 KiB provides >64× headroom for complex router logs while cutting the 1 MiB cap in half.
   - `ETHEREUM_RECEIPT_PROOF_MAX_NODES_V2: usize = 24`. In Ethereum's Receipts MPT, keys are RLP-encoded `u64` transaction indices (at most 9 bytes = 18 nibbles), so any valid path has at most 19 nodes; 24 provides 5 nodes of structural headroom while cutting the 64-node budget by 62.5%.
   - `ETHEREUM_RECEIPT_PROOF_MAX_INTERNAL_NODE_BYTES_V2: usize = 2_048`. Every non-terminal Ethereum MPT branch node has 17 slots of at most 32-byte keccak hashes (`<= 564 B` RLP) and every extension node is `<= 68 B`; 2,048 B covers every non-terminal node with >3.6× margin.
   - `ETHEREUM_RECEIPT_PROOF_MAX_TOTAL_NODE_BYTES_V2: usize = 576 * 1024` (`589,824 B`). Accommodates 1 terminal leaf/branch carrying a full `524,288 B` receipt plus up to 23 internal nodes (`<= 47,104 B`) plus RLP framing.
   - `ETHEREUM_EXTERNAL_EVENT_PROOF_MAX_RAW_BYTES_V2: usize = 1_280 * 1024` (`1,310,720 B` = 1.25 MiB). Hard aggregate cap on `receipt_rlp.len() + sum(node.len()) + sum(vote.validator_id.len() + vote.signature.len()) + checkpoint_fixed_bytes`.
3. **Checkpoint certificate bounds & deterministic quorum trim:**
   - Replace the hardcoded `FASTSWAP_MAX_VALIDATORS` check in `EthereumCheckpointCertificateV1::validate_canonical_order` (`ethereum_bridge_types.rs:178`) with `limits.auxiliary_committee_cap` (`25` on compact root profile, `7` pre-compact, `64` on legacy non-profile).
   - Replace the `vote.signature.len() > 16 * 1024` ceiling (`ethereum_bridge_types.rs:194`) with an exact signature-width check against `committee.domain.signature_scheme()?.signature_len()` (`4,627 B` for `ML-DSA-87`, `3,309 B` for `ML-DSA-65`) during verification and `<= ACTIVE.signature_len()` (`4,627 B`) in `validate_bounds_v2()`.
   - Checkpoint certificate builders (`crates/node/src/ethereum_checkpoint_signing.rs`) MUST trim collected checkpoint votes to exact minimal BFT quorum $q(n)$ using the identical verify-before-dedup ascending `(validator_id, signature)` rule of Section 4.2. From `bridge_proof_bounds_v1_activation_height`, `verify_ethereum_checkpoint_certificate` enforces `certificate.votes.len() == usize::from(committee.domain.quorum)`.
4. **Canonical Base64 Wire Encoding (`EthereumExternalEventProofV2`):**
   - Introduce `EthereumExternalEventProofV2` (and `EthereumReceiptProofV2`, `EthereumCheckpointVoteV2`) using the same strict padded-base64 serde codec as `fastpay_compact_filing::base64_bytes` (`fastpay_compact_filing.rs:819-852`: standard padded base64, canonical round-trip check, pre-decode length check before allocating).
   - Commitment domain separation: `EthereumExternalEventProofV2::commitment()` hashes the identical canonical binary payload as V1 under domain `"postfiat.ethereum.external-event-proof.v2"`, while historical V1 proofs `< bridge_proof_bounds_v1_activation_height` continue hashing under `"postfiat.ethereum.external-event-proof.v1"`.
   - From `bridge_proof_bounds_v1_activation_height`, mempool admission and block execution accept only `EthereumExternalEventProofV2` (rejecting legacy `Vec<u8>` V1 JSON proofs with `ethereum_proof_v1_retired`), while historical replay `< bridge_proof_bounds_v1_activation_height` continues verifying V1.
5. **Cross-layer RPC & mempool limit alignment:**
   - Introduce `MAX_BRIDGE_PROOF_TX_JSON_BYTES: usize = 2_097_152` (`2 MiB`) in `crates/rpc_sdk/src/protocol_requests.rs` and `crates/node/src/lifecycle_queries.rs`.
   - For `SignedAssetTransaction` / `AssetTransactionOperation` carrying `EthereumExternalEventProofV2`, enforce `<= MAX_BRIDGE_PROOF_TX_JSON_BYTES` (`2 MiB`) uniformly in `protocol_requests.rs`, `rpc_http_edge.rs`, `rpc_cli.rs`, and `lifecycle_queries.rs:check_asset_json_size` (on both profile and non-profile chains once activated), eliminating the `4 MiB` mempool vs `3 MB` block-loop inversion.

### 5.3 Byte-Math Proof Table C — Bridge Proof Envelope Across Every Wire & Block Gate

| Configuration | Receipt Max | Proof Nodes Max | Checkpoint Votes Raw | Total Raw Bytes | Wire JSON Size (`+64 KiB` Tx & Sig Wrapper) | Headroom vs `3,000,000 B` Loop Cap | Headroom vs `4 MiB` Edge / Mempool | Headroom vs `8 MiB` `MAX_RPC_REQUEST_BYTES` |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Baseline V1 worst-case (`Vec<u8>` 4×)** | 1,048,576 B | 4,194,304 B | 1,064,896 B (64×16K) | 6,308,288 B | **25,298,688 B** | **-22,298,688 B (FAIL)** | **-21,104,384 B (FAIL)** | **-16,910,080 B (FAIL)** |
| **Baseline V1 ML-DSA-87 $q=17$ (`Vec<u8>` 4×)** | 1,048,576 B | 4,194,304 B | 82,994 B | 5,326,386 B | **21,371,080 B** | **-18,371,080 B (FAIL)** | **-17,176,776 B (FAIL)** | **-12,982,472 B (FAIL)** |
| **Hardened V2 — Root $n=25, q=17$ (ML-DSA-87)** | **524,288 B** | **589,824 B** | **82,994 B** | **1,197,618 B** | **1,662,360 B** | **+1,337,640 B (44.6%)** | **+2,531,944 B (60.4%)** | **+6,726,248 B (80.2%)** |
| Hardened V2 — Root $n=25$, all-25 (ML-DSA-87) | 524,288 B | 589,824 B | 122,050 B | 1,236,674 B | 1,714,436 B | +1,285,564 B (42.9%) | +2,479,868 B (59.1%) | +6,674,172 B (79.6%) |
| Hardened V2 — Ceiling $n=35, q=24$ (ML-DSA-87) | 524,288 B | 589,824 B | 117,168 B | 1,231,792 B | 1,707,928 B | +1,292,072 B (43.1%) | +2,486,376 B (59.3%) | +6,680,680 B (79.6%) |
| Hardened V2 — Legacy $n=64, q=43$ (ML-DSA-65) | 524,288 B | 589,824 B | 153,252 B | 1,267,876 B | 1,756,040 B | +1,243,960 B (41.5%) | +2,438,264 B (58.1%) | +6,632,568 B (79.1%) |

Even if a pre-retirement V1 JSON relay transmits a proof bounded by `ETHEREUM_EXTERNAL_EVENT_PROOF_MAX_RAW_BYTES_V2` (`1,310,720 B`) in `Vec<u8>` array form (4.0× worst case = `5,308,416 B`), it stays strictly below `MAX_RPC_REQUEST_BYTES` (`8,388,608 B`) by `3,080,192 B`.

### 5.4 Network Frame Length Enforcement (`crates/network/src/lib.rs`)

At `c845b0632`, `crates/network/Cargo.toml` depends only on `postfiat-crypto-provider`, `serde`, and `serde_json`, and `crates/network/src/lib.rs:215-284` hashes arbitrary-length payloads without checking `MAX_PROFILE_FRAME_BYTES` (`134,217,728 B`) or `MAX_NODE_TRANSPORT_FRAME_BYTES` (`4,194,304 B`).

#### Normative Changes to `crates/network/src/lib.rs`

1. Add `postfiat-types = { path = "../types" }` to `crates/network/Cargo.toml` (no cycle: `crates/types` does not depend on `crates/network`), and re-export:
   - `pub const MAX_PROFILE_FRAME_BYTES: usize = postfiat_types::validator_profile::MAX_PROFILE_FRAME_BYTES;` (`134,217,728 B`, 128 MiB).
   - `pub const MAX_LEGACY_FRAME_BYTES: usize = 4 * 1024 * 1024;` (`4,194,304 B`, 4 MiB, matching `postfiat_node::MAX_NODE_TRANSPORT_FRAME_BYTES` at `crates/node/src/lib.rs:327`).
2. Add bounded framing entry points and harden existing functions:
   - `pub fn frame_message_with_limit(domain: &NetworkDomain, from: impl Into<String>, to: Option<String>, topic: impl Into<String>, payload: &[u8], max_frame_bytes: usize) -> Result<FramedMessage, NetworkError>`:
     - Rejects `max_frame_bytes == 0 || max_frame_bytes > MAX_PROFILE_FRAME_BYTES` (`"invalid network frame limit"`).
     - Rejects `payload.len() > max_frame_bytes` **before** calling `network_payload_hash` or allocating `preimage` (`"network payload of {len} bytes exceeds frame limit of {max_frame_bytes} bytes"`).
     - Rejects `from.is_empty() || from.len() > MAX_VALIDATOR_ID_BYTES`, `to.as_ref().is_some_and(|t| t.is_empty() || t.len() > MAX_VALIDATOR_ID_BYTES)`, and `topic.is_empty() || topic.len() > 255`.
   - `pub fn frame_message(...)` delegates to `frame_message_with_limit(..., MAX_PROFILE_FRAME_BYTES)` so no existing caller can allocate >128 MiB.
   - `pub fn verify_message_payload_with_limit(domain: &NetworkDomain, message: &FramedMessage, payload: &[u8], max_frame_bytes: usize) -> bool`:
     - Immediately returns `false` (zero allocations) if `max_frame_bytes == 0 || max_frame_bytes > MAX_PROFILE_FRAME_BYTES`, or `payload.len() > max_frame_bytes`, or `message.payload_len != payload.len() as u64`, or `message.payload_len > max_frame_bytes as u64`.
     - Only then computes `network_payload_hash` and compares `payload_hash` and `message_id`.
   - `pub fn verify_message_payload(...)` delegates to `verify_message_payload_with_limit(..., MAX_PROFILE_FRAME_BYTES)`.
   - Transport callers in `crates/node/src/transport_protocol.rs` pass `transport_frame_limit_for_profile(profile) as usize` (`128 MiB` on profile chains, `4 MiB` on legacy chains) to `frame_message_with_limit` and `verify_message_payload_with_limit`, uniting TCP line limits (`transport_protocol.rs:1156-1162, 1301-1347`) with `FramedMessage` envelope validation.

---

## 6. Decision D4 — Compact Vote Codec Versioned Width Extensibility (`CompactVoteSet` v2)

### 6.1 Problem Statement (`crates/types/src/compact_vote.rs`)

`CompactVoteSet` v1 (`COMPACT_VOTE_SET_VERSION = 0x01`, `compact_vote.rs:15`) hardcodes:
- A 54-byte header (`version:1 | kind:1 | committee_root:48 | committee_size:2 | vote_count:2`),
- A 5-byte per-vote prefix (`signer_position:2 | scheme_tag:1 | sig_len:2`),
- Static validation `length == scheme.signature_len()` against the compiled global enum (`:225-232, 315-322`),
- Unprofiled `committee_size <= 1024` (`:22, 280`) with `Vec::with_capacity(usize::from(count))` (`:293`) before checking remaining buffer bytes.

If a future cryptographic upgrade introduces a >65,535 B signature scheme (e.g., composite hybrid or stateless hash-based parameter sets exceeding `u16::MAX`), or updates allowed schemes/widths, V1 cannot express >64 KiB lengths and cannot version its width table without breaking historical replay or introducing cross-height acceptance ambiguity.

### 6.2 Normative V1 Freeze & V2 Wire Layout

1. **Immutable V1 Freeze (`0x01`):**
   - `COMPACT_VOTE_SET_VERSION_V1 = 0x01` is frozen permanently with its exact 4-entry width table:
     `{ 0x01 (MlDsa65): 3_309, 0x02 (MlDsa87): 4_627, 0x03 (SlhDsaSha2_256s): 29_792, 0x04 (SlhDsaShake256s): 29_792 }`, `u16be` length field, and `max_committee = 1024`.
   - No scheme tag or width in V1 may ever be added, removed, or modified. All blocks at `height < compact_vote_v2_activation_height` continue encoding/decoding V1 byte-for-byte.
2. **Version 2 Wire Format (`COMPACT_VOTE_SET_VERSION_V2 = 0x02`):**
   - **Header (`55 bytes`, +1 byte over V1):**
     - Byte `0`: `version = 0x02` (`u8`)
     - Byte `1`: `codec_profile_id` (`u8`)
     - Byte `2`: `kind` (`CompactVoteSetKind::tag()`, `0x01..=0x05`)
     - Bytes `3..51`: `committee_root` (`[u8; 48]`)
     - Bytes `51..53`: `committee_size` (`u16be`)
     - Bytes `53..55`: `vote_count` (`u16be`)
   - **Immutable `codec_profile_id` Registry:**

| `codec_profile_id` | Name | `sig_len` Wire Width | Per-Vote Overhead | Max Sig Bytes | Allowed Scheme Width Table (Immutable per Profile ID) |
| :---: | :--- | :---: | ---: | ---: | :--- |
| `0x01` | `STD_U16` | `u16be` (2 B) | `5 B` (`pos:2 \| tag:1 \| len:2`) | `29,792 B` | `{ 0x01: 3_309, 0x02: 4_627, 0x03: 29_792, 0x04: 29_792 }` |
| `0x02` | `EXT_U32` | `u32be` (4 B) | `7 B` (`pos:2 \| tag:1 \| len:4`) | `262,144 B` | Inherits `0x01..=0x04` plus any future height-gated tags `0x05..=0x7F` registered via new protocol activation; old tags remain immutable |

   - **No mutation rule:** A future signature scheme MUST receive a fresh `scheme_tag` (`>= 0x05`) and—if it alters the allowed set—a new height-gated activation entry in `CompactVoteDecodePolicy`. An existing `(codec_profile_id, scheme_tag) -> exact_len` mapping is immutable forever.
   - **Non-malleability rule for `STD_U16` vs `EXT_U32`:** For schemes in `0x01..=0x04` (`ML-DSA-65`, `ML-DSA-87`, `SLH-DSA-256s`), V2 writers MUST emit `codec_profile_id = 0x01` (`STD_U16`) and decoders MUST reject `codec_profile_id = 0x02` when all votes use tags `0x01..=0x04` (`CompactVoteSetError::NonCanonicalProfile`). Thus every vote set has **exactly one** canonical encoding and one `append_id_field` digest (`compact_vote.rs:452-458`).

### 6.3 Height-Gated `CompactVoteDecodePolicy` & Pre-Allocation Hardening

```rust
// crates/types/src/compact_vote.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactVoteDecodePolicy {
    pub expected_version: u8,          // 0x01 pre-activation; 0x02 from compact_vote_v2_activation_height
    pub max_committee: u16,            // 1024 (V1 replay) or 35 (V2 root profile) / 64 (V2 legacy)
    pub allow_ext_u32_profile: bool,   // false until an extended scheme tag >= 0x05 is activated
}
```

`CompactVoteSet::decode_with_policy(bytes: &[u8], policy: CompactVoteDecodePolicy)` enforces:
1. **Exact version match:** `bytes[0] != policy.expected_version` fails immediately with `UnsupportedVersion(bytes[0])`. At `height >= compact_vote_v2_activation_height`, V1 (`0x01`) is refused so an attacker cannot malleate `certificate_id` by re-encoding a V2 vote set as V1.
2. **Profile committee cap:** `committee_size == 0 || committee_size > policy.max_committee` fails before any vote loop.
3. **Pre-allocation lower-bound check:** Compute `min_record_bytes = record_overhead + min_sig_len_for_profile` (`5 + 3_309 = 3_314 B` for `STD_U16`) and verify `usize::from(count).checked_mul(min_record_bytes).is_some_and(|min| remaining >= min)` **before** calling `Vec::with_capacity(usize::from(count))`. An attacker sending a 55-byte header claiming `count = 35` (or `1024`) triggers zero heap allocation.
4. **Scheme-table lookup:** Look up `expected_len` from `(version, codec_profile_id, scheme_tag)`—never from a mutable global table—and reject mismatched lengths or trailing bytes (`!rest.is_empty()`).

### 6.4 Byte-Math Proof Table D — Compact Vote Set V1 vs V2 Overhead

| Vote Set | V1 Raw (`0x01`) | V1 Base64 | V2 `STD_U16` (`0x02/0x01`) Raw | V2 `STD_U16` Delta | V2 `EXT_U32` (`0x02/0x02`) Raw | V2 `EXT_U32` Delta |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| `ML-DSA-87`, $n=25, q=17$ | 78,798 B | 105,064 B | 78,799 B | **+1 B** | 78,833 B | +35 B |
| `ML-DSA-87`, $n=35, q=24$ | 111,222 B | 148,296 B | 111,223 B | **+1 B** | 111,271 B | +49 B |
| `SLH-DSA-256s`, $n=25, q=17$ | 506,603 B | 675,472 B | 506,604 B | **+1 B** | 506,638 B | +35 B |
| `SLH-DSA-256s`, $n=35, q=24$ | 715,182 B | 953,576 B | 715,183 B | **+1 B** | 715,231 B | +49 B |
| `SLH-DSA-256s`, $n=35$, all-35 | 1,042,949 B | 1,390,600 B | 1,042,950 B | **+1 B** | 1,043,020 B | +71 B |

For all currently deployed schemes (`ML-DSA-65`, `ML-DSA-87`, `SLH-DSA-SHA2-256s`), V2 `STD_U16` adds exactly **1 byte** per vote set (+39 B total across a worst-case 35-validator view-change block = `0.00006%` of 64 MiB).

---

## 7. Height-Gated Activation, Historical Replay & Rollout Sequencing

### 7.1 New Optional `Genesis` Fields (`crates/types/src/core_chain.rs`)

Add three optional `u64` fields to `Genesis` (all `#[serde(default, skip_serializing_if = "Option::is_none")]`, following the exact convention of `fastpay_compact_recovery_activation_height` at `core_chain.rs:427-428`):

1. `unified_profile_bounds_v1_activation_height: Option<u64>`
   - Validation in `Genesis::validate()`: must not be `Some(0)`. On a root-key profile chain where `fastpay_compact_recovery_activation_height` is `Some(a)`, must satisfy `height >= a` (or if `Some(1)` on a new chain, `fastpay_compact_recovery_activation_height == Some(1)`).
   - Activates: unified `ValidatorProfileLimits` auxiliary committee cap (`25` on compact root profile, `7` pre-compact), `ConsensusV2ValidatorSet` upper cap (`25` active / `35` emergency ceiling on root profile; `64` on legacy), and exact-quorum `q(n)` enforcement on Tag 9/10 compact FastPay filings.
2. `bridge_proof_bounds_v1_activation_height: Option<u64>`
   - Validation in `Genesis::validate()`: must not be `Some(0)`.
   - Activates: `EthereumExternalEventProofV2` (base64 wire encoding, `512 KiB` receipt, `24` nodes, `2 KiB` internal node, `576 KiB` total nodes, `1,280 KiB` total raw, exact scheme signature width, exact-quorum $q(n)$ checkpoint certificate, `2 MiB` JSON tx limit), retiring V1 `Vec<u8>` proofs at heights $\ge$ activation.
3. `compact_vote_v2_activation_height: Option<u64>`
   - Validation in `Genesis::validate()`: must not be `Some(0)`; requires `compact_vote_activation_height.is_some_and(|v1| v1 <= v2)` and `consensus_v2_activation_height.is_some_and(|cv2| cv2 <= v2)` (mirroring `core_chain.rs:853-863`).
   - Activates: `CompactVoteSet` version `0x02` with `codec_profile_id` and `CompactVoteDecodePolicy`, retiring V1 (`0x01`) for blocks at `height >= compact_vote_v2_activation_height`.

Governance amendment kinds (`GOVERNANCE_KIND_UNIFIED_PROFILE_BOUNDS_V1_ACTIVATION_HEIGHT`, `GOVERNANCE_KIND_BRIDGE_PROOF_BOUNDS_V1_ACTIVATION_HEIGHT`, `GOVERNANCE_KIND_COMPACT_VOTE_V2_ACTIVATION_HEIGHT`) allow running chains to schedule each gate at a future block height, with earliest-wins resolution matching `orchard_ingress_binding_v1_activation_height` (`core_chain.rs:580-587`).

### 7.2 Pre-Activation vs Post-Activation Replay Matrix

| Rule / Path | `height < activation` (or field `None`) | `height >= activation` | Genesis Hash Impact on Existing Chains |
| :--- | :--- | :--- | :--- |
| Genesis JSON serialization | Fields omitted (`skip_serializing_if = "Option::is_none"`) | Present when configured on new chains | **Zero** (byte-identical) |
| Historical `ValidatorChange` journal replay (`changes.rs:161-178`) | Uses `ValidatorProfileLimits::at(change.first_effective).active_validator_cap` | Same height-indexed rule; admissions $> 25$ rejected at both admission and activation | **Zero** |
| FastPay Tag 9/10 filings | Legacy `MAX_ITEMS = 25` allowed during replay | Exact `q(n)` witnesses required (`17` at $n=25$, `0` for confirmations) | **Zero** |
| Ethereum external event proofs | `EthereumExternalEventProofV1` (`Vec<u8>`, domain `.v1`, legacy bounds) | `EthereumExternalEventProofV2` (base64, domain `.v2`, `1,280 KiB` raw / `2 MiB` JSON) | **Zero** |
| Consensus compact vote sets | `CompactVoteSet` V1 (`0x01`, `1024` wire cap) | `CompactVoteSet` V2 (`0x02`, `STD_U16`, `35` root / `64` legacy wire cap) | **Zero** |
| `crates/network` frame bounds | Enforced unconditionally (`MAX_PROFILE_FRAME_BYTES` = 128 MiB / `MAX_LEGACY_FRAME_BYTES` = 4 MiB); non-consensus transport safety | Enforced unconditionally | **Zero** |

### 7.3 Safe Upgrade & Rollout Order

1. **Phase 1 (Non-breaking software rollout):** Deploy updated node binaries, RPC edges, `wallet_wasm`, `wallet-web`, and `wallet-extension` with all three activation heights unset (`None`) on existing chains. Client/SDK quorum trimming (D2) and `crates/network` frame limits (D3) take effect immediately without altering consensus validity.
2. **Phase 2 (New chains):** Fresh root-key profile devnets/mainnets set all three activation heights to `Some(1)` alongside `consensus_v2_activation_height = Some(1)`, `compact_vote_activation_height = Some(1)`, and `fastpay_compact_recovery_activation_height = Some(1)`.
3. **Phase 3 (Live-chain governance activation):** Schedule `unified_profile_bounds_v1_activation_height`, `bridge_proof_bounds_v1_activation_height`, and `compact_vote_v2_activation_height` at a target future height `H_act > tip + 1,000` only after confirming: (a) active validator count $\le 25$, (b) all bridge relayers emit `EthereumExternalEventProofV2`, and (c) all validators run binaries supporting `CompactVoteSet` V2.

---

## 8. Adversarial Failure Modes & Mitigations

| # | Adversarial Vector | Concrete Failure at `c845b0632` | Normative Mitigation in This Spec |
| :---: | :--- | :--- | :--- |
| **A1** | **Emergency SLH-DSA block-size halt** | A chain admitted to 39+ (all-$n$) or 47+ (quorum) validators switches via `Change::Retire` to `SLH-DSA-SHA2-256s`; the next view-change block exceeds `MAX_PROFILE_BLOCK_BYTES` (`64 MiB`) and cannot be stored or delivered, permanently halting consensus. | **D1:** `PROFILE_EMERGENCY_SLH_CEILING = 35` enforced in `roster_digest`, `ValidatorGenesis`, `ValidatorChange`, `ConsensusV2ValidatorSet::for_profile`, and `CompactVoteSet` V2; `const` assertion guarantees worst-case 35-validator SLH view-change block + 3 MB batch (`57.27 MB`) fits `< 90%` of `64 MiB`. |
| **A2** | **FastPay recovery self-DoS / relay griefing** | A client collects 21–25 validator votes on a 64-input order and submits an untrimmed reveal (`135,614–155,150 B`), exceeding `FASTSWAP_MAX_INTENT_BYTES` (`131,072 B`); funds remain locked until recovery expiry or manual retry. | **D2:** Mandatory client/SDK/WASM deterministic trim to $q(n) = 17$ (`<= 116,078 B`, `+14,994 B` margin) plus exact-quorum protocol gate rejecting untrimmed filings with `fastpay_filing_untrimmed_witnesses`. |
| **A3** | **Lexicographic witness poisoning during quorum trim** | A Byzantine validator or MITM relay injects a forged signature `"0000..."` for an honest validator `validator-0`. A naive client that deduplicates by `validator_id` before verifying signatures discards `validator-0`'s real signature, pushing the honest subset below quorum. | **D2 (Section 4.2 step 4):** Sort by `(validator_id, signature_hex)` and check cryptographic validity *before* inserting into `selected` (matching `fastpay_filing.rs:22-41`); forged signatures are skipped without blocking valid signatures from the same validator. |
| **A4** | **Off-by-one `ceil(2n/3)` quorum truncation** | For any committee with $3 \mid n$ (e.g., $n = 6, 12, 18, 24$), trimming to $\lceil 2n/3 \rceil$ produces $2k$ votes instead of $2k + 1$, causing every reveal/cancel filing to fail consensus quorum checks. | **D2 (Section 4.1):** Normative formula $q(n) = \lfloor 2n/3 \rfloor + 1 = n - \lfloor (n-1)/3 \rfloor$, verified by exhaustive property tests across $n \in 1..=128$. |
| **A5** | **Bridge proof memory-amplification & mempool-poisoning DoS** | An attacker submits a legal-bounds `EthereumExternalEventProofV1` with 64 × 64 KiB padded nodes + 1 MiB receipt (`25.23 MiB` `Vec<u8>` JSON) to exhaust RPC parser RAM, or crafts a `3.5 MiB` JSON tx that passes `4 MiB` mempool checks (`lifecycle_queries.rs:3331`) but can never fit `MAX_VALIDATOR_LOOP_BLOCK_BYTES` (`3 MB`), permanently clogging mempool slots. | **D3:** Base64 V2 wire format, `24` max nodes, `2 KiB` max internal node, `576 KiB` total node cap, `512 KiB` receipt cap, `1,280 KiB` total raw cap, and `2 MiB` uniform JSON cap across RPC edge, `rpc-serve`, and mempool—strictly below `3 MB` block loop cap with `>= 1.24 MB` spare. |
| **A6** | **Pre-allocation OOM in `crates/network`** | Calling `frame_message` or `verify_message_payload` with an oversized slice or spoofed `FramedMessage.payload_len` allocates `Vec::with_capacity(prefix.len() + payload.len())` (`network/src/lib.rs:280`) with zero cap. | **D3 (Section 5.4):** Enforce `max_frame_bytes <= MAX_PROFILE_FRAME_BYTES` and `message.payload_len == payload.len() as u64` *before* any allocation or hashing. |
| **A7** | **Compact vote dual-encoding malleability & `Vec::with_capacity` DoS** | Across a codec upgrade, allowing both V1 (`0x01`) and V2 (`0x02`)—or both `STD_U16` and `EXT_U32` for `ML-DSA-87`—creates two distinct byte encodings for the same certificate, producing distinct `certificate_id` hashes (`append_id_field`, `compact_vote.rs:452`). Independently, a crafted 54-byte buffer with `count = 1024` allocates before verifying length. | **D4:** Exact height-gated version enforcement (`0x01` strictly `< H`, `0x02` strictly `>= H`), strict minimal profile rule (`STD_U16` mandatory for tags `0x01..=0x04`), and pre-allocation `remaining >= count * min_record_bytes` check. |
| **A8** | **Auxiliary committee cap drift on root profile** | Governance installs a 40-member FastSwap or Ethereum checkpoint committee on a root-profile chain using `FASTSWAP_MAX_VALIDATORS = 64`, violating the 25-validator profile cap and exceeding emergency SLH-DSA sizing. | **D1:** `FastSwapCommitteeDomainV1::validate_for_limits` and `EthereumCheckpointCertificateV1::validate_for_limits` bind auxiliary committees to `limits.auxiliary_committee_cap` (`25` compact / `7` launch on root profile). |

---

## 9. Implementation Manifest & Verification Acceptance Matrix

### 9.1 Per-Crate Code Change Manifest

| Crate / Client | Files | Exact Symbols / Changes |
| :--- | :--- | :--- |
| `crates/types` | `src/validator_profile.rs`, `src/validator_profile/changes.rs` | Add `PROFILE_EMERGENCY_SLH_CEILING = 35`, `PROFILE_GOVERNANCE_COUNCIL_CAP = 35`, `PROFILE_ACTIVE_VALIDATOR_CAP_LAUNCH = 7`, `PROFILE_ACTIVE_VALIDATOR_CAP_COMPACT = 25`, `ValidatorProfileLimits`, compile-time `const` size assertions; replace hardcoded `35` in `roster_digest` (`:115`) and `descriptor_digest` (`:163`). |
| `crates/types` | `src/core_chain.rs` | Add optional `unified_profile_bounds_v1_activation_height`, `bridge_proof_bounds_v1_activation_height`, `compact_vote_v2_activation_height` to `Genesis`, validation in `Genesis::validate()`, and `Genesis::validator_profile_limits_at(height)`. |
| `crates/types` | `src/compact_vote.rs` | Freeze `COMPACT_VOTE_SET_VERSION_V1 = 0x01`; add `COMPACT_VOTE_SET_VERSION_V2 = 0x02`, `CompactVoteCodecProfile` (`STD_U16 = 0x01`, `EXT_U32 = 0x02`), `CompactVoteDecodePolicy`, `decode_with_policy`, `encode_with_policy`, pre-allocation lower-bound check, and `NonCanonicalProfile` error variant. |
| `crates/types` | `src/fastpay_recovery_types.rs`, `src/fastpay_compact_filing.rs`, `src/fastswap_types.rs` | Derive `FASTPAY_LAUNCH_COMMITTEE_CAP` / `FASTPAY_COMPACT_COMMITTEE_CAP` from `validator_profile`; add `FASTPAY_COMPACT_QUORUM_CAP = 17` and height-gated exact-quorum check; add `FastSwapCommitteeDomainV1::validate_for_limits`. |
| `crates/types` | `src/ethereum_bridge_types.rs`, `src/transactions_mempool_receipts.rs` | Export V2 constants (`512 KiB`, `24`, `2 KiB`, `576 KiB`, `1,280 KiB`), `EthereumExternalEventProofV2` with canonical base64 serde, domain `.v2` commitment, and exact scheme signature length check. |
| `crates/ordering_fast` | `src/consensus_v2.rs`, `src/consensus_v2/compact.rs` | Enforce `limits.active_validator_cap` / `limits.emergency_slh_ceiling` in `ConsensusV2ValidatorSet::for_profile` and `try_new_with_limits`; thread `CompactVoteDecodePolicy` by block height in `pack`, `check_compact`, and `decode`. |
| `crates/bridge` | `src/ethereum_receipt.rs`, `src/ethereum_checkpoint.rs` | Delete duplicated private constants (`ethereum_receipt.rs:4-6`), import from `postfiat_types`, enforce per-internal-node (`2 KiB`) and total-node (`576 KiB`) bounds in `validate_proof_bounds_v2`, and enforce exact quorum + exact scheme sig length in `verify_ethereum_checkpoint_certificate_v2`. |
| `crates/network` | `Cargo.toml`, `src/lib.rs` | Depend on `postfiat-types`; add `MAX_PROFILE_FRAME_BYTES`, `MAX_LEGACY_FRAME_BYTES`, `frame_message_with_limit`, `verify_message_payload_with_limit`; bound `frame_message` and `verify_message_payload` before allocation. |
| `crates/rpc_sdk` | `src/fastpay_filing.rs`, `src/protocol_requests.rs` | Generalize `build_fastpay_recovery_filing_in_form` to legacy `ML-DSA-65` + root `ML-DSA-87`; add `MAX_BRIDGE_PROOF_TX_JSON_BYTES = 2_097_152`; enforce on bridge-proof `operation_json` and `signed_asset_transaction_json`. |
| `crates/node` | `src/mempool_proposals.rs`, `src/lifecycle_queries.rs`, `src/rpc_http_edge.rs`, `src/rpc_cli.rs`, `src/transport_protocol.rs`, `src/ethereum_checkpoint_signing.rs` | Enforce exact-quorum Tag 9/10 gate, V2 bridge proof `2 MiB` cap across edge/RPC/mempool, checkpoint vote quorum trim, and `frame_message_with_limit` / `verify_message_payload_with_limit` with `transport_frame_limit_for_profile`. |
| `crates/wallet_wasm`, `wallet-web`, `wallet-extension` | `crates/wallet_wasm/src/lib.rs`, `wallet-web/src/lib/tx-builder.js`, `wallet-extension/lib/reviewed-signing.js` | Always route FastPay recovery reveals & cancels (root and legacy) through `wallet_build_fastpay_recovery_filing`; preserve `compact` flag gating on `fastpay_compact_recovery_activation_height`. |

### 9.2 Rust & JS/WASM Test Acceptance Matrix

| Test ID | Target Crate / File | Normative Verification Requirement |
| :---: | :--- | :--- |
| **T1** | `crates/types/src/validator_profile/tests.rs` | **Unified cap & SLH-DSA emergency ceiling proof:** Assert `ValidatorProfileLimits` at `launch` (`7`), `compact` (`25`), `emergency_slh_ceiling` (`35`); assert `roster_digest` and `ValidatorGenesis::validate` accept `35` council / `25` compact validators and reject `26` (active) and `36` (council/ceiling). Construct synthetic 35-validator SLH-DSA view-change block (`39` all-$n$ vote sets + proposal sig + 3 MB batch) and assert exact serialized size `<= 60,397,977 B` (`< 90%` of `64 MiB`), while 39 all-$n$ and 47 quorum-trimmed exceed `64 MiB`. |
| **T2** | `crates/ordering_fast/src/consensus_v2/tests.rs` | **Consensus V2 cap enforcement:** `for_profile` refuses `26` active (or `36` ceiling) validators; `try_new_with_limits` refuses `65` on post-activation legacy chains; historical replay `< unified_profile_bounds_v1_activation_height` remains unaffected. |
| **T3** | `crates/types/src/compact_vote/tests.rs` | **CompactVoteSet V1 freeze & V2 versioned widths:** Round-trip V1 (`0x01`) for all 4 schemes; round-trip V2 `STD_U16` (`0x02/0x01`) verifying exact `+1 B` delta; reject V1 at `height >= activation` and V2 at `height < activation`; reject `EXT_U32` (`0x02/0x02`) when carrying tags `0x01..=0x04` (`NonCanonicalProfile`); verify `EXT_U32` decodes a synthetic test scheme tag `> 65,535 B` (e.g., `80,000 B`) when enabled in policy; verify truncated 55-byte buffer claiming `count = 35` rejects with `Truncated` without large allocation. |
| **T4** | `crates/rpc_sdk/tests/fastpay_compact_filing.rs` | **Deterministic FastPay quorum trim & anti-poisoning:** Given 25 collected `ML-DSA-87` votes on a 64-input, 8-output, 4-memo order with 255-byte validator IDs, assert `build_fastpay_recovery_filing` trims to exact $q(25) = 17$ votes in ascending `(validator_id, signature_hex)` order, produces `<= 116,078 B` (`<= 131,072 B`), and ignores injected forged `"00..00"` signatures for honest validators (anti-poisoning). Assert exact $q(n) = \lfloor 2n/3 \rfloor + 1$ for every $n \in 1..=128$, specifically verifying $n \in \{6, 12, 18, 24\}$ reject $\lceil 2n/3 \rceil$. |
| **T5** | `crates/node/tests/fastpay_profile_limits.rs` | **Height-gated untrimmed filing rejection:** Pre-activation block accepts historical 18..25-vote compact filing (when `<= 131,072 B`); post-activation mempool and block execution reject 18-vote reveal on a 25-validator committee with `fastpay_filing_untrimmed_witnesses`, accept 17-vote reveal and 0-attestation confirmation, and reject 21+ votes at 64 inputs. |
| **T6** | `crates/bridge/src/ethereum_receipt.rs` & `crates/bridge/src/ethereum_checkpoint.rs` | **Bridge V2 MPT & certificate bounds:** Assert V2 rejects `receipt_rlp = 524,289 B`, `25` proof nodes, an internal node of `2,049 B`, total nodes of `589,825 B`, aggregate raw proof+cert of `1,310,721 B`, non-exact checkpoint signature length (`4,626` or `4,628 B` for `ML-DSA-87`), or untrimmed `18`-vote checkpoint cert at $n=25$. Assert max-legal V2 `SignedAssetTransaction` JSON (`n=25, q=17` and `n=35, q=24`) is `<= 1,800,000 B` (`< 2 MiB < 3 MB < 4 MiB < 8 MiB`). |
| **T7** | `crates/node/src/rpc_http_edge.rs` & `crates/node/src/main_parts/tests/rpc_serve_request_tests.rs` | **Monotonic RPC/edge/mempool/proposer end-to-end test:** Submit max-legal `EthereumExternalEventProofV2` `SignedAssetTransaction` through `rpc-http-edge` → `rpc-serve` → `submit_signed_asset_transaction_json_to_mempool` → block proposal and verify inclusion in a single block; verify a `2,097,153 B` JSON tx is rejected consistently at edge, RPC, and mempool, and a legacy V1 `Vec<u8>` proof is rejected at `height >= bridge_proof_bounds_v1_activation_height`. |
| **T8** | `crates/network/src/lib.rs` | **Pre-allocation network frame limit enforcement:** Assert `frame_message_with_limit` accepts `payload.len() == limit` and rejects `limit + 1` for both `MAX_LEGACY_FRAME_BYTES` (`4 MiB`) and `MAX_PROFILE_FRAME_BYTES` (`128 MiB`); assert `verify_message_payload_with_limit` rejects spoofed `message.payload_len > limit` and `payload.len() > limit` immediately without allocation. |
| **T9** | `wallet-web/src/lib/tx-builder.test.js` & `crates/wallet_wasm/src/lib.rs` | **JS/WASM client trim & form parity:** Verify `wallet-web` routes both root-profile and legacy FastPay reveals/cancels through `wallet_build_fastpay_recovery_filing`, trims 25 collected votes to 17 on a 64-input order, normalizes uppercase hex signatures to lowercase, emits `fast_pay_compact_recovery_reveal` at `height >= activation` and `fast_pay_recovery_reveal` pre-activation, and matches Rust `build_fastpay_recovery_filing_in_form` byte-for-byte on identical inputs. |
