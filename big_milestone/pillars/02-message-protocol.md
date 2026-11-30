# Pillar 2 — Message Protocol Spec

> **Status:** **PILLAR 2 EFFECTIVELY COMPLETE (Gates 1, 3, and 4 DONE & LIVE; live 6/6 `train-a-r8` WAN FastPay v3 + x402 + `K = 8` pool verification DONE across 19 blocks `2016–2035`)!** All M1–M6 code + all review blockers merged on `main` across all 4 repos (`l1#288–#319`, `tasknode#450/#454/#457/#458`, `tasknode-apple#40–#43`, `site#56–#87`), PLUS `train-a-r8` (`postfiatl1v2#328`, commit `1779951c8`, open for merge into `main`) deployed 6/6 on `postfiat-wan-devnet-2` eliminating all hot-path `redb` opens (`0` opens / `0` cache misses across `1,370` RPCs) and post-block TLS reconnects (`300 s` idle timeout). **Two TIH-optimized blog posts** (`86.67` & `85.17` avg) + `/docs/fastpay/` + `/agents/fastpay.md` + `/docs/message-protocol/` are LIVE on `postfiat.org`. *Only remaining sign-off:* merge `postfiatl1v2#328` onto `main` + quick Founder UAT check of a live Task Node FastPay payout & Explorer `"Task reward"` badge.
>
> **Outcome:** [B · A production-ready new chain](../README.md#three-outcomes) — the standard way humans, wallets, and AI agents exchange verifiable public or private messages and sub-second FastPay/x402 payments on Post Fiat. Pillars 1, 4, 6, 7, and 8 all build on top of this format.
>
> **Adversarial Review Spec & Results:** [02-message-protocol-review-spec.md](02-message-protocol-review-spec.md) · [02-message-protocol-review-results.md](02-message-protocol-review-results.md)

## Current Status Report (2026-11-28 17:00 UTC)

| Gate 1 · Code / Executed | Gate 2 · Founder UAT | Gate 3 · Docs | Gate 4 · Blog Post |
| --- | --- | --- | --- |
| **DONE — 100% M1–M6 + Review Blockers MERGED ON `main`, PLUS `train-a-r8` LIVE 6/6** (`l1#288–#319`, `l1#328` open to merge; `tasknode#450/#454/#457/#458`; `apple#40–#43`; `site#56/#57/#81/#85/#86/#87`) | **Live 6/6 Devnet-2 E2E Verified (Blocks `1923–1933` messaging + Blocks `2016–2035` `train-a-r8` WAN FastPay v3 / x402 / `K=8` pool);** ready for quick Founder UAT sign-off on Task Node payout + Explorer badge | **DONE — LIVE on `postfiat.org`** (`/docs/message-protocol/`, `/docs/fastpay/`, `/agents/fastpay.md`, `/llms.txt` + L1 MkDocs in `l1#328`) | **DONE — 2 TIH-OPTIMIZED POSTS LIVE on `postfiat.org`** (`/blog/post-quantum-messaging-fastpay-x402/` + `/blog/sub-second-post-quantum-fastpay-x402/` + `r8` evidence JSON) |

- **Live 3-Continent WAN FastPay v3 & x402 Verification (`train-a-r8`, DONE — Blocks `2016–2035`, 6/6 converged!):**
  - Deployed `train-a-r8` (`postfiatl1v2#328`, commit `1779951c8`, binary SHA-256 `d793d289…`) to all 6 live validators on `postfiat-wan-devnet-2` (`MANIFEST_OK` 6/6): atomic post-block `fastpay_ledger_snapshot.v1.json` sidecar, commit-time WAL pruning (`prune_fastpay_speculative_wal_after_block_commit`), synchronized single-per-tip pre-warmer under `lock_ordered_commit()`, and `FASTPAY_V2_IDLE_READ_TIMEOUT_SECS = 300`.
  - **132 measured payments across 19 live consensus blocks (`2016 → 2035`), `0` hot-path `redb` opens, `0` cache misses across `1,370` server RPCs, `0` retries, `0` unconfirmed certs, `0` full-history scans:**
    - Co-located `validator-2` (`~2 ms` RTT): `owned_sign_v3` **`11.7 ms` p50 / `18.3 ms` p95** (down `19.3×` from `352.3 ms` p95).
    - Direct 1-RTT (`N = 50`, 7 blocks): **`273.0 ms` p50 / `306.6 ms` p95** (down `12.3×` from `3,777.6 ms` p95).
    - Direct 2-RTT (`N = 50`, 7 blocks): **`563.8 ms` p50 / `596.0 ms` p95** (down `7.2×` from `4,288.8 ms` p95).
    - Full x402 `402 → 200` 1-RTT (`N = 50`, 7 blocks): **`321.7 ms` p50 / `350.2 ms` p95** (down `4.3×` from `1,510.0 ms` p95).
    - Concurrent `OwnedObjectPool` x402 burst (`K = 8` parallel × 4 waves = `32` calls): **`9.33 calls/s` mean** (`851.4 ms` p50 wave wall-clock, `32/32` OK).
  - Public evidence JSON: [`/evidence/message-protocol/devnet2-wan-fastpay-x402-20261128-r8.json`](https://postfiat.org/evidence/message-protocol/devnet2-wan-fastpay-x402-20261128-r8.json).
- **Live On-Chain Devnet-2 Messaging Verification (DONE — Blocks `1923–1933`, 6/6 validator consensus!):**
  - Built & funded the standalone Python Message Protocol Test Environment (`pf-message-test-env` at `/home/postfiat/repos/postfiat-message-test-env`) with 4 real funded `postfiat-wan-devnet-2` ML-DSA-65 wallets (Alice, Bob, Charlie, Eve — `0.200000 PFT` each), real FIPS 203 ML-KEM-768 + X25519 (X-Wing), real XChaCha20-Poly1305 AEAD, and real FIPS 204 ML-DSA-65 signing.
  - **Blocks `1923–1931` (9 live `payment_v2` messaging txs + 9 SDK-enforced negative controls):** 1-to-1 PRIVATE (`1923`), multi-recipient GROUP (`1924`), 3-sender threaded conversation (`1925–1926`), SEALED direct (`1927`), PUBLIC signed (`1928`), 320 KiB 3-chunk encrypted Manifest (`1929`), threaded SEALED self-payment (`1930`), clean zero-metadata SEALED self-payment (`1931`), exact 9-tx balance reconciliation (`800,000 → 799,801 = 199 atoms` burned), and 9/9 negative controls inside `open_envelope()` + manifest codec.
  - **Blocks `1932–1933`:** Live `payment_v2` x402 `402 → pay → 200 → 400/409` (`1932`) + hardened blinded `SEALED` with `cek_commitment` and rotated `epoch 1` (`1933`).
- **Merged on `main` (DONE!):**
  - ✅ [postfiatl1v2#288](https://github.com/postfiatorg/postfiatl1v2/pull/288) (`#300`), [#289](https://github.com/postfiatorg/postfiatl1v2/pull/289) (`#301`), [#295](https://github.com/postfiatorg/postfiatl1v2/pull/295) (`#302` Train A), [#303](https://github.com/postfiatorg/postfiatl1v2/pull/303), [#310](https://github.com/postfiatorg/postfiatl1v2/pull/310), [#312](https://github.com/postfiatorg/postfiatl1v2/pull/312), [#316](https://github.com/postfiatorg/postfiatl1v2/pull/316), [#317](https://github.com/postfiatorg/postfiatl1v2/pull/317), [#318](https://github.com/postfiatorg/postfiatl1v2/pull/318), [#319](https://github.com/postfiatorg/postfiatl1v2/pull/319) — Full L1 Train A + Protobuf SDKs + `wallet_wasm` + native x402 facilitator + review gates.
  - ✅ [tasknode#450](https://github.com/postfiatorg/tasknode/pull/450) (`#454`), [#457](https://github.com/postfiatorg/tasknode/pull/457), [#458](https://github.com/postfiatorg/tasknode/pull/458) — Durable Postgres FastPay payout store, atomic leasing, and first-pin outbox.
  - ✅ [tasknode-apple#40](https://github.com/postfiatorg/tasknode-apple/pull/40) (`#41`), [#42](https://github.com/postfiatorg/tasknode-apple/pull/42), [#43](https://github.com/postfiatorg/tasknode-apple/pull/43) — Native Mac `V2MessagesView.swift` & crash-safe FastPay → PFSH03 *Make private*.
  - ✅ [postfiatorg.github.io#56](https://github.com/postfiatorg/postfiatorg.github.io/pull/56), [#57](https://github.com/postfiatorg/postfiatorg.github.io/pull/57), [#81](https://github.com/postfiatorg/postfiatorg.github.io/pull/81), [#85](https://github.com/postfiatorg/postfiatorg.github.io/pull/85), [#86](https://github.com/postfiatorg/postfiatorg.github.io/pull/86), [#87](https://github.com/postfiatorg/postfiatorg.github.io/pull/87) — Explorer panel, `/docs/fastpay/`, `/agents/fastpay.md`, `/docs/message-protocol/`, `/llms.txt`, and both live TIH-optimized blog posts.
- **Open follow-up PR (ready to merge onto `main`):**
  - [postfiatl1v2#328](https://github.com/postfiatorg/postfiatl1v2/pull/328) — `train-a-r8` FastPay zero-`redb` hot-path + `300 s` persistent TLS 1.3 Protobuf v2 + MkDocs/handoff docs (already deployed 6/6 on `postfiat-wan-devnet-2`; supersedes `#325`).
- **Remaining:** Merge `#328` onto `main` (close superseded `#325`), and run a quick Founder UAT sign-off on a live Task Node FastPay reward payout + Explorer `"Task reward"` badge.

---

## What this pillar is (in plain English)

Today, Post Fiat's message pointers (`pf.ptr` v4) are hand-encoded on the old chain with no single `.proto` source of truth, and their encryption (X25519) is not post-quantum. This pillar standardizes machine-native messaging on `postfiatl1v2`:

1. **One strict format:** Every message is encoded in **protobuf** *(a compact, strict binary format so JS, Python, and Rust apps produce and read identical bytes)*, wrapped in a signed envelope, saved to **IPFS** *(producing a deterministic fingerprint called a CID)*, and linked from a transaction memo (`pf.ptr` v5).
2. **Post-quantum encryption by default:** Private messages use **X-Wing** *(a hybrid of classical X25519 + post-quantum ML-KEM-768, the modern IETF standard: only ~32 extra bytes per recipient, safe even if a flaw were ever found in lattice math)*.
3. **FastPay speed + Sui-style fee discipline:** Task Node reward payouts move to **FastPay** (~200ms finality) with encrypted `pf.reward.v1` memos by default. Pinning to IPFS runs in parallel so it never slows down payments. FastPay adds a small non-zero fee + per-new-object fee (modeled on Sui's computation + storage model) so spam and object bloat cannot be done for free.
4. **Readable block explorer (zero key risk):** The block explorer decodes public messages in place and shows a clean `"Task reward"` badge on encrypted Task Node payouts — decryption always happens locally in the user's wallet or Mac app, never on the explorer.
5. **Agent payments via x402 (+ thin MCP helper):** APIs can reply `402 Payment Required`, an AI agent pays in ~200ms over FastPay (or PFUSDC on the main lane), and the server immediately unlocks the response.

## How messages & x402 flow

```mermaid
flowchart LR
    subgraph Client
      A["Message body<br/>(protobuf or canonical JSON)"] --> B{Private?}
      B -- yes --> C["Encrypt to readers<br/>X-Wing (X25519 + ML-KEM-768)<br/>+ XChaCha20-Poly1305"]
      B -- no --> D[Plain body]
      C --> E["Signed Envelope pf.msg.v1<br/>(ML-DSA-65)"]
      D --> E
      E --> F["Compute IPFS CIDv1 locally"]
    end
    F --> G["Memo pf.ptr v5 (<=256 bytes)"]
    G --> H["FastPay transfer / payment_v2 / issued_payment_v2"]
    H --> I[(postfiatl1v2)]
    E -. async pin .-> P[(IPFS)]
    E -. optional direct handoff .-> R[Recipient]
    I --> J["account_tx + Explorer Indexer"]
    P --> J
    J --> K["Explorer Message Panel<br/>(Verified sender / Task reward badge)"]
    K -.->|Open in wallet| L["Local Wallet / Mac App<br/>decrypts locally"]
```

```mermaid
sequenceDiagram
    participant C as AI Agent / Client
    participant S as API Server (x402)
    participant V as FastPay Validators
    C->>S: HTTP request
    S-->>C: 402 Payment Required (price, payee, request hash, nonce)
    C->>C: Sign FastPay transfer with request hash in memo
    C->>S: Retry request with PAYMENT-SIGNATURE header
    S->>V: Collect quorum votes & apply FastPay transfer (~200ms)
    S-->>C: 200 OK + PAYMENT-RESPONSE (certificate digest)
```

## Locked-in design decisions

- **FastPay fees & object bloat (modeled on Sui):** On Sui, fees split into **computation + storage deposit − 99% storage rebate** when objects are merged or deleted, keeping transfers tiny (~$0.001) while making object-splitting spam expensive. For `postfiatl1v2` FastPay:
  - **Ship in v1:** Enforce a small non-zero FastPay fee (`base + per_512_bytes`, matching `payment_v2` at ~25 atoms = `0.000025 PFT` per message) **plus** a per-new-object fee whenever a transfer creates net-new owned objects, and raise the chain-wide owned-object cap above 100,000. Merging payouts pays only the tiny base fee.
  - **Future upgrade (v2):** Add Sui-style refundable storage deposits (99% rebate on merge/unwrap) if owned-object volume warrants it.
- **IPFS pinning responsibility:** **Task Node pins all Task Node traffic, Pillar 1 governance packets, and Post Fiat NFT metadata.** Outside developers and third-party apps pin their own traffic (or pay a pinning service via x402).
- **Task Node payout visibility:** **Private (not Sealed).** The body is encrypted so task details stay confidential, while the block explorer shows a clean `"Task reward"` badge and CID so real network activity is visible.
- **Shielded (`PFSH03`) payments & memos:** Keep the live `PFSH03` shielded pool clean in v1 **without modifying its ZK circuit** (optional private notes travel off-chain via Hive/Nostr). Adding an encrypted memo directly inside `PFSH03` note ciphertexts is reserved as a clean v2 upgrade.
- **Agent payment integrations:** Target **x402** first (PFT over FastPay for sub-second speed, PFUSDC on the consensus lane as fallback), operate a Post Fiat facilitator so builders can integrate immediately, and publish a thin **MCP payment wrapper** on top.
- **Engineering defaults locked in:**
  - Post-quantum encryption suite: **X-Wing (X25519 + ML-KEM-768)**. Old X25519 payloads remain readable for legacy history once a user imports their old-chain seed.
  - Pure messages (no value sent to someone else): **FastPay self-transfer** or **`payment_v2` self-payment** (no new chain tx type required).
  - Body encoding: **Protobuf by default**, with `CANONICAL_JSON` (RFC 8785) supported for human-readable artifacts like Pillar 1 governance packets and Pillar 4 NFT JSON views.
  - Schema registry: Core schemas live in `postfiatl1v2/proto/pf/...`; anyone can also publish custom schemas permissionlessly using `schema = 1` + full schema name.
  - Explorer public content: Decode public bodies automatically (all text escaped, zero script execution, media loaded on click) with an operator abuse denylist.

## What exists today

| Piece | Current state | Where |
|---|---|---|
| `pf.ptr` v4 pointers | Live on the **old** chain, hand-encoded (no canonical `.proto`; `pf_ptr_v1.proto` in explorer uses a different layout). Uses uppercase hex, which `postfiatl1v2` rejects | [`server/pftl-pointer.js`](https://github.com/postfiatorg/tasknode/blob/main/server/pftl-pointer.js), [`pointers.py`](https://github.com/postfiatorg/tasknode/blob/main/reference_clients/python/tasknode_pftl/pointers.py) |
| Payload encryption | Classical X25519 + XChaCha20-Poly1305 (not post-quantum), no sender signature, leaks plaintext SHA-256, and includes Task Node as a reader on every payload | [`server/task-payloads.js`](https://github.com/postfiatorg/tasknode/blob/main/server/task-payloads.js) |
| `postfiatl1v2` memos & FastPay | Up to 4 memos per tx (256 decoded bytes each, 512 total, lowercase hex). Works on `payment_v2`, `issued_payment_v2`, and FastPay (`OwnedTransferOrderV3`). FastPay currently accepts fee `0` and has a 100k owned-object cap | [`core_chain.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/core_chain.rs), [`owned_transfer.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/owned_transfer.rs) |
| FastPay in account history | Applied FastPay certificates live in blocks (`fastpay_pre_state_effects`), but are **not** indexed into `account_tx` / `tx` yet | [`account-history.md`](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/rpc/account-history.md) |
| Browser & Mac wallets | `wallet_wasm` signs payments and FastPay, but cannot sign envelopes or derive message KEM keys yet | [`crates/wallet_wasm/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/wallet_wasm/src/lib.rs) |
| Explorer & x402 | Explorer doesn't decode memos or IPFS envelopes yet; no x402 implementation yet | [`explorer.js`](https://github.com/postfiatorg/postfiatorg.github.io/blob/main/static/explorer/explorer.js) |

## Detailed specification

### 1. Canonical schemas, raw-byte signing & `pf.ptr` v5 wire format
- **Proto packages (`postfiatl1v2/proto/pf/`):**
  - Core (`pf/msg/v1/`): `Pointer`, `Envelope`, `Header`, `Reader`, `ContentKind` (preserving v4 kinds `1..11` + `GOVERNANCE = 12`), `CipherSuite`, `BodyEncoding`, `Manifest`, and `pf.msg.text.v1`.
  - Task lifecycle (`pf/task/v1/`, `pf/reward/v1/`): the 6 core Task Node lifecycle schemas.
  - Code generated from `.proto` for **JS, Python, and Rust (`prost`)** with one shared CI test-vector suite across repos.
- **`pf.ptr` v5 memo:** Type `pf.ptr`, format `v5`, lowercase hex protobuf bytes (strictly `<= 256` bytes). Replaces text CID with 36-byte binary `cid_bin` (or small `inline` payload for tiny public records like an x402 request hash). Flags enforce exactly one visibility mode: `public`, `private`, or `sealed`.
- **Envelope (`pf.msg.v1`) & zero re-serialization rule:** Stored as a single IPFS **CIDv1 `raw` block (SHA-256)** up to **1 MiB** so clients compute the CID offline before pinning. `Envelope` wraps `header`, `readers[]`, and `body` as opaque raw byte fields — **verifiers check the CID and ML-DSA-65 signature over those exact transmitted bytes before decoding and never re-serialize protobuf** (eliminating cross-language canonicalization drift). Larger payloads (up to 16 MiB) use a signed `Manifest` listing ordered chunk CIDs with chunk-index-bound encryption.
- **Durable async IPFS pinning outbox:** Clients persist envelopes to a local/server outbox with exponential retry (and browser/NAT clients upload raw blocks through Task Node's authenticated CID-checked pin endpoint) so closing a browser tab mid-payment never strands a dead CID.

### 2. Post-quantum encryption & zero-balance key bootstrap
- **X-Wing + XChaCha20-Poly1305:** Sender generates a random 32-byte content key, wraps it per recipient using X-Wing (`X25519 + ML-KEM-768`) + HKDF-SHA256 bound to header hash, chain ID, and recipient `key_id`, and encrypts the body with XChaCha20-Poly1305. No plaintext hash is ever published.
- **Zero-balance new-user key bootstrap:** Each wallet deterministically derives its message KEM key from the master seed via HKDF (`postfiat-l1-v2/message-key/v1`). Because brand-new users have `0 PFT` and cannot mint a [Pillar 6](06-hive-identity.md) identity before their first reward, the wallet signs its derived X-Wing public key with its ML-DSA-65 account key (`postfiat-l1-v2/message-key-bind/v1`) and registers it with Task Node at onboarding so the **very first FastPay payout** encrypts cleanly. Once the user mints a Pillar 6 identity, on-chain `message_key` becomes authoritative and clients cross-check it. *(Docs explicitly note deterministic seed derivation trades forward secrecy for seed-restorability.)*
- **Strict reader policy & dual-read:** Task Node is a default reader **only** on Task Node lifecycle/reward schemas the server must process — **never** on user-to-user messages or shielded payments. Wallets decode both v4 and v5 pointers; importing an old-chain seed decrypts historical X25519 payloads locally.

### 3. Sui-inspired FastPay fees, crash-safe payouts & account history
- **L1 FastPay fee & anti-bloat formula:** Validators reject any FastPay order whose fee is below **`25 atoms + 1 atom per 512 bytes + 1,000 atoms per net-new owned object` (when `outputs > inputs`) + `1 atom per input`** (so creating spam objects costs `0.001+ PFT` per object while merging up to 2,048 small payouts stays cheap yet non-free). Replace the brittle 100k chain-wide kill-switch cap with per-account soft caps + a high global safety ceiling.
- **Canonical `order_hash` indexing in `account_tx` and `tx`:** `postfiatl1v2` indexes applied FastPay transfers and unwraps (with memos) directly into `account_tx` and `tx` keyed by **`order_hash` (the immutable hash of the signed `OwnedTransferOrderV3`)** rather than `certificate_digest` (which varies depending on which validator signatures arrive first).
- **Crash-safe payout pool & zero double-pay fallback:** Task Node pays rewards over FastPay by default using a pool of ~20 owned objects leased via DB row locks. Before sending to validators, Task Node durably persists `(payout_id, object_id, order_hash, signed_order_bytes)`. On crash or timeout, recovery **always** polls/resubmits that exact `order_hash` (never signing a conflicting order on the same object, preventing equivocation locks). Fallback to `payment_v2` runs **only** after confirming the FastPay order was never certified and cleanly recovering/replacing the leased object — guaranteeing zero double payouts. Target p50 `< 500ms`, p95 `< 2s`, `< 1%` fallback.
- **Wallet UX:** Task Node web and Mac wallets show FastPay, consensus, and shielded balances with one combined total, auto-merge small FastPay objects, and unwrap to the consensus lane in one click.

### 4. Spoof-proof Explorer rendering & hardened x402 (+ MCP)
- **Explorer Message panel:** Decodes public schemas via the published `FileDescriptorSet` with XSS/oversize/dead-CID hardening. Shows *Verified sender* only when the envelope signer matches the transaction signer. Shows the **`"Task reward"` badge ONLY when the verified `sender_pubkey` matches the pinned official Task Node payout key** (outsider `pf.reward.v1` messages render as generic *Private message* so nobody can spoof Task Node payouts). Never touches private keys.
- **Hardened x402 v2 binding + MCP wrapper:** Supports `PAYMENT-REQUIRED`, `PAYMENT-SIGNATURE`, and `PAYMENT-RESPONSE` for PFT on FastPay (`exact` + `pf-fastpay-settled`) and PFUSDC on the consensus lane (with explicit client sequence + accepted finality receipt check). Spent-payment deduplication across replicas is keyed on **immutable `order_hash`** (or `tx_hash` for PFUSDC), eliminating certificate-signature malleability replays. The Post Fiat facilitator enforces per-IP/per-key rate limits and verifies ML-DSA signatures + `payTo`/amount/nonce locally *before* querying validators, and ships a thin MCP payment helper on top.

## Milestones & completion checklist

### Build milestones
- [x] **M1 · Canonical `.proto` specs & multi-language SDKs:** Published `proto/postfiat/message/v1/`, `nft/v1/`, `governance/v1/` in `postfiatl1v2` (`#288`+`#300`), JS & Python codecs + hardened `open_envelope()` anchor binding (`#289`+`#301`, `#310`), passing shared cross-language byte vectors & live devnet-2 Blocks `1923–1931`.
- [x] **M2 · L1 FastPay upgrades:** Shipped FastPay indexing in `account_tx`/`tx` by immutable `order_hash`, non-zero Sui-inspired FastPay computation + new-object fee floor, and raised owned-object cap (`postfiatl1v2#302` → `#295` **14/14 real CI green, MERGED ON `main`**).
- [x] **M3 · Wallet & async IPFS support:** `wallet_wasm` (`postfiatl1v2#303`), Task Node (`tasknode#450`), AND Mac app `V2MessagesView.swift` + FastPay → PFSH03 (`tasknode-apple#41` → `#40`) **ALL MERGED ON `main`**.
- [x] **M4 · Task Node FastPay payout cutover:** Merged `tasknode#454` → `tasknode#450` onto `main` (4/4 CI green) with locked multi-object payout pool, 96-byte `recovery.lock_id` fee fix, and durable retry outbox.
- [x] **M5 · Block explorer Message panel:** Shipped Explorer Messages panel & cards (`postfiatorg.github.io#56`, `#57`) live on `postfiat.org`.
- [x] **M6 · x402 facilitator & MCP payment helper:** Shipped x402 v2 server/client library (`exact` + `pf-fastpay-settled`), MCP wrapper (`postfiatl1v2#289`), live JSON-RPC settlement adapter (`postfiatl1v2#312`), and crypto hardening (`postfiatl1v2#316`: `cek_commitment`, blinded `SEALED` tags, rotatable `epoch >= 1` bindings); passed 25/25 refusals, live Block `1932` x402 `402 → 200 → 400/409`, live Block `1933` hardened `SEALED`, and 200-req replay storm (`763.5 rejected/s`).

### Required ship gates
- [x] **1. Executed:** All M1–M6 code + all review blockers merged on `main` across `postfiatl1v2` (`#288–#319`), `tasknode` (`#450/#454/#457/#458`), `tasknode-apple` (`#40–#43`), and `postfiatorg.github.io` (`#56–#87`), PLUS `train-a-r8` (`postfiatl1v2#328`, open to merge into `main`) deployed 6/6 on `postfiat-wan-devnet-2` (height `2035`).
- [ ] **2. Tested by user:** Live 6/6 devnet-2 E2E messaging (Blocks `1923–1933`) + live 3-continent WAN FastPay v3 & x402 & `K = 8` concurrent `OwnedObjectPool` (`train-a-r8`, Blocks `2016–2035`, `273/307 ms` 1-RTT, `322/350 ms` x402, `9.33 calls/s`, `0` `redb` opens) verified; ready for quick Founder UAT sign-off on live Task Node FastPay reward payout + Explorer `"Task reward"` badge after `#328` merges.
- [x] **3. Added to docs:** `/docs/message-protocol/`, `/docs/fastpay/`, `/agents/fastpay.md`, `/llms.txt` live on `postfiat.org` (`site#56/#57/#81/#85/#86/#87`) + L1 MkDocs (`docs/integrate/fastpay-for-agents.md`, `docs/rpc/methods.md`, `docs/architecture/settlement-lanes.md`, `docs/architecture/state-and-storage.md` in `l1#328`).
- [x] **4. Public blog post document:** Two TIH-optimized posts live on `postfiat.org`: [`/blog/post-quantum-messaging-fastpay-x402/`](https://postfiat.org/blog/post-quantum-messaging-fastpay-x402/) (`86.67` avg) and [`/blog/sub-second-post-quantum-fastpay-x402/`](https://postfiat.org/blog/sub-second-post-quantum-fastpay-x402/) (`85.17` avg) + `r8` evidence JSON.

## Code references

- Task Node pointers & encryption: [`server/pftl-pointer.js`](https://github.com/postfiatorg/tasknode/blob/main/server/pftl-pointer.js) · [`server/task-payloads.js`](https://github.com/postfiatorg/tasknode/blob/main/server/task-payloads.js) · [`server/task-review-publication.js`](https://github.com/postfiatorg/tasknode/blob/main/server/task-review-publication.js) · [`server/context-ipfs.js`](https://github.com/postfiatorg/tasknode/blob/main/server/context-ipfs.js)
- L1 memos, fees & FastPay: [`core_chain.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/core_chain.rs) · [`owned_transfer.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/owned_transfer.rs) · [`fees_offer_planning.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/execution/src/fees_offer_planning.rs) · [`wallet_wasm/src/lib.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/wallet_wasm/src/lib.rs)
- Explorer: [`docs/explorer-spec.md`](https://github.com/postfiatorg/postfiatorg.github.io/blob/main/docs/explorer-spec.md) · [`explorer.js`](https://github.com/postfiatorg/postfiatorg.github.io/blob/main/static/explorer/explorer.js)
