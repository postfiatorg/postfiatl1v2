# The Closed Internet (`PFNET/1`): Post-Quantum Overlay Connectivity Specification

**Version:** v2.11 · **Date:** 2026-12-09 · **Pinned `public/main` commit:** `42cdd44e0`  
**Status:** Pre-freeze target architecture specification (not built). Zero `PFNET/1` crates exist on `main` today.  
**Conventions:** MUST, MUST NOT, SHOULD, and MAY denote normative requirements once implemented. Exact wire layouts below are pre-freeze candidate formats written to give the Milestone `P0` prototype and formal models an unambiguous target; they remain provisional until `P0` benchmarks and symbolic proofs pass.

Every claim in this document carries one of three explicit statuses:

- **On `main` today (`42cdd44e0`):** Built upstream Post Fiat L1 primitives (`FastPay v3`, `ML-DSA-87`, `Peel-Binius-Shielded`, `CompactVoteSet`, `wallet-proxy`, `validator-signer`).
- **Open branches (not on `main`):** Unmerged branches (`pflink/1` at `f34003a54`, `did:pftl` at `636e0ee29`, `message-protocol-v1` hardening at `3e2d2cb02`).
- **Target architecture (not built):** All `PFNET/1` gateways, `pflink/2` handshake rules, admission budgets, and bond mechanics below.

**Scope boundary:** This specification owns the `PFNET/1` transport architecture, the `pflink/2` handshake and rekey state machine, `ML-DSA-87` admission byte budgets, and `ServiceBondV1` deterministic slashing and sizing bounds. Companion specs own adjacent layers: identity resolution lives in `did:pftl` (`636e0ee29`), human messaging envelopes live in `docs/specs/message-protocol-v1.md`, FastPay recovery lives in `docs/specs/fast-lanes-v1.md`, secondary binary headers freeze in Milestone `P0`, and post-MVP subjective adjudication (`P2b`) and consumer wallet UX (`P5`) live in dedicated follow-on specs.

---

## Executive Summary

Open-internet servers accept packets from any host before verifying identity or intent, forcing operators to patch exposed parsers faster than automated tools probe them. Across mutually untrusting organizations and AI agent platforms, standard API keys also leave an economic gap: revoking a key after billing abuse or unauthorized actions stops future calls but recovers nothing.

`PFNET/1` solves both problems without putting a blockchain in the packet path. Instead, edge gateways verify four small cryptographic roots anchored on Post Fiat Layer 1 at line rate off-chain:

- **What MVP delivers (`P1a` + `P2a`):** Two separate post-quantum gateway binaries (one for public HTTP/3 APIs and browsers, one stealth TCP gateway for provisioned infrastructure), L1-anchored key rotation without X.509 certificate authorities, native PFT collateral bonds, and deterministic on-chain slashing for double-spend equivocation, delegation violations, and unpaid per-request `x402` billing promises.
- **What stays out of MVP (`P1b`, `P2b`–`P5`):** Code-based Classic McEliece diversity (`P1b`), subjective dispute panels for backend exploits (`P2b`), browser zero-knowledge human rate limits (`P3`), streamed light headers (`P4`), and hardware tap signers (`P5`).
- **When not to use `PFNET/1`:** Inside a single company's private fleet where one team controls every host, standard WireGuard or mTLS with rate limits is simpler and sufficient. `PFNET/1` targets cross-organization APIs, validator peering, and third-party AI agents.

### Five Core Architectural Choices

1. **Single genesis signature suite (`ML-DSA-87`, zero runtime agility):** `PFNET/1` standardizes on NIST Category-5 `ML-DSA-87`, matching Post Fiat's new-chain validator and account keys already built in `crates/crypto_provider/src/signature.rs`. Launching on `ML-DSA-65` would create a throwaway wire format requiring a second audit before mainnet, while runtime algorithm negotiation widens downgrade surfaces.
2. **Two separate gateway binaries (`pfnet-edge-gate` and `pfnet-dark-gate`):** Public APIs, browsers, and roaming mobile clients connect to `pfnet-edge-gate` over HTTP/3 and QUIC with cached challenges. Provisioned validators, institutional consortia, and internal Model Context Protocol (MCP) endpoints connect to a separate `pfnet-dark-gate` binary that links zero TLS, HTTP/3, X.509, or WASM code, using a single masked UDP knock to open a short pinhole for a 3-message mutual post-quantum handshake (`pflink/2`) over TCP.
   - *Rejected — custom UDP fragmentation:* Splitting multi-kilobyte handshakes and admission tickets across raw UDP requires custom reassembly, roaming, and congestion control, bloating the perimeter audit surface.
   - *Rejected — mandatory Layer-3 Rosenpass plus WireGuard:* Rosenpass plus WireGuard excels on unrestricted UDP links (and consortia may still run it underneath `PFNET-Edge`), but kernel VPN drivers block SDK onboarding and fail behind UDP-blocking corporate firewalls.
   - *Rejected — PQ-TLS 1.3 (including RFC 7250 Raw Public Keys):* RFC 7250 drops X.509 certificate parsing, but TLS 1.3 still pulls in the full record, extension, and negotiation state machine, lacks mutual static-KEM authentication, and lacks post-compromise 120-second full re-handshakes.
3. **Uniform IND-CCA `HybridKEM`, `HKDF-SHA3-384`, and `PFNET/1-T5` Classic McEliece diversity:** Default `ver = 0x01` combines `ML-KEM-1024` and hashed-ElGamal `X25519` inside one constant-time IND-CCA `HybridKEM`, chained via RFC 5869 `HKDF-SHA3-384` under a Dual-PRF assumption on `HMAC-SHA3-384`. Sovereign profile `PFNET/1-T5` (`ver = 0x05`) plugs out-of-band Classic McEliece 6688128 into static encapsulations plus `SLH-DSA-SHA2-256s` domain roots in Milestone `P1b`, avoiding lattice monoculture on dark gateways without storing 1 MB keys on L1.
4. **Prototype-first benchmarking and hard fallback gate across `P0` and `P1a`:** Because `pflink/2` is unbuilt and unproven today, Milestone `P0` benchmarks a `<1,000 LoC` prototype against PQ-WireGuard, Rosenpass plus WireGuard, and QUIC/TLS 1.3 and completes a symbolic ProVerif model before wire freeze. Public production pilots in `P1a` require a `<3,000 LoC` audited handshake crate and completed computational proofs (CryptoVerif or EasyCrypt). If either `P0` benchmarks/ProVerif fail OR the `P1a` computational proof stalls past its milestone gate, `pfnet-dark-gate` reverts its handshake core to PQ-WireGuard's proven generic KEM structure rather than shipping an unproven handshake.
5. **Deterministic slashing in MVP (`P2a`), subjective adjudication deferred (`P2b`):** MVP ships native PFT `ServiceBondV1` and `SponsoredBondV1` collateral locks with permanent spent-version guards and deterministic L1 slashing only (equivocation, offline-signed delegation violations, and unpaid `x402` post-pay promises). Recovery for schema-valid parser exploits or scraping depends on post-MVP subjective adjudication (`P2b`, specified in a dedicated companion spec).

### Open Blockers Before Implementation

| Severity | Blocker | Required Action |
|---|---|---|
| **High (Spec vs. Main)** | `FastPay v3` on `main` (`42cdd44e0`) wraps native PFT only, caps the `ML-DSA-87` root profile at 7 validators (`PR 568`, `1d01597dc`), and lacks `ServiceBondV1` open and release verbs. | Launch MVP at 5-of-7 (`30,664 B` bond cert), land compact binary recovery for 11-of-16 (`58,456 B`) and 24-of-35 (`118,672 B`), and coordinate bond release with permanent spent-version guards (`P2a`). |
| **High (Open Branches)** | `pflink/1` (`f34003a54`), `did:pftl` (`636e0ee29`), and `message-protocol-v1` hardening (`3e2d2cb02`) are not merged to `public/main`. | Merge or supersede all three branches before Milestone `P1a` starts. |
| **High (Unproven Handshake)** | `pflink/2` has zero completed proofs or hardware benchmarks today. | Pass Milestone `P0` benchmarks and ProVerif before schema freeze; pass computational CryptoVerif/EasyCrypt proofs before any `P1a` public pilot. |
| **Medium (Unbuilt Prover)** | Two-path Binius proving is unbuilt and unmeasured in browser WASM and mobile ARM. | Gate Lane `0x01` browser rollout on Milestone `P3` (`<5 s` WASM SIMD); serve Day-1 web and mobile via `SponsoredBondV1` or desktop `pfnet-prover-helper`. |

### Key Terminology

- **`FastPay v3`:** Post Fiat's off-chain validator-quorum payment and lock protocol (on `main`; native PFT only today).
- **`x402`:** HTTP-native per-request payment protocol settled via FastPay transfer certificates.
- **`Binius`:** Hash-based post-quantum zero-knowledge proof system (`Peel-Binius-Shielded` on `main`).
- **`did:pftl`:** Post Fiat's L1-anchored decentralized identifier document carrying public keys and service policies (open branch `636e0ee29`).
- **`SPA`:** Single Packet Authorization—a single authenticated UDP packet that opens a short-lived firewall pinhole.
- **`H2S` / `A2S` / `H2H`:** Human-to-Service, Agent-to-Service, and Human-to-Human connectivity modes.
- **`CIDv1`:** Content Identifier v1 hash references used for chunked attachments up to 16 MiB.

### Map of This Document

| Section | Contents | Status | Primary Reader |
|---|---|---|---|
| [Section 1](#1-purpose-threat-model-and-defense-boundaries) | Baseline comparison, threat classes `T1`–`T5`, residual limits | Design framing | Founder, architect |
| [Section 2](#2-system-architecture-and-post-quantum-cryptographic-policy) | Separate binaries, provenance, PQ suites, `HKDF-SHA3-384` policy | Target (not built) | Architect, auditor |
| [Section 3](#3-transport-profiles-pflink2-and-error-codes) | `pfnet-edge-gate`, `pfnet-dark-gate`, `pflink/2`, rekeying, errors | Target (not built) | Protocol engineer, auditor |
| [Section 4](#4-admission-lanes-framing-bonds-and-attack-walkthrough) | Admission lanes, `ML-DSA-87` budgets, `StreamRecord`, bonds, walkthrough | Target (not built) | Protocol & L1 engineer |
| [Section 5](#5-deployment-chokepoints-companion-integrations-and-privacy-boundaries) | Institutional deployment paths, companion hooks, privacy limits | Analysis | Founder, product |
| [Section 6](#6-post-fiat-stack-integration-budgets-and-capacity) | `public/main` (`42cdd44e0`) mapping, latency, CPU and FastPay capacity | Main + projected | Engineer, SRE |
| [Section 7](#7-engineering-roadmap-formal-verification-gates-and-residual-risks) | Milestones `P0`–`P5`, formal AKE model, benchmarks, residual risks | Roadmap | Engineering lead, auditor |

---

## 1. Purpose, Threat Model, and Defense Boundaries

### 1.1 Why `PFNET/1` Instead of Standard mTLS or WireGuard + API Keys

Standard WireGuard or mTLS combined with API keys and rate limits solves authentication inside a single enterprise fleet. One administrator controls every host, rotates keys internally, and fires or patches misbehaving services directly. `PFNET/1` does not try to replace WireGuard for internal company VPNs.

Cross-organization infrastructure faces three problems that mTLS and API keys do not solve:

1. **No shared certificate authority or bilateral key management:** Independent validators, trading desks, and SaaS APIs either rely on public X.509 CAs or maintain brittle bilateral key tables. `PFNET/1` anchors service keys and revocation roots on Post Fiat L1 via `did:pftl`.
2. **Revoking an API key leaves billing and accountability gaps:** In MVP (`P2a`), `ServiceBondV1` backs metered post-pay `x402` promises and delegation bounds with deterministic on-chain slashing, eliminating chargeback risk for high-throughput agent APIs. In post-MVP (`P2b`), mutual `ML-DSA-87` transcripts extend bonded accountability to adjudicated exploit and extraction disputes.
3. **Unlinkable human rate limits without central identity brokers:** Proprietary CDN bot walls and regional identity mandates (such as EU Regulation 2024/1183) consolidate access control under closed gatekeepers. `PFNET/1` Lane `0x01` caps concurrent sessions per human via hash-based Binius proofs without revealing cross-service identity.

Early adoption does not wait for consumer browsers. Validator clusters, institutional API gateways, and commercial AI agent platforms already control both the client SDK and server ingress, enabling direct MVP rollout.

### 1.2 Three-Layer Defense Split and Residual Limits

| Threat Class | Primary `PFNET/1` Defense | Secondary / Economic Layer | Explicit Residual Limit |
|---|---|---|---|
| **T1 — Scanner & Pre-Auth Exploit** | `pfnet-dark-gate` UDP mode drops unauthenticated knocks silently (`0 B`) in XDP before TCP parsing. `pfnet-edge-gate` serves cached challenges and enforces typed Protobuf3 schemas. | Optional $0.005 x402 FastPay stamp prices pre-auth proof floods. | Public `PFNET-Edge` hosts and `PFNET-Dark` TCP-443 prefix listeners remain port-discoverable. Multi-100-Gbps link floods require upstream scrubbing. |
| **T2 — Rented-Identity Sybil Abuse** | Binius epoch-slot nullifiers cap each human credential to $K_{\max}$ (default 4) concurrent sessions per service per 15-minute epoch. | High-value endpoints require exclusive refundable collateral (`ServiceBondV1`) priced above credential rental cost. | Users enrolled across $M_{\text{iss}}$ accepted issuers can open $M_{\text{iss}} \cdot K_{\max}$ slots ($2 M_{\text{iss}} K_{\max}$ across a 60 s epoch skew). Zero-bond endpoints remain exposed to $K_{\max}$ bots per rented account. |
| **T3 — Compromised Host / Hijacked Session** | Privileged verbs (`REQUIRE_HUMAN_TAP`) require an inline `ML-DSA-87` signature from off-host `pft-tap-device` with rate-limited confirmation. | Mutual signed transcripts aid forensics. 120 s full re-handshakes heal leaked ephemeral session keys. | Cannot stop host malware from reading plaintext rendered on the host. Rekeying with unchanged static keys does not heal a stolen long-term static key. |
| **T4 — Schema-Valid Zero-Day Exploit** | Attack-surface reduction (`pfnet-dark-gate` isolation, narrow `verb_id` bitmaps, least-privilege `DelegationCredentialV1`). | Mutual signed transcripts support post-incident slashing when detected within `T_claim` ([Section 4.3](#43-servicebondv1-deterministic-slashing-and-economic-bounds)). | Economic bonds do not deter silent zero-days when detection probability $p_{\text{slash}} \approx 0$ ([Section 4.4](#44-attack-walkthrough-bonded-agent-exploiting-a-backend-parser-bug)). |
| **T5 — Quantum & Sovereign Adversaries** | Mutual static and ephemeral `HybridKEM`, pure PQ `ML-DSA-87` signatures, hash-based Binius proofs, and `PFNET/1-T5` Classic McEliece + `SLH-DSA`. | Economic bonds deter low-margin automated abuse only. | Capital-insensitive sovereign actors willing to forfeit $100k+ are not deterred by financial bonds; they require isolated domains and data minimization. |

---

## 2. System Architecture and Post-Quantum Cryptographic Policy

`PFNET/1` separates public edge admission (`pfnet-edge-gate`) from dark infrastructure ingress (`pfnet-dark-gate`) into two independently compiled binaries sharing one capability ticket format and one Protobuf3 envelope layer:

```text
+---------------------------------------------------------------------------------+
| LAYER 3: APPLICATION & COMPANION PROTOCOLS                                      |
|   H2S (APIs, Web, SaaS)  |  A2S (MCP Agents)  |  H2H (message-protocol-v1)      |
|   Canonical Protobuf3 Envelopes  |  Mutual Hash-Chained ML-DSA-87 Transcripts   |
+---------------------------------------------------------------------------------+
| LAYER 2: SEPARATE EDGE ADMISSION BINARIES (off-chain at line rate)              |
|   pfnet-edge-gate: HTTP/3 + QUIC + PQ-TLS 1.3 (Stateless Challenge, Native/Web) |
|   pfnet-dark-gate: 128 B UDP Knock + TCP pflink/2 (ZERO TLS / HTTP/3 / WASM)    |
|   Lanes: 0x01 Human-Verified | 0x02 Bonded-Agent | 0x03 Bonded-Anonymous        |
|   Off-Host Consent (P5): pft-tap-device (Trusted Display, separate device)      |
+---------------------------------------------------------------------------------+
| LAYER 1: POST FIAT L1 TRUST & ACCOUNTABILITY PLANE (never in packet path)       |
|   4 x 48-byte SHA3-384 Roots via ML-DSA-87 CompactVoteSet headers every 3 s:    |
|   [validator_registry_root | issuer_roots | revocation_roots | block_clock]     |
|   FastPay v3 Off-Chain Collateral Locks (0 L1 B honest) + Deterministic Slash   |
+---------------------------------------------------------------------------------+
```

### 2.1 Reference Provenance and Justified Divergences

| Reference | Why We Borrow From It | Where and Why `PFNET/1` Diverges |
|---|---|---|
| **PQ-Hybrid TLS 1.3 / QUIC** | Reuses browser transport, congestion control, and QUIC mobile connection migration. | Isolated strictly inside `pfnet-edge-gate`; native clients drop X.509 CA trust and bind auth to the TLS exporter ([Section 3.1](#31-profile-a-pfnet-edge-pfnet-edge-gate-public-apis-browsers-and-mobile-roaming)). |
| **WireGuard (Donenfeld, NDSS '17)** | Models silent pre-auth drops, directional AEAD keys, `rx_key_id` rotation, 120 s rekeys, 180 s key erasure, and zero cipher agility. | Runs in userspace over TCP behind a 128 B knock to inspect Protobuf3 schemas and signed transcripts without kernel VPN drivers; mobile roaming stays on QUIC `pfnet-edge-gate`. |
| **Post-Quantum WireGuard (Hülsing et al., IEEE S&P '21)** | Provides the uniform IND-CCA `HybridKEM` pattern, constant-time implicit rejection, Dual-PRF `HKDF` schedule, and code+lattice diversity. | Keeps Classic McEliece out-of-band in `PFNET/1-T5` (`P1b`, too large for L1 `did:pftl`) and adds post-`Split()` `ML-DSA-87` transcripts. |
| **Rosenpass (Varner et al., 2023)** | Supplies stateless responder biscuits, strict per-suite domain roots, fixed-zero-nonce handshake AEAD, and zero prior-secret chaining on rekeys. | Integrates key exchange and L4/L7 admission into `pfnet-dark-gate` over TCP rather than a separate UDP PSK daemon feeding kernel WireGuard. |
| **Noise Protocol Framework (Perrin, Rev. 34)** | Supplies pre-message static key `MixHash`, prologue binding, `HKDF` `SymmetricState`, directional `Split()`, and immediate close on expiry. | Uses SHA-3 (`HKDF-SHA3-384` and `SHA3-384`) for uniform 48-byte Category-5 alignment and adds post-`Split()` `ML-DSA-87` transcripts. |
| **Privacy Pass (RFC 9576–9578) & Web Bot Auth (RFC 9421)** | Establishes unlinkable edge tokens and signed automated client requests. | `pfnet-edge-gate` verifies RFC 9421 key directories alongside PQ Binius proofs and FastPay collateral. |

### 2.2 Post-Quantum Cryptographic Policy

**Status: Target architecture (not built).**

1. **Fixed versioned suites (zero runtime agility):** Every primitive is fixed by an immutable 1-byte `ver` field and a mode-specific `PROTOCOL_NAME`. `ver = 0x01` selects default `PFNET/1`; `ver = 0x05` selects sovereign `PFNET/1-T5`. Non-policy version bytes MUST be dropped silently (`0 B`) before KEM or signature work.
2. **Default `PFNET/1` suite (`ver = 0x01`, aligned with new-chain L1 genesis):**
   - **Signatures:** `ML-DSA-87` (FIPS 204, NIST Category 5, CNSA 2.0; `pk = 2,592 B`, `sig = 4,627 B`, built on `main` in `crates/crypto_provider/src/signature.rs`).
   - **Uniform IND-CCA `HybridKEM`:** Combines `ML-KEM-1024` and hashed-ElGamal `X25519` (`pk = 1,600 B`, `ct = 1,600 B`, fresh X25519 randomness per encapsulation). Encapsulation validates `pk_mlkem` per FIPS 203 modulus checks and derives `ss_hybrid = KMAC256(ss_mlkem || ss_x25519, root || pk_mlkem || pk_x25519 || ct_mlkem || ct_x25519, 48, S = "pfnet.hkem.2way.v2")`. Decapsulation MUST apply constant-time implicit rejection on both components—mixing a secret-derived fallback value if `ML-KEM-1024` rejects or X25519 returns all zeros—so `HybridKEM.Decap` never aborts early and authentication fails uniformly at the AEAD tag.
   - **Browser TLS Category-3 boundary:** `pfnet-edge-gate` negotiates browser-standard `X25519MLKEM768` (NIST Category 3) over TLS 1.3. Workflows requiring end-to-end Category-5 confidentiality MUST use `pfnet-dark-gate`.
   - **Strict key separation:** Provision distinct keypairs for `#pfnet-dark-kem` (`ver = 0x01`), `#pfnet-dark-t5-kem` (`ver = 0x05`), `#message-kem` (`H2H`), and `#account-mldsa87` (signatures). Subkeys MUST NOT be shared across versions.
   - **SHA-3 / Keccak primitives and six domain roots:** Handshake chaining uses RFC 5869 `HKDF-SHA3-384` (`HMAC-SHA3-384`) and `SHA3-384` transcript hashing. Knock masking, MACs, `Pfns2Token`, and `HybridKEM` combining use NIST SP 800-185 `KMAC256`. Binius circuits use `SHAKE256`. Every mode descends from its own 48-byte root `root = SHA3-384(PROTOCOL_NAME)`:
     - `PROTOCOL_ROOT_DARK`: `"PFNET1_PFLINK2_TCP_HYBRIDKEM1024_MLDSA87_ChaCha20Poly1305_HKDF_SHA3_384"` (`ver = 0x01` initial)
     - `PROTOCOL_ROOT_REKEY`: `"PFNET1_PFLINK2_REKEY_HYBRIDKEM1024_ChaCha20Poly1305_HKDF_SHA3_384"` (`ver = 0x01` rekey)
     - `PROTOCOL_ROOT_T5`: `"PFNET1_PFLINK2_T5_HYBRIDKEM1024_MCELIECE6688128_SLHDSA256S_ChaCha20Poly1305_HKDF_SHA3_384"` (`ver = 0x05` initial)
     - `PROTOCOL_ROOT_T5_REKEY`: `"PFNET1_PFLINK2_T5_REKEY_HYBRIDKEM1024_MCELIECE6688128_ChaCha20Poly1305_HKDF_SHA3_384"` (`ver = 0x05` rekey)
     - `PROTOCOL_ROOT_EDGE`: `"PFNET1_EDGE_HYBRIDKEM1024_MLDSA87_ChaCha20Poly1305_KMAC256"` (`pfnet-edge-gate`)
     - `PROTOCOL_ROOT_H2H`: `"PFNET1_H2H_HYBRIDKEM1024_MLDSA87_XChaCha20Poly1305_KMAC256"` (`H2H` envelopes)
   - **AEAD:** `ChaCha20-Poly1305` (RFC 8439, 96-bit nonce) for `pflink/2` handshake and stream records; `XChaCha20-Poly1305` (192-bit random nonce) for responder biscuits and `H2H` envelopes.
3. **Sovereign profile `PFNET/1-T5` (`ver = 0x05`, Milestone `P1b`):** Adds out-of-band Classic McEliece 6688128 (Category 5; `1,044,992 B` static public key anchored by `SHA3-384(pk_mceliece)` in `did:pftl` and distributed in signed domain manifests; `208 B` ciphertext) strictly on the static `HybridKEM` encapsulations (`ct_to_s_static` and `ct_to_c_static`). Ephemeral exchange stays 2-way `ML-KEM-1024 + X25519`, and `SLH-DSA-SHA2-256s` (`pk = 64 B`, `sig = 29,792 B`) signs static domain roots. Both the 3-way combiner (`S = "pfnet.hkem.3way.v2"`) and `MixHash` absorb the pre-hashed 48-byte `SHA3-384(pk_mceliece)` digest rather than hashing 1 MB per handshake.
4. **Classical quarantine:** Elliptic-curve ZK systems (Pasta/Halo2, BN254 Groth16), classical ECDSA/Ed25519 bridge adapters, and X.509 CA roots (outside Day-1 unmodified browser bootstrap) are excluded from `PFNET/1`'s trust core.

---

## 3. Transport Profiles, `pflink/2`, and Error Codes

**Status: Target architecture (not built).**

### 3.1 Profile A — `PFNET-Edge` (`pfnet-edge-gate`: Public APIs, Browsers, and Mobile Roaming)

`pfnet-edge-gate` runs over HTTP/3 (RFC 9114 over QUIC RFC 9000/9001) with PQ-hybrid TLS 1.3 (`X25519MLKEM768`). Its challenge endpoint performs zero per-request `ML-DSA-87` signing and zero per-request RAM allocation.

- **Stateless epoch-cached challenge (`GET /pfnet/v1/challenge`):** Every `30 s` (`chal_epoch`), the gate rotates one server-wide ephemeral `HybridKEM` keypair (`3.2 KB` total for 2-epoch overlap; erased at `60 s`) and signs one cached `EpochBannerV1`:
  ```text
  EpochBannerV1 (cached 30 s):
    protocol_version(1B = 1) | chal_epoch(8B u64 LE) | service_did |
    policy_hash(48B) | s_ephem_hkem_pk(1,600B) |
    banner_sig(4,627B: ML-DSA-87 over "pfnet.banner.v2" || protocol_version || chal_epoch || service_did || policy_hash || s_ephem_hkem_pk)
  ```
  Each challenge reply returns the cached `EpochBannerV1` plus a stateless 16-byte `server_nonce = KMAC256(K_chal_epoch, PROTOCOL_ROOT_EDGE || client_ip_bytes || u64_le(chal_epoch), 16, S = "pfnet.chal.v2")`.

1. **Native / Agent / Extension Mode (Zero X.509 CA Trust):** Used by native applications, CLI/SDK agents, MCP clients, roaming mobile `H2H` clients, and browser users with the `PFNET` extension or local `pfnet-proxy`.
   - The client opens TLS 1.3 without X.509 CA validation, derives `E = TLS-Exporter("EXPORTER-PFNET-V1", "", 48)` (RFC 8446 §7.5), and verifies `EpochBannerV1.banner_sig` against `service_did`.
   - Because `EpochBannerV1` is a 30-second cached banner not bound to the TLS channel, an active TLS MITM could replay it. To keep `SessionOpenReqV1` (including agent DIDs and delegations) confidential before `server_bind_sig` arrives, the client runs `HybridKEM.Encap(s_ephem_hkem_pk)` → `(ct_hkem [1,600 B], ss_hkem [48 B])`, derives `K_open = KMAC256(ss_hkem, PROTOCOL_ROOT_EDGE || E || server_nonce || ct_hkem, 32, S = "pfnet.nat.open.v2")`, and posts cleartext `(chal_epoch, server_nonce, optional_x402_stamp, ct_hkem)` plus `AEAD(K_open, n=0, ad = E || server_nonce, SessionOpenReqV1)` to `POST /pfnet/v1/session`.
     ```text
     SessionOpenReqV1 {
         lane:              u8,         // 0x01 | 0x02 | 0x03
         client_ephem_pk:   [u8; 2592], // ML-DSA-87 ephemeral session key
         chal_epoch:        u64,
         server_nonce:      [u8; 16],
         capability_ticket: Bytes,      // Binius proof (0x01) or FastPay bond cert + optional delegation (0x02/0x03)
         client_sig:        [u8; 4627], // ML-DSA-87 over ("pfnet.open.v2" || protocol_version || E || lane || client_ephem_pk || chal_epoch || server_nonce || SHA3-384(capability_ticket))
     }
     ```
   - Before running `HybridKEM.Decap`, the gate verifies `server_nonce`, checks any required $0.005 x402 stamp, and checks a 60-second single-use replay cache keyed on `SHA3-384(ct_hkem)`.
   - After validating the capability ticket, the gate derives `K_req_mac = KMAC256(E, PROTOCOL_ROOT_EDGE || session_id, 32, S = "pfnet.reqmac.v2")`, stores a 64-byte session entry `(session_id -> K_req_mac, last_seq)` in its cache (`TTL = 15 m`; `64 MB` per 1M sessions), and returns `Pfns2Token` (`134 B`) plus `server_bind_sig = ML-DSA-87("pfnet.bind.v2" || protocol_version || E || server_nonce || session_id)`. Channel-bound server authentication completes when the client verifies `server_bind_sig`.
     ```text
     Pfns2Token (134 B):
       ver(1B) | session_id(16B) | lane(1B) | verb_bitmap(8B) |
       max_frame(4B) | exp_unix(8B) | client_pk_hash(48B: SHA3-384) | kmac256_tag(48B)
     ```
     Byte check: `1 + 16 + 1 + 8 + 4 + 8 + 48 + 48 = 134 B`. `kmac256_tag = KMAC256(K_pfns2_epoch, PROTOCOL_ROOT_EDGE || Pfns2Token[0..86], 48, S = "pfnet.pfns2.v2")` (using `PROTOCOL_ROOT_DARK` on `PFNET-Dark`). `K_pfns2_epoch` rotates every `15 m` and is erased at `30 m`.
   - **Per-request auth and connection resume:** Subsequent HTTP/3 requests carry `Authorization: Pfns2 <base64url(Pfns2Token)>`, strictly monotonic `X-PFNET-Seq: <u64>`, `X-PFNET-Verb: <u32>`, and `X-PFNET-Mac = KMAC256(K_req_mac, session_id || u64_le(seq) || u32_le(verb_id) || SHA3-384(body), 32, S = "pfnet.h3mac.v2")`. Slashable verbs (`flags & 0x01`) also carry `X-PFNET-Sig` ([Section 4.2](#42-data-plane-framing-and-mutual-hash-chained-transcripts)). On a new QUIC/TLS connection within `Pfns2Token`'s 15-minute TTL, the client calls 1-RTT `POST /pfnet/v1/resume` sending `(Pfns2Token [134 B], client_ephem_pk [2,592 B], ML-DSA-87_sig_over("pfnet.res.v2" || E_new || Pfns2Token))`. The gate verifies `SHA3-384(client_ephem_pk) == Pfns2Token.client_pk_hash` and the signature, then refreshes `K_req_mac` without re-uploading the capability ticket.

2. **Unmodified Browser Web Mode (Day-1 Zero-Install Fallback):**
   - The browser loads Subresource-Integrity-pinned `pfnet-web.wasm` over WebPKI HTTP/3, verifies `EpochBannerV1.banner_sig`, runs `HybridKEM.Encap(s_ephem_hkem_pk)` → `(ct_hkem, ss_hkem)`, and derives `K_web = KMAC256(ss_hkem, PROTOCOL_ROOT_EDGE || u32_le(len(Origin)) || Origin || u32_le(len(service_did)) || service_did || server_nonce || ct_hkem, 32, S = "pfnet.web.k.v2")` and `K_req_mac = KMAC256(K_web, PROTOCOL_ROOT_EDGE || server_nonce, 32, S = "pfnet.web.reqmac.v2")`.
   - Because JS/WASM cannot read `E`, `SessionOpenReqV1.client_sig` signs `("pfnet.web.open.v2" || protocol_version || u32_le(len(Origin)) || Origin || u32_le(len(service_did)) || service_did || chal_epoch || server_nonce || ct_hkem || lane || client_ephem_pk || SHA3-384(capability_ticket))`.
   - The gate checks `server_nonce` and the 60-second `SHA3-384(ct_hkem)` replay cache before running `HybridKEM.Decap`. Subsequent requests carry `X-PFNET-Mac` with monotonic `X-PFNET-Seq`.
   - **Trust boundary:** Unmodified browsers retain a first-load WebPKI trust assumption when fetching `pfnet-web.wasm` and cannot bind to TLS exporter `E`. High-assurance workflows MUST use Native/Extension Mode or `pfnet-dark-gate`.

### 3.2 Profile B — `PFNET-Dark` (`pfnet-dark-gate`: Single-Packet Knock and `pflink/2`)

`pfnet-dark-gate` compiles and deploys as a separate binary linking zero TLS, HTTP/3, QUIC, X.509, or WASM code. It serves provisioned validators, institutional consortia, internal MCP servers, and stationary `H2H` relays. Unknown senders, anonymous Lanes `0x01`/`0x03`, and roaming mobile clients MUST use `pfnet-edge-gate`.

Validator-to-validator peering over `pfnet-dark-gate` authenticates via mutual static `HybridKEM` backed by validator stake in `validator_registry_root` and requires no separate per-peer `ServiceBondV1`. Between two symmetric validators, the peer with the lexicographically smaller `did:pftl` acts as initiator (client and rekey initiator) and the larger acts as responder (`pfnet-dark-gate`).

Although `pflink/2` runs over kernel TCP (which already holds per-socket kernel state), `pfnet-dark-gate` keeps three WireGuard/Rosenpass mechanisms for clear operational reasons: (1) a short-lived responder `biscuit` keeps pre-`InitConf` handshake state out of userspace RAM while keeping the handshake wire-portable, (2) receiver-chosen `rx_key_id` with a 2-slot RX ring lets 120 s in-band rekeys cut over cleanly over pipelined TCP streams without halting in-flight RPCs, and (3) 120 s active rekeys with 180 s key erasure bound ephemeral-key exposure regardless of TCP lifetime.

#### 3.2.1 Stage 1 — Single-Packet 128 B Fully Masked Knock

1. **Independent per-device, per-node knock keys:** Each provisioned device receives an independent 32-byte random knock key `DK_device_node` per authorized gateway node, rotated on revocation or 30-to-90-day `policy_epoch`. No shared domain-wide symmetric master secret exists. `DK_device_node` is used strictly for Stage-1 knock masking/MACs and the Stage-2 pre-decap `msg1_knock_mac` filter; it is never mixed into `pflink/2` session key derivation.
2. **Rotating `device_handle` via lock-less RCU + SipHash-2-4 maps:** Clients derive `device_handle = KMAC256(DK_device_node, PROTOCOL_ROOT_DARK || u64_le(epoch_min), 16, S = "pfnet.handle.v2")`. The gate precomputes handles for `[epoch_min - 3 .. epoch_min + 3]` anchored to `L1 block_clock` and swaps tables atomically via RCU double-buffering indexed with keyed SipHash-2-4 (`640 KB` core for 10,000 devices; `<1.2 MiB` with skew buckets).
3. **Single-packet 128-byte fully masked `KnockPacket`:**
   ```text
   KnockPacket (128 B):
     ver(1B) | device_handle(16B) | knock_nonce(16B) |
     masked_body(47B: lane_flags[1B: hi4=lane, lo4=flags] | service_id_hash[32B] |
                      tai64n[12B] | s_key_epoch[1B] | c_key_epoch[1B]) |
     kmac256_tag(48B)
   ```
   Byte check: `1 + 16 + 16 + (1 + 32 + 12 + 1 + 1) + 48 = 128 B`, fitting inside every 1,280 B IPv6 and 1,500 B Ethernet MTU with zero fragmentation.
   - *Body masking:* All 47 bytes of `masked_body` are XOR-masked with `KMAC256(DK_device_node, PROTOCOL_ROOT_DARK || device_handle || knock_nonce, 47, S = "pfnet.mask.v2")`.
   - *Bounded non-lockout replay deduplication:* `kmac256_tag = KMAC256(DK_device_node, PROTOCOL_ROOT_DARK || KnockPacket[0..80] || src_ip_or_zero, 48, S = "pfnet.ktag.v2")`. Stage 1 never advances a monotonic high-water counter pre-auth, preventing clock-jump or spoofed-knock lockout. Instead, `AF_XDP` checks `|tai64n - now| <= 60 s` against `L1 block_clock` and deduplicates `(device_id, knock_nonce)` in a bounded 60-second ring (`<= 16` entries/device; `<= 2.5 MiB` at 10,000 devices).
   - *NAT-traversal flag (`flags & 0x01`):* When permitted by policy, `src_ip_or_zero` is `0.0.0.0`, and the resulting 30-second pinhole binds to the observed UDP source IP (matching only TCP SYNs from that observed IP). Because pooled carrier-grade NAT can assign a different IP to the subsequent TCP SYN, clients behind unstable CGNAT MUST use TCP-443 Prefix Mode or `pfnet-edge-gate`. NAT-flagged knocks carry stricter per-`/24` and `/56` rate limits and drop first under load.
   - *Two entry modes:*
     - **UDP Knock Mode (default, `0 B` scanner silence):** XDP drops wrong port, non-`0x01`/`0x05` `ver`, IP fragments, non-128 B datagrams, and unknown `device_handle`s at NIC line rate (`0 B`). `AF_XDP` verifies `kmac256_tag`, checks the nonce ring, derives single-use `knock_session_id = KMAC256(DK_device_node, PROTOCOL_ROOT_DARK || kmac256_tag, 16, S = "pfnet.ksid.v2")`, and installs a 30-second pinhole bounded by per-device token buckets. Clients send `TCP SYN` after `2–5 ms` with a `50 ms` rapid retry, and retry lost knocks with capped exponential backoff (`500 ms` start, `2x` growth, `±25%` jitter, `10 s` cap, `90 s` abort).
     - **TCP-443 Prefix Mode (non-silent firewall / CGNAT fallback):** Clients connect to a dedicated TCP-443 listener and send the 128-byte `KnockPacket` first. Because the kernel completes SYN-ACK before reading the prefix, TCP-443 Prefix Mode is port-discoverable and forfeits T1 scanner invisibility. Operators enabling it MUST deploy eBPF SYN-proxy / SYN-cookies, set `TCP_DEFER_ACCEPT`, enforce a `<= 2 s` pre-knock timeout, apply per-`/24` and `/56` SYN rate limits, and silently drop invalid prefixes via eBPF without emitting TCP `RST`.

#### 3.2.2 Stage 2 — 3-Message Mutual Static-KEM `pflink/2` over TCP

Client and gate run `pflink/2` over standard kernel TCP inside a dedicated Linux network namespace isolating outer sockets from backend interfaces. Every handshake message is `u16_le` length-framed and checked for exact version-specific byte length before any cryptographic work.

```text
Client                                                    pfnet-dark-gate
  |--- [UDP] KnockPacket (128 B, masked) ------------------>| (XDP check -> 30 s pinhole)
  |--- [TCP] SYN / SYN-ACK / ACK -------------------------->| (dedicated netns)
  |--- Msg 1 (3,256 B; T5: 3,464 B) ----------------------->| (msg1_knock_mac -> Decap -> Encap x2)
  |<-- Msg 2 (3,528 B; T5: 3,736 B; incl. biscuit + btag) --| (zero userspace HandshakeState RAM)
  |--- InitConf (200 B) [+ pipelined SESSION_OPEN] -------->| (open biscuit -> Split() -> verify ticket)
  |<-- SESSION_OPEN_RESP (Pfns2Token 134 B) ----------------| (zeroize SessionBindingSecret)
  |<== Encrypted StreamRecords (6 B hdr + AEAD) ===========>| (active data plane)
  |--- [120 s active] REKEY_MSG1 -> REKEY_MSG2 -> REKEY_CONF -> REKEY_ACK (in-band single-flight)
  |--- [180 s idle or unrenewed] Zeroize K_app_* & close TCP socket cleanly
```

**1. `HKDF-SHA3-384` `SymmetricState` (48-byte `ck` and `h`, zero stateful handshake nonce counter):**
Variable-length inputs to `MixHash` are `u32_le(len(x)) || x` length-prefixed. `ck` is never reused directly across `HKDF-Extract` salt and `HKDF-Expand` PRK roles:
- `Init(root)`: `ck = root` (`48 B`: `PROTOCOL_ROOT_DARK` for `ver = 0x01`, `PROTOCOL_ROOT_T5` for `ver = 0x05`); `h = root`.
- `MixHash(data)`: `h = SHA3-384(h || u32_le(len(data)) || data)`. Under `ver = 0x05`, static Classic McEliece 1 MB keys are pre-hashed as `SHA3-384(pk_mceliece)` before `MixHash`.
- `MixKey(secret)`: `prk = HKDF-Extract_SHA3-384(salt = ck, ikm = secret)`; `ck = HKDF-Expand_SHA3-384(prk, info = "pflink2.ck.v2", L = 48)`; `zeroize(prk)`.
- `MixKeyAndHash(psk)`: `prk = HKDF-Extract_SHA3-384(salt = ck, ikm = psk)`; `ck = HKDF-Expand_SHA3-384(prk, info = "pflink2.ck.v2", L = 48)`; `temp_h = HKDF-Expand_SHA3-384(prk, info = "pflink2.th.v2", L = 48)`; `MixHash(temp_h)`; `zeroize(prk)`.
- `DeriveKey(label, len)`: `prk = HKDF-Extract_SHA3-384(salt = ck, ikm = h)`; `out = HKDF-Expand_SHA3-384(prk, info = label, L = len)`; `zeroize(prk)`.
- `EncryptAndHash(label, plaintext)`: `k_msg = DeriveKey(label, 32)`; `ct = AEAD_ChaCha20Poly1305(k_msg, nonce = [0u8; 12], ad = h, plaintext)`; `MixHash(ct)`; `zeroize(k_msg)`. Fixing the handshake nonce to `[0u8; 12]` is safe because each step uses a unique `label` and evolving `h` to derive a fresh one-time `k_msg`.

Before Msg 1, both peers bind Stage 1 and commit both provisioned static `#pfnet-dark-kem` public keys (`s_static_hkem_pk`, `c_static_hkem_pk`; plus `SHA3-384(pk_mc)` under `ver = 0x05`). Both peers keep a 2-slot active/previous static key table indexed by 1-byte `s_key_epoch` and `c_key_epoch` with a 24-hour rotation grace window:
```text
Init(root_for_ver)
MixHash(KnockPacket[0..128] || knock_session_id)
MixHash(s_static_hkem_pk_digest)
MixHash(c_static_hkem_pk_digest)
```

**2. Exact 3-Message Flow (`Msg 1 -> Msg 2 -> InitConf -> Split()`):**

- **Msg 1 (Client → Gate; `ver = 0x01`: `3,256 B`, `ver = 0x05`: `3,464 B`):**
  The client picks a unique 32-bit `client_rx_key_id`, runs `HybridKEM.Encap(s_static_hkem_pk)` → `(ct_s, ss_s)`, generates ephemeral `(c_ephem_hkem_pk [1,600 B], c_ephem_hkem_sk)`, builds `Msg1_Header = ver(1B) | flags(1B = 0) | s_key_epoch(1B) | c_key_epoch(1B) | client_rx_key_id(4B) | knock_session_id(16B)` (`24 B`), runs `MixHash(Msg1_Header || c_ephem_hkem_pk || ct_to_s_static_hkem)`, `MixKey(ss_s)`, `MixKeyAndHash(PSK_peer)` (optional pairwise 32-byte PSK, `[0u8; 32]` if unused), computes `msg1_auth_tag = EncryptAndHash("pflink2.m1.auth.v2", "")` (`16 B`), and appends `msg1_knock_mac = KMAC256(DK_device_node, root_for_ver || Msg1[0..end-16], 16, S = "pflink2.m1.kmac.v2")`:
  ```text
  Msg1 (3,256 B on ver=0x01; 3,464 B on ver=0x05):
    Msg1_Header(24B) | c_ephem_hkem_pk(1,600B) |
    ct_to_s_static_hkem(1,600B; 1,808B on T5) | msg1_auth_tag(16B) | msg1_knock_mac(16B)
  ```
  Byte check: `24 + 1,600 + 1,600 + 16 + 16 = 3,256 B` (`ver = 0x05`: `3,464 B`). The gate verifies `msg1_knock_mac` first (`<1 µs`) before consuming `knock_session_id` or invoking `HybridKEM.Decap`. Under Priority-2 queue saturation after `msg1_knock_mac` passes, the gate replies with a tiny `ERR_BUSY(retry_after_ms)` frame (`>= 5 s` client backoff floor) instead of silently dropping. Otherwise it enforces `flags == 0` and exact `ver` / `s_key_epoch` / `c_key_epoch` equality with `KnockPacket`, validates `c_ephem_hkem_pk` per FIPS 203, decapsulates `ct_s`, mixes `ss_s` and `PSK_peer`, and verifies `msg1_auth_tag` before running Msg 2 encapsulations.

- **Msg 2 (Gate → Client; `ver = 0x01`: `3,528 B`, `ver = 0x05`: `3,736 B`):**
  The gate picks a unique 32-bit `gate_rx_key_id`, runs `HybridKEM.Encap(c_ephem_hkem_pk)` → `(s_ephem_hkem_ct [1,600 B], ss_e [48 B])` and `HybridKEM.Encap(c_static_hkem_pk)` → `(ct_to_c_static_hkem, ss_c [48 B])`, mixes `MixHash(client_rx_key_id || gate_rx_key_id || s_ephem_hkem_ct || ct_to_c_static_hkem)`, runs `MixKey(ss_e)` and `MixKey(ss_c)`, and encrypts `params` (`112 B`: `gate_rx_key_id [4 B] | server_nonce [16 B] | policy_hash [48 B] | max_record [2 B = 65535] | rekey_sec [2 B = 120] | reserved [40 B]`) via `ct_params = EncryptAndHash("pflink2.m2.params.v2", params)` (`128 B`).
  The gate seals `(ck [48 B] | h [48 B] | device_id [16 B] | biscuit_nonce [16 B random] | mono_exp_ms [8 B u64_le CLOCK_MONOTONIC])` (`136 B`) using `XChaCha20-Poly1305` under a gateway-local ephemeral key `K_biscuit` rotated every `15 s` and zeroized at `30 s` (strictly shorter than `120 s`/`180 s` forward secrecy) with `ad_biscuit = ver(1B) || client_rx_key_id(4B) || gate_rx_key_id(4B) || SHA3-384(s_static_hkem_pk)(48B)` into a 176-byte `biscuit` (`24 B nonce + 136 B ct + 16 B tag`). Finally, the gate runs `MixHash(biscuit)`, computes `msg2_btag = EncryptAndHash("pflink2.m2.btag.v2", "")` (`16 B`) to authenticate `biscuit` before any pipelined `SESSION_OPEN`, and immediately zeroizes userspace handshake state:
  ```text
  Msg2 (3,528 B on ver=0x01; 3,736 B on ver=0x05):
    client_rx_key_id(4B) | gate_rx_key_id(4B) | s_ephem_hkem_ct(1,600B) |
    ct_to_c_static_hkem(1,600B; 1,808B on T5) | ct_params(128B) | biscuit(176B) | msg2_btag(16B)
  ```
  Byte check: `4 + 4 + 1,600 + 1,600 + 128 + 176 + 16 = 3,528 B` (`ver = 0x05`: `3,736 B`; fits within 3 × 1,400 B TCP MSS).

- **Msg 3 — `InitConf` (Client → Gate, `200 B`):**
  The client decrypts `ct_params`, runs `MixHash(biscuit)`, verifies `msg2_btag`, computes `initconf_auth_tag = EncryptAndHash("pflink2.m3.conf.v2", "")` (`16 B`), and sends `client_rx_key_id(4B) | gate_rx_key_id(4B) | initconf_auth_tag(16B) | biscuit(176B)` (`200 B`). The gate opens `biscuit` under `K_biscuit`, checks `now_mono_ms <= mono_exp_ms` (`<= 5 s` monotonic window) and verifies `biscuit_nonce` is absent from the 30-second seen-set (which fails closed under saturation rather than evicting live entries). It replays `MixHash(biscuit)` and `EncryptAndHash("pflink2.m2.btag.v2", "")`, verifies `initconf_auth_tag`, inserts `biscuit_nonce` into the 30-second seen-set, and calls `Split(ck, h)`.
  - *Stale static-key recovery:* After 3 consecutive non-`ERR_BUSY` TCP aborts on `Msg 1` following confirmed knock delivery, the client refreshes the server's `did:pftl` document out-of-band over `pfnet-edge-gate` or an authenticated key-manifest endpoint.

- **Directional `Split(ck, h)` and Secret Channel-Binding Exporter:**
  ```text
  K_app_c2s            = DeriveKey("pflink2.app.c2s.v2", 32)  // Client -> Gate AEAD (n_c2s = 0, rx_key_id = gate_rx_key_id)
  K_app_s2c            = DeriveKey("pflink2.app.s2c.v2", 32)  // Gate -> Client AEAD (n_s2c = 0, rx_key_id = client_rx_key_id)
  SessionBindingSecret = DeriveKey("pflink2.exp.v2", 48)      // Zeroized immediately after SESSION_OPEN or SESSION_RESUME
  ```
  Both peers immediately `zeroize` `ck`, `h`, and all ephemeral `HybridKEM` private keys. The client MAY pipeline `SESSION_OPEN` immediately after `InitConf`.

- **Streamed Admission (`SESSION_OPEN` / `SESSION_OPEN_RESP`) and Post-Handshake 1-RTT Resumption:**
  After `Split()`, the client streams `SessionOpenReqV1` (`chal_epoch` set to `KnockPacket`'s `L1 block_clock` minute epoch; `server_nonce` from `Msg 2`) across `<=65,535 B` `StreamRecord` chunks (`verb_id = 0x00000001`, `CHUNK_CONT` on non-final chunks), signing `("pfnet.open.v2" || ver || SessionBindingSecret || lane || client_ephem_pk || chal_epoch || server_nonce || SHA3-384(capability_ticket))`. The gate enforces `<= 1` concurrent reassembly buffer per `device_id`, `<= 16` per `/24` or `/56` subnet, `<= 64 MiB` global cap, and a `5 s` chunk timeout, then replies with `SESSION_OPEN_RESP` (`verb_id = 0x00000002`, `Pfns2Token [134 B] | status [1 B]`). Both peers immediately zeroize `SessionBindingSecret`.
  Within `Pfns2Token`'s 15-minute TTL, a reconnecting client opens a fresh connection (knock + TCP + `pflink/2`, ~125 ms projected total) and sends post-handshake 1-RTT `SESSION_RESUME` (`verb_id = 0x00000003`, `Pfns2Token [134 B] | client_ephem_pk [2,592 B] | ML-DSA-87_sig_over("pfnet.res.v2" || SessionBindingSecret || Pfns2Token)`). The gate checks `SHA3-384(client_ephem_pk) == Pfns2Token.client_pk_hash` and the signature, skipping the 43–131 KB `SESSION_OPEN` ticket upload. Reusing AEAD keys across broken sockets and 0-RTT application payloads are both forbidden.

#### 3.2.3 Nonce Lifecycle, Mandatory 120 s Active Re-Handshake, and Clean 180 s Expiry

- **Strict nonce lifecycle:** Each directional key `K_app_dir` maintains an independent 64-bit unsigned little-endian counter `n_dir` initialized to `0` per `Split()`, encoded as `[0u8; 4] || u64_le(n_dir)`. Any TCP `DECRYPT()` failure immediately aborts and zeroes the session without advancing `n_dir`. Sessions MUST rekey before `REKEY_AFTER_MESSAGES = 2^60` and hard-abort before `REJECT_AFTER_MESSAGES = 2^64 - 2^13 - 1`.
- **Single-flight 120 s active re-handshake:** A session is *active* if at least one non-keepalive application `StreamRecord` was sent or received during the current key epoch; passive keepalives do not keep an idle session alive. Only active sessions rekey, while idle sessions remain silent until 180 s expiry. Both peers set `TCP_NOTSENT_LOWAT` so control frames are not head-of-line blocked behind buffered data. The initiator triggers a single-flight rekey at `REKEY_AFTER_TIME = 120 s ± 5 s` jitter (or `135 s` on advisory `ERR_REKEY_REQUIRED`) and sends `REKEY_MSG1` once over TCP with a single `30 s` completion deadline. If `REKEY_ACK` does not arrive within `30 s`, the peer closes TCP cleanly and reconnects via `SESSION_RESUME`. Rekey control frames (`verbs 0x00000004`–`0x00000006`) interleave cleanly between `CHUNK_CONT` frames.
  - *In-session rekey schedule and wire budgets:* Because in-band rekeying runs inside an already authenticated TCP session, the gate holds one tiny `pending_rekey` slot (`ck`, `h`, `rekey_epoch`) per active session rather than shipping a biscuit. Both peers run `Init(rekey_root_for_ver)` (`PROTOCOL_ROOT_REKEY` for `ver = 0x01`; `PROTOCOL_ROOT_T5_REKEY` for `ver = 0x05`), bind `MixHash(session_id || u64_le(rekey_epoch))`, commit `MixHash(s_static_hkem_pk_digest)` and `MixHash(c_static_hkem_pk_digest)`, and run the exact same `MixHash`/`MixKey` sequence as the initial handshake (`"pflink2.r1.auth.v2"`, `"pflink2.r2.params.v2"`, `"pflink2.r3.conf.v2"`) with zero prior session secrets chained:
    - `REKEY_MSG1` (`3,240 B` on `ver = 0x01`; `3,448 B` on `ver = 0x05`): `RekeyMsg1_Header (24 B: ver [1] | flags [1 = 0] | s_key_epoch [1] | c_key_epoch [1] | new_client_rx_key_id [4] | rekey_epoch [8 u64_le] | reserved [8 = 0]) | c_ephem_hkem_pk (1,600 B) | ct_to_s_static_hkem (1,600 B; 1,808 B on T5) | rekey_m1_auth_tag (16 B)`.
    - `REKEY_MSG2` (`3,336 B` on `ver = 0x01`; `3,544 B` on `ver = 0x05`): `new_client_rx_key_id (4 B) | new_gate_rx_key_id (4 B) | s_ephem_hkem_ct (1,600 B) | ct_to_c_static_hkem (1,600 B; 1,808 B on T5) | ct_params (128 B)`.
    - `REKEY_CONF` (`24 B`): `new_client_rx_key_id (4 B) | new_gate_rx_key_id (4 B) | rekey_conf_tag (16 B)`.
  - *Deterministic cutover and key erasure:* Upon verifying `REKEY_CONF` and `rekey_epoch > last_rekey_epoch`, the gate destroys `pending_rekey`, advances `last_rekey_epoch`, and sends an immediate 0-payload encrypted `REKEY_ACK` under `new_client_rx_key_id`. Any duplicate `REKEY_CONF` or regressed `rekey_epoch` aborts the session. Both peers hold a 2-slot RX key ring indexed by `rx_key_id` and zeroize the previous directional receive key upon authenticating the first TCP record under the new `rx_key_id` (with a hard fallback wipe at `180 s`).
- **Clean 180 s expiry and unambiguous dead-peer timers:**
  - At `135 s` on an active session without a completed rekey, the gate emits advisory `ERR_REKEY_REQUIRED` (`0x0A`) while keys remain live.
  - At `REJECT_AFTER_TIME = 180 s`, both peers overwrite and zeroize all transport keys (`K_app_*`) and close the TCP socket cleanly. SDK connection pools retain the 15-minute `Pfns2Token` so subsequent requests reconnect transparently via `SESSION_RESUME`.
  - Receivers emit a 0-payload encrypted keepalive after `10 s` of silence only after receiving an authenticated frame with no outbound data queued. The `15 s` dead-peer timer (`TCP_USER_TIMEOUT = 15 s`, configurable to `30 s` on lossy links) arms strictly after sending an authenticated frame with no authenticated frame received in reply. Idle sockets with no unacknowledged outbound data stay quiet until `180 s` expiry. Push-feed clients MAY enable optional `PersistentKeepalive` (`25 s`).

### 3.3 Priority Workqueue Isolation and Canonical Error Codes

Both gateways MUST reserve `>=50%` of cores for warm `ChaCha20-Poly1305` traffic and mutual transcript signing. Untrusted Binius verification (`<=25%` of cores, seccomp sandbox, `<=180 KB` cap, `pfnet-edge-gate` only) and `pflink/2` `HybridKEM` handshakes (`pfnet-dark-gate`) run on isolated workqueues with strict priority lanes:

- **Priority 1 (protected):** Active-session 120 s rekeys and in-flight `InitConf` completions receive dedicated worker capacity so admission bursts never starve live sessions into 180 s expiry.
- **Priority 2 (shed first):** Cold `Msg 1` handshakes and cold `ML-DSA-87` FastPay verifications share a bounded queue (`MAX_QUEUED_INCOMING_HANDSHAKES = 4,096` with per-device and `/24`/`/56` token buckets) returning `ERR_BUSY` when saturated. Under Lane `0x01` flood on `pfnet-edge-gate`, the gate MAY return `ERR_STAMP_REQUIRED` demanding a $0.005 x402 stamp before dispatching Binius proofs to the sandbox.

| Code | Name | Condition & Required Client/Gate Action |
|---|---|---|
| `0x00` | `OK` | Session or frame accepted. |
| `0x01` | `ERR_SLOT_IN_USE` | Lane `0x01` nullifier `sn_domain` active in current epoch; client steps `s' = (s + 1) mod K_max`. |
| `0x02` | `ERR_REVOKED_CREDENTIAL` | Credential absent from `issuance_root`, present in `revocation_accumulator_root`, or below `compromise_cutoff_height`. |
| `0x03` | `ERR_BOND_INSUFFICIENT` | `ServiceBondV1.amount_B < B_min`, wrong `service_did`, or insufficient `claim_until_height`. |
| `0x04` | `ERR_STAMP_REQUIRED` | Gate under pre-auth pressure; client attaches a $0.005 x402 FastPay admission stamp and retries. |
| `0x05` | `ERR_SANDBOX_BUSY` | Binius worker queue saturated; client backs off using `retry_after_ms`. |
| `0x06` | `ERR_VERB_FORBIDDEN` | `verb_id` not set in session `verb_bitmap` or `DelegationCredentialV1`; gate rejects pre-backend. |
| `0x07` | `ERR_SIG_REQUIRED` | Slashable verb missing required client `ML-DSA-87` signature (`flags & 0x01`); gate MUST NOT forward. |
| `0x08` | `ERR_TAP_REQUIRED` | Privileged verb missing valid `pft-tap-device` signature (`flags & 0x02`) over canonical fields. |
| `0x09` | `ERR_TAP_RATE_LIMITED` | Client exceeded `PFNetServicePolicyV1.tap_budget` cadence; gate rejects until `block_clock` advances. |
| `0x0A` | `ERR_REKEY_REQUIRED` | Advisory warning emitted at `135 s` while keys remain live; client starts rekey if not already in flight. |
| `0x0B` | `ERR_BUSY` | Priority-2 cold handshake queue saturated (emitted only after `msg1_knock_mac` verifies); client backs off `>= 5 s`. |

*(Invalid `PFNET-Dark` UDP knocks, unknown `device_handle`s, and non-policy `ver` bytes return no error code—`pfnet-dark-gate` drops them silently with `0 B`.)*

---

## 4. Admission Lanes, Framing, Bonds, and Attack Walkthrough

**Status: Target architecture (not built).**

### 4.1 Three Admission Lanes and Reconciled `ML-DSA-87` Byte Budgets

Services commit `PFNetServicePolicyV1` (accepted lanes, issuer roots, bond schedule, verb schemas, `tap_budget`, and `ServiceTermsHash`) into their `did:pftl` document.

1. **Lane `0x01` — `Human-Verified` (`pfnet-edge-gate` only):** Each `CredentialIssuerV1` anchors an append-only `issuance_root` and a sorted/sparse `SHAKE256` `revocation_accumulator_root` on L1. Clients omit any `did:pftl`, generate a fresh ephemeral `ML-DSA-87` key, and prove in Binius for `service_did`, 15-minute epoch $e$, and slot $s \in \{0, \dots, K_{\max}-1\}$ (default $K_{\max} = 4$): membership in `issuance_root`, non-membership in `revocation_accumulator_root`, `issued_height >= compromise_cutoff_height` and `block_clock < expiry`, $0 \le s < K_{\max}$, and domain-scoped nullifier `sn_domain = SHAKE256("pfnet.human.v1" || sk_cred || service_did || e || s)` bound to `client_ephem_pk`. Multi-node clusters share 48-byte nullifiers in a consistent-hashed store (`SETNX`, TTL = 15 m + 60 s skew; 1M active sessions = 48 MB).
   - *Day-1 browser path:* Measured single-path `PFSH03` native 16-thread proving on `main` (`crates/privacy_binius/`) takes `2.71 s`. The unbuilt two-path circuit targets `<3 s` native desktop and `<5 s` WASM SIMD in Milestone `P3`. Until `P3` lands, web and mobile clients use `PFNET-Edge` Lane `0x02`/`0x03` (`SponsoredBondV1` / `ServiceBondV1`, signed in WASM in ~3 ms) or desktop `pfnet-prover-helper` (an optional untrusted local prover daemon). Privileged `REQUIRE_HUMAN_TAP` verbs (`P5`) require a strictly separate off-host `pft-tap-device` with trusted display and `>=1.5 s` hold confirmation.
2. **Lane `0x02` — `Bonded-Agent` (`pfnet-edge-gate` and `pfnet-dark-gate`):** `Agent` `did:pftl` + `DelegationCredentialV1` (`allowed_services`, `allowed_verbs`, `spend_cap`, `expiry_height`, `revocation_epoch`) + exclusive `ServiceBondV1` FastPay certificate ($B \ge B_{\min}$).
3. **Lane `0x03` — `Bonded-Anonymous` (`pfnet-edge-gate` only):** Fresh ephemeral `ML-DSA-87` key (zero DID, legal ID, or biometrics) + exclusive `ServiceBondV1` funded from a shielded Binius output + replay nullifier `sn_anon = SHAKE256("pfnet.anon.v1" || bond_lock_id || service_did || epoch)`.

Every byte budget below follows the `CompactVoteSet` formula `V = 54 + q × (5 + 4,627) = 54 + 4,632 × q` (`crates/types/src/compact_vote.rs`, `ML-DSA-87` `pk = 2,592 B`, `sig = 4,627 B`):

- **Compact binary `ServiceBondV1` certificate (`V + 7,450 B`):** `2,592 B` owner PK + `4,627 B` owner signature + `231 B` compact binary bond header.
- **Ordinary JSON-order compact FastPay certificate (`V + 13,156 B`, `docs/specs/fast-lanes-v1.md` §5.2):** reference size if wrapping an unmodified JSON FastPay order.
- **`SessionOpenReqV1` struct fields (`7,248 B`):** `lane (1 B) + client_ephem_pk (2,592 B) + chal_epoch (8 B) + server_nonce (16 B) + ticket_len (4 B) + client_sig (4,627 B)`. On `PFNET-Dark`, adding 1-record `StreamRecord` framing (`30 B`) gives `7,278 B`.
- **Compact `DelegationCredentialV1` (`~4,820 B`):** `4,627 B` `ML-DSA-87` signature + `~193 B` scope/cap/expiry fields (controller PK resolved via `did:pftl`).

| Committee & Quorum | Compact `ML-DSA-87` Vote Set (`V`) | Compact Binary `ServiceBondV1` Cert (`V + 7,450 B`) | Ordinary FastPay Cert (`fast-lanes-v1.md`) | Lane `0x02` `SESSION_OPEN` (`PFNET-Dark`: Bond + Deleg + Open + 30 B framing) | Lane `0x03` `POST /session` (`PFNET-Edge`: Bond + 48 B `sn_anon` + Open + 1,600 B `ct_hkem`) |
|---|---:|---:|---:|---:|---:|
| **5 of 7** (`main` PR 568 cap) | 23,214 B | **30,664 B** | 36,370 B | **42,762 B** (~43 KB) | 39,560 B (~40 KB) |
| **11 of 16** (genesis target) | 51,006 B | **58,456 B** | 64,162 B | **70,554 B** (~71 KB) | 67,352 B (~67 KB) |
| **24 of 35** (outer ceiling) | 111,222 B | **118,672 B** | 124,378 B | **130,770 B** (~131 KB) | 127,568 B (~128 KB) |

Lane `0x01` `POST /pfnet/v1/session` over `PFNET-Edge` HTTP/3 (`155–180 KB` Binius proof + `7,248 B` `SessionOpenReqV1` + `1,600 B` `ct_hkem`) totals **`~164–189 KB`**.

### 4.2 Data-Plane Framing and Mutual Hash-Chained Transcripts

On `PFNET-Dark`, every `StreamRecord` obeys a **65,535-byte hard cap**. Large `SESSION_OPEN` tickets and 16 MiB CIDv1 attachments stream across sequential `CHUNK_CONT` records. To avoid unauthenticated-length TCP stall vectors, the 6-byte header carries a cleartext 2-byte `body_ct_len` strictly validated to `24 <= body_ct_len <= 65,529` before reading and authenticated in `ad = hdr[6B]`. Inner encrypted `pad_len` (16 B default; 256 B buckets for sensitive traffic) hides payload sizes, and the parser frames records into 16-byte-aligned buffers for SIMD `ChaCha20-Poly1305`:

```text
StreamRecord (total wire size <= 65,535 B; parsed into 16-byte-aligned SIMD buffers):
  rx_key_id (4B u32 LE) | body_ct_len (2B u16 LE, strictly 24..=65,529)                                          // 6B wire header
  ||
  AEAD_ChaCha20Poly1305(K_app_dir, [0u8; 4] || u64_le(n_dir), ad = hdr[6B],
      verb_id     (4B u32 LE: 0x00000001..0x00000006 reserved for control verbs) ||
      flags       (1B: bit0=CLIENT_SIGNED, bit1=HUMAN_TAP, bit2=CHECKPOINT_SIGNED,
                       bit3=SESSION_CLOSE, bit4=CHUNK_CONT) ||
      pad_len     (1B u8: 0..255 B zero-padding; default 16 B alignment, optional 256 B buckets) ||
      payload_len (2B u16 LE) ||
      canonical_protobuf3_envelope (payload_len B) ||
      optional_mldsa87_sig (0B or 4,627B) ||
      zero_pad (pad_len B)
  )                                                                                                             // inner_len + 16B tag
```

- **Exact `PFNET-Dark` framing overhead (before `0–15 B` alignment pad):** `6 + 8 + 16 = 30 bytes` unsigned (`4,657 bytes` `ML-DSA-87` signed). Maximum inner plaintext per record is `65,513 B` (`6 + 65,513 + 16 = 65,535 B`).
- **Mutual authenticated termination:** Clean teardown MUST exchange `SESSION_CLOSE` (`flags & 0x08`) in both directions, carrying `H_resp_last`, so forged TCP `RST`/`FIN` truncation of trailing receipts is distinguishable from clean disconnect.
- **Unforgeable mutual transcript chain:** Symmetric AEAD frames cannot serve as slashing evidence because the gateway holds `K_app_*`. Every slashable or state-mutating verb in a bonded lane MUST carry a client `ML-DSA-87` signature before forwarding (`flags & 0x01`, `+4,627 B`):
  - Client signs `H_req_i = SHA3-384("pfnet.req.v2" || H_resp_{i-1} || seq_i || verb_id_i || req_envelope_i)`.
  - Gate signs `H_resp_i = SHA3-384("pfnet.resp.v2" || H_req_i || status_i || SHA3-384(resp_envelope_i))`.
  - Intermediate anchors let disputing parties reveal only disputed `(H_resp_{i-1}, req_i, resp_i)` slices.
- **Optional uncommitted read window:** Low-value read APIs MAY allow up to `N_uncommitted` (e.g., 32) unsigned reads between signed checkpoints (`~145 B` amortized signature + `30 B` framing = `~175 B` total at `N = 32`), capping trailing read value below prepaid x402 fees.

### 4.3 `ServiceBondV1`, Deterministic Slashing, and Economic Bounds

#### Object Schema, FastPay Guard Coordination, and Deterministic Slashing (MVP `P2a`)

Every bond is exclusively encumbered to one `service_did` to prevent N× over-pledging. On `main` today (`docs/specs/fast-lanes-v1.md` §7), FastPay wraps native PFT only and has no bond open or honest-close verb. Milestone `P2a` builds a dedicated bond state machine coordinating reservations with ordinary spending, preserving permanent spent-version guards (expiry alone never unlocks an input; release requires explicit `BondRelease` plus committee release attestation or ordered recovery), and shipping native PFT collateral at MVP while deferring `pfUSDC` collateral until issued-asset FastPay rules land in `P2b`.

```text
ServiceBondV1 {
    bond_id:             [u8; 48],           // SHA3-384("pfnet.bond.v2" || object_id || version || service_did)
    asset_id:            AssetId,            // native PFT at MVP; pfUSDC once issued-asset FastPay lands
    amount_B:            u128,
    client_ephem_pk:     [u8; 2592],         // fresh ML-DSA-87 pk (shielded-funded for unlinkability)
    sponsor_pk:          Option<[u8; 2592]>, // Some(...) for SponsoredBondV1
    service_did:         DidPftl,
    service_terms_hash:  [u8; 48],
    active_until_height: u64,
    claim_until_height:  u64,                // active_until + T_claim (0h / 7d / 30d; early CleanRelease allowed)
}

States: Unlocked -> Locked (FastPay v3 off-chain committee, 0 L1 bytes)
        Locked   -> Released (BondRelease or early CleanRelease + committee attestation, permanent spent-version guard)
                 -> DetSlashed (L1 deterministic fault proof; MVP P2a)
                 -> Disputed (DisputeClaimV1 before claim_until_height; post-MVP P2b companion spec)
```

- **Capital modes and carry cost:** Repeat services use 24-hour exclusive bilateral `ServiceBondV1` channels allowing unlimited 15-minute `pfns2` sessions with zero extra FastPay calls. One-off visits draw from an `OwnedObjectPool` (a pre-split wallet pool of $5–$25 coin objects). `CleanRelease` lets a service co-sign immediate release before `T_claim` expires once logs clear. At 5% APR (USD-equivalent), holding $1,000 costs `$0.14/day` (`$0.96` over 7 days), holding $15,000 costs `$2.05/day` (`$14.38` over 7 days), and a $100,000 institutional channel with a 30-day cooldown costs `$411` per 30-day period.
- **Surviving FastPay committee rotation:** Intra-epoch locks execute off-chain (`0 L1 bytes`). Epoch-crossing locks either anchor into one 48-byte `ActiveBondRoot` certified by the outgoing `2f+1` committee at epoch handoff, or anchor directly as one L1 bilateral channel object.
- **MVP deterministic on-chain slashing (`P2a`, zero jury):** Triggers strictly on three objective, L1-native proofs (L1 never runs Protobuf parsers; schema errors are rejected pre-backend by the gateway):
  1. *FastPay equivocation:* Two conflicting FastPay locks on the same `(object_id, version)`.
  2. *Delegation violation:* A client-signed `StreamRecord` whose `verb_id` bit is clear in the signed `DelegationCredentialV1.allowed_verb_bitmap` or whose signed `revocation_epoch` is revoked on L1 (catching offline-signed unauthorized calls even if an edge node accepted them under stale cache).
  3. *Unpaid x402 obligation:* A signed cumulative `X402PaymentPromise` left uncured after a 24-hour `T_settle` window (`min(cumulative_amount, B)` slashed).

#### Economic Sizing Bounds and Post-MVP Adjudication Baseline (`P2b`)

Full juror sortition, `SHA3-384` commit-reveal beacon rules, and fault-class evidentiary procedures live in the dedicated `P2b` adjudication companion specification. Under `P2b`, a filing service escrows counter-bond $C_s = \alpha B$ (default $\alpha = 0.5$) plus arbitration fee $F = \max(\$350, 0.01 B)$ (Class 2–4) or $F = \max(\$2,500, 0.02 B)$ (Class 1 exploit reproduction), with burned fraction $\beta = 0.5$. Total escrowed funds sum identically to $B + C_s + F$:

| Verdict | Adjudicators | Burned | Client | Service | Net Service Change |
|---|---|---|---|---|---|
| **`ClientLiable`** | $F$ | $\beta B$ (`0.5 B`) | $0$ | $C_s + (1 - \beta)B$ | $+(1 - \beta)B - F$ |
| **`ServerFalseClaim`** | $F$ | $0$ | $B + C_s$ | $0$ | $-(\alpha B + F)$ |
| **`NoFault`** *(innocent bug)* | $F$ | $0$ | $B$ | $C_s$ | $-F$ *(bounded economic griefing)* |
| **`HungTimeout`** *(post-R2)* | $0$ *(absent jurors incur liveness slash $S_{\text{absent}}$)* | $0$ | $B$ | $C_s + F$ | $0$ |

*(Even when rejected, a frivolous filing locks the client's bond for 48–120 h until adjudication closes; `F` and `C_s` price nuisance filings above break-even rather than eliminating lockup. Under the `P2b` commit-reveal beacon, `k` colluding final revealers hold up to $2^k - 1$ selective-abort trials, deterred by validator non-reveal slashing. Juror stake $S_{\text{juror}} \ge \frac{2(B + C_s)}{M_{\text{jury}}}$ requires `$625,200`/juror at $M_{\text{jury}} = 5$ on a `$1.042M` bond, so bonds above `$100k` route to bonded institutional adjudicator syndicates.)*

Three closed-form bounds guide `PFNetServicePolicyV1` sizing (treating $p_{\text{success}}$ and $p_{\text{slash}}$ as operator risk estimates rather than observables):

1. **Attacker Deterrence Floor ($B_{\text{deter}}$):** Setting $p_{\text{success}} G - p_{\text{slash}} B \le 0$ yields $B_{\text{deter}} = \frac{G \cdot p_{\text{success}}}{p_{\text{slash}}}$.
2. **Honest Service Restitution Floor ($B_{\text{restit}}$):** Requiring $(1 - \beta)B - F \ge L_{\max}$ yields $B_{\text{restit}} = \max\left(\frac{L_{\max} + F_{\min}}{1 - \beta},\; \frac{L_{\max}}{1 - \beta - f_{\text{rate}}}\right)$. At $\beta = 0.5$ and Class 1 $F_{\min} = \$2,500, f_{\text{rate}} = 0.02$, this evaluates to $\max(2(L_{\max} + \$2,500),\; L_{\max}/0.48)$. Policy sets $B_{\min} = \max(B_{\text{floor}},\; B_{\text{deter}},\; \gamma \cdot B_{\text{restit}})$, where $B_{\text{floor}}$ is the baseline anti-spam floor (at least $10 \cdot c_{\text{rental}}$ on credential-gated lanes) and $\gamma \in [0, 1]$ is the target restitution coverage fraction.
3. **Dishonest Server Deterrence:** With false-claim ruling probability $p$ (`ServerFalseClaim`) and $q$ (`NoFault`), $E[\text{false claim}] = (1 - p - q)(1 - \beta)B - p\alpha B - F$. Even at $F = 0, q = 0$, setting $\alpha = 0.5, \beta = 0.5$ makes false claims negative-EV whenever $p > 50\%$ (versus $66.7\%$ if $\beta = 0$).

| Service Profile | Gain / Loss ($G = L_{\max}$, Class 1 Fee $F$) | Deterrence $B_{\text{deter}}$ ($\frac{p_{\text{success}}}{p_{\text{slash}}} = 0.5 / 1.0 / 2.0$) | Full-Restitution Floor ($\gamma=1, \beta=0.5, f=0.02$) | Hold `T_claim` & Milestone Scope |
|---|---|---|---|---|
| **Public data / search API** | $1 batch ($F = \text{n/a}$, $\gamma = 0$) | $0.50 / $1 / $2 *(policy floor $B_{\text{floor}} = \$5$)* | n/a (deterrence only) | `0 h`; `OwnedObjectPool` coin or $0.01 x402 (`P2a` MVP) |
| **Enterprise MCP / SaaS write API** | $5,000 capped action ($F = \$2,500$) | $2,500 / $5,000 / $10,000 | $15,000 | `7 d` (or `CleanRelease`); 24 h bond, `N=1` (`P2b` adjudication) |
| **Institutional settlement node** | $500,000 batch ($F = \$20,840$) | $250,000 / $500,000 / $1,000,000 | $1,042,000 | `30 d` unbonding; bilateral bond + syndicate (`P2b` adjudication) |

### 4.4 Attack Walkthrough: Bonded Agent Exploiting a Backend Parser Bug

Consider an autonomous agent (Lane `0x02`) holding a `$15,000` `ServiceBondV1` (`T_claim = 7 d`) attacking an enterprise SaaS API:

1. **Delivery:** The agent sends a schema-valid `UpdateDocument` request (`verb_id = 0x14`) carrying a heap-spray gadget. The gateway verifies `client_sig_47` over `H_req_47`, forwards the request, and signs `H_resp_47`. Deterministic slashing does not trigger.
2. **Regime A — Silent Exfiltration ($p_{\text{slash}} \to 0$):** If the exploit exfiltrates data undetected for 7 days, the bond unlocks cleanly. At $p_{\text{slash}} = 0.01$, $B_{\text{deter}}$ would demand $100 G$—capital-prohibitive. Economic bonds do not stop stealth zero-days; defense rests on `pfnet-dark-gate` isolation, narrow verb scopes, and off-host `pft-tap-device` approval.
3. **Regime B — Crash/SIEM-Detected Exploit (e.g., $p_{\text{slash}} = 0.5$, `P2b`):** If a crash dump links the fault to `seq = 47` six hours later, the service patches the bug (or routes to the embargoed `CLASS1_SEC` juror tier), escrows `C_s = $7,500` + `F = $2,500`, and sends encrypted `(H_resp_46, req_47, client_sig_47, H_resp_47, reproducer)` to the 5-of-7 panel. Jurors verify `client_sig_47`, reproduce the memory corruption against `build_image_hash`, and confirm the exploit gadget (normal crashing inputs rule `NoFault`). On `ClientLiable`, `$7,500` is burned, `$7,500` nets `$5,000` restitution after `$2,500` fee `F`, and the agent's `did:pftl` records a permanent fault event.

---

## 5. Deployment Chokepoints, Companion Integrations, and Privacy Boundaries

### 5.1 Deployment Paths and Companion Hooks

1. **Validator peering and institutional APIs (`pfnet-dark-gate`, MVP):** Validator clusters, financial networks, and internal MCP servers control both endpoints. Deploying `pfnet-dark-gate` removes exposed TLS and login parsers immediately.
2. **CDNs and API gateways (`pfnet-edge-gate`, MVP):** Reverse proxies already maintain bot walls and Web Bot Auth. Placing `pfnet-edge-gate` in front of public APIs converts scraper traffic into `Bonded-Agent` sessions or $0.005 x402 stamps over standard HTTP/3.
3. **Commercial AI agent frameworks (MVP):** As default-deny edges block anonymous crawlers, agent platforms need one portable collateralized credential standard (Lane `0x02`) instead of bilateral API keys per host.
4. **Consumer browsers, wallets, and `H2H` relays (Post-MVP `P3`/`P5`):** Consumers start with zero PFT via `PFNET-Edge` Web Mode and institutional `SponsoredBondV1` vouchers ($5–$25 starter cap, principal returned to `sponsor_pk` on honest release), upgrading later to the `PFNET` browser extension or `pft-tap-device`. Human-to-Human messaging (full schemas in `docs/specs/message-protocol-v1.md`) admits cold messages over `pfnet-edge-gate` with $0.005 x402 postage plus a $0.05 refundable contact bond (`T_review = 72 h` review window; 100% burned on spam flag). Accepted mobile roaming contacts stay on QUIC `pfnet-edge-gate` for connection migration, while stationary relays may upgrade to `pfnet-dark-gate`.

### 5.2 Exclusion, Issuer Centralization, and Exact Privacy Boundaries

- **Financial exclusion and issuer oligopoly:** Zero-bond Lane `0x01` ($K_{\max}$ concurrency caps) and `SponsoredBondV1` prevent mandatory collateral from excluding unbanked users, while issuer-free Lane `0x03` (`Bonded-Anonymous`) provides an escape hatch if giant identity issuers cartelize. Preventing commercial operators from gating high-value tiers behind self-funded bonds remains a governance limit beyond cryptography.
- **Hidden:** Cross-service identity correlation on `pfnet-edge-gate` Lane `0x01` (ephemeral PKs, no DID, domain-scoped `SHAKE256` nullifiers) and Lane `0x03` (shielded-funded ephemeral PKs); `PFNET-Dark` rotating handles and masked knock bodies; inner `StreamRecord` payload sizes (via 16 B / 256 B `pad_len`); `message-protocol-v1` payloads; and L1 visibility into traffic graphs, transcripts, or biometrics.
- **Not hidden:** On `pfnet-dark-gate`, per-device keys identify the connecting device to the gateway (unlinkable Lanes `0x01`/`0x03` MUST use `pfnet-edge-gate`); fixed `pflink/2` handshake sizes and cleartext `ver` / `body_ct_len` fields can be fingerprinted by passive DPI (anti-censorship obfuscation is out of scope); source IP addresses remain visible to the destination gateway (IP anonymity requires Tor, mixnets, or multi-hop VPNs); a 24-hour bilateral `ServiceBondV1` links sub-sessions within that single service until the ephemeral key rotates; and unmodified browsers in Web Mode expose target origins during TLS SNI and WebPKI bootstrap.

---

## 6. Post Fiat Stack Integration, Budgets, and Capacity

### 6.1 Primitive Mapping to `postfiatl1v2` (`public/main` at `42cdd44e0`)

No `PFNET/1` code exists on `public/main` today. Every "measured" upstream property below cites its pinned repository artifact on `public/main` (`42cdd44e0`):

| Layer | `postfiatl1v2` Component & Path | Status at `42cdd44e0` | Measured / Existing Properties | Required `PFNET/1` Delta |
|---|---|---|---|---|
| **Sub-second locks & cancel** | **FastPay v3** (`crates/node/src/fastpay_rpc_v2.rs`, `crates/types/src/fastpay_recovery_types.rs`, `docs/specs/fast-lanes-v1.md`) | **On `main`** (109 Lean 4 theorems in `formal/lean/fastpay-v3/`) | Live 6-val WAN 5-of-6 cert **273 ms p50**, receipt quorum **564 ms p50** (28 Nov 2026); x402 **322 ms p50 / 350 ms p95**; wraps **native PFT only**; `PR 568` (`1d01597dc`) caps `ML-DSA-87` root profile at **7 validators** | Add `ServiceBondV1`, `SponsoredBondV1`, `ActiveBondRoot`, permanent guard coordination (`P2a`), compact binary recovery (`16`/`35` val), and `AdjudicatorRegistryV1` (`P2b`) |
| **PQ signatures** | **Crypto Provider** (`crates/crypto_provider/src/signature.rs`) | **On `main`** (built & tested) | `ML-DSA-87` (`pk = 2,592 B`, `sig = 4,627 B`, `sk = 4,896 B`, Category 5) and `ML-DSA-65` built; `SLH-DSA` tags reserved | Bind `ML-DSA-87` into `pfnet-edge-gate`, `pfnet-dark-gate`, `SessionOpenReqV1`, `ServiceBondV1`, and `message-protocol-v1` (`P1a`/`P2a`) |
| **PQ epoch randomness** | **SHA3-384 commit-reveal beacon** (on shipped `sha3` crate) | **Not built** | 100% hash-based PQ; zero elliptic-curve VRF assumptions | Add validator commit-reveal fields + slashed omission penalty (`P2b`) |
| **PQ authenticated link** | **`pflink/1`** (`crates/network/src/link.rs`, `formal/pflink1/pflink1.pv`) | **Open branch** (`f34003a54`, NOT on `main`) | Stateless HMAC cookie, `ML-DSA-65` auth, `ML-KEM-768 + X25519`, `ChaCha20-Poly1305`, ProVerif model | Refactor into standalone `<3,000 LoC` mutual static-KEM `pflink/2` crate (`P0`/`P1a`) |
| **Unlinkable PQ credentials** | **Peel-Binius-Shielded PFSH03** (`crates/privacy_binius/`, `tools/pft-binius-shielded-pq/`) | **On `main`** (single-path only) | Characteristic-2 tower + `SHAKE256`; **20.9 ms** 1-core verify, `148.8 KB` proof, `2.71 s` 16-thread prove (measured in crate benchmarks) | Build two-path membership + non-revocation + epoch-slot circuit (`P3`) |
| **Typed envelopes & H2H E2E** | **`message-protocol-v1`** (`docs/specs/message-protocol-v1.md`, `proto/postfiat/message/v1/message.proto`) | **Spec + Protobufs on `main`** (`3e2d2cb02` open branch) | Raw-byte `ML-DSA-65` `Envelope` today, blinded `SEALED` tags, CIDv1 up to 16 MiB, `X402Payment*` refs | Upgrade envelope to `ML-DSA-87` + `HybridKEM`, enforce `verb_id` bitmaps, mutual chains, H2H postage + burn (`P1a`/`P5`) |
| **Identities, DIDs & issuers** | **Hive Identity & `did:pftl`** (`crates/types/src/{identity_types,credential_did_types}.rs`) | **Open branch** (`636e0ee29`, NOT on `main`) | `Human`/`Agent`/`Service` roles, `agent_controller`, `CredentialIssuerV1` + `compromise_cutoff_height` | Merge branch; add `pfnet_policy_hash`, role-separated KEM keys, `revocation_accumulator_root`, `AdjudicatorRegistryV1` (`P1a`–`P3`) |
| **Edge admission & sessions** | **`wallet-proxy`** (`wallet-proxy/{native-session,server,rpc-routing}.js`) | **On `main`** | `ML-DSA-65` session open → stateless HMAC `pfns1` (15 m TTL), quotas, allow/denylist | Build Rust `pfnet-edge-gate` and separate `pfnet-dark-gate` (`P1a`) |
| **Lock-free light headers** | **`CompactVoteSet`** (`crates/types/src/compact_vote.rs`), **`rpc_read_summary.v1`** (`crates/node/src/rpc_read_summary.rs`), **`block_clock`** (`crates/types/src/block_clock_types.rs`) | **On `main`** (codec landed, streaming not wired) | `54 B` header + `4,632 B`/vote `ML-DSA-87` (`51,006 B` at 11-of-16; `111,222 B` at 24-of-35); zero-`redb` commit summary (`<4 MiB`) | Wire live streaming + keyed state proofs (`P4`) |
| **Isolated signer** | **`validator-signer`** (`crates/node/src/validator_signer.rs`, `validator_signer_guard.rs`) | **On `main`** | Isolated Unix-socket signer with anti-equivocation guards | Generalize protocol for off-host `pft-tap-device` (`P5`) |

### 6.2 End-to-End Latency Projections (40 ms WAN RTT, `ML-DSA-87`, 1,400 B TCP MSS)

All `PFNET/1` handshake and `ML-DSA-87` latencies below are pre-freeze projections validated empirically in Milestone `P0`. TCP slow-start flights assume `iwnd = 10` (~14 KB), Flight 2 = 20 pkts (30 cum ≈ 42 KB), Flight 3 = 40 pkts (70 cum ≈ 98 KB), Flight 4 = 80 pkts (150 cum ≈ 210 KB).

| Operation | Component Breakdown (`PFNET-Dark` `pflink/2`, Mutual `HybridKEM`) | Projected Range |
|---|---|---|
| **Cold `Bonded-Agent` open (warm bond, 5-of-7, ~43 KB)** | SPA + 2–5 ms + TCP SYN (45 ms) + `Msg 1/2` (41 ms) + pipelined `InitConf` + `SESSION_OPEN`/`RESP` (~31 pkts = 3 flights ≈ 120 ms + ~4 ms verify) | **~200–225 ms** (projected) |
| **Cold `Bonded-Agent` open (warm bond, 11-of-16, ~71 KB)** | SPA + TCP SYN (45 ms) + `Msg 1/2` (41 ms) + pipelined `InitConf` + `SESSION_OPEN`/`RESP` (~51 pkts = 3 flights ≈ 120 ms + ~7 ms verify) | **~205–230 ms** (projected) |
| **Cold `Bonded-Agent` open (warm bond, 24-of-35, ~131 KB)** | SPA + TCP SYN (45 ms) + `Msg 1/2` (41 ms) + pipelined `InitConf` + `SESSION_OPEN`/`RESP` (~94 pkts = 4 flights ≈ 160 ms + ~14 ms verify) | **~250–280 ms** (projected) |
| **Cold `Bonded-Agent` open (fresh 1-RTT FastPay lock)** | Live WAN FastPay cert (`273 ms` measured at 5-of-6 `ML-DSA-65`; `564 ms` receipt quorum; unmeasured on `ML-DSA-87`) + handshake (~215 ms) | **~480–510 ms** cert-mode / **~770–810 ms** receipt-quorum (projected) |
| **Cold `Human-Verified` open (pre-computed proof, ~164–189 KB)** | `PFNET-Edge` HTTP/3 TLS/QUIC (41 ms) + `POST /session` (4–5 flights = 160–200 ms) + Binius verify (`<=30 ms` target) | **~230–280 ms** (target; background pre-compute) |
| **Cold `Human-Verified` open (brand-new service, no pre-compute)** | Native desktop Binius prove (`<3 s` target) + handshake (~250 ms) | **~3.3 s** (target, amortized over 15 m) |
| **Resumed `pfns2` reconnect (within 15 m TTL)** | `PFNET-Edge` TLS resumption + `POST /resume` (`~45 ms`); `PFNET-Dark` SPA+TCP + `pflink/2` + post-handshake 1-RTT `SESSION_RESUME` (`~125 ms`) | **~45–130 ms** (projected) |
| **Warm data-plane frame (`pfns2` active, 30 B framing)** | Single-AEAD `ChaCha20-Poly1305` + Protobuf3 (<0.2 ms) + 1 RTT (40 ms) | **~40 ms** (+0.2 ms crypto) |
| **Warm signed mutation (`N=1`, `ML-DSA-87` mutual chain)** | Warm frame (40 ms) + client/server `ML-DSA-87` sign+verify (~3 ms projected) | **~43 ms** (+ tap time if `HUMAN_TAP`) |
| **Paid request (`x402 v2` FastPay)** | Live 6-validator WAN (`ML-DSA-65`, Nov 2026 devnet release in `docs/specs/fast-lanes-v1.md`) | **322 ms p50 / 350 ms p95** (measured) |

### 6.3 Edge Gate, Signing & Rekey CPU Budgets, and FastPay Capacity

All capacity figures state theoretical CPU ceilings and a 50% operational target (projected arithmetic for `ML-DSA-87` until measured in Milestone `P0`/`P1a`):

1. **Edge Node (4 vCPU, 8 GB RAM — 2 cores reserved for warm traffic, 2 cores for admission/rekey):**
   - *Warm unsigned data plane (2 reserved warm cores):* Single-AEAD `ChaCha20-Poly1305` (>1 GB/s/core) sustains >50k RPS ceiling / >25k RPS operational (1 Gbps NIC-bound).
   - *Warm mutually signed mutations (`N = 1`, `ML-DSA-87` verify ~0.5 ms + gate sign ~1.5 ms ≈ ~2 ms CPU/turn):* Sustains **~1,000 turns/s ceiling / ~500 turns/s operational** on the 2 reserved warm cores (up to **~2,000 turns/s ceiling / ~1,000 operational** when all 4 cores run warm mutations during quiet admission windows). With `N_uncommitted = 32` checkpoints for low-value reads, CPU capacity rises to ~16k–32k/s, capped by the 1 Gbps NIC at **~25k RPS**.
   - *Mandatory 120 s active-session full re-handshake CPU budget:* Each gate-side mutual static-KEM re-handshake (`1× ML-KEM-1024 decap + 2× ML-KEM-1024 encap + 5× X25519 + HKDF-SHA3-384`) costs `~0.35 ms` CPU (projected). On a single `pfnet-dark-gate` node holding `50k` continuously active TCP sockets (`~417 rekeys/s`), rekeying uses `~0.15 vCPU` (`~7.5%` of the 2 admission/rekey cores); even across `250k` continuously active sessions (`~2,100 rekeys/s`), rekeying totals `~0.74 vCPU`. Idle sessions never rekey and close at `180 s`, freeing kernel TCP memory at the cost of a ~125 ms `SESSION_RESUME` when traffic resumes.
   - *Cold bonded handshakes (2 Priority-2 admission cores, `ML-DSA-87` ~0.5 ms/verify projected):* At 11-of-16 (14 verifies ≈ ~7 ms CPU) = **~285/s ceiling / ~140/s operational** (~125k 15-minute `Pfns2Token` sessions per node). At 24-of-35 (27 verifies ≈ ~13.5 ms CPU) = **~148/s ceiling / ~74/s operational**. At 5-of-7 (8 verifies ≈ ~4 ms CPU) = **~500/s ceiling / ~250/s operational**.
   - *Cold `Human-Verified` handshakes (`pfnet-edge-gate` seccomp sandbox, 1 core = `25%`):* One core running Binius (`<=30 ms` target) admits ~33/s ceiling / ~16/s operational (~14k concurrent human sessions at 15-minute renewal) without starving warm traffic.
   - *Memory (`pfnet-dark-gate` single node vs. cluster cache):* Userspace tables—light headers + `rpc_read_summary.v1` (<4 MiB), RCU `device_handle` table (`640 KB`), 60 s knock-nonce ring (`<=2.5 MiB`), 30 s `biscuit_nonce` seen-set (`<=2 MiB`), `<=64 MiB` `SESSION_OPEN` reassembly cap, and `50k–100k` active sessions (`~12 MiB`)—fit under `<90 MiB` userspace RAM. Kernel TCP socket buffers (`~8–16 KB`/socket) consume `~0.8–1.6 GB` at `50k–100k` live dark TCP sockets per 8 GB node; `1M` active `Pfns2Token` / nullifier entries (`~128 MiB`) represent cluster-wide edge state rather than single-node TCP socket count.

2. **FastPay Committee Throughput, Light Headers, and Pruning:**
   - *Zero L1 block bloat for honest intra-epoch bonds:* Historical ledger growth on `main` (47.3 MB at block 2,259, 87.8% confirmed fences in `docs/specs/fast-lanes-v1.md`) came from on-chain `FastPayVersionFenceV1` records. Intra-epoch `ServiceBondV1` lock and honest attested-release cycles execute off-chain (`0 L1 bytes`); epoch-crossing bonds amortize into one `ActiveBondRoot`.
   - *Permanent spent-version guards vs. active lock pruning:* Validators hold active lock metadata (~128 B/lock in RAM; 10M active bonds ≈ 1.28 GB) and reclaim active lock RAM once released or decided, while retaining compact permanent spent-version guards so expired or released versions can never be replayed (`docs/specs/fast-lanes-v1.md` §5.3 & §7).
   - *Committee CPU throughput (`ML-DSA-87` projected):* Scaling `ML-DSA-65` measurements (~10.4 ms per lock+release cycle at 16 validators; ~19.4 ms at 35) by ~1.35× for `ML-DSA-87` gives ~14 ms at 11-of-16 and ~26 ms at 24-of-35. On 16-vCPU validators: **~1,140 cycles/s ceiling / ~570/s operational** at 11-of-16 (~510k concurrent 15-minute ad-hoc locks, or ~49M 24-hour bilateral channels/day per committee; ~305/s operational at 24-of-35), scaling linearly across per-domain committees.
   - *Wired `CompactVoteSet` light headers (`ML-DSA-87` at 3 s blocks):* **`51,006 B`** at 11-of-16 (**`136 Kbps`**) and **`111,222 B`** at 24-of-35 (**`297 Kbps`**).

---

## 7. Engineering Roadmap, Formal Verification Gates, and Residual Risks

### 7.1 Engineering Milestones (`P0` Prototype through `P5`)

All implementation milestones follow merging the open prerequisite branches (`pflink/1`, `did:pftl`, `message-protocol-v1` hardening). Machine-checked computational proofs of a multi-stage hybrid-KEM handshake are a research-grade critical-path track and run alongside private testnet engineering before public production rollout.

**Mandatory `pflink/2` formal AKE game and proof obligations (`P0` symbolic freeze gate & `P1a` computational pilot gate):**
Both the symbolic ProVerif model (`formal/pflink2/`, Milestone `P0`) and the machine-checked computational proof (CryptoVerif or EasyCrypt, Milestone `P1a`) isolate `pflink/2` in a standalone `<3,000 LoC` crate; a companion Rust reference generator cross-checked against those formal specifications emits the golden test vectors. Proofs target a pinned multi-stage AKE corruption game with separate corruption oracles for `DK_device_node`, `K_biscuit`, static `#pfnet-dark-kem` keys, optional `PSK_peer`, and ephemeral KEM randomness:
1. IND-CCA security of `HybridKEM` (`ML-KEM-1024 + X25519`, constant-time implicit rejection on both components, FIPS 203 modulus validation), parameterized over arbitrary IND-CCA static/ephemeral KEM pairs so `PFNET/1-T5` (Classic McEliece 6688128) reuses the exact theorem;
2. Soundness of `HKDF-SHA3-384` `SymmetricState` under an explicit Dual-PRF assumption on `HMAC-SHA3-384` (`MixKey`, pre-message static key `MixHash`, `KnockPacket` prologue binding, post-KEM `MixKeyAndHash(PSK_peer)`, stateless `biscuit` integrity and `MixHash(biscuit)` / `msg2_btag` binding, and `msg1_auth_tag` verification before Msg 2 encapsulations);
3. Multi-stage key independence across `(K_app_c2s, K_app_s2c, SessionBindingSecret)`, mutual KCI resistance, active ephemeral-key PCS across the 120 s full re-handshake (with zero prior-secret chaining), and proof that leaking `DK_device_node` never breaks `pflink/2` confidentiality or client authentication;
4. Directional nonce non-reuse across `Split()`, immediate zeroization and socket close at `180 s`, fail-closed rejection of duplicate `InitConf`/`REKEY_CONF`, and immediate abort on TCP AEAD errors.

**Quantitative benchmark pass/fail criteria (Milestone `P0` prototype & `P1a` release gate):**
Benchmark head-to-head against PQ-WireGuard, Rosenpass plus WireGuard, and QUIC/TLS 1.3 on 4-vCPU x86_64 edge nodes over emulated 40 ms WAN RTT (0% and 1% packet loss; 1,280 B and 1,500 B MTU) with real `ML-DSA-87` `ServiceBondV1` payloads (`42.8` / `70.6` / `130.8 KB`) and 120 s active-session rekey churn (10k–250k concurrent sessions). Pass criteria: `<0.5 ms` warm unsigned crypto overhead, `>=1,000` mutually signed mutations/s operational on 4 vCPU, `<=250 ms` p50 cold bonded open at 11-of-16 (`<=375 ms` p95 at 1% loss), zero warm-stream RPS degradation >5% and zero active-session 120 s rekey drops under a saturated Priority-2 admission queue, and 24 h `postfiat-fuzz` zero-crash. If `P0` benchmarks or ProVerif fail, OR if the `P1a` computational proof stalls past its release gate, `pfnet-dark-gate` MUST revert its handshake core to PQ-WireGuard's proven generic KEM structure rather than launching an unproven handshake.

| Milestone | Est. Effort & Staffing | Core Deliverable | Acceptance Gate |
|---|---|---|---|
| **P0 (Pre-Freeze): Prototype, Symbolic Proof & Schemas** | 8–12 wks (2 protocol engs + 1 formal-methods eng) | Build `<1,000 LoC` `pflink/2` + `ML-DSA-87` wire prototype; freeze secondary wire schemas (`ServiceBondV1` 231 B header, `DelegationCredentialV1`, `PFNetServicePolicyV1`, `BondRelease`, x402 stamp, error frames); complete symbolic ProVerif model (`formal/pflink2/`). | Pass head-to-head WAN and rekey-churn benchmarks against PQ-WireGuard, Rosenpass+WireGuard, and QUIC/TLS 1.3 and pass ProVerif verification before freezing wire formats. |
| **P1a (MVP): Separate Gateways (`Edge` + `Dark`)** | 16–24 wks eng + parallel external computational-proof track (3 systems/crypto engs + formal verification partner) | Merge `pflink/1` and `did:pftl`; ship separate `pfnet-edge-gate` (`HybridKEM`-wrapped Native + Web modes, 60 s `ct_hkem` replay cache, per-request `X-PFNET-Mac`, `POST /resume`, `Pfns2Token`) and `pfnet-dark-gate` (128 B masked knock, 60 s nonce ring, `<3,000 LoC` audited `pflink/2`, priority rekey workqueue, 120 s single-flight rekey, clean 180 s socket close, 6 B aligned `StreamRecord`, mutual `SESSION_CLOSE`, netns isolation, `zeroize`). | Machine-checked CryptoVerif/EasyCrypt proofs (items 1–4 above) + reference golden test vectors + `P1a` benchmark pass + zero TLS/HTTP/3 symbols in `pfnet-dark-gate` binary + 24 h fuzz zero-crash before public pilot. |
| **P1b: Sovereign `PFNET/1-T5` Profile** | 4–6 wks (1–2 crypto engs) | Add `ver = 0x05` Classic McEliece 6688128 static KEM diversity + `SLH-DSA-SHA2-256s` domain roots + `PROTOCOL_ROOT_T5` / `PROTOCOL_ROOT_T5_REKEY` for provisioned institutional dark gateways. | Parameterized AKE proof instantiation for `ver = 0x05` + WAN benchmark pass. |
| **P2a (MVP): `ServiceBondV1` & Deterministic Slashing** | 8–12 wks (2 L1/Lean engs) | Exclusive native PFT bonds, compact binary `ServiceBondV1` certs (`30,664` / `58,456` / `118,672 B`), `SponsoredBondV1`, `T_claim` / `CleanRelease`, permanent spent-version guard coordination, `ActiveBondRoot` epoch handoff, and deterministic slashing only (equivocation, delegation violation, 24 h unpaid-x402 cure). | Lean 4 proof (extending `formal/lean/fastpay-v3/`'s 109 theorems) of lock/release/slash exclusivity, non-over-pledging, and permanent version-guard preservation. |
| **P2b (Post-MVP): Adjudication & `pfUSDC`** | 12–16 wks (2 L1 engs + security review) | Companion adjudication spec, `SHA3-384` commit-reveal beacon, institutional adjudicator syndicate staking, `CLASS1_SEC` embargoed tier, Round 2 escalation, and issued-asset `pfUSDC` FastPay bond rules. | Exact fund-conservation fuzz suite; multi-revealer abort-bias simulation. |
| **P3: Two-Path Binius Circuit** | 12–16 wks (2 ZK/cryptography engs) | PQ Binius circuit proving `issuance_root` membership, `revocation_accumulator_root` non-membership, `compromise_cutoff_height`, slot $0 \le s < K_{\max}$, and `sn_domain`. | `<30 ms` 1-core verify, `<180 KB` proof, `<3 s` native desktop prove, `<5 s` WASM SIMD prove; independent soundness audit. |
| **P4: Wired `CompactVoteSet` Light Headers** | 6–8 wks (2 L1/networking engs) | Stream verified `ML-DSA-87` `CompactVoteSet` headers (`51,006 B` at 11-of-16; `111,222 B` at 24-of-35) + keyed state proofs (`did:pftl`, issuers, revocations) every 3 s, removing full-node RPC reliance. | 35-validator WAN edge sync `<500 ms` post-commit. |
| **P5: `pft-tap-device` & `H2H` Closed Relays** | 12–16 wks (2 mobile/hardware + 1 protocol eng) | Off-host trusted-display smartphone/hardware signer (`>=1.5 s` hold, `tap_budget`) plus `H2H` mailbox relays ($0.005 postage, $0.05 burn-on-spam bonds, QUIC mobile / `PFNET-Dark` stationary upgrade). | Simulated host-compromise red-team fails to forge taps, spoof displayed fields, or exceed $M_{\text{iss}} \cdot K_{\max}$ concurrency. |

### 7.2 Explicit Residual Risks

1. **Silent Zero-Day Exploitation Inside Valid Verbs:** When $p_{\text{slash}} \approx 0$, collateral bonds provide neither deterrence nor restitution; defense rests on `pfnet-dark-gate` isolation, narrow verb scoping, and timely patching.
2. **Unmeasured `ML-DSA-87` FastPay & Two-Path Binius Performance:** Neither `ML-DSA-87` FastPay certificates (`58,456` / `118,672 B`) nor two-path Binius proving in browser WASM/mobile ARM have been measured on hardware yet; all latency and capacity tables remain projections until Milestones `P0` and `P3` benchmark them.
3. **Per-Node Knock-Key Operational Security:** Compromise of one gateway's knock RAM exposes `DK_device_node` for devices authorized on that single gateway until `policy_epoch` rotates, though independent per-node keys contain blast radius to one node and decoupling `DK_device_node` from `pflink/2` preserves session confidentiality and mutual static-KEM authentication.
4. **TCP-443 Prefix Mode, Pooled CGNAT, and Day-1 Browser WebPKI:** Enabling TCP-443 Prefix Mode forfeits T1 port invisibility because the kernel completes SYN-ACK before reading the knock; UDP knocks break under pooled carrier-grade NAT that changes IP between UDP and TCP; and unmodified browsers in Web Mode retain first-load X.509 CA trust and Category-3 TLS (`X25519MLKEM768`).
5. **Volumetric L3/L4 Link Saturation:** XDP/`AF_XDP` drops defend edge CPU and memory, not multi-100-Gbps bandwidth floods, which require upstream scrubbing.
6. **Sovereign Espionage and Compromised-Host Plaintext:** Financial bonds do not deter capital-insensitive state actors, and `pft-tap-device` cannot stop host malware from reading plaintext already legitimately rendered on that host.
7. **Adjudicator Liquidity, Beacon Collusion, and Issuer Oligopoly:** High-value institutional bonds (`>$100k`) require bonded corporate adjudicator syndicates rather than retail jurors; `k` colluding final beacon revealers hold up to $2^k - 1$ selective-abort trials; silent panel bribery is not cryptographically detectable; and concentration among credential issuers remains a governance risk.
8. **Validator-Set Concentration, Capital Fragmentation, and Legal Enforceability:** Anchoring roots in a 7-to-35 validator set concentrates trust until the set scales; exclusive per-service bonds fragment client capital; frivolous disputes can lock working capital for 48–120 h even when rejected; post-pay x402 users carry a 24-hour cure-window liveness burden; consumer key recovery remains a UX tradeoff; and the legal enforceability of private on-chain slashing varies by jurisdiction.
