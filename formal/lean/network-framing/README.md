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

- **Structured hash model vs. text preimage:** `NetworkFraming/Framing.lean`
  models SHA3-384 hashing as an abstract `HashModel` whose collision resistance
  (`PayloadCollisionFree`) is an explicit theorem hypothesis, taking structured
  arguments (`NetworkDomain`, `fromPeer`, `toPeer : Option String`, `topic`,
  `payload`). By contrast, `crates/network/src/lib.rs::frame_message` formats a
  newline-delimited `key=value` string where `to: None` and `to: Some("*")` both
  format as `to=*`, and `chain_id`, `from`, and `topic` are not checked for
  embedded newline characters (`\n`). Those encoding edge cases are **not** ruled
  out by this model.
- **Host string validation, domain check, and `topology_id` omitted in `Topology.lean`:**
  `Topology.lean` models checked `u16` port arithmetic (`local_topology`, `remote_topology`)
  and exact `(host, port)` collision checking (`used_host_ports`). It does not model
  `validate_domain` (modeled separately in `Framing.lean`), `validate_host` syntax checks,
  `multiaddr` formatting, IPv6/DNS canonicalization, `topology_id` hashing, or
  lexicographic `PeerInfo` sorting by `node_id`.
- **Transport layer omitted:** TCP sockets, ML-DSA-65 envelope authentication,
  wire frame size limits, timeouts, and worker concurrency bounds live in
  `crates/node/src/{transport_protocol.rs,transport_runtime.rs}` and are outside
  this package.

## Main proved properties

### `NetworkFraming/Topology.lean`
- `local_p2p_rpc_distinct`: a peer's local P2P port (`base + 2*i`) never equals
  its local RPC port (`base + 2*i + 1`).
- `local_ports_disjoint_across_peers`: distinct local validators (`i ≠ j`) never
  share a P2P port, an RPC port, or a cross-role port.
- `buildPeers_rejects_empty`: an empty host list is always rejected.
- `buildPeers_nodup_host_ports`: whenever `buildPeers` succeeds, the list of all
  assigned `(host, port)` bindings across every peer's P2P and RPC ports has no
  duplicates (`List.Nodup`).
- `buildPeers_ports_in_u16`: every accepted peer has `p2pPort ≤ 65535` and
  `rpcPort ≤ 65535`.

### `NetworkFraming/Framing.lean`
- `frame_verify_roundtrip`: any frame built by `frameMessage` verifies under the
  same domain and payload.
- `invalid_domain_rejected_by_frame` / `invalid_domain_rejected_by_verify`: an
  invalid `NetworkDomain` (empty trimmed `chain_id`, non-96 lowercase hex
  `genesis_hash`, or `protocol_version == 0`) is rejected by both functions.
- `verify_binds_domain_and_payload`: under `HashModel.PayloadCollisionFree`, a
  verified frame uniquely determines both `NetworkDomain` and `payload`.
- `verify_rejects_cross_domain_or_tampered_payload`: under
  `HashModel.PayloadCollisionFree`, verification fails whenever the domain or
  payload differs.

### `NetworkFraming/FaultPlan.lean`
- `applyFaultPlan_rejects_drop_dup_conflict` and
  `applyFaultPlan_rejects_drop_delay_conflict`: conflicting fault plans are
  always rejected.
- `applyFaultPlan_rejects_unknown_drop`: plans referencing an unknown dropped
  message ID are always rejected.
- `applyFaultPlan_no_fabrication`: every delivered message comes from the input
  list.
- `applyFaultPlan_delayed_partition`: `delivery.delivered` splits into all
  non-delayed messages followed by all delayed messages.
- `applyFaultPlan_exact_multiplicity`: every input message appears `0` times if
  dropped, `2` times if duplicated, and `1` time otherwise.
- `applyFaultPlan_length_conservation`:
  `delivery.delivered.length + plan.dropIds.length = messages.length + plan.duplicateIds.length`.
