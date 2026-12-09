# Post Fiat Message Protocol Specification (Contract C1 v1 Baseline & v2 Target Architecture)

**Document Status:**
- **Part I — Contract C1 v1 Legacy Baseline (Deployed on `main`, commit `42cdd44e0`):** Frozen wire contract for `postfiat.message.v1`, `postfiat.nft.v1`, and `postfiat.governance.v1`. Implemented in `proto/`, `wallet-proxy/message-protocol.js` (`@noble/post-quantum` `0.7.1`), `python/postfiat_rpc/message_protocol.py`, `crates/wallet_wasm`, and [`scripts/test-message-protocol-vectors.py`](https://github.com/postfiatorg/postfiatl1v2/blob/main/scripts/test-message-protocol-vectors.py). Part I describes strictly what runs on `main` today.
- **Part II — v2 Target Cryptographic Architecture (Normative Design — Not Yet Built):** Unified cryptographic upgrade replacing static v1 encryption with forward secrecy, post-compromise security, weekly per-device key rotation, hardened sealed privacy, pinned X-Wing interoperability, 1:1 ratcheted sessions, and multi-party groups conforming to PQXDH (Rev 3), Double Ratchet (Rev 4 / SPQR), RFC 9420 (MLS), and `draft-connolly-cfrg-xwing-kem-11`. Part II is the normative engineering target and is not yet deployed on `main`.

**Reading guide:** Reviewers seeking an executive overview can read the **Executive Summary, Glossary, Threat Model, and v2 Architecture Overview**. Engineers maintaining shipped v1 code follow **Part I**. Cryptographers and SDK leads building v2 follow **Part II**.

---

## Executive Summary

On `main` today (`42cdd44e0`), Contract C1 v1 delivers deterministic protobuf3 framing, raw-byte post-quantum signing (ML-DSA-65 for legacy `pf<40-hex>` accounts and ML-DSA-87 for root-authority `pf<64-hex>` accounts via commit `bc441e38a`), and hybrid post-quantum encryption via X-Wing (`@noble/post-quantum` `0.7.1`). Commits `111727276` and `993111eb8` added content-key commitments, blinded sealed recipient tags, and a 64-recipient cap (`MAX_ENVELOPE_RECIPIENTS = 64`).

One structural security gap remains on `main`. Every private and sealed envelope is pinned permanently to public IPFS and anchored on-chain via `pf.ptr` v5 memos, yet encrypted to one static X-Wing key derived from permanent `wallet_master_entropy` with no key rotation, no ratcheting, and no key deletion. A future leak of a recovery phrase, backup, or device retroactively decrypts that account's entire historical public IPFS archive and exposes all future messages.

The v2 target architecture closes this gap with one cohesive, workload-partitioned cryptographic stack backed by a shared Rust core (`wallet_wasm`, Python `PyO3`, Node `N-API`, Apple `UniFFI`):
- **One-shot anchored & small-fanout traffic** (`pf.reward.v1`, x402 receipts, notifications): RFC 9180 HPKE Base (`X-Wing` + FIPS 203 `ML-KEM-1024`), weekly per-device CSPRNG key rotation (7-day active / 21-day retention), unified ML-DSA-87 `signing_preimage_v2`, recipient-bound HPKE `info`, 16-wrap sealed cap, encrypted `SealedInnerPayload`, bucketed zero-padding, and `recipient_set_hash`.
- **Interactive 1:1 confidential & ephemeral chat:** `ML-KEM-1024` PQXDH + `256 B` ML-KEM Braid Triple Ratchet (`suite 5`) with per-message forward secrecy, post-compromise healing, and a mandatory hard-gate prohibiting `POINTER_FLAG_EPHEMERAL` and `POINTER_FLAG_TOMBSTONE` on v1 or one-shot suites.
- **Recurring multi-party encrypted groups (`>= 3` members):** RFC 9420 PQ-MLS (`suite 6`, cipher suites `0xF001` / `0xF002`) via OpenMLS + Authenticated Delivery Service + deterministic pre-Commit RBAC (`0xF004`) + `ExternalSender` M-of-N multisig governance.
- **Compliance backup without weakening default forward secrecy:** An OFF-by-default **Opt-In Archival Recovery Mode** ([Section 10.6](#106-opt-in-archival-recovery-mode-preserving-default-forward-secrecy)) supports explicit local vaults or disclosed hardware-custodied archive dual-wraps.

### Plain-English Glossary

| Term | Plain-English Definition |
|---|---|
| **Pillars 1, 2, 4, 6** | Post Fiat L1 domains: **Pillar 1** = Hive governance packets and rulings; **Pillar 2** = core messaging, encryption, and x402 payments; **Pillar 4** = NFT metadata and burn-first migration; **Pillar 6** = on-chain account identity and authoritative `message_key` registry. |
| **Root-authority accounts (`pf<64-hex>`)** | Post Fiat's upgraded account model (called "Option D" in chain specs) pairing an offline SLH-DSA-SHA2-256s root key with rotatable everyday ML-DSA-87 signing keys, replacing legacy `pf<40-hex>` ML-DSA-65 accounts. |
| **CEK and KEK** | **Content Encryption Key (CEK):** a random one-time 32-byte key encrypting a message body. **Key Encryption Key (KEK):** a per-recipient key wrapping the CEK. |
| **HPKE (RFC 9180)** | Hybrid Public Key Encryption: an IETF standard bundling key exchange, key derivation, and authenticated encryption so SDKs use audited standard libraries instead of custom wrap code. |
| **Hybrid post-quantum KEM (X-Wing)** | A combined key-exchange primitive (`X25519 + ML-KEM-768`) targeting **128-bit / NIST PQC Level 1** hybrid confidentiality (using ML-KEM-768 for a Level 3 lattice cryptanalytic margin). |
| **Forward secrecy (FS)** | If a user's long-term keys or device are stolen today, the attacker cannot decrypt past private messages because past decryption keys were already destroyed. |
| **Post-compromise security (PCS)** | If an attacker steals a device's live session state and listens passively, subsequent fresh key exchanges lock the attacker back out of future messages. |
| **PQXDH and prekeys** | Signal's post-quantum asynchronous handshake. A recipient publishes a signed medium-term key pair (`SPK` / `PQSPK`) plus single-use keys (`OPK` / `PQOPK`) so senders start a forward-secret session while the recipient is offline. |
| **Triple Ratchet (Double Ratchet + SPQR)** | Signal's Revision 4 session engine combining an Elliptic Curve Double Ratchet and a Sparse Post-Quantum Ratchet (ML-KEM Braid) in parallel to derive fresh keys per message. |
| **MLS and TreeKEM (RFC 9420)** | The IETF standard for encrypted groups. Members share a binary ratchet tree (`TreeKEM`) so key updates and member removals scale as `O(log N)` instead of `O(N)`. |
| **Key zeroization** | Explicitly overwriting temporary secret buffers in RAM with zeroes immediately after use or on error. |
| **Identity misbinding (UKS)** | An attack where Charlie registers Bob's encryption key under Charlie's account, or forwards Alice's sealed message meant for Charlie to Bob so Bob decrypts it believing Alice addressed him. |
| **GREASE** | Injecting harmless reserved unknown values into extensible protocol fields and capability lists so older clients prove they ignore unknown values rather than breaking on future upgrades. |

### Threat Model and Legacy Archive Reality

The v2 target architecture defends against five explicit adversary classes:
1. **Passive Harvest-Now-Decrypt-Later (HNDL) observer:** Records public IPFS ciphertexts and L1 `pf.ptr` memos indefinitely to decrypt later using a quantum computer or a leaked key.
2. **Active quantum network adversary:** Intercepts, replays, or forges envelopes in transit using quantum attacks against classical curves.
3. **Compromised endpoint or recovery seed:** Steals live device state or a 24-word recovery phrase at time `T`. Forward secrecy bounds past exposure; post-compromise security heals future turns against passive observers (stolen signing keys still require revocation and key rotation). **Legacy v1 archive reality:** v1 envelopes already pinned to public IPFS remain permanently decryptable if the old v1 wallet seed later leaks. Migrating to v2 protects newly sent messages; accounts with sensitive v1 history should rotate to a fresh L1 root seed.
4. **Untrusted off-chain key relay:** Replays expired or compromised keys, withholds single-use prekeys, or mounts first-contact man-in-the-middle attacks before Pillar 6 on-chain registration.
5. **Malicious group insider:** Attempts split-view delivery, unauthorized admin takeover, or eavesdropping after removal from a group.

---

## v2 Architecture Overview and Design Rationale

Every v2 architectural choice below is normative for the target protocol and is justified against the primary alternative it rejects:

| Protocol Layer | Normative v2 Commitment | Rejected Alternative & Rationale |
|---|---|---|
| **One-Shot KEM & Wrap (`§8`)** | Pin `draft-connolly-cfrg-xwing-kem-11`, patch v1 SDK checks (`FIPS 203 §7.2`, JS lengths, Python `PyO3`), and use **RFC 9180 HPKE Base** (`suite 4` X-Wing + `suite 7` FIPS 203 `ML-KEM-1024`) | *Custom v1 HKDF + XChaCha wrap:* Custom wrap code omits ciphertext/recipient binding (`UKS`), duplicates RFC 9180, and fails FIPS 140-3 HSM requirements. |
| **Signatures (`§4.1`, `§12.1`)** | Unify all five SDKs on root-authority **ML-DSA-87** (`bc441e38a`) and bind `signature_algorithm` + `sender_pubkey` inside `signing_preimage_v2` | *Keeping v1 preimage / ML-DSA-65 split:* Leaving `wallet-proxy` on ML-DSA-65 fragments verification; omitting algorithm ID weakens cross-algorithm binding hygiene. |
| **One-Shot Key Lifecycle (`§9`)** | **CSPRNG per-device weekly keys** (`<= 8` devices, 7d active / 21d retention), `wallet-proxy` directory + Pillar 6 precedence, monotonic epochs, signed revocations | *Static wallet-seed keys or forward-ratcheted epoch root:* Static keys expose lifetime history; forward-ratcheted roots lack post-compromise healing if the chain root leaks. |
| **Sealed Mode & Padding (`§12`)** | Recipient-bound HPKE `info`, **16-wrap sealed cap** (matching scan cap), random wrap order, encrypted `SealedInnerPayload`, bucketed zero-padding (`256 B..896 KiB`), stripped on-chain `pf.ptr` fields | *Plaintext outer header & 64-wrap sealed cap:* 64-wrap sends silently fail 16-wrap scanners; plaintext headers leak `thread_id`/`schema_name` on public IPFS; unpadded ciphertexts leak message sizes. |
| **Interactive 1:1 Chat (`§10`)** | **`ML-KEM-1024` PQXDH + `256 B` ML-KEM Braid Triple Ratchet (`suite 5`)** + prekey relay + ProVerif/CryptoVerif verification gate; hard-gate `POINTER_FLAG_EPHEMERAL`/`TOMBSTONE` off v1/one-shot | *Unmodified `libsignal` or 2-member PQ-MLS:* `libsignal` requires Curve25519/XEdDSA deniable identity keys incompatible with L1 ML-DSA-87/SLH-DSA accounts; 2-member MLS adds Delivery Service Commit sequencing on every turn and `4,627 B` per-message signature overhead (vs. Triple Ratchet's `~336 B` off-chain header). |
| **Multi-Party Groups (`§11`)** | **RFC 9420 PQ-MLS (`suite 6`, `0xF001`/`0xF002`)** via OpenMLS shared Rust core + Authenticated Delivery Service + pre-Commit RBAC (`0xF004`) + `ExternalSender` M-of-N multisig; one-shot `recipient_set_hash` for small-fanout notices | *Unchecked `O(N)` per-recipient fanout:* Static pairwise wraps lack cryptographic eviction, cannot scale beyond 8 eight-device private accounts (64 wraps), and expose unbounded history on compromise. |

### Operational Trade-Offs and Hard Boundaries

- **7-day offline window & device fanout:** A device offline longer than 7 days cannot receive new one-shot encryptions until it reconnects and publishes a fresh weekly binding. Isolating private keys per device (`<= 8` devices/account) avoids cross-device secret syncing, but divides one-shot wrap capacity: 64 private wraps cover 8 eight-device accounts, and 16 sealed wraps cover 2 eight-device accounts. For `pf.reward.v1` payouts when offline > 7 days or after device loss, Task Node retains its issuer-side payout record and re-wraps a fresh `RewardNotice` upon receiving a signed `RewardRewrapRequest` ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)); other one-shot producers queue undelivered notices until key refresh, while interactive 1:1 and group channels deliver asynchronously via prekeys and `KeyPackage`s.
- **On-chain `pf.ptr` transparency:** Encrypting `SealedInnerPayload` hides sender and thread metadata on public IPFS, and zero-padding hides exact lengths (0 B to 384 KiB overhead). However, **an on-chain `pf.ptr` transaction still reveals the L1 sender account**; hiding the sender-to-chain link requires off-chain relay delivery without an on-chain anchor.
- **Standards codepoint timing:** Both X-Wing (`draft-connolly-cfrg-xwing-kem-11`, provisional `0x647a`, expires March 2027) and HPKE `ML-KEM-1024` (`draft-ietf-hpke-pq-03`, provisional `0x0042`) track Internet-Draft HPKE codepoints. If `0x647a` is not IANA-finalized prior to mainnet freeze, institutional traffic defaults to FIPS 203 `ML-KEM-1024` (`suite 7`) under the IETF WG draft until permanent IANA registration locks; once locked on mainnet, a suite ID never mutates its `kem_id`.
- **Forward secrecy vs. recovery phrases:** Consumed-key deletion is mathematically incompatible with stateless 24-word recovery-phrase history restore. Users or regulated desks needing archive recovery may enable **Opt-In Archival Recovery Mode** (OFF by default; [Section 10.6](#106-opt-in-archival-recovery-mode-preserving-default-forward-secrecy)) via an encrypted history vault or disclosed HSM dual-wrap.

### Rollout Phases (Dependency Order)

Rollout is strictly dependency-ordered across four sequential gates:
1. **Phase 0 — v1 Errata & ML-DSA-87 JS Parity:** Pin `draft-connolly-cfrg-xwing-kem-11`, enforce FIPS 203 §7.2 key checks, patch JS `decodeRecipientWrap` length checks and `VISIBILITY_UNSPECIFIED` refusal, wire ML-DSA-87 (`bc441e38a`) in `wallet-proxy`, ship the constant-time Rust `PyO3` backend for Python, and add real Appendix C & D X-Wing + `cek_commitment` + sealed-tag CI vectors alongside V5.
2. **Phase 1 — One-Shot v2 Hardening & 90-Day Dual-Read Migration:** Ship RFC 9180 HPKE Base (`suite 4` + FIPS `ML-KEM-1024` `suite 7`), `signing_preimage_v2`, weekly per-device CSPRNG keys + `wallet-proxy` directory API + Pillar 6 precedence + `MessageKeyBindingV2` + signed revocations, hardened sealed mode + zero-padding, `recipient_set_hash`, and the hard-gate refusing `POINTER_FLAG_EPHEMERAL`/`POINTER_FLAG_TOMBSTONE` on v1/one-shot suites. Run a 90-day dual-read migration (`Envelope.version` 1 & 2) before sunsetting v1 envelope creation.
3. **Phase 2 — Interactive 1:1 Forward-Secret Sessions (`suite 5`):** Ship `ML-KEM-1024` PQXDH + `256 B` ML-KEM Braid Triple Ratchet + prekey relay across the shared Rust core and bindings, gated on ProVerif/CryptoVerif formal verification of Post Fiat's ML-DSA identity separation and Merkle prekey extensions.
4. **Phase 3 — Multi-Party PQ-MLS Groups (`suite 6`):** Ship RFC 9420 PQ-MLS (`0xF001`/`0xF002`) via OpenMLS + custom PQ crypto-provider + Authenticated Delivery Service + pre-Commit RBAC (`0xF004`) + `ExternalSender` multisig governance, gated on external cryptographic audit.

---

## Implementation Status Matrix: On `main` Today vs. v2 Target

| Capability | Status on `main` (`42cdd44e0`) | Repo Evidence | v2 Target Status (Not Yet Built) |
|---|---|---|---|
| Protobuf3 schemas & v1 structural wire vectors | **Built & CI-gated** (V5 uses 32 B placeholder `xwing_ciphertext` and omits `cek_commitment`; unit tests cover `cek_commitment` & sealed tag) | `proto/postfiat/{message,nft,governance}/v1/*.proto`, `scripts/test-message-protocol-vectors.py` | Phase 0 adds real Appendix C & D X-Wing + `cek_commitment` + sealed-tag CI vectors; v2 adds GREASE/PQXDH/MLS vectors |
| Lean 4 formal proofs (`pf.ptr` flags/targets, preimage injectivity, sealed empty account, badge rules) | **Built (model-level)** (omits crypto, protobuf wire encoding, JS decoder length & visibility checks) | `formal/lean/message-protocol` | Phase 0 patches JS `decodeRecipientWrap` length checks & `VISIBILITY_UNSPECIFIED` refusal |
| ML-DSA-65 & root-authority ML-DSA-87 (`sender_key_epoch`) | **Built on `main`** (`bc441e38a`); `wallet-proxy/message-protocol.js` still defaults `sealEnvelope`/`openEnvelope` to ML-DSA-65 | `proto/postfiat/message/v1/message.proto`, `python/postfiat_rpc/message_protocol.py`, `crates/wallet_wasm/src/root_account_signing.rs` | Phase 0 wires ML-DSA-87 in `wallet-proxy`; Phase 1 binds `signature_algorithm` & `sender_pubkey` into `signing_preimage_v2` |
| Static X-Wing + `cek_commitment` + blinded `SEALED` tag + 64 cap / 16 scan | **Built on `main`** (`111727276`, `993111eb8`; `@noble/post-quantum` `0.7.1` in JS; pluggable callbacks in Python; seed/binding in `wallet_wasm`) | `wallet-proxy/message-protocol.js` (`MAX_ENVELOPE_RECIPIENTS = 64`, `DEFAULT_MAX_SEALED_SCAN_WRAPS = 16`), `python/postfiat_rpc/message_protocol.py` | Phase 0 pins `draft-11`, FIPS 203 §7.2 & Python `PyO3` backend; Phase 1 adds HPKE Base, 16-wrap sealed cap, recipient-bound `info` |
| Per-device weekly CSPRNG keys, 7d/21d lifecycle, revocations | **Not built** (`kem_seed_v1` omits `key_epoch`) | `crates/wallet_wasm/src/unified_kdf.rs:80`, `wallet-proxy/message-protocol.js:515` | **Phase 1 target** ([Section 9](#9-epoch-key-lifecycle-multi-device-bindings-and-revocation-v2)) |
| 1:1 FS & PCS (PQXDH `ML-KEM-1024` + `256 B` ML-KEM Braid Triple Ratchet) | **Not built** | Static X-Wing only | **Phase 2 target** ([Section 10](#10-forward-secrecy-and-post-compromise-security-11-sessions-pqxdh-triple-ratchet-v2)) |
| Multi-party PQ-MLS (RFC 9420 TreeKEM + Authenticated DS) & thread-membership hash | **Not built** | Per-recipient wrapping only | **Phase 3 target** ([Section 11](#11-multi-party-group-channels-pq-mls-and-treekem-v2)) |
| Encrypted `SealedInnerPayload`, zero-padding, per-chunk KDF, replay cache | **Not built** | Plaintext `MessageHeader`, shared chunk CEK | **Phase 1 target** ([Section 12](#12-hardened-visibility_sealed-padding-verification-and-v2-schemas-v2)) |

---

# Part I: Contract C1 v1 Baseline Specification (On `main` Today)

This part documents strictly what is frozen and implemented on `main` (`42cdd44e0`). All downstream SDKs (JavaScript/TypeScript, Python, Rust `prost`), Task Node, wallets (`wallet_wasm`, `tasknode-apple`), x402 facilitators, and the block explorer conform to these v1 wire rules for v1 messages and pass [`scripts/test-message-protocol-vectors.py`](https://github.com/postfiatorg/postfiatl1v2/blob/main/scripts/test-message-protocol-vectors.py).

## 1. Canonical `.proto` Sources

| Package | File | Primary Schemas |
|---|---|---|
| `postfiat.message.v1` | [`proto/postfiat/message/v1/message.proto`](https://github.com/postfiatorg/postfiatl1v2/blob/main/proto/postfiat/message/v1/message.proto) | `Pointer` (`pf.ptr` v5), `LegacyPointerV4`, `Envelope` (`pf.message.v1` / `pf.msg.v1`), `MessageHeader`, `XWingEncryptionHeader`, `RecipientWrap`, `MessageKeyBinding`, `FastPayPaymentRef`, `X402PaymentRequired`, `X402PaymentSignature`, `X402PaymentResponse`, `Manifest`, `TextMessage`, `RewardNotice` |
| `postfiat.nft.v1` | [`proto/postfiat/nft/v1/metadata.proto`](https://github.com/postfiatorg/postfiatl1v2/blob/main/proto/postfiat/nft/v1/metadata.proto) | `NftMetadata` (`pf.nft.metadata.v1`), `OriginProvenance`, `MigrationClaim` (`pf.nft.claim.v1`), `PinOnlyProvenance` (`pf.nft.provenance.v1`) |
| `postfiat.governance.v1` | [`proto/postfiat/governance/v1/packet.proto`](https://github.com/postfiatorg/postfiatl1v2/blob/main/proto/postfiat/governance/v1/packet.proto) | `ProtocolSnapshot` (`pf.governance.snapshot.v1`), `GovernancePacket` (`pf.governance.packet.v1`), `SessionTranscript` (`pf.governance.transcript.v1`), `GovernanceMinutes` (`pf.governance.minutes.v1`), `RulingAnchor` (`pf.governance.ruling.v1`) |

### Schema Registry Identifiers

Core schemas carry both a canonical `schema_name` string and a numeric `schema_id`. Permissionless third-party schemas MUST set `schema = 1` (`schema_id = 1`) and populate a reverse-DNS `schema_name` (e.g., `org.example.custom.packet.v1`).

| `schema_id` | `schema_name` | Default `ContentKind` |
|---:|---|---|
| `1` | *(permissionless custom `schema_name`)* | caller-selected |
| `100` | `pf.message.text.v1` | `CONTENT_KIND_CHAT (4)` |
| `101` | `pf.governance.packet.v1` | `CONTENT_KIND_GOVERNANCE (12)` |
| `102` | `pf.governance.snapshot.v1` | `CONTENT_KIND_GOVERNANCE (12)` |
| `103` | `pf.governance.transcript.v1` | `CONTENT_KIND_GOVERNANCE (12)` |
| `104` | `pf.governance.minutes.v1` | `CONTENT_KIND_GOVERNANCE (12)` |
| `105` | `pf.governance.ruling.v1` | `CONTENT_KIND_GOVERNANCE (12)` |
| `201` | `pf.reward.v1` | `CONTENT_KIND_REWARD (6)` |
| `400` | `pf.nft.metadata.v1` | `CONTENT_KIND_NFT (13)` |
| `401` | `pf.nft.claim.v1` | `CONTENT_KIND_NFT (13)` |
| `402` | `pf.x402.request.v1` | `CONTENT_KIND_X402 (14)` |
| `403` | `pf.nft.provenance.v1` | `CONTENT_KIND_NFT (13)` |

## 2. Canonical Serialization and Zero Re-Serialization Rules

### 2.1 Deterministic Protobuf3 Producer Rules

When producing new messages, encoders MUST emit deterministic protobuf3 bytes:

1. **Ascending field numbers:** Fields are written in strictly ascending field number order (`1, 2, 3, ...`), preserving element order for `repeated` fields.
2. **Omit default scalar values:** Zero integers, `false` booleans, empty strings, empty `bytes`, and `0` enum values are omitted on the wire.
3. **Minimal varints:** Unsigned varints use minimal LEB128 encoding with no redundant leading zero groups.
4. **Canonical `map<string, string>` ordering:** Map entries are emitted in lexicographic order of UTF-8 key bytes.
5. **No unknown fields:** Producers emit no unknown fields.

### 2.2 Zero Re-Serialization Rule for Verifiers

Cross-language protobuf libraries can differ on edge cases if re-serialized. Therefore `postfiat.message.v1.Envelope` wraps `header_bytes`, `encryption_header_bytes`, and `body_bytes` as opaque `bytes` fields:

- Verifiers MUST first check the IPFS CIDv1 `raw` SHA-256 digest over the exact received `Envelope` bytes.
- Verifiers MUST verify the ML-DSA-65 or root-authority ML-DSA-87 signature over the exact raw byte fields `header_bytes`, `encryption_header_bytes`, and `body_bytes` BEFORE decoding any nested protobuf or JSON message.
- Verifiers MUST NEVER re-serialize a decoded protobuf message in order to recompute a signature preimage, CID, or on-chain `metadata_hash`.

### 2.3 Canonical JSON (RFC 8785 / JCS)

When `MessageHeader.body_encoding == BODY_ENCODING_CANONICAL_JSON` (used by Pillar 1 governance packets and optional human-readable artifacts), producers serialize UTF-8 JSON per RFC 8785 (keys sorted recursively, no insignificant whitespace, deterministic number formatting). As with protobuf bodies, signatures and CIDs cover the exact transmitted `body_bytes`.

### 2.4 Rules for Readers and Later Changes

Readers handle unknown fields according to where the message is carried:

| Where the message is carried | Unknown fields | Reason |
|---|---|---|
| Inside the signed `Envelope.header_bytes`, `encryption_header_bytes`, or `body_bytes`, including every nested message | **Preserved:** readers ignore them and keep the exact received bytes | The signature and CID cover those exact bytes and are never recomputed from decoded fields ([Section 2.2](#22-zero-re-serialization-rule-for-verifiers)). |
| The outer `Envelope`, the `pf.ptr` v5 `Pointer` memo, and the x402 `PAYMENT-*` HTTP header messages | **Refused** | These bytes sit outside the envelope signature; an added field in the outer `Envelope` changes its CID while its signature still verifies. |
| `MessageKeyBinding` | **Refused** | Its signature covers only the fields in `key_bind_preimage_v1` ([Section 4.3](#43-zero-balance-wallet-kem-key-bootstrap-v1-static-derivation)), so an unknown field would be unsigned. |

1. **Enum zero means "not set":** The `0` value of every enum (`*_UNSPECIFIED`) means no value. Where this document or a `.proto` comment requires a single selected value (`Envelope.signature_algorithm`, `XWingEncryptionHeader.cipher_suite`, `MessageHeader.visibility`, `MessageHeader.body_encoding`, `Pointer.target`, and `FastPayPaymentRef.lane`), readers MUST refuse `0` and any unknown value — with two explicit v2 exceptions where the outer envelope is intentionally unsigned (`VISIBILITY_SEALED` v2 outer envelopes authenticated by `SealedInnerPayload.inner_signature`, and off-chain steady-state Triple Ratchet turns authenticated by `AES-256-GCM-SIV` over `AAD_tr`), both of which MUST set `Envelope.signature_algorithm = 0` with empty `sender_pubkey` and `signature`. *(Known v1 JS SDK gap tracked in `formal/lean/message-protocol`: `wallet-proxy/message-protocol.js` treats non-public visibility loosely rather than refusing `VISIBILITY_UNSPECIFIED`; scheduled for Phase 0.)*
2. **No reuse:** A field number or name, and an enum value number or name, once published in a v1 `.proto` file is NEVER reassigned, even after removal.
3. **Removed fields are reserved:** A removed field's number and name are listed in a `reserved` statement in its message (a removed enum value in its enum) so `protoc` refuses reuse.
4. **Size or meaning changes take a new field:** Changing a field's size, type, unit, or meaning NEVER reuses the field; it adds a new field with a new number and name. The sole pre-release exception was resizing FastPay `order_hash` and `certificate_digest` (`FastPayPaymentRef` fields 3–4, `X402PaymentSignature` field 7) from 32 to 48 bytes before launch; all SDKs refuse 32-byte values in those fields.
5. **New fields are additive only:** A new field inside preserved regions may only add information that an older reader can safely ignore. Changes that an older reader must understand require a new `schema_name`, `MessageHeader.protocol_version`, `Envelope.version`, or `memo_format`.

## 3. On-Chain `pf.ptr` v5 Memo Wire Rules

`postfiatl1v2` supports memos on `payment_v2`, `issued_payment_v2`, and FastPay (`OwnedTransferOrderV3`) with consensus-enforced `PaymentMemo` limits (`crates/types/src/core_chain.rs`):

- `MAX_PAYMENT_MEMOS = 4`
- `MAX_PAYMENT_MEMO_TYPE_BYTES = 64`
- `MAX_PAYMENT_MEMO_FORMAT_BYTES = 64`
- `MAX_PAYMENT_MEMO_DATA_BYTES = 256`
- `MAX_PAYMENT_MEMO_TOTAL_BYTES = 512`
- **Lowercase hex only:** `memo_type`, `memo_format`, and `memo_data` MUST be even-length lowercase ASCII hex (`[0-9a-f]*`). Uppercase hex is rejected by `postfiatl1v2`.

A `pf.ptr` v5 memo encodes as:

| `PaymentMemo` field | Logical value | Exact lowercase hex |
|---|---|---|
| `memo_type` | `"pf.ptr"` | `70662e707472` (6 bytes) |
| `memo_format` | `"v5"` | `7635` (2 bytes) |
| `memo_data` | `postfiat.message.v1.Pointer` protobuf bytes | lowercase hex, decoded length `<= 256` bytes |

Pure messages without third-party value transfer use a **FastPay self-transfer** or a **`payment_v2` self-payment** (no new L1 transaction type is required).

### 3.1 IPFS CIDv1 `raw` Binary Format

Every single-block `Envelope` (up to **1 MiB = 1,048,576 bytes**) is stored as an IPFS **CIDv1 `raw`** block (codec `0x55`, multihash `sha2-256` `0x12 0x20`):

```text
cid_bin (36 bytes) = 0x01 || 0x55 || 0x12 || 0x20 || SHA-256(raw_block_bytes)
multibase_cid      = "b" || base32lower_nopad(cid_bin)
```

Clients compute `cid_bin` offline before pinning to IPFS so FastPay payouts and on-chain anchors never block on IPFS network I/O.

### 3.2 Mutually Exclusive Visibility Flags

`Pointer.flags` is a bitmask of `PointerFlag`:

| Bit | Name | Role on `main` (`42cdd44e0`) |
|---:|---|---|
| `0x01` | `POINTER_FLAG_PRIVATE` | Encrypted body; explorer may show verified badge and outer header metadata |
| `0x02` | `POINTER_FLAG_PUBLIC` | Plaintext public body |
| `0x04` | `POINTER_FLAG_EPHEMERAL` | Ephemeral UI hint *(no key deletion on `main`; in v2, confidential `PRIVATE`/`SEALED` ephemeral messages MUST use ratcheted or PQ-MLS suites, while `PUBLIC` ephemeral hints such as inline x402 `V2B` remain permitted)* |
| `0x08` | `POINTER_FLAG_TOMBSTONE` | Tombstone UI hint *(in v2, confidential `PRIVATE`/`SEALED` tombstones MUST use ratcheted or PQ-MLS suites to trigger ratchet advance and local purge)* |
| `0x10` | `POINTER_FLAG_MULTIPART` | Multi-chunk `Manifest` modifier |
| `0x20` | `POINTER_FLAG_SEALED` | Encrypted body with empty `recipient_account` and blinded `recipient_key_id`; outer `MessageHeader` remains plaintext on `main` |

Validators and decoders MUST enforce that **exactly one** visibility bit from `{0x01, 0x02, 0x20}` is set and no unsupported bits outside `0x3f` are set. `Pointer.target == POINTER_TARGET_INLINE (3)` MUST set `inline_payload` (1 to 256 bytes) and leave `cid_bin` empty; `CONTENT_BLOB (1)` and `MANIFEST (2)` MUST set a 36-byte `cid_bin` and leave `inline_payload` empty. These flag and target invariants are mechanically proven in `formal/lean/message-protocol`.

### 3.3 Legacy `pf.ptr` v4 Read-Only Compatibility

Wallets and indexers decode historical old-chain memos (`memo_format = "v4"`, uppercase hex on the legacy XRPL fork) using `postfiat.message.v1.LegacyPointerV4`. `ContentKind` values `0..11` and `99` preserve exact v4 numbering, with new v5 kinds starting at `CONTENT_KIND_GOVERNANCE = 12`, `CONTENT_KIND_NFT = 13`, and `CONTENT_KIND_X402 = 14`.

## 4. `pf.message.v1` Envelope Signing and Static X-Wing Encryption (On `main` Today)

### 4.1 Raw-Byte ML-DSA-65 and Root-Authority ML-DSA-87 Signing Preimage

`Envelope.signature` is a FIPS 204 pure-mode (empty context `""`) signature produced by either:
- `SIGNATURE_ALGORITHM_ML_DSA_65 (1)` for legacy `pf<40-hex>` accounts (`crates/crypto_provider/src/address.rs`), or
- `SIGNATURE_ALGORITHM_ML_DSA_87 (2)` for root-authority `pf<64-hex>` accounts using an appointed everyday key (landed on `main` in commit `bc441e38a` across `message.proto`, `python/postfiat_rpc/message_protocol.py`, and `crates/wallet_wasm/src/root_account_signing.rs`; `wallet-proxy/message-protocol.js` still defaults `sealEnvelope`/`openEnvelope` to ML-DSA-65).

In v1, the signature covers the exact length-prefixed raw bytes:

```text
signing_preimage_v1 =
    "postfiat-l1-v2/message-envelope/v1\x00"
 || u32_be(version)
 || u32_be(len(header_bytes))            || header_bytes
 || u32_be(len(encryption_header_bytes)) || encryption_header_bytes
 || u32_be(len(body_bytes))              || body_bytes
```

Normative v1 production cryptographic sizes:

| Artifact | Algorithm | Exact byte length |
|---|---|---:|
| `Envelope.sender_pubkey` | ML-DSA-65 public key (legacy `pf<40-hex>`) | `1,952` |
| `Envelope.signature` | ML-DSA-65 signature (legacy `pf<40-hex>`) | `3,309` |
| `Envelope.sender_pubkey` | ML-DSA-87 public key (root-authority `pf<64-hex>`) | `2,592` |
| `Envelope.signature` | ML-DSA-87 signature (root-authority `pf<64-hex>`) | `4,627` |
| `MessageKeyBinding.xwing_public_key` | X-Wing (ML-KEM-768 `1,184` \|\| X25519 `32`) | `1,216` |
| `RecipientWrap.xwing_ciphertext` | X-Wing (ML-KEM-768 `1,088` \|\| X25519 `32`) | `1,120` |
| `XWingEncryptionHeader.aead_nonce` / `wrap_nonce` | XChaCha20-Poly1305 nonce | `24` |
| `RecipientWrap.wrapped_cek` | 32B CEK + 16B Poly1305 tag | `48` |
| `XWingEncryptionHeader.cek_commitment` | SHA-256 key-commitment tag (commit `111727276`) | `32` |

Root-authority (`pf<64-hex>`) sender-key binding rules on `main`:
- When `Envelope.signature_algorithm == SIGNATURE_ALGORITHM_ML_DSA_87 (2)`, `MessageHeader.sender_account` MUST be a canonical 66-character root address (`pf<64-lowercase-hex>`), and `MessageHeader.sender_key_epoch` (field 17 on `main`) carries the appointed everyday-key epoch (`>= 1`; omitted or `0` for legacy ML-DSA-65).
- Because root addresses derive from the offline SLH-DSA-SHA2-256s root key rather than the everyday ML-DSA-87 key, verifiers MUST bind `Envelope.sender_pubkey` (2,592 bytes) against the on-chain `account.root_authority` everyday key for `(sender_account, sender_key_epoch)` before accepting `Envelope.signature` (4,627 bytes).

Explorer display rules (mechanically verified at the rule level in `formal/lean/message-protocol`; no explorer UI badge code is in this repository yet):
- Show **Verified sender** ONLY when `Envelope.signature` is valid, `Envelope.sender_pubkey` binds to `MessageHeader.sender_account`, AND matches the on-chain transaction signer.
- Show the **`"Task reward"` badge** ONLY when the verified `sender_pubkey` matches the pinned official Task Node payout key (`pf.reward.v1`, `VISIBILITY_PRIVATE`). Unrecognized senders claiming `pf.reward.v1` render as generic *Private message*.

### 4.2 Static X-Wing + HKDF-SHA256 + XChaCha20-Poly1305 (Shipped v1 Behavior on `main`)

On `main` (`42cdd44e0`), `wallet-proxy/message-protocol.js` implements X-Wing via `@noble/post-quantum` `0.7.1` (`ml_kem768_x25519`, post-draft-04 FIPS 203 combiner with trailing label `0x5c2e2f2f5e5c`), `crates/wallet_wasm` derives the 32-byte `kem_seed` and signs `MessageKeyBinding`, and `python/postfiat_rpc/message_protocol.py` accepts pluggable `encap_fn`/`decap_fn` callbacks. For v1 `VISIBILITY_PRIVATE` and `VISIBILITY_SEALED` messages on `main` (including commits `111727276` and `993111eb8`):

1. Generate a fresh 32-byte Content Encryption Key (`CEK`) from OS CSPRNG.
2. Compute the 32-byte domain-separated AAD commitment (`chain_id_utf8` MUST NOT contain `\x00`):
   ```text
   aad_context = SHA-256(
       "postfiat-l1-v2/message-aad/v1\x00"
    || chain_id_utf8 || "\x00"
    || SHA-256(header_bytes)
    || u32_be(chunk_index)
   )
   ```
3. Compute the 32-byte CEK key-commitment tag (`XWingEncryptionHeader.cek_commitment`, field 7) closing multi-recipient non-key-committing AEAD attacks:
   ```text
   cek_commitment = SHA-256(
       "postfiat-l1-v2/cek-commit/v1\x00"
    || CEK
    || aad_context
   )
   ```
4. Encrypt the body bytes using `XChaCha20-Poly1305(key=CEK, nonce=aead_nonce, aad=aad_context, plaintext=body_plaintext)`. **No plaintext digest is published in the header or envelope.**
5. Enforce `1 <= len(recipients) <= 64` (`MAX_ENVELOPE_RECIPIENTS = 64` on `main`). For each authorized recipient (sorted lexicographically by `recipient_key_id`):
   - Run X-Wing encapsulation `(xwing_ciphertext, shared_secret) = XWing.Encap(xwing_public_key)`.
   - Compute the 32-byte wire tag `recipient_key_id`:
     - `VISIBILITY_PRIVATE`: `SHA-256(xwing_public_key)`.
     - `VISIBILITY_SEALED` (blinded default since commit `111727276`): `SHA-256("postfiat-l1-v2/sealed-recipient-tag/v1\x00" || shared_secret || aad_context)`.
   - Derive the 32-byte wrap key:
     ```text
     KEK_v1 = HKDF-SHA256(
         ikm  = shared_secret,
         salt = aad_context,
         info = "postfiat-l1-v2/xwing-wrap/v1\x00" || recipient_key_id,
         L    = 32
     )
     ```
   - Wrap the CEK: `wrapped_cek = XChaCha20-Poly1305(key=KEK_v1, nonce=wrap_nonce, aad=aad_context, plaintext=CEK)`.
   - In `VISIBILITY_SEALED`, `RecipientWrap.recipient_account` MUST be empty, and decryptors on `main` default to `DEFAULT_MAX_SEALED_SCAN_WRAPS = 16`.
6. **Strict reader policy:** Task Node is included as a reader ONLY on Task Node lifecycle and reward schemas that the server must process, NEVER on user-to-user messages or shielded (`PFSH03`) payments.

> **Known v1 Gaps on `main` (Targeted by Phase 0 / Part II):** (a) `main` permits 64 recipients on `VISIBILITY_SEALED` while default decryptors scan only 16 wraps; (b) `decodeRecipientWrap` in `wallet-proxy/message-protocol.js` omits fixed 32 / 1,120 / 24 / 48 byte length checks; (c) v1 lacks an explicit `draft-connolly-cfrg-xwing-kem-11` pin, FIPS 203 §7.2 checks, explicit seed-vs-HPKE `DeriveKeyPair` guidance, and a sanctioned constant-time Python backend; and (d) `KEK_v1` omits `recipient_account_utf8`, leaving `VISIBILITY_SEALED` open to UKS forwarding.

### 4.3 Zero-Balance Wallet KEM Key Bootstrap (v1 Static Derivation)

On `main` today (`crates/wallet_wasm/src/unified_kdf.rs:80`, `wallet-proxy/message-protocol.js:515`), wallets deterministically derive a single static 32-byte X-Wing seed from permanent master wallet entropy:

```text
kem_seed_v1 = HKDF-SHA256(
    ikm  = wallet_master_entropy,
    salt = chain_id_utf8,
    info = "postfiat-l1-v2/message-key/v1",
    L    = 32
)
```

Before minting a Pillar 6 on-chain identity, a zero-balance wallet signs a `MessageKeyBinding` with its ML-DSA-65 account key or appointed root-authority ML-DSA-87 everyday key (`sender_key_epoch >= 1`, field 10 on `main`) over:

```text
key_bind_preimage_v1 =
    "postfiat-l1-v2/message-key-bind/v1\x00"
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(account))  || account
 || xwing_public_key
 || key_id
 || u64_be(created_at_unix_ms)
 || u32_be(key_epoch)
 [|| u64_be(sender_key_epoch)  // appended ONLY when sender_key_epoch > 0 (root-authority ML-DSA-87)]
```

Once a Pillar 6 on-chain identity is minted, its on-chain `message_key` overrides off-chain `MessageKeyBinding` lookups.

> **Security Limitation on `main`:** Because `kem_seed_v1` omits `key_epoch` and derives from permanent `wallet_master_entropy`, v1 provides **zero forward secrecy** and **zero post-compromise security**, and deterministic v1 wallets cannot rotate keys for `key_epoch + 1`. v2 replaces `kem_seed_v1` with the lifecycle in [Sections 9–12](#9-epoch-key-lifecycle-multi-device-bindings-and-revocation-v2).

### 4.4 Multi-Chunk `Manifest` (Up to 16 MiB)

Payloads exceeding `1,048,576` bytes (up to `16,777,216` bytes) split into ordered chunks `<= 1 MiB` each (`<= 1,048,560` bytes plaintext plus 16-byte Poly1305 tag when encrypted). On `main`, encrypted chunks share the manifest's 32-byte `CEK`, each chunk uses a distinct random 24-byte `aead_nonce`, and each chunk binds its strictly ascending 0-based `chunk_index` into `aad_context` to prevent chunk reordering or cross-message substitution. The `Manifest` is stored inside a signed `Envelope` referenced by a `Pointer` with `target == POINTER_TARGET_MANIFEST (2)` and `POINTER_FLAG_MULTIPART (0x10)`.

## 5. FastPay References and x402 v2 Agent Payment Headers

### 5.1 Immutable Deduplication Keys (`order_hash` / `tx_hash`)

FastPay `account_tx` history indexing and x402 spent-payment deduplication across replicas MUST key on:

- **`order_hash`** (48-byte immutable SHA3-384 digest of the signed `OwnedTransferOrderV3`, computed by `fastpay_transfer_order_digest_v3`) for `PAYMENT_LANE_FASTPAY`, NEVER `certificate_digest` (which varies with validator signature arrival order).
- **`tx_hash`** (48-byte SHA3-384 transaction ID, computed by `payment_v2_tx_id` or `asset_transaction_tx_id`) for `PAYMENT_LANE_CONSENSUS_PFT` (`payment_v2`) and `PAYMENT_LANE_CONSENSUS_ISSUED` (`issued_payment_v2`, e.g., PFUSDC).

`order_hash`, `tx_hash`, and optional `certificate_digest` (`fastpay_transfer_certificate_digest_v3`) are all the chain hash (`hash_bytes` in `crates/crypto_provider/src/lib.rs`, SHA3-384), carried as raw 48-byte values matching the 96-lowercase-hex strings returned by L1 RPC.

### 5.2 x402 v2 HTTP Header Transport

HTTP headers carry base64url-encoded (no padding) canonical protobuf bytes (or canonical JSON projection with identical field names):

1. Server `402 Payment Required` -> `PAYMENT-REQUIRED`: `X402PaymentRequired` (`x402_version = 2`, `scheme = exact | pf-fastpay-settled`, `request_hash`, `nonce`, `pay_to`, `max_amount_atoms`, `expires_at_unix_ms`; `network` uses CAIP-2 format such as `postfiat:devnet-2`, distinct from L1 `chain_id` `postfiat-devnet-2`).
2. Client retry -> `PAYMENT-SIGNATURE`: `X402PaymentSignature` carrying the signed FastPay transfer (with `request_hash` anchored in its `pf.ptr` v5 `INLINE` memo) or consensus-lane `issued_payment_v2`, plus immutable `order_hash` / `tx_hash`.
3. Server `200 OK` -> `PAYMENT-RESPONSE`: `X402PaymentResponse` carrying `settled = true` and `FastPayPaymentRef`.

## 6. Pillar 4 NFT Metadata and Burn-First Migration Rules

### 6.1 One Byte Stream, One Hash (`pf.nft.metadata.v1`)

1. Serialize `postfiat.nft.v1.NftMetadata` and wrap it in a `VISIBILITY_PUBLIC` Pillar 2 `Envelope` signed by the on-chain `nft.issuer` ML-DSA-65 or root-authority ML-DSA-87 key.
2. Pin the raw `Envelope` bytes to IPFS as a CIDv1 `raw` block.
3. On-chain `nft_mint` records `metadata_uri = "ipfs://" + multibase_cid` (`<= 256` bytes) and `metadata_hash = lowercase_hex(SHA3-384(raw_envelope_bytes))` (96 lowercase hex chars = 48 bytes, within `MAX_NFT_METADATA_HASH_BYTES = 64`).
4. Verifiers MUST check ALL three invariants: `SHA3-384(raw_envelope_bytes) == nft.metadata_hash`, `Envelope.sender_pubkey` binds to `nft.issuer`, and `Envelope.signature` verifies over the raw-byte preimage.

### 6.2 Burn-First Migration Claim and Partitioned Serials

Before prompting any irreversible old-chain `NFTokenBurn`:

1. Claimant signs `MigrationClaim` (`pf.nft.claim.v1`) inside a PUBLIC `Envelope` with their `postfiatl1v2` account key.
2. Migration service durably persists and pins the signed claim envelope to IPFS, yielding `claim_cid` (stored in `OriginProvenance.claim_cid` for offline verification) and `claim_hash = SHA-256(raw_claim_envelope_bytes)` (placed in the old-chain `NFTokenBurn` memo).
3. Serial numbers partition cleanly between fresh native mints (`bit 63 = 0`) and deterministic migrated mints (`bit 63 = 1`):
   ```text
   digest          = SHA3-384("postfiat.nft.migrated_serial.v1\x00"
                              || source_chain_utf8 || "\x00"
                              || uppercase(nftoken_id))
   migrated_serial = (1 << 63) | (u64_be(digest[0..8]) & 0x7fff_ffff_ffff_ffff)
   ```
4. Optional `RETIREMENT_MODE_PIN_ONLY` uses `PinOnlyProvenance` (`pf.nft.provenance.v1`) anchored via a Pillar 2 self-payment and MUST render strictly as *Recorded Provenance*, never as a migrated live NFT.

## 7. Pillar 1 Hive Governance Packet and Anchor Rules

1. **Authority binding:** `AuthorityBinding` pins `authorized_accounts` (1-of-1 founder at launch; `signer_set_id` and `threshold` support future multi-sig stewards without schema changes) and embeds `founder_nostr_pubkey`. Explorers MUST render `CONTENT_KIND_GOVERNANCE (12)` timelines ONLY when anchored by a pinned authorized account.
2. **Single-block snapshot:** Every `SnapshotSourceRecord` inside `ProtocolSnapshot` (`pf.governance.snapshot.v1`) pins L1 reads to one `finalized_block_height` and stores `raw_response_sha256` and `raw_response_cid`. `finalized_block_hash` is the 48-byte SHA3-384 chain hash matching `BlockHeader.block_hash`.
3. **Carry-over accountability:** Every `GovernancePacket` (`pf.governance.packet.v1`) explicitly scores every deliverable carried over from the prior session (`DONE`, `IN_PROGRESS`, `NOT_DONE`, or `DROPPED`) with zero automatic PFT bounties.
4. **Canonical transcript root:** `SessionTranscript` orders included events strictly by server `receipt_seq` (preventing client timestamp backdating) and commits to:
   ```text
   transcript_root_sha256 = SHA-256(
       "postfiat.governance.transcript_root.v1\x00"
    || concat_i(u64_be(receipt_seq_i) || bytes32(nostr_event_id_i) || raw_event_sha256_i)
   )
   ```
5. **Two-pass prompt-injection isolation:** `GovernanceMinutes` separates Pass 1 (`previous_deliverables_review`, `decisions`, `next_deliverables`, citing only founder and agenda events) from Pass 2 (`community_input`, quoted data).
6. **Custody-safe deterministic rulings:** `RulingAnchor` (`pf.governance.ruling.v1`) is emitted ONLY when `run_deterministic_ruling` is explicitly flagged by the founder. The external compute runner is read-only and never holds a founder signing key; the founder signs `approvals[]` on review.
7. **On-chain anchoring:** Governance artifacts are wrapped in PUBLIC Pillar 2 `Envelope`s (`body_encoding = BODY_ENCODING_CANONICAL_JSON` or `PROTOBUF`) and anchored on `postfiatl1v2` via `payment_v2` `pf.ptr` v5 memos with `kind = CONTENT_KIND_GOVERNANCE (12)` and `thread_id = session_id`.

---

# Part II: v2 Target Cryptographic Architecture (Normative Specification — Not Yet Built)

> **Implementation Boundary:** Sections 8 through 14 define the normative Phase 0 errata and v2 target architecture (`Envelope.version = 2`, `MessageHeader.protocol_version = 2`). None of these rules are deployed on `main` today (`42cdd44e0`); they govern the upcoming shared Rust core and SDK rollout.

## 8. Pinned X-Wing Profile, RFC 9180 HPKE Base and HSM Packaging (Phase 0 & v2)

### 8.1 Normative X-Wing Draft Pin (`draft-connolly-cfrg-xwing-kem-11`)

Because `wallet-proxy/message-protocol.js` on `main` already uses `@noble/post-quantum` `0.7.1`, pinning **`draft-connolly-cfrg-xwing-kem-11`** in Phase 0 preserves compatibility with existing `wallet-proxy` ciphertexts while blocking incompatible `draft-00` crates (such as legacy `xwing-kem.rs`):

1. **Exact sizes and security target:** `ML-KEM-768` (`1,184 B` ek, `1,088 B` ct) concatenated with `X25519` (`32 B` pk, `32 B` epk) gives `len(pk) == 1,216`, `len(ct) == 1,120`, and `len(sk) == 32`. X-Wing targets **128-bit / NIST PQC Level 1 hybrid confidentiality (using ML-KEM-768 for a Level 3 lattice margin)**, not CNSA 2.0 Level 5. X-Wing's combiner MUST NOT be modified to wrap ML-KEM-1024.
2. **Expansion and combiner:** `expandDecapsulationKey(sk)` computes `SHAKE256(sk, 96 * 8)` to derive `(sk_M, sk_X, pk_M, pk_X)`. The combiner computes `ss = SHA3-256(ss_M || ss_X || ct_X || pk_X || 0x5c2e2f2f5e5c)`.
3. **Constant-time backends:** All five SDKs MUST run constant-time decapsulation. `python/postfiat_rpc` MUST replace unbacked `encap_fn`/`decap_fn` callbacks with a sanctioned **Rust `PyO3` backend** (wrapping RustCrypto `x-wing` + `hpke`) rather than pure-Python reference code, which leaks keys via timing.
4. **Implicit rejection:** `ML-KEM-768.Decap` returns pseudorandom `ss_M` on invalid ciphertext and `X25519` does not abort on low-order points. `XWing.Decap` never returns a cryptographic error; authenticity rests strictly on downstream AEAD verification of `wrapped_cek` and `cek_commitment`.

### 8.2 Seed-to-Keypair Boundary and Expanded-Key Non-Export

1. **One-shot wallet seeds (Phase 0 & v2):** Wallets pass 32-byte `kem_seed` values directly as `sk` via seed constructors or HPKE `DeserializePrivateKey(sk)` (identity on `sk`). Wallets MUST NOT pass `kem_seed` to HPKE `DeriveKeyPair(ikm)`, which adds an extra `SHAKE256(ikm, 32 * 8)` hash.
2. **PQ-MLS TreeKEM node keys:** Inside PQ-MLS ratchet trees, `node_secret[n]` and `external_secret` have length `KDF.Nh` (32 B for `0xF001`, 48 B for `0xF002`) and MUST use standard RFC 9180 `KEM.DeriveKeyPair(ikm)`.
3. **Non-export of expanded keys and cache invalidation (Phase 0 & v2):** Implementations MUST NOT serialize, back up, or transmit expanded decapsulation keys (`sk_M || sk_X`) between implementations. Only the 32-byte seed `sk` may cross storage boundaries. High-throughput services MAY cache expanded keys strictly in non-exportable RAM zeroized on drop, and MUST immediately evict and zeroize any cached expanded key upon expiry (`expires_at_unix_ms + 14d` grace) or upon receiving a valid `MessageKeyRevocation` / `PrekeyRevocationV2`.

### 8.3 Mandatory FIPS 203 §7.2 Validation and Pre-Slice Length Checks

1. **Encapsulation key check (Phase 0 & v2):** Every `MessageKeyBinding` verifier, Pillar 6 registrar, and `Encap` caller MUST verify that every 12-bit polynomial coefficient is strictly `< 3329`:
   - X-Wing (`ML-KEM-768`, `1,184 B` ek): validate **`pk[0..1152]`** (`3 * 256` coefficients; bytes `1152..1184` carry `rho`).
   - `ML-KEM-1024` (`1,568 B` ek): validate **`pk[0..1536]`** (`4 * 256` coefficients; bytes `1536..1568` carry `rho`).
   - *FIPS 203 §7.3 decapsulation key check waiver:* Because decapsulation keys are always expanded locally from a 32-byte seed `sk` (`expandDecapsulationKey(sk)`) and never imported in expanded form, the FIPS 203 §7.3 decapsulation key consistency check is waived per `draft-connolly-cfrg-xwing-kem-11`.
2. **Batch failure handling:** Both HPKE `DeserializeError` and `EncapError` map to the same batch-abort path. If any recipient key fails validation in a multi-recipient envelope, the sender MUST abort envelope creation and report the offending account/device rather than silently omitting a recipient.
3. **Pre-slice length checks (Phase 0 & v2):** Before slicing `ct[0..1088]` and `ct[1088..1120]`, every decoder (including `wallet-proxy/message-protocol.js` `decodeRecipientWrap`) MUST enforce `len(ct) == 1,120`, `len(pk) == 1,216`, `len(sk) == 32`, `len(wrapped_cek) == 48`, and (in v1) `len(wrap_nonce) == 24`.

### 8.4 RFC 9180 HPKE Base Mode, Body AEAD Suites, IANA Gate and HSM Packaging

1. **Hybrid one-shot suite (`CIPHER_SUITE_XWING_HPKE_BASE_V2 = 4`):** Uses RFC 9180 HPKE Base mode with X-Wing (provisional `kem_id = 0x647a` / `25722`), `HKDF-SHA256` (`0x0001`), and `ChaCha20Poly1305` (`0x0003`) to wrap the 32-byte `CEK`, and encrypts `padded_body` with **`XChaCha20-Poly1305`** (24-byte nonce, `HKDF-SHA256` per-chunk KDF). **Pre-mainnet IANA gate:** Both `draft-connolly-cfrg-xwing-kem-11` (`0x647a`) and `draft-ietf-hpke-pq-03` (`0x0042`) use provisional Internet-Draft HPKE codepoints; before mainnet freeze, Post Fiat verifies IANA registration status and locks each suite ID permanently (a locked suite ID never mutates its `kem_id`; if `0x647a` remains unfinalized while FIPS 203 `ML-KEM-1024` stabilizes first, institutional traffic defaults to `suite 7`).
2. **CNSA 2.0 / FIPS 140-3 HSM suite (`CIPHER_SUITE_MLKEM1024_HPKE_BASE_V2 = 7`):** Uses pure FIPS 203 `ML-KEM-1024` + `HKDF-SHA384` (`0x0002`) + `AES-256-GCM` (`0x0002`) HPKE Base mode (`1,568 B` pk / `1,568 B` ct, NIST Level 5, tracking `draft-ietf-hpke-pq-03` provisional `kem_id = 0x0042`) to wrap the 32-byte `CEK`, and encrypts `padded_body` with **`AES-256-GCM`** (12-byte nonce, `HKDF-SHA384` per-chunk KDF). To compensate for standalone `ML-KEM-1024` lacking key/ciphertext binding, suite `7` binds `SHA-256(pk)` into `hpke_wrap_info_v2` and `SHA-256(ct)` into `hpke_wrap_aad_v2` ([Section 12.2](#122-closing-identity-misbinding-uks-and-hpke-sealopen-aad)).
3. **ASN.1 / PKCS#8 HSM packaging:** Custodians importing or exporting X-Wing seeds outside protobuf use the draft private-enterprise OID `1.3.6.1.4.1.62253.25722` (migrating if a permanent RFC OID is assigned). `AlgorithmIdentifier.parameters` MUST be absent (never ASN.1 `NULL`), raw key bytes MUST carry no extra `OCTET STRING` wrapping, `SubjectPublicKeyInfo` `BIT STRING` maps MSB-to-LSB with 0 unused bits, `CERT-KEY-USAGE` is `{keyEncipherment}`, and PKCS#8 `OneAsymmetricKey` pins `version = 0` (`v1`) carrying only the 32-byte seed with `publicKey` omitted.

## 9. Epoch Key Lifecycle, Multi-Device Bindings and Revocation (v2)

### 9.1 Per-Device Weekly CSPRNG Epoch Keys Decoupled from `wallet_master_entropy`

1. **Per-device isolation (`MAX_DEVICES_PER_ACCOUNT = 8`):** Each active device holds a 16-byte CSPRNG `device_id` and generates its own independent per-epoch KEM keypair. Private messaging keys never sync across devices. Senders wrap one-shot envelopes to all active non-expired `device_id` keys of each recipient within the 64-private / 16-sealed wrap caps.
2. **Independent CSPRNG weekly epoch keys with 48-hour overlap:** Each `(device_id, key_epoch)` (`>= 1`) MUST generate a fresh 32-byte seed `sk_epoch` directly from OS/hardware CSPRNG (never derived from `wallet_master_entropy` or a chained epoch root). Devices rotate every **7 days** (`ACTIVE_BINDING_LIFETIME_MS = 604,800,000`), MAY pre-publish `key_epoch + 1` up to **48 hours before `expires_at_unix_ms`** so brief offline windows near rollover do not interrupt delivery, retain `sk_epoch` for a **14-day post-expiry grace window** (`21 days` total), and then zeroize `sk_epoch`.

### 9.2 `MessageKeyBindingV2`: Expiry, Capabilities, Monotonic Epochs and Revocations

Helper encoding: `canonical_u32_list(xs) = u32_be(len(xs)) || u32_be(xs[0]) || ... || u32_be(xs[n-1])` (sorted strictly ascending, deduplicated). `MessageKeyBindingV2` ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) signs over:

```text
key_bind_preimage_v2 =
    "postfiat-l1-v2/message-key-bind/v2\x00"
 || u32_be(signature_algorithm)
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(account))  || account
 || device_id                                       // 16 B
 || u32_be(len(kem_public_key)) || kem_public_key   // 1,216 B X-Wing or 1,568 B ML-KEM-1024
 || key_id                                          // 32 B SHA-256(kem_public_key)
 || u64_be(created_at_unix_ms)
 || u64_be(expires_at_unix_ms)                      // 0 < expires - created <= 7 days
 || u32_be(key_epoch)                               // >= 1, monotonic per (account, device_id)
 || u64_be(sender_key_epoch)                        // 0 for legacy ML-DSA-65; >= 1 for ML-DSA-87
 || canonical_u32_list(protocol_versions)           // unknown / GREASE values ignored
 || canonical_u32_list(supported_cipher_suites)
```

Mandatory rules:
1. **Distribution & Pillar 6 precedence:** Zero-balance devices publish signed `MessageKeyBindingV2` records to Post Fiat's off-chain key directory (`wallet-proxy` / federated mirrors). Once an account registers on Pillar 6, on-chain `message_key` / `root_authority` bindings override off-chain records.
2. **Asymmetric expiry:** Verifiers MUST reject expired bindings (`now > expires_at_unix_ms` or lifetime `> 7 days`) when encrypting new outgoing messages, while permitting historical offline signature verification and key-refresh rotations.
3. **Capability-list ignore-unknown rule:** Readers MUST ignore unrecognized IDs (including GREASE values) inside `protocol_versions[]` and `supported_cipher_suites[]` and select the highest mutually supported suite.
4. **End-to-end UKS defense:** Consensus validators cannot run secret randomized KEM encapsulation deterministically. End-to-end UKS defense is enforced directly by binding `recipient_account_utf8` and `SHA-256(pk)` into `hpke_wrap_info_v2` ([Section 12.2](#122-closing-identity-misbinding-uks-and-hpke-sealopen-aad)) and authenticating `intended_recipients[]` inside `SealedInnerPayload`.
5. **Monotonic `(device_id, key_epoch)` and Signed Revocations:** Clients persist `(account, device_id) -> highest_seen_key_epoch` and reject lower epochs or conflicting public keys. On compromise, the account signs `MessageKeyRevocation` (`"postfiat-l1-v2/message-key-revoke/v2\x00" || ...`) or `PrekeyRevocationV2` (`"postfiat-l1-v2/prekey-revoke/v2\x00" || ...`) and immediately purges the compromised private key locally.

### 9.3 Off-Chain Relay Threat Model and Cryptographic Safety Number

Before Pillar 6 on-chain identity minting, `MessageKeyBindingV2` and PQXDH prekey bundles traverse untrusted relays:
1. **Disjoint multi-relay batches:** When uploading one-time prekey batches to multiple independent relays, a device MUST publish **strictly disjoint Merkle batches** (distinct `batch_epoch` and non-overlapping `(OPK_B, PQOPK_B)` keys) to each relay so two relays cannot dispense the same one-time key to different senders.
2. **Anti-Sybil rate limits, adaptive throttling and failover:** Relays gate prekey fetches with per-requester anti-Sybil controls (L1 account-existence/stake-weighted tiering or hashcash PoW plus 5 fetches/requester/hour) and dispense Merkle leaves in CSPRNG-randomized order. Under abnormal per-target fetch spikes, relays escalate PoW/stake difficulty for unauthenticated requesters rather than imposing a hard global cap that could block legitimate senders when `require_onetime_prekey == true`. If one relay reports `PQOPK_B` exhaustion or fails delivery, senders fail over to a secondary relay before falling back to `PQSPK_B`. Wallets independently audit inventory across all configured relays.
3. **Cryptographic safety number & normative `SlhDelegationCert` verification:** Clients enforce Trust-On-First-Use (TOFU) pinning plus out-of-band fingerprint verification binding actual long-term public keys (the 64-byte SLH-DSA root public key for `pf<64-hex>` accounts, or the 1,952-byte ML-DSA-65 public key for legacy `pf<40-hex>` accounts):
   ```text
   id_commit(X)  = u32_be(len(account_X)) || account_X || SHA-256(root_identity_pubkey_X)
   safety_number = SHA-256(
       "postfiat-l1-v2/safety-number/v2\x00"
    || chain_id_utf8 || "\x00"
    || min_bytes(id_commit(A), id_commit(B))
    || max_bytes(id_commit(A), id_commit(B))
   )
   ```
   Zero-balance `pf<64-hex>` accounts prior to Pillar 6 registration MAY attach `SlhDelegationCert` ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) inside `PrekeyBundleV2` and `PqxdhInitialHeader`. Verifiers MUST enforce four checks on every `SlhDelegationCert`: (1) `derive_root_address(slh_root_pk) == account`; (2) `everyday_ml_dsa_87_pk == ik_sig_pub`; (3) `chain_id` and `sender_key_epoch` match the enclosing bundle or envelope; and (4) `not_before_unix_ms <= now <= not_after_unix_ms` with `not_after_unix_ms - not_before_unix_ms <= 90 days` and valid `SLH-DSA-SHA2-256s` signature over `slh_delegation_preimage_v2`.

## 10. Forward-Secrecy and Post-Compromise-Security 1:1 Sessions: PQXDH + Triple Ratchet (v2)

### 10.1 Unified Traffic Partitioning

| Workload | Examples | v2 Cipher Suite | Security & Scaling Properties |
|---|---|---|---|
| **Interactive 1:1 private & ephemeral threads (`2` parties)** | `pf.message.text.v1` (`CONTENT_KIND_CHAT`), `POINTER_FLAG_EPHEMERAL`, institutional desk 1:1 | `CIPHER_SUITE_PQXDH_TRIPLE_RATCHET_V2` (`5`) | Per-message FS + parallel classical & `256 B` ML-KEM Braid SPQR PCS (`~336 B` steady-state header) |
| **Recurring multi-party encrypted channels (`>= 3` members)** | Validator committees, syndicate desks, private working groups | `CIPHER_SUITE_PQ_MLS_V2` (`6`) | Per-message FS + `O(log N)` TreeKEM PCS + Authenticated DS + pre-Commit RBAC |
| **One-shot anchored & small-fanout artifacts (`1..64` PRIVATE, `1..16` SEALED)** | `pf.reward.v1`, `pf.x402.request.v1`, single-shot notifications | `CIPHER_SUITE_XWING_HPKE_BASE_V2` (`4`) or `CIPHER_SUITE_MLKEM1024_HPKE_BASE_V2` (`7`) | Per-device 7d active / 21d retention FS; zero-round-trip delivery |
| **Public provenance & governance artifacts** | `pf.nft.metadata.v1`, `pf.nft.claim.v1`, `pf.governance.*` | `CIPHER_SUITE_NONE` (`1`) | Public integrity & non-repudiable ML-DSA-87 / ML-DSA-65 signing |

### 10.2 PQXDH Prekey Bundle (Pinned `ML-KEM-1024` and Bounded Merkle Batches)

`CIPHER_SUITE_PQXDH_TRIPLE_RATCHET_V2` pins **`pqkem = ML-KEM-1024`** (`1,568 B` ek, `1,568 B` ct, NIST Level 5) exclusively. Every device publishes `PrekeyBundleV2` ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)):

1. **64-bit truncated-hash key IDs:** Every `id_ik_dh`, `id_spk`, `id_pqspk`, `id_opk`, `id_pqopk`, and `pqopk-root` key ID is `u64_be(SHA-256(encoded_key_bytes)[0..8])` (providing negligible collision risk within a single device's prekey namespace).
2. **Self-contained `IkDhBinding` and decoupled epoch retention:** `IkDhBinding` carries `(sender_device_id, sender_ik_dh_prekey_epoch, created_at_unix_ms, expires_at_unix_ms, signature_algorithm, ik_dh_pub, ik_dh_sig)` for offline verification. Rotated `IK_dh` keys (`<= 90d` active) MUST be retained for a **14-day grace window** (`104 days` total) before zeroization. Devices MUST retain historical `IK_sig_B` public keys by `sender_key_epoch` for at least **44 days** (covering the full 30d + 14d Merkle batch lifetime) and MUST re-sign active bundles upon `IK_sig_B` rotation so `AD_pqxdh` reconstructs cleanly.
3. **Normative prekey signing preimages (decoupled epochs, explicit `EncodeEC`/`EncodeKEM`, `signature_algorithm`, `opk_batch_size`):**
   ```text
   prekey_sig_preimage(role_tag, signature_algorithm, role_epoch, batch_epoch, opk_batch_size, key_id_u64, encoded_key_bytes) =
       role_tag                                // "postfiat-l1-v2/{ik-dh|spk|pqspk|pqopk-root}/v2\x00"
    || u32_be(signature_algorithm)
    || u32_be(len(chain_id)) || chain_id
    || u32_be(len(account))  || account
    || device_id || u64_be(sender_key_epoch) || u32_be(role_epoch)
    || u32_be(batch_epoch) || u32_be(opk_batch_size)
    || u64_be(created_at_unix_ms) || u64_be(expires_at_unix_ms)
    || u64_be(key_id_u64) || u32_be(len(encoded_key_bytes)) || encoded_key_bytes
   ```
   Epoch fields are decoupled by role so rotating `SPK_B`/`PQSPK_B` never invalidates `IK_dh` or active Merkle batches: `ik-dh` sets `role_epoch = sender_ik_dh_prekey_epoch`, `batch_epoch = 0`, `opk_batch_size = 0`; `spk`/`pqspk` set `role_epoch = prekey_epoch`, `batch_epoch = 0`, `opk_batch_size = 0`; `pqopk-root` sets `role_epoch = 0`, `batch_epoch >= 1`, `opk_batch_size >= 1`, and `key_id_u64 = u64_be(SHA-256(opk_merkle_root)[0..8])`. Here `encoded_key_bytes` MUST apply `EncodeEC(k) = 0x05 || k` (33 B) for `ik-dh`/`spk`, `EncodeKEM(k) = 0x51 || k` (1,569 B) for `pqspk`, and the raw 32-byte `opk_merkle_root` for `pqopk-root`. `SPK_B` and `PQSPK_B` rotate every **`<= 7 days`** (recommended **`72 hours`** for high-security desks) and are retained for at most `14 days` post-expiry (`<= 21 days` total, or `17 days` under 72-hour rotation) unless revoked. `SPK_B` is Bob's initial DH ratchet public key.
4. **Bounded RFC 6962 Merkle batches (`500` keys institutional default / `1,000` high-volume / `100` mobile):**
   - Leaf hash (`0x00` prefix): `SHA-256(0x00 || "postfiat-l1-v2/pqopk-leaf/v2\x00" || chain_id_utf8 || "\x00" || account_utf8 || "\x00" || device_id || u32_be(batch_epoch) || u64_be(id_opk_i) || u64_be(id_pqopk_i) || EncodeEC(OPK_B[i]) || EncodeKEM(PQOPK_B[i]))`.
   - Internal node hash (`0x01` prefix): `SHA-256(0x01 || left || right)`; verifiers MUST enforce `opk_leaf_index < opk_batch_size` and execute the exact **RFC 6962 §2.1.1 audit-path verification algorithm** using the signed `opk_batch_size` from `PrekeyBundleV2` (eliminating ambiguous non-power-of-two leaf promotion).
   - **Batch TTL:** Each `opk_merkle_root` batch has a bounded **`30-day` active lifetime + `14-day` grace window** (`44 days` total), after which any unconsumed private keys are zeroized.
   - One ML-DSA-87 signature covers the 32-byte root: a **500-key institutional batch** is `804,627 B` (`785.8 KiB` upload vs. `3,040.5 KiB` individually signed; `288 B` depth-9 proof per fetch); a **100-key mobile batch** is `164,627 B` (`160.8 KiB` vs. `608.1 KiB`; `224 B` depth-7 proof per fetch). Institutional threads default to `require_onetime_prekey = true` and log/alert any `PQSPK_B` fallback.

### 10.3 PQXDH Handshake, Sender/Receiver Checklists, Wire Framing and Deferred Deletion

1. **Sender-side `PrekeyBundleV2` verification checklist:** Before encapsulating, Alice MUST:
   - (a) Verify `IK_sig_B` against Pillar 6 on-chain `account.root_authority` (or verify `SlhDelegationCert` per [Section 9.3](#93-off-chain-relay-threat-model-and-cryptographic-safety-number) item 3 + TOFU safety number for zero-balance accounts).
   - (b) Persist and enforce **three independent monotonic high-water marks** per `(account, device_id)`: `(highest_seen_ik_dh_prekey_epoch, highest_seen_prekey_epoch, highest_seen_batch_epoch)`.
   - (c) Reject any bundle whose epochs fall at or below local `PrekeyRevocationV2` cutoffs (`sender_ik_dh_prekey_epoch <= revoked_through_ik_dh_prekey_epoch`, `prekey_epoch <= revoked_through_prekey_epoch`, or `batch_epoch <= revoked_through_batch_epoch`).
   - (d) Verify all three `(created, expires)` windows against `now <= expires` AND their maximum TTL caps (`IK_dh <= 90d`, `SPK/PQSPK <= 7d`, `batch <= 30d`), and verify all ML-DSA prekey signatures over `prekey_sig_preimage`.
   - (e) Verify `opk_leaf_index < opk_batch_size` and the RFC 6962 §2.1.1 Merkle audit path when `pqpk_is_onetime == true`.
   - (f) Run FIPS 203 §7.2 validation on `PQPK_B[0..1536]`.
2. **Encodings, hedged randomness & uniform X25519 check:** `EncodeEC(k) = 0x05 || k` (33 B) and `EncodeKEM(k) = 0x51 || k` (1,569 B); `DecodeEC`/`DecodeKEM` reject invalid prefixes or lengths. `ML-KEM-1024.Encaps` SHOULD hedge OS CSPRNG randomness with device entropy. All five SDKs MUST reject any X25519 output equal to `0x00^32`.
3. **Hybrid shared secret & mandatory Alice zeroization:**
   ```text
   DH1 = X25519(IK_dh_A, SPK_B);   DH2 = X25519(EK_A, IK_dh_B)
   DH3 = X25519(EK_A, SPK_B);      [DH4 = X25519(EK_A, OPK_B)]
   KM  = 0xff^32 || DH1 || DH2 || DH3 [|| DH4] || SS_PQ
   SK  = HKDF-SHA512(ikm=KM, salt=0x00^64,
           info="postfiat-l1-v2/pqxdh/v2\x00curve=X25519\x00hash=SHA-512\x00pqkem=ML-KEM-1024\x00" || chain_id_utf8, L=32)
   SK_ec   = HKDF-SHA512(ikm=SK, salt=0x00^64, info="postfiat-l1-v2/tr-sk-ec/v2", L=32)
   SK_scka = HKDF-SHA512(ikm=SK, salt=0x00^64, info="postfiat-l1-v2/tr-sk-scka/v2", L=32)
   ```
   Immediately upon deriving `(SK_ec, SK_scka)`, Alice MUST zeroize `ek_a_priv`, `DH1..DH4`, `SS_PQ`, `KM`, and `SK`, retaining only the public `PqxdhInitialHeader` bytes until Bob's first authenticated reply arrives.
4. **Full per-device `AD_pqxdh` & wire framing (core `suite 5`; sealed 1:1 deferred):**
   ```text
   AD_pqxdh = "postfiat-l1-v2/pqxdh-ad/v2\x00" || chain_id_utf8 || "\x00"
           || u32_be(len(sender_account))    || sender_account    || sender_device_id    || u64_be(sender_key_epoch)
           || u32_be(len(recipient_account)) || recipient_account || recipient_device_id || u64_be(recipient_key_epoch)
           || SHA-256(IK_sig_A) || SHA-256(IK_sig_B)
           || EncodeEC(IK_dh_A) || EncodeEC(IK_dh_B) || EncodeKEM(PQPK_B)
   ```
   - **In `VISIBILITY_PRIVATE` (`CIPHER_SUITE_PQXDH_TRIPLE_RATCHET_V2 = 5`):** `Envelope.encryption_header_bytes` encodes `EncryptionHeaderV2` ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) carrying `cipher_suite = 5`, `pqxdh_initial_header` (message 1 and initial burst until reply), and `triple_ratchet_header`, covered by the outer ML-DSA signature (`signing_preimage_v2`).
   - **Deferred future work — `VISIBILITY_SEALED` 1:1 ratcheted chat (`CIPHER_SUITE_SEALED_PQXDH_V2 = 8` reserved):** Sealed 1:1 ratcheted sessions are **explicitly deferred** beyond Phase 2 and MUST NOT be implemented without Double Ratchet Rev 4 §4 Header Encryption (to hide `session_id` and turn cadence from untrusted relays) plus a dedicated ProVerif/CryptoVerif proof covering sealed composition. Until then, sealed traffic uses one-shot `suite 4`/`7` ([Section 12.3](#123-encrypted-inner-header-sign-then-encrypt-preimage-and-on-chain-pfptr-honesty)) or PQ-MLS (`suite 6`).
5. **Receiver-side verification, session-first lookup, durable deferred commit & Bob zeroization:**
   - Alice prepends the identical `PqxdhInitialHeader` to every outgoing message until receiving Bob's first authenticated reply. If a malicious relay double-dispensed a one-time prekey, Bob silently drops the duplicate handshake (preventing prekey-consumption oracle leaks); Alice times out and fails over to a secondary relay to retry with a fresh bundle (never auto-downgrading to `PQSPK_B` when `require_onetime_prekey == true`).
   - Bob indexes active sessions by domain-separated `session_id = handshake_id = SHA-256("postfiat-l1-v2/handshake-id/v2\x00" || ik_dh_pub || ek_a_pub || ct_pq)`. On any message carrying `PqxdhInitialHeader`, Bob FIRST checks for an active session matching `handshake_id`; if found, Bob routes directly into that Triple Ratchet session.
   - **Normative receiver-side verification checklist (new session):** Before accepting a new `PqxdhInitialHeader`, Bob MUST: (a) authenticate `IK_sig_A` against Pillar 6 `account.root_authority` (or verify `SlhDelegationCert` per [Section 9.3](#93-off-chain-relay-threat-model-and-cryptographic-safety-number) item 3 + TOFU safety number); (b) verify `IkDhBinding` (`ik_dh_sig` over `prekey_sig_preimage("postfiat-l1-v2/ik-dh/v2\x00", ...)`, `now <= expires_at_unix_ms <= created + 90d`, `sender_device_id`, monotonic `highest_seen_ik_dh_prekey_epoch`, and `sender_ik_dh_prekey_epoch > revoked_through_ik_dh_prekey_epoch`); (c) look up `id_ik_dh_b`, `id_spk_b`, and `id_pqpk_b` strictly in Bob's **local** prekey database (rejecting mismatches with `pqpk_is_onetime` and mixed `id_opk_b` states); and (d) if `PQSPK_B`, check his **crash-atomic on-disk 21-day replay cache** (`handshake_id`, purged only after `PQSPK_B` zeroization).
   - **Deferred commit & mandatory Bob zeroization:** Bob commits session creation, `(OPK_B, PQOPK_B)` deletion, and durable `PQSPK_B` replay-cache insertion ONLY AFTER `AES-256-GCM-SIV` decryption, zero-padding validation, `pqxdh_ad_hash` verification, and ML-DSA verification all succeed. Immediately after deriving `(SK_ec, SK_scka)` — or immediately on any verification/decryption failure — Bob MUST zeroize `DH1..DH4`, `SS_PQ`, `ct_pq`, `KM`, and `SK`.
   - Bob's initial DH ratchet executes automatically inside `RatchetReceiveKey` on Alice's first message (no duplicate DH ratchet).
   - **Simultaneous initiation tie-breaker:** Order lexicographically by **`(canonical_account, device_id)`**. The smaller tuple assumes the `A2B` role (keeping the session it initiated) and the larger assumes the `B2A` role (switching to the session initiated by the smaller tuple). Discard and zeroize the losing session after draining at most **16** in-flight messages or **1** DH turn.

### 10.4 Parallel Triple Ratchet (`ec_state` || ML-KEM Braid SPQR)

v2 instantiates **Double Ratchet Revision 4 §§3, 5, 6, 7** over §3 headers, pinning the companion **ML-KEM Braid** specification (`Revision 1`) to **`ML-KEM-1024`** with a single fixed **`256 B` Braid chunk size**. Each `1,568 B` `ek` or `ct` splits into `ceil(1,568 / 256) = 7` chunks (`14` turns per SCKA output key vs. `66` at `48 B`). Paying `208 B` more plaintext header per turn (`~336 B` vs. `~128 B`) cuts two-key post-quantum PCS healing latency `~4.7x` (`~28` vs. `~132` messages) while keeping off-chain headers `96.1%` smaller than a signed v1 envelope:

1. **Normative KDF table (secret chain key `ck` strictly in the PRF `salt` slot):**

| Function | Exact Construction (`HKDF-SHA512` / `HMAC-SHA512`) | Output |
|---|---|---|
| `KDF_RK(rk, dh_out)` | `HKDF-SHA512(salt=rk, ikm=dh_out, info="postfiat-l1-v2/dr-rk/v2", L=64)` | `(rk_new[32], ck_new[32])` |
| `KDF_CK(ck)` | Fail-closed if `ck == None`; else `ck_next = HMAC-SHA512(ck, 0x02)[0..32]`, `mk = HMAC-SHA512(ck, 0x01)[0..32]` | `(ck_next[32], mk[32])` |
| `KDF_SCKA_INIT(sk_scka)` | `HKDF-SHA512(salt=0x00^64, ikm=sk_scka, info="postfiat-l1-v2/spqr-init/v2", L=96)` | `(scka_rk[32], cks_a2b[32], ckr_a2b[32])` |
| `KDF_SCKA_RK(scka_rk, out)` | `HKDF-SHA512(salt=scka_rk, ikm=out, info="postfiat-l1-v2/spqr-rk/v2", L=96)` | `(scka_rk_new[32], cks_a2b[32], ckr_a2b[32])` |
| `KDF_SCKA_CK(ck, ctr)` | Fail-closed if `ck == None`; else `HKDF-SHA512(salt=ck, ikm=u64_be(ctr), info="postfiat-l1-v2/spqr-ck/v2", L=64)` | `(ck_next[32], pq_mk[32])` |
| `KDF_HYBRID(ec_mk, pq_mk)` | `HKDF-SHA512(salt=pq_mk, ikm=ec_mk, info="postfiat-l1-v2/tr-hybrid/v2", L=44)` | `(aead_key[32], aead_nonce[12])` |

2. **`A2B`/`B2A` swap, indexing & fail-closed `SealPrev` epoch GC:** Initiator (`A2B`) assigns `(CKs = cks_a2b, CKr = ckr_a2b)` on `KDF_SCKA_INIT` and every `KDF_SCKA_RK` advance; Responder (`B2A`) swaps to `(CKs = ckr_a2b, CKr = cks_a2b)`. `ec_n` is **0-based** (Double Ratchet §3.4) and `scka_n` is **1-based** (Braid SPQR §5.3), with `SkipMessageKeys` bounded by `<= MAX_SKIP` on both chains. `spqr_state` uses **`SealPrevSendingChain` / `SealPrevReceivingChain`** (`SCKA_HEADER(msg, pn, n)`), deriving `receiving_epoch` from `SCKAReceive` and failing closed if `receiving_epoch < current_epoch - 2` or if a sealed-chain index satisfies `scka_n == 0 || scka_n > sealed_pn` (allowing `1 <= scka_n <= sealed_pn`). Once a sealed epoch finishes all skipped keys or falls `> 2` epochs behind `current_epoch`, SDKs immediately zeroize and drop its `kdfchain` entry. If an SPQR epoch fails to advance across `128` consecutive authenticated turns, clients raise an operational PCS-stall UI/audit alert (never auto-triggering unthrottled re-handshakes). All five SDKs defer `DHs = GENERATE_DH()` and sending-chain derivation until **after `AES-256-GCM-SIV` authentication succeeds** (standardized identically across SDKs, preventing unauthenticated DoS on bogus turns).
3. **Zero-re-serialization header routing, single-use `(ec_mk, pq_mk)` & authenticated AEAD:** Steady-state messages carry raw serialized `EncryptionHeaderV2.triple_ratchet_header_bytes` (decoding to `TripleRatchetHeader { session_id, ec_dh_pub, ec_pn, ec_n, scka_pn, scka_n, scka_msg }`, [Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) where `session_id = handshake_id` resolves `(sender_device_id, recipient_device_id)` in `O(1)`. Each `(ec_mk, pq_mk)` pair MUST encrypt **exactly one** AEAD ciphertext (multi-chunk attachments split into separate ratcheted turns or encrypt under a fresh 32-byte CSPRNG attachment CEK inside one ratcheted body). Encrypt `padded_body` with **`AES-256-GCM-SIV`** (`RFC 8452`) using `(aead_key, aead_nonce) = KDF_HYBRID(ec_mk, pq_mk)` and associated data over the exact wire bytes:
   ```text
   AAD_tr = "postfiat-l1-v2/tr-aad/v2\x00"
         || u32_be(len(AD_pqxdh)) || AD_pqxdh
         || u32_be(len(triple_ratchet_header_bytes)) || triple_ratchet_header_bytes
         || SHA-256(header_bytes)
   ```
4. **Steady-state auth, DoS mitigation & revocation teardown:** PQXDH initial messages MUST carry an ML-DSA-87 / ML-DSA-65 signature. Off-chain steady-state turns authenticate `padded_body` and `Envelope.header_bytes` via `AES-256-GCM-SIV` over `AAD_tr` (with per-`session_id` failed-decrypt rate-limiting and relay transport auth to curb spoofed `session_id` flooding); optional on-chain anchored chat messages MAY attach an outer ML-DSA-87 signature. If a peer's `IK_sig` or `device_id` is revoked on-chain or via `PrekeyRevocationV2`, clients MUST immediately tear down and zeroize the active session and require a fresh PQXDH handshake.

### 10.5 Atomic Rollback, Independent `MKSKIPPED` Maps, At-Rest Storage and Ephemeral Deletion

1. **Delta-staged atomic rollback & `MAX_SKIP = 500`:** Every receive stages state updates via a lightweight delta journal (avoiding full `MKSKIPPED` copying on untrusted packets) and commits atomically ONLY after `AES-256-GCM-SIV` decryption and zero-padding validation succeed. Per-chain skip is capped at **`MAX_SKIP = 500`** (`2 * MAX_SKIP <= 1,000` across old + new chains, matching Double Ratchet §8.4).
2. **Independent `MKSKIPPED` maps with deterministic eviction:** Per Double Ratchet Rev 4 §§3.2, 5.3, 6.2, 8.4, 8.7, `ec_state.MKSKIPPED[(dh, n)]` and `spqr_state.MKSKIPPED[epoch][n]` remain **independent maps**, each capped at **`1,000` entries** with purely deterministic message/epoch-based eviction (NO wall-clock TTL). Each entry records `(recv_seq, insertion_ordinal, spqr_epoch_at_skip)`. When a map exceeds `1,000` entries — or when a received message advances past **`2` completed SPQR epochs** or **`2,000` authenticated session messages** — each map deterministically evicts its oldest entries by `(recv_seq, insertion_ordinal)` (preserving cross-SDK determinism per DR §8.7).
3. **At-rest encrypted storage:** Because flash wear-leveling and SQLite WAL files can retain deleted keys on disk, wallets MUST store ratchet state inside an encrypted keystore (such as OS Keychain or SQLCipher with `PRAGMA secure_delete = ON` and immediate WAL checkpoints after deletion).
4. **Confidential Ephemeral & Tombstone hard-gate:** Clients MUST **refuse to emit** `POINTER_FLAG_EPHEMERAL (0x04)` or `POINTER_FLAG_TOMBSTONE (0x08)` on **confidential (`VISIBILITY_PRIVATE` or `VISIBILITY_SEALED`)** v1 static envelopes or one-shot HPKE suites (`suite 4`, `suite 7`) lacking per-message key deletion (`VISIBILITY_PUBLIC` ephemeral hints such as inline x402 `V2B` carry no confidentiality claim and remain permitted). On ratcheted (`suite 5`) and PQ-MLS (`suite 6`) sessions, under `POINTER_FLAG_EPHEMERAL (0x04)`, compliant clients zeroize `aead_key` immediately on read and do not persist plaintext beyond the configured window; under `POINTER_FLAG_TOMBSTONE (0x08)`, compliant clients trigger a ratchet/epoch turn and purge local cached plaintext. *(IPFS ciphertexts remain immutable; forward secrecy prevents compromised devices from decrypting past blocks once compliant endpoints delete their keys.)*

### 10.6 Opt-In Archival Recovery Mode (Preserving Default Forward Secrecy)

Default v2 sessions delete consumed keys, so a device restored solely from a 24-word recovery phrase cannot decrypt historical ratcheted chats. Users or regulated desks needing archive recovery may explicitly opt into:
- **Encrypted Local/Cloud History Vault:** Client backs up its own decrypted history encrypted under an independent user-held vault secret outside the L1 signing seed (OFF by default).
- **Compliance Archive Dual-Wrap:** Regulated desk explicitly dual-wraps a copy to a declared hardware-custodied archive public key; the authenticated session header (`MessageHeader` additive fields 20–21, [Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) MUST set `archival_escrow_active = true` with the 32-byte `archive_key_fingerprint` so counterparties see a clear UI notice before sending confidential messages.

## 11. Multi-Party Group Channels: PQ-MLS and TreeKEM (v2)

### 11.1 Small-Fanout Thread-Membership Consistency (`1..64` PRIVATE, `1..16` SEALED)

In v1, `RecipientWrap[]` already sits inside signed `encryption_header_bytes`, so third parties cannot tamper with the wrap list. To prevent a malicious sender from quietly altering membership between messages in the same thread (and to bind intended recipients inside sealed inner payloads), v2 adds a 32-byte `recipient_set_hash` over **deduplicated, sorted canonical intended recipient account strings** (ignoring per-device wrap multiplicity):

```text
recipient_set_hash = SHA-256(
    "postfiat-l1-v2/recipient-set/v2\x00"
 || concat_sorted_unique_utf8(u32_be(len(acct_i)) || acct_i)
)
```

Recipients verify `recipient_set_hash` against the deduplicated recipient account set in `RecipientWrap[]` (`PRIVATE`) or `inner_header.intended_recipients[]` (`SEALED`) and against **expected thread membership**, defined normatively as the identical sorted unique `intended_recipients` set pinned in the thread's initial signed genesis message (`thread_id`) or its latest authorized membership-update message.

### 11.2 PQ-MLS Group Protocol (`CIPHER_SUITE_PQ_MLS_V2`, RFC 9420)

For recurring multi-party encrypted channels (`>= 3` members), v2 specifies **PQ-MLS** conforming to **RFC 9420** (via a shared Rust/OpenMLS core with a custom PQ crypto-provider plugin scoped in the Phase 3 audit). Every Post Fiat MLS private-use codepoint occupies a distinct non-overlapping ID across registries: cipher suites `0xF001` / `0xF002`, `GroupInfo` extension `ratchet_tree_manifest = 0xF003`, `GroupContext` extension `RbacPolicy = 0xF004`, and `CredentialType` `PostFiatDeviceCredential = 0xF005`.

| Suite Name | Provisional Wire ID | Security Level | Standard HPKE KEM / KDF / AEAD & `DeriveKeyPair` | Hash / MAC / Signature Encoding |
|---|---:|---|---|---|
| `MLS_128_XWING_CHACHA20POLY1305_SHA256_MLDSA87` | `0xF001` | 128-bit / NIST L1 hybrid conf (ML-KEM-768 margin); L5 auth | X-Wing (`0x647a` provisional pending IANA gate; `KDF.Nh = 32 B` -> `SHAKE256(ikm, 32*8)` -> `GenerateKeyPairDerand`) / `HKDF-SHA256` / `ChaCha20Poly1305` | `SHA-256` / `HMAC-SHA256` / raw FIPS 204 pure-mode `ML-DSA-87` (`2,592 B` pk, `4,627 B` sig) |
| `MLS_256_MLKEM1024_AES256GCM_SHA384_MLDSA87` | `0xF002` | NIST L5 / CNSA 2.0 conf & auth (FIPS 140-3 HSM compatible) | Standard `ML-KEM-1024` (`draft-ietf-hpke-pq-03`, `0x0042` provisional; `KDF.Nh = 48 B` -> `SHAKE256(ikm, 64*8)` -> `(d[32], z[32])` -> `KeyGen_internal`) / `HKDF-SHA384` / `AES-256-GCM` | `SHA-384` / `HMAC-SHA384` / raw FIPS 204 pure-mode `ML-DSA-87` (`2,592 B` pk, `4,627 B` sig) |

*Standard HPKE compliance:* Suite `0xF002` uses unmodified `draft-ietf-hpke-pq-03` (`0x0042`) with NO custom KEM post-combiner, preserving bit-for-bit FIPS 140-3 HSM compatibility and relying on RFC 9420 §7.6's provisional `GroupContext` (which commits to `tree_hash`) inside HPKE `EncryptContext`.

Mandatory RFC 9420 invariants:

1. **Authenticated Delivery Service (DS) Total Ordering, `PrivateMessage` Framing & `ProposalRef` Support:**
   - **Unified `ds_seq` handshake ordering (zero insider deadlock or fork):** All member messages — application messages, `Proposal`s, and `Commit`s — use **`PrivateMessage`** framing (binding `chain_id` into `PrivateMessage.authenticated_data`, padding `PrivateMessageContent` to **64-byte multiples** using native RFC 9420 §6.3.1 trailing `0x00` bytes, and transmitted as raw `MLSMessage` frames without outer `Envelope` wrapping per [Section 12.5](#125-normative-recipient-decryption-and-verification-state-machine)). Because `PrivateMessage` payloads are opaque to the DS, the DS MUST NOT lock an epoch on the first received Commit. Instead, the DS authenticates submissions via per-member DS transport credentials with rate limiting and assigns a **single unified monotonic sequence number (`ds_seq = 1, 2, ...`) across all epoch-`e` handshake messages (both `Proposal`s and `Commit`s)**. Clients enforce causal delivery of `ds_seq 1..S-1` before evaluating a Commit at `ds_seq = S`, require every `ProposalRef` in Commit `S` to resolve strictly to a Proposal with `ds_seq < S` (otherwise Commit `S` is deterministically invalid for every honest member simultaneously), and **deterministically adopt the first cryptographically valid Commit in `ds_seq` order**.
   - `PublicMessage` framing is restricted strictly to `external`, `new_member_proposal`, and `new_member_commit` per RFC 9420 §6, and MUST bind `chain_id` into `PublicMessage.authenticated_data`.
   - Member `Commit` messages MUST support both **`ProposalOrRefType = proposal(1)`** (inline committer-authored proposals) and **`ProposalOrRefType = reference(2)` (`ProposalRef`)** per RFC 9420 §12.4. Clients cache verified Proposals locally indexed by `MakeProposalRef(AuthenticatedContent)` (RFC 9420 §12.1).
   - **Atomic Commit staging:** Clients MUST stage all ratchet-tree mutations, key-schedule derivations, and epoch-`e` secret deletions in a provisional transaction, committing state, delivering `Welcome` messages, and zeroizing `init_secret[e]` ONLY after observing the Commit win canonical `ds_seq` order AND verifying `confirmation_tag` (zeroizing provisional state on invalid Commits or conflict).
   - **Split-view detection against an untrusted DS:** Institutional channels anchor periodic `epoch_authenticator` (or `confirmed_transcript_hash`) digests onto L1 `payment_v2` memos (or compare `epoch_authenticator` out-of-band across members per RFC 9420 §8.7) to detect DS equivocation.
2. **Deterministic Pre-Commit Admin RBAC (`RbacPolicy` `0xF004`, RFC 9420 TLS Encoding):**
   - Groups register `GroupInfo` extension `ratchet_tree_manifest` (`0xF003`), `GroupContext` extension `RbacPolicy` (`0xF004`), and both `CredentialType` values `basic(0x0001)` (restricted strictly to `ExternalSender` entries) and `PostFiatDeviceCredential` (`0xF005`, mandatory for all group member `LeafNode`s) in **`RequiredCapabilities`**. Verifiers MUST reject any member `LeafNode` whose `credential_type != PostFiatDeviceCredential(0xF005)`.
   - `RbacPolicy` is encoded in RFC 9420 §2.1 TLS presentation language ([Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) and authorizes `GroupContextExtensions`, `ReInit`, `PreSharedKey`, `Add`, and `Remove` proposals strictly from immutable Commit inputs (NO wall-clock checks and NO asynchronous revocation queries inside RBAC authorization):
     - Standard RFC 9420 `Remove (0x0003)` and `GroupContextExtensions (0x0007)` remain **completely unmodified and strictly singular per RFC 9420 §12.2** (preserving upstream OpenMLS wire compatibility). A `Remove` proposal is authorized if authored by a pre-Commit admin member, an enumerated `ExternalSender` matched by **`SHA-256(ExternalSender.signature_key)`** against `ExternalSenderMask` (`bit 0 = Add`, `bit 1 = Remove`, `bit 2 = GroupContextExtensions`, `bit 3 = ReInit`, `bit 4 = PreSharedKey`; triggered by Pillar 6 revocation state or admin notification and committed by any active member via `ProposalRef`), or a non-admin voluntary **self-`Remove`** (committed by another member via `ProposalRef` per §12.2).
     - **Post-Commit headless-group guard & M-of-N institutional governance:** Clients MUST evaluate the **`>= 1` active admin leaf** invariant against the **post-Commit ratchet tree** (after applying all proposals in the Commit) and reject any Commit that leaves zero active leaves matching `RbacPolicy.admin_accounts`. Institutional groups requiring M-of-N (`>= 2`) admin approval for `GroupContextExtensions` or admin `Remove` route those governance actions through an enumerated **`ExternalSender` (RFC 9420 §12.1.8.1)** backed by an off-chain or L1 M-of-N threshold multisig that emits a single authorized proposal (preserving RFC 9420 §12.2 proposal uniqueness).
   - Every `GroupContextExtensions` (`0x0007`) proposal MUST preserve `RequiredCapabilities` (`0xF003`, `0xF004`, `0x0001`, `0xF005`) and a non-empty `RbacPolicy` admin set matching at least one active post-Commit leaf, and MUST NOT be bundled with other RBAC-gated proposals in the same Commit.
   - Any member MAY commit already-authenticated admin-signed, `ExternalSender`, or self-`Remove` proposals via `ProposalRef`, preserving commit-before-send.
3. **Parent-Hash, Welcome Validation and Suite-Aligned Out-of-Band `ratchet_tree`:**
   - Every `Commit` with `UpdatePath` computes `ParentHashInput`; joiners and members run the full RFC 9420 §12.4.3.1 checklist (all non-blank parent-hash checks, `unmerged_leaves`, `tree_hash`, `confirmation_tag`, and all-node `encryption_key` uniqueness).
   - Under `0xF002` (`~13.44 KiB`/leaf + `~1.59 KiB`/parent), a 256-member `ratchet_tree` is **`~3.76 MiB`** (crossing 1 MiB at ~68 members). Whenever `ratchet_tree > 768 KiB`, the sender generates a **fresh `KDF.Nh`-byte CSPRNG `tree_manifest_cek`** (`32 B` for `0xF001`, `48 B` for `0xF002`), encrypts each chunk `i` (and the root `Manifest` block under reserved `chunk_index = 0xFFFFFFFF`) using the **group's own MLS KDF and AEAD** (`key_i = ExpandWithLabel(tree_manifest_cek, "pf-tree-key", group_id || u64_be(epoch) || u32_be(i), AEAD.Nk)`, `nonce_i = ExpandWithLabel(tree_manifest_cek, "pf-tree-nonce", group_id || u64_be(epoch) || u32_be(i), AEAD.Nn)`, `AAD_i = group_id || u64_be(epoch) || u32_be(i)` — preserving FIPS 140-3 `AES-256-GCM` + `SHA-384` alignment on `0xF002`), and places `(manifest_cid_bin, tree_manifest_cek)` inside encrypted `GroupInfo` extension **`0xF003`** (avoiding any hash cycle). Joiners validate the fetched `ratchet_tree` against `GroupContext.tree_hash`, verify `GroupInfo.signature`, and immediately zeroize `tree_manifest_cek`.
4. **Deletion Schedule, Partitioned Skipped-Key Quotas and AEAD Volume Limits:**
   - Immediately upon consuming generation `j` of leaf `L` in epoch `n` (after `confirmation_tag` verification for Commits), clients zeroize `init_secret[n-1]`, `commit_secret`, `joiner_secret`, `psk_secret`, `epoch_secret`, `encryption_secret`, `tree_manifest_cek`, intermediate secret-tree path nodes from root to `L`, ratchet secrets `0..j`, and superseded TreeKEM node private keys.
   - Out-of-order generation keys and `sender_data_secret[e]` are retained for at most **`2` epoch advances** and then zeroized. To prevent single-insider DoS, skipped-key storage enforces aligned per-sender quotas (**`MAX_FORWARD = 256`**, **`MAX_SKIPPED_PER_SENDER = 256`**) partitioned independently into separate **handshake-ratchet** and **application-ratchet** budgets per sender so neither traffic class nor any insider can exhaust another member's budget.
   - Senders MUST trigger an epoch `Commit` before encrypting `2^23` messages or `64 GiB` in one epoch.
5. **Credentials (`PostFiatDeviceCredential` `0xF005`), Pillar 6 AS Determinism, Successor Continuity and Multi-Device Rules:**
   - PQ-MLS groups require **on-chain registered Pillar 6 accounts**. Active members use `PostFiatDeviceCredential` (`0xF005`, [Section 12.7](#127-v2-protobuf3-and-mls-schema-definitions)) carrying `account_pubkey` inline with **`not_after - not_before <= 30 days`**, signing directly over `LeafNode.signature_key` (legacy `pf<40-hex>` ML-DSA-65 accounts MAY delegate to ML-DSA-87 MLS leaf keys via the same preimage):
     ```text
     device_delegation_preimage_v2 =
         "postfiat-l1-v2/mls-device-cred/v2\x00"
      || u32_be(signature_algorithm)
      || u32_be(len(chain_id)) || chain_id
      || u32_be(len(account))  || account
      || u64_be(sender_key_epoch) || device_id
      || u64_be(not_before_unix_ms) || u64_be(not_after_unix_ms)
      || u32_be(len(account_pubkey)) || account_pubkey
      || u32_be(len(leaf_node_signature_key)) || leaf_node_signature_key
     ```
   - `ExternalSender` entries use RFC 9420 `basic(0x0001)` credentials carrying the canonical UTF-8 `account` identifier; verifiers MUST validate that `account` is an active Pillar 6 on-chain account whose authorized ML-DSA-87 signing key matches `ExternalSender.signature_key`.
   - **Clean credential lifecycle & RFC 9420 §5.3.2 / §7.3 rules:** PQ-MLS tree validation enforces `LeafNode.Lifetime <= 7 days` strictly at `KeyPackage`/`Add` verification time and waives `LeafNode.Lifetime` on already-committed ratchet-tree leaves during `Welcome`/`Commit` validation (relying on `PostFiatDeviceCredential`'s 30-day window per RFC 9420 §7.3). Active members issue an `Update` every `<= 7 days` with a fresh 30-day `PostFiatDeviceCredential`; admins or an `ExternalSender` remove `> 21-day` stale or revoked leaves prior to committing new `Add` proposals. Per RFC 9420 §5.3.2, verifiers MUST (a) accept `Update` proposals and Commits signed by an expired non-revoked leaf when the replacement `LeafNode` presents a valid unexpired `PostFiatDeviceCredential`, and (b) waive wall-clock `not_after` checks on historical Commits during offline catch-up while enforcing cryptographic signatures and Pillar 6 revocation state.
   - **Successor-credential continuity (RFC 9420 §5.3.2):** On every `Update` proposal and `Commit` `UpdatePath`, verifiers MUST enforce `new_leaf.credential.(account, device_id) == old_leaf.credential.(account, device_id)` so a member cannot hijack another identity or device slot in place.
   - Identity equivalence is **`(account, device_id)`** for BOTH §12.2 `Add` validation AND `ReInit`/`branch`, and `Add` validation MUST enforce `<= 8` active devices per `account` in the ratchet tree.
6. **`KeyPackage`s, Downgrade Protection and GREASE:**
   - Single-use `KeyPackage`s keep `leaf_node.encryption_key` distinct from `init_key` and zeroize `init_key` immediately after `Welcome` decryption; a last-resort `KeyPackage` carries the standard IANA `last_resort` extension (`0x000A`), retains `init_key` for at most `<= 7 days`, and rotates on replenishment (directories enforce 5-fetch/hour limits and `< 20` replenishment).
   - Creators MUST enforce RFC 9420 §11 downgrade checks (`0xF002 > 0xF001` preference or institutional `0xF002` floor against `LeafNode.capabilities.cipher_suites`) and verify `KeyPackage.version == MLSMessage.version`.
   - Unauthenticated `ExternalInit` / resync Commits are disabled by default (`ResumptionPSKUsage = application(1)` when enabled; stored `resumption_psk` capped at `2` epochs). Random `KDF.Nh`-byte `group_id`s are uniqueness-checked; removed members purge state immediately.
   - `LeafNode.capabilities` omits default proposal (`0x0001..0x0007`) and extension (`0x0001..0x0005`) types. Any GREASE value in `LeafNode.extensions` MUST also appear in `LeafNode.capabilities.extensions`, and GREASE values are FORBIDDEN in `GroupContext.extensions`, `GroupContextExtensions.extensions`, `Proposal.proposal_type`, `Credential.credential_type`, and internal capability lists.

## 12. Hardened `VISIBILITY_SEALED`, Padding, Verification and v2 Schemas (v2)

### 12.1 v2 Signing Preimage and Cipher-Suite-Bound AAD

```text
signing_preimage_v2 =
    "postfiat-l1-v2/message-envelope/v2\x00"
 || u32_be(version)
 || u32_be(signature_algorithm)
 || u32_be(len(sender_pubkey))           || sender_pubkey
 || u32_be(len(header_bytes))            || header_bytes
 || u32_be(len(encryption_header_bytes)) || encryption_header_bytes
 || u32_be(len(body_bytes))              || body_bytes

aad_context_v2 = SHA-256(
    "postfiat-l1-v2/message-aad/v2\x00"
 || chain_id_utf8 || "\x00"
 || u32_be(cipher_suite)
 || sender_pubkey_hash                   // SHA-256(sender_pubkey) for non-sealed; 0x00^32 for sealed v2
 || SHA-256(header_bytes)
 || u32_be(chunk_index)
)
```

### 12.2 Closing Identity Misbinding (UKS) and HPKE Seal/Open AAD

```text
hpke_wrap_info_v2 =
    "postfiat-l1-v2/hpke-wrap/v2\x00"
 || u32_be(cipher_suite)
 || aad_context_v2                       // binds wrap context & Context.Export tag to envelope header
 || SHA-256(recipient_kem_public_key)    // binds recipient pk locally (restores MAL-BIND-K-PK for ML-KEM-1024)
 || recipient_account_utf8               // binds intended recipient account without placing it on the wire

hpke_wrap_aad_v2 =
    if cipher_suite == CIPHER_SUITE_XWING_HPKE_BASE_V2 (4):
        aad_context_v2
    else if cipher_suite == CIPHER_SUITE_MLKEM1024_HPKE_BASE_V2 (7):
        aad_context_v2 || SHA-256(enc_ct)        // restores MAL-BIND-K-CT for standalone ML-KEM-1024
```

1. **HPKE wrap & open + domain-separated `cek_commitment`:** Senders call `(enc_ct, ctx) = SetupBaseS(recipient_kem_pk, hpke_wrap_info_v2)`, `wrapped_cek = ctx.Seal(hpke_wrap_aad_v2, CEK)`, and set `cek_commitment = SHA-256("postfiat-l1-v2/cek-commit/v2\x00" || CEK || aad_context_v2)`. Recipients call `ctx = SetupBaseR(enc_ct, local_sk, hpke_wrap_info_v2)`, `CEK = ctx.Open(hpke_wrap_aad_v2, wrapped_cek)`, and verify `cek_commitment` in constant time.
2. **Wire tag:** In `VISIBILITY_PRIVATE`, `RecipientWrap.recipient_key_id = SHA-256(recipient_kem_public_key)` and `RecipientWrap.recipient_account` carries the recipient address. In `VISIBILITY_SEALED`, `RecipientWrap.recipient_account` is empty on the wire, and the header-bound unlinkable wire tag is derived post-setup via native RFC 9180 **`ctx.Export("postfiat-l1-v2/sealed-recipient-tag/v2\x00" || hpke_wrap_aad_v2, 32)`** (requiring no raw `shared_secret` extraction, binding `SHA-256(enc_ct)` on suite 7, and preventing cross-envelope tag replay).

### 12.3 Encrypted Inner Header, Sign-Then-Encrypt Preimage and On-Chain `pf.ptr` Honesty

1. **`SealedInnerPayload` (1..16 recipients):** Sensitive metadata (`sender_account`, `sender_key_epoch`, `intended_recipients[]`, `schema_name`, `schema_id`, `thread_id`, `created_at_unix_ms`, `payment_ref`) and the sender's inner ML-DSA-87 / ML-DSA-65 signature sit inside `body_plaintext` before AEAD encryption:
   ```text
   sealed_inner_signing_preimage_v2 =
       "postfiat-l1-v2/sealed-inner/v2\x00"
    || u32_be(signature_algorithm)
    || u32_be(len(sender_pubkey))            || sender_pubkey
    || SHA-256(outer_header_bytes)
    || SHA-256(encryption_header_bytes)
    || recipient_set_hash                    // SHA-256 over sorted unique intended_recipients[] (1..16)
    || u32_be(len(inner_header_bytes))       || inner_header_bytes
    || u32_be(len(inner_body_bytes))         || inner_body_bytes
   ```
2. **16-wrap cap, random order & uniform errors:** The outer `Envelope` omits `sender_pubkey` and `signature`, caps `recipients[]` at **`MAX_SEALED_ENVELOPE_RECIPIENTS = 16`** (matching `DEFAULT_MAX_SEALED_SCAN_WRAPS = 16`), and shuffles `recipients[]` via OS CSPRNG. High-security SDKs SHOULD execute a constant-count scan over all wraps present (up to 16) and MUST return one opaque `DecryptionFailed` error on any failure.
3. **On-chain `pf.ptr` boundary:** Encrypting the inner header hides metadata on public IPFS, but an on-chain `pf.ptr` v5 transaction still exposes the L1 sender account. Senders anchoring sealed v2 envelopes on-chain MUST leave `Pointer.thread_id`, `Pointer.task_id`, and `Pointer.context_id` empty with generic `kind = CONTENT_KIND_CHAT` / `schema = 1`. Full sender-graph hiding requires off-chain relay delivery without an on-chain anchor.

### 12.4 Deterministic All-Zero Ciphertext Padding (One-Shot and 1:1 Envelopes)

v2 frames `body_plaintext` before AEAD encryption as:

```text
padded_body = u32_be(len(body_plaintext)) || body_plaintext || 0x00^(pad_len)
```

Let `bucket_size` be the smallest value in **`{256, 1024, 4096, 16384, 65536, 262144, 524288, 917504}`** bytes such that `bucket_size >= 4 + len(body_plaintext)`; then **`pad_len = bucket_size - (4 + len(body_plaintext))`** (the exact trailing zero-byte count excluding the 4-byte length prefix). The top bucket (`917,504 B = 896 KiB`) reserves `131,072 B (128 KiB)` inside the 1 MiB block limit for ML-DSA-87 pk+sig (`7,219 B`), up to 64 wraps (`83,712 B`), headers, and the 16 B AEAD tag (`~92 KiB <= 128 KiB`). Worst-case padding overhead is `393,215 B (384 KiB)` (minimum `0 B`). Any payload with `4 + len(body_plaintext) > 917,504` bytes MUST use a multi-chunk `Manifest` ([Section 4.4](#44-multi-chunk-manifest-up-to-16-mib)), where each chunk independently pads up to `917,504 B`. Receivers MUST verify `4 + body_len <= len(padded_body)`, confirm `len(padded_body)` is a valid bucket size, and reject any non-zero byte in `padded_body[4 + body_len ..]`. *(PQ-MLS `PrivateMessageContent` uses native RFC 9420 §6.3.1 trailing `0x00` padding instead of this `u32_be` prefix.)*

### 12.5 Normative Recipient Decryption and Verification State Machine

**Common Ingress (Steps 1–2, Envelope-Framed Traffic):**
1. **Verify IPFS CID (when IPFS-backed):** Check `cid_bin == 0x01 || 0x55 || 0x12 || 0x20 || SHA-256(raw_envelope_bytes)` over exact received bytes.
2. **Decode outer `Envelope`:** Refuse unknown fields, non-canonical varints, or `0`/unknown single-value enums; check `outer_header.visibility`.

**Path A — Non-Sealed Envelopes (`VISIBILITY_PUBLIC` and `VISIBILITY_PRIVATE`, excluding PQ-MLS):**
3. **Verify outer ML-DSA signature BEFORE nested decode (for signed envelopes):** Enforce exact lengths (`1,952 / 3,309` ML-DSA-65; `2,592 / 4,627` ML-DSA-87) and verify `Envelope.signature` over `signing_preimage_v2` (or `_v1`). *(Off-chain steady-state Triple Ratchet turns omit outer ML-DSA per [Section 10.4](#104-parallel-triple-ratchet-ec_state-ml-kem-braid-spqr) and authenticate both `padded_body` and `Envelope.header_bytes` via `AES-256-GCM-SIV` over `AAD_tr` with atomic rollback.)*
4. **Enforce sender binding:** Decode `MessageHeader` and require `Envelope.sender_pubkey` to bind to `MessageHeader.sender_account` (direct derivation or `account.root_authority`) AND match the on-chain tx signer when anchored.
5. **Check replay protection:** One-shot envelopes reject duplicates in `(sender_account, cid_bin)` (and `order_hash`/`tx_hash` for FastPay/x402); Triple Ratchet sessions rely on session-first `handshake_id` lookup and atomic consumed-key deletion (no monotonic `(Ns, Nr)` ingress filter).
6. **Recompute `aad_context_v2` independently:** Compute locally from `chain_id`, `cipher_suite`, `SHA-256(sender_pubkey)`, `SHA-256(header_bytes)`, and `chunk_index`; reject constant-time mismatches with the wire field.
7. **Validate wrap lengths and open HPKE Base:** Enforce exact ciphertext/wrap lengths (`1,120 B` X-Wing or `1,568 B` ML-KEM-1024, `48 B` `wrapped_cek`), open HPKE Base using `hpke_wrap_info_v2` and `hpke_wrap_aad_v2`, and verify mandatory 32-byte `cek_commitment`.
8. **Decrypt, verify zero-padding and zeroize:** Decrypt `body_bytes`, verify trailing `0x00` padding, and immediately zeroize `CEK` and HPKE context on both success and abort.

**Path B — Sealed v2 Envelopes (`VISIBILITY_SEALED`, Sign-then-Encrypt):**
3. **Verify empty outer auth and pre-decrypt `cid_bin` dedup:** Require `Envelope.sender_pubkey` and `Envelope.signature` to be empty, enforce `1 <= len(recipients) <= 16`, and reject duplicate `cid_bin` values.
4. **Recompute `aad_context_v2` independently:** Compute with `sender_pubkey_hash = 0x00^32`, `cipher_suite`, `SHA-256(outer_header_bytes)`, and `chunk_index`; reject wire mismatches.
5. **Bounded uniform-error HPKE scan:** Scan wraps (constant-count up to 16), validating exact ciphertext lengths before `SetupBaseR`, verifying `ctx.Export("postfiat-l1-v2/sealed-recipient-tag/v2\x00" || hpke_wrap_aad_v2, 32) == wrap.recipient_key_id`, running `ctx.Open(hpke_wrap_aad_v2, wrapped_cek)` with local `SHA-256(pk)` + `local_account_utf8`, and checking `cek_commitment`. Return opaque `DecryptionFailed` if no wrap matches.
6. **Decrypt, verify zero-padding, `intended_recipients[]` and inner signature:** Decrypt `body_bytes`, verify trailing `0x00` padding, decode `SealedInnerPayload`, confirm local `account` appears in `inner_header.intended_recipients[]`, recompute `recipient_set_hash`, verify `inner_signature` over `sealed_inner_signing_preimage_v2`, and record `(inner_header.sender_account, cid_bin)` in the replay cache.
7. **Mandatory zeroization:** Immediately zeroize `CEK`, HPKE context, and staged plaintext on both success and abort.

**Path C — PQ-MLS Group Frames (`CIPHER_SUITE_PQ_MLS_V2 = 6`):**
1. **Raw `MLSMessage` transport (no outer `Envelope`):** PQ-MLS application messages, Proposals, Commits, and Welcomes travel over the Delivery Service as raw RFC 9420 `MLSMessage` frames, **exempt from outer `Envelope` ML-DSA signing and plaintext `MessageHeader.sender_account`** so RFC 9420 §6.3.2 `SenderData` encryption hides sender identity from the DS and passive observers.
2. **RFC 9420 verification & replay protection:** Verify `MLSMessage.wire_format`, decrypt `SenderData` under `sender_data_secret[e]`, verify inner `FramedContentAuthData.signature` (`4,627 B` ML-DSA-87) against the sender's `LeafNode.signature_key` in the ratchet tree, enforce `(epoch, sender_leaf, generation)` consumed-key deletion, and zeroize consumed generation keys immediately.

### 12.6 CSPRNG Entropy and Multi-Chunk AEAD Hardening

1. **CSPRNG requirement:** All CEKs, nonces, `reuse_guard` bytes, KEM randomness, and epoch/ratchet seeds MUST originate from OS/hardware CSPRNG (`getrandom`, `node:crypto.randomBytes`, WebCrypto `getRandomValues`, Apple `SecRandomCopyBytes`).
2. **Suite-aligned per-chunk key derivation:** v2 multi-chunk `Manifest` payloads derive an independent 32-byte AEAD key per chunk using the suite's own KDF (`HKDF-SHA256` for suite `4`; `HKDF-SHA384` for suite `7`):
   ```text
   chunk_key_i = SuiteKDF(
       ikm  = CEK,
       salt = aad_context_v2_i,
       info = "postfiat-l1-v2/chunk-key/v2\x00" || u32_be(chunk_index),
       L    = 32
   )
   ```
3. **Suite-aligned nonce derivation, reuse guard and duplicate rejection:** Let `nonce_len = 24` for suite `4` (`XChaCha20-Poly1305`) and `nonce_len = 12` for suite `7` (`AES-256-GCM`). For each chunk `i`, producers derive `base_nonce_i = SuiteKDF(CEK, aad_context_v2_i, "postfiat-l1-v2/chunk-nonce/v2\x00" || u32_be(chunk_index), nonce_len)` and XOR a fresh 4-byte CSPRNG `reuse_guard` into the first 4 bytes (`aead_nonce_i = (base_nonce_i[0..4] XOR reuse_guard) || base_nonce_i[4..nonce_len]`), storing `aead_nonce_i` in `ManifestChunk`. Receivers MUST reject duplicate `aead_nonce` values across chunks while enforcing the 16 MiB total Manifest cap.

### 12.7 v2 Protobuf3 and MLS Schema Definitions

v2 **reuses the frozen v1 outer `Envelope` (`version = 2`), `RecipientWrap`, and `ManifestChunk` wire containers** from `proto/postfiat/message/v1/message.proto` without defining a new `EnvelopeV2`:
- `Envelope.header_bytes` carries `postfiat.message.v1.MessageHeader` extended additively with field numbers `18..21`. In `VISIBILITY_SEALED`, the outer `MessageHeader` sets `version = 2`, `visibility = VISIBILITY_SEALED`, `content_kind = CONTENT_KIND_CHAT`, `schema_name = "pf.message.text.v1"`, and `schema_id = 1`, leaving `sender_account`, `thread_id`, `task_id`, `context_id`, and `created_at_unix_ms` empty/0.
- `Envelope.encryption_header_bytes` carries `EncryptionHeaderV2` below (`RecipientWrap` leaves `wrap_nonce` empty in v2 HPKE suites `4` and `7`).

The following canonical protobuf3 definitions target `proto/postfiat/message/v2/message_v2.proto` (not yet built; PQ-MLS structs are encoded in RFC 9420 §2.1 TLS presentation language below):

```protobuf
syntax = "proto3";
package postfiat.message.v2;

enum CipherSuiteV2 {
  CIPHER_SUITE_V2_UNSPECIFIED = 0;
  CIPHER_SUITE_NONE = 1;
  // 2..3 reserved for v1 static suites (CIPHER_SUITE_XWING_HKDF_XCHACHA20 = 2)
  CIPHER_SUITE_XWING_HPKE_BASE_V2 = 4;
  CIPHER_SUITE_PQXDH_TRIPLE_RATCHET_V2 = 5;
  CIPHER_SUITE_PQ_MLS_V2 = 6;
  CIPHER_SUITE_MLKEM1024_HPKE_BASE_V2 = 7;
  // 8 reserved for future formally verified Sealed-PQXDH + §4 Header Encryption
}

// Additive v2 fields appended directly to postfiat.message.v1.MessageHeader (field numbers 18..21):
//   repeated string intended_recipients = 18; // sorted unique canonical accounts (inner sealed header)
//   bytes recipient_set_hash = 19;            // 32 B SHA-256 over sorted unique intended_recipients (§11.1)
//   bool archival_escrow_active = 20;         // true iff Compliance Archive Dual-Wrap active (§10.6)
//   bytes archive_key_fingerprint = 21;       // 32 B SHA-256(archive_pk); empty iff archival_escrow_active == false

message SlhDelegationCert {
  string chain_id = 1;
  string account = 2;
  uint64 sender_key_epoch = 3;
  bytes everyday_ml_dsa_87_pk = 4;          // 2,592 B
  uint64 not_before_unix_ms = 5;
  uint64 not_after_unix_ms = 6;             // <= not_before + 90 days
  uint32 slh_signature_algorithm = 7;       // SLH-DSA-SHA2-256s algorithm ID
  bytes slh_root_pk = 8;                    // 64 B SLH-DSA-SHA2-256s root public key (§4.1)
  bytes slh_signature = 9;                  // signs slh_delegation_preimage_v2 below
}

message MessageKeyBindingV2 {
  string chain_id = 1;
  string account = 2;
  bytes device_id = 3;                      // 16 B
  bytes kem_public_key = 4;                 // 1,216 B X-Wing or 1,568 B ML-KEM-1024
  bytes key_id = 5;                         // 32 B SHA-256(kem_public_key)
  uint64 created_at_unix_ms = 6;
  uint64 expires_at_unix_ms = 7;            // <= created + 7 days
  uint32 key_epoch = 8;                     // >= 1, monotonic per (account, device_id)
  uint64 sender_key_epoch = 9;              // 0 legacy; >= 1 root-authority
  repeated uint32 protocol_versions = 10;   // sorted ascending, unknown ignored
  repeated uint32 supported_cipher_suites = 11;
  uint32 signature_algorithm = 12;
  bytes account_pubkey = 13;
  bytes signature = 14;                     // signs key_bind_preimage_v2 (§9.2)
  SlhDelegationCert slh_delegation_cert = 15; // optional for zero-balance pf<64-hex> accounts
}

message MessageKeyRevocation {
  string chain_id = 1;
  string account = 2;
  bytes device_id = 3;                      // 16 B
  uint32 revoked_through_key_epoch = 4;     // revokes all key_epoch <= this value
  uint64 revoked_at_unix_ms = 5;
  uint64 sender_key_epoch = 6;
  uint32 signature_algorithm = 7;
  bytes account_pubkey = 8;
  bytes signature = 9;                      // signs message_key_revoke_preimage_v2 below
}

message IkDhBinding {
  bytes sender_device_id = 1;               // 16 B
  uint32 sender_ik_dh_prekey_epoch = 2;
  uint64 created_at_unix_ms = 3;
  uint64 expires_at_unix_ms = 4;            // <= created + 90 days
  uint32 signature_algorithm = 5;
  bytes ik_dh_pub = 6;                      // 32 B X25519
  bytes ik_dh_sig = 7;                      // ML-DSA-87 / ML-DSA-65 over prekey_sig_preimage("ik-dh")
}

message PrekeyBundleV2 {
  string chain_id = 1;
  string account = 2;
  bytes device_id = 3;                      // 16 B
  uint64 sender_key_epoch = 4;
  uint32 prekey_epoch = 5;                  // >= 1, monotonic per (account, device_id) for spk/pqspk
  uint32 signature_algorithm = 6;
  bytes ik_sig_pub = 7;                     // ML-DSA-87 (2,592 B) or ML-DSA-65 (1,952 B)
  SlhDelegationCert slh_delegation_cert = 8; // optional for zero-balance pf<64-hex>
  IkDhBinding ik_dh_binding = 9;
  uint64 spk_created_at_unix_ms = 10;
  uint64 spk_expires_at_unix_ms = 11;       // <= spk_created + 7 days (72h institutional)
  bytes spk_pub = 12;                       // 32 B X25519
  bytes spk_sig = 13;                       // prekey_sig_preimage("spk")
  bytes pqspk_pub = 14;                     // 1,568 B ML-KEM-1024
  bytes pqspk_sig = 15;                     // prekey_sig_preimage("pqspk")
  uint32 batch_epoch = 16;                  // >= 1 when one-time leaf present; 0 otherwise
  uint32 opk_batch_size = 17;               // total leaf count N in RFC 6962 batch (0 if no batch)
  uint64 batch_created_at_unix_ms = 18;
  uint64 batch_expires_at_unix_ms = 19;     // <= batch_created + 30 days
  bytes opk_merkle_root = 20;               // 32 B RFC 6962 root
  bytes opk_merkle_root_sig = 21;           // prekey_sig_preimage("pqopk-root")
  bytes opk_pub = 22;                       // 32 B X25519 (dispensed leaf; empty if exhausted)
  bytes pqopk_pub = 23;                     // 1,568 B ML-KEM-1024 (dispensed leaf; empty if exhausted)
  uint32 opk_leaf_index = 24;               // MUST satisfy opk_leaf_index < opk_batch_size
  repeated bytes opk_merkle_audit_path = 25; // 32 B RFC 6962 §2.1.1 sibling hashes
}

message PrekeyRevocationV2 {
  string chain_id = 1;
  string account = 2;
  bytes device_id = 3;                      // 16 B
  uint32 revoked_through_ik_dh_prekey_epoch = 4;
  uint32 revoked_through_prekey_epoch = 5;
  uint32 revoked_through_batch_epoch = 6;
  uint64 revoked_at_unix_ms = 7;
  uint64 sender_key_epoch = 8;
  uint32 signature_algorithm = 9;
  bytes account_pubkey = 10;
  bytes signature = 11;                     // signs prekey_revoke_preimage_v2 below
}

message PqxdhInitialHeader {
  bytes recipient_device_id = 1;            // 16 B
  uint64 recipient_key_epoch = 2;
  uint64 id_ik_dh_b = 3;
  uint32 batch_epoch = 4;
  uint64 id_spk_b = 5;
  uint64 id_opk_b = 6;                      // 0 iff pqpk_is_onetime == false
  uint64 id_pqpk_b = 7;
  bool pqpk_is_onetime = 8;
  IkDhBinding ik_dh_binding = 9;
  bytes ek_a_pub = 10;                      // 32 B X25519
  bytes ct_pq = 11;                         // 1,568 B ML-KEM-1024
  bytes pqxdh_ad_hash = 12;                 // 32 B SHA-256(AD_pqxdh)
  SlhDelegationCert sender_slh_cert = 13;   // optional for zero-balance pf<64-hex> initiators
}

message TripleRatchetHeader {
  bytes session_id = 1;                     // 32 B domain-separated handshake_id
  bytes ec_dh_pub = 2;                      // 32 B X25519
  uint32 ec_pn = 3;
  uint32 ec_n = 4;                          // 0-based (Double Ratchet §3.4)
  uint32 scka_pn = 5;
  uint32 scka_n = 6;                        // 1-based (Braid SPQR §5.3)
  bytes scka_msg = 7;                       // 256 B ML-KEM Braid chunk payload
}

message EncryptionHeaderV2 {
  uint32 cipher_suite = 1;                  // CipherSuiteV2 (4, 5, 7)
  bytes aad_context = 2;                    // 32 B aad_context_v2 (one-shot suites 4, 7)
  bytes body_nonce = 3;                     // 24 B XChaCha20-Poly1305 (suite 4) / 12 B AES-256-GCM (suite 7)
  bytes cek_commitment = 4;                 // 32 B SHA-256("postfiat-l1-v2/cek-commit/v2\x00" || CEK || aad_context)
  repeated bytes recipient_wraps = 5;       // serialized v1 RecipientWrap (suites 4, 7; wrap_nonce empty)
  PqxdhInitialHeader pqxdh_initial_header = 6;     // suite 5 initial burst until Bob replies
  bytes triple_ratchet_header_bytes = 7;    // raw serialized TripleRatchetHeader (hashed directly into AAD_tr)
}

message SealedInnerPayload {
  bytes inner_header_bytes = 1;             // MessageHeader (with intended_recipients[] & recipient_set_hash)
  bytes inner_body_bytes = 2;
  uint32 signature_algorithm = 3;
  bytes sender_pubkey = 4;
  bytes inner_signature = 5;
}

message RewardRewrapRequest {
  string chain_id = 1;
  string reward_id = 2;
  string recipient_account = 3;
  bytes new_device_id = 4;
  uint32 new_key_epoch = 5;
  bytes new_kem_public_key = 6;
  uint64 requested_at_unix_ms = 7;
  uint32 signature_algorithm = 8;
  bytes account_pubkey = 9;
  bytes signature = 10;                     // signs reward_rewrap_preimage_v2 below
}
```

**Byte-exact canonical signing preimages for auxiliary v2 records (preserving Part I's zero-re-serialization rule):**

```text
slh_delegation_preimage_v2 =
    "postfiat-l1-v2/slh-delegation/v2\x00"
 || u32_be(slh_signature_algorithm)
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(account))  || account
 || u64_be(sender_key_epoch)
 || u32_be(len(everyday_ml_dsa_87_pk)) || everyday_ml_dsa_87_pk
 || u64_be(not_before_unix_ms) || u64_be(not_after_unix_ms)
 || u32_be(len(slh_root_pk)) || slh_root_pk

message_key_revoke_preimage_v2 =
    "postfiat-l1-v2/message-key-revoke/v2\x00"
 || u32_be(signature_algorithm)
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(account))  || account
 || device_id || u32_be(revoked_through_key_epoch)
 || u64_be(revoked_at_unix_ms) || u64_be(sender_key_epoch)
 || u32_be(len(account_pubkey)) || account_pubkey

prekey_revoke_preimage_v2 =
    "postfiat-l1-v2/prekey-revoke/v2\x00"
 || u32_be(signature_algorithm)
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(account))  || account
 || device_id || u32_be(revoked_through_ik_dh_prekey_epoch)
 || u32_be(revoked_through_prekey_epoch) || u32_be(revoked_through_batch_epoch)
 || u64_be(revoked_at_unix_ms) || u64_be(sender_key_epoch)
 || u32_be(len(account_pubkey)) || account_pubkey

reward_rewrap_preimage_v2 =
    "postfiat-l1-v2/reward-rewrap/v2\x00"
 || u32_be(signature_algorithm)
 || u32_be(len(chain_id)) || chain_id
 || u32_be(len(reward_id)) || reward_id
 || u32_be(len(recipient_account)) || recipient_account
 || new_device_id || u32_be(new_key_epoch)
 || u32_be(len(new_kem_public_key)) || new_kem_public_key
 || u64_be(requested_at_unix_ms)
 || u32_be(len(account_pubkey)) || account_pubkey
```

**PQ-MLS RFC 9420 §2.1 TLS Presentation-Language Structs (`0xF003`, `0xF004`, `0xF005`):**

```text
// GroupInfo extension 0xF003 (ratchet_tree_manifest)
struct {
    opaque manifest_cid_bin[36];            // fixed 36 B CIDv1 raw SHA-256
    opaque tree_manifest_cek<V>;            // exact length KDF.Nh (32 B for 0xF001, 48 B for 0xF002)
} RatchetTreeManifestExt;

// GroupContext extension 0xF004 (RbacPolicy)
opaque CanonicalAccount<1..255>;

struct {
    opaque external_sender_sig_key_hash[32]; // SHA-256(ExternalSender.signature_key)
    uint32 allowed_proposal_mask;            // bit 0=Add, 1=Remove, 2=GroupCtxExt, 3=ReInit, 4=PSK
} ExternalSenderMask;

struct {
    CanonicalAccount admin_accounts<1..2^16-1>;  // sorted unique UTF-8 canonical accounts (non-empty)
    ExternalSenderMask external_masks<0..2^16-1>; // sorted strictly ascending by external_sender_sig_key_hash
} RbacPolicy;

// CredentialType 0xF005 (PostFiatDeviceCredential)
struct {
    opaque chain_id<1..255>;
    opaque account<1..255>;
    uint64 sender_key_epoch;
    opaque device_id[16];                   // fixed 16 B device identifier
    uint64 not_before_unix_ms;
    uint64 not_after_unix_ms;               // <= not_before + 30 days
    uint32 signature_algorithm;
    opaque account_pubkey<V>;               // Pillar 6 verified ML-DSA-87 (2,592 B) or ML-DSA-65 (1,952 B)
    opaque delegation_sig<V>;               // signs device_delegation_preimage_v2 over LeafNode.signature_key
} PostFiatDeviceCredential;
```

## 13. Reconciled Cryptographic Size, Bandwidth and Latency Budgets

Every figure below is computed directly from FIPS 203/204, `draft-connolly-cfrg-xwing-kem-11`, RFC 9180 HPKE, XChaCha20-Poly1305 / AES-256-GCM-SIV, and `crates/types/src/core_chain.rs`:

| Profile / Artifact | Key + Sig Overhead | KEM / Ratchet Wrap + Header Overhead | Reconciled Block / Bandwidth Impact |
|---|---:|---:|---|
| **`pf.ptr` v5 on-chain memo** | 0 B | 0 B | `<= 256 B` consensus cap; typical 61 B (V1), worst-case 202 B (V2A), inline x402 43 B (V2B) |
| **v1 Static Envelope (ML-DSA-65, 1 private recipient)** | `5,261 B` (`1,952 + 3,309`) | `1,284 B` wrap + `120 B` hdr = `1,404 B` | `6,665 B` total (`0.64%` of 1 MiB; `6,545 B` / `0.62%` crypto-only) |
| **v1 Static Envelope (ML-DSA-87, 1 private recipient)** | `7,219 B` (`2,592 + 4,627`) | `1,308 B` wrap + `120 B` hdr = `1,428 B` | `8,647 B` total (`0.82%` of 1 MiB; `8,527 B` / `0.81%` crypto-only; `+1,958 B` pk+sig delta vs. ML-DSA-65) |
| **v1 / v2 Max Private Fanout (`64` ML-DSA-87 wraps)** | `7,219 B` | `83,712 B` (v1) / `82,176 B` (v2 HPKE, `-1,536 B`) + `~500 B` hdr | `~89.3 KiB` total leaves **`~934.7 KiB`** for body inside 1 MiB (fits top `896 KiB` bucket; covers 8 eight-device accounts) |
| **v2 Max Sealed Fanout (`16` wraps, matching scan cap)** | `7,219 B` (inner) | `19,840 B` (v1) / `19,456 B` (v2 HPKE, `-384 B`) + `~500 B` hdr | `~26.9 KiB` total leaves **`~997.1 KiB`** for body inside 1 MiB (covers 2 eight-device accounts) |
| **v2 PQXDH + ML-KEM Braid Triple Ratchet (steady-state)** | `0 B` off-chain (session AEAD auth) / `7,219 B` if anchored | `~336 B/msg` (`256 B` Braid chunk + `32 B` DH + `48 B` hdr) | **Off-chain vs. signed v1:** `336 B` vs. `8,647 B` = **96.1% smaller** (omits per-msg ML-DSA; ~28-msg 2-key PQ-PCS). **Signed-to-signed anchored:** `7,555 B` vs. `8,647 B` = **12.6% smaller** (`76.5%` wrap/hdr reduction) |
| **v2 PQXDH Merkle Prekey Batch (`500` inst / `100` mobile)** | `4,627 B` (1 ML-DSA-87 sig over root) | `800,000 B` (500 keys) / `160,000 B` (100 keys) | **500-key:** `804,627 B` (`785.8 KiB` vs. `3,040.5 KiB` individual; `288 B` depth-9 proof). **100-key:** `164,627 B` (`160.8 KiB` vs. `608.1 KiB`; `224 B` depth-7 proof) |
| **v2 PQ-MLS Group (`N = 256` members, `0xF002`)** | `4,627 B` (inner ML-DSA-87 sig; pk in ratchet tree) | `O(1)` app msg; `8` copath wraps on Commit; `~3.76 MiB` `ratchet_tree` (`~13.44 KiB`/leaf) | Raw `MLSMessage` (no outer `Envelope` sig); `ratchet_tree` crosses 1 MiB at ~68 members -> encrypted multi-chunk `Manifest` (`<= 16 MiB`); Commits stay `O(log N)` |

## 14. Justified Architectural Divergences from Reference Literature

Post Fiat intentionally retains four architectural choices that diverge from pure consumer-messenger specs to serve institutional L1 requirements:

1. **Non-repudiable ML-DSA-87 / ML-DSA-65 signatures instead of deniable DH/XEdDSA:** Anchored on-chain artifacts (Task Node `pf.reward.v1` payouts, NFT provenance, x402 receipts, Hive governance rulings), PQXDH session handshakes, and PQ-MLS group messages require publicly verifiable post-quantum non-repudiation and active-quantum authentication. Off-chain steady-state 1:1 Triple Ratchet turns intentionally trade per-turn non-repudiation for `96.1%` lower wire overhead via `AES-256-GCM-SIV` (retaining optional outer ML-DSA-87 signing whenever anchored on-chain). Separating `IK_sig` from `IK_dh` also avoids unproven joint GapDH + UF-CMA key-reuse assumptions.
2. **Stateless one-shot envelopes for anchored on-chain artifacts:** Payment memos, reward notices, NFT metadata, and governance packets require zero-round-trip anchoring onto FastPay (~200 ms finality) and L1 blocks without prior interactive handshakes.
3. **L1 consensus identity (Pillar 6) instead of centralized X.509 CAs:** Binding messaging identities directly to consensus-enforced L1 accounts and `account.root_authority` eliminates centralized CA chokepoints.
4. **Canonical protobuf3 opaque byte-slice framing and raw fixed-length keys:** Opaque byte-slice signing prevents cross-language re-serialization drift across Rust, JS/TS, Python, and Swift SDKs while minimizing on-chain and IPFS overhead (while inner PQ-MLS payloads retain native RFC 9420 binary encoding and HSM custody uses ASN.1/PKCS#8 per [Section 8.4](#84-rfc-9180-hpke-base-mode-body-aead-suites-iana-gate-and-hsm-packaging)).

---

## 15. Deterministic Worked Hex Test Vectors (Contract C1 v1) and v2 Vector Gate

### 15.1 Contract C1 v1 Machine-Verified Vectors (On `main` Today)

The JSON block below is the machine-verified single source of truth checked in CI by `python3 scripts/test-message-protocol-vectors.py` (verifying every `.proto` message, enum, stated byte size, and vector decode, plus `protoc` decode/re-encode byte-identity round-trip checks when `protoc` is present).

Fixture note: To keep the Phase 0 structural wire vectors concise and human-inspectable, `Envelope` vectors (`V4`, `V5`, `V8`, `V9`) use deterministic 32-byte placeholder `sender_pubkey` (`a1 * 32`), `signature` (`b2 * 32`), compact `xwing_ciphertext` (`44 * 32`), and human-readable fixture account strings (e.g., `pf1sender0...` rather than production `pf<40-hex>` / `pf<64-hex>` hashes), and `V5` omits `cek_commitment`. Full normative lengths (1,952 B ML-DSA-65 pubkey, 3,309 B ML-DSA-65 signature, 1,216 B X-Wing pubkey, 1,120 B X-Wing ciphertext), `cek_commitment`, and blinded `SEALED` tags are verified in `wallet-proxy/test_message_protocol.js` and `python/tests/test_message_protocol.py`. Adding snapshotted `draft-connolly-cfrg-xwing-kem-11` Appendix C & D vectors (including 64-byte `eseed`) alongside `V5` is part of Phase 0 (Decision D6).

<!-- BEGIN_CANONICAL_TEST_VECTORS_JSON -->
```json
{
  "V1_POINTER_V5_PUBLIC_TEXT": {
    "proto_type": "postfiat.message.v1.Pointer",
    "memo_type_hex": "70662e707472",
    "memo_format_hex": "7635",
    "memo_data_hex": "0a24015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d100118042064320d7468726561642d63312d3030314002",
    "byte_len": 61,
    "cid_bin_hex": "015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d",
    "cid_multibase": "bafkreibkzqqj3knpgew6r2osaf24a5ncfmy3gknd43mfnxwjz5teg3kshu"
  },
  "V2A_POINTER_V5_WORST_CASE_BUDGET": {
    "proto_type": "postfiat.message.v1.Pointer",
    "memo_data_hex": "0a24015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d1002180c20012a287461736b2d323032362d31312d32372d3030303030303030303030303030303030303030303030313228676f762d73657373696f6e2d323032362d31312d32372d30303030303030303030303030303030313a286374782d736e617073686f742d323032362d31312d32372d303030303030303030303030303030314012521c6f72672e6578616d706c652e637573746f6d2e7061636b65742e7631",
    "byte_len": 202
  },
  "V2B_POINTER_V5_INLINE_X402": {
    "proto_type": "postfiat.message.v1.Pointer",
    "request_hash_hex": "ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb56",
    "memo_data_hex": "1003180e20920340064a20ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb56",
    "byte_len": 43
  },
  "V3_LEGACY_POINTER_V4_DECODE": {
    "proto_type": "postfiat.message.v1.LegacyPointerV4",
    "memo_type_hex": "70662E707472",
    "memo_format_hex": "7634",
    "memo_data_hex_upper": "0A3B6261666B726569676832616B69736361696C646371616273796733646672366368753366677072656769796D73636B376537617161347335327A791001180620012A107461736B2D6C65676163792D303034324001",
    "byte_len": 87
  },
  "V4_ENVELOPE_PUBLIC_TEXT": {
    "proto_type": "postfiat.message.v1.Envelope",
    "header_hex": "08011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a2a70663173656e6465723030303030303030303030303030303030303030303030303030303030303030305080a8f094ac33620d7468726561642d63312d303031",
    "body_hex": "0a1548656c6c6f20506f73742046696174204c31763221120a746578742f706c61696e",
    "signing_preimage_sha256_hex": "e9d50d27fa79f160fda793f8133fc9ce19f5a507ed539e2a4bbea19d67c53ba7",
    "envelope_hex": "0801127508011211706f7374666961742d6465766e65742d321a1270662e6d6573736167652e746578742e7631206428043001380140014a2a70663173656e6465723030303030303030303030303030303030303030303030303030303030303030305080a8f094ac33620d7468726561642d63312d30303122230a1548656c6c6f20506f73742046696174204c31763221120a746578742f706c61696e28013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "cid_bin_hex": "015512202acc209da9af312de8e9d20175c075a22b31b329a3e6d856dec9cf66436d523d",
    "cid_multibase": "bafkreibkzqqj3knpgew6r2osaf24a5ncfmy3gknd43mfnxwjz5teg3kshu"
  },
  "V5_ENVELOPE_PRIVATE_XWING_REWARD": {
    "proto_type": "postfiat.message.v1.Envelope",
    "order_hash_hex": "36480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af",
    "header_hex": "08011211706f7374666961742d6465766e65742d321a0c70662e7265776172642e763120c90128063002380140024a2a7066317461736b6e6f64653030303030303030303030303030303030303030303030303030303030303050e0fcf394ac335a107461736b2d7265776172642d303030317adf0108011211706f7374666961742d6465766e65742d321a3036480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af2230de06e9927f18fb6fe9f75ffd54b23cacd56d28635a61af2d85dbbc51e6fcf69510eab54bbb147ad64d87a878c8ba15df32035046543a2a7066317461736b6e6f646530303030303030303030303030303030303030303030303030303030303030422a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304880cab5ee01508208",
    "aad_context_hex": "b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b140",
    "derived_kem_seed_hex": "430e4662271619e3e43878bddafd267013540a0e72aec34a4eeb1225af12199a",
    "recipient_key_id_hex": "9f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4",
    "derived_wrap_kek_hex": "45276bc1f6737eded01434e1d9ab971820316dca764ac588b37c22e27061ca0a",
    "key_binding_preimage_sha256_hex": "6c4a3977bfc8b2f67e028c5b648d375fe21fe2dda86832e83ae6e5d0545560e4",
    "encryption_header_hex": "080212187777777777777777777777777777777777777777777777771a20b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b1402a1c706f7374666961742d6c312d76322f7877696e672d777261702f763132bc010a209f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4122a7066317265636970303030303030303030303030303030303030303030303030303030303030303030301a20444444444444444444444444444444444444444444444444444444444444444422185555555555555555555555555555555555555555555555552a30666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666",
    "signing_preimage_sha256_hex": "c95c8e29207b30d5a11fbe3881f0c86e011aef71a225ca751c3956f3a97a68f5",
    "envelope_hex": "080112d50208011211706f7374666961742d6465766e65742d321a0c70662e7265776172642e763120c90128063002380140024a2a7066317461736b6e6f64653030303030303030303030303030303030303030303030303030303030303050e0fcf394ac335a107461736b2d7265776172642d303030317adf0108011211706f7374666961742d6465766e65742d321a3036480e7b3e38fec90ea5af2b15296f17da4d38b0077e4a67328a9a5ff655e8490720a9c51be74ed2e609d6c385ffa4af2230de06e9927f18fb6fe9f75ffd54b23cacd56d28635a61af2d85dbbc51e6fcf69510eab54bbb147ad64d87a878c8ba15df32035046543a2a7066317461736b6e6f646530303030303030303030303030303030303030303030303030303030303030422a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304880cab5ee015082081a9b02080212187777777777777777777777777777777777777777777777771a20b57d20818e367f1b68e8707871f1c0c880305f1a2314e91e89a5b76322f8b1402a1c706f7374666961742d6c312d76322f7877696e672d777261702f763132bc010a209f72ea0cf49536e3c66c787f705186df9a4378083753ae9536d65b3ad7fcddc4122a7066317265636970303030303030303030303030303030303030303030303030303030303030303030301a20444444444444444444444444444444444444444444444444444444444444444422185555555555555555555555555555555555555555555555552a3066666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666666622408888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888888828013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "cid_bin_hex": "015512203bf9c430b3423d7503d30da0284e874248c2b6134e67834d14f8c4647551840f",
    "cid_multibase": "bafkreib37hcdbm2chv2qhuynuaue5b2cjdblme2om6bu2fhyyrshkumeb4"
  },
  "V6_MANIFEST_MULTICHUNK": {
    "proto_type": "postfiat.message.v1.Manifest",
    "manifest_hex": "0801108080601880804022186170706c69636174696f6e2f6f637465742d73747265616d2a1570662e646f63756d656e742e62756e646c652e76313004380242830112670a24015512200147e682a1ce4cf491afa19c10b08a40f6559f657576398a7788c37c60fcf88a109080401a3b6261666b72656961626937746966696f6f6a74326a646c35627471696c62637361367a6b7a367a6c766f79347975353469796e36676237687972691a18909090909090909090909090909090909090909090909090428501080112670a24015512205b914ae0bd580f1a94824cfc2cff2cf61c2988f46c36e00aa87c5e46ecb584c2109080201a3b6261666b72656963337366666f62706b7962346e6a6a61736d37717770366c6877647175797235646d67337161766b64346c7a646f7a6e6d6579691a18919191919191919191919191919191919191919191919191",
    "byte_len": 333
  },
  "V7_X402_HEADERS": {
    "required_proto_type": "postfiat.message.v1.X402PaymentRequired",
    "required_hex": "080210011a11706f7374666961743a6465766e65742d3220012a0350465430a08d063a2a7066317265636970303030303030303030303030303030303030303030303030303030303030303030304220ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb564a10c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c150e0cf8295ac335a2568747470733a2f2f6170692e706f7374666961742e6f72672f76312f696e666572656e6365621968747470733a2f2f783430322e706f7374666961742e6f7267",
    "signature_proto_type": "postfiat.message.v1.X402PaymentSignature",
    "signature_hex": "080210011a11706f7374666961743a6465766e65742d3220012a20ee159abe7875173448aac81f2ac10748b46f3f8261f8d78d2b2d98b063a2bb563210c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c13a30dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac4a20d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2d2",
    "response_proto_type": "postfiat.message.v1.X402PaymentResponse",
    "response_hex": "080210011adc0108011211706f7374666961742d6465766e65742d321a30dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac22304916711407090bb42c52ef59dac8aa31a97554a224b5e9283196f50ccc4c6451d7e80713ecec9d05515d0086f732f19932035046543a2a70663173656e646572303030303030303030303030303030303030303030303030303030303030303030422a70663172656369703030303030303030303030303030303030303030303030303030303030303030303048a08d06501a20faa9f094ac332a17706f7374666961742d666163696c697461746f722d7631",
    "dedup_order_hash_hex": "dbaa9afe5a060e7b3d3fa0a5d59bccdf2922f1bc179335d1a97884b99a9570ca258e7a6bfd8bef7c36f5e269a897bdac"
  },
  "V8_NFT_METADATA_AND_MIGRATION": {
    "claim_proto_type": "postfiat.nft.v1.MigrationClaim",
    "claim_hex": "08011211706f7374666961742d6465766e65742d321a14706f7374666961742d6c65676163792d7872706c2240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030312a22724f6c644f776e65724c656761637941646472657373303030303030303030303031322a7066317265636970303030303030303030303030303030303030303030303030303030303030303030303a135441534b4e4f44452d50524f46494c452d5631422a7066316e66746d696772303030303030303030303030303030303030303030303030303030303030303048baaffbe095f5ec9fe40150015887ad4b60a0b5f694ac336a650a24015512208e55e24fdf10441efc4371a93f29bf99eb0210d3be95719c3afd36c4dd47305210251a3b6261666b726569656f6b787265377879716971707079713372766537737470347a356d6262627535367376797a796f78356733636e32727a716b69",
    "claim_envelope_cid_multibase": "bafkreid72tro6pxpyto6x6oeqdnrwortn2gqhszmn3odovh7d4y6zv7oma",
    "claim_hash_hex": "7fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee60",
    "migrated_serial_uint64": 16447061904156710842,
    "metadata_proto_type": "postfiat.nft.v1.NftMetadata",
    "metadata_hex": "08011214506f737420466961742050726f66696c652023311a214d6967726174656420706f73742d7175616e74756d2070726f66696c65204e46542242697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72712a650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132f2010a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727112650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72711a09696d6167652f706e672001288008308008381c42301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b3a170a0474696572120747656e657369731a06737472696e6742590a135441534b4e4f44452d50524f46494c452d5631122a7066316e66746d69677230303030303030303030303030303030303030303030303030303030303030301a16506f737420466961742050726f66696c65204e4654734a7a0a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727110011a301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b201c5230158d8c492d5b612b047ec92cc7425d447b49f14541a81c83967c42c6515e4ae764b1cf63affa4777059ffad5917b88935a0943432d42592d342e30621a68747470733a2f2f706f7374666961742e6f72672f6e66742f316aee040a14706f7374666961742d6c65676163792d7872706c1240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030311a22724f6c644973737565724c65676163794164647265737330303030303030303030312222724f6c644f776e65724c6567616379416464726573733030303030303030303030312a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132404142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414238e0914340014a404344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434450a8ad4b5a660a24015512207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee6010ae041a3b6261666b72656964373274726f3670787079746f3678366f6571646e72776f72746e32677168737a6d6e336f646f766837643479367a76376f6d6162207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee606a650a240155122067cca5fef9729b0de598e232e3bd79771b21caa9d8ebbbfd7d5c5598b7055acf10231a3b6261666b72656964687a73733735366c73746d67366c676863676c723332366c78646d7134766b6f79356f353732376b346b776d6c6f626b327a3470baaffbe095f5ec9fe401721b0a0e6d6967726174696f6e5f776176651209666f756e6465722d31",
    "metadata_envelope_hex": "0801126708011211706f7374666961742d6465766e65742d321a1270662e6e66742e6d657461646174612e7631209003280d3001380140014a2a7066316e66746d696772303030303030303030303030303030303030303030303030303030303030303050b083f794ac3322b20b08011214506f737420466961742050726f66696c652023311a214d6967726174656420706f73742d7175616e74756d2070726f66696c65204e46542242697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72712a650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132f2010a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727112650a2401551220e4a307eb3fa590779ab780a48e91a7797d3120656472d60bfadbd4f6ad7d598c101c1a3b6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a72711a09696d6167652f706e672001288008308008381c42301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b3a170a0474696572120747656e657369731a06737472696e6742590a135441534b4e4f44452d50524f46494c452d5631122a7066316e66746d69677230303030303030303030303030303030303030303030303030303030303030301a16506f737420466961742050726f66696c65204e4654734a7a0a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727110011a301cf2f78f77f73b57a872a81634b406a1e4e23f394ba921eac5f43613d44e9f8815ff1ab572a753c30c9d7ce00a26354b201c5230158d8c492d5b612b047ec92cc7425d447b49f14541a81c83967c42c6515e4ae764b1cf63affa4777059ffad5917b88935a0943432d42592d342e30621a68747470733a2f2f706f7374666961742e6f72672f6e66742f316aee040a14706f7374666961742d6c65676163792d7872706c1240303030383030303036323033463439433231443544364530323243423136444533353338463234383636324643373343323941424136413930303030303030311a22724f6c644973737565724c65676163794164647265737330303030303030303030312222724f6c644f776e65724c6567616379416464726573733030303030303030303030312a42697066733a2f2f6261666b7265696865756d6436777035667362337a766e34617573686a646a337a70757973617a6c656f6c6c61783677333274336b32376b7a727132404142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414241424142414238e0914340014a404344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434443444344434450a8ad4b5a660a24015512207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee6010ae041a3b6261666b72656964373274726f3670787079746f3678366f6571646e72776f72746e32677168737a6d6e336f646f766837643479367a76376f6d6162207fd4e2ef3eefc4ddebf9c480db1b3a336e8d03cb2c6edc3754ff1f31ecd7ee606a650a240155122067cca5fef9729b0de598e232e3bd79771b21caa9d8ebbbfd7d5c5598b7055acf10231a3b6261666b72656964687a73733735366c73746d67366c676863676c723332366c78646d7134766b6f79356f353732376b346b776d6c6f626b327a3470baaffbe095f5ec9fe401721b0a0e6d6967726174696f6e5f776176651209666f756e6465722d3128013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "onchain_metadata_uri": "ipfs://bafkreiczlekh55wwngmvkywfi3igkp4gqm5tssvvhh34wxg4xf55kripji",
    "onchain_metadata_hash_sha3_384_hex": "58348df460ecc12e87eb48cd3e97604344b24734bca83955cee2e69ad78455aca54243f55fae787f15143244a2f7296b"
  },
  "V9_GOVERNANCE_PACKET_AND_LIFECYCLE": {
    "packet_proto_type": "postfiat.governance.v1.GovernancePacket",
    "packet_proto_hex": "08011212676f762d323032362d31312d32372d3030311a11706f7374666961742d6465766e65742d3220012a15476f7665726e616e63652053657373696f6e202331322852657669657720433120667265657a6520616e6420547261696e20412061637469766174696f6e2e3a9d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f726742650a24015512200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be101f1a3b6261666b726569616e643676723579707633367632616d647165726936366d637536376b61366f643376786f68626d78713673677a61326b6478794a200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be526c0a0b64656c69762d3030302d311212676f762d323032362d31312d32302d3030311a17467265657a652043312070726f746f20736368656d617320012a1a4d6572676564207769746820434920766563746f722067617465321270723a706f7374666961746c3176322363315a2741726520616c6c20362076616c696461746f727320726561647920666f7220547261696e20413f624c0a076465632d3030311217416374697661746520547261696e2041206865696768741a2653657420547261696e20412061637469766174696f6e20686569676874206174203530303030200172b0010a17686976652d676f762d323032362d31312d32372d30303110021802201e280f300a3819400f4a650a2401551220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9310081a3b6261666b7265696766326e7073327666676c6b6179337232357267647a71777a366935663661657878637167783271736632746f687a6b3236736d5220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9378c0c2fc94ac33",
    "packet_canonical_json_sha256_hex": "db5d97cc3a6980147fc30bdc058568732a9f4af9d68a7041a7fe347f6954b4f7",
    "packet_envelope_hex": "0801127f08011211706f7374666961742d6465766e65742d321a1770662e676f7665726e616e63652e7061636b65742e76312065280c3001380240014a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303050c0c2fc94ac336212676f762d323032362d31312d32372d30303122c5047b22617574686f72697479223a7b22617574686f72697a65645f6163636f756e7473223a5b22706631666f756e6465723030303030303030303030303030303030303030303030303030303030303030225d2c22666f756e6465725f6e6f7374725f7075626b6579223a2266306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630222c227369676e65725f7365745f6964223a22666f756e6465722d7631222c227468726573686f6c64223a312c22746f74616c5f7369676e657273223a317d2c22636861696e5f6964223a22706f7374666961742d6465766e65742d32222c22637265617465645f61745f756e69785f6d73223a313736343230313830303030302c2270726576696f75735f64656c6976657261626c65735f737461747573223a5b7b2264656c6976657261626c655f6964223a2264656c69762d3030302d31222c226f726967696e5f73657373696f6e5f6964223a22676f762d323032362d31312d32302d303031222c22737461747573223a2244454c4956455241424c455f5354415455535f444f4e45222c227469746c65223a22467265657a652043312070726f746f20736368656d6173227d5d2c22736368656d615f76657273696f6e223a312c2273657373696f6e5f6964223a22676f762d323032362d31312d32372d303031222c2273657373696f6e5f6e756d626572223a312c227469746c65223a22476f7665726e616e63652053657373696f6e202331227d28013220a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a13a20b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2",
    "packet_envelope_cid_multibase": "bafkreigqgygl2g7pgmd3bnnva564mselpxohmwxey4lb3xelo43ceqduj4",
    "anchor_pointer_v5_hex": "0a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1001180c20653212676f762d323032362d31312d32372d3030314002",
    "anchor_pointer_v5_len": 66,
    "transcript_proto_type": "postfiat.governance.v1.SessionTranscript",
    "transcript_root_sha256_hex": "8f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a",
    "transcript_hex": "08011212676f762d323032362d31312d32372d3030311a17686976652d676f762d323032362d31312d32372d30303122660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a342a650a2401551220c5d35f2d54a65a818dc75d8987985b3e474be012f7140d7d4245d4dc7cab5e9310081a3b6261666b7265696766326e7073327666676c6b6179337232357267647a71777a366935663661657878637167783271736632746f687a6b3236736d30c0c2fc94ac333880b1ea95ac3342a50208011240313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131311a40663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066302207666f756e64657228d2aa9ec90630c494fd94ac333a2048a91f06e3a9dbe7bc655b9132de8f2ce3e16f68ae4f41b886ced6fb56062fdc42650a240155122048a91f06e3a9dbe7bc655b9132de8f2ce3e16f68ae4f41b886ced6fb56062fdc10111a3b6261666b7265696369766570716e79356a33707433797a6b3373657a6e35647a6d347071773632666f6a3561337262776f323335766d62727033714aa2010a40323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232323232321240333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333331805221a65786365656465642031206d7367202f20313573206c696d697452650a240155122088c5963e926bd34a910a4973f856958449352d65e917c0e0479b676278b13b4010231a3b6261666b726569656979776c643565746c326e666a6363736a6f7034666e666d656a653273327a706a6337616f617234336d357268726d6a3369615a208f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a",
    "minutes_proto_type": "postfiat.governance.v1.GovernanceMinutes",
    "minutes_hex": "08011212676f762d323032362d31312d32372d303031180120062a9d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f726732660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a343a660a2401551220eb6b021ae4a15986a3656ad18badafddb0a35e1c63701b19fb93018308eb378810e2061a3b6261666b726569686c6e6d6262767a66626c67646b677a6c6b32676632336c363577637276346864646f616e72743634746167627172327a78726142208f09fe8eba7966cedcbe9269c2e692ea63a5ae7d7f6b0b9c5b1672dda3a1747a4a32417070726f76656420547261696e20412061637469766174696f6e20616e64207363686564756c656420726f6c6c6f75742e526c0a0b64656c69762d3030302d311212676f762d323032362d31312d32302d3030311a17467265657a652043312070726f746f20736368656d617320012a1a4d6572676564207769746820434920766563746f722067617465321270723a706f7374666961746c3176322363315a8b010a076465632d3030311217416374697661746520547261696e2041206865696768741a23417070726f7665642061637469766174696f6e20617420686569676874203530303030224031313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131280162d3010a0b64656c69762d3030312d311212676f762d323032362d31312d32372d3030311a145368697020547261696e204120726f6c6c6f75742220526f6c6c206f757420547261696e204120746f20362076616c696461746f72732a2a706631666f756e6465723030303030303030303030303030303030303030303030303030303030303030320a323032362d31322d30343a40313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131313131316a83010a1356616c696461746f722072656164696e657373122a54776f2076616c696461746f727320636f6e6669726d65642073746167696e672075706772616465732e1a403434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343434343472790a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303010011a20a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a12220b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b228a0bef095ac3378a0bef095ac33",
    "ruling_proto_type": "postfiat.governance.v1.RulingAnchor",
    "ruling_hex": "08011212676f762d323032362d31312d32372d3030311a076465632d303031221572756c696e672d323032362d31312d32372d303031280132650a24015512200d1fab1ee1f5dfaba030702451ef3054f7d40f387baddc70b2f0f48d906943be101f1a3b6261666b726569616e643676723579707633367632616d647165726936366d637536376b61366f643376786f68626d78713673677a61326b6478793a660a2401551220d0360cbd1bef3307b0b5b5077dc6488b7ddc765ae4c7161ddc8b77362240744f1091061a3b6261666b72656967716779676c32673770676d6433626e6e76613536346d73656c70786f686d77786579346c623378656c6f343363657164756a3442660a240155122060518d56e2ab02fa7fa6b5058fe492acd12130f3ecc04e81f1b444fffba191ab10ba091a3b6261666b72656964616b6767766e79766c616c3568376a7676617768366a65766d326571746234376d7962686964346e756974373778696d72766d4a650a240155122068fa34826f2050f8c24fe0ccd84daf43594e5e621c521da4d27844faa627d35910151a3b6261666b72656964693769326965337a616b64346d657437617a746d65336c32646c666866347971346b696f326a7574796974356b6d6a36746c655220ea62c627d836c44a7cac60494c9d39eb2edde28cb2ca24af2714d0b704e6ef0d5a2068fa34826f2050f8c24fe0ccd84daf43594e5e621c521da4d27844faa627d3596220f718d44876058c6ce80f8e84d931616cfe7bad6bf7a81a7c0c604a7647ac07076a1d7368613235363a64657465726d696e69737469632d6d6f64656c2d7631720f636f6e737469747574696f6e2d76317a07415050524f564582019d010a0a666f756e6465722d763110011801222a706631666f756e64657230303030303030303030303030303030303030303030303030303030303030302a4066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630663066306630321d666f756e646572407461736b6e6f64652e706f7374666961742e6f72678a01790a2a706631666f756e646572303030303030303030303030303030303030303030303030303030303030303010011a20a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a12220b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b228a0bef095ac33900180e68296ac33"
  }
}
```
<!-- END_CANONICAL_TEST_VECTORS_JSON -->

### 15.2 Phase 0 Errata and v2 CI Test Vector Requirements (Not Yet Built)

Before any v2 cipher suite ships (and during Phase 0 for items 1–2), CI MUST extend `scripts/test-message-protocol-vectors.py` with six vector classes:

1. **Snapshotted deterministic X-Wing & PKCS#8 vectors (`draft-connolly-cfrg-xwing-kem-11` Appendices C & D — Phase 0):** Exact snapshotted hex values (insulated from upstream draft churn) for 32-byte `kem_seed`, 1,216-byte `xwing_public_key`, **64-byte `eseed`** (verifying deterministic `EncapsulateDerand`), 1,120-byte `xwing_ciphertext`, 32-byte `shared_secret`, and Appendix D PEM `SubjectPublicKeyInfo` / `OneAsymmetricKey` HSM encodings across Rust, `wallet_wasm`, `@noble/post-quantum`, Python (`PyO3`), and Apple, plus `cek_commitment` and blinded `SEALED` tag vectors alongside V5.
2. **Negative FIPS 203 §7.2 and strict length-check vectors (Phase 0):** Malformed 1,216 B X-Wing key (`pk[0..1152]` coefficient `>= 3329`), malformed 1,568 B ML-KEM-1024 key (`pk[0..1536]` coefficient `>= 3329`), and truncated `xwing_ciphertext` / `wrapped_cek` inputs rejected by every SDK including `wallet-proxy/message-protocol.js`.
3. **GREASE / unknown-field and capability-list vectors:** Signed v2 envelope preserving reserved unknown fields inside `header_bytes`/`body_bytes`, rejecting outer `Envelope` unknown fields, and accepting GREASE IDs inside `MessageKeyBindingV2` capability lists while enforcing RFC 9420 §13.5 GREASE placement rules.
4. **Root-authority ML-DSA-87 + UKS + HPKE `Context.Export` vectors:** Full 2,592 B pk / 4,627 B sig envelope vector, HPKE Base `Context.Seal/Open` (`aad_context_v2` and `aad_context_v2 || SHA-256(ct)`) and header-bound `Context.Export` sealed tag vectors, and a `VISIBILITY_SEALED` forwarding negative vector confirming Bob rejects Charlie's envelope and verifies `intended_recipients[]` + `sealed_inner_signing_preimage_v2`.
5. **PQXDH + ML-KEM Braid Triple Ratchet transcript vector:** Multi-turn `ML-KEM-1024` PQXDH (2-message initial burst, self-contained `IkDhBinding`, 90-day active + 14-day grace `IK_dh` lookup via `id_ik_dh_b`, RFC 6962 §2.1.1 Merkle proof with signed `opk_batch_size`, `EncryptionHeaderV2` with opaque `triple_ratchet_header_bytes`, 256 B ML-KEM Braid SPQR, `KDF_SCKA_CK(ck, ctr)`, `A2B`/`B2A` `(account, device_id)` swap, out-of-order `scka_n == scka_pn` delivery, `AES-256-GCM-SIV` over `AAD_tr` binding `SHA-256(header_bytes)`, deferred post-verification prekey deletion, delta-staged atomic rollback, independent `MKSKIPPED` deterministic eviction, and durable 21-day `PQSPK_B` replay rejection).
6. **PQ-MLS TreeKEM transcript vector:** 4-member `Welcome` + DS `ds_seq`-ordered `PrivateMessage` `Commit` (first-valid-Commit adoption over an invalid insider Commit, per-member DS transport auth, `ProposalRef` + inline proposals, pre-Commit admin RBAC + `ExternalSender` `basic(0x0001)` validation + `0x0007` `GroupContextExtensions` + self-`Remove` + headless-group rejection + §5.3.2 successor-credential continuity, `§7.9.2` parent-hash check, standard `0xF002` `48 B -> 64 B` `UpdatePath` `DeriveKeyPair`, `§9.2` epoch-secret deletion, `PrivateMessage` application frame padded to 64-byte multiples via RFC 9420 §6.3.1, and suite-aligned encrypted multi-chunk `ratchet_tree` manifest via `GroupInfo` extension `0xF003` with `KDF.Nh`-byte `tree_manifest_cek`) across both `0xF001` and `0xF002`.

## 16. Verification

Run locally or in CI:

```bash
python3 scripts/test-message-protocol-vectors.py
# Strict mode requiring protoc compile + decode/re-encode byte-identity round-trip:
python3 scripts/test-message-protocol-vectors.py --require-protoc
# Repo documentation redaction and internal link / anchor checks:
scripts/docs-site-redaction-check
scripts/public-doc-links
```
