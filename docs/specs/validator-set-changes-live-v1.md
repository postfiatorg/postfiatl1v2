# Live Validator Set Changes: Transport, Catch-Up, and Harness v1

**Status** — Trimmed per [Issue #925](https://github.com/postfiatorg/postfiatl1v2/issues/925) and
[PR #917 review](https://github.com/postfiatorg/postfiatl1v2/pull/917) to cover only the
non-overlapping networking, catch-up, and verification-harness surface.

## Scope and boundary

Governance ratification, amendment ordering, committee membership changes, key replacement, and
epoch handover timing belong strictly to [Cobalt v2](cobalt-v2.md)
(`COB-1`–`COB-21`) and [FastPay v2](fastpay-v2.md) (`FPAY-23`, `FPAY-24`, `FPAY-27`). This document
defines **no** governance rules, quorum formulas, amendment encodings, or handover semantics.

This specification covers only the node networking and verification layer that runs beside Cobalt
and FastPay:

1. Reconciling peer routes, transport listeners, and `topology_file` with live committee changes
   without restarting validators.
2. Catching up across committee boundaries so every fetched block is verified with its own
   committee `C(H)`.
3. Supplying and authenticating network endpoints for newly admitted or relocated peers (Open
   Decision below).
4. Verifying live admission, removal, and block-key replacement on a six-validator harness under
   sustained payment traffic and mid-change restarts.

## Transport, listeners, and topology without restarts

Transport connectivity must follow committee membership dynamically while remaining strictly
separate from consensus voting authority.

* **Dynamic peer and listener reconciliation.** Reconcile `PeerWorkers` in
  `crates/node/src/validator_loop.rs` and the listener allow-list in
  `crates/node/src/transport_runtime.rs` against the active committee `C(H)`, any pending successor
  committee committed for an upcoming handover (`FPAY-24`), and the local peer directory
  (`topology_file`).
* **No fleet restarts.** Adding, removing, or re-keying a validator must refresh outbound peer
  workers and inbound listener permissions in place. Preserve authenticated transport sessions
  between unchanged validators across the transition.
* **Connectivity is not voting authority.** Allowing a joining peer to connect and sync ahead of
  its handover block never grants it voting power on height `H`. Only the committee `C(H)` derived
  from genesis and the verified finalized prefix through `H - 1` signs and verifies height `H`
  ([Consensus v2](consensus-v2.md), [Finality](../architecture/finality.md)).
* **No stale session bleed.** When a validator is removed or its block key changes at a handover
  boundary, stop accepting consensus votes from the superseded key for heights after the handover
  while retaining historical public keys for replay and catch-up verification.

Precedents from production networks:
[`XRPLF/rippled` `PeerImp::onValidatorListMessage`][peer] and [`OverlayImpl`][overlay] refresh
peer relationships on the live overlay without restarting the daemon, and
[`cometbft/cometbft` `persistent_peers` / `pex`][comet-pex] keeps peer transport sessions
decoupled from validator voting power.

## Cross-committee catch-up and per-block verification

Catch-up must work seamlessly when a lagging or newly admitted validator has a different tip
validator count from the peer serving history.

* **No tip-count gate.** Allow authenticated peers on the same chain ID and genesis hash to
  exchange finalized blocks across different tip `active_validator_count` values. A peer's current
  tip count never establishes historical membership.
* **Verify every block with its own committee.** In `crates/node/src/validator_catch_up.rs` and
  RPC catch-up, verify each fetched block's parent link, certificates, execution, and resulting
  roots strictly in height order using that block's own committee `C(H)` (matching `COB-17`,
  `COB-19`, `FPAY-24`, and `FPAY-27`).
* **Contiguous verified prefix only.** Advance local finalized state only through a contiguous
  verified prefix. Reject and disconnect or retry another peer on any height whose certificate or
  root fails under `C(H)`.

Precedent: [`XRPLF/rippled` `InboundLedgersImp::acquire`][fetch] fetches missing historical ledgers
by hash/sequence and verifies each ledger's own cryptographic chain rather than assuming the
serving peer's current validator set.

## Open Decision for Maintainer Agreement: Peer Endpoint Supply

Before implementing the transport reconciliation code, we need agreement on how operators supply
and refresh network endpoints (`host:port`) for newly admitted or relocated validators when
`topology_file` and on-chain committee membership change at different times.

**Recommendation (zero consensus coupling, zero invented cryptography):**

Keep network endpoints **out of consensus and committee roots** (matching `COB-11`, `COB-21`, and
`FPAY-24`, where committees commit only to cryptographic identities and public keys). Authenticate
every peer by its on-chain cryptographic identity during the transport handshake
(`profile_link_key` in `crates/node/src/transport_protocol.rs` / Cobalt validator ID), and support
two complementary non-consensus endpoint sources:

1. **Hot-reloaded local peer directory (`topology_file`).** Reload `topology_file` on signal
   (`SIGHUP`) or file modification without restarting the node so operators can pin or override
   static endpoints ahead of a handover (precedent: `XRPLF/rippled` `[ips_fixed]` / `OverlayImpl`,
   `cometbft/cometbft` `persistent_peers`).
2. **Self-authenticated endpoint announcements (optional second phase).** Allow a validator whose
   identity is in `C(H)` or the scheduled successor committee to publish a signed endpoint record
   (sequence number + `host:port`, signed with its registered key) over the existing authenticated
   overlay so peers learn address changes without manual edits on every host (precedent:
   `XRPLF/rippled` [`Manifest.cpp`][manifest] monotonic signed records; `MystenLabs/sui`
   [`sui_system.move`][sui-net] self-authenticated `net_address` metadata; `cometbft/cometbft`
   [`p2p/pex/reactor.go`][comet-pex] peer address exchange pinned to cryptographic NodeIDs).

If `@goodalexander` prefers keeping the first implementation minimal, step 1 alone (hot-reloaded
`topology_file` + cryptographic handshake pinning) is sufficient to pass the six-validator live
change harness without adding any new wire message.

## Six-validator harness and acceptance verification matrix

Once Cobalt ([Issue #925](https://github.com/postfiatorg/postfiatl1v2/issues/925)) and FastPay v2
handover integration are in place, verify the networking and catch-up layer with a six-validator
local harness. Sustain **20 payments per minute** before, during, and after each change, restart
one validator mid-change, and require it to catch up across the committee boundary without
restarting the rest of the fleet. Each row must pass five consecutive runs independently:

| Operation | Consecutive passes | Evidence of completion |
| --- | ---: | --- |
| `admit` | 5 | Newly admitted validator connects without fleet restart, catches up across the prior committee, and certifies blocks from `H + 1`. |
| `remove` | 5 | Removed validator's routes are dropped cleanly after handover and the reduced committee continues finalizing blocks. |
| `rotate_key` | 5 | The validator keeps its ID, uses the prior block key through `H`, switches to the replacement from `H + 1`, and unchanged peers keep live sessions. |

Every run must satisfy all four invariants:

* **Zero forks.** Finalized block IDs and state roots match across all validators at every common
  height, including the restarted validator after catch-up.
* **100% single settlement.** Every submitted payment reconciles to exactly one accepted receipt,
  matching sender debit, receiver credit, and burned fee across the transition and after replay.
* **Maximum block gap ≤ 120 seconds.** Consecutive finalized blocks on an uninterrupted observer
  never exceed 120 seconds across handover and mid-change restart.
* **Full replay from genesis.** `verify_blocks` replays unpruned history from genesis through the
  final tip, checking every block with its own `C(H)` and matching live block, committee, and
  state roots and receipts.

[manifest]: https://github.com/XRPLF/rippled/blob/3.5.0/src/libxrpl/server/Manifest.cpp#L358-L716
[overlay]: https://github.com/XRPLF/rippled/blob/3.5.0/src/xrpld/overlay/detail/OverlayImpl.cpp
[peer]: https://github.com/XRPLF/rippled/blob/3.5.0/src/xrpld/overlay/detail/PeerImp.cpp#L2918-L2968
[fetch]: https://github.com/XRPLF/rippled/blob/3.5.0/src/xrpld/app/ledger/detail/InboundLedgers.cpp#L72-L122
[sui-net]: https://github.com/MystenLabs/sui/blob/mainnet-v1.49.2/crates/sui-framework/packages/sui-system/sources/sui_system.move
[comet-pex]: https://github.com/cometbft/cometbft/blob/v0.38.17/p2p/pex/reactor.go
