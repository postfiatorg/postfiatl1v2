# Networking Component Specification v1 (`crates/network`)

**Status:** Active on `postfiat-wan-devnet-2` (`v0.5.0-devnet2`, build `9f04bf2a`, including Burn 3 A4 transport repair `f2dea308`).
**Version scope:** `crates/network/src/lib.rs` framing/topology rules describe baseline `bf29d01d7` (unchanged through `public/main` `ca25d7d93`; sole behavioral change vs. `9f04bf2a` is lexicographic sorting of `peers` by `node_id` in `topology_from_hosts`, Section 4.3). Section 7.1 documents shipped `crates/node` validator transport and FastPay RPC v2 hardening on `public/main` (`ca25d7d93`, including `transport_session.rs`, PR `#654`, and PR `#662`).
**Component:** `networking` (`superstructure/networking/component.toml`)
**Code:** `crates/network`
**Lean model:** `formal/lean/network-framing` (hand-written model of `crates/network/src/lib.rs`; 34 pinned theorems — 20 non-private theorems and 14 private helpers — and 66 definitions; not a verification of Rust code)

## 1. Problem, scope, and safety rules

`networking` (`crates/network`, crate `postfiat-network`) is a pure, stateless, in-memory Rust library providing three deterministic primitives for Post Fiat Layer 1 (`PFTL`):

1. **Validator topology construction** (`local_topology`, `remote_topology`): maps a chain domain and host list to `PeerInfo` endpoints, checked 16-bit P2P/RPC ports, multiaddresses, and a SHA3-384 `topology_id`.
2. **Domain-bound message framing** (`frame_message`, `verify_message_payload`): binds a sender, optional recipient, topic, and raw payload bytes to a `NetworkDomain` using unkeyed SHA3-384 hashes (`postfiat_crypto_provider::hash_hex`).
3. **Deterministic fault-plan delivery** (`apply_fault_plan`): applies a validated drop, duplicate, and delay plan to framed messages for deterministic tests and `crates/fuzz_harness` (zero callers in `crates/node`).

### What this component does NOT do

`crates/network` performs **no socket I/O, no peer discovery, no gossip, no TLS, no replay tracking, and no cryptographic authentication**. Sockets, wire limits, timeouts, worker caps, authentication, and (under the `new-devnet-accounts` profile feature) encrypted persistent ML-KEM-1024 validator sessions live in `crates/node` (`crates/node/src/transport_protocol.rs`, `crates/node/src/transport_session.rs`, `crates/node/src/transport_runtime.rs`, `crates/node/src/fastpay_rpc_v2.rs`, `crates/node/src/validator_loop.rs`, `crates/node/src/validator_catch_up.rs`; see Section 7.1). On the legacy non-profile build, validator-to-validator transport runs over plaintext TCP with ML-DSA-65 envelope authentication.

### Safety rules

1. **Cross-domain payload rejection (subject to preimage preconditions).** Under SHA3-384 collision resistance and newline-free domain and routing fields, a `FramedMessage` built for one valid `NetworkDomain` MUST fail `verify_message_payload` under any different `chain_id`, `genesis_hash`, or `protocol_version`, or any modified payload bytes. Preimage injectivity is not enforced on raw text fields today (Gap G-M1) and is abstracted away in the Lean model.
2. **Domain validation at construction and framing.** `local_topology`, `remote_topology`, `frame_message`, and `verify_message_payload` MUST reject any `NetworkDomain` whose trimmed `chain_id` is empty, whose `genesis_hash` is not 96 lowercase ASCII hex characters (48 bytes), or whose `protocol_version == 0`. This check is enforced at construction and framing only; it is **not** re-run when `NetworkTopology` is deserialized from disk (Gap G-M2).
3. **No same-host port collisions or `u16` port overflow at construction.** `local_topology` and `remote_topology` MUST reject any empty host list, any `u16` port overflow, or any duplicate `(host, port)` pair on the exact same host string across P2P and RPC ports. This check is enforced at construction only; it is **not** re-run on deserialized topologies (Gap G-M2) and does not canonicalize alternate host spellings (Gap G-L1).
4. **External authentication is mandatory before trusting frames.** Because `FramedMessage` carries only unkeyed SHA3-384 hashes, every production transport handler in `crates/node` MUST verify topology membership, expected `topic` and `to`, `verify_message_payload`, and ML-DSA-65 `TransportEnvelopeAuth` (`validate_transport_envelope_auth`) before acting on any frame.

### Rule-to-evidence traceability

| Rule | Enforcing Rust function(s) | Crate unit / fuzz coverage | Lean theorem(s) (`formal/lean/network-framing`) | Residual gap(s) |
| --- | --- | --- | --- | --- |
| Rule 1 (Cross-domain rejection) | `frame_message`, `network_payload_hash`, `verify_message_payload` | `frames_and_verifies_payloads`, `payload_hash_commits_to_chain_domain`, `fuzz_network_frame` | `frame_verify_roundtrip`, `verify_binds_domain_and_payload`, `verify_rejects_cross_domain_or_tampered_payload` | G-M1 (newline/`Some("*")` preimage ambiguity), G-M5 (Lean abstracts string formatting) |
| Rule 2 (Domain validation) | `validate_domain` | `rejects_malformed_network_domain` | `invalid_domain_rejected_by_frame`, `invalid_domain_rejected_by_verify` | G-M2 (not re-checked on `NetworkTopology` load) |
| Rule 3 (Port uniqueness & `u16` bounds) | `local_topology`, `remote_topology`, `topology_from_hosts` | `builds_local_topology`, `builds_remote_topology_from_hosts`, `remote_topology_rejects_bad_hosts_and_same_host_port_collisions`, `rejects_invalid_topology_size` (none for `u16` overflow) | `buildPeers_local_ports`, `local_p2p_rpc_distinct`, `local_ports_disjoint_across_peers`, `buildPeers_rejects_empty`, `buildPeers_nodup_host_ports`, `buildPeers_ports_in_u16` | G-M2 (deserialized topology), G-M3 (`u16` overflow unit test), G-M4 (no topology fuzz target), G-L1 (host normalization) |
| Rule 4 (Authenticated envelopes) | `crates/node/src/transport_protocol.rs` (`validate_transport_*`) | `crates/node` transport tests & `docs/review/network-mempool-review-20260911.md` | None (outside `crates/network`) | G-M2 (unvalidated loaded topology), G-M6 (no automated check that new handlers call all four checks) |

## 2. Threat model, replay boundary, and trust assumptions

An adversary can send arbitrary bytes to validator TCP ports, eavesdrop on plaintext validator traffic (no TLS is used; envelope contents are public consensus/batch metadata and signed payloads), modify or replay JSON frames, spoof `from`/`to`/`topic` fields, open many concurrent connections, or compromise up to `f = floor((n - 1) / 3)` Byzantine validators in a committee of `n` holding valid ML-DSA-65 transport keys.

- **Why `payload_hash` and `message_id` exist alongside ML-DSA-65 signatures:** `FramedMessage` separates fixed-size envelope metadata (`message_id`, routing fields, `payload_hash`, `payload_len`) from the variable-size application payload carried alongside it. Signing `FramedMessage` binds the variable payload through `payload_hash` without re-hashing arbitrary payload bytes inside `transport_auth_message`, and gives handlers a deterministic `message_id` for structured logging and health/request correlation.

- **Byzantine keyholder boundary:** A compromised validator with a valid ML-DSA-65 transport key can emit authentic, well-framed envelopes for its own `node_id`. `crates/network` and `TransportEnvelopeAuth` prevent spoofing another validator's identity, while consensus safety against up to `f` Byzantine senders is enforced by quorum rules in `crates/ordering_fast/src/consensus_v2.rs`.
- **How `TransportEnvelopeAuth` binds keys to `frame.from`:** `NetworkTopology` carries host/port metadata only—no cryptographic keys. In `crates/node/src/transport_protocol.rs`, `validate_transport_envelope_auth` checks: (1) `auth.schema == TRANSPORT_AUTH_SCHEMA`, (2) `auth.signer == frame.from`, (3) `auth.algorithm_id == ML_DSA_65_ALGORITHM`, (4) `auth.public_key_hex` and `auth.algorithm_id` exactly match the committed record for `auth.signer` in `validator_registry.json` (`read_transport_validator_registry` -> `transport_validator_registry_record`), and (5) `ml_dsa_65_verify_with_context` passes over `transport_auth_message(topology, frame)` = `serde_json::to_vec(&(TRANSPORT_AUTH_SCHEMA, topology.topology_id, topology.chain_id, topology.genesis_hash, topology.protocol_version, frame))` with context `TRANSPORT_AUTH_CONTEXT`. The signature therefore covers `topology_id`, all domain fields, and every field of `FramedMessage` including `message_id` and `payload_hash`.
- **Same-domain replay:** `message_id` is deterministic with no nonce or sequence number, so `crates/network` provides **no same-domain replay protection**. Same-domain replay is handled per protocol in `crates/node` and `crates/ordering_fast`: health requests/responses bind a per-request `nonce` (`validate_transport_health_request`, `validate_transport_health_response`); block proposals check parent tip/height match in `validate_transport_block_proposal_request` and block votes check envelope/proposal `(block_height, view)` consistency in `validate_transport_block_vote_request`, while monotonic per-height `(height, view)` safety state is enforced downstream in `crates/ordering_fast/src/consensus_v2.rs`, `crates/node/src/consensus_v2_store.rs`, and `crates/node/src/transport_runtime.rs`; already-applied batch deliveries are detected by chain height in `crates/node/src/transport_runtime.rs` (returning an `already_applied` ack that `validate_transport_batch_ack` accepts when its certified height, tip hash, and state root match the certificate, rejecting conflicting duplicates); late-vote relays carry individually signed votes deduplicated by `crates/node/src/block_clock.rs` (`validate_transport_late_vote_relay`); and block-clock field requests (`validate_transport_block_clock_fields_request`) are read-only idempotent queries.

Security relies on three assumptions outside `crates/network`:

1. **Hash and signature security:** SHA3-384 collision resistance (`postfiat_crypto_provider::hash_hex`) and ML-DSA-65 unforgeability (`third_party/fips204`).
2. **Caller transport hardening:** `crates/node` enforces ML-DSA-65 authentication, wire frame caps, timeouts, bounded concurrent workers, and eviction on rejection (`docs/review/network-mempool-review-20260911.md`, repair `f2dea308`).
3. **Authentic local topology and registry files:** `read_topology_file` and `read_transport_validator_registry` load operator-provisioned JSON files (capped at `MAX_TRANSPORT_LOCAL_JSON_BYTES = 8 MiB`); `NetworkTopology` is not re-validated on load (Gap G-M2).

*(Scope note: `formal/lean/network-framing` is a hand-written model with no mechanical link to Rust and does not model text preimage encoding; see Gap G-M5.)*

## 3. Data structures and encodings (`crates/network/src/lib.rs`)

All structs derive `serde::Serialize` and `serde::Deserialize` using exact Rust field names in declaration order. All hashes use `postfiat_crypto_provider::hash_hex(domain, bytes)` (`crates/crypto_provider/src/lib.rs`), which computes lowercase hex of `SHA3-384(domain.as_bytes() || 0x00 || bytes)` (48 bytes = 96 lowercase hex characters).

- **`NetworkDomain`:** `{ chain_id: String, genesis_hash: String, protocol_version: u32 }`.
- **`PeerInfo`:** `{ node_id: String, host: String, p2p_port: u16, rpc_port: u16, p2p_address: String }`.
- **`NetworkTopology`:** `{ topology_id: String, chain_id: String, genesis_hash: String, protocol_version: u32, peers: Vec<PeerInfo> }`.
- **`FramedMessage`:** `{ message_id: String, from: String, to: Option<String>, topic: String, payload_hash: String, payload_len: u64 }`.
- **`FaultPlan`:** `{ drop_message_ids: Vec<String>, duplicate_message_ids: Vec<String>, delay_message_ids: Vec<String> }`.
- **`FaultDelivery`:** `{ delivered: Vec<FramedMessage>, dropped_message_ids: Vec<String>, duplicated_message_ids: Vec<String>, delayed_message_ids: Vec<String> }`.
- **`NetworkError`:** opaque single-field error struct (`message: String`) implementing `Display` and `std::error::Error` (not an enum).

## 4. Domain validation and topology construction

### 4.1 Domain rules (`validate_domain`)

`validate_domain` rejects a `NetworkDomain` when:
- `chain_id.trim().is_empty()` is true;
- `genesis_hash.trim().is_empty()` is true, or `genesis_hash` is not exact 96 lowercase ASCII hex characters (`is_lower_hex_len(&domain.genesis_hash, 96)`);
- `protocol_version == 0`.

Changing `protocol_version` changes `topology_id`, `payload_hash`, and `message_id` simultaneously; no multi-version negotiation exists in `crates/network`.

### 4.2 Port assignment and multiaddresses (`local_topology`, `remote_topology`, `topology_from_hosts`)

- `DEFAULT_BASE_PORT = 26_650`.
- `local_topology(domain, validator_count, base_port)` rejects `validator_count == 0`, repeats `"127.0.0.1"` `validator_count` times, and delegates to `topology_from_hosts(domain, &hosts, base_port, None)`.
- `remote_topology(domain, hosts, base_port, rpc_base_port)` rejects an empty `hosts` slice and delegates to `topology_from_hosts(domain, hosts, base_port, Some(rpc_base_port))`.
- For each `index` in `0..hosts.len()`:
  1. `validate_host(host)` rejects empty or untrimmed strings, ASCII whitespace, `'/'`, `','`, and any host containing `':'` that fails `Ipv6Addr::parse`.
  2. Checked `u16` arithmetic computes `p2p_port = base_port + 2 * index` (stride of 2 in both local and remote modes so local mode can place `rpc_port = p2p_port + 1` in the odd slot without colliding with the next peer's P2P port) and `rpc_port = p2p_port + 1` (local) or `rpc_base_port + index` (remote). Any overflow returns `NetworkError`. Port `0` is currently accepted (Gap G-L2).
  3. Collision check inserts `(host.as_str(), p2p_port)` and `(host.as_str(), rpc_port)` into a `BTreeSet` and fails if either pair already exists.
  4. `multiaddr(host, port)` formats IPv4 as `/ip4/{addr}/tcp/{port}`, IPv6 as `/ip6/{addr}/tcp/{port}`, and other hosts as `/dns4/{host}/tcp/{port}`.
  5. Node IDs are assigned positionally as `format!("validator-{index}")` (see Section 4.3).
- **`topology_id` and lookup:** `topology_with_peers` hashes `serde_json::to_vec(&(domain.chain_id, domain.genesis_hash, domain.protocol_version, &peers))` under domain `"postfiat.network.topology.v1"`. `NetworkTopology::peer(&self, node_id)` returns the first matching `PeerInfo` via linear scan.

### 4.3 Peer sorting, positional IDs, and mixed-build compatibility

Between `9f04bf2a` and `bf29d01d7`, `topology_from_hosts` added `peers.sort_by(|left, right| left.node_id.cmp(&right.node_id))` so `NetworkTopology.peers` follows the same lexicographic validator-ID ordering used by every other validator list in the repository (`ConsensusV2ValidatorSet`, `ValidatorRegistry`).

- **Committees of `1..=10` validators (`validator-0`..`validator-9`):** lexicographic order matches numeric insertion order, so `9f04bf2a` and `bf29d01d7` produce byte-identical `peers` and `topology_id` (including on the live 6-validator `postfiat-wan-devnet-2`).
- **Committees of 11 or more validators:** `"validator-10"` sorts before `"validator-2"`, which changes `topology_id` relative to `9f04bf2a`. Because `TransportEnvelopeAuth` signs `topology_id`, mixed-build validators on an 11+ node committee would reject each other's envelopes until all nodes share one topology file. Similarly, reordering the `hosts` input silently reassigns `validator-{index}` identities (Gap G-M7).

## 5. Domain-bound message framing and transport flow

```text
  Sender (crates/node)                           Receiver (crates/node)
  ────────────────────                           ──────────────────────
  1. Serialize envelope payload bytes
  2. frame_message(domain, from, to, topic, payload)
       ├─ payload_hash = hash_hex("postfiat.network.payload.v2", domain_prefix || payload)
       └─ message_id   = hash_hex("postfiat.network.message.v1", domain+route+hash+len)
  3. sign_transport_envelope_auth (ML-DSA-65     4. Read newline-delimited JSON (<= 4 MiB, timeout)
     over schema+topology+domain+frame)          5. Check schema, topology_id, topic, to, peer(from)
  ─── Plaintext TCP newline JSON frame ────────> 6. verify_message_payload(domain, frame, payload)
                                                 7. validate_transport_envelope_auth (registry key)
                                                 8. Dispatch (or reject + evict connection)
```

1. **Payload hash (`network_payload_hash`):** validates `domain`, builds ASCII prefix:
   ```text
   chain_id={chain_id}\ngenesis_hash={genesis_hash}\nprotocol_version={protocol_version}\npayload_len={payload.len()}\n
   ```
   appends raw `payload` bytes, and computes `hash_hex("postfiat.network.payload.v2", &preimage)` (the repository does not record an earlier `.v1` payload hash format).
2. **Message ID (`frame_message`):** validates `domain`, computes `payload_hash`, formats:
   ```text
   chain_id={chain_id}\ngenesis_hash={genesis_hash}\nprotocol_version={protocol_version}\nfrom={from}\nto={to_or_star}\ntopic={topic}\npayload_hash={payload_hash}\npayload_len={payload.len()}\n
   ```
   where `to_or_star = to.as_deref().unwrap_or("*")`, and computes `hash_hex("postfiat.network.message.v1", bytes)`.
3. **Verification (`verify_message_payload`):** recomputes `network_payload_hash` and `frame_message` from `domain`, `message.{from,to,topic}`, and `payload`, returning `true` iff `domain` is valid and `payload_hash`, `payload_len`, and `message_id` all match.

## 6. Deterministic fault injection (`apply_fault_plan`)

`apply_fault_plan(messages: &[FramedMessage], plan: &FaultPlan) -> Result<FaultDelivery, NetworkError>` simulates deterministic delivery faults:

1. **Validation (`checked_message_ids`, `checked_fault_ids`):**
   - Every message in `messages` MUST have a non-empty trimmed, unique `message_id`.
   - Every ID in `drop_message_ids`, `duplicate_message_ids`, and `delay_message_ids` MUST be non-empty trimmed, exist in `messages`, and appear at most once within its own list.
   - `drop_message_ids` MUST be disjoint from both `duplicate_message_ids` and `delay_message_ids`.
   - `duplicate_message_ids` and `delay_message_ids` MAY overlap: a message in both is delivered twice in the delayed tail.
2. **Delivery ordering and conservation:**
   - Iterates `messages` in input order. Dropped messages are omitted and recorded in `dropped_message_ids`.
   - Each non-dropped message is appended to `delayed_delivery` if in `delay_message_ids`, or to `delivered` otherwise; if it is also in `duplicate_message_ids`, a second copy is appended immediately to that same queue (`delivered` or `delayed_delivery`).
   - `delayed_delivery` is appended after `delivered`, so all immediate messages precede all delayed messages.
   - Output metadata lists (`dropped_message_ids`, `duplicated_message_ids`, `delayed_message_ids`) follow input `messages` order, not `FaultPlan` order.
   - Conservation invariant (proved for the Lean model in `formal/lean/network-framing/NetworkFraming/FaultPlan.lean::applyFaultPlan_length_conservation`): `delivered.len() + plan.drop_message_ids.len() == messages.len() + plan.duplicate_message_ids.len()`.

## 7. Failure, recovery, and enforcement boundary

- **Fail-closed pure functions:** Every topology-builder, framing, and fault-plan function returns `Result<_, NetworkError>`, `verify_message_payload` returns `false` on any domain or hash error, and `NetworkTopology::peer` returns `Option<&PeerInfo>`. No function mutates internal state.
- **No persistence or reconnect recovery:** Socket reconnects, timeouts, catch-up sync, and crash recovery live in `crates/node/src/{transport_runtime.rs,validator_loop.rs,validator_catch_up.rs}`.

| Responsibility | Enforced in `crates/network` | Enforced in `crates/node` |
| --- | --- | --- |
| Chain domain binding | `validate_domain`, SHA3-384 `payload_hash` and `message_id` | Derives `NetworkDomain` from loaded `NetworkTopology` (`network_domain_from_topology`) |
| Peer identity & ports | Checked `u16` ports, same-host `(host, port)` collision check, `validate_host`, multiaddr (**construction only; not on load**) | Legacy non-profile build: ML-DSA-65 `TransportEnvelopeAuth` bound to `frame.from` via `validator_registry.json`, `topology.peer(&frame.from)` check. Profile build (`#[cfg(feature = "new-devnet-accounts")]` with validator profile in stored genesis): registered SLH-DSA-SHA2-256s link keys (`crates/node/src/transport_protocol.rs:358`, Section 7.1) |
| Same-domain replay | None (stateless deterministic hashes) | Protocol-specific nonces, Consensus v2 round floors, duplicate-ID/already-applied checks, vote deduplication |
| Confidentiality | None | Legacy non-profile build: plaintext TCP (public consensus/batch metadata and signed payloads). Profile build (`#[cfg(feature = "new-devnet-accounts")]` + validator profile in stored genesis): ephemeral ML-KEM-1024 + HKDF-SHA384 + AES-256-GCM persistent sessions on profile vote connections (`crates/node/src/transport_session.rs`, Section 7.1); validator catch-up reads (`crates/node/src/validator_catch_up.rs:285`) and certified block deliveries to recipients removed from the governing roster (`crates/node/src/transport_runtime.rs:778`) still use signed plaintext TCP envelopes |
| Wire & resource limits | None (in-memory slices only) | Legacy non-profile build: 4 MiB wire frame cap (`MAX_NODE_TRANSPORT_FRAME_BYTES` at `crates/node/src/lib.rs:325`, selected in `crates/node/src/transport_protocol.rs:758`). Profile build: 128 MiB inner frame limit (`crates/types/src/validator_profile.rs:10`) with larger encrypted wire limit (`transport_session::wire_limit` at `crates/node/src/transport_session.rs:158`). Plus 8 MiB local JSON cap, 10s inbound frame read budget (`TRANSPORT_INBOUND_FRAME_READ_CAP_MS`), bounded concurrent workers, best-effort RAII `proposal-requests/` staging cleanup (`MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS = 1_024`), and FastPay RPC v2 `ConnLimiter` & 5s TLS handshake timeout (Section 7.1) |
| Fault injection | Deterministic drop/duplicate/delay (`apply_fault_plan`) | Not called by live transport |

### 7.1 Shipped `crates/node` Transport Hardening on `public/main` (`ca25d7d93`)

- **Authenticated ML-KEM-1024 validator transport sessions (`crates/node/src/transport_session.rs`):** Compiled under `#[cfg(feature = "new-devnet-accounts")]` and active when stored genesis selects a validator profile, profile vote connections perform an authenticated ephemeral ML-KEM-1024 (`aws_lc_rs::kem::ML_KEM_1024`) handshake (`HELLO = "postfiat-validator-session-mlkem1024-v1"`, `REPLY = "postfiat-validator-session-accept-v1"`, `transport_session.rs:7-8,162-227`). Both handshake messages are signed and verified via `sign_transport_envelope_auth` / `validate_transport_envelope_auth` against registered SLH-DSA-SHA2-256s validator link keys (`transport_protocol.rs:358`; `current_session_link` re-checked on subsequent requests at `transport_session.rs:120-126`). Directional `AES_256_GCM` keys (`"initiator"` / `"responder"`) are derived with `HKDF_SHA384` salted by the SHA-384 transcript hash (`:62-118`), sealing newline-delimited frames (up to 128 MiB plaintext on profile builds, `validator_profile.rs:10`, with wire overhead computed by `wire_limit` at `transport_session.rs:158`) using monotonic 64-bit sequence nonces (`:79-85,128-156`). Note that validator catch-up reads (`crates/node/src/validator_catch_up.rs:285`) send signed JSON directly over TCP without a session, and certified block delivery uses a signed envelope without a session for a recipient removed from the governing roster (`crates/node/src/transport_runtime.rs:778`).
- **RAII `proposal-requests/` cleanup and FastPay RPC v2 connection/TLS limits (PR `#654`):**
  - `TransportProposalRequestDir` (`crates/node/src/transport_runtime.rs:3474-3590`) owns each unique `<vote-dir>/proposal-requests/<id>/` staging directory (named with message ID, PID, and sequence) and removes it on drop on a best-effort basis, tracks live staging dirs in a process-wide active set skipped by stale sweeps (`STALE_TRANSPORT_PROPOSAL_REQUEST_DIR_AGE = 600s`), and counts only real directories toward `MAX_TRANSPORT_PROPOSAL_REQUEST_DIRS = 1_024` (`crates/node/src/transport_cli.rs:38`), so stray files/symlinks cannot consume slots (failed removals or recent orphan dirs younger than 600s still count toward the cap).
  - FastPay RPC v2 (`crates/node/src/fastpay_rpc_v2.rs`) enforces `ConnLimiter` (`MAX_FASTPAY_V2_CONCURRENT_CONNECTIONS = 128`, `MAX_FASTPAY_V2_CONNS_PER_IP = 16`, RAII `ConnGuard` at `:41-45,1056-1130,1521`) and bounds TLS handshakes to `FASTPAY_V2_TLS_HANDSHAKE_TIMEOUT_SECS = 5` (`:48,1545`) before the idle read timeout (at least `FASTPAY_V2_IDLE_READ_TIMEOUT_SECS = 300` s) applies.
- **Keep-open validator sessions and separate 10s inbound frame read cap (PR `#662`):**
  - Authenticated validator sessions stay open across consensus rounds with `TRANSPORT_VALIDATOR_SESSION_IDLE_CLOSE_MS = 2h` (`crates/node/src/main_parts/cli_dispatch.rs:372`, `crates/node/src/transport_runtime.rs:1745-1755`), dialer replacement on pooled reuse once age reaches `TRANSPORT_VALIDATOR_SESSION_MAX_AGE_MS = 1h` (`cli_dispatch.rs:377`, `transport_runtime.rs:5298`), and TCP keepalive (`60s` idle, `10s` interval, `3` retries on Linux/macOS at `cli_dispatch.rs:382-391`, `transport_runtime.rs:2543`, targeting ~90s detection for vanished peers).
  - Inbound frame reads in the validator transport service are capped separately at `TRANSPORT_INBOUND_FRAME_READ_CAP_MS = 10_000` (`transport_frame_read_budget` at `crates/node/src/transport_runtime.rs:2024-2028`), decoupling the inbound frame-read budget from the separate first-byte idle wait and longer WAN peer vote waits.

## 8. How it is tested today and deployment status

- **Crate unit tests (CI `.github/workflows/rust-ci.yml`):** `.github/workflows/rust-ci.yml` runs `postfiat-network` as part of `cargo test --workspace --exclude postfiat-node --locked --no-fail-fast -- --skip pq_`, and `cargo test -p postfiat-network` runs 9 tests in `crates/network/src/lib.rs`: `builds_local_topology`, `builds_remote_topology_from_hosts`, `remote_topology_rejects_bad_hosts_and_same_host_port_collisions`, `frames_and_verifies_payloads`, `payload_hash_commits_to_chain_domain`, `fault_plan_drops_duplicates_and_delays_messages`, `fault_plan_rejects_unknown_conflicting_and_duplicate_ids`, `rejects_invalid_topology_size`, and `rejects_malformed_network_domain`.
- **Seeded mutation regression (CI job `seeded-fuzz-harness` in `.github/workflows/rust-ci.yml`, 256 fixed-seed iterations):** `crates/fuzz_harness/src/main.rs` runs `network-frame` (`fuzz_network_frame`) and `network-faults` (`fuzz_network_faults`).
- **Lean 4 formal model (CI `.github/workflows/lean-formal-verification.yml`):** `formal/lean/network-framing` proves 34 pinned theorems (20 non-private theorems and 14 private helpers) across `Topology.lean`, `Framing.lean`, and `FaultPlan.lean` (see traceability matrix in Section 1), checked by `python3 scripts/check-lean-formal-proofs` (`lake build --wfail`, axiom audit, `lean4checker` kernel replay, SHA-256 manifest pins for 34 theorems and 66 definitions, and executable `network_framing_check`).
- **Downstream node tests and security review:** `crates/node` tests exercise `local_topology`, `remote_topology`, `frame_message`, and `verify_message_payload` across `crates/node/src/transport_protocol.rs`, `crates/node/src/validator_loop_tests.rs`, `crates/node/src/main_parts/tests/{transport_batch_payload_tests,validator_set_change_tests,validator_signer_socket_tests}.rs`, and `crates/node/tests/{atomic_swap_local_six,private_actions_gateway,b23_facility_offer_finality}.rs`. `docs/review/network-mempool-review-20260911.md` records the Burn 3 A4 review and repair `f2dea308`.
- **Deployment status (`docs/status/master-state.md`):** compiled into `postfiat-node` and active on all six `postfiat-wan-devnet-2` validators (`v0.5.0-devnet2`, `9f04bf2a`, including repair `f2dea308`).

## 9. Known gaps and risk triage

**Severity rubric (by impact):** **High** = enables unauthenticated forgery, cross-domain replay, or validator DoS on live transport without operator-file compromise; **Medium** = weakens crate-level invariants, leaves deserialized live-node root-of-trust unvalidated, or omits test/fuzz/sync verification of safety rules; **Low** = operator ergonomics or canonicalization edge cases. Owner is currently `unassigned` (`owner = ""` in `superstructure/networking/component.toml`; no target dates are recorded in the repository).

### Medium severity

- **G-M1 — Newline-delimited preimage ambiguity in `frame_message` and `network_payload_hash`.** `frame_message` formats `to: None` identically to `to: Some("*")` (`to=*`), permits empty `from`/`topic`, and allows embedded `\n` in `chain_id`, `from`, `to`, or `topic`. Because `network_payload_hash` concatenates an unescaped text prefix with raw payload bytes, an embedded `\n` in `chain_id` can shift prefix field boundaries. *Mitigation:* `crates/node/src/transport_protocol.rs` restricts `from` to topology peers, uses static `topic` constants, requires `to == Some(local_node_id)`, and signs the structured `FramedMessage` JSON in `TransportEnvelopeAuth`. *Closure:* reject ASCII control characters (including `\n`), empty `from`/`topic`, and `to == Some("*")` in `frame_message` and `validate_domain` (preserving wire compatibility for all valid existing frames; any future move to length-prefixed framing requires a versioned domain tag) and add unit tests for each rejection.
- **G-M2 — Deserialized `NetworkTopology` bypasses all constructor invariants on live nodes.** `NetworkTopology` exposes public fields and derives `serde::Deserialize` without checking `topology_id`, domain validity, unique `node_id`s, or same-host port uniqueness; `crates/node/src/transport_protocol.rs::read_topology_file` loads live validator topologies directly through `serde_json`. A corrupted topology file violates Rules 2 and 3 and weakens `topology.peer(&frame.from)` (linear scan returns only the first duplicate `node_id`). *Closure:* add `NetworkTopology::validate(&self)` in `crates/network/src/lib.rs` (recomputing `topology_id` and re-running domain, host, unique-`node_id`, and port checks), call it from `read_topology_file`, and add unit tests for tampered topology JSON.
- **G-M3 — Missing unit tests for `u16` port overflow and `duplicate + delay` overlap.** `crates/network/src/lib.rs` has no direct unit test exercising `u16` port overflow (Rule 3) or a message appearing in both `duplicate_message_ids` and `delay_message_ids`. *Closure:* add direct unit tests for `u16` overflow in `local_topology`/`remote_topology` and for `duplicate + delay` overlap in `apply_fault_plan`.
- **G-M4 — No fuzz target for `topology_from_hosts` and shallow fixed-seed CI fuzzing.** `crates/fuzz_harness` omits `remote_topology`/`validate_host` and runs only 256 fixed-seed iterations. *Closure:* add a `network-topology` target in `crates/fuzz_harness` and run periodic multi-seed or libFuzzer/cargo-fuzz campaigns beyond 256 iterations.
- **G-M5 — Hand-written Lean model is unlinked from Rust and abstracts text preimages.** `formal/lean/network-framing` has no mechanical link to `crates/network/src/lib.rs` and models hashing as a structured oracle rather than newline-delimited strings, so it does not catch G-M1 preimage ambiguity or future Rust edits. *Closure:* after resolving G-M1, extend `NetworkFraming/Framing.lean` to model preimage encoding injectivity directly and add a CI differential test checking that `lake exe network_framing_check` vectors match Rust `crates/network` outputs.
- **G-M6 — No structural enforcement preventing a future `crates/node` transport handler from omitting Rule 4 checks.** Envelope validation is split across separate call sites (`validate_transport_batch_envelope` and `validate_transport_block_vote_request` call `verify_message_payload` while their callers in `crates/node/src/transport_runtime.rs` call `validate_transport_envelope_auth` separately, and `validator_loop.rs` and `validator_catch_up.rs` perform both checks inline). *Closure:* route all transport envelope decoding through a single authenticated wrapper in `crates/node/src/transport_protocol.rs` or add a compile-time/test inventory covering every registered handler.
- **G-M7 — Positional `validator-{index}` identity remapping and 11+ validator `topology_id` divergence.** Reordering `hosts` silently remaps validator identities, and lexicographic sorting diverges from `9f04bf2a` insertion order at 11+ validators (Section 4.3), which breaks `TransportEnvelopeAuth` verification across mixed builds. *Closure:* reject `hosts.len() > 10` in positional `local_topology`/`remote_topology` constructors and introduce an explicit `(node_id, host)` constructor before running committees of 11 or more validators.

### Low severity

- **G-L1 — Unnormalized host strings in same-host port collision checks.** `topology_from_hosts` compares raw host strings in `used_host_ports`, so equivalent spellings (`::1` vs. `0:0:0:0:0:0:0:1`, or `Host.Local` vs. `host.local`) bypass collision detection. *Closure:* canonicalize parsed IP addresses and lowercase DNS names before inserting into `used_host_ports`, with unit tests.
- **G-L2 — Unspecified `port == 0` policy in topology constructors.** `topology_from_hosts` accepts `base_port == 0` and `rpc_base_port == 0` without declaring whether ephemeral port `0` is intentionally permitted. *Closure:* reject `p2p_port == 0` or `rpc_port == 0` in `topology_from_hosts` with a unit test (or document ephemeral-port test usage explicitly).
