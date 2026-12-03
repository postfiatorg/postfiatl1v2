# Asset-Orchard Sound Circuits v1 Activation

This runbook switches on `asset_orchard_sound_circuits_v1` on a running network.
It is a consensus change behind a governed activation height
(`asset_orchard_sound_circuits_v1_activation_height`). While no height is set,
an upgraded node is consensus-identical to pre-upgrade nodes on every accepted
and refused action, archived blocks replay unchanged, and upgraded clients
continue emitting pre-cutover circuits until the chain reaches the activation
height `H`.

## What changes at the activation height `H`

The circuit-generation rule depends solely on the block height and the governed
activation height `H` across live block execution, validator/replica catch-up,
and archive replay:

1. **Below `H` (or while `asset_orchard_sound_circuits_v1_activation_height` is unset):**
   - **Swap (`ShieldedSwapV1`):** `asset_orchard.swap.pricing_bound.v4` is active
     on all paths. `asset_orchard.swap.pricing_bound.v3` remains archive-replay-only
     (refused on live execution with `asset_orchard_legacy_circuit_replay_only` and
     message `asset-orchard circuit \`asset_orchard.swap.pricing_bound.v3\` is replay-only; live verification requires \`asset_orchard.swap.pricing_bound.v4\``).
     `asset_orchard.swap.pricing_bound.v5` is refused on every path (live, catch-up,
     and archive replay) at action validation with `unsupported_asset_orchard_circuit`
     and the exact pre-upgrade rejection receipt format.
   - **Private Egress (`AssetOrchardPrivateEgressV1`):**
     `asset_orchard.private_egress.v2` is active on all paths.
     `asset_orchard.private_egress.v1` remains archive-replay-only (refused on live
     execution with `asset_orchard_private_egress_bad_payload` and
     `asset_orchard_private_egress_legacy_circuit_replay_only`).
     `asset_orchard.private_egress.v3` is refused on every path at pre-application
     payload validation (`asset_orchard_private_egress_bad_payload`,
     `shielded_action_rejection_id` format) with `unsupported_asset_orchard_private_egress_circuit`.
   - **Private Primary Issue & Redeem (`AssetOrchardPrivatePrimaryIssueV1` / `AssetOrchardPrivatePrimaryRedeemV1`):**
     `asset_orchard.private_egress.v2` is active on all paths (outer and inner
     `output_validity_action`). Outer `asset_orchard.private_egress.v3` or `v1`
     (and inner `v3`) are refused on every path at pre-application payload
     validation (`asset_orchard_private_primary_issue_bad_payload` /
     `asset_orchard_private_primary_redeem_bad_payload`,
     `shielded_action_rejection_id` format) with
     `unsupported_asset_orchard_private_primary_issue_circuit` /
     `unsupported_asset_orchard_private_egress_circuit`. For pre-upgrade parity,
     a mixed `(outer=v2, inner=v1)` payload below `H` passes pre-application
     validation and is refused inside state application
     (`apply_asset_orchard_private_primary_*_action_to_state`) with
     `asset_orchard_private_primary_issue_bad_proof`
     (`asset_orchard_private_primary_issue_binding_mismatch` or
     `asset_orchard_private_egress_legacy_circuit_replay_only`).
2. **At and after `H` (`block_height >= H`), on every path (live, catch-up, and archive replay):**
   - **Swap:** requires `asset_orchard.swap.pricing_bound.v5` pinned verifying key.
     Both `v4` and `v3` are refused on every path with
     `asset_orchard_legacy_circuit_replay_only`
     (`live verification requires \`asset_orchard.swap.pricing_bound.v5\``).
   - **Private Egress:** requires `asset_orchard.private_egress.v3` pinned
     verifying key. Both `v2` and `v1` are refused on every path with
     `asset_orchard_private_egress_legacy_circuit_replay_only`
     (`live verification requires \`asset_orchard.private_egress.v3\``).
   - **Private Primary Issue & Redeem:** requires `asset_orchard.private_egress.v3`
     for both the outer proof and the inner `output_validity_action`. `v2` is
     refused on every path with
     `asset_orchard_private_egress_legacy_circuit_replay_only`; `v1` is refused
     at payload validation (`asset_orchard_private_primary_{issue,redeem}_bad_payload`).

## Rollout order

Follow this order on a running network so mixed binaries never diverge and users
do not experience broken tooling across the upgrade window.

0. **Optional: pause the Asset-Orchard pool before upgrading.**
   If operators prefer no shielded pool transitions during the binary upgrade
   and governance scheduling window, ratify `orchard_pool_paused = 1` before
   Step 1 and ratify `orchard_pool_paused = 0` at or after height `H` (Step 5).
   If the pool remains unpaused, Steps 1–4 keep pre-cutover `v4`/`v2` flows
   working seamlessly up to block `H - 1` and cut over cleanly at block `H`.
1. **Verify the pinned verifying keys and archive replay before deploying:**

   ```bash
   scripts/verify-orchard-vks
   scripts/release-replay-check CANDIDATE_BINARY --work-dir /tmp/replay-check
   ```

2. **Upgrade every validator and syncing/archive node first** with
   `asset_orchard_sound_circuits_v1_activation_height` still **unset**:
   - While unset, upgraded nodes match pre-upgrade nodes field-for-field on all
     accepted and refused receipts, batch IDs, and state roots.
   - Verifier prewarm requires the master switch
     `POSTFIAT_PREWARM_SHIELDED_VERIFIER=1` together with
     `POSTFIAT_PREWARM_ASSET_ORCHARD_SWAP_VERIFIER=1` and
     `POSTFIAT_PREWARM_ASSET_ORCHARD_PRIVATE_EGRESS_VERIFIER=1` (if
     `POSTFIAT_PREWARM_SHIELDED_VERIFIER` is unset, verifier prewarm does not
     run). With all three set, the node automatically warms **both**
     verifying-key generations (`v4`/`v2` and `v5`/`v3`) while the height is
     unset or pending, avoiding cold key reconstruction during pre-cutover
     voting and at the cutover block `H`.
   - Confirm every validator has loaded and pinned both `v5`/`v3` verifying keys
     via `private_readiness` (see **What `private_readiness.ready` means before
     `H`** below).
3. **Upgrade client builders, provers, and gateways** (`postfiat-node` CLI,
   `asset-orchard-local-service`, `pftl_swapd`, `rpc_sdk` callers, `wallet-proxy`,
   and `wallet-web`):
   - Every upgraded builder and batch-wrapping helper reads the chain's tip
     height and governed `asset_orchard_sound_circuits_v1_activation_height`
     (from the local store, `status`, `private_readiness`, or
     `/asset-orchard/readiness`).
   - While the height is unset or `next_height < H`, builders emit `v4` swap and
     `v2` private-egress / private-primary proofs, and batch wrappers accept
     `v4`/`v2` and refuse `v5`/`v3`.
   - `asset-orchard-local-service` fails closed if governance or chain-tip state
     is unreadable (`ready: false`, `sound_circuits.error` set, null circuit
     fields). Each proving-key generation (`v4`/`v2` vs `v5`/`v3`) has its own
     independent cache slot and `prover_warm` record. While the height is unset,
     only the active `v4`/`v2` proving keys (plus both verifying-key
     generations) are loaded and reported by `prover_warm`. Once a future
     activation height `H` is scheduled (`next_height < H`), `v4`/`v2` keep
     serving undisturbed (with `prover_warm` still reporting `v4`/`v2`) while
     `v5`/`v3` warm in the background (when prewarm is enabled) so the first
     post-`H` request avoids cold `keygen_pk` latency.
   - `wallet-web` and `wallet-proxy` fail closed when chain status is missing,
     empty, malformed, or inconsistent, and `wallet-proxy` submit routes derive
     the expected circuit generation strictly from the proxy's authoritative
     server `status` read (never from client-supplied request-body status fields).
4. **Ratify `asset_orchard_sound_circuits_v1_activation_height` at a strictly
   future block `H`** through validator governance:

   ```bash
   postfiat-node ratify-asset-orchard-sound-circuits-v1-activation-height \
     --validators CSV --height H --amendment-file amendment.json
   ```

   Choose `H` strictly above the amendment block with enough lead time for
   in-flight pre-cutover `v4`/`v2` actions to finalize before block `H`. Sign
   with `governance-authorization-sign`, assemble with
   `governance-amendment-assemble`, and commit through a governance round.
   An activation height at or before the amendment block is refused
   (`invalid_asset_orchard_sound_circuits_v1_activation_height`); zero and
   paused amendments are refused.
5. **Cutover at height `H` (next block `next_height == H` from finalized tip `H - 1`; finalized tip `block_height == H`):**
   - At finalized tip `H - 1` (`next_height == H`):
     - `private_readiness` flips `sound_circuits.active_at_next_height` from
       `false` to `true` and clears `asset_orchard_sound_circuits_activation_pending`.
     - On `asset-orchard-local-service`, both the background cutover watcher and
       the request path (`/asset-orchard/readiness` and proving requests, so
       nothing depends on the watcher staying alive) observe
       `sound_circuits.active_at_next_height == true`, permanently retire and
       evict the pre-cutover `v4`/`v2` proving-key slots once (dropping the
       evicted keys outside the write lock while letting in-flight proofs finish
       safely and refusing any subsequent pre-cutover proving-key requests in
       that process), and switch `prover_warm` (and `prewarm-ready.json` once
       terminal) to the `v5`/`v3` slot (`ready: true` with `v5`/`v3` `vk_hash`
       immediately if proactive warming finished before `H`, or `warming` until
       `v5`/`v3` finish).
     - All upgraded builders, batch wrappers, `rpc_sdk`, `wallet-proxy`, and
       `wallet-web` automatically switch from `v4`/`v2` to `v5`/`v3` without
       requiring a binary swap.
   - At finalized tip `H` (`block_height >= H`):
     - `status` flips read-only `asset_orchard_sound_circuits_v1_active` from
       `false` to `true` (matching `orchard_ingress_binding_v1_active`, which
       likewise reports whether activation is active at finalized `block_height`).
   - Optionally restart `asset-orchard-local-service` after `H` if operators
     want the OS allocator to return freed pre-cutover proving-key heap pages
     immediately.
   - If the pool was paused in Optional Step 0, ratify `orchard_pool_paused = 0`
     at or after block `H`.

## What `private_readiness.ready` means before `H`

`private_readiness` evaluates readiness for the **post-cutover sound circuit
set** (`v5` swap and `v3` private egress/primary). While
`asset_orchard_sound_circuits_v1_activation_height` is unset, `private_readiness`
adds `asset_orchard_sound_circuits_activation_absent` to `reasons`; while the
height is scheduled in the future (`next_height < H`), it adds
`asset_orchard_sound_circuits_activation_pending`.

Because `ready` is `reasons.is_empty()`, **top-level `private_readiness.ready`
is expected to be `false` on every healthy upgraded validator throughout Steps
2–4 until finalized height `H - 1` (`next_height == H`).** Monitoring scripts
and rollout gates must NOT treat `private_readiness.ready == false` as a node
failure before `H`; instead, verify:

- `swap_verifier.loaded == true` and `swap_verifier.matches_pin == true`
  (`pinned.circuit_id == "asset_orchard.swap.pricing_bound.v5"`),
- `private_egress_verifier.loaded == true` and
  `private_egress_verifier.matches_pin == true`
  (`pinned.circuit_id == "asset_orchard.private_egress.v3"`),
- `sound_circuits.effective_height` is `null` before Step 4 and `H` after Step 4,
  and `sound_circuits.active_at_next_height` is `false` before tip `H - 1` and
  `true` from tip `H - 1` onward,
- `reasons` contains **only** `asset_orchard_sound_circuits_activation_absent`
  (before Step 4) or `asset_orchard_sound_circuits_activation_pending` (after
  Step 4, before `H`) — plus `orchard_pool_paused` if Optional Step 0 is active
  — and no custody, verifier, or route blockers.

Operators and clients inspecting only height cutover state can also read the
lightweight read-only fields on `status`:

- `asset_orchard_sound_circuits_v1_activation_height` (omitted while unset; `H`
  once ratified),
- `asset_orchard_sound_circuits_v1_active` (omitted while unset; `false` while
  finalized `block_height < H`, including at tip `H - 1`; `true` once finalized
  `block_height >= H` — consistent with `orchard_ingress_binding_v1_active`).
  Clients building actions for the next block evaluate
  `block_height + 1 >= H` (matching `sound_circuits.active_at_next_height`).

These status and readiness fields are strictly read-only and are never hashed
into consensus state roots, block headers, or snapshots.

## Check it

- `postfiat-node verify-governance` passes on every validator and reports the
  committed `asset_orchard_sound_circuits_v1_activation_height = H`.
- `status` reports `asset_orchard_sound_circuits_v1_activation_height: H` and
  `asset_orchard_sound_circuits_v1_active: false` while finalized
  `block_height < H`, flipping to `true` at finalized tip `block_height >= H`.
- `private_readiness` reports `sound_circuits.effective_height == H`,
  `sound_circuits.active_at_next_height == true` from tip `H - 1`, and
  `ready == true` once unpaused and custody/route checks pass.
- `/asset-orchard/readiness` on `asset-orchard-local-service` reports
  `sound_circuits.swap_circuit_id == "asset_orchard.swap.pricing_bound.v5"` and
  `sound_circuits.private_egress_circuit_id == "asset_orchard.private_egress.v3"`
  from tip `H - 1` onward, with `prover_warm.circuits.*.vk_hash` refreshed to
  the `v5`/`v3` verifying-key hashes.
- After `H`, `postfiat-node verify-blocks` passes on every validator (replaying
  pre-`H` blocks under pre-cutover rules and blocks at/after `H` strictly under
  `v5`/`v3`).

## The way back

- **Before the amendment block:** do not submit the amendment, or ratify with
  `--veto-until-height` or `--paused` paired with `--activation-height` or
  `--veto-until-height` (`--paused` alone is rejected at ratification because a
  paused governance amendment must declare activation or veto metadata).
- **After the amendment block:** `asset_orchard_sound_circuits_v1_activation_height`
  is one-way (the earliest committed height wins). Moving activation earlier
  requires a strictly earlier future height (`block_height < value < current`);
  equal or later heights are refused at proposal, commit, and execution with
  `asset_orchard_sound_circuits_v1_activation_not_earlier`. Stopping activation
  before `H` or changing circuit rules after `H` requires a software release.
