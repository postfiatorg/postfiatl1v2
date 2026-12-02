# Network Framing and Fault Plan: Lean 4 model and proofs

This package is a hand-written Lean 4 model of the pure topology port
assignment, domain-bound message framing, and deterministic fault-injection
rules in `crates/network/src/lib.rs`, with proofs about the model.

Run it with Lean 4.20.0:

```bash
cd formal/lean/network-framing
lake build --wfail
lake exe network_framing_check
```

Or run the repository checker from the repository root (with `LEAN4CHECKER` set
to the pinned `lean4checker v4.20.0` binary from `formal/lean/lean4checker.sha256`):

```bash
python3 scripts/check-lean-formal-proofs
```

`lean-check.toml` pins the SHA-256 fingerprint of every theorem statement and
every transitively referenced package-local definition for
`scripts/check-lean-formal-proofs`. Zero `sorry`, zero `admit`, zero
`native_decide`, zero custom axioms.

## Scope: what this does and does not show

**It is a model, not the code.** Every definition was written by hand from
`crates/network/src/lib.rs` (at `superstructure/manifests` `bf29d01d7`). Nothing
links the Lean model mechanically to the Rust source: no code extraction, no
generated code, and no differential test. If `crates/network/src/lib.rs` changes,
this model does not automatically update.

**Known simplifications compared to Rust:**

- **Equal-length hash+encoding injectivity hypothesis vs. Rust text preimage:**
  `NetworkFraming/Framing.lean` models SHA3-384 hashing as an abstract
  `HashModel` taking structured arguments (`NetworkDomain`, `fromPeer`,
  `toPeer : Option String`, `topic`, `payload`). Its hypothesis
  `HashModel.EqualLenPayloadHashInjective` assumes injectivity of **both the hash
  function and the preimage encoding combined** on equal-length payloads—it is
  stronger than cryptographic collision resistance alone. In Rust,
  `network_payload_hash` (`crates/network/src/lib.rs:271-284`) formats the
  newline-delimited prefix `chain_id`, `genesis_hash` (96 lowercase hex chars),
  `protocol_version`, and `payload_len` followed by raw `payload` bytes, while
  `validate_domain` (`crates/network/src/lib.rs:286-304`) does not reject
  embedded `\n` in `chain_id`. Without the equal-length restriction that makes
  the encoding ambiguous: a short payload under a newline-bearing `chain_id`
  can share a preimage with a longer payload under a plain one. With equal
  payload lengths the preimage parses uniquely from the end (payload bytes,
  then the fixed `payload_len` line, the digits-only `protocol_version` line,
  and the 96-character `genesis_hash` line; the rest is `chain_id`), so the
  restricted hypothesis is consistent with Rust's `network_payload_hash`
  given a collision-resistant hash. That parsing argument is by hand; it is
  not machine-checked here. Separately,
  `frame_message`'s `message_id` preimage formats `to: None` and `to: Some("*")`
  identically as `to=*` and does not reject `\n` in `from` or `topic`.
- **Whitespace trimming difference:** Lean's `String.trim` strips fewer Unicode
  whitespace characters than Rust's `str::trim()`, so `validDomain` and
  `applyFaultPlan` non-empty checks can disagree on non-ASCII whitespace.
- **`PeerPorts` subset and omitted topology logic:** `PeerPorts` is a port
  subset of Rust's `PeerInfo` (omitting `node_id` string formatting and
  `p2p_address` multiaddrs). `Topology.lean` models checked `u16` port arithmetic
  and exact `(host, port)` collision checking (`used_host_ports`). It does not
  model `validate_domain` (modelled separately in `Framing.lean`), `validate_host`
  syntax checks, `multiaddr` formatting, IPv6/DNS canonicalization,
  `topology_id` hashing, or lexicographic `PeerInfo` sorting by `node_id`.
- **Transport layer omitted:** TCP sockets, ML-DSA-65 envelope authentication,
  wire frame size limits, timeouts, and worker concurrency bounds live in
  `crates/node/src/{transport_protocol.rs,transport_runtime.rs}` and are outside
  this package.

## Main proved properties

### `NetworkFraming/Topology.lean`
- `buildPeers_nodup_host_ports`: whenever `buildPeers` succeeds, the list of all
  assigned `(host, port)` bindings across every peer's P2P and RPC ports has no
  duplicates (`List.Nodup`).
- `buildPeers_ports_in_u16`: every accepted peer has `p2pPort ≤ 65535` and
  `rpcPort ≤ 65535`.
- `buildPeers_local_ports`: connects `buildPeers` in local mode
  (`rpcBasePort = none`) to `localP2pPort` and `localRpcPort` (`p.p2pPort =
  localP2pPort basePort p.nodeIndex` and `p.rpcPort = localRpcPort basePort
  p.nodeIndex`).
- `local_p2p_rpc_distinct` and `local_ports_disjoint_across_peers`: in local
  mode, a peer's P2P and RPC ports never collide and distinct peers (`i ≠ j`)
  never share a P2P, RPC, or cross-role port.

### `NetworkFraming/Framing.lean`
- `frame_verify_roundtrip`: any frame built by `frameMessage` verifies under the
  same domain and payload.
- `verify_implies_valid_domain_and_hash`: a verified frame implies a valid
  domain and exact matches on `payloadHash`, `payloadLen`, and `messageId`.

### `NetworkFraming/FaultPlan.lean`
- `applyFaultPlan_no_fabrication`: every delivered message comes from the input
  list.
- `applyFaultPlan_delayed_partition`: `delivery.delivered` splits into all
  non-delayed messages followed by all delayed messages.
- `applyFaultPlan_exact_multiplicity`: every input message appears `0` times if
  dropped, `2` times if duplicated, and `1` time otherwise.
- `applyFaultPlan_length_conservation`:
  `delivery.delivered.length + plan.dropIds.length = messages.length + plan.duplicateIds.length`.

## Guard checks and hypothesis corollaries

The following theorems are either one-step guard unfoldings or direct corollaries
of the `HashModel.EqualLenPayloadHashInjective` hypothesis:

- `buildPeers_rejects_empty`: empty host list returns `none` (guard unfolding).
- `invalid_domain_rejected_by_frame` / `invalid_domain_rejected_by_verify`: an
  invalid `NetworkDomain` is rejected by both functions (guard unfolding).
- `verify_binds_domain_and_payload` / `verify_rejects_cross_domain_or_tampered_payload`:
  direct corollaries of `HashModel.EqualLenPayloadHashInjective` plus
  `verify_implies_valid_domain_and_hash` (not proofs of SHA3-384 or Rust text
  preimage injectivity).
- `applyFaultPlan_rejects_drop_dup_conflict`,
  `applyFaultPlan_rejects_drop_delay_conflict`,
  `applyFaultPlan_rejects_unknown_drop`: conflicting or unknown-ID fault plans
  return `none` (guard unfoldings).
