# Transparent Transfer v2: Wire Format, Fee Law, and Execution Specification

- **Live on `public/main` (`42cdd44e0`):** `postfiat.transfer.v1` uses UTF-8 `key=value` signing bytes, ASCII-hex witnesses, 20-byte addresses, static all-burn fees, sequential execution, and a frozen `protocol_version = 1`.
- **Target v2 Architecture (not yet implemented in Rust):** `postfiat.transfer.v2` introduces canonical binary framing, 32-byte mainnet addresses, witness-excluded `tx_id`, mandatory expiry with local Replace-By-Fee, per-weight micro-atom EIP-1559 pricing, a `109`-byte `AccountV2` record, key-addressed `state_root`, version-pinned `ProtocolConfig`, header Merkle roots, and parallel signature verification plus storage prefetch.
- **Date:** 2026-05-13 (Updated 2026-12-09)
- **Scope:** Native PFT transparent post-quantum transfers (consolidating `payment_v2` memos), account and block-header commitments, congestion pricing, and execution boundaries. Regulated issued assets (`pfUSDC`, `NAVCoin`) remain isolated in `asset_transaction`. Account row deletion (`account_close`) is deferred to a dedicated monotonic sequence-tombstone RFC.

---

## Executive Overview and Design Trade-Offs

Live `postfiat.transfer.v1` on `public/main` (`42cdd44e0`) freezes a text-based format suited for controlled testnets, but leaves five concrete gaps before institutional mainnet launch. ASCII-hex encoding doubles post-quantum payload size to `10,939` bytes per transfer. Hashing signatures into `tx_id` causes hedged FIPS 204 re-signing to produce a new `tx_id` on every wallet retry. Truncating addresses to 20 bytes caps classical collision resistance at 80 bits despite carrying 5,262 bytes of NIST Level 3 post-quantum witness data. Omitting expiry and fee replacement exposes sequential accounts to head-of-line deadlock, while static fees provide neither congestion pricing nor adequate throttling against state growth. Finally, single-threaded execution couples signature verification to balance updates, allows zero-fee rejections inside certified blocks, and mutates rules via governance heights under a frozen `protocol_version = 1`.

The v2 specification resolves all five gaps while keeping Post Fiat's native-transfer audit surface compact. Canonical little-endian binary framing with raw ML-DSA-65 keys (`1,952` bytes), raw signatures (`3,309` bytes), and 32-byte addresses reduces a standard transfer by `50.2%` to `5,453` bytes (`191` unsigned bytes plus a `5,262`-byte witness tail). Separating unsigned `tx_id` from witness-inclusive `wtx_id` makes custody retry workers idempotent. Consolidating `payment_v2`'s four memo slots into one `<= 512`-byte memo payload unifies native PFT signing under a single binary codec.

At execution time, v2 verifies ML-DSA-65 signatures once in parallel across worker threads (Phase 1), prefetches statically known account records from storage in parallel (Phase 1.5), applies lean native Rust balance updates sequentially in a single interleaved block order (Phase 2), and hashes modified Sparse Merkle Trie branches in parallel (Phase 3). Strict intrinsic validity bans uncharged rejections and unfunded transfers from valid blocks, closing both zero-fee verification stuffing and proposer reordering griefing. Base fees burn directly from sender debits with zero shared writes, proposer tips settle once after user execution via `ApplyBlockTips`, and all consensus parameters map 1:1 to immutable `ProtocolConfig` versions. Fresh mainnet launches directly on `ProtocolConfig(3)` with 32-byte addresses and no legacy bridge.

### Design Choices and Rejected Alternatives

| Dimension | Adopted v2 Choice | Rejected Alternative | Trade-Off Analysis |
| --- | --- | --- | --- |
| Wire codec and `tx_id` | Canonical binary (`0x02`) with raw ML-DSA-65 witness and witness-excluded `tx_id`. | Hardened UTF-8 text/hex. | Text is readable on simple hardware displays, but locks in a permanent `+5,486`-byte (`2x`) P2P bandwidth and storage penalty per transfer and keeps `payment_v2` as a second native codec. |
| On-wire key vs. state key | Transmit raw `1,952`-byte `public_key` in the witness tail; pin only `48`-byte `SHA3-384(pk)` in `AccountV2`. | Omit `public_key` on the wire after first spend and store raw `1,952`-byte keys in state. | Omitting the key after first spend saves `35.8%` of wire size (`3,501` B vs. `5,453` B), but bloats every active SMT account leaf 18x (`2,013` B vs. `109` B), adds ~19 extra SHA3-384 permutations per leaf re-hash, and breaks stateless Phase 1 signature verification. |
| Address width | 32-byte addresses (`SHA3-384[0..32]`, tag `0x02`) at fresh mainnet genesis (`ProtocolConfig(3)`). | Retaining 20-byte addresses (`0x01`) on mainnet. | Saving 24 bytes out of `5,453` bytes (`0.44%`) leaves an 80-bit classical collision floor on a post-quantum chain and forces a disruptive post-launch custody migration. |
| Concurrency and lifecycle | Mandatory `expiry_height` (`<= 302,400` blocks) + local 25% RBF on `sequence: u64`; institutional desks scale via independent funded addresses. | Out-of-order account tickets and `account_close` row deletion. | Single-account tickets add a new transaction type and up to 250 state rows while still serializing on the sender's balance. Deleting account rows resets `sequence` to `0`, permitting replay on re-funding until a tombstone RFC lands. |
| Fee law and state growth | Stateless `tx_weight`, micro-atom EIP-1559 rates, signed `max_total_fee_atoms`, intrinsic value solvency, `250`-atom escrowed storage deposit, and `max_new_accounts_per_block = 256`. | Flat static fees, integer-atom base fees, or per-recipient weight caps. | Integer-atom base fees at a `10`-atom floor ratchet `+10%` on `+1` rounding. Omitting `amount` from intrinsic solvency lets proposers reorder transfers to harvest tips from induced failures. Hard per-recipient block caps let attackers cheaply censor exchange deposit addresses. |
| Execution engine | Parallel Phase 1 verification + concurrent Phase 1.5 storage prefetch, sequential Phase 2 balance updates, parallel Phase 3 SMT hashing. | Speculative Block-STM in v2, or Bohm / disjoint-key wave scheduling. | Sequential Phase 2 over prefetched `109`-byte records runs in single-digit milliseconds for `<= 3,809` native transfers without unsandboxed Rust speculation hazards. If future protocol versions need parallel Phase 2, pure Block-STM with panic-free read caching and deferred speculative-abort handling avoids both wave-barrier collapse and Bohm's upfront graph overhead. |
| Config and upgrades | Network-invariant `ProtocolConfig` per `protocol_version`, decoupled from signed `envelope_version = 2`. | Height-gated rule shifts under `protocol_version = 1`, or exact `protocol_version` matching in signed payloads. | Height gates caused dead-config drift on `main`. Requiring exact `protocol_version` equality inside signed transfers invalidates 48–72 hour cold-custody ceremonies on every routine parameter bump. |

---

## Live Baseline: On `public/main` Today (`42cdd44e0`)

Everything in this section is verified directly against commit `42cdd44e0` on `public/main`. Any change to v1 signing bytes is a protocol change requiring a new version label.

### Implemented Code References (`public/main`)

References name files and symbols so they survive line edits:

- Envelopes: `UnsignedTransfer`, `UnsignedTransfer::validate`, `UnsignedTransfer::signing_bytes`, `SignedTransfer`, and `SignedTransfer::validate_with_allowed_schemes` in [`crates/types/src/transactions_mempool_receipts.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/transactions_mempool_receipts.rs).
- Validation helpers and caps: `validate_text_field`, `validate_lower_hex_len`, and `validate_lower_hex_max` in [`crates/types/src/transactions_validation_helpers.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/transactions_validation_helpers.rs); `MAX_TEXT_FIELD_BYTES`, `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN`, and `MAX_TRANSFER_SIGNATURE_HEX_LEN` in [`crates/types/src/core_chain.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/core_chain.rs).
- Cryptography and addresses: `hash_hex`, `hash_bytes`, `ml_dsa_65_sign_with_context`, `ml_dsa_65_verify_with_context`, `address_from_public_key`, and `TX_SIGNATURE_CONTEXT` in [`crates/crypto_provider/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/crypto_provider/src/lib.rs); canonical address parser and checksum in [`crates/crypto_provider/src/address.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/crypto_provider/src/address.rs).
- Execution, fees, and `tec_` fee claims: `execute_transfer`, `execute_transfer_with_compatibility`, and `execute_transfer_checked` in [`crates/execution/src/entrypoints.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/entrypoints.rs); `minimum_transfer_fee`, `transfer_weight_bytes`, `transfer_state_expansion_fee`, and `required_account_reserve` in [`crates/execution/src/fees_offer_planning.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/fees_offer_planning.rs); `claim_rejected_transfer_fee` and `FEE_CLAIM_EXCLUDED_REJECTION_CODES` in [`crates/execution/src/rejected_fee_claim.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/rejected_fee_claim.rs).
- Hashing: `transfer_tx_id` in [`crates/execution/src/tx_hashing.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/tx_hashing.rs).
- Mempool and block loop: `submit_signed_transfer_to_mempool`, `submit_signed_transfer_json_to_mempool`, `admit_signed_transfer_to_mempool`, `precheck_transfer`, and `admission_limit_refusal` in [`crates/node/src/mempool_proposals.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/mempool_proposals.rs); block loop in [`crates/node/src/execution_actions.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/execution_actions.rs); caps in [`crates/node/src/lifecycle_queries.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/lifecycle_queries.rs).
- Test vector and drift lock: `wallet_test_vector` in [`crates/node/src/block_replay_wallet.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/block_replay_wallet.rs) and `wallet_test_vector_is_deterministic_and_redacted` in [`crates/node/src/tests/helpers_orchard_transfer_escrow.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/tests/helpers_orchard_transfer_escrow.rs).
- Formal verification scope: Lean 4 proofs in `formal/lean/execution-ledger` verify supply conservation, replay rejection, reserve enforcement, third-party isolation, key-binding preservation, and single-signer `tec_` non-replay over `execute_transfer_checked` and `rejected_fee_claim.rs`. The model starts after parsing and signature verification and excludes `crates/storage` and two-signer swaps.

### Cryptographic Primitives, v1 Wire Format, and Verified Semantics (`main`)

1. **Hash primitive (`hash_hex` and `hash_bytes`):** SHA3-384 (FIPS 202, 48-byte digest) computed as `SHA3-384(domain_utf8 || 0x00 || bytes)`, rendered as 96 lowercase hex characters.
2. **Signature scheme (ML-DSA-65, FIPS 204):** `1,952`-byte public key (`3,904` hex chars), `3,309`-byte signature (`6,618` hex chars), context `postfiat-l1-v2/tx/v1`. ML-DSA-65 lacks public-key recovery, so `SignedTransfer` carries the public key explicitly.
3. **v1 Address derivation:** `derive_address_v1(pk) = "pf" || lower_hex(SHA3-384("postfiat.address.v1" || 0x00 || pk)[0..20])`, yielding 42 ASCII characters matching `^pf[0-9a-f]{40}$`. Optional display checksums use EIP-55-style mixed case via `SHA3-256("postfiat.address.checksum.v1" || 0x00 || hex40)`. See [Addresses And Checksums](../wallets/address-format.md).
4. **v1 Unsigned fields and signing bytes:** `UnsignedTransfer` holds `chain_id`, `genesis_hash` (96 lowercase hex), `protocol_version: u32` (`1`), `address_namespace` (`postfiat.address.v1`), `transaction_kind` (`transparent_transfer`), `signature_algorithm_id` (`ML-DSA-65`), `from`, `to`, `amount: u64`, `fee: u64`, and `sequence: u64`. `UnsignedTransfer::signing_bytes` encodes them as newline-delimited UTF-8 `key=value` lines headed by `postfiat.transfer.v1\n`. ML-DSA-65 signs those raw bytes directly rather than `transfer_signing_hash`. `transfer_tx_id` hashes `signing_bytes || "algorithm=" || algorithm_id || "\npublic_key=" || public_key_hex || "\nsignature=" || signature_hex || "\n"` under domain `"postfiat.tx_id.v1"`.
5. **Verified v1 rules (`42cdd44e0`):**
   - Execution checks envelope format, domain fields, `algorithm_id` match, `derive_address_v1(pk) == from`, first-spend key pinning (`sender_key_mismatch`), `amount > 0` (`zero_amount`), next sequence (`sender.sequence + 1`), and `ACCOUNT_RESERVE = 10` atoms (`0` for legacy `FEE_COLLECTOR_ADDRESS`).
   - Self-transfers (`from == to`, `amount > 0`) check `sender.balance >= amount + fee`, apply net change `-fee`, charge `0` creation fee, enforce `ACCOUNT_RESERVE`, and advance `sequence`.
   - New recipients (`to` differing from `from`, absent from ledger) add `TRANSFER_ACCOUNT_CREATION_FEE = 10` atoms to `minimum_fee = max(1, ceil(weight_bytes / 512))` and require `recipient_after_credit >= 10`.
   - Accepted transfers and `tec_<reason>` claims (active from governed `rejected_tx_fee_v2_activation_height`; legacy `rejected_tx_fee_activation_height` gates nothing) burn fees solely by debiting `sender.balance`, writing zero shared fee counters. See [Custody And Exchange](../wallets/custody-and-exchange.md#rejected-transactions-pay-their-fee).
   - Mempool caps JSON ingress at `131,072` bytes and pending queues at `1,024` global and `64` per sender, running cheap `precheck_transfer` before ML-DSA-65 verification. Native transfers with up to 4 memos (`<= 512` B total) use `payment_v2`; `account_set` (setting `ACCOUNT_FLAG_REQUIRE_MEMO`) and regulated assets use `asset_transaction`.

### Canonical v1 Fixture (Drift-Locked Since `11839c14f`)

The public v1 fixture is deterministic and must never be funded.

- **Inputs:** `chain_id = postfiat-vector-test`, `validator_count = 5`, `master_seed_hex = 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`, `account_index = 0`, `to = pfvectortestrecipient000000000000000001` (legacy 39-character pre-`recipient_format_activation_height` string), `amount = 17`, `sequence = 1`, `signature_seed_hex = 1f1e1d1c1b1a191817161514131211100f0e0d0c0b0a09080706050403020100`.
- **Expected outputs:**
  - `genesis_hash = aa450fa2d12a9d10e290266df634b9319d8805450a85bedcbd4d72ec9dbbc7c4d4cca350a3202bf1e58ee01b4dbca732`
  - `from = pf857c81edb95af1d64262ed6c0fdcf3ef7aff56fe`
  - `fee = 32` (`408` signing bytes + `9` algorithm + `3,904` pubkey hex + `6,618` sig hex = `10,939` bytes; `ceil(10,939 / 512) = 22` + `10` creation fee = `32`)
  - `transfer_signing_hash = b7ded680cf9ee025253aa8dcedde3b1e090f5853ea681fb240cf8579b5e4de8cf665df97e231d0d565ff91c37dc84189` (diagnostic `hash_hex("postfiat.wallet_test_vector.signing_bytes.v1", signing_bytes)`)
  - `tx_id = 99991ac80058445af49c45ace67bdc837fcd0dff85f4a15aae3ec05640fc9db1a2ae2270ec4653ec5aa59b262e59c764`

```text
postfiat.transfer.v1
chain_id=postfiat-vector-test
genesis_hash=aa450fa2d12a9d10e290266df634b9319d8805450a85bedcbd4d72ec9dbbc7c4d4cca350a3202bf1e58ee01b4dbca732
protocol_version=1
address_namespace=postfiat.address.v1
transaction_kind=transparent_transfer
signature_algorithm_id=ML-DSA-65
from=pf857c81edb95af1d64262ed6c0fdcf3ef7aff56fe
to=pfvectortestrecipient000000000000000001
amount=17
fee=32
sequence=1
```

The drift lock `wallet_test_vector_is_deterministic_and_redacted` asserts these bytes, `transfer_signing_hash`, and `tx_id` since commit `11839c14f`.

---

## Target v2 Wire Format and Test Vectors (Not Yet Implemented in Rust)

### Canonical Binary Envelope (`0x02`) and 32-Byte Mainnet Addresses

Fresh mainnet launches on `ProtocolConfig(3)` with **32-byte addresses**: `derive_address_v2(pk) = SHA3-384("postfiat.address.v2" || 0x00 || pk)[0..32]`, rendered in UIs as `"pf2" || lower_hex(bytes)` (`address_namespace_tag = 0x02`). Legacy 20-byte addresses (`0x01`) are restricted to historical v1 replay and an isolated in-place devnet bridge (`ProtocolConfig(2)`); no 20-byte-to-32-byte account migration occurs on mainnet.

**Envelope type registry (leading 1-byte EIP-2718-style prefix):**

- `0x01`: Legacy v1 bridge wrapper (`0x01 || raw_v1_utf8_envelope`), enabled only in `ProtocolConfig(2)` on existing devnets and disabled on fresh mainnet (`ProtocolConfig(3)`).
- `0x02`: `transparent_transfer_v2` (layout below), consolidating native PFT transfers and `payment_v2`'s `<= 512`-byte memo payload.
- Unknown or disabled type bytes reject fail-closed at decode.

**Canonical decoding rules:** Fixed-width little-endian unsigned integers (`u8`, `u32`, `u64`); minimal canonical ULEB128 length prefixes for variable slices; `Option<T>` tags `0x00` (`None`) or `0x01` (`Some`); raw fixed-length byte arrays for cryptographic fields; empty `Some([])` memos rejected (`memo` when `Some` must be `1..=512` bytes); zero trailing bytes.

| Order | Field | Binary Type | Size (Bytes) | Consensus Rule |
| --- | --- | --- | --- | --- |
| 1 | `envelope_type` | `u8` | `1` | Must equal `0x02` |
| 2 | `envelope_version` | `u32` (LE) | `4` | Must equal `2` (decoupled from epoch `ProtocolConfig` bumps) |
| 3 | `chain_id` | `ULEB128 + UTF-8` | `1 + (1..=64)` | ASCII `[a-z0-9._-]`, `1..=64` bytes |
| 4 | `genesis_hash` | `[u8; 48]` | `48` | Raw SHA3-384 genesis digest |
| 5 | `address_namespace_tag` | `u8` | `1` | `0x02` = `postfiat.address.v2` (`[u8; 32]`); `0x01` = 20-byte devnet bridge only |
| 6 | `transaction_kind_tag` | `u8` | `1` | `0x02` = `transparent_transfer_v2` |
| 7 | `signature_algorithm_tag` | `u8` | `1` | `0x01` = `ML-DSA-65`; `0x02` = `ML-DSA-87` (reserved for a future version expanding `max_tx_size_bytes` to `10,240`) |
| 8 | `from` | `[u8; 32]` | `32` | Raw 32-byte sender address (`[u8; 20]` only when tag `0x01`) |
| 9 | `to` | `[u8; 32]` | `32` | Raw 32-byte recipient address (`[u8; 20]` only when tag `0x01`) |
| 10 | `amount` | `u64` (LE) | `8` | Native PFT atoms; must be `> 0` |
| 11 | `max_fee_per_kweight_micro` | `u64` (LE) | `8` | Max fee rate in micro-atoms per 1,000 weight (`<= max_fee_rate_cap_micro`) |
| 12 | `max_priority_fee_per_kweight_micro` | `u64` (LE) | `8` | Max priority tip rate (`<= max_fee_per_kweight_micro`, `<= max_priority_rate_cap_micro`) |
| 13 | `max_total_fee_atoms` | `u64` (LE) | `8` | Absolute total-fee spend ceiling signed by the sender (`max_fee_atoms <= max_total_fee_atoms`) |
| 14 | `sequence` | `u64` (LE) | `8` | Monotonic sender sequence (`>= 1`) |
| 15 | `expiry_height` | `u64` (LE) | `8` | Mandatory last valid block height |
| 16 | `memo` | `Option<Vec<u8>>` | `1` or `1 + uleb + len` | Optional non-empty memo (`1..=512` bytes, max `515` encoded bytes) |
| 17 | `state_precondition` | `Option<StatePreconditionV2>` | `1` or `5..=26` | Optional `min_sender_balance_after: Option<u64>`, `expected_reserve: Option<u64>`, `expected_recipient_flags: Option<u32>`, `expected_recipient_exists: Option<bool>` |

**Witness Tail (appended in wire/block transport, excluded from `tx_id`):**

| Order | Field | Binary Type | Size (ML-DSA-65) | Consensus Rule |
| --- | --- | --- | --- | --- |
| 18 | `witness_algorithm_tag` | `u8` | `1` | Must equal `unsigned.signature_algorithm_tag` |
| 19 | `public_key` | `[u8; 1952]` | `1,952` | FIPS 204 ML-DSA-65 public key; `derive_address_v2(pk) == from` |
| 20 | `signature` | `[u8; 3309]` | `3,309` | FIPS 204 ML-DSA-65 signature over `signing_preimage_v2` |

**Wire Size Comparison (20-byte `chain_id`, 32-byte mainnet addresses):**

| Component | v1 UTF-8 + Hex (`main`) | Target v2 Standard (no optional fields) | Target v2 Worst-Case (64 B `chain_id`, 512 B memo, full precondition) |
| --- | --- | --- | --- |
| Unsigned payload | `408` bytes | `191` bytes (`-53.2%`) | `774` bytes |
| Witness (`tag + pk + sig`) | `10,531` bytes (`9 + 3,904 + 6,618`) | `5,262` bytes (`1 + 1,952 + 3,309`) | `5,262` bytes |
| **Total signed transaction** | **`10,939` bytes** | **`5,453` bytes (`-50.2%`)** | **`6,036` bytes** |

### Domain-Separated Preimage, `tx_id`, and Test Vectors

- **Signing preimage:** `signing_preimage_v2 = "postfiat.transfer.v2" || 0x00 || canonical_unsigned_v2_bytes`, signed directly by ML-DSA-65 with context `postfiat-l1-v2/tx/v2`.
- **Witness-excluded `tx_id`:** `tx_id = SHA3-384("postfiat.tx_id.v2" || 0x00 || canonical_unsigned_v2_bytes)`.
- **Witness-inclusive `wtx_id`:** `wtx_id = SHA3-384("postfiat.wtx_id.v2" || 0x00 || canonical_unsigned_v2_bytes || canonical_witness_v2_bytes)`.

**Unsigned Wire-Encoding and `tx_id` Verification Vector (`ProtocolConfig(3)`):**

This vector tests canonical binary field layout, endianness, and `tx_id` hashing using explicit synthetic 32-byte addresses (`0x11..11` and `0x00..01`). A full end-to-end signed ML-DSA-65 vector derived from a real keypair will be generated by `wallet_test_vector` once the v2 Rust codec lands.

- **Inputs:** `envelope_type = 0x02`, `envelope_version = 2`, `chain_id = postfiat-vector-test`, `genesis_hash` from the v1 fixture, `address_namespace_tag = 0x02`, `transaction_kind_tag = 0x02`, `signature_algorithm_tag = 0x01`, `from = 1111111111111111111111111111111111111111111111111111111111111111`, `to = 0000000000000000000000000000000000000000000000000000000000000001`, `amount = 17`, `max_fee_per_kweight_micro = 10_000_000`, `max_priority_fee_per_kweight_micro = 0`, `max_total_fee_atoms = 25`, `sequence = 1`, `expiry_height = 100_000`, `memo = None`, `state_precondition = None`.
- **Canonical 191-byte unsigned hex:**
  ```text
  020200000014706f7374666961742d766563746f722d74657374aa450fa2d12a9d10e290266df634b9319d8805450a85bedcbd4d72ec9dbbc7c4d4cca350a3202bf1e58ee01b4dbca7320202011111111111111111111111111111111111111111111111111111111111111111000000000000000000000000000000000000000000000000000000000000000111000000000000008096980000000000000000000000000019000000000000000100000000000000a0860100000000000000
  ```
- **Expected `tx_id`:** `2b18110597ee8689a8a2f0185dab1cab2a89d26d61613f37330244ea546910dabab62d49a1d6cf32991e76e8e84240f1`
- **Expected `SHA3-384(signing_preimage_v2)`:** `9b5729598e1b2bad5baea74ef81bcfde46b40dd549db2e2597eac47b5155aba0895c7125893dab8f2add4cb0e2be3fb1`
- **Signed size and floor fee:** `191 + 5,262 = 5,453` bytes (`11` quanta), `tx_weight = 2,100`, floor `fee_burned = 21` atoms (`<= max_total_fee_atoms = 25`).

**Mandatory Negative Decode and Validation Vectors:**

1. **Trailing byte:** Appending `0x00` to a valid 5,453-byte envelope must fail decode (`bad_transfer_envelope`).
2. **Non-minimal ULEB128:** Encoding `chain_id` length `20` as `0x94 0x00` instead of `0x14` must fail decode.
3. **Empty `Some` memo or invalid `Option` tag:** Encoding `memo` as `0x01 0x00` (empty slice) or `0x02` must fail decode.
4. **Total-fee cap breach:** Submitting `max_total_fee_atoms = 20` when `max_fee_atoms = 21` must fail Phase 1 validation.

---

## Fee Law, Storage Deposit, and Deterministic State Transition `Y`

### Stateless Weight, Micro-Atom EIP-1559 Law, and Storage Deposit

1. **Stateless transaction weight (`tx_weight`):**
   ```text
   tx_weight = VERIFY_WEIGHT
             + ceil_div(raw_tx_bytes, 512) * BYTE_QUANTUM_WEIGHT
             + memo_bytes * MEMO_BYTE_WEIGHT
             + precondition_weight
   ```
   `VERIFY_WEIGHT = 1,000` (placeholder weight for ML-DSA-65 pending validator CPU benchmarks), `BYTE_QUANTUM_WEIGHT = 100` per 512 bytes, `MEMO_BYTE_WEIGHT = 2` per memo byte (non-refundable DA charge), and `precondition_weight = 100` when `state_precondition` is `Some` (`0` when `None`). Standard `5,453`-byte transfers weigh `2,100` (`21` atoms at floor); worst-case `6,036`-byte transfers weigh `3,324` (`34` atoms at floor).
2. **Byte-derived escrowed storage deposit (`AccountV2.storage_deposit`):**
   Because `AccountV2` stores only the 48-byte `SHA3-384(pk)` digest rather than the raw 1,952-byte key, each bound account occupies at most `109` bytes (`32 + 8 + 8 + 8 + 1 + 48 + 4`). Creating a new recipient account transfers `account_storage_deposit_atoms = ceil_div(109, 1_024) * storage_rate_atoms_per_kib = 1 * 250 = 250` atoms from `sender.balance` into `recipient.storage_deposit`. These initial placeholder rates (`MIN_BASE_FEE_MICRO = 10_000_000`, `storage_rate_atoms_per_kib = 250`, `account_reserve_atoms = 10`) match v1's atom scale and must be calibrated against final atom-USD valuation before mainnet genesis. `storage_rebate_rate_bps` remains `None` in `ProtocolConfig(3)` until the dedicated `account_close` RFC separates non-refundable tombstone metadata costs from refundable payload bytes; until then, `storage_deposit` remains escrowed and non-refundable.
3. **Micro-atom fixed-point base-fee law `F(parent_used, parent_bf)`:**
   `BlockHeader` stores `base_fee_per_kweight_micro: u64` in micro-atoms per 1,000 weight (`10^6` sub-atom scale; floor `MIN_BASE_FEE_MICRO = 10_000_000` = `10` atoms/kweight; ceiling `MAX_BASE_FEE_MICRO = 1_000_000_000_000_000`). At `10^7` scale, the `+1` upward tie-breaker is `10^-7` of the floor, preventing quantization ratcheting.
   - `block_weight_limit = 8,000,000` with `target = 4,000,000` (`rho = 2`, damping `xi = 8`, max `12.5%` step per block). Standard `2,100`-weight transfers sit just below target at `1,904` transfers (`3,998,400` weight, `10,382,512` bytes), cross target at `1,905` transfers (`4,000,500` weight), and fill a block at `3,809` transfers (`7,998,900` weight, `20,770,477` bytes, leaving `3,229,523` bytes headroom in `max_block_bytes = 24,000,000`). Worst-case `3,324`-weight transfers fill a block at `2,406` transfers (`7,997,544` weight, `14,522,616` bytes).
   - At genesis (`height == 0`) or the first block of an in-place devnet upgrade, `base_fee_per_kweight_micro = MIN_BASE_FEE_MICRO`. For subsequent blocks (`u128` checked math):
     - If `parent_used == target`: `next_bf = parent_bf`.
     - If `parent_used > target`: `delta = max(1, floor(u128(parent_bf) * u128(parent_used - target) / u128(target) / 8))`; `next_bf = min(MAX_BASE_FEE_MICRO, parent_bf + delta)`.
     - If `parent_used < target`: `delta = floor(u128(parent_bf) * u128(target - parent_used) / u128(target) / 8)`; `next_bf = max(MIN_BASE_FEE_MICRO, parent_bf - delta)`.
4. **Monotonic fee rounding and outcome-aligned tips:**
   Let `eff_rate = min(max_fee_per_kweight_micro, H.base_fee_per_kweight_micro + max_priority_fee_per_kweight_micro)` and `max_fee_atoms = ceil_div_u128(u128(tx_weight) * u128(max_fee_per_kweight_micro), 1_000_000_000)`. Setting `max_fee_rate_cap_micro = 2_000_000_000_000_000` (`MAX_BASE_FEE_MICRO + max_priority_rate_cap_micro`) ensures priority tips stay expressive even at the base-fee ceiling.
   ```text
   fee_burned        = ceil_div_u128(u128(tx_weight) * u128(H.base_fee_per_kweight_micro), 1_000_000_000)
   priority_tip_paid = floor_div_u128(u128(tx_weight) * u128(eff_rate - H.base_fee_per_kweight_micro), 1_000_000_000)
   accepted_fee      = fee_burned + priority_tip_paid
   ```
   On `0x01 = FeeClaimedEffectFailure (tec_*)`, `priority_tip_paid = 0` and only `fee_burned` (`1x` base fee) is charged (`aborted_fee_cap_multiplier = 1`), giving proposers zero profit incentive to reorder transactions to manufacture failures.

### Normative State Transition `Y(sigma, tx)` and `tec_` Precedence

All solvency and balance sums below are promoted to `u128` to prevent `u64` wraparound. Every `0x02` transaction in a valid block must first satisfy **intrinsic block validity**:

1. Phase 1 passed (canonical binary decode, domain tags, `block_height <= expiry_height <= block_height + 302_400`, `amount > 0`, `max_fee_per_kweight_micro >= H.base_fee_per_kweight_micro`, `max_priority_fee_per_kweight_micro <= max_fee_per_kweight_micro`, `max_fee_atoms <= tx.max_total_fee_atoms`, unique `tx_id`, valid ML-DSA-65 signature, `derive_address_v2(pk) == from`).
2. `sender = sigma[from]` exists, `sender.public_key_hash` is either `None` or equals `Some(SHA3-384(pk))`, and `tx.sequence == sender.sequence + 1`.
3. **Intrinsic value solvency:** `u128(sender.balance) >= u128(tx.amount) + u128(max_fee_atoms) + u128(account_reserve_atoms)` (for self-transfers `from == to`, `u128(sender.balance) >= u128(max_fee_atoms) + u128(account_reserve_atoms)` and `u128(sender.balance) >= u128(tx.amount) + u128(max_fee_atoms)`). Any intrinsic failure invalidates the entire block.

Once intrinsic validity holds, Phase 2 evaluates **effect and compliance checks in exact order**:

1. `tec_destination_memo_required` (`0x0103`): `to` differs from `from`, `sigma[to]` exists with `ACCOUNT_FLAG_REQUIRE_MEMO` (managed by the account owner via the existing `account_set` transaction in `asset_transaction`), and `memo` is `None`. Self-transfers are exempt so flagged accounts can submit memo-less RBF cancellations.
2. `tec_insufficient_storage_deposit` (`0x0105`): `to` differs from `from`, `sigma[to]` does not exist, and `u128(sender.balance) < u128(tx.amount) + u128(accepted_fee) + u128(account_storage_deposit_atoms) + u128(account_reserve_atoms)`.
3. `tec_below_account_reserve` (`0x0102`): `to` differs from `from`, `sigma[to]` does not exist, and `tx.amount < account_reserve_atoms` (`10`).
4. `tec_balance_overflow` (`0x0106`): `to` differs from `from`, `sigma[to]` exists, and `u128(sigma[to].balance) + u128(tx.amount) > u128(u64::MAX)`.
5. `tec_precondition_failed` (`0x0104`): any `StatePreconditionV2` check fails (`expected_reserve` compares against `account_reserve_atoms`; `expected_recipient_flags` compares against `0` if `sigma[to]` is absent; `expected_recipient_exists` checks existence; `min_sender_balance_after` compares against the post-transfer sender balance).

**On any failure `1..5` (`0x01 = FeeClaimedEffectFailure`):**
- `sender.balance -= fee_burned` (`1x` base fee burned; `priority_tip_paid = 0`).
- `sender.sequence += 1`.
- If `sender.public_key_hash` is `None`, set `sender.public_key_hash = Some(SHA3-384(pk))`.
- Emit `0x01` receipt with the matching `reason_code`; no other state mutates.

**On success (`0x00 = Accepted`):**
- If `sender.public_key_hash` is `None`, set `sender.public_key_hash = Some(SHA3-384(pk))`.
- `sender.sequence += 1`.
- If `from == to`: `sender.balance -= accepted_fee` (debit and credit of `amount` cancel).
- If `from` differs from `to` and `sigma[to]` exists: `sender.balance -= (tx.amount + accepted_fee)` and `sigma[to].balance += tx.amount`.
- If `from` differs from `to` and `sigma[to]` does not exist: `sender.balance -= (tx.amount + accepted_fee + account_storage_deposit_atoms)` and initialize `sigma[to] = AccountV2 { address: to, balance: tx.amount, sequence: 0, storage_deposit: account_storage_deposit_atoms, public_key_hash: None, flags: 0 }`.
- Emit `0x00` receipt (`reason_code = 0x0000`) recording `fee_charged = accepted_fee`, `fee_burned`, and `priority_tip_paid`.

**Post-execution proposer tips (`ApplyBlockTips`):** Strictly after all user transactions `tx_0..tx_{n-1}` finish, `sigma_final = ApplyBlockTips(sigma_n, sum(priority_tip_paid), proposer_reward_address)` credits total tips to `proposer_reward_address` (read from the parent pre-state validator registry `P(H).state_root`; guaranteed to exist with `>= account_reserve_atoms`, burning overflow beyond `u64::MAX`). Current-block tips cannot be spent intra-block.

**Reserve grandfathering:** If a future `ProtocolConfig` raises `account_reserve_atoms`, existing accounts below the new reserve remain valid to receive deposits, and outbound spends require topping up above the new reserve.

---

## Execution Pipeline, State Commitments, and `ProtocolConfig`

### Four-Stage Execution Pipeline and Mempool Policy

1. **Cheap-checks-first admission and Phase 1 (parallel stateless barrier):**
   - Step 1: Hard byte cap (`raw_bytes.len() <= max_tx_size_bytes`).
   - Step 2: Canonical binary decode (enabled type tag, zero trailing bytes, minimal ULEB128, valid `Option` tags, non-empty `Some` memo).
   - Step 3: Domain checks (`envelope_version == 2`, `chain_id`, `genesis_hash`, `address_namespace_tag`, `transaction_kind_tag`, `signature_algorithm_tag == witness_algorithm_tag`).
   - Step 4: Window, rate, total-fee cap (`max_fee_atoms <= tx.max_total_fee_atoms`), and sibling compliance bounds (`max_freeze_list_type_reads = 2`, `max_freeze_list_address_reads = 4`).
   - Step 5 (mempool only): Local queue caps (`8,192` global, `256` per sender), per-peer rate limits, and rolling stateful precheck (`sender` exists, `public_key_hash` matches, `sequence == expected`, intrinsic value solvency). Local 25% RBF replaces a pending `(from, sequence)` entry when the challenger bids an effective rate `>= ceil_div_u128(old_effective_rate * 125, 100)` and `>= old_effective_rate + 1`, satisfies `max_priority_fee_per_kweight_micro >= old_priority_rate`, and stays within `max_rbf_replacements_per_window = 8`.
   - Step 6 (last): Verify `derive_address_v2(pk) == from` and verify ML-DSA-65 over `signing_preimage_v2`.
   - During block execution, worker threads execute Steps 1–4 and Step 6 in parallel, reject duplicate `tx_id`s, compute `cumulative_weight_used` as a deterministic prefix sum over stateless `tx_weight`, and emit `VerifiedTransferV2` handles.
2. **Phase 1.5 (pipelined parallel storage prefetch):** Immediately after Step 2 canonical decode, worker threads concurrently load all statically known `(from, to)` `AccountV2` records—and fail-closed declared `asset_transaction` read keys—from `crates/storage` into an immutable in-memory block read cache in parallel with Step 6 ML-DSA-65 verification. Undeclared key accesses in `asset_transaction` reject fail-closed so sequential Phase 2 incurs zero synchronous disk I/O.
3. **Phase 2 (single interleaved sequential kernel):** All user envelopes in a block (`0x02`, devnet `0x01`, and sibling `asset_transaction`) execute sequentially in one canonical interleaved block order `tx_0..tx_{n-1}` against the prefetched read cache and an immutable `BlockExecutionContext` snapshotted from parent pre-state `P(H).state_root`, followed by `ApplyBlockTips`. Any `UnchargedRejection` rejects the block immediately. If future protocol versions raise block limits enough to make sequential Phase 2 a bottleneck, parallelization must use pure Block-STM with panic-free wait-free Rust execution, per-incarnation read caching, `(key, bottom)` non-existence tracking, and deferred commit-time `UnchargedRejection` checks validated by a sequential-equivalence differential oracle.
4. **Phase 3 (parallel SMT hashing and deterministic system barrier):** Modified `state_root` SMT branches, `transactions_root`, and `receipts_root` hash in parallel. Locally synthesized epoch-boundary system transitions execute sequentially after `ApplyBlockTips`, forming the complete block transition `Phi(B) = SystemBarrier(ApplyBlockTips(Pi(Gamma(B), B_T)))`. System execution is bounded deterministically by `max_system_tx_weight_per_block = 4,000,000`, `max_system_txs_per_block = 64`, and `max_state_write_bytes_system_tx = 262,144` (isolated from user `block_weight_limit`), committing any overflow queue deterministically into `state_root` domain `0x06` for the next block. `BlockHeader.state_root` commits post-barrier state, and `system_receipts_root` commits any `0xFF` system receipts executed in block `H`.

### Unified Key-Addressed `state_root`, 15-Field `BlockHeader`, and Merkle Trees

1. **Unified 256-bit SHA3-384 Sparse Merkle Trie (`state_root`):**
   - `AccountV2` serializes in BCS little-endian order as `(address: [u8; 32], balance: u64, sequence: u64, storage_deposit: u64, public_key_hash: Option<[u8; 48]>, flags: u32)` (`109` bytes max). Bit `0` of `flags` is `ACCOUNT_FLAG_REQUIRE_MEMO`; bits `1..31` must be `0`.
   - Every consensus state domain commits into one 256-bit binary Sparse Merkle Trie (`O(log N)` incremental updates, native non-existence proofs) keyed by `trie_key = SHA3-384("postfiat.state_key.v2" || 0x00 || domain_tag || raw_key)[0..32]`:
     - `0x01 || address`: `AccountV2`
     - `0x02 || asset_id || address`: regulated issued-asset balances (`pfUSDC`, `NAVCoin`)
     - `0x03 || asset_id || address`: `AssetFreezeStatus`
     - `0x04 || object_id`: escrows and offers (`object_id = SHA3-384("postfiat.object_id.v2" || 0x00 || tx_id || u32_le(creation_index))[0..32]`, carrying monotonic `version: u64` and `last_tx_digest: [u8; 48]`, non-reusable after deletion, enforcing `0x03` freeze checks)
     - `0x05 || validator_id`: active epoch validator registry (`proposer_id -> proposer_reward_address`)
     - `0x06 || u64_be(queue_index)`: pending epoch-boundary system-transition overflow queue (empty outside overflow blocks, ensuring state-syncing nodes reconstruct deferred system work deterministically from `P(H).state_root`)
   - **Normative recursive SMT composition `c(I, d)` (MSB-first bit indexing, single-leaf shortcutting):** Let bit `d` (`0 <= d < 256`) of `trie_key` be `b(k, d) = (k[d / 8] >> (7 - (d % 8))) & 1`.
     - If set `I` is empty: `c({}, d) = SHA3-384("postfiat.smt_empty.v2" || 0x00)`.
     - If `I` holds a single entry `(k, v)`: `c({(k, v)}, d) = SHA3-384("postfiat.smt_leaf.v2" || 0x00 || k || v)` (path-compressed shortcut without hashing remaining empty levels).
     - If `|I| >= 2`: partition `I` into `I_0 = {(k, v) in I : b(k, d) == 0}` and `I_1 = {(k, v) in I : b(k, d) == 1}`, and set `c(I, d) = SHA3-384("postfiat.smt_node.v2" || 0x00 || c(I_0, d + 1) || c(I_1, d + 1))`.
     - The root commitment is `state_root = c(I_all, 0)`.
2. **Canonical 15-field `BlockHeader`, `block_hash`, and validity predicate `V(H)`:**
   - `BlockHeader` serializes in fixed little-endian order: `(protocol_version: u32, height: u64, parent_hash: [u8; 48], block_time_ms: u64, proposer_id: [u8; 32], proposer_reward_address: [u8; 32], base_fee_per_kweight_micro: u64, block_weight_limit: u64, block_weight_used: u64, tx_count: u32, address_bloom: [u8; 256], transactions_root: [u8; 48], receipts_root: [u8; 48], system_receipts_root: [u8; 48], state_root: [u8; 48])`.
   - `address_bloom` is a 2,048-bit (256-byte) Bloom filter formed by bitwise-ORing three 11-bit indices (`u16_be(h[0..2]) & 0x07FF`, `u16_be(h[2..4]) & 0x07FF`, `u16_be(h[4..6]) & 0x07FF`, where `h = SHA3-384("postfiat.bloom.v2" || 0x00 || addr)`) for every `from` and `to` across all user receipts, enabling `O(1)` light-client non-omission filtering without downloading 10–20 MB witness payloads.
   - `block_hash = SHA3-384("postfiat.block_header.v2" || 0x00 || canonical_header_v2_bytes)`.
   - `V(H)` enforces:
     - **Genesis (`height == 0`):** `parent_hash == [0u8; 48]`, `proposer_id == [0u8; 32]`, `proposer_reward_address == [0u8; 32]`, `block_time_ms == genesis_timestamp_ms`, `base_fee_per_kweight_micro == MIN_BASE_FEE_MICRO`, `tx_count == 0`, `block_weight_used == 0`, `address_bloom == [0u8; 256]`, `transactions_root == receipts_root == system_receipts_root == EMPTY_MERKLE_ROOT`, and `state_root` commits the initial `0x05` validator registry with funded reward addresses (`>= account_reserve_atoms`).
     - **Non-genesis (`height > 0`):** `H.height == H_parent.height + 1`, `H.parent_hash == H_parent.block_hash`, `H.block_time_ms > H_parent.block_time_ms`, `H.base_fee_per_kweight_micro == F(H_parent.block_weight_used, H_parent.base_fee_per_kweight_micro)`, and `H.protocol_version == active_epoch_protocol_version`.
     - **Pre-state proposer check:** `H.proposer_id` and `H.proposer_reward_address` must match the `0x05` validator registry committed in the **parent pre-state `P(H).state_root`** (never post-barrier `H.state_root`, keeping epoch validator rotations deterministic).
     - `H.block_weight_limit == ProtocolConfig::block_weight_limit`, `H.tx_count == block.txs.len() <= max_block_tx_count`, `sum(raw_tx_bytes) <= max_block_bytes`, new accounts created `<= max_new_accounts_per_block` (`256`), and per-sender weight `sender_weight[from] <= max_sender_weight_per_block` (`1,000,000`). No per-recipient block weight cap is imposed.
     - When `H.tx_count == 0`: `H.block_weight_used == 0`. When `H.tx_count > 0`: `H.block_weight_used == final_user_receipt.cumulative_weight_used` and `H.block_weight_used <= H.block_weight_limit`.
     - `H.system_receipts_root == EMPTY_MERKLE_ROOT` **if and only if zero `0xFF` system transactions execute in block `H`**.
     - `H.address_bloom`, `H.transactions_root`, `H.receipts_root`, `H.system_receipts_root`, and `H.state_root` match computed values.
3. **Self-sufficient 220-byte Receipts and Index-Bound Merkle Trees:**
   - **Empty root (`EMPTY_MERKLE_ROOT`):** `SHA3-384("postfiat.merkle_empty.v2" || 0x00)`.
   - **`transactions_root` leaves (`0..tx_count`):** `SHA3-384("postfiat.tx_leaf.v2" || 0x00 || u32_le(i) || envelope_type || tx_id || wtx_id)`.
   - **`receipts_root` leaves (`0..tx_count`):** `SHA3-384("postfiat.receipt_leaf.v2" || 0x00 || u32_le(i) || canonical_receipt_bytes)`. For `0x02`, `canonical_receipt_bytes` is the fixed `220`-byte tuple `(envelope_type: u8, tx_id: [u8; 48], status_enum: u8, reason_code: u16, from: [u8; 32], to: [u8; 32], amount: u64, tx_weight_used: u64, cumulative_weight_used: u64, fee_charged: u64, fee_burned: u64, priority_tip_paid: u64, sequence: u64, memo_hash: [u8; 48])`. `memo_hash` equals `[0u8; 48]` when `memo` is `None`, or `SHA3-384("postfiat.memo.v2" || 0x00 || memo_bytes)` when `memo` is `Some` (`1..=512` bytes). Sibling `asset_transaction` envelopes emit typed leaves `<= 256` bytes.
   - **`system_receipts_root`:** Commits all `0xFF` system receipts executed in block `H` (`<= 4,096` B each) using the same index-bound leaf and internal-node hashes.
   - **Canonical `reason_code: u16` registry:** `0x0000 = accepted`, `0x0102 = tec_below_account_reserve`, `0x0103 = tec_destination_memo_required`, `0x0104 = tec_precondition_failed`, `0x0105 = tec_insufficient_storage_deposit`, `0x0106 = tec_balance_overflow`, `0x0107 = tec_state_write_limit_exceeded` (multi-object sibling envelopes), `0x0108 = tec_legacy_account_creation_disabled` (`0x01` devnet bridge only), `0x0101` reserved for v1 historical replay.
   - **Internal nodes and odd-leaf rule:** `SHA3-384("postfiat.merkle_node.v2" || 0x00 || left || right)`; lone trailing nodes promote unchanged, with `u32_le(i)` leaf binding and `H.tx_count` preserving exact position and final-receipt provability.

### Network-Invariant `ProtocolConfig` and Optional Devnet `0x01` Bridge

Every consensus constant maps 1:1 to an immutable `protocol_version` (never varying by `chain_id`). Serialized snapshots exclude `chain_id` and omit `None` fields so adding future `Option<T>` parameters never mutates historical snapshots. Consensus paths use fail-closed getters while historical replay and RPC tooling use non-panicking `*_as_option()` getters. `protocol_version` forbids downgrades, and epoch-boundary upgrades activate via validator capability votes when `yes_stake >= 2f + 1 + ceil(f * buffer_stake_for_protocol_upgrade_bps / 10_000)`.

- **`ProtocolConfig(3)` (Fresh Mainnet Launch Profile):** `address_namespace_tag = 0x02` (32-byte addresses), `enable_v1_bridge = false`, `buffer_stake_for_protocol_upgrade_bps = Some(500)` (`~68.33%` of `3f + 1`), `max_tx_size_bytes = 8,192`, `consensus_max_tx_size_bytes = 12,288`, `max_block_tx_count = 4,096`, `consensus_max_num_txs_in_block = 4,224`, `max_block_bytes = 24,000,000`, `consensus_max_block_bytes = 26,000,000`, `block_weight_limit = 8,000,000`, `max_sender_weight_per_block = 1,000,000`, `max_new_accounts_per_block = 256`, `MAX_BASE_FEE_MICRO = 1_000_000_000_000_000`, `max_priority_rate_cap_micro = 1_000_000_000_000_000`, `max_fee_rate_cap_micro = 2_000_000_000_000_000`, `account_reserve_atoms = 10`, `storage_rate_atoms_per_kib = 250` (`250` atoms per `109`-byte `AccountV2`), `storage_rebate_rate_bps = None` (reserved for the tombstone `account_close` RFC), `max_serialized_receipt_size_bytes = 256`, `max_state_write_bytes_per_tx = 8,192`, `max_state_reads_per_tx = 16`, `max_state_read_bytes_per_tx = 32,768`, `max_expiry_horizon_blocks = 302,400`, `aborted_fee_cap_multiplier = 1`, `max_system_tx_weight_per_block = 4,000,000`, `max_system_txs_per_block = 64`, `max_state_write_bytes_system_tx = 262,144`, `max_serialized_receipt_size_bytes_system_tx = 4,096`, and sibling `asset_transaction` freeze caps `max_freeze_list_type_reads = 2`, `max_freeze_list_address_reads = 4`.
- **`ProtocolConfig(2)` (Isolated In-Place Devnet Sunset Bridge Only):** Applies strictly to existing 20-byte devnets upgrading in place without a genesis reset (`address_namespace_tag = 0x01`, `enable_v1_bridge = true`, `max_tx_size_bytes_v1 = 16,384`, `consensus_max_tx_size_bytes = 20,480`). During the ~14-day devnet sunset, `0x01` enforces tightened pre-hash validation, forbids new-account creation (`0x0108 = tec_legacy_account_creation_disabled`), charges full `+1,000 VERIFY_WEIGHT` (`3,200` weight = `32` atoms at floor), sets `wtx_id = v1_tx_id` in `transactions_root`, caps `0x01` bytes at `25%` of `max_block_bytes` (`6,000,000` B), and follows uniform EIP-1559 and `tec_` rules. Mainnet launches directly on `ProtocolConfig(3)` with zero 20-byte-to-32-byte address migration.

---

## Threat Model, Verification Gates, and Operational Readiness

### Security Analysis and Threat Model

1. **Address collision security:** Truncated 160-bit v1 addresses offer only 80-bit classical collision security, which is weak for funded accounts whose `public_key_hash` remains `None` until first spend. Launching fresh mainnet on 256-bit addresses (`0x02`, `SHA3-384[0..32]`) provides 128-bit classical collision security (birthday bound), 256-bit classical preimage security, and ~85–128-bit quantum margins (depending on quantum collision vs. Grover preimage models) at a cost of just 24 bytes per transaction (`0.44%`).
2. **Hedged re-signing and witness malleability:** Excluding witness bytes from `tx_id` eliminates custody retry ID drift, while `wtx_id` in `transactions_root` binds witnesses inside block headers. Canonical BCS decoding with zero trailing bytes removes parser-differential malleability.
3. **Zero-fee verification stuffing:** Banning `UnchargedRejection` from valid blocks and enforcing cheap structural, expiry, and fee-rate bounds before ML-DSA-65 verification prevents proposers from packing 20+ MB of uncharged signature checks into blocks.
4. **Proposer reordering griefing:** Requiring intrinsic value solvency (`sender.balance >= amount + max_fee_atoms + account_reserve_atoms`) and zero proposer tip on `tec_*` aborts removes any economic incentive for proposers to reorder chained transfers to force failures.
5. **State-trie growth, new-account throttling, and peak bandwidth:** Combining the `250`-atom escrowed storage deposit with `max_new_accounts_per_block = 256` bounds permanent SMT growth independently of base-fee dips. Saturating all 256 new-account slots costs `69,376` atoms/block at placeholder floor rates (`256 * (21 + 250)`), and legitimate onboarding bursts clear via priority-tip ordering among competing account-creating transactions. At a `2–4` second cadence, target fill (`10.38 MB`) equates to `2.60–5.19 MB/s` (`0.22–0.45 TB/day`) and sustained peak fill (`20.77 MB`) equates to `5.19–10.39 MB/s` (`0.45–0.90 TB/day`). Pruning validators therefore retain recent state and block windows while dedicated archival nodes serve full historical data.

### Required Verification Gates and Engineering Workstreams

Before v2 activates on any public network, implementation must pass five gates:

1. **Canonical codec and negative-vector fuzzing (`crates/fuzz_harness`):** Prove encode/decode bijection for `0x01`/`0x02`, `AccountV2`, and `BlockHeader`, plus fail-closed rejection of trailing bytes, non-minimal ULEB128, empty `Some` memos, invalid `Option` tags, and `max_total_fee_atoms` breaches.
2. **Malleability and cold-custody upgrade tests:** Verify hedged ML-DSA-65 re-signing changes `wtx_id` while leaving `tx_id` invariant, witness mutations fail verification, and signed `envelope_version = 2` envelopes survive simulated `ProtocolConfig` epoch upgrades.
3. **SMT `state_root`, header `V(H)`, and `ProtocolConfig` snapshot gates:** Verify `O(log N)` incremental SMT updates across all 5 state domains, pre-state `P(H).state_root` proposer validation across epoch validator rotations, `system_receipts_root` completeness, `220`-byte self-sufficient receipt proofs, and serialized `ProtocolConfig` snapshot immutability.
4. **Fee-law, solvency, RBF, and cold-storage benchmark gates:** Verify block rejection on unfunded or expired transfers, monotonic `ceil_div`/`floor_div` fee rounding, micro-atom `F(H)` symmetry around `target = 4,000,000`, `max_new_accounts_per_block = 256`, `max_sender_weight_per_block = 1,000,000`, `tec_` precedence with `priority_tip_paid = 0`, 25% RBF thresholds, and worst-case cold-storage plus hot-recipient latency benchmarks calibrating `VERIFY_WEIGHT` and `block_weight_limit`.
5. **Lean 4 formal proof extension (`formal/lean/execution-ledger`):** Extend supply conservation, replay rejection, and `tec_` non-replay theorems to cover micro-atom `base_fee` burn, `ApplyBlockTips`, `AccountV2.storage_deposit`, and `expiry_height` exclusion.

**Implementation workstreams:** Delivery spans four parallel engineering tracks gated behind controlled-devnet feature flags prior to external security audit: (1) wire codec, 32-byte addresses, deterministic v2 vectors, and fuzzing (`crates/types`, `crates/crypto_provider`, `crates/fuzz_harness`); (2) per-weight EIP-1559 fee law, `109`-byte `AccountV2`, 256-bit SMT `state_root`, 15-field `BlockHeader`, and Merkle roots (`crates/execution`, `crates/storage`); (3) version-pinned `ProtocolConfig`, epoch capability voting, parallel Phase 1 + Phase 1.5 prefetch, and `8,192`-tx RBF mempool (`crates/node`); and (4) wallet/WASM SDKs, RPC/indexer updates, and Lean 4 model updates.
