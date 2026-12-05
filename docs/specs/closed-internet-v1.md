# The Closed Internet: a New Paradigm for Human Connectivity powered by Post Fiat

**Document type:** Technical Protocol Specification (`PFNET/1`)  
**Target stack:** Post Fiat Layer 1 (`postfiatl1v2`), FastPay v3, Peel-Binius-Shielded ZK, `message-protocol-v1`, and `pfnet-gate`.  
**Conventions:** The key words MUST, MUST NOT, SHOULD, and MAY are normative protocol requirements.

> **Engineering status and MVP scope:** This specification distinguishes **shipped primitives** on `postfiatl1v2` `main` (commit `331e789ad`), **open-branch implementations** (`pflink/1`, native DIDs/issuers, message-protocol hardening), and **five unbuilt subsystems**: (1) `pfnet-gate` (`PFNET-Edge` and `PFNET-Dark`), (2) `ServiceBondV1` / `SponsoredBondV1` slashing and M-of-N adjudication, (3) a two-path Binius credential circuit, (4) live `CompactVoteSet` light-header streaming, and (5) an out-of-band trusted-display signer (`pft-tap-device`). **Milestones P1 + P2a form a narrow Minimum Viable Deployment (MVP)** once the open `pflink/1` and `did:pftl` branches merge: P1 + P2a ship `PFNET-Edge`/`PFNET-Dark`, ML-DSA-65 authentication, `ServiceBondV1`/`SponsoredBondV1`, and **deterministic slashing only** (with `pfnet-gate` polling `rpc_read_summary.v1` from the operator's own full node until P4 enables trustless light headers). Subjective M-of-N adjudication (`P2b`), two-path Binius credentials (`P3`, primary T2 defense), trustless light headers (`P4`), and off-host tap hardware (`P5`, primary T3 defense) land sequentially after MVP. Figures are tagged `(measured)` for live `postfiatl1v2` benchmarks, `(target)` or `(projected)` for unbuilt budgets, and `(brief-reported)` for external estimates drawn from the companion threat brief (*Deleting the Open Internet*, Dec 2026).

---

## 1. Purpose, Threat Model, and Defense Boundaries

The open internet defaults to universal reachability: any host can deliver unsolicited packets to any listening socket at near-zero marginal cost. Under automated vulnerability discovery, bot-saturated web traffic, and cheap identity-rental markets, default reachability exposes both high-value services and ordinary human communication to asymmetric automated attack.

Putting a blockchain in the per-packet path would break latency and throughput, while authentication alone fails whenever an attacker compromises a legitimate host or rents a verified account. `PFNET/1` instead specifies a post-quantum **overlay connectivity protocol** in which Post Fiat Layer 1 never routes packets, inspects payloads, or stores biometrics. The L1 anchors four 48-byte SHA3-384 roots—active validator set, accepted credential issuers, revocation accumulators, and block clock—verified off-chain at line rate by edge gateways.

### 1.1 Structural Threat Drivers

The protocol design addresses four structural cost asymmetries summarized in the companion threat brief (*Deleting the Open Internet*, Dec 2026). External operational figures from that brief are noted as context; `PFNET/1`'s mechanisms rest on the structural asymmetries rather than any single point estimate.

1. **Discovery outpaces patching:** Automated vulnerability discovery scales with compute while patching remains human-bound (the brief cites negative mean time-to-exploit in Mandiant *M-Trends 2026*, over 10,000 high/critical findings in one month with single-digit patch rates in Anthropic *Project Glasswing*, and ~$150/task autonomous discovery in DARPA *AIxCC*, brief-reported).
2. **Valid credentials do not contain hijacked hosts:** Autonomous intrusion campaigns already operate inside legitimate accounts and Model Context Protocol (MCP) tool chains (Anthropic *GTG-1002*, brief-reported), and prior credential compromise is a leading ransomware vector (Mandiant, 30%, brief-reported).
3. **Unbonded identity collapses into rental markets:** Roughly half of web traffic is automated (Thales/Imperva *2026 Bad Bot Report*, brief-reported). Without capital at risk, verified proof-of-personhood accounts trade on escrow markets for $0.50–$30 (*The Block* 2023; ZachXBT/*The Crypto Times* Apr 2026, brief-reported), and unbonded agent reputation flips for fractions of a cent (arXiv 2606.26028, brief-reported).
4. **Closure is emerging through centralized chokepoints:** National mobile whitelists, default CDN crawler blocks (Cloudflare, brief-reported), state identity chains, and mandatory regional wallets (EU Regulation 2024/1183) show that default-deny networking is arriving regardless—either controlled by states and CDNs, or anchored on a neutral protocol.

### 1.2 Three-Layer Defense Split and Residual Limits

`PFNET/1` does not claim that any single primitive solves every threat. It matches three distinct mechanisms to three failure modes and states what each cannot stop:

| Threat Class | Primary `PFNET/1` Defense | Secondary / Economic Layer | Explicit Residual Limit |
|---|---|---|---|
| **T1 — Indiscriminate Scanner & Pre-Auth Parser Exploit** | Provisioned endpoints (`PFNET-Dark`) drop invalid UDP knocks silently (`0 B`) before TCP/TLS parsing. Public endpoints (`PFNET-Edge`) enforce typed Protobuf3 schemas at `pfnet-gate`. | Optional $0.005 x402 stamp prices pre-auth proof floods. | Public `PFNET-Edge` hosts remain discoverable. Multi-100-Gbps L3/L4 link saturation still requires upstream anycast/BGP scrubbing. |
| **T2 — Rented-Identity Botnet / Sybil Abuse** | Binius epoch-slot nullifiers cap each human credential to $K_{\max}$ (default 4) concurrent sessions per service per 15-minute epoch, blocking 1-to-N cloning. | High-value endpoints require exclusive refundable collateral (`ServiceBondV1`) priced above credential rental cost. | A user enrolled across $M$ accepted issuers can open up to $M \cdot K_{\max}$ slots (up to $2 M K_{\max}$ during a 60 s epoch-boundary skew). Zero-bond endpoints remain exposed to $K_{\max}$ bots per rented credential. |
| **T3 — Compromised Host / Hijacked Session (GTG-1002)** | Privileged verbs (`REQUIRE_HUMAN_TAP`) require an inline ML-DSA-65 signature from `pft-tap-device`, an off-host trusted-display device with rate-limited confirmation. | Signed mutual transcripts support forensics and delegation revocation. | Cannot stop host malware from reading plaintext legitimately decrypted and displayed on the compromised host. |
| **T4 — Schema-Valid Zero-Day Exploit** | Attack-surface reduction (`PFNET-Dark` isolation, narrow `verb_id` bitmaps, least-privilege `DelegationCredentialV1`). | Signed mutual transcripts enable post-incident slashing only when the fault is detected within `T_claim` and meets the evidentiary standard (Section 4.3). | Economic bonds do not deter silent zero-day exploitation when detection probability $p_{\text{slash}} \approx 0$ (Section 4.4). |
| **T5 — Quantum Interception & Sovereign Adversaries** | Ephemeral hybrid KEMs, pure PQ ML-DSA-65 authentication, and hash-based Binius proofs. | Economic bonds deter low-margin automated abuse only. | Sovereign actors willing to forfeit $100k+ for high-value espionage are not deterred by financial bonds; they require closed isolation domains and data minimization. |

---

## 2. System Architecture and Cryptographic Policy

`PFNET/1` operates over standard IP/UDP/TCP networks and serves three traffic classes—Human-to-Service (`H2S`), Human-to-Human (`H2H`), and Agent-to-Service (`A2S`)—through one edge admission gateway (`pfnet-gate`).

```text
+---------------------------------------------------------------------------------+
| LAYER 3: APPLICATION & HUMAN CONNECTIVITY                                       |
|   H2S (APIs, Web, SaaS)  |  H2H (Sealed Mailboxes, Human Spaces)  |  A2S (MCP)  |
|   Canonical Protobuf3 Envelopes  |  Mutual Hash-Chained Transcripts             |
+---------------------------------------------------------------------------------+
| LAYER 2: EDGE ADMISSION & TRANSPORT (pfnet-gate, off-chain at line rate)        |
|   PFNET-Edge (HTTP/3 + PQ-TLS 1.3: Native/Ext Exporter Mode or Web Mode)        |
|   PFNET-Dark (XDP/AF_XDP Rotating-Handle SPA Knock + pflink/2 over TCP)         |
|   Lanes: 0x01 Human-Verified | 0x02 Bonded-Agent | 0x03 Bonded-Anonymous        |
|   Off-Host Consent: pft-tap-device (Trusted Display, strictly separate device)  |
+---------------------------------------------------------------------------------+
| LAYER 1: POST FIAT L1 TRUST & ACCOUNTABILITY PLANE (never in packet path)       |
|   4 x 48-byte SHA3-384 Roots via CompactVoteSet light headers every 3 s:        |
|   [validator_registry_root | issuer_roots | revocation_roots | block_clock]     |
|   FastPay v3 Off-Chain Collateral Locks (0 L1 B honest) + Commit-Reveal Beacon  |
+---------------------------------------------------------------------------------+
```

### 2.1 Relationship to Existing Standards

| Standard / Pattern | What It Solves | What Remains Missing | `PFNET/1` Integration |
|---|---|---|---|
| **PQ-Hybrid TLS 1.3 / QUIC (`X25519MLKEM768`)** | Browser transport, segmentation, congestion control, PQ confidentiality. | Centralized X.509 CA trust; open ports; no collateralized accountability. | Reused as transport in `PFNET-Edge`. Native/extension clients bind ML-DSA-65 auth to the TLS exporter; unmodified browsers use Web-mode channel binding (Section 3.1). |
| **Privacy Pass (RFC 9576–9578) & IETF Web Bot Auth (`draft-ietf-webbotauth-httpsig-protocol` over RFC 9421)** | Unlinkable client tokens; HTTP Message Signatures for automated traffic. | Classical cryptography; issuer centralization; no slashable bonds or anti-cloning cap. | `pfnet-gate` can verify RFC 9421 key directories alongside PQ Binius epoch-slot proofs and FastPay collateral. |
| **mTLS / SDP / WireGuard / SCION (SSFN)** | Default-deny dark endpoints and sector isolation domains. | Vendor/enterprise silos; classical PKI; no neutral cross-organization slashing. | `PFNET-Dark` applies the SPA dark-endpoint pattern anchored to neutral L1 DIDs (`did:pftl`), `pflink/2`, and FastPay bonds. |

### 2.2 Post-Quantum Cryptographic Policy

- **Hybrid confidentiality:** Transport handshakes use `X25519MLKEM768` (`PFNET-Edge`) and `ML-KEM-1024 + X25519` (`PFNET-Dark`); end-to-end messaging uses X-Wing. Confidentiality holds if either lattice or elliptic-curve hardness holds.
- **Strictly post-quantum authentication, randomness, and ZK:** Protocol authentication, FastPay certificates, consensus light headers, delegations, and dispute rulings MUST use ML-DSA-65 (with scheme agility for ML-DSA-87 and SLH-DSA-256s). Hashing and KDFs use SHA3-384 / SHAKE256, epoch sortition uses hash-based commit-reveal randomness (Section 4.3.1), and privacy credentials use hash-based Binius proofs.
- **Classical quarantine:** Elliptic-curve ZK systems (Pasta/Halo2, BN254 Groth16 wrappers), classical ECDSA/Ed25519 bridge adapters, and X.509 CA roots (outside unmodified browser bootstrap) are excluded from `PFNET/1`'s trust core.

---

## 3. Transport Profiles, Wire Formats, and Error Codes

`PFNET/1` defines two transport profiles sharing one ticket format, one envelope schema, and one error table. Both profiles delegate segmentation, retransmission, and congestion control to QUIC or TCP.

### 3.1 Profile A — `PFNET-Edge` (Public APIs, Browsers, and Unknown Senders)

`PFNET-Edge` runs over HTTP/3 (RFC 9114 over QUIC RFC 9000/9001) with PQ-hybrid TLS 1.3 (`X25519MLKEM768`). Because standard browsers do not expose RFC 8446 §7.5 TLS exporters to JavaScript/WASM and always enforce X.509 validation before executing web code, `PFNET-Edge` defines two explicit client modes:

1. **Native / Agent / Extension Mode (Zero X.509 CA Trust):** Used by native applications, CLI/SDK agents, MCP clients, and browser users running the `PFNET` browser extension or local `pfnet-proxy` daemon.
   - The client establishes TLS 1.3 (ignoring X.509 CA chains), calls `GET /pfnet/v1/challenge`, and derives the 48-byte RFC 8446 §7.5 exporter `E = TLS-Exporter("EXPORTER-PFNET-V1", "", 48)`.
   - `pfnet-gate` returns `PFNetChallengeV1`:
     ```text
     PFNetChallengeV1 {
         protocol_version: u8,         // 1
         server_nonce:     [u8; 16],
         service_did:      DidPftl,
         policy_hash:      [u8; 48],
         server_sig:       [u8; 3309], // ML-DSA-65 over ("pfnet.chal.v1" || E || service_did || policy_hash || server_nonce)
     }
     ```
   - The client verifies `server_sig` against `service_did` (resolved from its cached L1 light header once P4 lands, or from pinned `did:pftl` / full-node RPC quorum during P1+P2a MVP, defeating a compromised or quantum-forged X.509 CA) and sends `POST /pfnet/v1/session` containing `SessionOpenReqV1`:
     ```text
     SessionOpenReqV1 {
         lane:             u8,         // 0x01 | 0x02 | 0x03
         client_ephem_pk:  [u8; 1952], // ML-DSA-65 session key
         server_nonce:     [u8; 16],
         capability_ticket: Bytes,     // Binius proof (0x01) or FastPay bond cert + optional delegation (0x02/0x03)
         client_sig:       [u8; 3309], // ML-DSA-65 over ("pfnet.open.v1" || E || server_nonce || SHA3-384(capability_ticket))
     }
     ```
   - Upon verification, `pfnet-gate` returns a 15-minute HMAC-authenticated `pfns2` session token (`118 B`):
     ```text
     Pfns2Token (118 B):
       ver(1B) | session_id(16B) | lane(1B) | verb_bitmap(8B) |
       max_frame(4B) | exp_unix(8B) | client_pk_hash(32B) | hmac_sha3_384(48B)
     ```

2. **Unmodified Browser Web Mode (Day-1 Zero-Install Fallback):** Used by standard browsers without an extension or local proxy.
   - The browser connects over standard WebPKI HTTPS/HTTP/3 and loads a Subresource-Integrity-pinned WASM module (`pfnet-web.wasm`).
   - Because JS/WASM cannot read `E`, the WASM client fetches `GET /pfnet/v1/challenge` (which includes an ephemeral X-Wing encapsulation key `server_ephem_xwing_pk`), verifies `server_sig` over `("pfnet.web.v1" || Origin || service_did || policy_hash || server_nonce || server_ephem_xwing_pk)`, **encapsulates** to `server_ephem_xwing_pk` producing `(ct_xwing, ss_xwing)`, derives `K_web = HKDF-SHA3-384(ss_xwing, "pfnet.web.k.v1" || Origin || service_did || server_nonce)`, and sends `(ct_xwing, AEAD(K_web, SessionOpenReqV1))` with `client_sig` bound to `(Origin || service_did || server_nonce || SHA3-384(capability_ticket))`.
   - **Trust boundary:** Unmodified browsers retain a first-load WebPKI/origin-delivery trust assumption when fetching `pfnet-web.wasm`. Eliminating X.509 CA trust in browsers requires the `PFNET` extension, local `pfnet-proxy`, or a future browser TLS-exporter API.

### 3.2 Profile B — `PFNET-Dark` (Provisioned Domains and Accepted Contacts)

`PFNET-Dark` provides packet-level silence and removes TLS/X.509 parsers from the attack surface for provisioned infrastructure (validators, interbank/healthcare consortia, internal MCP servers) and accepted H2H contacts. Unknown senders MUST use `PFNET-Edge`; they cannot knock on `PFNET-Dark`.

#### 1. `domain_knock_key` Lifecycle and Non-Linkable Rotating Handles
- **Key hierarchy:** The domain operator holds a rotating `domain_master_secret` and derives hourly epoch keys `DK_epoch = HKDF-SHA3-384(domain_master_secret, "pfnet.knock.v1" || domain_id || epoch_hour)` and per-member keys `DK_member_epoch = HKDF-SHA3-384(DK_epoch, member_id)`. For accepted H2H contacts, the recipient issues a per-contact key `DK_contact` inside the encrypted acceptance reply.
- **Distribution and revocation:** `DK_member_epoch` is delivered encrypted to each authorized member's X-Wing key inside their `did:pftl` membership grant and refreshed over `pflink/2` 10 minutes before each hour boundary (gates accept `epoch_hour` and `epoch_hour - 1` across a 60 s skew window). Revoking a member deletes their entry from the gate's active handle table immediately and halts refreshes.
- **Per-minute rotating `knock_handle`:** To prevent cross-minute correlation by passive observers, clients MUST NOT transmit a static member identifier. Each client derives `knock_handle = Trunc128(HMAC-SHA3-384(DK_member_epoch, "pfnet.handle.v1" || epoch_min))`. The gate precomputes handles for `epoch_min` and `epoch_min - 1` in an O(1) RAM hash table (10,000 members × 2 minutes × 16 B = 320 KB). *(Knocks from the same member within the same minute share a handle; multi-tenant dark gateways hiding target service identity MAY likewise replace plaintext `service_id_hash` with `Trunc256(HMAC-SHA3-384(DK_member_epoch, "pfnet.svc.v1" || epoch_min))`.)*
- **128-Byte UDP Knock Format and XDP/`AF_XDP` Filter:**
  ```text
  KnockPacket (128 B UDP):
    ver(1B) | lane(1B) | knock_handle(16B) | service_id_hash(32B) |
    c_nonce(16B) | epoch_min(8B) | flags(1B) | pad(5B) | tag(48B)
  ```
  where `tag = HMAC-SHA3-384(DK_member_epoch, ver || lane || knock_handle || service_id_hash || src_ip_or_zero || epoch_min || c_nonce)`. Binding `src_ip` (`0.0.0.0` only when NAT-traversal `flags & 0x01` is permitted by policy) stops off-path replay.
- **Implementation split:** Rather than squeezing Keccak-f[1600] into the Linux eBPF verifier's 512-byte stack, a minimal **eBPF/XDP pre-filter** drops non-matching ports, non-128 B datagrams, and unknown `knock_handle` values at NIC wire speed (`0 B` reply) and steers matching candidates into a zero-copy **`AF_XDP` ring**. The `AF_XDP` worker verifies `HMAC-SHA3-384` (using `postfiatl1v2`'s Rust `sha3` crate) and checks `c_nonce` against a 120-second rotating ring/Bloom cache (128 KB fixed memory). Valid knocks install a 30-second per-source pinhole into the XDP allowlist map; invalid or replayed knocks receive `0 B`.

#### 2. Stage 2 — `pflink/2` over TCP Byte Stream
Inside the 30-second pinhole, client and gate run `pflink/2` (extending `postfiatl1v2`'s ProVerif-modeled `pflink/1`) over TCP with a single AEAD layer and explicit HKDF-SHA3-384 key schedule:

- **Msg 1 (Client → Gate, 1,616 B):** `c_ephem_mlkem1024_ek (1,568 B) | c_ephem_x25519_pk (32 B) | c_nonce (16 B)` — no client identity exposed.
- **Msg 2 (Gate → Client, ~4.94 KB):** `s_mlkem1024_ct (1,568 B) | s_ephem_x25519_pk (32 B) | AEAD(K_hs, server_mldsa65_sig [3,309 B] | params)` — both sides derive `K_hs = HKDF-SHA3-384(ss_mlkem1024 || ss_x25519, "pfnet.hs.v1" || SHA3-384(Msg1 || s_mlkem1024_ct || s_ephem_x25519_pk))`; server authenticates first and zeroizes ephemeral KEM state (per-session PQ forward secrecy).
- **Msg 3 (Client → Gate, under `K_hs`):** `AEAD(K_hs, SessionOpenReqV1)` (with `E` replaced by `th12 = SHA3-384(Msg1 || Msg2)`).
- **Msg 4 (Gate → Client, under `K_app`):** Both sides derive `K_app = HKDF-SHA3-384(K_hs, "pfnet.app.v1" || SHA3-384(Msg1 || Msg2 || Msg3))`; gate returns `AEAD(K_app, Pfns2Token | status)`.

### 3.3 Pre-Auth Isolation and Canonical Error Codes

On both profiles, untrusted Binius proof verification (capped at 180 KB) MUST execute inside a seccomp-sandboxed worker pool bounded to `<=25%` of edge cores with zero access to backend secrets or active session keys. Under Lane `0x01` flood, `pfnet-gate` enforces per-subnet (`/24` v4, `/48` v6) token buckets, reserves `>=75%` of cores for warm and bonded sessions, and MAY return `ERR_STAMP_REQUIRED` demanding a $0.005 x402 FastPay stamp (16-validator ML-DSA-65 quorum verified in ~4 ms, roughly 5–7× cheaper than Binius) before dispatching proofs to the sandbox.

| Code | Name | Condition & Required Client/Gate Action |
|---|---|---|
| `0x00` | `OK` | Session or frame accepted. |
| `0x01` | `ERR_SLOT_IN_USE` | Lane `0x01` nullifier `sn` active in current epoch; client steps `s' = (s + 1) mod K_max`. |
| `0x02` | `ERR_REVOKED_CREDENTIAL` | Credential absent from `issuance_root`, present in `revocation_accumulator_root`, or below `compromise_cutoff_height`. |
| `0x03` | `ERR_BOND_INSUFFICIENT` | `ServiceBondV1.amount_B < B_min`, wrong `service_did`, or insufficient `claim_until_height`. |
| `0x04` | `ERR_STAMP_REQUIRED` | Gate under pre-auth pressure; client attaches a $0.005 x402 FastPay admission stamp and retries. |
| `0x05` | `ERR_SANDBOX_BUSY` | Binius worker queue saturated; client backs off using `retry_after_ms`. |
| `0x06` | `ERR_VERB_FORBIDDEN` | `verb_id` not set in session `verb_bitmap` or `DelegationCredentialV1`; gate rejects pre-backend. |
| `0x07` | `ERR_SIG_REQUIRED` | Slashable verb missing required client ML-DSA-65 signature (`flags & 0x01`); gate MUST NOT forward. |
| `0x08` | `ERR_TAP_REQUIRED` | Privileged verb missing valid `pft-tap-device` signature (`flags & 0x02`) over canonical fields. |
| `0x09` | `ERR_TAP_RATE_LIMITED` | Client exceeded `PFNetServicePolicyV1.tap_budget` cadence; gate rejects until `block_clock` advances. |

*(Invalid `PFNET-Dark` knocks return no error code—the gate drops them silently with `0 B`.)*

---

## 4. Admission Lanes, Transcripts, Adjudication & Attack Walkthrough

### 4.1 Three Admission Lanes and Separation of Signer vs. Prover

Services commit `PFNetServicePolicyV1` (accepted lanes, issuer roots, asset-denominated bond schedule, verb schemas, `tap_budget`, and `ServiceTermsHash`) into their `did:pftl` document.

1. **Lane `0x01` — `Human-Verified`:** Each `CredentialIssuerV1` anchors an append-only `issuance_root` and a sorted/sparse SHAKE256 `revocation_accumulator_root` on L1. Clients MUST omit any `did:pftl` and generate a fresh ephemeral `client_ephem_pk`. For `service_did` in 15-minute epoch $e$ and slot $s \in \{0, \dots, K_{\max}-1\}$ (default $K_{\max} = 4$), the client proves in Binius: (i) membership in `issuance_root`, (ii) non-membership in `revocation_accumulator_root`, (iii) `issued_height >= compromise_cutoff_height` and `block_clock < expiry`, (iv) $0 \le s < K_{\max}$, and (v) nullifier `sn = SHAKE256("pfnet.human.v1" || sk_cred || service_did || e || s)` bound to `client_ephem_pk`. Multi-node edge clusters share 48-byte nullifiers in a consistent-hashed in-memory store (`SETNX`, TTL = 15 m + 60 s skew; 1M active sessions = 48 MB).
   - **Two strictly separated client components:**
     - `pft-tap-device` (Off-Host Trusted-Display Signer): A separate smartphone Secure Enclave/StrongBox app (over BLE/QR) or screen-equipped hardware key. It renders canonical Protobuf3 verb fields on its own display, enforces a `>=1.5 s` display-hold timer before confirmation activates, and signs `flags & 0x02` frames with a local monotonic counter. `pfnet-gate` enforces `PFNetServicePolicyV1.tap_budget` (default: at most 1 tap per 10 s and 20 per hour per `service_did`, checked against `block_clock`). Blind headless USB keys MUST NOT satisfy `REQUIRE_HUMAN_TAP`.
     - `pfnet-prover-helper` (Optional Local Desktop Prover Daemon): An optional host process used solely to accelerate multi-threaded native Binius proving. It is explicitly untrusted for root keys and holds only disposable witnesses and ephemeral session keys. If the host is compromised, `pfnet-prover-helper` is assumed compromised too, which is why privileged actions still require off-host `pft-tap-device`.
   - **Day-1 browser and mobile path:** Measured single-path PFSH03 native 16-thread proving takes 2.71 s; the unbuilt two-path circuit targets `<3 s` native desktop and `<5 s` WASM SIMD in Milestone P3. Until P3 meets that gate, browser and mobile clients connect on Day 1 over `PFNET-Edge` using Lane `0x02`/`0x03` (`SponsoredBondV1` / `ServiceBondV1`, ML-DSA-65 signed in WASM in ~2 ms with zero ZK proving) or delegate Lane `0x01` proving to `pfnet-prover-helper` on desktop.

2. **Lane `0x02` — `Bonded-Agent`:** `Agent` `did:pftl` + `DelegationCredentialV1` (`allowed_services`, `allowed_verbs`, `spend_cap`, `expiry_height`, `revocation_epoch`) + exclusive `ServiceBondV1` FastPay certificate ($B \ge B_{\min}$). Msg 3 size is ~46 KB at 16 validators (36.5 KB compact cert + ~4 KB delegation + 5.3 KB PK/sig) and ~89 KB at 35 validators (79.6 KB cert), verified locally in ~5.1 ms / ~9.7 ms with zero ZK proving.

3. **Lane `0x03` — `Bonded-Anonymous`:** Fresh ephemeral ML-DSA-65 key (zero DID, legal ID, or biometrics) + exclusive `ServiceBondV1` funded from a shielded Binius output + replay nullifier `sn_anon = SHAKE256("pfnet.anon.v1" || bond_lock_id || service_did || epoch)`.

### 4.2 Data-Plane Framing and Mutual Hash-Chained Transcripts

On `PFNET-Dark`, each stream record applies one `ChaCha20-Poly1305` pass (on `PFNET-Edge`, HTTP/3 over TLS 1.3 carries the same inner Protobuf3 envelope):

```text
StreamRecord := record_len (4B u32 LE) || AEAD_ChaCha20Poly1305(K_app, seq_nonce,
    verb_id     (4B u32 LE) ||
    flags       (1B: bit0=CLIENT_SIGNED, bit1=HUMAN_TAP, bit2=CHECKPOINT_SIGNED) ||
    payload_len (4B u32 LE) ||
    canonical_protobuf3_envelope (payload_len B) ||
    optional_mldsa65_sig (0B or 3,309B)
) || poly1305_tag (16B)
```

- **Exact `PFNET-Dark` framing overhead:** `4 + 4 + 1 + 4 + 16 = 29 bytes` unsigned; `3,338 bytes` signed.
- **Unforgeable mutual chain:** Symmetric AEAD frames are inadmissible as slashing evidence because `pfnet-gate` holds `K_app`. Every slashable or state-mutating verb in a bonded lane MUST carry a client ML-DSA-65 signature before `pfnet-gate` forwards it (`flags & 0x01`, +3,309 B / ~0.9 ms):
  - Client signs `H_req_i = SHA3-384(H_resp_{i-1} || seq_i || verb_id_i || req_envelope_i)`.
  - Gate signs `H_resp_i = SHA3-384(H_req_i || status_i || SHA3-384(resp_envelope_i))`.
  - Intermediate anchors let disputing parties reveal only disputed `(H_resp_{i-1}, req_i, resp_i)` slices while keeping unrelated turns redacted.
- **Optional uncommitted read window:** Low-value read APIs MAY allow up to `N_uncommitted` (e.g., 32) unsigned reads between signed checkpoints (~103 B amortized signature overhead; ~132 B total framing at `N = 32`), provided the service accepts that up to `N_uncommitted` trailing reads before disconnect are non-slashable and caps their value below the prepaid x402 fee.

### 4.3 `ServiceBondV1`, Committee-Rotation Persistence, and Normative Adjudication

#### Object Schema, State Machine, and Cross-Epoch Persistence
Every bond is exclusively encumbered to one `service_did` to prevent N× over-pledging:

```text
ServiceBondV1 {
    bond_id:             [u8; 48],           // SHA3-384(object_id || version || service_did)
    asset_id:            AssetId,            // pfUSDC / NAVCoin (USD-backed) or native PFT
    amount_B:            u128,
    client_ephem_pk:     [u8; 1952],         // fresh ML-DSA-65 pk (shielded-funded for unlinkability)
    sponsor_pk:          Option<[u8; 1952]>, // Some(...) for SponsoredBondV1
    service_did:         DidPftl,
    service_terms_hash:  [u8; 48],
    active_until_height: u64,
    claim_until_height:  u64,                // active_until + T_claim (0h / 7d / 30d)
}

DisputeClaimV1 {
    dispute_id:          [u8; 48],
    bond_id:             [u8; 48],
    fault_class:         u8,                 // 1=EXPLOIT | 2=EXTRACTION | 3=STATE_FRAUD | 4=PROHIBITED_USE
    counter_bond_Cs:     u128,               // alpha * amount_B (default alpha = 0.5)
    arbitration_fee_F:   u128,
    evidence_root:       [u8; 48],           // SHA3-384 of encrypted evidence bundle (0 plaintext on L1)
    build_image_hash:    [u8; 48],           // pinned backend build hash for juror reproduction
    filed_height:        u64,
}

States: Unlocked -> Locked (FastPay v3 off-chain committee, 0 L1 bytes)
        Locked   -> Released (BondRelease + FastPayCancelAttestationV1, 0 L1 bytes)
                 -> DetSlashed (L1 deterministic fault proof)
                 -> Disputed (DisputeClaimV1 before claim_until_height)
        Disputed -> ClientLiable | ServerFalseClaim | NoFault | EscalatedRound2 -> HungTimeout
```

- **Capital modes and carry cost:** Repeat services use 24-hour exclusive bilateral `ServiceBondV1` channels (unlimited 15-minute `pfns2` sessions inside 24 h with zero extra FastPay calls). One-off visits draw from a client `OwnedObjectPool` of $5–$25 coins. Denominating in Post Fiat's USD-backed `pfUSDC`/NAVCoin vaults eliminates volatility and price oracles: at 5% APR, holding $1,000 costs **$0.14** for 24 h (**$0.96** over a 7-day `T_claim` hold), and a $100,000 institutional channel with a 30-day unbonding cooldown costs **$411 per 30-day period**.
- **Surviving FastPay committee rotation (30-day locks):** Short locks expiring within the active FastPay committee epoch remain 100% off-chain (`0 L1 bytes`). Locks spanning an epoch boundary (such as 30-day institutional channels) use two clean persistence paths: (a) during each committee rotation, the outgoing `2f+1` committee signs a single 48-byte `ActiveBondRoot` Merkle root anchored in the epoch-transition block, and incoming validators import active `(object_id, version, claim_until_height)` state verified against that root; or (b) high-value 30-day institutional channels anchor directly as a single L1 bilateral channel object (negligible at one transaction per month).

#### 4.3.1 Deterministic Slashing and Post-Quantum Commit-Reveal Beacon
1. **Deterministic On-Chain Slashing (No Jury):** Triggers automatically strictly on objective cryptographic proofs:
   - *Equivocation:* Two conflicting FastPay locks on the same `(object_id, version)`.
   - *Schema/Delegation Breach:* A client-signed `StreamRecord` violating `allowed_verb_bitmap`, `max_bytes`, or a revoked `delegation_epoch`.
   - *Unpaid Off-Chain x402 Obligation:* When using metered post-pay, the client signs a cumulative `X402PaymentPromise` `(session_id, service_did, cumulative_amount, expiry_height, client_sig)`. To slash a defaulter, the service submits `(promise, bond_id)` on L1 before `claim_until_height`; L1 opens a 24-hour `T_settle` cure window for the client to submit the matching FastPay `TransferCertificate` (or `BondRelease`). If no settlement proof arrives within 24 h, L1 deterministically slashes `min(cumulative_amount, B)`.
2. **Post-Quantum Commit-Reveal Epoch Beacon & Bias Mitigation (Post-MVP `P2b`):** Every validator commits `c_v = SHA3-384(r_v || epoch)` in epoch `e - 1` and reveals `r_v` before the epoch `e` close cutoff. If at least `2f + 1` reveals land before cutoff, L1 hashes **all** timely reveals in canonical validator-index order into `epoch_beacon = SHA3-384(r_{v_1} || ... || r_{v_k})`—purely hash-based and post-quantum.
   - *Beacon bias defenses and limits:* Omitting `epoch_block_hash` removes proposer grinding, and hashing all timely reveals in canonical order removes arbitrary subset selection. Failing to reveal after committing incurs a **slashed validator stake penalty** (not merely missed rewards), and `DisputeClaimV1` panel sortition binds to `epoch(filed_height) + 2` so `dispute_id` is unknown at commit time. *Residual limit:* a last revealer who observes `dispute_id` during the reveal window still holds 1 bit of abort bias (reveal vs. withhold) at the cost of validator stake slashing.
   - *Sortition & anti-stalling escalation:* Independent adjudicators stake PFT in `AdjudicatorRegistryV1` (with a per-entity stake cap) and are slashable for equivocation or missed votes. Neither party picks the panel: L1 draws **Round 1 (`N_1 = 7`, quorum `M_1 = 5`, 48 h)** via `SHA3-384("pfnet.jury.v1" || epoch_beacon || dispute_id || idx)`. Any non-voting juror forfeits their share of `F` and incurs liveness slash `S_absent`. If Round 1 misses quorum, L1 automatically draws **Round 2 (`N_2 = 15`, quorum `M_2 = 10`, 72 h)** from the next epoch beacon; only if Round 2 also misses quorum does L1 execute `HungTimeout`.

#### 4.3.2 Normative Liability Standard, Evidentiary Rules, and Innocent-Bug Protection
To prevent arbitrary slashing of schema-valid traffic, a panel MUST rule `ClientLiable` **only** if the filing service proves by clear-and-convincing evidence that the client's signed transcript breaches one of four closed fault classes pre-committed in `ServiceTermsHash`:

1. **Class 1 (`EXPLOIT` — Weaponized Input):** The client-signed payload contains a demonstrable exploitation artifact (injection syntax, deserialization gadget, shellcode, or systematic fuzzing/probing sequence targeting memory or parser corruption) that is distinguishable from normal domain input and reproduces deterministically against `build_image_hash`.
2. **Class 2 (`EXTRACTION` — Automated Rate/Data Bypass):** Signed transcript slices prove bulk scraping, unauthorized dataset harvesting, or credential-sharing exceeding explicit numeric ceilings in `ServiceTermsHash`.
3. **Class 3 (`STATE_FRAUD` — Invariant Breach):** Client-signed requests violate an explicit machine-checkable business invariant in `ServiceTermsHash` (such as replay/double-claim of an off-chain voucher or falsified counterparty attestations).
4. **Class 4 (`PROHIBITED_USE` — Attested Misuse):** Signed requests directly instruct a prohibited abuse explicitly enumerated in `ServiceTermsHash` (e.g., launching outbound attacks via a hosted tool), corroborated by signed execution logs.

- **Evidentiary, reproduction & zero-day disclosure rules:** The service MUST transmit encrypted via X-Wing over `PFNET-Dark` to the selected jurors: (a) continuous hash-linked `(H_resp_{i-1}, req_i, client_sig_i, H_resp_i)` verified against `client_ephem_pk`, (b) the immutable `ServiceTermsHash` document in force at `active_until_height`, and (c) for Class 1 faults, a deterministic sandbox reproducer against `build_image_hash`. To avoid distributing live zero-days to jurors, a service filing Class 1 MUST either **patch/mitigate the backend bug first** (within `T_claim`) or route the claim to the **`CLASS1_SEC` cleared-juror tier** in `AdjudicatorRegistryV1`, using per-juror watermarked reproducers under a 90-day embargo (with leak attribution enforced via off-chain forensic review and governance slashing, not an automated on-chain proof). The client has `T_reply = 48 h` to submit signed counter-evidence.
- **Innocent-Bug Rule (Worked `NoFault` Counter-Example):** A client is **never** `ClientLiable` merely because legitimate, schema-valid input triggers an undisclosed backend defect. *Counter-example:* An honest agent submits a schema-valid `UpdateDocument` containing a normal 2 MB UTF-8 table with nested Markdown footnotes; a recursion bug crashes the backend renderer. The service files a Class 1 dispute (`C_s = $1,350`, `F = $350`). Each juror verifies `client_sig`, reproduces the crash in the sandbox, and inspects the payload: ordinary document prose, zero exploit gadgets, zero fuzzing sequence, and within `ServiceTermsHash` size limits. The panel rules **`NoFault`**: the client's `$2,700` bond returns intact, the service recovers `C_s = $1,350`, and the service absorbs the `$350` filing fee `F`. Services therefore bear the cost of their own parser bugs rather than shifting them onto clients. *(Adversarially disguised payloads near the benign/exploit boundary remain an inherently subjective judgment call, which is why Class 1 adjudication is deferred to post-MVP `P2b` while MVP `P1+P2a` relies solely on deterministic slashing.)*

#### 4.3.3 Adjudication Security Budget, Collusion Limits, and Economic Derivations

- **Stake-scaled fees and juror collateralization:** Flat $25 fees cannot compensate exploit reproduction or secure $1M disputes. Arbitration fees therefore scale with fault class and bond size: $F = \max(\$50,\; 0.01 B)$ for Class 2–4 transcript disputes, and $F = \max(\$350,\; 0.02 B)$ for Class 1 exploit reproduction ($50/juror minimum; $20,840 total or ~$2,977/juror on a $1.042M bond). Each eligible juror drawn for a dispute of value $B + C_s$ MUST lock registry stake $S_{\text{juror}} \ge \frac{2(B + C_s)}{M}$, placing aggregate stake $M \cdot S_{\text{juror}} \ge 2(B + C_s)$ at risk of equivocation or proven-collusion slashing (e.g., for $B = \$1,042,000$ and $C_s = \$521,000$, $M = 5$ requires $S_{\text{juror}} \ge \$625,200$ per juror, or $3.126\text{M}$ aggregate stake against $1.563\text{M}$ at dispute). *Limit:* consistent, silent bribery by a corrupt $M$-of-$N$ quorum leaves no on-chain equivocation proof; deterrence therefore relies on per-entity stake caps, whistleblower/governance penalties, and an honest-juror supermajority rather than a cryptographic bribery proof.

Total escrowed funds at dispute filing equal $B + C_s + F$ (client bond $B$, service counter-bond $C_s = \alpha B$, and service upfront flat arbitration fee $F$). Every row sums identically to $B + C_s + F$:

| Verdict | Adjudicators | Burned | Client | Service | Net Service Change |
|---|---|---|---|---|---|
| **`ClientLiable`** | $F$ | $\beta B$ (`0.5 B`) | $0$ | $C_s + (1 - \beta)B$ | $+(1 - \beta)B - F$ |
| **`ServerFalseClaim`** | $F$ | $0$ | $B + C_s$ | $0$ | $-(\alpha B + F)$ |
| **`NoFault`** | $F$ | $0$ | $B$ | $C_s$ | $-F$ *(zero client griefing)* |
| **`HungTimeout`** *(post-R2)* | $0$ *(absent slashed)* | $0$ | $B$ | $C_s + F$ | $0$ |

Adjudicators receive the identical fee $F$ across all three adjudicated outcomes, removing verdict bias. Three closed-form bounds follow directly:

1. **Attacker Deterrence Floor ($B_{\text{deter}}$):** Because a slashed attacker loses 100% of $B$ regardless of burn $\beta$, expected attacker profit is $E[\text{attack}] = p_{\text{success}} G - p_{\text{slash}} B - c_{\text{fixed}}$. Setting $E[\text{attack}] \le 0$ (conservatively dropping $c_{\text{fixed}}$) yields:
   $$B_{\text{deter}} = \frac{G \cdot p_{\text{success}}}{p_{\text{slash}}}$$
2. **Honest Service Restitution Floor ($B_{\text{restit}}$):** Because fraction $\beta = 0.5$ is burned and the service pays $F = \max(F_{\min}, f_{\text{rate}} B)$, net recovery on `ClientLiable` is $(1 - \beta)B - F$. Requiring net recovery $\ge L_{\max}$ gives:
   $$B_{\text{restit}} = \max\!\left(\frac{L_{\max} + F_{\min}}{1 - \beta},\;\; \frac{L_{\max}}{1 - \beta - f_{\text{rate}}}\right)$$
   At $\beta = 0.5$ and Class 1 $f_{\text{rate}} = 0.02$, this evaluates to $\max(2(L_{\max} + \$350),\; L_{\max}/0.48)$. Combining both with the rental-market floor yields $B_{\min} = \max(B_{\text{floor}},\; B_{\text{deter}},\; \gamma \cdot B_{\text{restit}})$ (plus $\ge 10 \cdot c_{\text{rental}}$ on credential-gated lanes), where $\gamma = 0$ for deterrence-only endpoints and $\gamma = 1$ for full-restitution endpoints.
3. **Dishonest Server Deterrence:** Let $p$ be the probability a false claim is ruled `ServerFalseClaim` and $q$ the probability of `NoFault`:
   $$E[\text{false claim}] = (1 - p - q)\big((1 - \beta)B - F\big) - p(\alpha B + F) - q F = (1 - p - q)(1 - \beta)B - p\alpha B - F$$
   Even conservatively at $F = 0, q = 0$, setting $\alpha = 0.5$ and $\beta = 0.5$ yields $0.5(1 - p)B - 0.5 p B < 0 \iff \mathbf{p > 50\%}$ (versus $66.7\%$ with $\beta = 0$).

*Illustrative `pfUSDC` parameterizations ($c_{\text{rental}} = \$0.50 \Rightarrow 10 \cdot c_{\text{rental}} = \$5$; if $c_{\text{rental}} = \$30$, credential-gated floors rise to $\$300$):*

| Service Profile | Gain / Loss ($G = L_{\max}$, Class 1 Fee $F$) | Deterrence $B_{\text{deter}}$ ($\frac{p_{\text{success}}}{p_{\text{slash}}} = 0.5 / 1.0 / 2.0$) | Full-Restitution Floor ($\gamma=1, \beta=0.5, f=0.02$) | Hold `T_claim` & Instrument |
|---|---|---|---|---|
| **Public data / search API** | $1 batch ($F = \text{n/a}$, $\gamma = 0$) | $5 / $5 / $5 | n/a (deterrence only) | `0 h`; ad-hoc coin or $0.01 x402 |
| **Enterprise MCP / SaaS write API** | $1,000 capped action ($F = \$350$) | $500 / $1,000 / $2,000 | $2,700 | `7 d` (or early `CleanRelease`); 24 h `ServiceBondV1`, `N=1` |
| **Institutional settlement node** | $500,000 batch ($F = \$20,840$) | $250,000 / $500,000 / $1,000,000 | $1,042,000 | `30 d` unbonding; standing bilateral bond + `PFNET-Dark` |

### 4.4 Attack Walkthrough: Bonded Agent Exploiting a Backend Parser Bug

Consider an autonomous agent (Lane `0x02`) holding a `$2,700` `ServiceBondV1` (`T_claim = 7 d`) attacking an enterprise SaaS API:

1. **Delivery:** The agent sends a schema-valid `UpdateDocument` request (`verb_id = 0x14`, permitted by its `DelegationCredentialV1`) embedding a crafted heap-spray gadget targeting a parser bug. Because the envelope matches `allowed_verb_bitmap` and Protobuf3 validation, `pfnet-gate` verifies `client_sig_47` over `H_req_47`, forwards the request, and logs `H_resp_47`. Deterministic slashing does not fire.
2. **Regime A — Silent Exfiltration ($p_{\text{slash}} \to 0$):** If the exploit exfiltrates data without crashing the worker or tripping alerts within 7 days, the bond unlocks cleanly. At $p_{\text{slash}} = 0.01$, $B_{\text{deter}}$ would require $100 G$—capital-prohibitive. **Result: economic bonds do not stop stealth zero-days.** Prevention in Regime A depends on attack-surface reduction (`PFNET-Dark` isolation, narrower verb scopes) and off-host `pft-tap-device` approval.
3. **Regime B — Crash/SIEM-Detected Exploit (e.g., $p_{\text{slash}} = 0.5$):** If a crash dump or memory canary flags the fault 6 hours later and correlates it to `seq = 47`, the service patches the renderer bug (or routes to `CLASS1_SEC`), locks `C_s = $1,350` + `F = $350`, posts `DisputeClaimV1` (Class 1 `EXPLOIT`), and transmits encrypted `(H_resp_46, req_47, client_sig_47, H_resp_47, reproducer)` to the beacon-selected 5-of-7 panel. Jurors verify `client_sig_47`, reproduce the memory corruption against `build_image_hash`, and confirm the weaponized heap-spray payload (distinguishing it from the honest-bug `NoFault` case in Section 4.3.2). On `ClientLiable`, `$1,350` is burned, `$1,350` nets `$1,000` restitution to the service after `$350` fee `F`, and the agent's `did:pftl` logs a permanent fault event.

---

## 5. Human Connectivity: Onboarding, Messaging, Communities & Agency

A closed internet must protect ordinary human communication—not merely shield corporate APIs—without forcing humans to manage crypto balances or surrender their social graph to a single identity provider.

### 5.1 Credential Issuance and Zero-Capital Human Onboarding

A new user with zero PFT or `pfUSDC` onboards in four steps:

1. **Key initialization:** The user opens a `PFNET-Edge` web app (or installs the `PFNET` browser extension / mobile app), which generates a local ML-DSA-65 identity keypair and X-Wing messaging keypair. No seed phrase is required on first use if backed by platform passkey/enclave storage; power users export recovery shares.
2. **Blinded credential issuance (for Lane `0x01`):** To obtain an unlinkable human credential, the user authenticates once to any accepted `CredentialIssuerV1` (e.g., EU eIDAS wallet, zkPassport NFC scan, university SSO, or employer directory) and submits a blinded commitment `C = SHAKE256("pfnet.cred.v1" || sk_cred || salt)`. The issuer inserts `C` into its L1-anchored `issuance_root` and returns the Merkle authentication path without ever learning `sk_cred` or seeing where the user later connects.
3. **Zero-capital Day-1 onboarding (`SponsoredBondV1`):** For services requiring a bond (or in browsers before Milestone P3 WASM proving lands), an employer, university, civic nonprofit, CDN, or Post Fiat operator signs a `SponsoredBondV1` voucher (`sponsor_pk` populated, starter cap $5–$25). The user connects immediately with zero personal capital; honest session release returns principal directly to `sponsor_pk`, while a slash deducts from the sponsor's bounded cap and revokes the user's voucher quota.
4. **Optional off-host pairing (`pft-tap-device`):** For banking, key rotation, or high-privilege MCP delegation, the user pairs a separate smartphone app or screen-equipped hardware key via QR/BLE so high-consequence verbs display canonical fields off-host before signing.

### 5.2 Human-to-Human (`H2H`) Messaging and Silent Upgrade

1. **Discovery and cold-message admission (`PFNET-Edge`):** Alice resolves Bob's `did:pftl` (`#account-mldsa65`, `#message-xwing`, `PFNetRelayPolicy`) and submits an X-Wing + `XChaCha20-Poly1305` encrypted `message-protocol-v1` `Envelope` (blinded `SEALED` tag, optional CIDv1 attachments up to 16 MiB) to Bob's mailbox relay via `PFNET-Edge` accompanied by:
   - a **non-refundable $0.005 x402 relay postage fee** (pricing 100%-ignored bulk spam at $5,000 per million attempts), plus
   - a **$0.05 refundable contact bond** (`ServiceBondV1`, `T_review = 72 h`).
2. **Resolution and anti-griefing bounds:**
   - *Bob accepts/replies:* Bob signs `BondRelease` (unlocking Alice's $0.05 in ~275 ms) and includes a per-contact knock secret `DK_contact` inside his encrypted reply.
   - *Bob flags spam:* Bob signs `SpamForfeit`; the $0.05 is **100% burned** (never paid to Bob, eliminating bond-farming). *Griefing bound:* A hostile recipient gains $0 from burning and can burn a given sender at most once; sender clients automatically block repeat cold messages to burn-flagging recipients, and mailbox directories surface a `high-burn-rate` warning for recipients burning >50% of incoming cold bonds across >20 distinct senders.
   - *Bob ignores past 72 h:* The $0.05 unlocks automatically to Alice, while the $0.005 postage remains spent.
3. **Silent upgrade to `PFNET-Dark`:** Subsequent messages between Alice and Bob travel over Bob's `PFNET-Dark` relay using rotating `knock_handle`s derived from `DK_contact`—zero postage, zero bonds, zero public-port exposure, and full post-quantum E2E encryption.

### 5.3 Unlinkable Human-Only Communities and Delegated Agency

- **Human-only public spaces:** Forums, journalism tip-lines, and civic networks can require zero-bond Lane `0x01` (`Human-Verified`). Each human receives at most $K_{\max}$ concurrent slots without revealing a real name or cross-site identifier to moderators. Moderators can revoke a disruptive ephemeral session locally without globally deanonymizing the participant.
- **Human-in-the-loop agency:** Personal AI agents operate in Lane `0x02` under narrow `DelegationCredentialV1` budgets (specific services, verbs, and spend caps), while irreversible financial transfers, identity changes, and policy edits require physical confirmation on `pft-tap-device`.

---

## 6. Post Fiat (`postfiatl1v2`) Stack Integration and Performance

### 6.1 Primitive Mapping to `postfiatl1v2`

| Layer | `postfiatl1v2` Component & Path | Status (`331e789ad`) | Measured / Existing Properties | Required Delta |
|---|---|---|---|---|
| **Sub-second locks & cancel** | **FastPay v3** (`crates/node/src/fastpay_rpc_v2.rs`, `crates/types/src/fastpay_recovery_types.rs`) | **Shipped on `main`** (95 Lean 4 theorems in `formal/lean/fastpay-v3/`) | Pure ML-DSA-65; live 6-val WAN 1-RTT lock **273 ms p50** (measured), 12 ms co-located; x402 **322 ms p50**; cross-committee anti-equivocation; PFT + USD-backed `pfUSDC`/NAVCoin vaults | Add `ServiceBondV1`, `SponsoredBondV1`, `ActiveBondRoot` (`P2a`), and `AdjudicatorRegistryV1` (`P2b`) |
| **PQ epoch randomness** | **SHA3-384 commit-reveal beacon** (uses shipped `sha3` crate & consensus epoch hooks) | **New consensus hook** (built on shipped SHA3-384) | 100% hash-based PQ; zero elliptic-curve VRF assumptions | Add validator commit-reveal fields + slashed omission penalty (`P2b`) |
| **PQ authenticated link** | **`pflink/1`** (`crates/network/src/link.rs`, `formal/pflink1/pflink1.pv`) | **Open branch** (`f34003a54`, ProVerif-modeled) | Stateless HMAC cookie, ML-DSA-65 auth, ML-KEM-768 + X25519, ChaCha20-Poly1305 | Pair with XDP/`AF_XDP` rotating-handle SPA knock for `pflink/2` (`P1`) |
| **Unlinkable PQ credentials** | **Peel-Binius-Shielded PFSH03** (`crates/privacy_binius/`, `tools/pft-binius-shielded-pq/`) | **Shipped on `main`** | Characteristic-2 extension tower `GF(2) ⊂ GF(2^16) ⊂ GF(2^32) ⊂ GF(2^384)` (degree-12 over `GF(2^32)`) + SHAKE256 + 3×SHA-512 PCS + ML-KEM-1024; **20.9 ms** 1-core verify, 148.8 KB proof, 2.71 s 16-thread prove (measured) | Build two-path membership + non-revocation + epoch-slot circuit (`P3`) |
| **Typed envelopes & H2H E2E** | **`message-protocol-v1`** (`docs/specs/message-protocol-v1.md`, `proto/postfiat/message/v1/message.proto`) | **Spec + Protobufs on `main`** (`hardening-v2` `3e2d2cb02` open) | Raw-byte ML-DSA-65 `Envelope`, X-Wing E2E encryption, blinded `SEALED` tags, CIDv1 up to 16 MiB, `X402Payment*` refs | Enforce `verb_id` bitmaps, mutual transcript chains, H2H postage + burn (`P1`/`P5`) |
| **Identities, DIDs & issuers** | **Hive Identity & `did:pftl`** (`crates/types/src/{identity_types,credential_did_types}.rs`, `docs/specs/l1-upgrade-train-b-contract.md`) | **Open branch** (`636e0ee29`; WASM builders on `main`) | `Human`/`Agent`/`Service` roles, `agent_controller`, `CredentialIssuerV1` + `compromise_cutoff_height`, classical kill-switch | Add `pfnet_policy_hash`, `revocation_accumulator_root`, `AdjudicatorRegistryV1` (`P1`–`P3`) |
| **Edge admission & sessions** | **`wallet-proxy`** (`wallet-proxy/{native-session,server,rpc-routing}.js`) | **Shipped on `main`** | ML-DSA-65 session open → stateless HMAC `pfns1` (15 m TTL), quotas, allow/denylist, `MempoolSubmitGate` | Extend into `pfnet-gate` (`P1`) |
| **Lock-free light headers** | **`CompactVoteSet`** (`compact_vote.rs`), **`rpc_read_summary.v1`** (`rpc_read_summary.rs`), **`block_clock`** (`block_clock_types.rs`) | **Shipped on `main`** (codec landed, wiring pending) | 54 B header + 3,314 B/vote ML-DSA-65; zero-`redb` commit summary (<4 MiB); 48 B SHA3-384 roots | Wire live streaming + keyed state proofs (`P4`) |
| **Isolated signer** | **`validator-signer-serve`** (`crates/node/src/validator_signer*`) | **Shipped on `main`** | Two-user isolated Unix-socket ML-DSA-65 signer with anti-equivocation checks | Generalize protocol for off-host `pft-tap-device` (`P5`) |

### 6.2 End-to-End Latency Budgets (40 ms WAN RTT, Including Slow Start)

| Operation | Component Breakdown | Expected Total |
|---|---|---|
| **Cold `Bonded-Agent` open (warm bond, ~46 KB, 16 val)** | `PFNET-Dark`: SPA/TCP (40 ms) + Msg 1/2 (41 ms) + Msg 3/4 (~46 KB ≈ 40 pkts across `iwnd 10→20→40` = 3 RTTs = 120 ms + ~5 ms verify) | **~210 ms** (projected; ~250 ms at 35 val / ~89 KB / 4 RTTs) |
| **Cold `Bonded-Agent` open (fresh 1-RTT FastPay lock)** | Live WAN FastPay lock (273 ms measured) + handshake (~210 ms) | **~485 ms** (projected) |
| **Cold `Human-Verified` open (pre-computed proof, 155–186 KB target)** | Transport + auth (81 ms) + ticket slow start (135–162 pkts across `iwnd 10→20→40→80→160` = 4–5 RTTs = 160–200 ms) + Binius verify (`<=30 ms` target) | **~270–310 ms** (target; background pre-compute) |
| **Cold `Human-Verified` open (brand-new service, no pre-compute)** | Native desktop Binius prove (`<3 s` target) + handshake (~300 ms) | **~3.3 s** (target, amortized over 15 m) |
| **Resumed `pfns2` reconnect (within 15 m TTL)** | `PFNET-Edge` TLS resumption (1 RTT ≈ 45 ms); `PFNET-Dark` SPA + 2-RTT `pfns2` (~85 ms) | **~45–85 ms** (projected) |
| **Warm data-plane frame (`pfns2` active)** | `ChaCha20-Poly1305` + Protobuf3 (<0.2 ms) + 1 RTT (40 ms) | **~40 ms** (+0.2 ms crypto) |
| **Warm signed mutation (`N=1`, mutual chain)** | Warm frame (40 ms) + client/server ML-DSA-65 sign+verify (~2 ms) | **~42 ms** (+ tap time if `HUMAN_TAP`) |
| **Paid request (`x402 v2` FastPay)** | Live 6-validator WAN (`train-a-r8`) | **322 ms p50 / 350 ms p95** (measured) |

### 6.3 Edge Gate, FastPay Committee Capacity, and Off-Chain Pruning

All capacity figures state both 100% theoretical CPU ceilings and a 50% operational target (reserving headroom for OS scheduling, telemetry, and bursts):

1. **`pfnet-gate` Edge Node (4 vCPU, 8 GB RAM):**
   - *Warm data plane:* `ChaCha20-Poly1305` (>1 GB/s/core) sustains >50k RPS ceiling / >25k RPS operational (1 Gbps NIC-bound).
   - *Cold bonded handshakes:* ~5.1 ms CPU at 16 validators (`q = 11`) gives ~780/s ceiling / ~390/s operational (~410/s ceiling / ~205/s operational at 35 validators, `q = 24`), supporting ~185k–350k operational concurrent bonded sessions per box at 15-minute reuse.
   - *Cold `Human-Verified` handshakes:* One isolated core running Binius (`<=30 ms` target) admits ~33/s ceiling / ~16/s operational (~14k operational concurrent human sessions at 15-minute renewal) without affecting warm traffic on the other 3 cores.
   - *Memory:* Light headers + `rpc_read_summary.v1` (<4 MiB) + rotating knock tables (<1 MiB) + 1M active sessions/nullifiers (~128 MiB) = <256 MiB.

2. **FastPay Committee Throughput and Off-Chain Pruning:**
   - *Zero L1 bloat for honest bonds:* Historical `LedgerState` growth on `postfiatl1v2` (47.3 MB at block 2,259, 88% payment certificates) comes from on-chain `FastPayVersionFenceV1` records. A `ServiceBondV1` lock and honest `FastPayCancelAttestationV1` unlock execute purely inside the FastPay committee's off-chain vote table, writing 0 bytes to L1 blocks.
   - *Off-chain pruning:* Validators hold active lock metadata `(object_id, version) → (lock_id, claim_until_height)` (~128 B/lock in RAM + commit-pruned WAL) and prune entries `<= v` immediately upon attested-cancel unlock or expiry past `claim_until_height + grace`. RAM scales strictly with simultaneously active bonds (10M active bonds ≈ 1.28 GB).
   - *CPU throughput:* One lock (`owned_sign_v3` ~1.3 ms + `owned_apply_v3_fast` ~3.9 ms = 5.2 ms) plus one attested-cancel unlock (5.2 ms) takes 10.4 ms CPU per full cycle at 16 validators (19.4 ms at 35 validators, `q = 24`). On 16-vCPU validators:
     - **~1,500 cycles/s ceiling / ~750/s operational** at 16 validators (~820/s ceiling / ~410/s operational at 35 validators).
     - **Ad-hoc 15-minute locks (operational, 16 val):** ~675k concurrent sessions per committee.
     - **24 h bilateral channels (operational, 16 val):** ~65M daily channels (~13M daily active users at 5 services/day per committee; ~7M at 35 validators), scaling linearly via independent per-domain FastPay committees (up to 128 validators each).
   - *Light headers:* Wired `CompactVoteSet` headers are 36.5 KB at 16 validators (~97 Kbps at 3 s blocks) and 79.6 KB at 35 validators (~212 Kbps).

---

## 7. Deployment Chokepoints, Governance, Privacy & Exclusion Risks

### 7.1 Adoption via Infrastructure Chokepoints

End users rarely adopt new network protocols organically. `PFNET/1` targets four existing chokepoints where incentives already align:

1. **CDNs and API gateways (`PFNET-Edge`, MVP):** Reverse proxies already deploy bot walls and Web Bot Auth. Placing `pfnet-gate` in front of APIs shifts unauthenticated scraper floods into `Bonded-Agent` or $0.005 x402 stamps over standard HTTP/3.
2. **Enterprise consortia, regulated infrastructure, and cyber insurers (`PFNET-Dark`, MVP):** Financial networks, healthcare exchanges, validator clusters, and internal MCP tool servers can deploy `PFNET-Dark` to eliminate exposed login and TLS surfaces, giving cyber insurers a measurable underwriting criterion.
3. **Commercial AI agent frameworks (MVP):** As default-deny edges block anonymous crawlers, agent platforms need one portable, collateralized credential standard (`Lane 0x02`) rather than bilateral API keys per host.
4. **Browser extensions, wallets, and OS ecosystems:** Consumers begin in unmodified browsers (`PFNET-Edge` Web Mode + `SponsoredBondV1`) and upgrade to the `PFNET` browser extension or local `pfnet-proxy` to drop X.509 CA trust.

### 7.2 Exclusion, Pay-to-Reach Effects, and Issuer Centralization

- **Financial exclusion:** Mandatory per-connection collateral would exclude unbanked and low-income users. `PFNET/1` mitigates this through zero-bond Lane `0x01` (`Human-Verified` with $K_{\max}$ concurrency caps) and `SponsoredBondV1` (where institutions front the $5–$25 starter bond). *Residual risk:* Commercial operators may still restrict high-value tiers to user-funded bonds if zero-bond lanes attract abusive human-assisted traffic.
- **Issuer oligopoly:** Although `CredentialIssuerV1` is permissionless on L1, market gravity favors a handful of giant issuers (national eIDs, EU eIDAS wallets, World ID, OS vendors). If major services accept only two or three issuers, those issuers gain de facto censorship power. Lane `0x03` (`Bonded-Anonymous`, requiring zero issuer) provides an explicit cryptographic escape hatch, but preventing issuer cartelization remains a governance challenge beyond cryptography.

### 7.3 Exact Privacy Boundaries

- **Hidden:** Cross-service identity correlation on Lane `0x01` (ephemeral PKs, no DID, domain-scoped `SHAKE256` nullifiers) and Lane `0x03` (shielded-funded ephemeral PKs); `message-protocol-v1` payloads; and L1 visibility into traffic graphs, transcripts, or biometrics.
- **Not hidden:** Source IP addresses remain visible to the destination `pfnet-gate` (IP anonymity requires routing `PFNET/1` over Tor, mixnets, or multi-hop VPNs); a 24-hour bilateral `ServiceBondV1` links sub-sessions within that single service until the ephemeral key rotates; and unmodified browsers in Day-1 Web Mode expose target origins during TLS SNI / WebPKI bootstrap.

---

## 8. Engineering Roadmap, Verification Gates & Residual Risks

### 8.1 Engineering Milestones (MVP = P1 + P2a, after `pflink/1` and `did:pftl` merge)

| Milestone | Target `postfiatl1v2` Modules | Deliverable & Falsifiable Acceptance Gate |
|---|---|---|
| **P1 (MVP): `pfnet-gate` (`PFNET-Edge` + `PFNET-Dark`)** | `crates/network/src/link.rs`, `wallet-proxy/`, new `crates/pfnet_gate/` | Merge `pflink/1` and `did:pftl`; ship `PFNET-Edge` (Native/Ext TLS-exporter + Web-mode X-Wing encapsulation, 118 B `Pfns2Token`) and `PFNET-Dark` (eBPF/XDP pre-filter + `AF_XDP` rotating-handle HMAC-SHA3-384 ring + 120 s replay cache + `pflink/2` HKDF-SHA3-384 handshake, mutual `H_req`/`H_resp` signing, 29 B framing), polling `rpc_read_summary.v1` from the operator's full node. **Gate:** ProVerif proof (`formal/pflink2/`) of forward secrecy and client-ID confidentiality; 24 h `postfiat-fuzz` zero-crash; <0.5 ms warm overhead. |
| **P2a (MVP): `ServiceBondV1`, `SponsoredBondV1` & Deterministic Slashing** | `crates/types/src/fastpay_recovery_types.rs`, `crates/execution/src/capability_bond.rs` | Exclusive `pfUSDC`/PFT bonds, `SponsoredBondV1`, `T_claim` holds, off-chain vote-table pruning, `ActiveBondRoot` epoch handoff, and **deterministic fault slashing only** (equivocation, schema/delegation breach, 24 h unpaid-x402 cure). **Gate:** Lean 4 proof (extending `formal/lean/fastpay-v3/`) of lock/release/slash exclusivity and non-over-pledging. |
| **P2b (Post-MVP): Commit-Reveal Beacon & `AdjudicatorRegistryV1`** | `crates/consensus/`, `crates/execution/src/adjudication.rs` | Pure-PQ SHA3-384 commit-reveal beacon (all timely reveals in canonical order, omitting block hash, slashed non-reveal, `epoch + 2` sortition), stake-scaled fees `F`, collateralized juror staking (`M · S_juror >= 2(B + C_s)`), `CLASS1_SEC` embargoed tier, and Round 2 escalation. **Gate:** Exact fund-conservation fuzz suite; beacon bias simulation. |
| **P3: Two-Path Binius Credential Circuit** | `crates/privacy_binius/`, `crates/types/src/credential_did_types.rs` | PQ Binius circuit proving `issuance_root` membership, `revocation_accumulator_root` non-membership, `compromise_cutoff_height`, slot $0 \le s < K_{\max}$, and `sn_domain`. **Gate:** <30 ms 1-core verify, <180 KB proof, <3 s native desktop prove, <5 s WASM SIMD prove (until WASM/mobile meets <5 s, web/mobile stays on `ServiceBondV1`/`SponsoredBondV1` or `pfnet-prover-helper`); independent cross-model soundness audit. |
| **P4: Wired `CompactVoteSet` Light Headers** | `crates/types/src/compact_vote.rs`, `crates/node/src/rpc_read_summary.rs`, keyed state tree | Stream verified 35-validator `CompactVoteSet` headers (<80 KB) + keyed state proofs (`did:pftl`, `CredentialIssuerV1`, revocations) to `pfnet-gate` every 3 s, removing full-node RPC reliance. **Gate:** 35-validator WAN edge sync <500 ms post-commit. |
| **P5: `pft-tap-device` & `H2H` Closed Relays** | Generalize `validator-signer-serve`, `crates/wallet_wasm/`, `message-protocol-v1` | Off-host trusted-display smartphone/hardware signer with `>=1.5 s` display hold and `tap_budget` enforcement, plus `H2H` mailbox relays with $0.005 postage, $0.05 burn-on-spam bonds, high-burn directory warnings, and `PFNET-Dark` upgrade. **Gate:** Simulated GTG-1002 host-compromise red-team fails to forge taps, spoof displayed fields, or exceed $M \cdot K_{\max}$ concurrency. |

### 8.2 Explicit Residual Risks

1. **Silent Zero-Day Exploitation Inside Valid Verbs:** When $p_{\text{slash}} \approx 0$, collateral bonds offer neither deterrence nor restitution; defense rests on dark-endpoint isolation, narrow verb scoping, and timely patching.
2. **Unmeasured Two-Path Binius Proving in Browser/Mobile:** Proving two depth-24 SHAKE256 paths is unbuilt and unmeasured in browser WASM and on mobile ARM; Day-1 web/mobile adoption depends on `ServiceBondV1`/`SponsoredBondV1` or desktop `pfnet-prover-helper`.
3. **Day-1 Unmodified Browser WebPKI Bootstrap:** Without the `PFNET` extension, local `pfnet-proxy`, or a native browser TLS-exporter API, unmodified browsers retain first-load X.509 CA trust when fetching `pfnet-web.wasm`.
4. **Volumetric L3/L4 Link Saturation:** XDP/`AF_XDP` drops defend edge CPU and memory, not multi-100-Gbps bandwidth floods, which require upstream scrubbing.
5. **Sovereign Espionage and Compromised-Host Plaintext:** Financial bonds do not deter capital-insensitive state actors, and `pft-tap-device` cannot stop host malware from reading plaintext already legitimately rendered on that host.
6. **Adjudicator Liquidity, Collusion, and Issuer Oligopoly:** Small operators may need pooled underwriters to post 50% counter-bonds; beacon-selected panels still rely on an honest supermajority of staked jurors (silent bribery is not cryptographically detectable); and concentration among credential issuers remains a socio-political governance risk.
7. **Validator-Set Trust Root, Operational Liveness, Capital Fragmentation, and Legal Status:** Anchoring roots in a 16–35 validator set concentrates trust more narrowly than open-internet neutrality implies until the set scales; exclusive per-service bonds fragment client capital across services; post-pay x402 users carry a 24-hour cure-window liveness burden; consumer key/device recovery remains an unsolved UX tradeoff; and the legal enforceability of private on-chain bond slashing and arbitration varies by jurisdiction.
