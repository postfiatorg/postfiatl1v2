# Pillar 2 — Adversarial Code Review Spec & Audit Inventory

> **Scope:** [Pillar 2 — Message Protocol, FastPay, x402 & Wallet/Explorer Stack](02-message-protocol.md) across `postfiatl1v2`, `tasknode`, `tasknode-apple`, and `postfiatorg.github.io`.
> **Generated:** 2026-11-27 19:03 UTC
> **Purpose:** Identify the exact failure modes most likely to cause **consensus divergence, fund loss / double-pay, cryptographic bypass, wire incompatibility, or XSS/spoofing** in production — plus a complete file-by-file inventory of every Pillar 2 artifact requiring human/adversarial review before mainnet or public devnet-2 rollout.

---

## 1. Highest-Risk Failure Modes (Ranked by Blast Radius × Likelihood)

### P0 — Consensus, Fund Loss, Double-Pay & Wire Breakage

#### 1. **32-Byte vs. 48-Byte (`SHA3-384`) Transaction/Order Hash Drift Across SDKs & x402** *(ACTIVE BUG — OPEN IN `postfiatl1v2#311`!)*
- **Where:**
  - `postfiatl1v2`: `python/postfiat_rpc/message_protocol.py`, `wallet-proxy/message-protocol.js`, `tools/x402-facilitator/facilitator.js`, `tools/x402-facilitator/mcp-client.js`, `tools/x402-facilitator/chain-adapter.js`
  - `tasknode`: `server/l1/message-protocol.js`, `server/l1/fastpay-payout.js`
- **Why it breaks:** `postfiatl1v2` uses **48-byte SHA3-384** transaction and order hashes (`96 hex chars`), while portions of the JS/Python SDKs and x402 facilitator still construct or validate **32-byte** `tx_hash` / `order_hash` / `certificate_digest` fields (open fix in [`postfiatl1v2#311`](https://github.com/postfiatorg/postfiatl1v2/pull/311)). During live Block `1932` x402 verification, `PAYMENT-RESPONSE` emitted a 32-byte `tx_hash` while devnet-2's `tx_id` is 48 bytes.
- **What to review:**
  - Audit every hash-length check (`=== 32` vs `=== 48`) in `message-protocol.js`, `message_protocol.py`, `facilitator.js`, `chain-adapter.js`, and `tasknode/server/l1/message-protocol.js`.
  - Confirm `chain-adapter.js` rejects malformed non-48-byte `tx_id` / `order_hash` values from RPC and passes 48-byte `Buffer`s cleanly to `facilitator.js`.
  - Rebase/merge [`postfiatl1v2#311`](https://github.com/postfiatorg/postfiatl1v2/pull/311) and mirror the exact fix into `tasknode/server/l1/message-protocol.js`.

#### 2. **Task Node FastPay Payout Pool Equivocation & Double-Pay Fallback**
- **Where:** `tasknode`: `server/l1/fastpay-payout.js` (+912 lines), `server/task-review-reward.js` (+72/-11), `server/task-reward-outcome.js` (+11/-1)
- **Why it breaks:** FastPay is an owned-object lane: signing a second conflicting `OwnedTransferOrderV3` on the same `(object_id, version)` locks the object into Byzantine equivocation recovery. Worse, falling back to `payment_v2` before proving the FastPay `order_hash` was *never* certified causes **silent double payouts** of real PFT.
- **What to review:**
  - Verify DB row lock / durable persistence order: `(payout_id, object_id, order_hash, signed_order_bytes)` MUST commit to durable storage **before** sending a single RPC to validators.
  - Simulate a crash right after validator quorum broadcast and before DB completion: confirm restart strictly resubmits/polls the **exact persisted `order_hash`** and never constructs a new order.
  - Verify the `payment_v2` fallback gate: confirm fallback can ONLY trigger after confirming non-certification and rotating/recovering the leased object.
  - Audit fee calculation parity between `fastpay-payout.js` and Rust `crates/execution/src/fees_offer_planning.rs` (`25 + ceil(tx_bytes / 512) + max(0, outputs - inputs) * 1000 + inputs`), especially around 512-byte serialization boundaries (where `#454` just caught a 96-byte `recovery.lock_id` bug!).

#### 3. **L1 Train A FastPay Fee Floor, Backfill Marker & Replay Determinism (`postfiatl1v2#295`)**
- **Where:** `postfiatl1v2`:
  - `crates/execution/src/fees_offer_planning.rs` (+449/-12)
  - `crates/execution/src/owned_transfer.rs` (+151/-11)
  - `crates/execution/src/owned_transfer_recovery.rs` (+151/-6)
  - `crates/storage/src/transactional.rs` (+528/-8)
  - `crates/storage/src/transactional/fastpay_index.rs` (+147/-11)
  - `crates/execution/src/fastswap.rs` (+91/-1) & `crates/node/src/fastswap_service.rs` (+357/-9)
  - `crates/execution/src/nav_vault_asset_execution.rs` (+631/-87)
- **Why it breaks:** Consensus code has zero margin for error — any divergence between validators on minimum FastPay fee rounding, owned-object cap enforcement, activation-height gating, or `account_tx` indexing during upgrade/restart halts or forks the chain.
- **What to review:**
  - **Activation gating:** Confirm pre-activation historical blocks replay cleanly with zero fee/cap rejection, and post-activation blocks deterministically enforce the exact new fee floor.
  - **Integer overflow / rounding:** Audit `tx_bytes.div_ceil(512)` (or `(len + 511) / 512`), `outputs.saturating_sub(inputs).checked_mul(1_000)`, and `checked_add` on max-sized orders (e.g., 2,048 inputs, 4 × 256B memos, zero inputs/outputs).
  - **Owned-object cap & per-account limits:** Verify a malicious actor cannot exhaust memory/disk by creating dust objects across many freshly generated accounts or splitting/merging in a loop.
  - **Backfill marker (`FASTPAY_ORDER_BACKFILL_MARKER` in `transactional.rs`):** Verify downgrade → append blocks → upgrade correctly detects stale `latest_height` marker and re-indexes missed FastPay `order_hash` rows without O(N) re-scan on normal restarts.
  - **FastPay `account_tx` key immutability:** Confirm `fastpay_index.rs` keys strictly on `order_hash` (never `certificate_digest`), handles both `OwnedTransferOrderV3` and `OwnedUnwrapOrderV3`, indexes both sender and all distinct recipients without duplicate rows, and returns identical `tx` / `account_tx` schemas across live and rebuilt nodes.
  - **Fenced certified FastSwap catch-up:** Verify `validate_fastswap_certified_effects` (`allow_fenced_certified: true`) cannot admit a *new* prepare under `StopPrepare`, while allowing lagging validators to apply already-certified CONFIRM effects.

#### 4. **x402 Live JSON-RPC Adapter Wire Schema Mismatch & Consensus/FastPay Settlement Security (`postfiatl1v2#312`)**
- **Where:** `postfiatl1v2`: `tools/x402-facilitator/chain-adapter.js` (+294), `tools/x402-facilitator/facilitator.js` (+1249), `tools/x402-facilitator/server.js` (+85), `tools/x402-facilitator/mcp-client.js` (+343)
- **Why it breaks:** `chain-adapter.js` was tested against mocked JSON-RPC servers (`test_x402_chain_adapter.js`), NOT yet against a live Train A validator JSON-RPC endpoint (`owned_sign_v3` / `owned_apply_v3` / `mempool_submit_signed_payment_v2`). Field-name mismatches (e.g. `order_json` vs `signed_order_json`, `cert_json`, `tx_id` vs `tx_hash`, `block.header.height` vs `height` — which we already saw differ on live `postfiat-node rpc --method tx`!) will fail live settlement or misparse finality.
- **What to review:**
  - Cross-check every RPC request param & response parser in `chain-adapter.js` line-by-line against `crates/node/src/rpc_dispatch.rs` and `docs/runbooks/rpc-method-inventory.json`.
  - **Quorum verification:** Confirm `chain-adapter.js` does NOT blindly trust a single validator's `owned_apply_v3` response without verifying Byzantine threshold (`>= 2f+1`) distinct validator ML-DSA-65 votes against the active `CommitteeRegistry` epoch.
  - **Consensus finality:** Confirm `waitForConsensusFinality` checks `result.confirmed === true` AND `result.receipt?.accepted === true` (a finalized block can contain a *rejected* receipt!).
  - **Multi-replica replay safety:** `FileSpentStore` uses POSIX `O_APPEND` + `fsync` (safe on local disk only — NOT NFS/container ephemeral FS). Confirm production deployment docs/guards fail closed if multiple facilitator replicas don't share a real durable store.
  - **DoS via oversized ML-DSA-65 verification:** Confirm `facilitator.js` enforces strict byte caps and per-IP/per-key rate limits *before* running expensive ML-DSA-65 signature verification or hitting validator RPCs.

---

### P1 — Cryptographic Correctness, Interop & Security Boundaries

#### 5. **Cross-Language Crypto & Serialization Interop (Rust `wallet_wasm` ↔ JS `wallet-proxy` ↔ Python `postfiat_rpc` ↔ `tasknode`)**
- **Where:**
  - `postfiatl1v2`: `crates/wallet_wasm/src/lib.rs`, `unified_kdf.rs`, `nft_signing.rs`, `identity_signing.rs`, `python/postfiat_rpc/message_protocol.py`, `wallet-proxy/message-protocol.js`, `scripts/test-message-protocol-vectors.py`
  - `tasknode`: `server/l1/message-protocol.js`, `server/l1/wire-codec.js`
  - `tasknode-apple`: `core/src/unified_kdf.rs`, `core/src/pq_payments.rs`, `vectors/pq-unified-bip39-kdf.json`
- **Why it breaks:** Right now there are **four separate implementations** of message/wire/KDF code (Rust `wallet_wasm`, JS `wallet-proxy/message-protocol.js`, JS `tasknode/server/l1/message-protocol.js`, Python `python/postfiat_rpc/message_protocol.py`). Live devnet-2 Blocks `1923–1931` only exercised the Python codec + pure-Python crypto (`kyber-py`/`dilithium-py`) — **not yet live Rust/WASM ↔ JS ↔ Python round-trip decryption!**
- **What to review:**
  - **Code duplication drift:** Compare `tasknode/server/l1/message-protocol.js` (+861 lines) against `postfiatl1v2/wallet-proxy/message-protocol.js` (+1837 lines). Does `tasknode`'s copy include the `#310` `openEnvelope()` anchor-binding checks (`sender_pubkey → sender_account`, `expected_chain_id`, `expected_tx_sender`)?
  - **Domain separation & endianness:** Verify identical byte strings (`postfiat-l1-v2/message-envelope/v1`, `postfiat-l1-v2/message-aad/v1`, `postfiat-l1-v2/xwing-wrap/v1`, `postfiat-l1-v2/message-key/v1`, `postfiat-l1-v2/message-key-bind/v1`) and big-endian `uint32` length prefixes across Rust, JS, and Python.
  - **X-Wing combiner order:** Verify `SHA3-256(ss_MLKEM || ss_X25519 || ct_X25519 || pk_X25519 || 0x5c2e2f2f5e5c)` matches `draft-connolly-cfrg-xwing-kem` official test vectors identically in Rust, JS (`@noble/post-quantum`), and Python.
  - **Unified BIP-39 KDF parity:** Confirm `crates/wallet_wasm/src/unified_kdf.rs` and `tasknode-apple/core/src/unified_kdf.rs` produce byte-identical ML-DSA-65, X-Wing, Nostr, and PFSH03 keys from the same mnemonic across all 5 golden vectors.
  - **WASM memory / zeroization:** Check `crates/wallet_wasm` zeroizes secret key seeds and CEKs (`zeroize`) and never panics (`unwrap()`) on untrusted wire bytes from browser JS.

#### 6. **Explorer XSS, Oversize Payload DoS & `"Task reward"` Badge Spoofing**
- **Where:** `postfiatorg.github.io`: `static/explorer/explorer.js` (+659/-48), `static/explorer/explorer-contracts.js` (+330), `tests/explorer-contracts.test.mjs` (+163)
- **Why it breaks:** The explorer renders **arbitrary untrusted on-chain memos and IPFS envelopes** in every visitor's browser.
- **What to review:**
  - **Zero `innerHTML` injection:** Audit every DOM sink in `explorer.js` and `explorer-contracts.js` for unescaped text, `javascript:` / `data:` URLs in IPFS/NFT links, or SVG rendering.
  - **`"Task reward"` badge pinning:** Verify the `"Task reward"` badge renders **ONLY** when (a) envelope raw-byte ML-DSA-65 signature verifies, (b) `derive_account_address(sender_pubkey) == header.sender_account == tx.from`, AND (c) `sender_pubkey` matches the **hardcoded/pinned official Task Node payout public key** (not merely `schema_name == "pf.reward.v1"`!).
  - **Size & timeout caps:** Verify IPFS fetches enforce a hard 1 MiB streaming cap (not just `Content-Length`), abort slow gateways, verify CIDv1 `raw` hash before decoding, and cap recursive/multipart rendering.

#### 7. **Mac App `make_private.rs` Crash-Recovery & Direct-RPC Trust Boundary (`tasknode-apple#40`)**
- **Where:** `tasknode-apple`: `core/src/make_private.rs` (+899), `core/src/validator_rpc.rs` (+962), `core/src/session.rs` (+304), `mac/Sources/V2/V2MessagesView.swift` (+198), `mac/Sources/V2/PqPrivateView.swift` (+359)
- **Why it breaks:** One-click *Make private* chains a FastPay unwrap/transfer into a `PFSH03` shield transaction. A crash or network drop mid-state-machine can strand funds or leave the local vault out of sync; a bad RPC endpoint could feed forged quorum headers or deanonymize shielded submission.
- **What to review:**
  - **State-machine idempotency (`make_private.rs`):** Audit every state transition on crash/restart — verify funds cannot be double-unwrapped or lost if Step 1 succeeds and Step 2 fails.
  - **Quorum verification (`validator_rpc.rs`):** Confirm `validator_rpc.rs` checks distinct validator IDs from the pinned genesis/epoch committee (rejecting duplicate votes from the same validator) and never falls back silently to the Task Node relay without explicit opt-in.
  - **Leak-capture coverage:** Confirm `V2MessagesView.swift` never transmits decrypted message plaintexts, X-Wing secret keys, or unauthenticated `recipient_key_id` watchlists to Task Node unintentionally.

---

### P2 — Operational, Privacy & Spec Hygiene Risks

#### 8. **Protobuf Canonical Ordering & Unknown-Field Strictness**
- **Where:** `python/postfiat_rpc/message_protocol.py`, `wallet-proxy/message-protocol.js`, `tasknode/server/l1/message-protocol.js`
- **Review:** Verify `enforce_canonical_order=True` rejects duplicate tags, out-of-order field numbers, non-minimal varints, trailing garbage bytes, and >256-byte `pf.ptr` v5 memos consistently across all implementations. Confirm unknown fields in `Header` / `Pointer` behave per spec (fail closed on `Pointer`, forward-compat or reject per version rule on `Header`).

#### 9. **`SEALED` Mode Metadata Hygiene & `MessageKeyBinding` Directory Trust**
- **Where:** `wallet-proxy/message-protocol.js`, `python/postfiat_rpc/message_protocol.py`, `tasknode/server/l1/message-protocol.js`, `mac/Sources/V2/V2MessagesView.swift`
- **Review:**
  - Confirm `SEALED` senders omit `recipient_account` AND default to empty/randomized `thread_id` and `reply_to_cid` (with self-payment anchor `from == to`), preventing cleartext header linkage.
  - Confirm clients cross-check Task Node's onboarding `MessageKeyBinding` against on-chain `identity_set` once published, and verify `key_epoch` monotonicity (preventing silent downgrade to an older compromised X-Wing key).

#### 10. **Async IPFS Pinning Outbox Durability & CID-Checked Upload Endpoint**
- **Where:** `tasknode/server/l1/fastpay-payout.js`, `tasknode/server/context-ipfs.js`, `ops/nostr-relay/write-policy.py`
- **Review:**
  - Verify Task Node's pinning outbox retries with exponential backoff across server restarts without dropping envelopes, and that any browser-facing pin proxy checks authentication + `<= 1 MiB` + exact CIDv1 `raw` match + rate limits (preventing free-storage abuse).
  - Audit `ops/nostr-relay/write-policy.py` (+243 lines) for command injection, malformed JSON crashes, and allowlist bypass.

#### 11. **Non-Constant-Time Crypto Usage Boundaries**
- **Where:** `python/postfiat_rpc/message_protocol.py` (uses caller-supplied callbacks; test harness uses pure-Python `kyber-py`/`dilithium-py`), `wallet-proxy/message-protocol.js` (`@noble/post-quantum`)
- **Review:** Confirm zero production servers or wallets invoke pure-Python `kyber-py`/`dilithium-py` on real funds/messages; document and enforce Rust/WASM (`crates/wallet_wasm`) or hardened native Rust (`pf_app_core`) for production secret-key operations.

#### 12. **Pillar 2 Spec ↔ Code Drift (`docs/specs/message-protocol-v1.md`)**
- **Where:** `docs/specs/message-protocol-v1.md`, `proto/postfiat/message/v1/message.proto`, `python/postfiat_rpc/proto/postfiat/message/v1/message.proto`
- **Review:** Confirm CI enforces byte-for-byte equality between canonical `proto/postfiat/**` and bundled `python/postfiat_rpc/proto/postfiat/**` (so `#310`-style bundled proto drift can never happen again).

---

## 2. Complete Inventory of Everything That Needs to Be Reviewed

### Repo A — `postfiatorg/postfiatl1v2`

| Priority | PR & Status | Files (+lines/-lines) | What to Review |
| :---: | --- | --- | --- |
| **P0** | **[`#295`](https://github.com/postfiatorg/postfiatl1v2/pull/295)** *(in final CI; `#302` merged in)* | `crates/execution/src/fees_offer_planning.rs` (+449/-12)<br>`crates/execution/src/owned_transfer.rs` (+151/-11)<br>`crates/execution/src/owned_transfer_recovery.rs` (+151/-6)<br>`crates/storage/src/transactional.rs` (+528/-8)<br>`crates/storage/src/transactional/fastpay_index.rs` (+147/-11)<br>`crates/node/src/fastpay_recovery_node.rs` (+67/-9)<br>`crates/node/src/rpc_dispatch.rs` (+95/-0)<br>`crates/node/src/account_tx_disk_index.rs` (+8/-5)<br>`crates/types/src/account_owned_asset_types.rs` (+90/-0)<br>`crates/execution/src/fastswap.rs` (+91/-1) & `crates/node/src/fastswap_service.rs` (+357/-9)<br>`crates/execution/src/nav_vault_asset_execution.rs` (+631/-87) | Activation-height gating; Sui-style FastPay fee math & overflow; owned-object cap spam bounds; `order_hash` `account_tx`/`tx` indexing & height-bound backfill marker; fenced certified FastSwap catch-up; multi-series trustline prune |
| **P0** | **[`#311`](https://github.com/postfiatorg/postfiatl1v2/pull/311)** *(OPEN — fix PR!)* | `python/postfiat_rpc/message_protocol.py` (+26/-4)<br>`wallet-proxy/message-protocol.js` (+26/-1)<br>`tools/x402-facilitator/facilitator.js` (+5/-5)<br>`tools/x402-facilitator/mcp-client.js` (+2/-2)<br>`docs/specs/message-protocol-v1.md` (+2/-2) | **Resolve 32B vs 48B SHA3-384 hash-length drift** across Python SDK, JS SDK, and x402 facilitator; rebase onto `main` (which now has `#310` & `#312`) and merge |
| **P0** | **[`#312`](https://github.com/postfiatorg/postfiatl1v2/pull/312)** *(MERGED)* | `tools/x402-facilitator/chain-adapter.js` (+294)<br>`tools/x402-facilitator/server.js` (+18/-5)<br>`tools/x402-facilitator/test_x402_chain_adapter.js` (+222) | Live JSON-RPC param/response schema parity against `rpc_dispatch.rs`; Byzantine quorum check on `owned_sign_v3`; `receipt.accepted === true` finality check; 48-byte hash handling |
| **P1** | **[`#289`](https://github.com/postfiatorg/postfiatl1v2/pull/289)** + **[`#310`](https://github.com/postfiatorg/postfiatl1v2/pull/310)** *(MERGED)* | `python/postfiat_rpc/message_protocol.py` (+2060)<br>`wallet-proxy/message-protocol.js` (+1837)<br>`tools/x402-facilitator/facilitator.js` (+1249)<br>`tools/x402-facilitator/mcp-client.js` (+343)<br>`tools/x402-facilitator/test_x402_refusals.js` (+1090)<br>`ops/nostr-relay/write-policy.py` (+243) & `verify_relay.py` (+300) | Protobuf canonicality; X-Wing combiner + AAD domain separation; `open_envelope()` / `openEnvelope()` anchor-binding defaults; x402 rate limiting, spent-store atomicity, committee rotation; Nostr relay write-policy injection safety |
| **P1** | **[`#303`](https://github.com/postfiatorg/postfiatl1v2/pull/303)** *(MERGED)* | `crates/wallet_wasm/src/lib.rs` (+638)<br>`crates/wallet_wasm/src/unified_kdf.rs` (+699)<br>`crates/wallet_wasm/src/nft_signing.rs` (+1046)<br>`crates/wallet_wasm/src/identity_signing.rs` (+962)<br>`crates/wallet_wasm/src/pillar78_builders.rs` (+718)<br>`crates/wallet_wasm/src/w3_signing_tests.rs` (+1097) | Constant-time crypto & secret zeroization; no `unwrap()` panics on untrusted JS input; byte-for-byte parity of `envelope_signing_preimage`, `derive_message_key_seed`, and FastPay v3 signing against JS/Python/L1 Rust |
| **P2** | **[`#288`](https://github.com/postfiatorg/postfiatl1v2/pull/288)** *(MERGED)* | `proto/postfiat/message/v1/message.proto` (+391)<br>`proto/postfiat/governance/v1/packet.proto` (+324)<br>`proto/postfiat/nft/v1/metadata.proto` (+190)<br>`docs/specs/message-protocol-v1.md` (+539)<br>`scripts/test-message-protocol-vectors.py` (+2401) | Proto field numbers & wire backward-compatibility; 256-byte worst-case memo ceiling; ensure bundled `python/postfiat_rpc/proto/` cannot drift from `proto/` |

### Repo B — `postfiatorg/tasknode`

| Priority | PR & Status | Files (+lines/-lines) | What to Review |
| :---: | --- | --- | --- |
| **P0** | **[`#450`](https://github.com/postfiatorg/tasknode/pull/450)** *(MERGED; `#454` merged in)* | `server/l1/fastpay-payout.js` (+912)<br>`server/l1/fastpay-payout.test.mjs` (+905)<br>`server/task-review-reward.js` (+72/-11)<br>`server/task-reward-outcome.js` (+11/-1)<br>`server/l1/history.js` (+56) | Crash-safe payout pool leasing; zero equivocation on restart; zero double-pay `payment_v2` fallback; exact Sui-style fee parity with L1 `#295` including `recovery.lock_id` & memo byte length; durable async IPFS pin outbox |
| **P1** | **[`#450`](https://github.com/postfiatorg/tasknode/pull/450)** *(MERGED)* | `server/l1/message-protocol.js` (+861)<br>`server/l1/wire-codec.js` (+246)<br>`server/l1/fixtures/fastpay-owned-transfer-v3-vector.json` (+58) | Drift check vs. `postfiatl1v2/wallet-proxy/message-protocol.js` (verify `#310` anchor binding & `#311` 48-byte hash fixes are ported!); verify Task Node is added as reader ONLY on Task Node lifecycle/reward schemas |

### Repo C — `postfiatorg/tasknode-apple`

| Priority | PR & Status | Files (+lines/-lines) | What to Review |
| :---: | --- | --- | --- |
| **P1** | **[`#40`](https://github.com/postfiatorg/tasknode-apple/pull/40)** *(MERGED; `#41` merged in)* | `core/src/make_private.rs` (+899)<br>`core/src/validator_rpc.rs` (+962)<br>`core/src/unified_kdf.rs` (+468)<br>`core/src/session.rs` (+304/-1) & `core/src/session/pq.rs` (+39/-6)<br>`core/src/pq_payments.rs` (+28/-9)<br>`mac/Sources/V2/V2MessagesView.swift` (+198)<br>`mac/Sources/V2/PqPrivateView.swift` (+359/-3) | `make_private.rs` crash/restart idempotency; `validator_rpc.rs` distinct-validator quorum check & zero silent fallback to Task Node relay; `unified_kdf.rs` vector parity with `wallet_wasm`; `V2MessagesView.swift` local-only decryption & key isolation |

### Repo D — `postfiatorg/postfiatorg.github.io`

| Priority | PR & Status | Files (+lines/-lines) | What to Review |
| :---: | --- | --- | --- |
| **P1** | **[`#56`](https://github.com/postfiatorg/postfiatorg.github.io/pull/56)** + **[`#57`](https://github.com/postfiatorg/postfiatorg.github.io/pull/57)** *(MERGED & LIVE)* | `static/explorer/explorer.js` (+659/-48)<br>`static/explorer/explorer-contracts.js` (+330)<br>`tests/explorer-contracts.test.mjs` (+163)<br>`docs/explorer-spec.md` (+13/-2) | XSS / DOM sink audit on untrusted memos & IPFS bodies; pinned Task Node pubkey check for `"Task reward"` badge; 1 MiB streaming cap & CID hash check before decode; abuse denylist enforcement |
| **P2** | **[`#62`](https://github.com/postfiatorg/postfiatorg.github.io/pull/62)** + **[`#63`](https://github.com/postfiatorg/postfiatorg.github.io/pull/63)** *(MERGED & LIVE)* | `content/blog/post-quantum-messaging-fastpay-x402.md`<br>`static/evidence/message-protocol/devnet2-live-verification-20261127.json` | Verify every published claim, tx hash, CID, PR status, and limitation matches ground truth after `#295` merges and "What Ships Next" is replaced |

---

## 3. Mandatory Pre-Rollout Verification Matrix (Sign-Off Gates)

Before enabling FastPay payouts or x402 in production on `postfiat-wan-devnet-2` / mainnet, the reviewer should require passing proof for each gate:

- [ ] **G1 · 48-Byte Hash Unification:** Rebase & merge `postfiatl1v2#311`, mirror into `tasknode/server/l1/message-protocol.js`, and assert `tx_hash.length === 48` & `order_hash.length === 48` in `PAYMENT-RESPONSE` and all SDKs.
- [ ] **G2 · Cross-Runtime Crypto Matrix (3×3):** Encrypt + sign an envelope in **each** of Rust (`wallet_wasm`), JS (`wallet-proxy`), and Python (`postfiat_rpc`), and verify + decrypt it in **all three** (including `PRIVATE`, `SEALED`, `PUBLIC`, and 3-chunk `Manifest`).
- [ ] **G3 · Live Train A FastPay RPC Interop:** Deploy `#295` to devnet-2, then run `tools/x402-facilitator/chain-adapter.js` (`X402_MODE=production`) against **live** validator JSON-RPC (`owned_sign_v3` → `owned_apply_v3` → `account_tx` by `order_hash`) — zero mocks.
- [ ] **G4 · Task Node Payout Crash-Injection Test:** Kill `fastpay-payout.js` mid-flight after validator broadcast and verify restart recovers the exact `order_hash` with zero equivocation and zero double payout.
- [ ] **G5 · Explorer Spoofing & XSS Red-Team:** Submit an outsider-signed `pf.reward.v1` message containing `<img src=x onerror=alert(1)>` on devnet-2; verify Explorer renders it as generic *Private message* (NO `"Task reward"` badge) and executes zero script.
- [ ] **G6 · Mac App Direct-RPC Leak Capture:** Run `tasknode-apple` leak-capture suite with `V2MessagesView` + *Make private* active; confirm zero plaintext, secret key, or proof witness leaves the Mac to Task Node.
